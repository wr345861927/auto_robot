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

    /// Requires an explicitly selected device. Injects one short tap near the
    /// bottom of the screen, then proves the session still delivers frames.
    #[test]
    #[ignore = "requires an explicitly selected connected Android device"]
    fn live_touch_injection() {
        let serial =
            std::env::var("AUTO_ROBOT_STREAM_DEVICE").expect("set AUTO_ROBOT_STREAM_DEVICE");
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let adb = source.join("resources/adb/adb.exe");
        let streams = Streams::new(source.join("resources"), source.clone());
        let result = (|| -> Result<()> {
            let frame = streams.frame(&serial, &adb, 15, || false)?;
            let width = frame["width"].as_u64().unwrap();
            let height = frame["height"].as_u64().unwrap();
            let point = json!({"operation":"touch","action":"down",
                "x":width / 2,"y":height * 3 / 4,"width":width,"height":height});
            let down = streams.touch(&serial, point)?;
            assert_eq!(down["width"].as_u64().unwrap(), width);
            let up = streams.touch(
                &serial,
                json!({"operation":"touch","action":"up",
                    "x":width / 2,"y":height * 3 / 4,"width":width,"height":height}),
            )?;
            eprintln!("live touch: down={down} up={up}");
            // A wrong preview size must be rejected, not injected elsewhere.
            let stale = streams.touch(
                &serial,
                json!({"operation":"touch","action":"down","x":1,"y":1,"width":720,"height":1280}),
            );
            assert!(stale.is_err(), "stale preview size was accepted");
            let after = streams.frame(&serial, &adb, 15, || false)?;
            assert!(after["width"].as_u64().unwrap() > 0);
            Ok(())
        })();
        streams.shutdown();
        result.expect("live touch injection");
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
    /// 当前实际执行的视频任务及其冻结帧率；暂停期间仍保留。
    active_run: Option<(String, u64)>,
    /// 当前任务首次取视频帧时使用的 ADB 路径；预览设置变化不能重启该任务会话。
    active_adb: Option<PathBuf>,
}
impl Slot {
    fn effective_fps(&self, requested: u64) -> Result<u64> {
        let fps = self.active_run.as_ref().map_or(requested, |(_, fps)| *fps);
        if !(1..=60).contains(&fps) {
            return Err("视频流帧率必须为 1–60 的整数".into());
        }
        Ok(fps)
    }
    fn effective_adb(&mut self, requested: &Path) -> PathBuf {
        if self.active_run.is_some() {
            self.active_adb
                .get_or_insert_with(|| requested.to_path_buf())
                .clone()
        } else {
            requested.to_path_buf()
        }
    }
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
    /// 仅在任务离开队列开始执行时登记，不触发设备连接或启动解码进程。
    pub fn begin_run(&self, serial: &str, run_id: &str, fps: u64) -> Result<()> {
        if serial.is_empty() || run_id.is_empty() || !(1..=60).contains(&fps) {
            return Err("视频任务设备、运行编号或帧率无效".into());
        }
        let slot = self
            .slots
            .lock()
            .map_err(|e| e.to_string())?
            .entry(serial.into())
            .or_default()
            .clone();
        let mut slot = slot.lock().map_err(|e| e.to_string())?;
        if self.exiting.load(Ordering::SeqCst) {
            return Err("应用正在退出".into());
        }
        if let Some((owner, owner_fps)) = &slot.active_run {
            return if owner == run_id && *owner_fps == fps {
                Ok(())
            } else {
                Err("设备已有视频任务使用中，不能更改运行帧率".into())
            };
        }
        slot.active_run = Some((run_id.into(), fps));
        // 新任务首次取帧时采用当时的请求路径，不继承上一任务或旧预览的路径。
        slot.active_adb = None;
        // 预览的旧失败不应阻止新任务按自己的配置重试。
        slot.failure = None;
        Ok(())
    }
    /// 预览优先读取设备当前任务的视频会话；没有会话时不创建空 slot。
    pub fn active_run_fps(&self, serial: &str) -> Result<Option<u64>> {
        let slot = self
            .slots
            .lock()
            .map_err(|e| e.to_string())?
            .get(serial)
            .cloned();
        let Some(slot) = slot else {
            return Ok(None);
        };
        let fps = slot
            .lock()
            .map_err(|e| e.to_string())?
            .active_run
            .as_ref()
            .map(|(_, fps)| *fps);
        Ok(fps)
    }
    /// 只释放匹配的任务；保留会话供预览复用，避免截图任务影响独立预览。
    pub fn end_run(&self, serial: &str, run_id: &str) {
        let slot = self
            .slots
            .lock()
            .ok()
            .and_then(|slots| slots.get(serial).cloned());
        if let Some(slot) = slot {
            // 即使执行线程发生 panic，仍清除其所有权，不能永久锁住帧率。
            let mut slot = slot.lock().unwrap_or_else(|error| error.into_inner());
            if slot
                .active_run
                .as_ref()
                .is_some_and(|(owner, _)| owner == run_id)
            {
                slot.active_run = None;
                slot.active_adb = None;
                slot.failure = None;
            }
        }
    }
    /// 在独立会话表中检查策略隔离；不启动 worker、不连接设备，不改变现有预览。
    pub fn check_policy_isolation(&self) -> Result<Value> {
        let streams = Self::new(self.resource.clone(), self.source.clone());
        let serial = format!("policy-check-{}", util::id());
        let slot = Arc::new(Mutex::new(Slot::default()));
        streams
            .slots
            .lock()
            .map_err(|e| e.to_string())?
            .insert(serial.clone(), slot.clone());
        let result = (|| -> Result<Value> {
            // 排队和截图任务不会调用 begin_run，预览仍采用自己的请求帧率。
            let missing_owner = streams.active_run_fps("missing-policy-device")?;
            let slot_count = streams.slots.lock().map_err(|e| e.to_string())?.len();
            if missing_owner.is_some()
                || slot_count != 1
                || streams.active_run_fps(&serial)?.is_some()
            {
                return Err("查询未运行设备时意外创建会话或获得任务帧率".into());
            }
            {
                let state = slot.lock().map_err(|e| e.to_string())?;
                if state.active_run.is_some() || state.effective_fps(9)? != 9 {
                    return Err("排队任务或截图任务意外接管视频预览".into());
                }
            }
            streams.begin_run(&serial, "active-video", 24)?;
            if streams.active_run_fps(&serial)? != Some(24) {
                return Err("预览无法读取当前运行任务的视频帧率".into());
            }
            {
                let mut state = slot.lock().map_err(|e| e.to_string())?;
                if state.effective_fps(9)? != 24 || state.effective_fps(60)? != 24 {
                    return Err("预览帧率覆盖了运行任务的冻结帧率".into());
                }
                if state.effective_adb(Path::new("first-adb")) != Path::new("first-adb")
                    || state.effective_adb(Path::new("changed-adb")) != Path::new("first-adb")
                {
                    return Err("全局 ADB 设置改变了活动任务的视频会话路径".into());
                }
                state.failure = Some((Instant::now(), "policy-check-sentinel".into()));
            }
            streams.reset_idle();
            let same_slot = streams
                .slots
                .lock()
                .map_err(|e| e.to_string())?
                .get(&serial)
                .is_some_and(|current| Arc::ptr_eq(current, &slot));
            {
                let state = slot.lock().map_err(|e| e.to_string())?;
                if !same_slot || state.effective_fps(15)? != 24 || state.failure.is_none() {
                    return Err("全局预览设置重置了活动任务或替换了会话锁".into());
                }
            }
            streams.begin_run(&serial, "active-video", 24)?;
            if streams.begin_run(&serial, "queued-video", 30).is_ok()
                || streams.begin_run(&serial, "active-video", 30).is_ok()
            {
                return Err("活动任务的所有权或帧率被其他任务覆盖".into());
            }
            streams.end_run(&serial, "queued-video");
            if streams.active_run_fps(&serial)? != Some(24)
                || slot.lock().map_err(|e| e.to_string())?.effective_fps(15)? != 24
            {
                return Err("其他任务结束时错误释放了活动视频任务".into());
            }
            streams.end_run(&serial, "active-video");
            if streams.active_run_fps(&serial)?.is_some() {
                return Err("任务结束后预览仍读取了已释放的运行帧率".into());
            }
            {
                let mut state = slot.lock().map_err(|e| e.to_string())?;
                if state.active_run.is_some() || state.effective_fps(15)? != 15 {
                    return Err("视频任务结束后预览未恢复自身帧率".into());
                }
                if state.effective_adb(Path::new("changed-adb")) != Path::new("changed-adb") {
                    return Err("任务结束后预览未采用更新的 ADB 路径".into());
                }
                state.failure = Some((Instant::now(), "idle-check-sentinel".into()));
            }
            streams.reset_idle();
            {
                let state = slot.lock().map_err(|e| e.to_string())?;
                if state.failure.is_some() || state.worker.is_some() {
                    return Err("空闲会话未重置或离线检查意外启动视频进程".into());
                }
            }
            streams.begin_run(&serial, "next-video", 30)?;
            if slot
                .lock()
                .map_err(|e| e.to_string())?
                .effective_adb(Path::new("next-adb"))
                != Path::new("next-adb")
            {
                return Err("后续任务继承了前一任务冻结的 ADB 路径".into());
            }
            streams.end_run(&serial, "next-video");
            Ok(json!({"ok":true,"queuedAndScreenshotDoNotOwnStream":true,
                "ownerFps":24,"previewFpsBefore":9,"previewFpsAfter":15,
                "activeResetPreservesSlot":true,"wrongRunCannotRelease":true,
                "idleResetClearsFailure":true,"activeAdbPathFrozen":true,
                "nextRunAdoptsNewAdb":true,"previewReadsActiveRun":true,
                "idlePreviewQueryDoesNotCreateSlot":true,"noDeviceInput":true}))
        })();
        // 仅删除该检查自己创建且从未启动 worker 的独立 slot。
        let mut slots = streams.slots.lock().map_err(|e| e.to_string())?;
        if !slots
            .get(&serial)
            .is_some_and(|current| Arc::ptr_eq(current, &slot))
            || slot.lock().map_err(|e| e.to_string())?.worker.is_some()
        {
            return Err("离线视频策略检查的会话状态异常".into());
        }
        slots.remove(&serial);
        result
    }
    pub(crate) fn worker_command(&self) -> Result<Command> {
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
        command.env("PYTHONIOENCODING", "utf-8");
        util::hide(&mut command);
        Ok(command)
    }
    pub(crate) fn command(
        &self,
        serial: &str,
        adb: &Path,
        fps: u64,
        requires_video: bool,
    ) -> Result<Command> {
        let packaged = self.resource.join("stream/scrcpy-server-v3.3.4");
        let server = if packaged.is_file() || !cfg!(debug_assertions) {
            packaged
        } else {
            self.source.join("resources/stream/scrcpy-server-v3.3.4")
        };
        if requires_video && !server.is_file() {
            return Err("视频流组件缺失，请重新安装或运行 build-stream.ps1".into());
        }
        let mut command = self.worker_command()?;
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
        if let Some(path) = trace_path() {
            command.env("AUTO_ROBOT_STREAM_LOG", path);
        }
        trace(
            "spawn",
            json!({"program":command.get_program().to_string_lossy(),"args":command.get_args().map(|v|v.to_string_lossy().into_owned()).collect::<Vec<_>>()}),
        );
        Ok(command)
    }
    fn spawn(&self, serial: &str, adb: &Path, fps: u64) -> Result<Worker> {
        let mut child = self
            .command(serial, adb, fps, true)?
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
        timeout: Duration,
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
        let deadline = Instant::now() + timeout;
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
        if cancelled() {
            return Err("视频取屏已取消".into());
        }
        // 必须在取得同一 slot 锁之后读取所有者；预览请求不能重启任务的视频帧率。
        let fps = slot.effective_fps(fps)?;
        let adb = slot.effective_adb(adb);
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
                slot.worker = Some(self.spawn(serial, &adb, fps)?);
            }
            Self::exchange(
                slot.worker.as_mut().unwrap(),
                json!({"operation":"frame","timeoutMs":if restart { 12000 } else { 3000 }}),
                Duration::from_secs(13),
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
    /// Inject one touch event into the live video session.
    ///
    /// Input is answered by the helper's request reader, not by its frame loop,
    /// so it never spawns or restarts a session. The session slot is shared with
    /// frame requests, so a concurrent frame is waited for briefly instead of
    /// failing an in-progress drag.
    pub fn touch(&self, serial: &str, request: Value) -> Result<Value> {
        if self.exiting.load(Ordering::SeqCst) {
            return Err("应用正在退出".into());
        }
        let slot = self
            .slots
            .lock()
            .map_err(|e| e.to_string())?
            .entry(serial.into())
            .or_default()
            .clone();
        let deadline = Instant::now() + Duration::from_millis(600);
        let mut slot = loop {
            if self.exiting.load(Ordering::SeqCst) {
                return Err("应用正在退出".into());
            }
            match slot.try_lock() {
                Ok(slot) => break slot,
                Err(std::sync::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(std::sync::TryLockError::WouldBlock) => {
                    return Err("视频流正忙，请稍后重试".into())
                }
                Err(e) => return Err(e.to_string()),
            }
        };
        let dead = match slot.worker.as_mut() {
            Some(worker) => match worker.child.as_mut() {
                Some(child) => child.try_wait().map_err(|e| e.to_string())?.is_some(),
                None => true,
            },
            None => return Err("视频流未就绪，请等待预览刷新后重试".into()),
        };
        if dead {
            slot.worker = None;
            return Err("视频流已退出，请等待预览重新连接".into());
        }
        Self::exchange(
            slot.worker.as_mut().unwrap(),
            request,
            Duration::from_secs(4),
            || self.exiting.load(Ordering::SeqCst),
        )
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
                    if Self::exchange(
                        worker,
                        json!({"operation":"invalidate"}),
                        Duration::from_secs(13),
                        || self.exiting.load(Ordering::SeqCst),
                    )
                    .is_err()
                    {
                        slot.worker = None;
                    }
                }
            }
        }
    }
    /// 全局预览设置变更只重置空闲会话；保留 slot，防止并发请求创建第二份会话。
    pub fn reset_idle(&self) {
        let slots = self
            .slots
            .lock()
            .map(|slots| slots.values().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        for slot in slots {
            if let Ok(mut slot) = slot.lock() {
                if slot.active_run.is_none() {
                    slot.worker = None;
                    slot.failure = None;
                }
            }
        }
    }
    pub fn reset(&self) {
        let slots = self
            .slots
            .lock()
            .map(|slots| slots.values().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        for slot in slots {
            let mut slot = slot.lock().unwrap_or_else(|error| error.into_inner());
            slot.worker = None;
            slot.failure = None;
            slot.active_run = None;
            slot.active_adb = None;
        }
    }
    pub fn shutdown(&self) {
        self.exiting.store(true, Ordering::SeqCst);
        self.reset();
    }
}
