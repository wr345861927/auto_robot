//! Explicit, device-free interpreter integration diagnostic. Never runs at startup.
use super::*;

fn task() -> Value {
    json!({"schemaVersion":1,"id":"parallel-diagnostic","name":"并行诊断","category":"general","entryNodeId":"fork","variables":{"value":0,"after":0},"limits":{"maxDurationSecs":8,"maxSteps":100,"maxConsumables":0},"nodes":[
        {"id":"fork","type":"parallel","label":"开始","params":{"freshScreen":false,"joinId":"join","output":"result","branches":[{"id":"a","name":"A"},{"id":"b","name":"B"}]}},
        {"id":"wa","type":"wait","label":"等待 A","params":{"durationMs":350}},
        {"id":"wb","type":"wait","label":"等待 B","params":{"durationMs":350}},
        {"id":"a","type":"setVariable","label":"计算 A","params":{"name":"value","expression":"1"}},
        {"id":"b","type":"setVariable","label":"计算 B","params":{"name":"value","expression":"2"}},
        {"id":"join","type":"join","label":"汇合","params":{"parallelId":"fork"}},
        {"id":"after","type":"setVariable","label":"汇合后","params":{"name":"after","expression":"after + 1"}}
    ],"edges":[
        {"source":"fork","target":"wa","sourceHandle":"a"}, {"source":"fork","target":"wb","sourceHandle":"b"},
        {"source":"wa","target":"a","sourceHandle":"success"}, {"source":"wb","target":"b","sourceHandle":"success"},
        {"source":"a","target":"join","sourceHandle":"success"}, {"source":"b","target":"join","sourceHandle":"success"},
        {"source":"join","target":"after","sourceHandle":"success"}
    ]})
}

fn job(core: &Core, task: Value, extra: Vec<Value>) -> Result<Job> {
    let id = util::id();
    let task_id = s(&task, "id").to_string();
    let capture_policy = resolve_capture_policy(&task, &core.settings())?;
    let mut tasks: HashMap<String, Value> =
        extra.into_iter().map(|t| (s(&t, "id").into(), t)).collect();
    tasks.insert(task_id.clone(), task);
    core.store.put(
        "run",
        &id,
        &json!({"id":id,"status":"running","taskId":task_id}),
    )?;
    let control = Arc::new(Control::new(false));
    core.controls
        .lock()
        .unwrap()
        .insert(id.clone(), control.clone());
    Ok(Job {
        id,
        task_id,
        tasks,
        assets: HashMap::new(),
        serial: "diagnostic-no-device".into(),
        control,
        capture_policy,
    })
}

fn execute(core: &Core, job: &Job) -> (Result<()>, Value) {
    let root = job.tasks[&job.task_id].clone();
    let mut context = Context {
        core,
        job,
        variables: root["variables"].clone(),
        root,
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
        frame: None,
        shared_frame: Arc::new(std::sync::Mutex::new(None)),
        action_sent: false,
    };
    let result = context.execute(&job.task_id, 0);
    (result, context.variables)
}

fn until(core: &Core, job: &Job, predicate: impl Fn(&Value) -> bool) -> Result<Value> {
    let start = Instant::now();
    loop {
        let run = core.store.get("run", &job.id)?;
        if predicate(&run) {
            return Ok(run);
        }
        if start.elapsed() > Duration::from_secs(4) {
            job.control.stop.store(true, Ordering::SeqCst);
            return Err(format!("诊断等待超时: {run}"));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// 校准结论必须能随任务包往返：已校准沿用、未校准保持、无效记录降级。
fn calibration_roundtrip(core: &Core, version: u64) -> Result<Value> {
    let sample = image::RgbaImage::from_pixel(40, 30, image::Rgba([12, 34, 56, 255]));
    let mut definitions = Vec::new();
    let mut seeded = Vec::new();
    for (name, calibrated, reference) in [
        ("诊断已校准素材", true, Some((1080.0, 2400.0))),
        ("诊断未校准素材", false, None),
        ("诊断无效校准素材", true, None),
    ] {
        let id = util::id();
        let path = core.data.join("assets").join(format!("{id}.png"));
        sample
            .save_with_format(&path, image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        let mut asset = json!({
            "schemaVersion": 1,
            "id": id,
            "name": name,
            "path": path,
            "width": 40,
            "height": 30,
            "calibrated": calibrated,
            "createdAt": util::now(),
        });
        if let Some((width, height)) = reference {
            asset["referenceWidth"] = json!(width);
            asset["referenceHeight"] = json!(height);
            asset["verifiedAt"] = json!("2026-01-01T00:00:00+00:00");
        }
        seeded.push(asset.clone());
        definitions.push(id);
        core.store.put("asset", s(&asset, "id"), &asset)?;
    }
    let task_id = util::id();
    let task = json!({
        "schemaVersion": 1,
        "id": task_id,
        "name": "校准往返诊断",
        "category": "general",
        "entryNodeId": "hit",
        "variables": {},
        "limits": {"maxDurationSecs": 60, "maxSteps": 100, "maxConsumables": 0},
        "nodes": [{
            "id": "hit",
            "type": "match",
            "label": "匹配",
            "position": {"x": 0, "y": 0},
            "params": {"assetIds": definitions.clone(), "threshold": 0.85, "timeoutMs": 1000},
            "breakpoint": false,
        }],
        "edges": [],
    });
    core.store.put("task", &task_id, &task)?;
    let archive = core.data.join("calibration-roundtrip.zip");
    if crate::archive::export(core, &task_id, &archive).is_ok() {
        return Err("新任务包不应允许未校准素材导出".into());
    }
    // 旧包仍可导入：直接构造历史版本，验证降级，不绕过新版导出检查。
    {
        use std::io::Write;
        let mut writer =
            zip::ZipWriter::new(fs::File::create(&archive).map_err(|e| e.to_string())?);
        let options = zip::write::SimpleFileOptions::default();
        let mut legacy_assets = seeded.clone();
        for asset in &mut legacy_assets {
            let bytes = fs::read(s(asset, "path")).map_err(|e| e.to_string())?;
            let path = format!("assets/{}.png", s(asset, "id"));
            writer
                .start_file(&path, options)
                .map_err(|e| e.to_string())?;
            writer.write_all(&bytes).map_err(|e| e.to_string())?;
            asset["path"] = json!(path);
        }
        writer
            .start_file("manifest.json", options)
            .map_err(|e| e.to_string())?;
        let manifest = json!({"schemaVersion":version,"rootTaskId":task_id,"tasks":[task],"assets":legacy_assets});
        let bytes = serde_json::to_vec(&manifest).map_err(|e| e.to_string())?;
        writer.write_all(&bytes).map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
    }
    let imported = crate::archive::import(core, &archive)?;
    let check = (|| -> Result<Value> {
        let restored = |name: &str| -> Result<Value> {
            let asset = arr(&imported, "assets")
                .into_iter()
                .find(|a| s(a, "name") == name)
                .ok_or(format!("导入包缺少素材 {name}"))?;
            if s(&asset, "importedAt").is_empty() {
                return Err(format!("{name} 缺少导入标记"));
            }
            Ok(asset)
        };
        let preserved = restored("诊断已校准素材")?;
        if !b(&preserved, "calibrated")
            || n(&preserved, "referenceWidth", 0.0) != 1080.0
            || n(&preserved, "referenceHeight", 0.0) != 2400.0
            || s(&preserved, "verifiedAt") != "2026-01-01T00:00:00+00:00"
        {
            return Err(format!("已校准素材未随包沿用: {preserved}"));
        }
        let uncalibrated = restored("诊断未校准素材")?;
        if b(&uncalibrated, "calibrated")
            || !s(&uncalibrated, "verifiedAt").is_empty()
            || uncalibrated.get("referenceWidth").is_some()
            || uncalibrated.get("referenceHeight").is_some()
        {
            return Err(format!("未校准素材未保持未校准: {uncalibrated}"));
        }
        let invalid = restored("诊断无效校准素材")?;
        if b(&invalid, "calibrated")
            || !s(&invalid, "verifiedAt").is_empty()
            || invalid.get("referenceWidth").is_some()
            || invalid.get("referenceHeight").is_some()
        {
            return Err(format!("无效校准记录未降级: {invalid}"));
        }
        if !seeded.iter().all(|seeded| {
            arr(&imported, "assets")
                .iter()
                .any(|a| s(a, "name") == s(seeded, "name") && s(a, "id") != s(seeded, "id"))
        }) {
            return Err("导入素材未使用新的本地 ID".into());
        }
        // 导入即通过运行前的素材校验：已校准素材可直接运行，降级素材被拒绝。
        let imported_map: HashMap<String, Value> = arr(&imported, "assets")
            .into_iter()
            .map(|a| (s(&a, "id").to_string(), a))
            .collect();
        let ids_named = |name: &str| -> HashSet<String> {
            imported_map
                .values()
                .filter(|a| s(a, "name") == name)
                .map(|a| s(a, "id").to_string())
                .collect()
        };
        let ready = ids_named("诊断已校准素材");
        if ready.is_empty() {
            return Err("导入包缺少已校准素材".into());
        }
        crate::runtime::ensure_assets_calibrated(&ready, &imported_map)
            .map_err(|e| format!("导入的已校准素材未通过运行前校验: {e}"))?;
        for name in ["诊断未校准素材", "诊断无效校准素材"] {
            if crate::runtime::ensure_assets_calibrated(&ids_named(name), &imported_map).is_ok() {
                return Err(format!("{name} 不应通过运行前校验"));
            }
        }
        Ok(
            json!({"calibrationPreserved":true,"uncalibratedPreserved":true,"invalidCalibrationDowngraded":true,"importedAssetsRunReady":true,"incompleteExportRejected":true,"legacyImport":true}),
        )
    })();
    for asset in &seeded {
        let _ = core.store.delete("asset", s(asset, "id"));
        let _ = fs::remove_file(s(asset, "path"));
    }
    let _ = core.store.delete("task", &task_id);
    for asset in arr(&imported, "assets") {
        let _ = core.store.delete("asset", s(&asset, "id"));
        let _ = fs::remove_file(s(&asset, "path"));
    }
    for task in arr(&imported, "tasks") {
        let _ = core.store.delete("task", s(&task, "id"));
    }
    let _ = fs::remove_file(&archive);
    let calibration = check?;
    if n(&imported, "verifiedAssetCount", 0.0) != 1.0
        || n(&imported, "pendingAssetCount", 0.0) != 2.0
    {
        return Err(format!("导入回执统计不正确: {imported}"));
    }
    Ok(calibration)
}

pub(super) fn run(core: &Core) -> Result<Value> {
    let base = task();
    let tasks = HashMap::from([(s(&base, "id").into(), base.clone())]);
    let valid = validation::task_errors(&base, &tasks, &HashMap::new());
    if !valid.is_empty() {
        return Err(valid.join("；"));
    }
    let run = job(core, base.clone(), vec![])?;
    let begin = Instant::now();
    let (outcome, vars) = execute(core, &run);
    outcome?;
    let elapsed = begin.elapsed().as_millis();
    if vars["value"] != 0
        || vars["result"]["A"]["value"].as_f64() != Some(1.0)
        || vars["result"]["B"]["value"].as_f64() != Some(2.0)
        || vars["after"].as_f64() != Some(1.0)
    {
        return Err(format!("变量隔离或汇合重复: {vars}"));
    }
    let mut direct = base.clone();
    direct["variables"]["archerInput"] = json!({"number":0.08});
    direct["variables"]["shieldInput"] = json!({"number":0.05});
    direct["variables"]["archer"] = json!({"number":99});
    direct["nodes"][3]["params"] = json!({"name":"archer","expression":"archerInput"});
    direct["nodes"][4]["params"] = json!({"name":"shield","expression":"shieldInput"});
    direct["nodes"][6]["params"]["expression"] = json!("archer.number + shield.number");
    let direct_job = job(core, direct, vec![])?;
    let (outcome, direct_vars) = execute(core, &direct_job);
    outcome?;
    if direct_vars["archer"]["number"].as_f64() != Some(0.08)
        || direct_vars["shield"]["number"].as_f64() != Some(0.05)
        || (direct_vars["after"].as_f64().unwrap_or_default() - 0.13).abs() > 1e-10
        || direct_vars["archer"] != direct_vars["result"]["A"]["archer"]
    {
        return Err(format!("汇合后直接读取或旧路径兼容失败: {direct_vars}"));
    }
    if !core
        .store
        .logs(&run.id)?
        .iter()
        .any(|log| s(log, "message").contains("同名冲突"))
    {
        return Err("同名分支结果未记录冲突提示".into());
    }
    let logs = core.store.logs(&run.id)?;
    let start_b = logs
        .iter()
        .position(|l| l["nodeId"] == "wb" && s(l, "message").starts_with("执行 "))
        .ok_or("缺少 B 开始日志")?;
    let end_a = logs
        .iter()
        .position(|l| l["nodeId"] == "wa" && s(l, "message").starts_with("节点完成"))
        .ok_or("缺少 A 完成日志")?;
    if start_b >= end_a {
        return Err("分支等待未重叠".into());
    }

    let pause_job = job(core, base.clone(), vec![])?;
    thread::scope(|scope| -> Result<()> {
        let worker = scope.spawn(|| execute(core, &pause_job));
        until(core, &pause_job, |r| {
            arr(r, "activities")
                .iter()
                .filter(|a| s(a, "status") == "running" && s(a, "id") != "main")
                .count()
                == 2
        })?;
        control(core, &pause_job.id, "pause")?;
        let paused = until(core, &pause_job, |r| r["status"] == "paused")?;
        thread::sleep(Duration::from_millis(80));
        if core.store.get("run", &pause_job.id)?["steps"] != paused["steps"] {
            pause_job.control.stop.store(true, Ordering::SeqCst);
            return Err("暂停后仍在推进".into());
        }
        control(core, &pause_job.id, "step:a")?;
        until(core, &pause_job, |r| {
            arr(r, "activities")
                .iter()
                .any(|a| a["id"] == "a" && a["nodeId"] == "a" && a["status"] == "paused")
        })?;
        let stepped = core.store.get("run", &pause_job.id)?;
        if !arr(&stepped, "activities")
            .iter()
            .any(|a| a["id"] == "b" && a["nodeId"] == "wb" && a["status"] == "paused")
        {
            pause_job.control.stop.store(true, Ordering::SeqCst);
            return Err("单步放行了其他分支".into());
        }
        control(core, &pause_job.id, "resume")?;
        let (outcome, vars) = worker.join().map_err(|_| "诊断线程失败")?;
        outcome?;
        if vars["after"].as_f64() != Some(1.0) {
            return Err("恢复后汇合重复".into());
        }
        Ok(())
    })?;

    let mut failure = base.clone();
    failure["nodes"][3]["params"]["expression"] = json!("1 / 0");
    failure["nodes"][2]["params"]["durationMs"] = json!(3000);
    failure["edges"]
        .as_array_mut()
        .unwrap()
        .push(json!({"source":"join","target":"after","sourceHandle":"error"}));
    let failed_job = job(core, failure, vec![])?;
    let (outcome, vars) = execute(core, &failed_job);
    outcome?;
    if vars["after"].as_f64() != Some(1.0) || !s(&vars["result"], "error").contains("除数") {
        return Err("异常出口或取消汇合失败".into());
    }
    if !arr(&core.store.get("run", &failed_job.id)?, "activities")
        .iter()
        .any(|a| a["id"] == "b" && a["status"] == "cancelled")
    {
        return Err("其他分支未取消".into());
    }

    let stop_job = job(core, base.clone(), vec![])?;
    thread::scope(|scope| -> Result<()> {
        let worker = scope.spawn(|| execute(core, &stop_job));
        until(core, &stop_job, |r| arr(r, "activities").len() == 3)?;
        control(core, &stop_job.id, "stop")?;
        if worker.join().map_err(|_| "停止诊断线程失败")?.0.is_ok() {
            return Err("停止没有传播到所有分支".into());
        }
        Ok(())
    })?;

    let mut exclusive = base.clone();
    for i in [1, 2] {
        exclusive["nodes"][i]["type"] = json!("subflow");
        exclusive["nodes"][i]["params"] = json!({"taskId":"outer","exclusive":true});
    }
    let outer = json!({"id":"outer","entryNodeId":"inner","variables":{},"nodes":[{"id":"inner","type":"subflow","params":{"taskId":"inner","exclusive":true}}],"edges":[]});
    let inner = json!({"id":"inner","entryNodeId":"wait","variables":{},"nodes":[{"id":"wait","type":"wait","params":{"durationMs":120}}],"edges":[]});
    let exclusive_job = job(core, exclusive, vec![outer, inner])?;
    let exclusive_start = Instant::now();
    execute(core, &exclusive_job).0?;
    if exclusive_start.elapsed() < Duration::from_millis(240) {
        return Err("设备独占子流程发生重叠".into());
    }

    let mut invalid = base.clone();
    invalid["edges"][2]["target"] = json!("b");
    if validation::parallel_errors(&invalid, &tasks).is_empty() {
        return Err("未拒绝跨分支连线".into());
    }
    let mut missing = base.clone();
    missing["edges"].as_array_mut().unwrap().remove(4);
    if validation::parallel_errors(&missing, &tasks).is_empty() {
        return Err("未拒绝遗漏汇合".into());
    }
    let mut nested = base.clone();
    nested["nodes"][1]["type"] = json!("subflow");
    nested["nodes"][1]["params"] = json!({"taskId":"parallel-diagnostic"});
    if validation::parallel_errors(&nested, &tasks).is_empty() {
        return Err("未拒绝子流程嵌套并行".into());
    }

    let mut repeated = base.clone();
    repeated["nodes"][1]["params"]["durationMs"] = json!(0);
    repeated["nodes"][2]["params"]["durationMs"] = json!(0);
    let looping = json!({"id":"repeat","entryNodeId":"loop","variables":{"value":0,"after":0},"limits":{"maxDurationSecs":8,"maxSteps":100},"nodes":[{"id":"loop","type":"loop","params":{"taskId":"parallel-diagnostic","count":4}}],"edges":[]});
    let repeat_job = job(core, looping, vec![repeated])?;
    let (outcome, vars) = execute(core, &repeat_job);
    outcome?;
    if vars["after"].as_f64() != Some(4.0)
        || vars.to_string().len() > 500
        || !vars["result"]["A"]["result"].is_null()
    {
        return Err("循环并行重复嵌套了历史结果".into());
    }

    let mut limited = base.clone();
    limited["limits"]["maxSteps"] = json!(3);
    let limited_job = job(core, limited, vec![])?;
    let (outcome, _) = execute(core, &limited_job);
    if !outcome.is_err_and(|error| error.contains("最大步数")) {
        return Err("全局步数限制未覆盖所有分支".into());
    }

    let mut recover = base.clone();
    recover["nodes"][1]["params"]["durationMs"] = json!(0);
    recover["nodes"][2]["params"]["durationMs"] = json!(450);
    recover["nodes"][4]["params"]["expression"] = json!("1 / 0");
    let recovery_job = job(core, recover, vec![])?;
    thread::scope(|scope| -> Result<()> {
        let worker = scope.spawn(|| execute(core, &recovery_job));
        let paused = until(core, &recovery_job, |r| {
            r["status"] == "paused" && !r["error"].is_null()
        })?;
        if !arr(&paused, "activities")
            .iter()
            .any(|a| a["id"] == "a" && a["status"] == "completed")
        {
            control(core, &recovery_job.id, "stop")?;
            return Err("已完成分支未保留".into());
        }
        control(core, &recovery_job.id, "resume")?;
        until(core, &recovery_job, |r| {
            r["status"] == "paused" && n(r, "steps", 0.0) > n(&paused, "steps", 0.0)
        })?;
        control(core, &recovery_job.id, "stop")?;
        if worker.join().map_err(|_| "恢复诊断线程失败")?.0.is_ok() {
            return Err("恢复诊断没有停止".into());
        }
        if core
            .store
            .logs(&recovery_job.id)?
            .iter()
            .filter(|l| l["nodeId"] == "a" && s(l, "message").starts_with("执行 "))
            .count()
            != 1
        {
            return Err("失败恢复重复执行已完成分支".into());
        }
        Ok(())
    })?;

    core.store.put("task", s(&base, "id"), &base)?;
    let archive = core.data.join("parallel-roundtrip.zip");
    crate::archive::export(core, s(&base, "id"), &archive)?;
    let imported = crate::archive::import(core, &archive)?;
    let imported_tasks = arr(&imported, "tasks");
    if imported_tasks.len() != 1
        || imported_tasks[0]["nodes"] != base["nodes"]
        || imported_tasks[0]["edges"] != base["edges"]
    {
        return Err("并行导入导出不一致".into());
    }
    let calibration = calibration_roundtrip(core, 1)?;
    calibration_roundtrip(core, 2)?;
    Ok(
        json!({"ok":true,"directVariableAccess":true,"nameConflictPreserved":true,"concurrentWaitMs":elapsed,"variableIsolation":true,"joinExactlyOnce":true,"pauseBarrier":true,"selectedBranchStep":true,"resume":true,"errorCancellation":true,"stopPropagation":true,"exclusiveInheritance":true,"invalidGraphsRejected":true,"zipRoundtrip":true,"boundedLoopResults":true,"globalStepBudget":true,"completedBranchesRetained":true,"calibrationPreserved":calibration["calibrationPreserved"],"uncalibratedPreserved":calibration["uncalibratedPreserved"],"invalidCalibrationDowngraded":calibration["invalidCalibrationDowngraded"],"importedAssetsRunReady":calibration["importedAssetsRunReady"],"incompleteExportRejected":true,"legacyVersionsImported":[1,2]}),
    )
}
