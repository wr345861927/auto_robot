//! Each pass owns its evidence, frozen asset versions and a read-only video worker.
//! Only a completed pass can be used as input to a calibration transaction.
use crate::{
    core::Core,
    matching::{self, fingerprint},
    util::{self, arr, b, n, s, Result},
    validation,
};
use base64::Engine;
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{atomic::Ordering, Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

pub enum Source {
    Device(String),
    Recording(PathBuf),
}

impl Source {
    pub fn parse(serial: Option<String>, video_path: Option<PathBuf>) -> Result<Self> {
        let serial = serial.filter(|value| !value.trim().is_empty());
        let Some(path) = video_path else {
            let serial = serial
                .filter(|value| !value.starts_with('-'))
                .ok_or("请选择在线设备")?;
            return Ok(Self::Device(serial));
        };
        if serial.is_some() {
            return Err("录屏视频和设备只能选择一种验证来源".into());
        }
        #[cfg(windows)]
        if !matches!(
            path.components().next(),
            Some(std::path::Component::Prefix(prefix)) if matches!(
                prefix.kind(),
                std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
            )
        ) {
            return Err("请选择本机磁盘中的录屏视频".into());
        }
        if !path.is_absolute() {
            return Err("请选择本地录屏视频".into());
        }
        let metadata = fs::symlink_metadata(&path)
            .map_err(|e| format!("无法读取录屏视频，请重新选择文件。{e}"))?;
        if !metadata.is_file() || util::is_link(&metadata) || metadata.len() == 0 {
            return Err("请选择非空的本地视频文件".into());
        }
        Ok(Self::Recording(path))
    }

    fn serial(&self) -> Option<&str> {
        match self {
            Self::Device(serial) => Some(serial),
            Self::Recording(_) => None,
        }
    }
}

fn recording_command(core: &Core) -> Result<Command> {
    let mut command = core.streams.worker_command()?;
    command.arg("--verify-recording");
    Ok(command)
}

fn start_worker(mut command: Command, spec: Value) -> Result<Child> {
    let stderr = if b(&spec, "previewOnly") {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr)
        .spawn()
        .map_err(|e| format!("无法启动验证引擎，请更新视频组件。{e}"))?;
    let input = child.stdin.as_mut().ok_or("验证引擎输入不可用")?;
    if writeln!(input, "{spec}").is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err("无法初始化验证引擎，请检查视频组件版本".into());
    }
    Ok(child)
}

pub fn recording_preview(core: &Core, path: &Path) -> Result<Value> {
    let spec = json!({"videoPath":path, "previewOnly":true});
    let mut child = start_worker(recording_command(core)?, spec)?;
    child.stdin.take();
    let output = util::finish_process(child, Duration::from_secs(15), || {
        core.exiting.load(Ordering::SeqCst)
    })
    .map_err(|_| "录屏预览超时或视频组件不可用，请检查文件和组件版本")?;
    let result: Value = serde_json::from_slice(&output).map_err(|_| "录屏预览返回异常")?;
    if s(&result, "phase") == "error" {
        return Err(s(&result, "problem").to_owned());
    }
    if !result["preview"].is_string() {
        return Err("未能读取录屏首帧，请检查视频组件版本".into());
    }
    Ok(result)
}

struct Snapshot {
    document: Value,
    digest: Option<String>,
}

struct Pass {
    serial: Option<String>,
    folder: PathBuf,
    assets: HashMap<String, Snapshot>,
    status: Mutex<Value>,
    input: Mutex<Option<ChildStdin>>,
    polled: Mutex<Instant>,
}

impl Drop for Pass {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Pass {
    fn send(&self, action: &str) -> Result<()> {
        let mut input = self.input.lock().map_err(|e| e.to_string())?;
        if let Some(pipe) = input.as_mut() {
            writeln!(pipe, "{action}").map_err(|e| e.to_string())?;
        }
        if action == "cancel" {
            input.take();
        }
        Ok(())
    }

    fn observe(&self, event: Value) {
        let Ok(mut state) = self.status.lock() else {
            return;
        };
        let asset = s(&event, "assetId");
        if self.assets.contains_key(asset) {
            state["results"][asset] = event["result"].clone();
        } else if let Some(object) = event.as_object() {
            for (key, value) in object {
                if key != "results" {
                    state[key] = value.clone();
                }
            }
        }
    }
}

pub struct Manager {
    active: Arc<Mutex<Option<Source>>>,
    passes: Mutex<HashMap<String, Arc<Pass>>>,
    root: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pass_id: String,
    asset_id: String,
    reviewed: bool,
    learn: Option<bool>,
}

fn black_bar_assets(tasks: &HashMap<String, Value>, scope: Option<&str>) -> HashSet<String> {
    let mut ids = HashSet::new();
    for (id, task) in tasks {
        if scope.is_some_and(|target| target != id) || s(task, "viewportMode") != "blackBars" {
            continue;
        }
        let closure = validation::closure(id, tasks).unwrap_or_else(|_| vec![id.clone()]);
        for child in closure {
            for node in arr(&tasks[&child], "nodes") {
                ids.extend(validation::asset_ids(&node["params"]));
            }
        }
    }
    ids
}

fn verification_scales(
    core: &Core,
    serial: &str,
    assets: &HashMap<String, Value>,
    snapshots: &HashMap<String, Snapshot>,
    black: &HashSet<String>,
    manifest: &mut [Value],
) -> Vec<Value> {
    let folders: HashSet<_> = snapshots
        .values()
        .map(|item| s(&item.document, "folderPath"))
        .collect();
    let mut personal: HashMap<String, Vec<Value>> = HashMap::new();
    let mut samples = Vec::new();
    let mut groups = HashMap::new();
    for (id, digest, mut hint) in matching::device_hints(&core.store, serial) {
        if let Some(snapshot) = snapshots.get(&id) {
            if snapshot.digest.as_ref() == Some(&digest) {
                personal.entry(id).or_default().push(hint);
            }
            continue;
        }
        let Some(asset) = assets.get(&id) else {
            continue;
        };
        let folder = s(asset, "folderPath");
        let last = &asset["matchHistory"][0];
        // 只复用已保存且与该设备倍率相符的原图命中，人工复核和综合分数不参与学习。
        if !folders.contains(folder)
            || !b(asset, "calibrated")
            || s(asset, "verifiedAt").is_empty()
            || b(last, "reviewed")
            || !last["pixelScore"].is_null()
            || n(last, "score", 0.) < 0.95
            || (n(last, "scaleX", 0.) - n(&hint, "x", 0.)).abs() > 1e-8
            || (n(last, "scaleY", 0.) - n(&hint, "y", 0.)).abs() > 1e-8
        {
            continue;
        }
        let bars = black.contains(&id) || asset["referenceViewport"].is_object();
        let group = (
            folder,
            bars,
            hint["width"].as_i64(),
            hint["height"].as_i64(),
            hint["viewport"].to_string(),
        );
        let seen = groups.entry(group).or_insert_with(HashSet::new);
        if seen.len() >= 16
            || seen.contains(&digest)
            || fingerprint(asset).as_ref() != Some(&digest)
        {
            continue;
        }
        hint["folderPath"] = json!(folder);
        hint["blackBars"] = json!(bars);
        hint["digest"] = json!(digest);
        seen.insert(digest);
        samples.push(hint);
    }
    for item in manifest {
        if let Some(hints) = personal.remove(s(item, "id")) {
            item["scaleHints"] = json!(hints);
        }
    }
    samples
}

impl Manager {
    pub fn new(data: &Path) -> Self {
        let root = data.join("verification");
        // Recover abandoned sessions only inside our UUID-named workspace.
        if let Ok(entries) = fs::read_dir(&root) {
            for entry in entries.flatten() {
                if uuid::Uuid::parse_str(&entry.file_name().to_string_lossy()).is_ok()
                    && entry.file_type().is_ok_and(|kind| kind.is_dir())
                {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }
        Self {
            active: Arc::new(Mutex::new(None)),
            passes: Mutex::new(HashMap::new()),
            root,
        }
    }

    pub fn relocate(&mut self, data: &Path) {
        // 仅在会话全部释放后切换，移除空的临时证据目录。
        let _ = fs::remove_dir(&self.root);
        self.root = data.join("verification");
    }

    pub fn ensure_idle(&self) -> Result<()> {
        if self.active.lock().map_err(|e| e.to_string())?.is_some()
            || !self.passes.lock().map_err(|e| e.to_string())?.is_empty()
        {
            return Err("请先结束素材验证并关闭复核窗口，再迁移数据".into());
        }
        Ok(())
    }

    // 入队方需持有锁直到登记设备所有权。录屏文件只占用验证会话，不占用设备。
    pub fn device_gate(
        &self,
        serial: &str,
        conflict: &str,
    ) -> Result<MutexGuard<'_, Option<Source>>> {
        let active = self.active.lock().map_err(|e| e.to_string())?;
        if active.as_ref().and_then(Source::serial) == Some(serial) {
            return Err(conflict.to_owned());
        }
        Ok(active)
    }

    fn get(&self, id: &str) -> Result<Arc<Pass>> {
        self.passes
            .lock()
            .map_err(|e| e.to_string())?
            .get(id)
            .cloned()
            .ok_or_else(|| "本轮验证已结束，请重新验证".into())
    }

    pub fn start(
        &self,
        core: &Core,
        source: Source,
        ids: Vec<String>,
        single: bool,
        task_id: Option<String>,
        options: Option<Value>,
    ) -> Result<String> {
        let options = matching::Options::parse(&options.unwrap_or_default())?;
        if options.mode == "legacy" {
            return Err("验证时请使用智能适配或指定倍率".into());
        }
        if core.exiting.load(Ordering::SeqCst) {
            return Err("应用正在退出".into());
        }
        let serial = source.serial();
        if single && serial.is_none() {
            return Err("录屏视频不能与仅当前页同时使用".into());
        }
        let (tasks, assets) = validation::maps(core)?;
        let black = black_bar_assets(&tasks, task_id.as_deref());
        let mut snapshots = HashMap::new();
        let mut manifest = vec![];
        for id in ids {
            if snapshots.contains_key(&id) {
                continue;
            }
            let asset = assets.get(&id).ok_or("素材已移除，请刷新素材库")?;
            if b(asset, "calibrated") {
                return Err(format!(
                    "「{}」已校准，请刷新素材库",
                    crate::assets::label(asset)
                ));
            }
            let digest = fingerprint(asset);
            manifest.push(json!({
                "mask":matching::mask(asset)?,
                "matchMode":options.mode, "scales":options.scales, "scaleHints":[],
                "folderPath":s(asset, "folderPath"),
                "id": id, "path": asset["path"], "digest": digest,
                "referenceWidth": asset["referenceWidth"], "referenceHeight": asset["referenceHeight"],
                "referenceViewport": asset["referenceViewport"],
                "blackBars": black.contains(&id) || asset["referenceViewport"].is_object()
            }));
            snapshots.insert(
                id,
                Snapshot {
                    document: asset.clone(),
                    digest,
                },
            );
        }
        if snapshots.is_empty() {
            return Err("范围内没有待校准素材".into());
        }
        let mut samples = vec![];
        let mut spec = json!({"single":single});
        let io;
        let _guard;
        let command = match &source {
            Source::Device(serial) => {
                if options.mode == "smart" {
                    samples = verification_scales(
                        core,
                        serial,
                        &assets,
                        &snapshots,
                        &black,
                        &mut manifest,
                    );
                }
                let mut command = core
                    .streams
                    .command(serial, &core.adb().path, 10, !single)?;
                command.arg("--verify");
                io = core.io_lock(serial)?;
                _guard = io.lock().map_err(|e| e.to_string())?;
                command
            }
            Source::Recording(path) => {
                spec["videoPath"] = json!(path);
                recording_command(core)?
            }
        };
        let mut owner = self.active.lock().map_err(|e| e.to_string())?;
        if owner.is_some() {
            return Err("上一轮验证仍在结束，请稍后重试".into());
        }
        if let Some(serial) = serial {
            if core
                .active
                .lock()
                .map_err(|e| e.to_string())?
                .contains(serial)
            {
                return Err("该设备有任务运行或排队，请先停止任务".into());
            }
        }
        let id = util::id();
        let folder = self.root.join(&id);
        util::mkdir(&folder)?;
        let pass = Arc::new(Pass {
            serial: serial.map(str::to_owned),
            folder,
            assets: snapshots,
            status: Mutex::new(json!({"phase":"starting", "results":{}})),
            input: Mutex::new(None),
            polled: Mutex::new(Instant::now()),
        });
        spec["directory"] = json!(pass.folder);
        spec["assets"] = Value::Array(manifest);
        spec["scaleSamples"] = Value::Array(samples);
        let mut child = start_worker(command, spec)?;
        let output = child.stdout.take().ok_or("验证引擎输出不可用")?;
        *pass.input.lock().map_err(|e| e.to_string())? = child.stdin.take();
        self.passes
            .lock()
            .map_err(|e| e.to_string())?
            .insert(id.clone(), pass.clone());
        *owner = Some(source);
        let active = self.active.clone();
        thread::spawn(move || {
            let mut last =
                json!({"phase":"error", "problem":"验证引擎意外退出，请检查视频组件和可用内存。"});
            for line in BufReader::new(output)
                .lines()
                .map_while(std::result::Result::ok)
            {
                let Ok(event) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if matches!(s(&event, "phase"), "done" | "error" | "cancelled") {
                    last = event;
                    break;
                }
                if pass
                    .polled
                    .lock()
                    .is_ok_and(|t| t.elapsed() > Duration::from_secs(120))
                {
                    let _ = pass.send("cancel");
                }
                pass.observe(event);
            }
            if let Ok(mut pipe) = pass.input.lock() {
                pipe.take();
            }
            let _ = child.wait();
            if let Ok(mut state) = pass.status.lock() {
                if let Some(fields) = state.as_object_mut() {
                    fields.remove("preview");
                }
            }
            if let Ok(mut lock) = active.lock() {
                lock.take();
            }
            pass.observe(last);
        });
        Ok(id)
    }

    pub fn status(&self, id: &str) -> Result<Value> {
        let pass = self.get(id)?;
        *pass.polled.lock().map_err(|e| e.to_string())? = Instant::now();
        let state = pass.status.lock().map_err(|e| e.to_string())?;
        Ok(state.clone())
    }

    pub fn action(&self, id: &str, action: &str) -> Result<()> {
        if action == "release" {
            if let Some(pass) = self.passes.lock().map_err(|e| e.to_string())?.remove(id) {
                let _ = pass.send("cancel");
            }
            return Ok(());
        }
        if !matches!(action, "finish" | "stopScan" | "reconnect") {
            return Err("验证操作无效".into());
        }
        let pass = self.get(id)?;
        if pass.serial.is_none() && action != "stopScan" {
            return Err("录屏验证仅支持停止处理或放弃验证".into());
        }
        pass.send(action)
    }

    pub fn evidence(&self, id: &str, asset: &str) -> Result<String> {
        let pass = self.get(id)?;
        let frame = {
            let status = pass.status.lock().map_err(|e| e.to_string())?;
            if s(&status, "phase") != "done" {
                return Err("验证尚未完成".into());
            }
            status["results"][asset]["frame"]
                .as_u64()
                .ok_or("没有匹配画面")?
        };
        let bytes =
            fs::read(pass.folder.join(format!("{frame}.jpg"))).map_err(|e| e.to_string())?;
        Ok(format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ))
    }

    pub fn save(&self, core: &Core, selections: Vec<Selection>) -> Result<Value> {
        let mut approved = HashMap::new();
        for selection in selections {
            let pass = self.get(&selection.pass_id)?;
            let key = &selection.asset_id;
            let status = pass.status.lock().map_err(|e| e.to_string())?;
            let result = &status["results"][key];
            let score = n(result, "score", 0.);
            if s(&status, "phase") != "done"
                || !pass.assets.contains_key(key)
                || arr(result, "boxes").len() != 1
                || score < 0.85
                || ((score < 0.95 || b(result, "requiresReview")) && !selection.reviewed)
                || approved.contains_key(key)
                || !result["frame"].is_u64()
                || n(result, "width", 0.) <= 0.
                || n(result, "height", 0.) <= 0.
                || n(result, "scaleX", 0.) <= 0.
                || n(result, "scaleY", 0.) <= 0.
            {
                return Err("所选项中包含未完成、未复核或位置不唯一的结果".into());
            }
            let result = result.clone();
            drop(status);
            approved.insert(
                key.clone(),
                (
                    pass,
                    result,
                    selection.reviewed,
                    selection.learn.unwrap_or(false),
                ),
            );
        }
        if approved.is_empty() {
            return Err("请勾选要保存的素材".into());
        }
        let mut connection = core.store.connection.lock().map_err(|e| e.to_string())?;
        let tx = connection.transaction().map_err(|e| e.to_string())?;
        let mut skipped = vec![];
        let mut saved = 0;
        let now = util::now();
        for (key, (pass, result, reviewed, learn)) in approved {
            let frozen = &pass.assets[&key];
            let body: Option<String> = tx
                .query_row(
                    "SELECT body FROM documents WHERE kind='asset' AND id=?1",
                    [&key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let current = body
                .as_deref()
                .map(|raw| core.store.decode_document("asset", raw))
                .transpose()?;
            let mut asset = frozen.document.clone();
            if current.as_ref() != Some(&asset)
                || b(&asset, "calibrated")
                || frozen.digest.is_none()
                || fingerprint(&asset) != frozen.digest
            {
                skipped.push(crate::assets::label(&asset));
                continue;
            }
            for (reference, dimension, scale) in [
                ("referenceWidth", "width", "scaleX"),
                ("referenceHeight", "height", "scaleY"),
            ] {
                if n(&asset, reference, 0.) <= 0. {
                    asset[reference] = json!(n(&result, dimension, 0.) / n(&result, scale, 1.));
                }
            }
            matching::record(&mut asset, &result, reviewed, learn);
            asset["calibrated"] = json!(true);
            asset["verifiedAt"] = json!(now);
            tx.execute(
                "UPDATE documents SET body=?1 WHERE kind='asset' AND id=?2",
                [asset.to_string(), key.clone()],
            )
            .map_err(|e| e.to_string())?;
            if let (Some(serial), Some(digest)) = (&pass.serial, &frozen.digest) {
                matching::remember(&tx, &key, serial, digest, &result, &result)
                    .map_err(|e| e.to_string())?;
            }
            saved += 1;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(json!({"saved":saved,"skipped":skipped}))
    }

    pub fn shutdown(&self) {
        if let Ok(mut passes) = self.passes.lock() {
            for (_, pass) in passes.drain() {
                let _ = pass.send("cancel");
            }
        }
    }
}
