use crate::{
    core::Core,
    expression,
    util::{self, arr, b, n, s, Result},
    validation,
};
use serde_json::{json, Value};
#[path = "parallel_check.rs"]
mod parallel_check;
pub fn check_parallel(core: &Core) -> Result<Value> {
    parallel_check::run(core)
}
use std::{
    collections::{HashMap, HashSet},
    fs,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
pub struct Control {
    pub stop: AtomicBool,
    pub disconnected: AtomicBool,
    pub paused: AtomicBool,
    pub permits: AtomicUsize,
    pub refresh: AtomicBool,
    pub shared: Arc<crate::parallel::Shared>,
}
impl Control {
    fn new(step: bool) -> Self {
        Self {
            stop: AtomicBool::new(false),
            disconnected: AtomicBool::new(false),
            paused: AtomicBool::new(step),
            permits: AtomicUsize::new(if step { 1 } else { 0 }),
            refresh: AtomicBool::new(false),
            shared: Arc::new(crate::parallel::Shared::default()),
        }
    }
}
pub struct Job {
    pub id: String,
    pub serial: String,
    pub task_id: String,
    pub tasks: HashMap<String, Value>,
    pub assets: HashMap<String, Value>,
    /// 根任务入队时冻结的取屏方式；子流程和并行分支共同使用。
    pub capture_policy: Value,
    pub control: Arc<Control>,
}
/// 旧任务沿用当前设置；显式任务策略必须完整，不能被接收端设置补全。
pub fn resolve_capture_policy(task: &Value, settings: &Value) -> Result<Value> {
    let fallback;
    let policy = match task.get("capturePolicy").filter(|value| !value.is_null()) {
        Some(policy) => policy,
        None => {
            fallback = json!({
                "screenSource": settings.get("screenSource").cloned().unwrap_or_else(|| json!("screenshot")),
                "streamFps": settings.get("streamFps").cloned().unwrap_or_else(|| json!(10))
            });
            &fallback
        }
    };
    let fps = n(policy, "streamFps", f64::NAN);
    if !policy.is_object()
        || !["screenshot", "video"].contains(&s(policy, "screenSource"))
        || !fps.is_finite()
        || fps.fract() != 0.0
        || !(1.0..=60.0).contains(&fps)
    {
        return Err("任务取屏策略必须指定截图或视频流，帧率必须为 1–60 的整数".into());
    }
    Ok(json!({"screenSource":s(policy,"screenSource"),"streamFps":fps as u64}))
}

/// 无设备诊断：复用正式策略解析，验证旧任务冻结、包内策略优先和非法字段拒绝。
pub fn check_capture_policy(core: &Core) -> Result<Value> {
    let mut settings = json!({"screenSource":"video","streamFps":24});
    let frozen = resolve_capture_policy(&json!({}), &settings)?;
    settings["screenSource"] = json!("screenshot");
    settings["streamFps"] = json!(6);
    if frozen != json!({"screenSource":"video","streamFps":24}) {
        return Err("旧任务入队后的取屏策略未保持冻结".into());
    }
    let task = json!({"capturePolicy":{"screenSource":"video","streamFps":18}});
    if resolve_capture_policy(&task, &settings)? != task["capturePolicy"] {
        return Err("接收端设置覆盖了任务包的取屏策略".into());
    }
    if resolve_capture_policy(&json!({}), &json!({}))?
        != json!({"screenSource":"screenshot","streamFps":10})
    {
        return Err("旧任务缺省取屏策略不兼容".into());
    }
    let invalid = [
        json!(false),
        json!({}),
        json!({"screenSource":"video"}),
        json!({"streamFps":24}),
        json!({"screenSource":"unknown","streamFps":24}),
        json!({"screenSource":"video","streamFps":0}),
        json!({"screenSource":"video","streamFps":61}),
        json!({"screenSource":"video","streamFps":1.5}),
        json!({"screenSource":"video","streamFps":"24"}),
        json!({"screenSource":"video","streamFps":null}),
    ];
    for policy in &invalid {
        if resolve_capture_policy(&json!({"capturePolicy":policy}), &settings).is_ok() {
            return Err(format!("非法取屏策略被接受: {policy}"));
        }
    }
    let orientation_transition = check_orientation_transition(core)?;
    Ok(
        json!({"ok":true,"legacyFrozen":frozen,"explicitPolicy":task["capturePolicy"],
        "receiverSettingsIgnored":true,"invalidPoliciesRejected":invalid.len(),
        "orientationTransition":orientation_transition,"noDeviceInput":true}),
    )
}

/// 直接检查运行时接收帧和使用参考方向的边界，不调用截图、识别或设备输入。
fn check_orientation_transition(core: &Core) -> Result<Value> {
    let root = json!({"id":"orientation-diagnostic","variables":{},
        "calibration":{"width":1920,"height":1080},
        "limits":{"maxDurationSecs":30,"maxSteps":10}});
    let job = Job {
        id: util::id(),
        serial: "orientation-diagnostic-no-device".into(),
        task_id: "orientation-diagnostic".into(),
        tasks: HashMap::from([("orientation-diagnostic".into(), root.clone())]),
        assets: HashMap::new(),
        capture_policy: json!({"screenSource":"screenshot","streamFps":10}),
        control: Arc::new(Control::new(false)),
    };
    let mut context = Context {
        core,
        job: &job,
        root,
        variables: json!({}),
        locators: HashMap::new(),
        table_layouts: HashMap::new(),
        writes: HashSet::new(),
        started: Instant::now(),
        key: "main".into(),
        branch_name: String::new(),
        task_id: job.task_id.clone(),
        node_id: "orientation-transition".into(),
        revision: 0,
        group: None,
        frame: None,
        shared_frame: Arc::new(Mutex::new(None)),
        action_sent: false,
    };
    let result = (|| -> Result<Value> {
        let portrait = json!({"id":"portrait-transition","width":1080,"height":1920});
        let accepted = context.accept_frame(portrait.clone())?;
        if accepted != portrait || context.frame.as_ref() != Some(&portrait) {
            return Err("启动应用期间的异向截图未被运行时接收".into());
        }
        let current = context.frame.as_ref().ok_or("过渡截图没有写入运行上下文")?;
        if context.ensure_reference_orientation(current).is_ok() {
            return Err("识别或坐标操作错误接受了异向过渡画面".into());
        }
        let landscape = json!({"id":"landscape-ready","width":2400,"height":1080});
        context.accept_frame(landscape.clone())?;
        let current = context
            .frame
            .as_ref()
            .ok_or("转屏后的截图没有写入运行上下文")?;
        context.ensure_reference_orientation(current)?;
        if current != &landscape
            || context
                .shared_frame
                .lock()
                .map_err(|e| e.to_string())?
                .as_ref()
                .map(|(_, frame)| frame)
                != Some(&landscape)
        {
            return Err("转屏后的当前截图或共享截图没有更新".into());
        }
        Ok(
            json!({"transitionFrameAccepted":true,"referenceOperationRejected":true,
            "sameOrientationNewResolutionAccepted":true,"sharedFrameUpdated":true,
            "reference":[1920,1080],"transition":[1080,1920],"ready":[2400,1080],"noDeviceInput":true}),
        )
    })();
    // 仅清理该诊断生成的日志；Job 未加入运行队列、设备所有权或运行记录。
    core.store.clear_run_logs(&job.id)?;
    result
}

struct VideoRunGuard<'a> {
    streams: &'a crate::stream::Streams,
    serial: &'a str,
    run_id: &'a str,
}
impl Drop for VideoRunGuard<'_> {
    fn drop(&mut self) {
        self.streams.end_run(self.serial, self.run_id);
    }
}
/// 运行前校验：任务闭包内引用的每个素材都必须已校准。
/// 导入任务包时已按此规则沿用或降级校准记录，这里保持同一判定。
pub(crate) fn ensure_assets_calibrated(
    asset_ids: &HashSet<String>,
    assets: &HashMap<String, Value>,
) -> Result<()> {
    for asset_id in asset_ids {
        let asset = assets.get(asset_id).ok_or("素材不存在")?;
        if !b(asset, "calibrated") || s(asset, "verifiedAt").is_empty() {
            return Err(format!(
                "素材「{}」尚未校准，请在素材库使用真实设备截图验证匹配",
                crate::assets::label(asset)
            ));
        }
    }
    Ok(())
}
pub fn start(core: &Arc<Core>, task_id: &str, serial: &str, step: bool) -> Result<String> {
    if core.exiting.load(Ordering::SeqCst) {
        return Err("应用正在退出".into());
    }
    if serial.is_empty() {
        return Err("请选择设备".into());
    }
    if !core
        .adb()
        .connected(serial, || core.exiting.load(Ordering::SeqCst))?
    {
        return Err("设备尚未连接或没有调试授权".into());
    }
    let (all_tasks, all_assets) = validation::maps(core)?;
    let closure = validation::closure(task_id, &all_tasks)?;
    let mut tasks = HashMap::new();
    let mut asset_ids = HashSet::new();
    for id in closure {
        let task = all_tasks.get(&id).unwrap();
        let errors = validation::task_errors(task, &all_tasks, &all_assets);
        if !errors.is_empty() {
            return Err(format!("{}: {}", s(task, "name"), errors.join("；")));
        }
        for node in arr(task, "nodes") {
            asset_ids.extend(validation::expanded_ids(&node["params"], &all_assets));
        }
        tasks.insert(id, task.clone());
    }
    ensure_assets_calibrated(&asset_ids, &all_assets)?;
    let root = tasks.get(task_id).unwrap();
    let capture_policy = resolve_capture_policy(root, &core.settings())?;
    for task in tasks.values() {
        if task["calibration"].is_object()
            && root["calibration"].is_object()
            && task["calibration"] != root["calibration"]
        {
            return Err(format!(
                "子流程「{}」与根任务的校准分辨率不一致，请在同一设备上重新校准",
                s(task, "name")
            ));
        }
        if arr(task, "nodes").iter().any(|node| {
            let p = &node["params"];
            s(node, "type") == "ocr"
                || s(node, "type") == "match" && p["roi"].is_object()
                || s(node, "type") == "swipe"
                || ["click", "longPress"].contains(&s(node, "type")) && p.get("x").is_some()
        }) && (!root["calibration"].is_object()
            || n(&root["calibration"], "width", 0.0) <= 0.0
            || n(&root["calibration"], "height", 0.0) <= 0.0)
        {
            return Err("含 OCR 区域或固定坐标的任务需先在编辑器校准屏幕尺寸".into());
        }
        for node in arr(task, "nodes") {
            let a = &node["params"]["adaptation"];
            if s(a, "mode") == "anchor"
                && (a["referenceWidth"] != root["calibration"]["width"]
                    || a["referenceHeight"] != root["calibration"]["height"])
            {
                return Err(format!(
                    "{}: 图片锚点参考尺寸与根任务不一致",
                    s(&node, "label")
                ));
            }
            if s(&node, "type") == "ocr"
                || s(&node, "type") == "match" && node["params"]["roi"].is_object()
            {
                crate::core::rect_bounds(
                    &node["params"]["roi"],
                    n(&root["calibration"], "width", 0.0) as u32,
                    n(&root["calibration"], "height", 0.0) as u32,
                )
                .map_err(|e| format!("{}: OCR 区域需要校准: {e}", s(&node, "label")))?;
            }
        }
    }
    // Hold the same gate as verification until the job owns the device.
    let verification = core.verification.device.lock().map_err(|e| e.to_string())?;
    if verification.as_deref() == Some(serial) {
        return Err("该设备正在验证素材，请结束验证后再运行任务".into());
    }
    let id = util::id();
    let directory = core.data.join("runs").join(&id);
    util::mkdir(&directory.join("assets"))?;
    let mut assets = HashMap::new();
    for asset_id in asset_ids {
        let mut asset = all_assets.get(&asset_id).unwrap().clone();
        let target = directory.join("assets").join(format!("{}.png", util::id()));
        fs::copy(s(&asset, "path"), &target).map_err(|e| format!("冻结运行素材失败: {e}"))?;
        asset["path"] = json!(target);
        assets.insert(asset_id, asset);
    }
    util::write_json(
        &directory.join("snapshot.json"),
        &json!({"schemaVersion":1,"taskId":task_id,"tasks":tasks,"assets":assets,"capturePolicy":capture_policy}),
    )?;
    let control = Arc::new(Control::new(step));
    let run = json!({"id":id,"taskId":task_id,"taskName":s(root,"name"),"deviceSerial":serial,"status":"queued","startedAt":util::now(),"steps":0,"capturePolicy":capture_policy});
    core.store.put("run", &id, &run)?;
    core.emit("run-updated", run);
    core.controls
        .lock()
        .map_err(|e| e.to_string())?
        .insert(id.clone(), control.clone());
    let job = Job {
        id: id.clone(),
        serial: serial.into(),
        task_id: task_id.into(),
        tasks,
        assets,
        capture_policy,
        control,
    };
    let mut active = core.active.lock().map_err(|e| e.to_string())?;
    core.queues
        .lock()
        .map_err(|e| e.to_string())?
        .entry(serial.into())
        .or_default()
        .push_back(job);
    if active.insert(serial.into()) {
        let core = core.clone();
        let serial = serial.to_string();
        thread::spawn(move || device_loop(core, serial));
    }
    Ok(id)
}
fn device_loop(core: Arc<Core>, serial: String) {
    loop {
        let job = {
            let mut active = core.active.lock().unwrap();
            let mut queues = core.queues.lock().unwrap();
            match queues.get_mut(&serial).and_then(|q| q.pop_front()) {
                Some(job) => job,
                None => {
                    active.remove(&serial);
                    return;
                }
            }
        };
        if job.control.stop.load(Ordering::SeqCst) {
            let _ = core.update_run(
                &job.id,
                json!({"status":"stopped","finishedAt":util::now()}),
            );
            core.controls.lock().unwrap().remove(&job.id);
            continue;
        }
        let video_run = if s(&job.capture_policy, "screenSource") == "video" {
            if let Err(error) = core.streams.begin_run(
                &job.serial,
                &job.id,
                n(&job.capture_policy, "streamFps", 10.0) as u64,
            ) {
                let _ = core.update_run(
                    &job.id,
                    json!({"status":"failed","error":error,"finishedAt":util::now()}),
                );
                core.controls.lock().unwrap().remove(&job.id);
                continue;
            }
            Some(VideoRunGuard {
                streams: &core.streams,
                serial: &job.serial,
                run_id: &job.id,
            })
        } else {
            None
        };
        let _ = core.update_run(&job.id, json!({"status":"running","startedAt":util::now()}));
        let monitor_done = Arc::new(AtomicBool::new(false));
        let monitor_core = Arc::downgrade(&core);
        let monitor_control = job.control.clone();
        let monitor_serial = serial.clone();
        let monitor_finished = monitor_done.clone();
        // Detect unplugging even while the interpreter is waiting at a breakpoint.
        // get-state is an ADB host query and never sends an input to the device.
        thread::spawn(move || {
            while !monitor_finished.load(Ordering::SeqCst) {
                let Some(core) = monitor_core.upgrade() else {
                    break;
                };
                let cancelled = || {
                    monitor_finished.load(Ordering::SeqCst)
                        || monitor_control.stop.load(Ordering::SeqCst)
                        || core.exiting.load(Ordering::SeqCst)
                };
                if cancelled() {
                    break;
                }
                let connected = core.adb().connected(&monitor_serial, cancelled);
                if !cancelled() && !matches!(connected, Ok(true)) {
                    monitor_control.disconnected.store(true, Ordering::SeqCst);
                    break;
                }
                drop(core);
                for _ in 0..40 {
                    if monitor_finished.load(Ordering::SeqCst) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            }
        });
        let root = job.tasks.get(&job.task_id).unwrap().clone();
        let mut context = Context {
            core: &core,
            job: &job,
            variables: root["variables"].clone(),
            locators: HashMap::new(),
            table_layouts: HashMap::new(),
            writes: HashSet::new(),
            started: Instant::now(),
            key: "main".into(),
            branch_name: String::new(),
            task_id: job.task_id.clone(),
            node_id: String::new(),
            revision: 0,
            group: None,
            root,
            frame: None,
            shared_frame: Arc::new(Mutex::new(None)),
            action_sent: false,
        };
        if !context.variables.is_object() {
            context.variables = json!({});
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            context.execute(&job.task_id, 0)
        }));
        let outcome = match result {
            Ok(result) => result,
            Err(_) => Err("执行器出现内部错误，任务已终止".into()),
        };
        monitor_done.store(true, Ordering::SeqCst);
        drop(video_run);
        let stopped = job.control.stop.load(Ordering::SeqCst);
        let (status, error) = if stopped {
            ("stopped", Value::Null)
        } else if job.control.disconnected.load(Ordering::SeqCst) {
            (
                "failed",
                json!("设备连接已断开，任务终止；重连后请手动重新启动"),
            )
        } else {
            match outcome {
                Ok(()) => ("completed", Value::Null),
                Err(error) => ("failed", json!(error)),
            }
        };
        let _ = job.control.shared.finish(&core, &job.id, status);
        let _ = core.update_run(
            &job.id,
            json!({"status":status,"error":error,"finishedAt":util::now(),"steps":job.control.shared.steps.load(Ordering::SeqCst),"currentNodeIds":[],"currentNodeId":Value::Null}),
        );
        core.log(
            &job.id,
            if status == "failed" { "error" } else { "info" },
            None,
            &format!("运行结束: {status}"),
            json!({"variables":context.variables,"consumables":job.control.shared.consumables.load(Ordering::SeqCst)}),
        );
        core.controls.lock().unwrap().remove(&job.id);
    }
}
pub fn control(core: &Core, id: &str, action: &str) -> Result<()> {
    let ctrl = core
        .controls
        .lock()
        .map_err(|e| e.to_string())?
        .get(id)
        .cloned()
        .ok_or("运行已结束")?;
    let (action, branch) = action.split_once(':').unwrap_or((action, ""));
    if action == "step" {
        if s(&core.store.get("run", id)?, "status") != "paused" {
            return Err("请等待任务完全暂停后再单步".into());
        }
        ctrl.shared
            .check_step(if branch.is_empty() { "main" } else { branch })?;
        if !branch.is_empty() && !ctrl.shared.has_branch(branch) {
            return Err("请选择已暂停的分支".into());
        }
        *ctrl.shared.target.lock().map_err(|e| e.to_string())? = if branch.is_empty() {
            "main".into()
        } else {
            branch.into()
        };
    }
    match action {
        "pause" => {
            ctrl.paused.store(true, Ordering::SeqCst);
            ctrl.permits.store(0, Ordering::SeqCst);
            ctrl.refresh.store(true, Ordering::SeqCst);
            ctrl.shared.revision.fetch_add(1, Ordering::SeqCst);
        }
        "resume" => {
            ctrl.refresh.store(true, Ordering::SeqCst);
            ctrl.shared.revision.fetch_add(1, Ordering::SeqCst);
            ctrl.paused.store(false, Ordering::SeqCst);
        }
        "step" => {
            ctrl.refresh.store(true, Ordering::SeqCst);
            ctrl.paused.store(true, Ordering::SeqCst);
            ctrl.permits.store(1, Ordering::SeqCst);
        }
        "stop" => {
            ctrl.stop.store(true, Ordering::SeqCst);
            if s(&core.store.get("run", id)?, "status") == "queued" {
                core.update_run(id, json!({"status":"stopped","finishedAt":util::now()}))?;
            }
        }
        _ => return Err("未知运行操作".into()),
    }
    Ok(())
}
struct Context<'a> {
    core: &'a Core,
    job: &'a Job,
    root: Value,
    variables: Value,
    locators: HashMap<String, (String, Value)>,
    table_layouts: HashMap<(String, String), Value>,
    writes: HashSet<String>,
    started: Instant,
    key: String,
    branch_name: String,
    task_id: String,
    node_id: String,
    revision: u64,
    group: Option<Arc<Group>>,
    frame: Option<Value>,
    /// 本次运行及其并行分支共享的最近截图；版本号用于暂停、恢复后的失效检查。
    shared_frame: Arc<Mutex<Option<(u64, Value)>>>,
    action_sent: bool,
}
struct Group {
    cancelled: AtomicBool,
    handle_error: bool,
}
impl Context<'_> {
    fn activity(&self, status: &str) -> Result<()> {
        self.job.control.shared.activity(self.core, &self.job.id, &self.key,
            json!({"name":self.branch_name,"taskId":self.task_id,"nodeId":self.node_id,"status":status}),
            self.job.control.paused.load(Ordering::SeqCst))
    }
    fn interrupted(&self) -> bool {
        self.revision != self.job.control.shared.revision.load(Ordering::SeqCst)
    }
    fn io_cancelled(&self) -> bool {
        self.stopped() || self.interrupted()
    }
    fn lease(&self) -> Result<crate::parallel::DeviceLease> {
        let mut announced = false;
        loop {
            self.check()?;
            if self.interrupted() {
                return Err("操作已暂停".into());
            }
            if let Some(lease) = self.job.control.shared.lease(&self.key)? {
                self.activity("running")?;
                return Ok(lease);
            }
            if !announced {
                self.activity("waitingDevice")?;
                announced = true;
            }
            thread::sleep(Duration::from_millis(30));
        }
    }
    fn log(&self, level: &str, node: Option<&str>, message: &str, mut data: Value) {
        if !data.is_object() {
            data = json!({});
        }
        data["branchId"] = json!(self.key);
        data["branchName"] = json!(self.branch_name);
        data["taskId"] = json!(self.task_id);
        self.core.log(&self.job.id, level, node, message, data);
    }

    /// 记录阶段实际耗时，包括失败或中断前的耗时，保留任务和分支归属。
    fn timed<T>(&mut self, stage: &str, action: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let started = Instant::now();
        let result = action(self);
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let status = if result.is_ok() {
            "完成"
        } else {
            "失败或中断"
        };
        self.log(
            if result.is_ok() { "info" } else { "warn" },
            Some(&self.node_id),
            &format!("阶段 · {stage}：{elapsed_ms} ms（{status}）"),
            json!({"stage":stage,"elapsedMs":elapsed_ms,"success":result.is_ok(),"error":result.as_ref().err()}),
        );
        result
    }

    fn stopped(&self) -> bool {
        self.job.control.stop.load(Ordering::SeqCst)
            || self.job.control.disconnected.load(Ordering::SeqCst)
            || self.core.exiting.load(Ordering::SeqCst)
            || self
                .group
                .as_ref()
                .is_some_and(|g| g.cancelled.load(Ordering::SeqCst))
            || self
                .job
                .control
                .shared
                .fatal
                .lock()
                .map_or(true, |e| e.is_some())
    }
    fn check(&self) -> Result<()> {
        if let Some(error) = self
            .job
            .control
            .shared
            .fatal
            .lock()
            .map_err(|e| e.to_string())?
            .as_ref()
        {
            return Err(error.clone());
        }
        if self.job.control.disconnected.load(Ordering::SeqCst) {
            return Err("device offline: 设备连接已断开，任务终止；重连后请手动重新启动".into());
        }
        if self.stopped() {
            return Err("运行已停止".into());
        }
        if self.started.elapsed().as_secs_f64() > n(&self.root["limits"], "maxDurationSecs", 1800.0)
        {
            *self
                .job
                .control
                .shared
                .fatal
                .lock()
                .map_err(|e| e.to_string())? = Some("已达到任务最大运行时长".into());
            return Err("已达到任务最大运行时长".into());
        }
        if self.job.control.shared.steps.load(Ordering::SeqCst)
            > n(&self.root["limits"], "maxSteps", 10000.0) as u64
        {
            *self
                .job
                .control
                .shared
                .fatal
                .lock()
                .map_err(|e| e.to_string())? = Some("已达到任务最大步数".into());
            return Err("已达到任务最大步数".into());
        }
        Ok(())
    }
    fn gate(&mut self, breakpoint: bool, node: &str) -> Result<()> {
        self.node_id = node.into();
        if breakpoint {
            self.job.control.paused.store(true, Ordering::SeqCst);
            self.job.control.permits.store(0, Ordering::SeqCst);
            self.job
                .control
                .shared
                .revision
                .fetch_add(1, Ordering::SeqCst);
        }
        let mut announced = false;
        loop {
            self.check()?;
            if !self.job.control.paused.load(Ordering::SeqCst) {
                break;
            }
            let target = self
                .job
                .control
                .shared
                .target
                .lock()
                .map_err(|e| e.to_string())?;
            let selected = target.is_empty() && self.key == "main" || *target == self.key;
            if selected
                && self
                    .job
                    .control
                    .permits
                    .compare_exchange(1, 0, Ordering::SeqCst, Ordering::SeqCst)
                    .is_ok()
            {
                break;
            }
            drop(target);
            if !announced {
                self.activity("paused")?;
                announced = true;
            }
            thread::sleep(Duration::from_millis(30));
        }
        let revision = self.job.control.shared.revision.load(Ordering::SeqCst);
        if revision != self.revision {
            self.core.streams.invalidate(&self.job.serial);
        }
        self.revision = revision;
        self.frame = None;
        self.activity("running")?;
        Ok(())
    }
    fn capture(&mut self) -> Result<Value> {
        self.check()?;
        let _lease = self.lease()?;
        let frame = self
            .core
            .capture(&self.job.serial, || self.io_cancelled())?;
        self.log(
            "info",
            Some(&self.node_id),
            "取屏来源：ADB 截图",
            json!({"source":"adb","frameId":frame["id"]}),
        );
        self.accept_frame(frame)
    }
    fn accept_frame(&mut self, frame: Value) -> Result<Value> {
        if let Some(calibration) = self.root.get("calibration") {
            if !calibration.is_null()
                && (frame["width"] != calibration["width"]
                    || frame["height"] != calibration["height"])
            {
                // 启动应用、按键和截图允许经历转屏；参考方向在识别或坐标使用前检查。
                let is_orientation_change = (frame["width"].as_f64().unwrap_or(0.0)
                    > frame["height"].as_f64().unwrap_or(0.0))
                    != (calibration["width"].as_f64().unwrap_or(0.0)
                        > calibration["height"].as_f64().unwrap_or(0.0));
                self.log(
                    "warn",
                    Some(&self.node_id),
                    &format!(
                        "屏幕分辨率与任务校准不一致（当前 {}×{}，校准 {}×{}），识别或坐标操作前将检查参考方向并适配位置",
                        frame["width"], frame["height"], calibration["width"], calibration["height"]
                    ),
                    json!({"currentWidth": frame["width"], "currentHeight": frame["height"], "calibWidth": calibration["width"], "calibHeight": calibration["height"], "orientationChanged": is_orientation_change}),
                );
            }
        }
        self.check()?;
        if self.interrupted() {
            return Err("截图期间收到暂停或恢复请求，请重新截图".into());
        }
        self.frame = Some(frame.clone());
        *self.shared_frame.lock().map_err(|e| e.to_string())? =
            Some((self.revision, frame.clone()));
        Ok(frame)
    }
    fn ensure_reference_orientation(&self, frame: &Value) -> Result<()> {
        let calibration = &self.root["calibration"];
        let width = n(calibration, "width", 0.0);
        let height = n(calibration, "height", 0.0);
        if width > 0.0
            && height > 0.0
            && (width > height) != (n(frame, "width", 0.0) > n(frame, "height", 0.0))
        {
            return Err("屏幕方向与任务参考方向不同，请恢复方向后运行".into());
        }
        Ok(())
    }
    /// 根据节点设置获取屏幕；复用范围限定在当前运行，遵循设备独占和暂停版本。
    fn screen(&mut self, fresh: bool) -> Result<Value> {
        if !fresh {
            let _lease = self.lease()?;
            if s(&self.job.capture_policy, "screenSource") == "video" {
                let frame = self.core.current_screen_with_policy(
                    &self.job.serial,
                    &self.job.capture_policy,
                    || self.io_cancelled(),
                )?;
                if let Some(reason) = frame.get("fallbackReason") {
                    self.log(
                        "warn",
                        Some(&self.node_id),
                        &format!(
                            "视频流不可用，已回退 ADB 截图：{}",
                            reason.as_str().unwrap_or("未知原因")
                        ),
                        json!({"source":"adb","fallbackReason":reason}),
                    );
                } else {
                    self.log("info", Some(&self.node_id), &format!("取屏来源：视频流最新帧（帧龄 {} ms）", n(&frame,"ageMs",0.0)), json!({"source":"video","sequence":frame["sequence"],"capturedAt":frame["capturedAt"]}));
                }
                return self.accept_frame(frame);
            }
            let cached = self.shared_frame.lock().map_err(|e| e.to_string())?.clone();
            if let Some((revision, frame)) = cached {
                if revision == self.revision && std::path::Path::new(s(&frame, "path")).is_file() {
                    self.check()?;
                    if self.interrupted() {
                        return Err("复用截图期间收到暂停或恢复请求".into());
                    }
                    self.log("info", Some(&self.node_id), "取屏来源：当前缓存截图", json!({"source":"cache","frameId":frame["id"],"capturedAt":frame["capturedAt"]}));
                    self.frame = Some(frame.clone());
                    return Ok(frame);
                }
            }
            self.log(
                "info",
                Some(&self.node_id),
                "没有有效截图缓存，自动获取最新屏幕",
                json!({}),
            );
            // 保持设备执行权，避免并行分支同时发现缓存为空而重复补拍。
            return self.capture();
        }
        self.capture()
    }
    fn wait(&self, millis: u64) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(millis) {
            self.check()?;
            if self.interrupted() {
                return Err("等待期间收到暂停请求".into());
            }
            thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    }
    fn node_interval(&self, task: &Value) -> Result<()> {
        let duration =
            Duration::from_millis(n(task, "nodeIntervalMs", 0.0).clamp(0.0, 300000.0) as u64);
        let started = Instant::now();
        // 仅等待当前执行线程，不额外获取设备租约或视频流锁；暂停交由下一节点的 gate 处理，避免重放已完成节点。
        while started.elapsed() < duration {
            self.check()?;
            thread::sleep(
                duration
                    .saturating_sub(started.elapsed())
                    .min(Duration::from_millis(30)),
            );
        }
        Ok(())
    }
    fn detect(&mut self, kind: &str, p: &Value, fresh: bool) -> Result<Value> {
        if kind == "locate" {
            let frame = self.timed("控件定位前取屏", |context| context.screen(fresh))?;
            self.ensure_reference_orientation(&frame)?;
            let _lease = self.lease()?;
            let io = self.core.io_lock(&self.job.serial)?;
            let _guard = io.lock().map_err(|e| e.to_string())?;
            let nodes = self.timed("读取控件树", |context| {
                context.core.adb().ui(&context.job.serial)
            })?;
            drop(_guard);
            let field = match s(p, "field") {
                "text" => "text",
                "resourceId" => "resourceId",
                "contentDesc" => "contentDesc",
                _ => return Err("控件定位字段无效".into()),
            };
            let value = s(p, "value");
            if value.is_empty() {
                return Err("控件定位值不能为空".into());
            }
            let node = nodes.into_iter().find(|node| {
                if b(p, "contains") {
                    s(node, field).contains(value)
                } else {
                    s(node, field) == value
                }
            });
            return Ok(match node {
                Some(node) => json!({"found":true,"bounds":node["bounds"],"node":node}),
                None => {
                    json!({"found":false,"reason":"控件树没有匹配项；游戏页面可能未提供可访问控件"})
                }
            });
        }
        // 旧范围配置以原最大值作为固定匹配超时，不再随机抽取。
        let timeout = n(p, "timeoutMs", n(p, "timeoutMaxMs", 10000.0)).clamp(0.0, 300000.0) as u64;
        let start = Instant::now();
        let mut attempt = 0;
        loop {
            attempt += 1;
            let frame = self.timed(&format!("识别取屏（第 {attempt} 次）"), |context| {
                context.screen(fresh)
            })?;
            self.ensure_reference_orientation(&frame)?;
            let mut params = p.clone();
            if let Some(calib) = self.root.get("calibration") {
                if !calib.is_null() {
                    params["calibrationWidth"] = calib["width"].clone();
                    params["calibrationHeight"] = calib["height"].clone();
                    params["calibrationViewport"] = calib["viewport"].clone();
                    params["viewportMode"] = self.root["viewportMode"].clone();
                }
            }
            let label = match kind {
                "match" => "图片匹配",
                "smartOcr" => "智能识别",
                _ => "文字识别",
            };
            let result = self.timed(&format!("{label}（第 {attempt} 次）"), |context| {
                context
                    .core
                    .inspect(&frame, kind, &params, Some(&context.job.assets), || {
                        context.io_cancelled()
                    })
            })?;
            self.check()?;
            if self.interrupted() {
                return Err("识别期间收到暂停或恢复请求，请重新识别".into());
            }
            if (!fresh && s(&self.job.capture_policy, "screenSource") != "video")
                || kind != "match"
                || b(&result, "found")
                || start.elapsed() >= Duration::from_millis(timeout)
            {
                return Ok(result);
            }
            self.timed("未匹配到图片，轮询等待", |context| {
                context.wait(n(p, "pollIntervalMs", 1000.0).clamp(100.0, 60000.0) as u64)
            })?;
        }
    }
    fn execute(&mut self, task_id: &str, depth: usize) -> Result<()> {
        self.execute_path(task_id, depth, None, "")
    }
    fn execute_path(
        &mut self,
        task_id: &str,
        depth: usize,
        entry: Option<&str>,
        stop: &str,
    ) -> Result<()> {
        self.task_id = task_id.into();
        if depth > 32 {
            return Err("子流程嵌套过深".into());
        }
        let task = self
            .job
            .tasks
            .get(task_id)
            .cloned()
            .ok_or("子流程快照缺失")?;
        if let Some(defaults) = task["variables"].as_object() {
            for (key, value) in defaults {
                if self.variables.get(key).is_none() {
                    self.variables[key] = value.clone();
                    self.writes.insert(key.clone());
                }
            }
        }
        let nodes: HashMap<String, Value> = arr(&task, "nodes")
            .into_iter()
            .map(|node| (s(&node, "id").to_string(), node))
            .collect();
        let edges = arr(&task, "edges");
        let mut current = entry.unwrap_or(s(&task, "entryNodeId")).to_string();
        let mut entered = false;
        let mut join_error = None;
        while !current.is_empty() && current != stop {
            self.task_id = task_id.into();
            let node = nodes.get(&current).ok_or("找不到当前节点")?.clone();
            if !entered {
                self.gate(b(&node, "breakpoint"), &current)?;
            }
            entered = false;
            self.job.control.shared.steps.fetch_add(1, Ordering::SeqCst);
            self.check()?;
            self.log(
                "info",
                Some(&current),
                &format!("执行 {} / {}", s(&task, "name"), s(&node, "label")),
                json!({"type":node["type"],"taskId":task_id}),
            );
            self.action_sent = false;
            let node_started = Instant::now();
            let retries = if ["screenshot", "ocr", "smartOcr", "locate"].contains(&s(&node, "type")) {
                n(&node["params"], "retries", 0.0).clamp(0.0, 5.0) as usize
            } else {
                0
            };
            if s(&node, "type") == "parallel" {
                let join = s(&node["params"], "joinId");
                let handled = edges
                    .iter()
                    .any(|e| s(e, "source") == join && s(e, "sourceHandle") == "error");
                let fresh = node["params"]
                    .get("freshScreen")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                // 并行入口先更新共享截图，完成后才允许各分支读取缓存。
                let preparation = if fresh {
                    self.timed("并行开始前截图", |context| context.screen(true))
                        .map(|_| ())
                } else if s(&self.job.capture_policy, "screenSource") == "video" {
                    self.timed("并行开始取当前画面", |context| {
                        context.screen(false)
                    })
                    .map(|_| ())
                } else {
                    Ok(())
                };
                if preparation.is_err() && self.interrupted() {
                    self.check()?;
                    self.gate(false, &current)?;
                    entered = true;
                    continue;
                }
                // 截图失败时沿用并行错误出口，不启动分支消费旧画面。
                let result = preparation.and_then(|_| {
                    self.node_interval(&task)?;
                    self.parallel(&task, &node, depth, handled)
                });
                if let Err(error) = result {
                    self.check()?;
                    if !handled {
                        return Err(error);
                    }
                    self.variables[s(&node["params"], "output")]["error"] = json!(error);
                    join_error = Some(error);
                }
                current = join.into();
                continue;
            }
            let mut result = if s(&node, "type") == "join" && join_error.is_some() {
                Err(join_error.take().unwrap())
            } else {
                self.node(&node, depth)
            };
            self.task_id = task_id.into();
            self.node_id = current.clone();
            for _ in 0..retries {
                if result.is_ok() || self.stopped() || self.interrupted() {
                    break;
                }
                self.wait(250)?;
                result = self.node(&node, depth);
            }
            if let Ok(exit) = &result {
                if !["success", "end"].contains(&exit.as_str())
                    && !edges
                        .iter()
                        .any(|e| s(e, "source") == current && s(e, "sourceHandle") == exit)
                {
                    result = Err(format!("节点返回 {exit}，请配置对应出口或错误分支"));
                }
            }
            if self.interrupted() && self.action_sent {
                self.gate(false, &current)?;
                self.log(
                    "warn",
                    Some(&current),
                    "操作已发送；恢复后跳过，不重复发送",
                    json!({}),
                );
                result = Ok("success".into());
            }
            let mut exit = match result {
                Ok(exit) => exit,
                Err(error) => {
                    if !self.action_sent && self.interrupted() {
                        self.gate(false, &current)?;
                        entered = true;
                        continue;
                    }
                    if self.stopped() {
                        return Err(error);
                    }

                    let disconnected = error.contains("device offline")
                        || error.contains("device not found")
                        || error.contains("no devices")
                        || error.contains("device '") && error.contains("not found")
                        || error.contains("unauthorized");
                    self.failure(&current, &error);
                    if disconnected {
                        *self
                            .job
                            .control
                            .shared
                            .fatal
                            .lock()
                            .map_err(|e| e.to_string())? = Some(error.clone());
                    }
                    if disconnected
                        || error.starts_with("任务失败:")
                        || error.contains("最大运行")
                        || error.contains("最大步数")
                    {
                        return Err(error);
                    }
                    if edges
                        .iter()
                        .any(|e| s(e, "source") == current && s(e, "sourceHandle") == "error")
                    {
                        "error".into()
                    } else {
                        if let Some(group) = &self.group {
                            if group.handle_error {
                                group.cancelled.store(true, Ordering::SeqCst);
                                return Err(error);
                            }
                        }
                        self.core.update_run(&self.job.id, json!({"error":error}))?;
                        self.job
                            .control
                            .shared
                            .revision
                            .fetch_add(1, Ordering::SeqCst);
                        self.job.control.paused.store(true, Ordering::SeqCst);
                        self.job.control.permits.store(0, Ordering::SeqCst);
                        self.gate(false, &current)?;
                        self.core
                            .update_run(&self.job.id, json!({"error":Value::Null}))?;
                        if is_action(s(&node, "type")) && self.action_sent {
                            self.log(
                                "warn",
                                Some(&current),
                                "跳过结果不确定的设备操作；恢复后不会自动重复发送",
                                Value::Null,
                            );
                            "success".into()
                        } else {
                            entered = true;
                            continue;
                        }
                    }
                }
            };
            if exit == "end" {
                return Ok(());
            }
            if exit.is_empty() {
                exit = "success".into();
            }
            self.log(
                "info",
                Some(&current),
                &format!("节点完成 → {exit}（总耗时 {} ms）", node_started.elapsed().as_millis()),
                json!({"variables":self.variables,"taskId":task_id,"elapsedMs":node_started.elapsed().as_millis() as u64}),
            );
            current = edges
                .iter()
                .find(|e| {
                    s(e, "source") == current && {
                        let handle = s(e, "sourceHandle");
                        handle == exit || handle.is_empty() && exit == "success"
                    }
                })
                .map(|e| s(e, "target").to_string())
                .unwrap_or_default();
            if !current.is_empty() {
                self.node_interval(&task)?;
            }
        }
        Ok(())
    }
    fn parallel(
        &mut self,
        task: &Value,
        node: &Value,
        depth: usize,
        handle_error: bool,
    ) -> Result<()> {
        if self.group.is_some() {
            return Err("第一版不支持嵌套并行".into());
        }
        let group = Arc::new(Group {
            cancelled: AtomicBool::new(false),
            handle_error,
        });
        let branches = arr(&node["params"], "branches");
        let join = s(&node["params"], "joinId");
        let output = s(&node["params"], "output");
        self.locators
            .retain(|key, _| !key.starts_with(&format!("{output}.")));
        self.job.control.shared.clear_branches();
        self.activity("joining")?;
        let mut children = Vec::new();
        for branch in &branches {
            let id = s(branch, "id");
            let entry = arr(task, "edges")
                .into_iter()
                .find(|e| s(e, "source") == s(node, "id") && s(e, "sourceHandle") == id)
                .ok_or("并行分支未连接")?;
            let child = Context {
                core: self.core,
                job: self.job,
                root: self.root.clone(),
                variables: self.variables.clone(),
                locators: self.locators.clone(),
                table_layouts: HashMap::new(),
                writes: HashSet::new(),
                started: self.started,
                key: id.into(),
                branch_name: s(branch, "name").into(),
                task_id: s(task, "id").into(),
                node_id: s(&entry, "target").into(),
                revision: self.revision,
                group: Some(group.clone()),
                frame: None,
                shared_frame: self.shared_frame.clone(),
                action_sent: false,
            };
            child.activity("pending")?;
            children.push(child);
        }
        let results = thread::scope(|scope| {
            let handles: Vec<_> = children
                .into_iter()
                .map(|mut child| {
                    scope.spawn(move || {
                        let entry = child.node_id.clone();
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            child.execute_path(s(task, "id"), depth, Some(&entry), join)
                        }))
                        .unwrap_or_else(|_| Err("并行分支执行器出现内部错误".into()));
                        let status = if result.is_ok() {
                            "completed"
                        } else if result.as_ref().is_err_and(|e| e == "运行已停止") {
                            "cancelled"
                        } else {
                            "failed"
                        };
                        if result.is_err() {
                            child
                                .group
                                .as_ref()
                                .unwrap()
                                .cancelled
                                .store(true, Ordering::SeqCst);
                        }
                        let _ = child.activity(status);
                        child.log(
                            if result.is_ok() { "info" } else { "error" },
                            Some(&entry),
                            &format!("分支 {} → {status}", child.branch_name),
                            json!({"error":result.as_ref().err()}),
                        );
                        (child, result)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().map_err(|_| "并行线程异常退出".to_string()))
                .collect::<Result<Vec<_>>>()
        })?;
        let mut values = json!({});
        let mut errors = Vec::new();
        let mut owners: HashMap<String, Vec<String>> = HashMap::new();
        for (child, result) in results {
            match result {
                Ok(()) => {
                    let exported: serde_json::Map<String, Value> = child
                        .variables
                        .as_object()
                        .unwrap()
                        .iter()
                        .filter(|(key, _)| child.writes.contains(*key))
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect();
                    for name in exported.keys() {
                        owners
                            .entry(name.clone())
                            .or_default()
                            .push(child.branch_name.clone());
                    }
                    values[&child.branch_name] = Value::Object(exported);
                    for (name, locator) in child.locators {
                        if !child
                            .writes
                            .contains(name.split('.').next().unwrap_or(&name))
                        {
                            continue;
                        }
                        self.locators
                            .insert(format!("{output}.{}.{name}", child.branch_name), locator);
                    }
                }
                Err(error) => errors.push(format!("{}: {error}", child.branch_name)),
            }
        }
        if errors.is_empty() {
            for (name, branches) in owners {
                if branches.len() != 1 || name == output {
                    self.log("warn", Some(&self.node_id),
                        &format!("并行变量 {name} 存在同名冲突，仅保留分支结果；请通过 {output}.分支名.{name} 读取或修改结果变量名"),
                        json!({"variable":name,"branches":branches}));
                    continue;
                }
                self.variables[&name] = values[&branches[0]][&name].clone();
                self.writes.insert(name.clone());
                // Replacing a value also replaces its provenance; never retain an old locator.
                self.locators
                    .retain(|key, _| key != &name && !key.starts_with(&format!("{name}.")));
                let qualified = format!("{output}.{}.{name}", branches[0]);
                if let Some(locator) = self.locators.get(&qualified).cloned() {
                    self.locators.insert(name, locator);
                }
            }
        }
        self.variables[output] = values;
        self.writes.insert(output.into());
        self.activity("running")?;
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
    }
    fn node(&mut self, node: &Value, depth: usize) -> Result<String> {
        let kind = s(node, "type");
        let p = &node["params"];
        let fresh = p
            .get("freshScreen")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let output = if s(p, "output").is_empty() {
            kind
        } else {
            s(p, "output")
        };
        match kind {
            "screenshot" => {
                self.writes.insert(output.into());
                let frame = self.timed("截图节点取屏", |context| context.screen(fresh))?;
                let path = self.core.data.join("runs").join(&self.job.id).join(format!(
                    "screen-{}-{}.png",
                    util::id(),
                    util::id()
                ));
                fs::copy(s(&frame, "path"), &path).map_err(|e| e.to_string())?;
                self.variables[output] =
                    json!({"path":path,"width":frame["width"],"height":frame["height"]});
            }
            "smartOcr" => {
                let bindings = arr(p, "bindings");
                // 先清除整组字段。失败、重试和并行汇合都不能读到上一次的数字。
                for key in std::iter::once(output).chain(bindings.iter().map(|v| s(v, "variable"))) {
                    self.writes.insert(key.to_string());
                    self.locators.remove(key);
                    self.variables[key] = json!({"found":false,"text":"","number":null});
                }
                let cache_key = (self.task_id.clone(), s(node, "id").to_string());
                let mut params = p.clone();
                params["_layout"] = self.table_layouts.remove(&cache_key).unwrap_or(Value::Null);
                let mut result = self.detect(kind, &params, fresh)?;
                let found = b(&result, "found");
                let layout = result["layout"].take();
                let fields = result["fields"].take();
                if found {
                    if layout.is_object() {
                        self.table_layouts.insert(cache_key, layout);
                    }
                    for field in &bindings {
                        let key = s(field, "variable");
                        self.variables[key] = fields[key].clone();
                    }
                }
                if let Some(obj) = result.as_object_mut() {
                    obj.remove("layout");
                    obj.remove("fields");
                }
                self.variables[output] = result;
                return Ok(if found { "success" } else { "notFound" }.into());
            }
            "match" | "ocr" | "locate" => {
                self.writes.insert(output.into());
                let result = self.detect(kind, p, fresh)?;
                let found = b(&result, "found");
                self.variables[output] = result.clone();
                if kind == "ocr" && b(p, "numeric") && (!found || !b(&result, "numericValid")) {
                    return Err(format!(
                        "OCR 未识别出可信的单一数字，原文: {}，置信度: {}",
                        s(&result, "rawText"),
                        n(&result, "confidence", 0.0)
                    ));
                }
                self.locators
                    .insert(output.into(), (kind.into(), p.clone()));
                return Ok(if found { "success" } else { "notFound" }.into());
            }
            "click" | "longPress" | "swipe" | "key" | "text" | "launch" => {
                if ["click", "longPress", "swipe"].contains(&kind) {
                    if let Some((minimum, maximum)) = validation::action_delay_range(p)? {
                        let span = maximum - minimum + 1;
                        let limit = (u32::MAX as u64 + 1) / span * span;
                        // 拒绝随机数尾部余数，使范围内每个整数毫秒值被等概率抽取。
                        let delay = loop {
                            let id = uuid::Uuid::new_v4();
                            let random =
                                u32::from_le_bytes(id.as_bytes()[..4].try_into().unwrap()) as u64;
                            if random < limit {
                                break minimum + random % span;
                            }
                        };
                        self.log(
                            "info",
                            Some(s(node, "id")),
                            &format!("动作前等待 {delay} 毫秒"),
                            json!({"delayMs":delay,"delayMinMs":minimum,"delayMaxMs":maximum,"branchId":self.key}),
                        );
                        // 等待期间不占用设备；之后再重新定位，保持暂停和停止可响应。
                        self.timed("动作前延迟等待", |context| context.wait(delay))?;
                    }
                }
                let _lease = self.timed("等待设备执行权", |context| context.lease())?;
                let mut action = p.clone();
                if ["click", "longPress"].contains(&kind) && p.get("x").is_none() {
                    let target = s(p, "target");
                    let (locator_kind, locator_params) = self
                        .locators
                        .get(target)
                        .cloned()
                        .ok_or("点击目标缺少识别来源，请先匹配图片或定位控件")?;
                    let located = self.detect(&locator_kind, &locator_params, fresh)?;
                    if !b(&located, "found") {
                        return Err("点击前重新定位失败，没有发送点击".into());
                    }
                    let bounds = &located["bounds"];
                    if !bounds.is_object()
                        || n(bounds, "width", 0.0) <= 0.0
                        || n(bounds, "height", 0.0) <= 0.0
                    {
                        return Err("识别结果没有可点击区域，请使用图片/控件定位或校准后的固定坐标；没有发送点击".into());
                    }
                    if kind == "click"
                        && p.get("randomPoint")
                            .and_then(Value::as_bool)
                            .unwrap_or(true)
                        && ["match", "locate"].contains(&locator_kind.as_str())
                    {
                        let frame = self
                            .frame
                            .as_ref()
                            .ok_or("缺少当前设备截图，没有发送操作")?;
                        // 在目标与屏幕相交区域内均匀抽取整数像素，不包含右侧和底部边界。
                        for (axis, size) in [("x", "width"), ("y", "height")] {
                            let origin = n(bounds, axis, f64::NAN);
                            let extent = n(bounds, size, f64::NAN);
                            let screen = n(frame, size, 0.0);
                            let lower = origin.ceil().max(0.0);
                            let upper = (origin + extent).ceil().min(screen).min(32768.0) - 1.0;
                            if !origin.is_finite() || !extent.is_finite() || lower > upper {
                                return Err("目标区域没有有效的屏幕像素，没有发送点击".into());
                            }
                            let lower = lower as u64;
                            let span = upper as u64 - lower + 1;
                            let limit = (u32::MAX as u64 + 1) / span * span;
                            let coordinate = loop {
                                let id = uuid::Uuid::new_v4();
                                let random =
                                    u32::from_le_bytes(id.as_bytes()[..4].try_into().unwrap())
                                        as u64;
                                if random < limit {
                                    break lower + random % span;
                                }
                            };
                            action[axis] = json!(coordinate);
                        }
                    } else {
                        action["x"] = json!(n(bounds, "x", 0.0) + n(bounds, "width", 0.0) / 2.0);
                        action["y"] = json!(n(bounds, "y", 0.0) + n(bounds, "height", 0.0) / 2.0);
                    }
                    self.writes
                        .insert(target.split('.').next().unwrap_or(target).into());
                    let path = format!("/{}", target.split('.').collect::<Vec<_>>().join("/"));
                    if let Some(value) = self.variables.pointer_mut(&path) {
                        *value = located;
                    } else {
                        self.variables[target] = located;
                    }
                } else {
                    // Fixed coordinates must be checked before the first input,
                    // including when this action is the root's first node.
                    self.timed("动作前取屏", |context| context.screen(fresh))?;
                }
                if ["click", "longPress", "swipe"].contains(&kind) {
                    let frame = self
                        .frame
                        .as_ref()
                        .ok_or("缺少当前设备截图，没有发送操作")?;
                    self.ensure_reference_orientation(frame)?;
                    let mut geometry_params = p.clone();
                    if let Some(calib) = self.root.get("calibration") {
                        geometry_params["calibrationWidth"] = calib["width"].clone();
                        geometry_params["calibrationHeight"] = calib["height"].clone();
                        geometry_params["calibrationViewport"] = calib["viewport"].clone();
                    }
                    geometry_params["viewportMode"] = self.root["viewportMode"].clone();
                    action = self.core.adapt_action(
                        frame,
                        &geometry_params,
                        &action,
                        kind,
                        Some(&self.job.assets),
                        || self.io_cancelled(),
                    )?;
                    self.log(
                        "info",
                        Some(s(node, "id")),
                        "已确定当前设备动作坐标",
                        json!({"action":action}),
                    );
                }

                if b(p, "consumable") {
                    if self.job.control.shared.consumables.load(Ordering::SeqCst)
                        >= n(&self.root["limits"], "maxConsumables", 0.0) as u64
                    {
                        *self
                            .job
                            .control
                            .shared
                            .fatal
                            .lock()
                            .map_err(|e| e.to_string())? = Some("已达到耗材上限".into());
                        return Err("已达到耗材上限，设备操作未发送".into());
                    }
                }
                // Pause requests arriving during recognition cannot lead to a stale click.
                if self.interrupted() {
                    return Err("定位期间收到暂停操作，请恢复后重新识别".into());
                }
                let io = self.core.io_lock(&self.job.serial)?;
                let _guard = self.timed("等待 ADB 通道", |_| {
                    io.lock().map_err(|e| e.to_string())
                })?;
                self.check()?;
                if self.interrupted() {
                    return Err("收到暂停请求，操作尚未发送".into());
                }
                let args = crate::adb::Adb::action_args(kind, &action)?;
                if b(p, "consumable") {
                    self.job
                        .control
                        .shared
                        .consumables
                        .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |used| {
                            (used < n(&self.root["limits"], "maxConsumables", 0.0) as u64)
                                .then_some(used + 1)
                        })
                        .map_err(|_| "已达到耗材上限")?;
                }
                self.action_sent = true;
                self.timed("ADB 操作执行", |context| {
                    context
                        .core
                        .adb()
                        .execute(Some(&context.job.serial), &args, || context.stopped())
                })?;
                drop(_guard);
                self.core.streams.invalidate(&self.job.serial);
                if fresh {
                    self.timed("动作后截图", |context| context.capture())?;
                } else {
                    self.log(
                        "info",
                        Some(&self.node_id),
                        "复用模式：跳过动作后截图",
                        json!({}),
                    );
                }
            }
            "wait" => self.wait(n(p, "durationMs", 1000.0).clamp(0.0, 3600000.0) as u64)?,
            "setVariable" => {
                self.writes.insert(s(p, "name").into());
                self.variables[s(p, "name")] =
                    expression::eval(s(p, "expression"), &self.variables)?;
            }
            "condition" => {
                return Ok(if expression::truth(&expression::eval(
                    s(p, "expression"),
                    &self.variables,
                )?) {
                    "true"
                } else {
                    "false"
                }
                .into())
            }
            "subflow" => {
                let _lease = if b(p, "exclusive") {
                    Some(self.lease()?)
                } else {
                    None
                };
                self.execute(s(p, "taskId"), depth + 1)?;
            }
            "join" => {}
            "loop" => {
                let count = n(p, "count", 0.0).max(0.0) as u64;
                let duration = n(p, "durationSecs", 0.0).max(0.0);
                let start = Instant::now();
                let mut iteration = 0;
                loop {
                    self.check()?;
                    if count > 0 && iteration >= count
                        || duration > 0.0 && start.elapsed().as_secs_f64() >= duration
                    {
                        break;
                    }
                    if !s(p, "whileExpression").is_empty()
                        && !expression::truth(&expression::eval(
                            s(p, "whileExpression"),
                            &self.variables,
                        )?)
                    {
                        break;
                    }
                    self.variables["loopIndex"] = json!(iteration);
                    self.writes.insert("loopIndex".into());
                    self.execute(s(p, "taskId"), depth + 1)?;
                    iteration += 1;
                }
            }
            "end" => {
                if s(p, "status") == "failed" {
                    return Err(format!("任务失败: {}", s(p, "message")));
                }
                return Ok("end".into());
            }
            _ => return Err(format!("未知节点类型: {kind}")),
        };
        Ok("success".into())
    }
    fn failure(&self, node: &str, error: &str) {
        let mut screenshot = Value::Null;
        if let Some(frame) = &self.frame {
            let target = self
                .core
                .data
                .join("runs")
                .join(&self.job.id)
                .join(format!("failure-{}.png", util::id()));
            if fs::copy(s(frame, "path"), &target).is_ok() {
                screenshot = json!(target);
            }
        }
        self.log(
            "error",
            Some(node),
            error,
            json!({"screenshot":screenshot,"variables":self.variables}),
        );
    }
}
fn is_action(kind: &str) -> bool {
    ["click", "longPress", "swipe", "key", "text", "launch"].contains(&kind)
}
