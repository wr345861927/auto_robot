//! Per-device scrcpy sessions. Video transport never holds the ADB command mutex.
use crate::util::{self, s, Result};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

fn trace_path() -> Option<PathBuf> {
    std::env::var_os("AUTO_ROBOT_STREAM_LOG")
        .map(PathBuf::from)
        .or_else(|| {
            cfg!(debug_assertions).then(|| std::env::temp_dir().join("auto-robot-stream.log"))
        })
}

fn trace(event: &str, details: Value) {
    static LOG_LOCK: Mutex<()> = Mutex::new(());
    if let Some(path) = trace_path() {
        let Ok(_guard) = LOG_LOCK.lock() else {
            return;
        };
        if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 5 * 1024 * 1024) {
            if std::fs::rename(&path, path.with_extension("previous.log")).is_err() {
                let _ = std::fs::write(&path, []);
            }
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(
                file,
                "{}",
                json!({"at":util::now(),"event":event,"details":details})
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an explicitly selected connected Android device"]
    fn live_video_transport() {
        let serial =
            std::env::var("AUTO_ROBOT_STREAM_DEVICE").expect("set AUTO_ROBOT_STREAM_DEVICE");
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let streams = Streams::new(source.join("resources"), source.clone());
        let result = (|| -> Result<Value> {
            let mut last = Value::Null;
            for _ in 0..20 {
                last =
                    streams.frame(&serial, &source.join("resources/adb/adb.exe"), 15, || false)?;
                thread::sleep(Duration::from_millis(500));
            }
            Ok(last)
        })();
        streams.shutdown();
        let frame = result.expect("live video frame");
        assert!(frame["width"].as_u64().unwrap() > 0);
        eprintln!(
            "live frame: sequence={} size={}x{}",
            frame["sequence"], frame["width"], frame["height"]
        );
    }
}

struct Worker {
    child: Option<Child>,
    input: Option<ChildStdin>,
    output: mpsc::Receiver<String>,
    fps: u64,
    adb: PathBuf,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.input.take(); // EOF asks the helper to close the socket and remove its tunnel.
        if let Some(mut child) = self.child.take() {
            thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(12);
                while Instant::now() < deadline {
                    if child.try_wait().ok().flatten().is_some() {
                        return;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                let _ = child.kill();
                let _ = child.wait();
            });
        }
    }
}
#[derive(Default)]
struct Slot {
    worker: Option<Worker>,
    failure: Option<(Instant, String)>,
}
pub struct Streams {
    slots: Mutex<HashMap<String, Arc<Mutex<Slot>>>>,
    resource: PathBuf,
    source: PathBuf,
    exiting: AtomicBool,
}
impl Streams {
    pub fn new(resource: PathBuf, source: PathBuf) -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
            resource,
            source,
            exiting: AtomicBool::new(false),
        }
    }
    fn spawn(&self, serial: &str, adb: &Path, fps: u64) -> Result<Worker> {
        let packaged = self.resource.join("stream/scrcpy-server-v3.3.4");
        let server = if packaged.is_file() || !cfg!(debug_assertions) {
            packaged
        } else {
            self.source.join("resources/stream/scrcpy-server-v3.3.4")
        };
        if !server.is_file() {
            return Err("视频流组件缺失，请重新安装或运行 build-stream.ps1".into());
        }
        let mut command = if let Some(python) = std::env::var_os("AUTO_ROBOT_STREAM_PYTHON") {
            let mut command = Command::new(python);
            command.arg(self.source.join("stream/worker.py"));
            command
        } else {
            let parent = std::env::current_exe().map_err(|e| e.to_string())?;
            let executable = parent.parent().unwrap().join("stream-worker.exe");
            let executable = if executable.is_file() || !cfg!(debug_assertions) {
                executable
            } else {
                self.source
                    .join("stream/dist/stream-worker/stream-worker-x86_64-pc-windows-msvc.exe")
            };
            Command::new(executable)
        };
        command.args([
            "--adb",
            &adb.to_string_lossy(),
            "--serial",
            serial,
            "--server",
            &server.to_string_lossy(),
            "--fps",
            &fps.to_string(),
        ]);
        command.env("PYTHONIOENCODING", "utf-8");
        if let Some(path) = trace_path() {
            command.env("AUTO_ROBOT_STREAM_LOG", path);
        }
        trace(
            "spawn",
            json!({"program":command.get_program().to_string_lossy(),"args":command.get_args().map(|v|v.to_string_lossy().into_owned()).collect::<Vec<_>>()}),
        );
        util::hide(&mut command);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("启动视频解码器失败: {e}"))?;
        let input = child.stdin.take().ok_or("视频流 stdin 不可用")?;
        let stdout = child.stdout.take().ok_or("视频流 stdout 不可用")?;
        let stderr = child.stderr.take().ok_or("视频流 stderr 不可用")?;
        let pid = child.id();
        trace("spawned", json!({"pid":pid}));
        thread::spawn(move || {
            for line in BufReader::new(stderr)
                .lines()
                .map_while(std::result::Result::ok)
            {
                trace("worker_stderr", json!({"pid":pid,"message":line}));
            }
        });
        let (tx, output) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                match line {
                    Ok(line) => {
                        trace("stdout_line", json!({"pid":pid,"bytes":line.len()}));
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        trace("stdout_error", json!({"pid":pid,"error":error.to_string()}));
                        break;
                    }
                }
            }
        });
        Ok(Worker {
            child: Some(child),
            input: Some(input),
            output,
            fps,
            adb: adb.into(),
        })
    }
    fn exchange(
        worker: &mut Worker,
        request: Value,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value> {
        let id = util::id();
        let mut request = request;
        request["requestId"] = json!(id);
        let started = Instant::now();
        trace(
            "request",
            json!({"pid":worker.child.as_ref().map(Child::id),"request":request}),
        );
        let input = worker.input.as_mut().ok_or("视频流已关闭")?;
        writeln!(input, "{request}").map_err(|e| e.to_string())?;
        input.flush().map_err(|e| e.to_string())?;
        trace(
            "sent",
            json!({"id":id,"elapsedMs":started.elapsed().as_millis()}),
        );
        let deadline = Instant::now() + Duration::from_secs(13);
        loop {
            if cancelled() {
                return Err("视频取屏已取消".into());
            }
            if Instant::now() > deadline {
                let status = worker
                    .child
                    .as_mut()
                    .map(|child| format!("{:?}", child.try_wait()));
                trace(
                    "timeout",
                    json!({"id":id,"elapsedMs":started.elapsed().as_millis(),"status":status}),
                );
                return Err("视频取屏超时".into());
            }
            match worker.output.recv_timeout(Duration::from_millis(30)) {
                Ok(line) => {
                    let response: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
                    trace(
                        "response",
                        json!({"id":id,"responseId":response["requestId"],"ok":response["ok"],"error":response["error"],"elapsedMs":started.elapsed().as_millis()}),
                    );
                    if s(&response, "requestId").is_empty() {
                        return Err(format!(
                            "视频进程响应缺少请求编号：{}",
                            s(&response, "error")
                        ));
                    }
                    if s(&response, "requestId") != id {
                        continue;
                    }
                    return if response["ok"] == true {
                        Ok(response["result"].clone())
                    } else {
                        Err(s(&response, "error").into())
                    };
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return Err("视频解码器已退出，将自动重连".into()),
            }
        }
    }
    pub fn frame(
        &self,
        serial: &str,
        adb: &Path,
        fps: u64,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value> {
        let cancelled = || cancelled() || self.exiting.load(Ordering::SeqCst);
        if cancelled() {
            return Err("视频取屏已取消".into());
        }
        let slot = self
            .slots
            .lock()
            .map_err(|e| e.to_string())?
            .entry(serial.into())
            .or_default()
            .clone();
        let mut slot = loop {
            if cancelled() {
                return Err("视频取屏已取消".into());
            }
            match slot.try_lock() {
                Ok(slot) => break slot,
                Err(std::sync::TryLockError::WouldBlock) => {
                    thread::sleep(Duration::from_millis(20))
                }
                Err(e) => return Err(e.to_string()),
            }
        };
        if let Some((at, error)) = &slot.failure {
            if at.elapsed() < Duration::from_secs(10) {
                return Err(error.clone());
            }
        }
        let result = (|| {
            let restart = match slot.worker.as_mut() {
                Some(worker) => {
                    worker.fps != fps
                        || worker.adb != adb
                        || worker
                            .child
                            .as_mut()
                            .unwrap()
                            .try_wait()
                            .map_err(|e| e.to_string())?
                            .is_some()
                }
                None => true,
            };
            if restart {
                slot.worker = None;
                slot.worker = Some(self.spawn(serial, adb, fps)?);
            }
            Self::exchange(
                slot.worker.as_mut().unwrap(),
                json!({"operation":"frame","timeoutMs":if restart { 12000 } else { 3000 }}),
                &cancelled,
            )
        })();
        if let Err(error) = &result {
            slot.worker = None;
            slot.failure = if cancelled() {
                None
            } else {
                Some((Instant::now(), error.clone()))
            };
        } else {
            slot.failure = None;
        }
        result
    }
    pub fn invalidate(&self, serial: &str) {
        let slot = self
            .slots
            .lock()
            .ok()
            .and_then(|slots| slots.get(serial).cloned());
        if let Some(slot) = slot {
            if let Ok(mut slot) = slot.lock() {
                if let Some(worker) = slot.worker.as_mut() {
                    if Self::exchange(worker, json!({"operation":"invalidate"}), || {
                        self.exiting.load(Ordering::SeqCst)
                    })
                    .is_err()
                    {
                        slot.worker = None;
                    }
                }
            }
        }
    }
    pub fn stop(&self, serial: &str) {
        if let Ok(mut slots) = self.slots.lock() {
            slots.remove(serial);
        }
    }
    pub fn reset(&self) {
        if let Ok(mut slots) = self.slots.lock() {
            slots.clear();
        }
    }
    pub fn shutdown(&self) {
        self.exiting.store(true, Ordering::SeqCst);
        self.reset();
    }
}
