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
    if imported.len() != 1
        || imported[0]["nodes"] != base["nodes"]
        || imported[0]["edges"] != base["edges"]
    {
        return Err("并行导入导出不一致".into());
    }
    Ok(
        json!({"ok":true,"directVariableAccess":true,"nameConflictPreserved":true,"concurrentWaitMs":elapsed,"variableIsolation":true,"joinExactlyOnce":true,"pauseBarrier":true,"selectedBranchStep":true,"resume":true,"errorCancellation":true,"stopPropagation":true,"exclusiveInheritance":true,"invalidGraphsRejected":true,"zipRoundtrip":true,"boundedLoopResults":true,"globalStepBudget":true,"completedBranchesRetained":true}),
    )
}
