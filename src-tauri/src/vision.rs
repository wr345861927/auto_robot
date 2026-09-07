use crate::util::{self, s, Result};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
struct Worker {
    child: Child,
    input: ChildStdin,
    output: mpsc::Receiver<String>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
pub struct Vision {
    slots: [Mutex<Option<Worker>>; 2],
    next: AtomicUsize,
    exiting: AtomicBool,
    pub resource: PathBuf,
    pub source: PathBuf,
}
impl Vision {
    pub fn new(resource: PathBuf, source: PathBuf) -> Self {
        Self {
            slots: [Mutex::new(None), Mutex::new(None)],
            next: AtomicUsize::new(0),
            exiting: AtomicBool::new(false),
            resource,
            source,
        }
    }
    fn command(&self) -> Result<Command> {
        if let Ok(python) = std::env::var("AUTO_ROBOT_VISION_PYTHON") {
            let mut c = Command::new(python);
            c.arg(self.source.join("vision/worker.py"));
            c.env(
                "AUTO_ROBOT_VISION_MODELS",
                self.source.join("resources/vision/models"),
            );
            return Ok(c);
        }
        let parent = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .parent()
            .unwrap()
            .to_path_buf();
        let mut paths = vec![
            parent.join("vision-worker.exe"),
            self.resource.join("vision-worker.exe"),
            self.resource.join("vision/vision-worker.exe"),
        ];
        if cfg!(debug_assertions) {
            paths.push(
                self.source
                    .join("vision/dist/vision-worker/vision-worker.exe"),
            );
        }
        let exe = paths
            .into_iter()
            .find(|p| p.is_file())
            .ok_or("视觉引擎尚未打包，请运行 prepare-vision 脚本或配置 AUTO_ROBOT_VISION_PYTHON")?;
        let mut c = Command::new(exe);
        let models = self.resource.join("vision/models");
        if models.is_dir() || !cfg!(debug_assertions) {
            c.env("AUTO_ROBOT_VISION_MODELS", models);
        } else {
            c.env(
                "AUTO_ROBOT_VISION_MODELS",
                self.source.join("resources/vision/models"),
            );
        }
        Ok(c)
    }
    fn spawn(&self) -> Result<Worker> {
        let mut command = self.command()?;
        util::hide(&mut command);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("启动视觉进程失败: {e}"))?;
        let input = child.stdin.take().ok_or("视觉 stdin 不可用")?;
        let output = child.stdout.take().ok_or("视觉 stdout 不可用")?;
        if let Some(stderr) = child.stderr.take() {
            thread::spawn(move || {
                for _ in BufReader::new(stderr)
                    .lines()
                    .map_while(std::result::Result::ok)
                {}
            });
        }
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Worker {
            child,
            input,
            output: rx,
        })
    }
    pub fn request(
        &self,
        mut request: Value,
        workers: usize,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value> {
        let cancelled = || cancelled() || self.exiting.load(Ordering::SeqCst);
        let slot = self.next.fetch_add(1, Ordering::Relaxed) % workers.clamp(1, 2);
        let mut guard = loop {
            if cancelled() {
                return Err("运行已停止".into());
            }
            match self.slots[slot].try_lock() {
                Ok(guard) => break guard,
                Err(std::sync::TryLockError::WouldBlock) => {
                    thread::sleep(Duration::from_millis(25))
                }
                Err(error) => return Err(error.to_string()),
            }
        };
        if cancelled() {
            return Err("运行已停止".into());
        }
        if guard.is_none() {
            *guard = Some(self.spawn()?);
        }
        let request_id = util::id();
        request["protocolVersion"] = json!(1);
        request["requestId"] = json!(request_id);
        let result = (|| {
            let worker = guard.as_mut().unwrap();
            writeln!(worker.input, "{request}").map_err(|e| format!("视觉进程写入失败: {e}"))?;
            worker.input.flush().map_err(|e| e.to_string())?;
            let start = Instant::now();
            loop {
                if cancelled() {
                    return Err("运行已停止".into());
                }
                if start.elapsed() > Duration::from_secs(45) {
                    return Err("视觉进程超时，已停止并将在下次请求重建".into());
                }
                match worker.output.recv_timeout(Duration::from_millis(50)) {
                    Ok(line) => {
                        let response: Value = serde_json::from_str(&line)
                            .map_err(|e| format!("视觉协议错误: {e}"))?;
                        if s(&response, "requestId") != request_id {
                            continue;
                        }
                        if response["ok"].as_bool() == Some(true) {
                            return Ok(response["result"].clone());
                        }
                        return Err(format!("识别失败: {}", s(&response, "error")));
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => return Err("视觉进程异常退出".into()),
                }
            }
        })();
        if result.is_err() {
            *guard = None;
        }
        result
    }
    pub fn shutdown(&self) {
        self.exiting.store(true, Ordering::SeqCst);
        for slot in &self.slots {
            if let Ok(mut w) = slot.lock() {
                *w = None;
            }
        }
    }
    pub fn locations(&self) -> Result<Value> {
        let command = self.command()?;
        let models = command
            .get_envs()
            .find(|(key, _)| *key == "AUTO_ROBOT_VISION_MODELS")
            .and_then(|(_, value)| value)
            .map(|v| v.to_string_lossy().to_string());
        Ok(json!({"executable":command.get_program().to_string_lossy(),"models":models}))
    }
}
