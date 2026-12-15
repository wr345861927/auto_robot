use crate::{
    adb::Adb,
    storage::Store,
    util::{self, arr, b, n, s, Result},
    vision::Vision,
};
use base64::Engine;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::Emitter;
pub struct Core {
    pub store: Store,
    pub data: PathBuf,
    pub resource: PathBuf,
    pub source: PathBuf,
    pub vision: Vision,
    pub streams: crate::stream::Streams,
    pub verification: crate::verification::Manager,
    pub frames: Mutex<HashMap<String, Value>>,
    pub controls: Mutex<HashMap<String, Arc<crate::runtime::Control>>>,
    pub queues: Mutex<HashMap<String, VecDeque<crate::runtime::Job>>>,
    pub active: Mutex<HashSet<String>>,
    pub io_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    pub schedule_lock: Mutex<()>,
    pub app: Mutex<Option<tauri::AppHandle>>,
    pub exiting: AtomicBool,
}
impl Core {
    pub fn open(data: PathBuf, resource: PathBuf) -> Result<Arc<Self>> {
        for folder in ["assets", "frames", "runs"] {
            util::mkdir(&data.join(folder))?;
        }
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let core = Arc::new(Self {
            verification: crate::verification::Manager::new(&data),
            store: Store::open(&data.join("auto-robot.sqlite3"))?,
            vision: Vision::new(resource.clone(), source.clone()),
            streams: crate::stream::Streams::new(resource.clone(), source.clone()),
            data,
            resource,
            source,
            frames: Mutex::new(HashMap::new()),
            controls: Mutex::new(HashMap::new()),
            queues: Mutex::new(HashMap::new()),
            active: Mutex::new(HashSet::new()),
            io_locks: Mutex::new(HashMap::new()),
            schedule_lock: Mutex::new(()),
            app: Mutex::new(None),
            exiting: AtomicBool::new(false),
        });
        core.remove_legacy_presets()?;
        for mut run in core.store.list("run")? {
            if ["queued", "running", "pausing", "paused"].contains(&s(&run, "status")) {
                run["status"] = json!("interrupted");
                run["finishedAt"] = json!(util::now());
                run["error"] = json!("应用退出或中断，需手动重新启动");
                core.store.put("run", s(&run, "id"), &run)?;
            }
        }
        // Recompute schedule deadlines at startup: missed events are never replayed.
        for mut schedule in core.store.list("schedule")? {
            schedule["nextRunAt"] = crate::schedule::next(&schedule, chrono::Local::now())
                .map(|d| json!(d.to_rfc3339()))
                .unwrap_or(Value::Null);
            core.store.put("schedule", s(&schedule, "id"), &schedule)?;
        }
        core.cleanup()?;
        Ok(core)
    }
    // 仅清理旧版本固定 ID 的预置内容，不按前缀删除用户数据。
    fn remove_legacy_presets(&self) -> Result<()> {
        let mut connection = self.store.connection.lock().map_err(|e| e.to_string())?;
        let transaction = connection.transaction().map_err(|e| e.to_string())?;
        let completed: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM documents WHERE kind='meta' AND id='presets-removed-v1')",
            [], |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        if completed {
            return Ok(());
        }
        for id in [
            "preset-close-one",
            "preset-close-popups",
            "preset-home",
            "preset-use-stamina-once",
            "preset-stamina",
            "preset-rally-once",
            "preset-rally",
            "preset-heal-once",
            "preset-heal",
            "preset-refine-once",
            "preset-refine",
            "preset-image-click",
            "preset-inspect",
            "preset-repeat-body",
            "preset-repeat",
        ] {
            transaction.execute(
                "DELETE FROM documents WHERE (kind='task' AND id=?1) OR (kind='schedule' AND json_extract(body, '$.taskId')=?1)",
                [id],
            ).map_err(|e| e.to_string())?;
        }
        for id in [
            "preset-rally",
            "preset-close",
            "preset-close2",
            "preset-create-rally",
            "preset-hero",
            "preset-monster",
            "preset-monster-selected",
            "preset-march",
            "preset-search",
            "preset-search2",
            "preset-search-monster",
            "preset-wilderness",
            "preset-stamina-prompt",
            "preset-use",
            "preset-cancel",
            "preset-town",
            "preset-attribute-increase",
            "preset-replace",
            "preset-refine",
            "preset-refine-again",
            "preset-intel",
            "preset-heal",
            "preset-confirm",
            "preset-help",
            "preset-already-rallied",
            "preset-back",
            "preset-lord-stamina",
            "preset-claim",
            "preset-claim-stamina",
        ] {
            // 旧版只复制到此固定位置，不使用数据库中的任意文件路径。
            let path = self.data.join("assets").join(format!("{id}.jpg"));
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
            transaction
                .execute("DELETE FROM documents WHERE kind='asset' AND id=?1", [id])
                .map_err(|e| e.to_string())?;
        }
        transaction
            .execute(
                "DELETE FROM documents WHERE kind='meta' AND id='seeded'",
                [],
            )
            .map_err(|e| e.to_string())?;
        transaction.execute(
            "INSERT INTO documents(kind,id,body) VALUES ('meta','presets-removed-v1','{\"version\":1}')",
            [],
        ).map_err(|e| e.to_string())?;
        transaction.commit().map_err(|e| e.to_string())
    }
    pub fn settings(&self) -> Value {
        let mut settings = json!({"adbPath":"","previewIntervalMs":1000,"retentionDays":7,"visionWorkers":2,"screenSource":"screenshot","streamFps":10});
        if let Ok(saved) = self.store.get("settings", "app") {
            if let Some(values) = saved.as_object() {
                for (key, value) in values {
                    settings[key] = value.clone();
                }
            }
        }
        settings
    }
    pub fn adb(&self) -> Adb {
        let settings = self.settings();
        let configured = s(&settings, "adbPath");
        let bundled = self.resource.join("adb/adb.exe");
        Adb {
            path: if !configured.is_empty() {
                PathBuf::from(configured)
            } else if bundled.is_file() || !cfg!(debug_assertions) {
                bundled
            } else {
                self.source.join("resources/adb/adb.exe")
            },
        }
    }
    pub fn io_lock(&self, serial: &str) -> Result<Arc<Mutex<()>>> {
        let mut locks = self.io_locks.lock().map_err(|e| e.to_string())?;
        Ok(locks
            .entry(serial.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone())
    }
    pub fn emit(&self, event: &str, value: Value) {
        if let Ok(app) = self.app.lock() {
            if let Some(app) = app.as_ref() {
                let _ = app.emit(event, value);
            }
        }
    }
    pub fn log(&self, run: &str, level: &str, node: Option<&str>, message: &str, data: Value) {
        if let Ok(entry) = self.store.log(run, level, node, message, data) {
            self.emit("run-log", entry);
        }
    }
    pub fn update_run(&self, id: &str, updates: Value) -> Result<Value> {
        let run = self.store.patch("run", id, &updates)?;
        self.emit("run-updated", run.clone());
        Ok(run)
    }
    pub fn capture(&self, serial: &str, cancelled: impl Fn() -> bool) -> Result<Value> {
        if cancelled() {
            return Err("运行已停止".into());
        }
        let io = self.io_lock(serial)?;
        let guard = io.lock().map_err(|e| e.to_string())?;
        let bytes = self.adb().screen(serial, &cancelled)?;
        drop(guard);
        if cancelled() {
            return Err("运行已停止".into());
        }
        self.streams.invalidate(serial);
        self.register_frame(serial, bytes, json!({"source":"adb"}))
    }
    pub fn current_screen(&self, serial: &str, cancelled: impl Fn() -> bool) -> Result<Value> {
        if let Some(fps) = self.streams.active_run_fps(serial)? {
            return self.video_screen_with_fps(serial, fps, cancelled);
        }
        let settings = self.settings();
        self.current_screen_with_policy(serial, &settings, cancelled)
    }
    pub fn current_screen_with_policy(
        &self,
        serial: &str,
        policy: &Value,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value> {
        if s(policy, "screenSource") != "video" {
            return self.capture(serial, cancelled);
        }
        match self.video_screen_with_fps(serial, n(policy, "streamFps", 10.0) as u64, &cancelled) {
            Ok(frame) => Ok(frame),
            Err(error) => {
                let mut frame = self.capture(serial, &cancelled)?;
                frame["fallbackReason"] = json!(error);
                Ok(frame)
            }
        }
    }
    /// 预览直接读取视频流；异常交给界面提示，不触发 ADB 补拍。
    pub fn video_screen(&self, serial: &str, cancelled: impl Fn() -> bool) -> Result<Value> {
        let settings = self.settings();
        self.video_screen_with_fps(serial, n(&settings, "streamFps", 10.0) as u64, cancelled)
    }
    pub fn video_screen_with_fps(
        &self,
        serial: &str,
        fps: u64,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value> {
        let result = self
            .streams
            .frame(serial, &self.adb().path, fps, &cancelled);
        if cancelled() {
            return Err("运行已停止".into());
        }
        let mut metadata = result?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(s(&metadata, "png"))
            .map_err(|e| format!("视频帧编码无效: {e}"))?;
        metadata.as_object_mut().unwrap().remove("png");
        metadata["source"] = json!("video");
        self.register_frame(serial, bytes, metadata)
    }
    fn register_frame(&self, serial: &str, bytes: Vec<u8>, metadata: Value) -> Result<Value> {
        // 这里只需要尺寸；避免视频帧刚解码、编码为 PNG 后又在 Rust 中完整解码。
        let (width, height) =
            image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Png)
                .into_dimensions()
                .map_err(|e| format!("截图 PNG 无效: {e}"))?;
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return Err("屏幕尺寸无效".into());
        }
        let id = util::id();
        let path = self.data.join("frames").join(format!("{id}.png"));
        fs::write(&path, &bytes).map_err(|e| e.to_string())?;
        let mut frame = json!({"id":id,"serial":serial,"path":path,"width":width,"height":height,"capturedAt":util::now()});
        if let Some(metadata) = metadata.as_object() {
            for key in ["source", "capturedAt", "sequence", "ageMs"] {
                if let Some(value) = metadata.get(key) {
                    frame[key] = value.clone();
                }
            }
        }
        {
            let mut frames = self.frames.lock().map_err(|e| e.to_string())?;
            // Retain only paths and dimensions; previews are returned, not cached.
            frames.insert(id, frame.clone());
            if frames.len() > 240 {
                let mut old: Vec<_> = frames
                    .values()
                    .map(|v| (s(v, "capturedAt").to_string(), s(v, "id").to_string()))
                    .collect();
                old.sort();
                for (_, id) in old.into_iter().take(40) {
                    if let Some(f) = frames.remove(&id) {
                        let _ = fs::remove_file(s(&f, "path"));
                    }
                }
            }
        }
        frame["dataUrl"] = json!(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ));
        Ok(frame)
    }
    pub fn frame(&self, id: &str) -> Result<Value> {
        self.frames
            .lock()
            .map_err(|e| e.to_string())?
            .get(id)
            .cloned()
            .ok_or("截图已过期，请重新截图".into())
    }
    pub fn import_asset(&self, path: &Path) -> Result<Value> {
        let metadata = fs::metadata(path).map_err(|e| e.to_string())?;
        if !metadata.is_file() || metadata.len() > 30 * 1024 * 1024 {
            return Err("图片必须是 30MB 以内的文件".into());
        }
        let image = image::open(path).map_err(|e| e.to_string())?;
        if image.width() > 16384 || image.height() > 16384 {
            return Err("图片尺寸过大".into());
        }
        let id = util::id();
        let target = self.data.join("assets").join(format!("{id}.png"));
        image.save(&target).map_err(|e| e.to_string())?;
        let value = json!({"id":id,"name":path.file_stem().unwrap_or_default().to_string_lossy(),"path":target,"width":image.width(),"height":image.height(),"calibrated":false,"createdAt":util::now()});
        self.store.put("asset", s(&value, "id"), &value)?;
        Ok(value)
    }
    pub fn crop(
        &self,
        frame_id: &str,
        name: &str,
        rect: &Value,
        viewport_mode: &str,
    ) -> Result<Value> {
        if !["", "screen", "blackBars"].contains(&viewport_mode) {
            return Err("显示区域模式无效".into());
        }
        let frame = self.frame(frame_id)?;
        let img = image::open(s(&frame, "path")).map_err(|e| e.to_string())?;
        let (x, y, w, h) = rect_bounds(rect, img.width(), img.height())?;
        let viewport = if viewport_mode == "blackBars" {
            Some(self.frame_viewport(&frame, &json!({"viewportMode":"blackBars"}), &|| false)?)
        } else {
            None
        };
        let crop = img.crop_imm(x, y, w, h);
        let id = util::id();
        let target = self.data.join("assets").join(format!("{id}.png"));
        crop.save(&target).map_err(|e| e.to_string())?;
        let mut value = json!({"id":id,"name":name,"path":target,"width":w,"height":h,"calibrated":false,"referenceWidth":img.width(),"referenceHeight":img.height(),"createdAt":util::now()});
        if let Some(viewport) = viewport {
            value["referenceViewport"] = viewport;
        }
        self.store.put("asset", s(&value, "id"), &value)?;
        Ok(value)
    }
    pub fn asset_image(&self, id: &str) -> Result<String> {
        let asset = self.store.get("asset", id)?;
        let bytes = fs::read(s(&asset, "path")).map_err(|e| e.to_string())?;
        let mime = if bytes.starts_with(b"\x89PNG") {
            "image/png"
        } else {
            "image/jpeg"
        };
        Ok(format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ))
    }
    pub fn inspect(
        &self,
        frame: &Value,
        kind: &str,
        params: &Value,
        assets: Option<&HashMap<String, Value>>,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value> {
        self.inspect_inner(frame, kind, params, assets, None, &cancelled)
    }
    fn inspect_inner(
        &self,
        frame: &Value,
        kind: &str,
        params: &Value,
        assets: Option<&HashMap<String, Value>>,
        current_viewport: Option<&Value>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Value> {
        if kind == "smartOcr" {
            return crate::smart_ocr::inspect(self, frame, params, assets.is_some(), cancelled);
        }
        if kind == "geometry" {
            return self.adapt_action(
                frame,
                params,
                params,
                s(params, "previewKind"),
                assets,
                cancelled,
            );
        }
        if kind == "viewport" {
            return self.vision.request(
                json!({"operation":"viewport","imagePath":frame["path"]}),
                1,
                cancelled,
            );
        }
        let mut request = params.clone();
        let mut fingerprints = HashMap::new();
        let mut owners = HashMap::new();
        request["imagePath"] = frame["path"].clone();
        let frame_w = n(frame, "width", 0.0);
        let frame_h = n(frame, "height", 0.0);
        let reference_w = n(params, "calibrationWidth", frame_w);
        let reference_h = n(params, "calibrationHeight", frame_h);
        if (reference_w > reference_h) != (frame_w > frame_h) {
            return Err("屏幕方向与任务参考方向不同，请恢复方向后识别".into());
        }
        let viewport = match current_viewport {
            Some(viewport) => viewport.clone(),
            None => self.frame_viewport(frame, params, cancelled)?,
        };
        let geometry = if params.get("roi").is_some_and(|r| r.is_object()) {
            if params.get("calibrationWidth").is_none() && params.get("calibrationHeight").is_none()
            {
                // 普通素材验证的框选区域已经属于当前帧；跨设备预览才携带任务参考尺寸。
                Some(crate::adaptation::Transform {
                    sx: 1.0,
                    sy: 1.0,
                    tx: 0.0,
                    ty: 0.0,
                })
            } else {
                Some(self.adapt_geometry_in_viewport(frame, params, assets, &viewport, cancelled)?)
            }
        } else {
            None
        };
        match kind {
            "match" => {
                request["operation"] = json!("match_templates");
                let options = crate::matching::Options::parse(params)?;
                let base = &options.scales;
                request["matchMode"] = json!(options.mode);
                let mut templates = Vec::new();
                let load = |id: &str| -> Result<Value> {
                    match assets {
                        Some(assets) => assets
                            .get(id)
                            .cloned()
                            .ok_or_else(|| "运行素材快照缺失".into()),
                        None => self.store.get("asset", id),
                    }
                };
                let mut selected = Vec::new();
                for value in arr(params, "assetIds") {
                    let id = value.as_str().ok_or("素材 ID 无效")?;
                    let asset = load(id)?;
                    let versions = crate::matching::versions(&asset);
                    selected.push((id.to_string(), asset));
                    if assets.is_some() || !b(params, "originalOnly") {
                        for key in versions {
                            let version = load(&key)?;
                            if b(&version, "calibrated") {
                                owners.insert(
                                    key.clone(),
                                    (id.to_string(), s(&version, "name").to_string()),
                                );
                                selected.push((key, version));
                            }
                        }
                    }
                }
                let mut seen = std::collections::HashSet::new();
                for (key, asset) in selected {
                    if !seen.insert(key.clone()) {
                        continue;
                    }
                    let id = key.as_str();
                    let rw = n(&asset, "referenceWidth", frame_w);
                    let rh = n(&asset, "referenceHeight", frame_h);
                    if rw <= 0.0 || rh <= 0.0 {
                        return Err(format!(
                            "素材「{}」的参考尺寸无效，请在制作端重新采集",
                            s(&asset, "name")
                        ));
                    }
                    if (rw > rh) != (frame_w > frame_h) {
                        return Err(format!(
                            "素材「{}」的参考方向与当前屏幕不同",
                            s(&asset, "name")
                        ));
                    }
                    let reference = if s(params, "viewportMode") == "blackBars" {
                        let reference = &asset["referenceViewport"];
                        if !crate::adaptation::rect_valid(reference, rw, rh) {
                            return Err(format!(
                                "素材「{}」缺少有效的原始内容区，请制作方重新采集后导出",
                                s(&asset, "name")
                            ));
                        }
                        reference.clone()
                    } else {
                        crate::adaptation::full(rw, rh)
                    };
                    let rx = n(&viewport, "width", 0.0) / n(&reference, "width", 1.0);
                    let ry = n(&viewport, "height", 0.0) / n(&reference, "height", 1.0);
                    let mut hint = None;
                    let scales = match options.mode.as_str() {
                        "smart" => {
                            if !s(frame, "serial").is_empty() {
                                if let Some(digest) = crate::matching::fingerprint(&asset) {
                                    hint = crate::matching::lookup(
                                        &self.store,
                                        id,
                                        &digest,
                                        frame,
                                        &viewport,
                                    );
                                    fingerprints.insert(id.to_string(), digest);
                                }
                            }
                            [(1., 1.), (rx, rx), (ry, ry), (rx, ry)]
                                .into_iter()
                                .filter(|(x, y)| (0.1..=5.).contains(x) && (0.1..=5.).contains(y))
                                .map(|(x, y)| json!({"x":x,"y":y}))
                                .collect()
                        }
                        "legacy" => crate::adaptation::scales_xy(base, rx, ry),
                        "manual" => base.iter().map(|v| json!({"x":v,"y":v})).collect(),
                        _ => vec![json!({"x":1.0,"y":1.0})],
                    };
                    templates.push(json!({
                        "id":id, "path":asset["path"], "scalesXY":scales, "scaleHint":hint,
                        "mask": crate::matching::mask(&asset)?,
                        "stableVerified": b(&asset, "stableVerified") && b(&asset, "calibrated"),
                        "learnScale": fingerprints.contains_key(id) && geometry.is_none()
                    }));
                }
                if templates.is_empty() {
                    return Err("请至少选择一张匹配素材".into());
                }
                request["templates"] = json!(templates);
                request.as_object_mut().unwrap().remove("scales");
                request["refineScales"] = json!(true);
            }
            "ocr" => request["operation"] = json!("ocr"),
            _ => return Err("识别类型无效".into()),
        }
        if let Some(transform) = geometry {
            let mapped = transform.rect(&params["roi"]);
            // Partial OCR text may be a different number; never silently clip it.
            if !crate::adaptation::rect_valid(&mapped, frame_w, frame_h) {
                return Err("适配后的识别区域超出当前屏幕，请检查锚点或布局方式".into());
            }
            let x = n(&mapped, "x", 0.0).floor();
            let y = n(&mapped, "y", 0.0).floor();
            let right = (n(&mapped, "x", 0.0) + n(&mapped, "width", 0.0))
                .ceil()
                .min(frame_w);
            let bottom = (n(&mapped, "y", 0.0) + n(&mapped, "height", 0.0))
                .ceil()
                .min(frame_h);
            request["roi"] = json!({"x":x,"y":y,"width":right-x,"height":bottom-y});
        }
        let applied_roi = request.get("roi").cloned();
        let mut result = self.vision.request(
            request,
            n(&self.settings(), "visionWorkers", 2.0) as usize,
            &cancelled,
        )?;
        if cancelled() {
            return Err("运行已停止".into());
        }
        if kind == "match" && result["matchingVersion"].as_u64() != Some(3) {
            return Err("视觉引擎版本不支持跨设备适配，请更新完整软件包".into());
        }
        result["viewport"] = viewport;
        if let Some(transform) = geometry {
            result["adaptation"] = transform.json();
            result["roi"] = applied_roi.unwrap_or(Value::Null);
        }
        if kind == "ocr" {
            let confidence = n(&result, "confidence", 0.0);
            let number = if confidence >= n(params, "minConfidence", 0.6) {
                util::parse_number(s(&result, "text"))
            } else {
                Value::Null
            };
            result["number"] = number;
            result["numericValid"] = json!(!result["number"].is_null());
            result["found"] = json!(
                !s(&result, "text").trim().is_empty()
                    && confidence >= n(params, "minConfidence", 0.6)
            );
            result["usedDefault"] = json!(false);
            let default_value = s(params, "defaultValue");
            if !default_value.trim().is_empty()
                && (!b(&result, "found") || (b(params, "numeric") && !b(&result, "numericValid")))
            {
                let default_number = util::parse_number(default_value);
                if b(params, "numeric") && default_number.is_null() {
                    return Err("OCR 默认值必须是有效的单一数字".into());
                }
                result["text"] = json!(default_value);
                result["number"] = default_number;
                result["numericValid"] = json!(!result["number"].is_null());
                result["found"] = json!(true);
                result["usedDefault"] = json!(true);
            }
        }
        if kind == "match"
            && b(&result, "found")
            && b(&result, "learnScale")
            && n(&result, "score", 0.) >= 0.95
            && geometry.is_none()
        {
            let id = s(&result, "assetId");
            if let Some(digest) = fingerprints.get(id) {
                if let Ok(db) = self.store.connection.lock() {
                    let _ = crate::matching::remember(
                        &db,
                        id,
                        s(frame, "serial"),
                        digest,
                        frame,
                        &result,
                    );
                }
            }
        }
        if let Some(object) = result.as_object_mut() {
            object.remove("learnScale");
        }
        if kind == "match"
            && b(&result, "found")
            && assets.is_none()
            && !b(&result, "requiresReview")
        {
            let id = s(&result, "assetId");
            let mut asset = self.store.get("asset", id)?;
            asset["calibrated"] = json!(true);
            // Template pixels remain tied to their original capture dimensions.
            if n(&asset, "referenceWidth", 0.0) <= 0.0 || n(&asset, "referenceHeight", 0.0) <= 0.0 {
                let sx = n(&result, "scaleX", 1.0).max(0.1);
                let sy = n(&result, "scaleY", 1.0).max(0.1);
                asset["referenceWidth"] = json!(n(frame, "width", 0.0) / sx);
                asset["referenceHeight"] = json!(n(frame, "height", 0.0) / sy);
            }
            crate::matching::record(&mut asset, &result, false, false);
            asset["verifiedAt"] = json!(util::now());
            self.store.put("asset", id, &asset)?;
        }
        if let Some((primary, name)) = owners.get(s(&result, "assetId")) {
            result["versionId"] = result["assetId"].clone();
            result["versionName"] = json!(name);
            result["assetId"] = json!(primary);
        }
        Ok(result)
    }
    /// Final coordinate preparation, shared by the interpreter and read-only previews.
    pub fn adapt_action(
        &self,
        frame: &Value,
        params: &Value,
        located_action: &Value,
        kind: &str,
        assets: Option<&HashMap<String, Value>>,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value> {
        if !["click", "longPress", "swipe"].contains(&kind) {
            return Err("此节点没有可预览的动作坐标".into());
        }
        let mut action = located_action.clone();
        let coordinates: &[(&str, &str)] = if kind == "swipe" {
            &[("x1", "y1"), ("x2", "y2")]
        } else {
            &[("x", "y")]
        };
        if kind == "swipe" || params.get("x").is_some() {
            let viewport = self.frame_viewport(frame, params, &cancelled)?;
            let transform =
                self.adapt_geometry_in_viewport(frame, params, assets, &viewport, &cancelled)?;
            action["viewport"] = viewport;
            for (x_key, y_key) in coordinates {
                let (x, y) =
                    transform.point(n(params, x_key, f64::NAN), n(params, y_key, f64::NAN));
                action[x_key] = json!(x.round());
                action[y_key] = json!(y.round());
            }
            action["appliedTransform"] = transform.json();
        }
        for (x_key, y_key) in coordinates {
            let x = n(&action, x_key, f64::NAN);
            let y = n(&action, y_key, f64::NAN);
            if !x.is_finite()
                || !y.is_finite()
                || x < 0.0
                || y < 0.0
                || x.round() >= n(frame, "width", 0.0)
                || y.round() >= n(frame, "height", 0.0)
            {
                return Err("适配后的动作坐标超出当前屏幕，没有发送操作".into());
            }
        }
        Ok(action)
    }
    pub fn adapt_geometry(
        &self,
        frame: &Value,
        params: &Value,
        assets: Option<&HashMap<String, Value>>,
        cancelled: impl Fn() -> bool,
    ) -> Result<crate::adaptation::Transform> {
        let viewport = self.frame_viewport(frame, params, &cancelled)?;
        self.adapt_geometry_in_viewport(frame, params, assets, &viewport, &cancelled)
    }
    fn frame_viewport(
        &self,
        frame: &Value,
        params: &Value,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Value> {
        let viewport = if s(params, "viewportMode") == "blackBars" {
            self.vision.request(
                json!({"operation":"viewport","imagePath":frame["path"]}),
                1,
                &cancelled,
            )?["bounds"]
                .clone()
        } else {
            crate::adaptation::full(n(frame, "width", 0.0), n(frame, "height", 0.0))
        };
        if !crate::adaptation::rect_valid(
            &viewport,
            n(frame, "width", 0.0),
            n(frame, "height", 0.0),
        ) {
            return Err("当前画面的显示区域无效".into());
        }
        Ok(viewport)
    }
    fn adapt_geometry_in_viewport(
        &self,
        frame: &Value,
        params: &Value,
        assets: Option<&HashMap<String, Value>>,
        viewport: &Value,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::adaptation::Transform> {
        let a = &params["adaptation"];
        let found = if s(a, "mode") == "anchor" {
            let id = s(a, "assetId");
            let selected = match assets {
                Some(values) => values.clone(),
                None => {
                    let mut values = HashMap::new();
                    values.insert(id.to_string(), self.store.get("asset", id)?);
                    values
                }
            };
            // Use this exact frame; nested matching has no ROI or anchor.
            let result = self.inspect_inner(
                frame,
                "match",
                &json!({"assetIds":[id],"threshold":n(a,"threshold",0.9),"requireUnique":true,"viewportMode":params["viewportMode"]}),
                Some(&selected),
                Some(viewport),
                &cancelled,
            )?;
            if !b(&result, "found") {
                return Err(format!(
                    "当前页面未找到唯一可信图片锚点（{}），没有发送操作",
                    s(&result, "reason")
                ));
            }
            Some(result["bounds"].clone())
        } else {
            None
        };
        crate::adaptation::transform(frame, params, &viewport, found.as_ref())
    }
    /// Reject manual input while a task owns the device and fence a paused run's
    /// cached screenshot. Callers must already hold the device I/O lock.
    fn ensure_manual_allowed(&self, serial: &str) -> Result<()> {
        if self
            .verification
            .device
            .lock()
            .map_err(|e| e.to_string())?
            .as_deref()
            == Some(serial)
        {
            return Err("该设备正在验证素材，请直接在手机上操作".into());
        }
        for run in self.store.list("run")? {
            if s(&run, "deviceSerial") != serial {
                continue;
            }
            let status = s(&run, "status");
            if ["running", "pausing"].contains(&status) {
                return Err("请先暂停此设备正在运行的任务".into());
            }
            if status == "paused" {
                let control = self
                    .controls
                    .lock()
                    .map_err(|e| e.to_string())?
                    .get(s(&run, "id"))
                    .cloned();
                if let Some(control) = control {
                    if !control.paused.load(Ordering::SeqCst)
                        || control.permits.load(Ordering::SeqCst) > 0
                    {
                        return Err("任务正在恢复或单步执行，请等待再次暂停".into());
                    }
                    control.refresh.store(true, Ordering::SeqCst);
                    control.shared.revision.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        Ok(())
    }
    pub fn manual(&self, serial: &str, action: &Value) -> Result<()> {
        if self.exiting.load(Ordering::SeqCst) {
            return Err("应用正在退出".into());
        }
        let io = self.io_lock(serial)?;
        let _guard = io.lock().map_err(|e| e.to_string())?;
        // Check after taking the same lock used by queued task actions, so a
        // manual command cannot overlap a task that has just resumed.
        self.ensure_manual_allowed(serial)?;
        self.adb().action(serial, s(action, "type"), action, || {
            self.exiting.load(Ordering::SeqCst)
        })
    }
    /// 预览手势直接写入 scrcpy 控制通道，不经过 ADB `input`，因此可以实时连续发送。
    pub fn touch(&self, serial: &str, request: &Value) -> Result<Value> {
        if self.exiting.load(Ordering::SeqCst) {
            return Err("应用正在退出".into());
        }
        let io = self.io_lock(serial)?;
        let _guard = io.lock().map_err(|e| e.to_string())?;
        self.ensure_manual_allowed(serial)?;
        self.streams.touch(serial, request.clone())
    }
    pub fn stop_all(&self) {
        if let Ok(controls) = self.controls.lock() {
            for control in controls.values() {
                control.stop.store(true, Ordering::SeqCst);
            }
        }
    }
    pub fn shutdown(&self) {
        self.exiting.store(true, Ordering::SeqCst);
        self.stop_all();
        self.verification.shutdown();
        self.vision.shutdown();
        self.streams.shutdown();
    }
    pub fn delete_runs(&self, run_id: Option<&str>) -> Result<Vec<String>> {
        let controls = self.controls.lock().map_err(|e| e.to_string())?;
        let runs: Vec<Value> = self
            .store
            .list("run")?
            .into_iter()
            .filter(|run| run_id.is_none_or(|id| s(run, "id") == id))
            .collect();
        if runs.iter().any(|run| {
            controls.contains_key(s(run, "id"))
                || ["queued", "running", "pausing", "paused"].contains(&s(run, "status"))
        }) {
            return Err("请先停止任务并等待运行结束，再删除运行记录".into());
        }
        let mut deleted = Vec::new();
        for run in runs {
            let id = s(&run, "id");
            // 仅允许删除运行目录下以 UUID 命名的记录目录。
            uuid::Uuid::parse_str(id).map_err(|_| "运行记录 ID 无效".to_string())?;
            let path = self.data.join("runs").join(id);
            if path.is_dir() {
                fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
            }
            self.store.delete_run(id)?;
            deleted.push(id.to_string());
        }
        Ok(deleted)
    }
    pub fn cleanup(&self) -> Result<()> {
        let days = n(&self.settings(), "retentionDays", 7.0).clamp(1.0, 365.0) as i64;
        let cutoff = chrono::Utc::now() - chrono::Duration::days(days);
        for run in self.store.list("run")? {
            if ["queued", "running", "pausing", "paused"].contains(&s(&run, "status")) {
                continue;
            }
            if chrono::DateTime::parse_from_rfc3339(s(&run, "startedAt")).is_ok_and(|d| d < cutoff)
            {
                let id = s(&run, "id");
                if uuid::Uuid::parse_str(id).is_ok() {
                    let path = self.data.join("runs").join(id);
                    if path.is_dir() {
                        fs::remove_dir_all(path).map_err(|e| e.to_string())?;
                    }
                }
                self.store.delete_run(id)?;
            }
        }
        for entry in fs::read_dir(self.data.join("frames")).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.file_type().map_err(|e| e.to_string())?.is_file()
                && entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|m| m.elapsed().ok())
                    .is_some_and(|d| d > Duration::from_secs(86400))
            {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }
}
pub fn rect_bounds(rect: &Value, width: u32, height: u32) -> Result<(u32, u32, u32, u32)> {
    let get = |key: &str| -> Result<u32> {
        let value = rect
            .get(key)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("区域缺少 {key}"))?;
        if !value.is_finite() || value < 0.0 || value > 16384.0 {
            return Err("区域坐标无效".into());
        }
        Ok(value.round() as u32)
    };
    let (x, y, w, h) = (get("x")?, get("y")?, get("width")?, get("height")?);
    if w == 0 || h == 0 || x + w > width || y + h > height {
        return Err("区域超出截图范围".into());
    }
    Ok((x, y, w, h))
}
