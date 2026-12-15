use crate::{
    adb, archive,
    core::Core,
    runtime, schedule,
    util::{self, arr, n, s, Result},
    validation,
};
use serde_json::{json, Value};
use std::{path::PathBuf, process::Command, sync::Arc};
type State<'a> = tauri::State<'a, Arc<Core>>;
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn bootstrap(state: State<'_>) -> Result<Value> {
    let core = state.inner().clone();
    blocking(move||{let vision=core.vision.request(json!({"operation":"hello"}),1,||false);Ok(json!({"tasks":core.store.list("task")?,"assets":core.store.list("asset")?,"profiles":core.store.list("profile")?,"schedules":core.store.list("schedule")?,"runs":core.store.list("run")?,"settings":core.settings(),"dataDir":core.data,"visionReady":vision.is_ok(),"visionError":vision.err()}))}).await
}
#[tauri::command]
pub async fn list_devices(state: State<'_>) -> Result<Vec<Value>> {
    let core = state.inner().clone();
    blocking(move || core.adb().devices()).await
}
fn ensure_device_idle(core: &Core, serial: &str) -> Result<()> {
    if serial.trim().is_empty() {
        return Err("设备 serial 不能为空".into());
    }
    if core
        .active
        .lock()
        .map_err(|e| e.to_string())?
        .contains(serial)
    {
        return Err("该设备有任务运行或排队，请先停止任务".into());
    }
    if core
        .verification
        .device
        .lock()
        .map_err(|e| e.to_string())?
        .as_deref()
        == Some(serial)
    {
        return Err("该设备正在验证素材，请先结束验证".into());
    }
    Ok(())
}
#[tauri::command]
pub async fn reconnect_device(state: State<'_>, serial: String) -> Result<()> {
    let core = state.inner().clone();
    blocking(move || {
        let io = core.io_lock(&serial)?;
        let _guard = io.lock().map_err(|e| e.to_string())?;
        ensure_device_idle(&core, &serial)?;
        let adb = core.adb();
        adb.text(Some(&serial), &["reconnect"])?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let expired = || std::time::Instant::now() >= deadline;
        while !expired() {
            std::thread::sleep(std::time::Duration::from_millis(300));
            if adb.connected(&serial, expired).unwrap_or(false) {
                return Ok(());
            }
        }
        Err("设备尚未重新上线，请检查连接和调试授权".into())
    })
    .await
}
#[tauri::command]
pub async fn connect_device(state: State<'_>, address: String) -> Result<String> {
    let core = state.inner().clone();
    blocking(move || {
        adb::address(&address)?;
        let response = core.adb().text(None, &["connect", &address])?;
        if response.contains("failed") || response.contains("cannot") {
            Err(response)
        } else {
            Ok(response)
        }
    })
    .await
}
#[tauri::command]
pub async fn pair_device(state: State<'_>, address: String, code: String) -> Result<String> {
    let core = state.inner().clone();
    blocking(move || {
        adb::address(&address)?;
        if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
            return Err("无线配对码应为 6 位数字".into());
        }
        let response = core.adb().text(None, &["pair", &address, &code])?;
        if response.contains("failed") || response.contains("Failed") {
            Err(response)
        } else {
            Ok(response)
        }
    })
    .await
}
#[tauri::command]
pub async fn disconnect_device(state: State<'_>, serial: String) -> Result<String> {
    let core = state.inner().clone();
    blocking(move || {
        adb::address(&serial)?;
        core.adb().text(None, &["disconnect", &serial])
    })
    .await
}
#[tauri::command]
pub async fn capture_screen(
    state: State<'_>,
    serial: String,
    fresh: Option<bool>,
    video_only: Option<bool>,
) -> Result<Value> {
    let core = state.inner().clone();
    blocking(move || {
        if video_only.unwrap_or(false) {
            core.video_screen(&serial, || false)
        } else if fresh.unwrap_or(true) {
            core.capture(&serial, || false)
        } else {
            core.current_screen(&serial, || false)
        }
    })
    .await
}
#[tauri::command]
pub async fn get_ui_tree(state: State<'_>, serial: String) -> Result<Vec<Value>> {
    let core = state.inner().clone();
    blocking(move || {
        let io = core.io_lock(&serial)?;
        let _guard = io.lock().map_err(|e| e.to_string())?;
        core.adb().ui(&serial)
    })
    .await
}
#[tauri::command]
pub async fn manual_action(state: State<'_>, serial: String, action: Value) -> Result<()> {
    let core = state.inner().clone();
    blocking(move || core.manual(&serial, &action)).await
}
#[tauri::command]
pub async fn touch_screen(
    state: State<'_>,
    serial: String,
    action: String,
    x: f64,
    y: f64,
    width: u32,
    height: u32,
) -> Result<Value> {
    let core = state.inner().clone();
    blocking(move || {
        core.touch(
            &serial,
            &json!({"operation":"touch","action":action,"x":x,"y":y,"width":width,"height":height}),
        )
    })
    .await
}
#[tauri::command]
pub fn validate_task(state: State<'_>, task: Value) -> Result<Vec<String>> {
    let (mut tasks, assets) = validation::maps(&state)?;
    tasks.insert(s(&task, "id").into(), task.clone());
    let mut errors = validation::task_errors(&task, &tasks, &assets);
    if let Err(e) = validation::closure(s(&task, "id"), &tasks) {
        errors.push(e);
    }
    Ok(errors)
}
#[tauri::command]
pub fn save_task(state: State<'_>, mut task: Value) -> Result<Value> {
    if !task.is_object() {
        return Err("任务必须为对象".into());
    }
    if s(&task, "id").is_empty() {
        task["id"] = json!(util::id());
    }
    let errors = validate_task(state.clone(), task.clone())?;
    if !errors.is_empty() {
        return Err(errors.join("；"));
    }
    task["updatedAt"] = json!(util::now());
    state.store.put("task", s(&task, "id"), &task)?;
    Ok(task)
}
#[tauri::command]
pub fn delete_task(state: State<'_>, id: String) -> Result<()> {
    for task in state.store.list("task")? {
        if s(&task, "id") != id
            && arr(&task, "nodes")
                .iter()
                .any(|node| s(&node["params"], "taskId") == id)
        {
            return Err(format!("任务被「{}」引用，不能删除", s(&task, "name")));
        }
    }
    if state
        .store
        .list("schedule")?
        .iter()
        .any(|v| s(v, "taskId") == id)
    {
        return Err("请先删除引用该任务的计划".into());
    }
    state.store.delete("task", &id)
}
#[tauri::command]
pub fn save_profile(state: State<'_>, profile: Value) -> Result<()> {
    if s(&profile, "serial").is_empty() {
        return Err("设备 serial 不能为空".into());
    }
    state.store.put("profile", s(&profile, "serial"), &profile)
}
#[tauri::command]
pub fn delete_profile(state: State<'_>, serial: String) -> Result<()> {
    ensure_device_idle(&state, &serial)?;
    state.store.delete("profile", &serial)
}
#[tauri::command]
pub fn save_settings(state: State<'_>, settings: Value) -> Result<()> {
    let fps = n(&settings, "streamFps", 10.0);
    if settings
        .get("screenSource")
        .is_some_and(|value| ![Some("screenshot"), Some("video")].contains(&value.as_str()))
        || settings
            .get("streamFps")
            .is_some_and(|value| !value.is_number())
        || !fps.is_finite()
        || fps.fract() != 0.0
        || !(1.0..=60.0).contains(&fps)
    {
        return Err("取屏方式必须为截图或视频流，帧率必须为 1–60 的整数".into());
    }
    if !(500.0..=60000.0).contains(&n(&settings, "previewIntervalMs", 1000.0))
        || !(1.0..=365.0).contains(&n(&settings, "retentionDays", 7.0))
        || !(1.0..=2.0).contains(&n(&settings, "visionWorkers", 2.0))
    {
        return Err("设置范围无效：预览 500–60000ms，保留 1–365 天，视觉进程 1–2 个".into());
    }
    if !s(&settings, "adbPath").is_empty() && !PathBuf::from(s(&settings, "adbPath")).is_file() {
        return Err("ADB 路径不是现有文件".into());
    }
    state.store.put("settings", "app", &settings)?;
    state.streams.reset_idle();
    Ok(())
}
#[tauri::command]
pub async fn crop_asset(
    state: State<'_>,
    frame_id: String,
    name: String,
    rect: Value,
    viewport_mode: Option<String>,
) -> Result<Value> {
    let core = state.inner().clone();
    blocking(move || {
        core.crop(
            &frame_id,
            &name,
            &rect,
            viewport_mode.as_deref().unwrap_or("screen"),
        )
    })
    .await
}
#[tauri::command]
pub async fn import_asset(state: State<'_>, path: String) -> Result<Value> {
    let core = state.inner().clone();
    blocking(move || core.import_asset(&PathBuf::from(path))).await
}
#[tauri::command]
pub fn asset_image(state: State<'_>, id: String) -> Result<String> {
    state.asset_image(&id)
}
#[tauri::command]
pub fn save_match_profile(state: State<'_>, id: String, profile: Value) -> Result<()> {
    crate::matching::save_profile(&state.store, &id, &profile)
}

#[tauri::command]
pub fn delete_asset(state: State<'_>, id: String) -> Result<()> {
    for owner in state.store.list("asset")? {
        if crate::matching::versions(&owner).contains(&id) {
            return Err(format!("请先在「{}」中取消此外观版本", s(&owner, "name")));
        }
    }
    for task in state.store.list("task")? {
        if arr(&task, "nodes").iter().any(|node| {
            crate::validation::asset_ids(&node["params"])
                .iter()
                .any(|asset| asset == &id)
        }) {
            return Err(format!("素材被「{}」引用，不能删除", s(&task, "name")));
        }
    }
    let asset = state.store.get("asset", &id)?;
    state.store.delete("asset", &id)?;
    let _ = std::fs::remove_file(s(&asset, "path"));
    Ok(())
}
#[tauri::command]
pub async fn list_ocr_templates(state: State<'_>) -> Result<Vec<Value>> {
    let core = state.inner().clone();
    blocking(move || core.store.list("ocrTemplate")).await
}
#[tauri::command]
pub async fn save_ocr_template(state: State<'_>, name: String, params: Value) -> Result<Value> {
    let core = state.inner().clone();
    blocking(move || {
        crate::smart_ocr::validate(&params)?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err("模板名称需要 1–64 个字符".into());
        }
        // 模板只记录选择规则。原始画面、实测值和设备坐标不得随模板复用。
        let fields: Vec<_> = arr(&params, "bindings")
            .iter()
            .map(|v| json!({"label":v["label"],"column":v["column"],"variable":v["variable"],"read":v["read"]}))
            .collect();
        let id = util::id();
        let saved = json!({"schemaVersion":1,"id":id,"name":name,"output":params["output"],
            "columns":params["columns"],"bindings":fields});
        core.store.put("ocrTemplate", &id, &saved)?;
        Ok(saved)
    }).await
}
#[tauri::command]
pub async fn delete_ocr_template(state: State<'_>, id: String) -> Result<()> {
    let core = state.inner().clone();
    blocking(move || core.store.delete("ocrTemplate", &id)).await
}
#[tauri::command]
pub async fn inspect_frame(
    state: State<'_>,
    frame_id: String,
    kind: String,
    params: Value,
) -> Result<Value> {
    let core = state.inner().clone();
    blocking(move || {
        if !params.is_object() {
            return Err("识别参数必须为对象".into());
        }
        let frame = core.frame(&frame_id)?;
        core.inspect(&frame, &kind, &params, None, || false)
    })
    .await
}
#[tauri::command]
pub fn save_schedule(state: State<'_>, schedule: Value) -> Result<()> {
    schedule::save(&state, schedule)
}
#[tauri::command]
pub fn delete_schedule(state: State<'_>, id: String) -> Result<()> {
    let _guard = state.schedule_lock.lock().map_err(|e| e.to_string())?;
    state.store.delete("schedule", &id)
}
#[tauri::command]
pub async fn start_run(
    state: State<'_>,
    task_id: String,
    serial: String,
    step_mode: Option<bool>,
) -> Result<String> {
    let core = state.inner().clone();
    blocking(move || runtime::start(&core, &task_id, &serial, step_mode.unwrap_or(false))).await
}
#[tauri::command]
pub fn control_run(state: State<'_>, run_id: String, action: String) -> Result<()> {
    runtime::control(&state, &run_id, &action)
}
#[tauri::command]
pub fn stop_all(state: State<'_>) {
    state.stop_all();
}
#[tauri::command]
pub fn list_runs(state: State<'_>) -> Result<Vec<Value>> {
    state.store.list("run")
}
#[tauri::command]
pub async fn delete_runs(state: State<'_>, run_id: Option<String>) -> Result<Vec<String>> {
    let core = state.inner().clone();
    blocking(move || core.delete_runs(run_id.as_deref())).await
}
#[tauri::command]
pub fn get_run_logs(state: State<'_>, run_id: String) -> Result<Vec<Value>> {
    state.store.logs(&run_id)
}
#[tauri::command]
pub fn clear_run_logs(state: State<'_>, run_id: String) -> Result<Vec<String>> {
    state.store.clear_run_logs(&run_id)
}
#[tauri::command]
pub async fn export_task(state: State<'_>, task_id: String, path: String) -> Result<()> {
    let core = state.inner().clone();
    blocking(move || archive::export(&core, &task_id, &PathBuf::from(path))).await
}
#[tauri::command]
pub async fn import_task(state: State<'_>, path: String) -> Result<Value> {
    let core = state.inner().clone();
    blocking(move || archive::import(&core, &PathBuf::from(path))).await
}
#[tauri::command]
pub async fn cleanup_history(state: State<'_>) -> Result<()> {
    let core = state.inner().clone();
    blocking(move || core.cleanup()).await
}
#[tauri::command]
pub fn open_data_dir(state: State<'_>) -> Result<()> {
    let mut command = Command::new("explorer.exe");
    util::hide(&mut command);
    command
        .arg(&state.data)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn verification_preview(state: State<'_>, serial: String) -> Result<Value> {
    use base64::Engine;
    let core = state.inner().clone();
    blocking(move || {
        let io = core.io_lock(&serial)?;
        let _guard = io.lock().map_err(|e| e.to_string())?;
        let bytes = core.adb().screen(&serial, || false)?;
        let (width, height) = image::ImageReader::with_format(
            std::io::Cursor::new(&bytes),
            image::ImageFormat::Png,
        )
        .into_dimensions()
        .map_err(|e| e.to_string())?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        Ok(json!({"width":width,"height":height,"preview":format!("data:image/png;base64,{encoded}")}))
    })
    .await
}

#[tauri::command]
pub async fn verification_start(
    state: State<'_>,
    serial: String,
    ids: Vec<String>,
    single: bool,
    task_id: Option<String>,
    options: Option<Value>,
) -> Result<String> {
    let core = state.inner().clone();
    blocking(move || core.verification.start(&core, serial, ids, single, task_id, options)).await
}

#[tauri::command]
pub fn verification_status(state: State<'_>, id: String) -> Result<Value> {
    state.verification.status(&id)
}

#[tauri::command]
pub fn verification_action(state: State<'_>, id: String, action: String) -> Result<()> {
    state.verification.action(&id, &action)
}

#[tauri::command]
pub async fn verification_evidence(
    state: State<'_>,
    id: String,
    asset: String,
) -> Result<String> {
    let core = state.inner().clone();
    blocking(move || core.verification.evidence(&id, &asset)).await
}

#[tauri::command]
pub async fn verification_save(
    state: State<'_>,
    selections: Vec<crate::verification::Selection>,
) -> Result<Value> {
    let core = state.inner().clone();
    blocking(move || core.verification.save(&core, selections)).await
}
