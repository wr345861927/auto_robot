use crate::{
    core::Core,
    expression,
    util::{self, arr, b, n, s, Result},
    validation,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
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
}
impl Control {
    fn new(step: bool) -> Self {
        Self {
            stop: AtomicBool::new(false),
            disconnected: AtomicBool::new(false),
            paused: AtomicBool::new(step),
            permits: AtomicUsize::new(if step { 1 } else { 0 }),
            refresh: AtomicBool::new(false),
        }
    }
}
pub struct Job {
    pub id: String,
    pub serial: String,
    pub task_id: String,
    pub tasks: HashMap<String, Value>,
    pub assets: HashMap<String, Value>,
    pub control: Arc<Control>,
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
            for asset in arr(&node["params"], "assetIds") {
                asset_ids.insert(asset.as_str().unwrap_or("").to_string());
            }
        }
        tasks.insert(id, task.clone());
    }
    for asset_id in &asset_ids {
        let asset = all_assets.get(asset_id).ok_or("素材不存在")?;
        if !b(asset, "calibrated") || s(asset, "verifiedAt").is_empty() {
            return Err(format!(
                "素材「{}」尚未校准，请在素材库使用真实设备截图验证匹配",
                s(asset, "name")
            ));
        }
    }
    let root = tasks.get(task_id).unwrap();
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
                || s(node, "type") == "swipe"
                || ["click", "longPress"].contains(&s(node, "type")) && p.get("x").is_some()
        }) && (!root["calibration"].is_object()
            || n(&root["calibration"], "width", 0.0) <= 0.0
            || n(&root["calibration"], "height", 0.0) <= 0.0)
        {
            return Err("含 OCR 区域或固定坐标的任务需先在编辑器校准屏幕尺寸".into());
        }
        for node in arr(task, "nodes") {
            if s(&node, "type") == "ocr" {
                crate::core::rect_bounds(
                    &node["params"]["roi"],
                    n(&root["calibration"], "width", 0.0) as u32,
                    n(&root["calibration"], "height", 0.0) as u32,
                )
                .map_err(|e| format!("{}: OCR 区域需要校准: {e}", s(&node, "label")))?;
            }
        }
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
        &json!({"schemaVersion":1,"taskId":task_id,"tasks":tasks,"assets":assets}),
    )?;
    let control = Arc::new(Control::new(step));
    let run = json!({"id":id,"taskId":task_id,"taskName":s(root,"name"),"deviceSerial":serial,"status":"queued","startedAt":util::now(),"steps":0});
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
            started: Instant::now(),
            steps: 0,
            consumables: 0,
            root,
            frame: None,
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
        let _ = core.update_run(
            &job.id,
            json!({"status":status,"error":error,"finishedAt":util::now(),"steps":context.steps}),
        );
        core.log(
            &job.id,
            if status == "failed" { "error" } else { "info" },
            None,
            &format!("运行结束: {status}"),
            json!({"variables":context.variables,"consumables":context.consumables}),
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
    match action {
        "pause" => {
            ctrl.paused.store(true, Ordering::SeqCst);
            ctrl.permits.store(0, Ordering::SeqCst);
            ctrl.refresh.store(true, Ordering::SeqCst);
        }
        "resume" => {
            ctrl.refresh.store(true, Ordering::SeqCst);
            ctrl.paused.store(false, Ordering::SeqCst);
        }
        "step" => {
            ctrl.refresh.store(true, Ordering::SeqCst);
            ctrl.paused.store(true, Ordering::SeqCst);
            ctrl.permits.fetch_add(1, Ordering::SeqCst);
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
    started: Instant,
    steps: u64,
    consumables: u64,
    frame: Option<Value>,
    action_sent: bool,
}
impl Context<'_> {
    fn stopped(&self) -> bool {
        self.job.control.stop.load(Ordering::SeqCst)
            || self.job.control.disconnected.load(Ordering::SeqCst)
            || self.core.exiting.load(Ordering::SeqCst)
    }
    fn check(&self) -> Result<()> {
        if self.job.control.disconnected.load(Ordering::SeqCst) {
            return Err("device offline: 设备连接已断开，任务终止；重连后请手动重新启动".into());
        }
        if self.stopped() {
            return Err("运行已停止".into());
        }
        if self.started.elapsed().as_secs_f64() > n(&self.root["limits"], "maxDurationSecs", 1800.0)
        {
            return Err("已达到任务最大运行时长".into());
        }
        if self.steps > n(&self.root["limits"], "maxSteps", 10000.0) as u64 {
            return Err("已达到任务最大步数".into());
        }
        Ok(())
    }
    fn gate(&mut self, breakpoint: bool, node: &str) -> Result<()> {
        if breakpoint {
            self.job.control.paused.store(true, Ordering::SeqCst);
            self.job.control.permits.store(0, Ordering::SeqCst);
        }
        let mut announced = false;
        loop {
            self.check()?;
            if !self.job.control.paused.load(Ordering::SeqCst) {
                break;
            }
            let permits = self.job.control.permits.load(Ordering::SeqCst);
            if permits > 0 {
                self.job.control.permits.fetch_sub(1, Ordering::SeqCst);
                break;
            }
            if !announced {
                self.core.update_run(
                    &self.job.id,
                    json!({"status":"paused","currentNodeId":node}),
                )?;
                announced = true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let refresh = self.job.control.refresh.swap(false, Ordering::SeqCst);
        if announced || refresh {
            self.frame = None;
            self.capture()?;
        }
        self.core.update_run(
            &self.job.id,
            json!({"status":"running","currentNodeId":node,"steps":self.steps}),
        )?;
        Ok(())
    }
    fn capture(&mut self) -> Result<Value> {
        self.check()?;
        let frame = self.core.capture(&self.job.serial, || self.stopped())?;
        self.frame = Some(frame.clone());
        if let Some(calibration) = self.root.get("calibration") {
            if !calibration.is_null()
                && (frame["width"] != calibration["width"]
                    || frame["height"] != calibration["height"])
            {
                return Err(format!(
                    "屏幕尺寸或方向改变（{}×{}），请停止任务并重新校准",
                    frame["width"], frame["height"]
                ));
            }
        }
        Ok(frame)
    }
    fn wait(&self, millis: u64) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(millis) {
            self.check()?;
            if self.job.control.paused.load(Ordering::SeqCst)
                && self.job.control.refresh.load(Ordering::SeqCst)
            {
                return Err("等待期间收到暂停请求".into());
            }
            thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    }
    fn detect(&mut self, kind: &str, p: &Value) -> Result<Value> {
        if kind == "locate" {
            self.capture()?;
            let io = self.core.io_lock(&self.job.serial)?;
            let _guard = io.lock().map_err(|e| e.to_string())?;
            let nodes = self.core.adb().ui(&self.job.serial)?;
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
        let legacy_timeout = n(p, "timeoutMs", 10000.0).clamp(0.0, 300000.0);
        let minimum = n(p, "timeoutMinMs", legacy_timeout);
        let maximum = n(p, "timeoutMaxMs", legacy_timeout);
        if !minimum.is_finite()
            || !maximum.is_finite()
            || minimum < 0.0
            || maximum > 300000.0
            || minimum > maximum
        {
            return Err("超时范围必须满足 0 ≤ 最小值 ≤ 最大值 ≤ 300000 毫秒".into());
        }
        let minimum = minimum as u64;
        let maximum = maximum as u64;
        // UUID v4 的前四个字节是随机位；拒绝尾部余数以均匀抽取整数毫秒。
        let span = maximum - minimum + 1;
        let limit = (u32::MAX as u64 + 1) / span * span;
        let timeout = loop {
            let id = uuid::Uuid::new_v4();
            let random = u32::from_le_bytes(id.as_bytes()[..4].try_into().unwrap()) as u64;
            if random < limit {
                break minimum + random % span;
            }
        };
        let start = Instant::now();
        loop {
            let frame = self.capture()?;
            if kind == "match" {
                for id in arr(p, "assetIds") {
                    if let Some(asset) = self.job.assets.get(id.as_str().unwrap_or("")) {
                        if frame["width"] != asset["referenceWidth"]
                            || frame["height"] != asset["referenceHeight"]
                        {
                            return Err(format!(
                                "素材「{}」的校准尺寸与设备不一致，请重新验证",
                                s(asset, "name")
                            ));
                        }
                    }
                }
            }
            let result = self
                .core
                .inspect(&frame, kind, p, Some(&self.job.assets), || self.stopped())?;
            self.check()?;
            if self.job.control.refresh.load(Ordering::SeqCst) {
                return Err("识别期间收到暂停或恢复请求，请重新识别".into());
            }
            if kind != "match"
                || b(&result, "found")
                || start.elapsed() >= Duration::from_millis(timeout)
            {
                return Ok(result);
            }
            self.wait(n(p, "pollIntervalMs", 1000.0).clamp(100.0, 60000.0) as u64)?;
        }
    }
    fn execute(&mut self, task_id: &str, depth: usize) -> Result<()> {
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
                }
            }
        }
        let nodes: HashMap<String, Value> = arr(&task, "nodes")
            .into_iter()
            .map(|node| (s(&node, "id").to_string(), node))
            .collect();
        let edges = arr(&task, "edges");
        let mut current = s(&task, "entryNodeId").to_string();
        while !current.is_empty() {
            let node = nodes.get(&current).ok_or("找不到当前节点")?.clone();
            self.gate(b(&node, "breakpoint"), &current)?;
            self.steps += 1;
            self.check()?;
            self.core.log(
                &self.job.id,
                "info",
                Some(&current),
                &format!("执行 {} / {}", s(&task, "name"), s(&node, "label")),
                json!({"type":node["type"],"taskId":task_id}),
            );
            self.action_sent = false;
            let retries = if ["screenshot", "ocr", "locate"].contains(&s(&node, "type")) {
                n(&node["params"], "retries", 0.0).clamp(0.0, 5.0) as usize
            } else {
                0
            };
            let mut result = self.node(&node, depth);
            for _ in 0..retries {
                if result.is_ok()
                    || self.stopped()
                    || self.job.control.refresh.load(Ordering::SeqCst)
                {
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
            let mut exit = match result {
                Ok(exit) => exit,
                Err(error) => {
                    if !self.action_sent
                        && self.job.control.refresh.load(Ordering::SeqCst)
                        && self.job.control.paused.load(Ordering::SeqCst)
                    {
                        self.gate(false, &current)?;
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
                        self.core.update_run(&self.job.id, json!({"error":error}))?;
                        self.job.control.paused.store(true, Ordering::SeqCst);
                        self.job.control.permits.store(0, Ordering::SeqCst);
                        self.gate(false, &current)?;
                        self.core
                            .update_run(&self.job.id, json!({"error":Value::Null}))?;
                        if is_action(s(&node, "type")) && self.action_sent {
                            self.core.log(
                                &self.job.id,
                                "warn",
                                Some(&current),
                                "跳过结果不确定的设备操作；恢复后不会自动重复发送",
                                Value::Null,
                            );
                            "success".into()
                        } else {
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
            self.core.log(
                &self.job.id,
                "info",
                Some(&current),
                &format!("节点完成 → {exit}"),
                json!({"variables":self.variables,"taskId":task_id}),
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
        }
        Ok(())
    }
    fn node(&mut self, node: &Value, depth: usize) -> Result<String> {
        let kind = s(node, "type");
        let p = &node["params"];
        let output = if s(p, "output").is_empty() {
            kind
        } else {
            s(p, "output")
        };
        match kind {
            "screenshot" => {
                let frame = self.capture()?;
                let path = self.core.data.join("runs").join(&self.job.id).join(format!(
                    "screen-{}-{}.png",
                    self.steps,
                    util::id()
                ));
                fs::copy(s(&frame, "path"), &path).map_err(|e| e.to_string())?;
                self.variables[output] =
                    json!({"path":path,"width":frame["width"],"height":frame["height"]});
            }
            "match" | "ocr" | "locate" => {
                let result = self.detect(kind, p)?;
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
                let mut action = p.clone();
                if ["click", "longPress"].contains(&kind) && p.get("x").is_none() {
                    let target = s(p, "target");
                    let (locator_kind, locator_params) = self
                        .locators
                        .get(target)
                        .cloned()
                        .ok_or("点击目标缺少识别来源，请先匹配图片或定位控件")?;
                    let located = self.detect(&locator_kind, &locator_params)?;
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
                        && p.get("randomPoint").and_then(Value::as_bool).unwrap_or(true)
                        && ["match", "locate"].contains(&locator_kind.as_str())
                    {
                        let frame = self.frame.as_ref().ok_or("缺少当前设备截图，没有发送操作")?;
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
                                let random = u32::from_le_bytes(id.as_bytes()[..4].try_into().unwrap()) as u64;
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
                    self.variables[target] = located;
                } else {
                    // Fixed coordinates must be checked before the first input,
                    // including when this action is the root's first node.
                    self.capture()?;
                }
                if ["click", "longPress", "swipe"].contains(&kind) {
                    let frame = self
                        .frame
                        .as_ref()
                        .ok_or("缺少当前设备截图，没有发送操作")?;
                    let coordinates: &[(&str, &str)] = if kind == "swipe" {
                        &[("x1", "y1"), ("x2", "y2")]
                    } else {
                        &[("x", "y")]
                    };
                    for (x_key, y_key) in coordinates {
                        let x = action
                            .get(x_key)
                            .and_then(Value::as_f64)
                            .ok_or("动作缺少横坐标")?;
                        let y = action
                            .get(y_key)
                            .and_then(Value::as_f64)
                            .ok_or("动作缺少纵坐标")?;
                        if !x.is_finite()
                            || !y.is_finite()
                            || x < 0.0
                            || y < 0.0
                            || x.round() >= n(frame, "width", 0.0)
                            || y.round() >= n(frame, "height", 0.0)
                        {
                            return Err("动作坐标超出当前屏幕，没有发送操作；请重新取点校准".into());
                        }
                    }
                }
                if b(p, "consumable") {
                    if self.consumables >= n(&self.root["limits"], "maxConsumables", 0.0) as u64 {
                        return Err("已达到耗材上限，设备操作未发送".into());
                    }
                }
                // Pause requests arriving during recognition cannot lead to a stale click.
                if self.job.control.refresh.load(Ordering::SeqCst) {
                    return Err("定位期间收到暂停操作，请恢复后重新识别".into());
                }
                let io = self.core.io_lock(&self.job.serial)?;
                let _guard = io.lock().map_err(|e| e.to_string())?;
                self.check()?;
                if self.job.control.refresh.load(Ordering::SeqCst) {
                    return Err("收到暂停请求，操作尚未发送".into());
                }
                let args = crate::adb::Adb::action_args(kind, &action)?;
                if b(p, "consumable") {
                    self.consumables += 1;
                }
                self.action_sent = true;
                self.core
                    .adb()
                    .execute(Some(&self.job.serial), &args, || self.stopped())?;
                drop(_guard);
                self.capture()?;
            }
            "wait" => self.wait(n(p, "durationMs", 1000.0).clamp(0.0, 3600000.0) as u64)?,
            "setVariable" => {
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
            "subflow" => self.execute(s(p, "taskId"), depth + 1)?,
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
        self.core.log(
            &self.job.id,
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
