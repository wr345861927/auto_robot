use crate::{
    core::Core,
    expression,
    util::{arr, b, n, parse_number, s, Result},
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
/// 解析动作前延迟范围；未填写时不启用，填写时必须是完整的非负整数毫秒范围。
pub fn action_delay_range(p: &Value) -> Result<Option<(u64, u64)>> {
    let is_empty =
        |value: &Value| value.is_null() || value.as_str().is_some_and(|s| s.trim().is_empty());
    if is_empty(&p["delayMinMs"]) && is_empty(&p["delayMaxMs"]) {
        return Ok(None);
    }
    let minimum = p["delayMinMs"].as_f64();
    let maximum = p["delayMaxMs"].as_f64();
    if let (Some(minimum), Some(maximum)) = (minimum, maximum) {
        if minimum.is_finite()
            && maximum.is_finite()
            && minimum.fract() == 0.0
            && maximum.fract() == 0.0
            && minimum >= 0.0
            && minimum <= maximum
            && maximum <= 3600000.0
        {
            return Ok(Some((minimum as u64, maximum as u64)));
        }
    }
    Err("动作延迟须同时留空或填写完整的整数范围：0 ≤ 最小延迟 ≤ 最大延迟 ≤ 3600000 毫秒".into())
}
/// Include nested anchor references in snapshots and portable bundles.
pub fn asset_ids(params: &Value) -> Vec<String> {
    let mut ids: Vec<String> = arr(params, "assetIds")
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    if s(&params["adaptation"], "mode") == "anchor" {
        let id = s(&params["adaptation"], "assetId");
        if !id.is_empty() && !ids.iter().any(|v| v == id) {
            ids.push(id.into());
        }
    }
    ids
}
pub fn expanded_ids(params: &Value, assets: &HashMap<String, Value>) -> Vec<String> {
    let mut ids = asset_ids(params);
    for root in ids.clone() {
        if let Some(asset) = assets.get(&root) {
            for version in crate::matching::versions(asset) {
                if !ids.contains(&version) {
                    ids.push(version);
                }
            }
        }
    }
    ids
}

/// 新分享包必须在制作端准备完整；旧任务本地运行不强制迁移。
pub fn portable_errors(
    root_id: &str,
    tasks: &HashMap<String, Value>,
    assets: &HashMap<String, Value>,
) -> Vec<String> {
    let closure = match closure(root_id, tasks) {
        Ok(ids) => ids,
        Err(error) => return vec![error],
    };
    if closure.len() > 100 {
        return vec!["任务包最多包含 100 个流程，请减少引用的子流程".into()];
    }
    let root = &tasks[root_id];
    let calibration = &root["calibration"];
    let width = n(calibration, "width", 0.0);
    let height = n(calibration, "height", 0.0);
    let valid_size = width > 0.0 && height > 0.0 && width <= 16384.0 && height <= 16384.0;
    let black_bars = s(root, "viewportMode") == "blackBars";
    let mut errors = Vec::new();
    if (s(root, "category") == "game" || black_bars) && !valid_size {
        errors.push(format!(
            "{} / 任务设置：请制作方记录参考屏幕尺寸",
            s(root, "name")
        ));
    }
    if black_bars && !crate::adaptation::rect_valid(&calibration["viewport"], width, height) {
        errors.push(format!(
            "{} / 任务设置：请制作方重新记录原始内容区",
            s(root, "name")
        ));
    }
    for id in closure {
        let task = &tasks[&id];
        errors.extend(
            task_errors(task, tasks, assets)
                .into_iter()
                .map(|error| format!("{}：{error}", s(task, "name"))),
        );
        if task["calibration"].is_object()
            && calibration.is_object()
            && task["calibration"] != *calibration
        {
            errors.push(format!(
                "{} / 任务设置：子流程参考屏幕和内容区必须与根任务一致",
                s(task, "name")
            ));
        }
        for node in arr(task, "nodes") {
            let label = format!(
                "{} / {}",
                s(task, "name"),
                if s(&node, "label").is_empty() {
                    s(&node, "id")
                } else {
                    s(&node, "label")
                }
            );
            let p = &node["params"];
            let kind = s(&node, "type");
            let fixed =
                kind == "swipe" || (["click", "longPress"].contains(&kind) && p.get("x").is_some());
            let geometry = fixed || kind == "ocr" || (kind == "match" && p["roi"].is_object());
            if geometry {
                if !valid_size {
                    errors.push(format!("{label}：根任务缺少有效参考屏幕尺寸"));
                }
                if !p["adaptation"].is_object() || s(&p["adaptation"], "mode").is_empty() {
                    errors.push(format!("{label}：请制作方明确选择跨设备布局或图片锚点"));
                }
            }
            if (kind == "ocr" || (kind == "match" && p["roi"].is_object()))
                && !crate::adaptation::rect_valid(&p["roi"], width, height)
            {
                errors.push(format!("{label}：识别区域缺失或超出参考屏幕"));
            }
            if fixed {
                let points: &[(&str, &str)] = if kind == "swipe" {
                    &[("x1", "y1"), ("x2", "y2")]
                } else {
                    &[("x", "y")]
                };
                if points.iter().any(|(x, y)| {
                    let x = n(p, x, f64::NAN);
                    let y = n(p, y, f64::NAN);
                    !x.is_finite()
                        || !y.is_finite()
                        || x < 0.0
                        || y < 0.0
                        || x >= width
                        || y >= height
                }) {
                    errors.push(format!("{label}：动作坐标无效或超出参考屏幕"));
                }
            }
            let anchor = &p["adaptation"];
            if s(anchor, "mode") == "anchor"
                && (anchor["referenceWidth"] != calibration["width"]
                    || anchor["referenceHeight"] != calibration["height"])
            {
                errors.push(format!(
                    "{label}：锚点参考尺寸与根任务不一致，请制作方重新记录"
                ));
            }
            for id in expanded_ids(p, assets) {
                let Some(asset) = assets.get(&id) else {
                    continue;
                };
                let rw = n(asset, "referenceWidth", 0.0);
                let rh = n(asset, "referenceHeight", 0.0);
                if !b(asset, "calibrated")
                    || s(asset, "verifiedAt").trim().is_empty()
                    || rw <= 0.0
                    || rh <= 0.0
                    || rw > 16384.0
                    || rh > 16384.0
                {
                    errors.push(format!(
                        "{label}：素材「{}」需要制作方完成校准",
                        crate::assets::label(asset)
                    ));
                }
                if (black_bars || !asset["referenceViewport"].is_null())
                    && !crate::adaptation::rect_valid(&asset["referenceViewport"], rw, rh)
                {
                    errors.push(format!(
                        "{label}：素材「{}」缺少有效原始内容区，请制作方重新采集",
                        crate::assets::label(asset)
                    ));
                }
            }
        }
    }
    errors
}
pub fn task_errors(
    task: &Value,
    tasks: &HashMap<String, Value>,
    assets: &HashMap<String, Value>,
) -> Vec<String> {
    if !task.is_object()
        || !task["nodes"].is_array()
        || !task["edges"].is_array()
        || !task["limits"].is_object()
        || !task["variables"].is_object()
    {
        return vec![
            "任务结构无效：任务、limits、variables 必须为对象，nodes 和 edges 必须为数组".into(),
        ];
    }
    if arr(task, "nodes")
        .iter()
        .any(|node| !node.is_object() || !node["params"].is_object())
        || arr(task, "edges").iter().any(|edge| !edge.is_object())
    {
        return vec!["节点、参数和连线必须为对象".into()];
    }
    let mut errors = Vec::new();
    if !task["capturePolicy"].is_null() {
        if let Err(error) = crate::runtime::resolve_capture_policy(task, &Value::Null) {
            errors.push(error);
        }
    }
    if task["schemaVersion"].as_u64() != Some(1) {
        errors.push("仅支持 schemaVersion 1".into());
    }
    if s(task, "id").is_empty() || s(task, "name").trim().is_empty() {
        errors.push("任务 ID 和名称不能为空".into());
    }
    let nodes = arr(task, "nodes");
    if nodes.is_empty() || nodes.len() > 1000 {
        errors.push("任务需要 1–1000 个节点".into());
    }
    let mut ids = HashSet::new();
    for node in &nodes {
        let id = s(node, "id");
        if id.is_empty() || !ids.insert(id) {
            errors.push("节点 ID 为空或重复".into());
        }
        let kind = s(node, "type");
        if ![
            "screenshot",
            "match",
            "ocr",
            "smartOcr",
            "locate",
            "click",
            "longPress",
            "swipe",
            "key",
            "text",
            "launch",
            "wait",
            "setVariable",
            "condition",
            "loop",
            "subflow",
            "end",
            "parallel",
            "join",
        ]
        .contains(&kind)
        {
            errors.push(format!("未知节点类型: {kind}"));
        }
        let p = &node["params"];
        if let Some(a) = p.get("adaptation") {
            if !a.is_object()
                || !["stretch", "top", "center", "bottom", "anchor", "layout"]
                    .contains(&s(a, "mode"))
            {
                errors.push(format!("{}: 坐标适配方式无效", s(node, "label")));
            }
            if s(a, "mode") == "layout"
                && (!["width", "height"].contains(&s(a, "scaleBy"))
                    || !["left", "center", "right"].contains(&s(a, "alignX"))
                    || !["top", "center", "bottom"].contains(&s(a, "alignY")))
            {
                errors.push(format!(
                    "{}: 等比布局需选择缩放依据及水平、垂直停靠方式",
                    s(node, "label")
                ));
            }
            if s(a, "mode") == "anchor" {
                if !assets.contains_key(s(a, "assetId")) {
                    errors.push(format!("{}: 图片锚点素材不存在", s(node, "label")));
                }
                if !crate::adaptation::rect_valid(
                    &a["referenceRect"],
                    n(a, "referenceWidth", 0.0),
                    n(a, "referenceHeight", 0.0),
                ) {
                    errors.push(format!(
                        "{}: 请在制作设备记录图片锚点位置",
                        s(node, "label")
                    ));
                }
                if !(0.5..=1.0).contains(&n(a, "threshold", 0.9)) {
                    errors.push("锚点阈值必须在 0.5 到 1 之间".into());
                }
            }
        }
        for id in expanded_ids(p, assets) {
            if !assets.contains_key(&id) {
                errors.push(format!("{}: 引用素材不存在", s(node, "label")));
            }
        }
        if p.get("freshScreen")
            .is_some_and(|value| !value.is_boolean())
        {
            errors.push(format!("{}: 获取最新屏幕必须为布尔值", s(node, "label")));
        }
        if ["click", "longPress", "swipe"].contains(&kind) {
            if let Err(error) = action_delay_range(p) {
                errors.push(format!("{}: {error}", s(node, "label")));
            }
        }
        if ["loop", "subflow"].contains(&kind) {
            if !tasks.contains_key(s(p, "taskId")) {
                errors.push(format!("{}: 子流程不存在", s(node, "label")));
            }
            if kind == "loop" && n(p, "count", 0.0) <= 0.0 && n(p, "durationSecs", 0.0) <= 0.0 {
                errors.push(format!("{}: 循环必须限制次数或时长", s(node, "label")));
            }
        }
        if kind == "smartOcr" {
            if let Err(reason) = crate::smart_ocr::validate(p) {
                errors.push(format!("{}: {reason}", s(node, "label")));
            }
        }
        if kind == "ocr"
            && b(p, "numeric")
            && !s(p, "defaultValue").trim().is_empty()
            && parse_number(s(p, "defaultValue")).is_null()
        {
            errors.push(format!(
                "{}: OCR 默认值必须是有效的单一数字",
                s(node, "label")
            ));
        }
        if p.get("requireUnique").is_some_and(|v| !v.is_boolean()) {
            errors.push("唯一目标检查必须为布尔值".into());
        }
        if kind == "match" {
            if expanded_ids(p, assets).len() > 64 {
                errors.push("单次匹配含外观版本最多选择 64 个素材".into());
            }
            if let Err(message) = crate::matching::Options::parse(p) {
                errors.push(message);
            }
            if !p["assetIds"].is_array() {
                errors.push("assetIds 必须为数组".into());
            }
            let selected = arr(p, "assetIds");
            if selected.is_empty() {
                errors.push(format!("{}: 请选择匹配素材", s(node, "label")));
            }
            for id in selected {
                if !assets.contains_key(id.as_str().unwrap_or("")) {
                    errors.push(format!("{}: 素材不存在", s(node, "label")));
                }
            }
            if !(0.0..=1.0).contains(&n(p, "threshold", 0.85)) {
                errors.push("匹配阈值必须在 0 到 1 之间".into());
            }
        }
        for field in if ["setVariable", "condition"].contains(&kind) {
            vec!["expression"]
        } else if kind == "loop" && !s(p, "whileExpression").is_empty() {
            vec!["whileExpression"]
        } else {
            vec![]
        } {
            if let Err(e) = expression::validate(s(p, field)) {
                errors.push(format!("{}: {e}", s(node, "label")));
            }
        }
        if kind == "setVariable" && (s(p, "name").is_empty() || s(p, "name").contains('.')) {
            errors.push("变量名不能为空且不能含点号".into());
        }
    }
    if !ids.contains(s(task, "entryNodeId")) {
        errors.push("入口节点不存在".into());
    }
    let mut exits = HashSet::new();
    let edges = arr(task, "edges");
    for edge in &edges {
        if !ids.contains(s(edge, "source")) || !ids.contains(s(edge, "target")) {
            errors.push("连线引用了不存在的节点".into());
        }
        let handle = if s(edge, "sourceHandle").is_empty() {
            "success"
        } else {
            s(edge, "sourceHandle")
        };
        let branch_handle = nodes.iter().any(|node| {
            s(node, "type") == "parallel"
                && s(node, "id") == s(edge, "source")
                && arr(&node["params"], "branches")
                    .iter()
                    .any(|branch| s(branch, "id") == handle)
        });
        if !branch_handle && !["success", "notFound", "true", "false", "error"].contains(&handle) {
            errors.push(format!("未知出口: {handle}"));
        }
        if let Some(source) = nodes.iter().find(|node| s(node, "id") == s(edge, "source")) {
            let allowed: &[&str] = match s(source, "type") {
                "condition" => &["true", "false", "error"],
                "match" | "ocr" | "smartOcr" | "locate" => &["success", "notFound", "error"],
                "end" => &[],
                _ => &["success", "error"],
            };
            if !branch_handle && (s(source, "type") == "parallel" || !allowed.contains(&handle)) {
                errors.push(format!(
                    "{}: 此类型节点没有 {handle} 出口",
                    s(source, "label")
                ));
            }
        }
        if !exits.insert((s(edge, "source"), handle)) {
            errors.push("同一个节点出口只能连接一个节点".into());
        }
    }
    fn visit(
        id: &str,
        edges: &[Value],
        visiting: &mut HashSet<String>,
        done: &mut HashSet<String>,
    ) -> bool {
        if done.contains(id) {
            return false;
        }
        if !visiting.insert(id.into()) {
            return true;
        }
        for edge in edges.iter().filter(|e| s(e, "source") == id) {
            if visit(s(edge, "target"), edges, visiting, done) {
                return true;
            }
        }
        visiting.remove(id);
        done.insert(id.into());
        false
    }
    let mut done = HashSet::new();
    for id in ids {
        if visit(id, &edges, &mut HashSet::new(), &mut done) {
            errors.push("流程存在环，请用循环节点调用子流程".into());
            break;
        }
    }
    if !task["viewportMode"].is_null()
        && !["screen", "blackBars"].contains(&s(task, "viewportMode"))
    {
        errors.push("显示区域模式无效".into());
    }
    if s(task, "viewportMode") == "blackBars"
        && !crate::adaptation::rect_valid(
            &task["calibration"]["viewport"],
            n(&task["calibration"], "width", 0.0),
            n(&task["calibration"], "height", 0.0),
        )
    {
        errors.push("启用黑边适配后需要在制作设备重新记录屏幕校准".into());
    }
    errors.extend(parallel_errors(task, tasks));
    if let Some(interval) = task.get("nodeIntervalMs") {
        if !interval.as_u64().is_some_and(|value| value <= 300000) {
            errors.push("节点执行间隔必须为 0–300000 毫秒的整数".into());
        }
    }
    let limits = &task["limits"];
    if n(limits, "maxSteps", 0.0) <= 0.0
        || n(limits, "maxSteps", 0.0) > 1_000_000.0
        || n(limits, "maxDurationSecs", 0.0) <= 0.0
        || n(limits, "maxDurationSecs", 0.0) > 86400.0
    {
        errors.push("运行需限制最大步数（1–1000000）和时长（1–86400 秒）".into());
    }
    errors
}
pub fn maps(core: &Core) -> Result<(HashMap<String, Value>, HashMap<String, Value>)> {
    Ok((
        core.store
            .list("task")?
            .into_iter()
            .map(|v| (s(&v, "id").into(), v))
            .collect(),
        core.store
            .list("asset")?
            .into_iter()
            .map(|v| (s(&v, "id").into(), v))
            .collect(),
    ))
}
pub fn closure(task_id: &str, tasks: &HashMap<String, Value>) -> Result<Vec<String>> {
    fn visit(
        id: &str,
        tasks: &HashMap<String, Value>,
        active: &mut HashSet<String>,
        done: &mut HashSet<String>,
    ) -> Result<()> {
        if done.contains(id) {
            return Ok(());
        }
        if !active.insert(id.into()) {
            return Err("子流程存在递归引用".into());
        }
        if active.len() > 32 {
            return Err("子流程嵌套不能超过 32 层".into());
        }
        let task = tasks.get(id).ok_or_else(|| format!("子流程不存在: {id}"))?;
        for node in arr(task, "nodes") {
            if ["loop", "subflow"].contains(&s(&node, "type")) {
                visit(s(&node["params"], "taskId"), tasks, active, done)?;
            }
        }
        active.remove(id);
        done.insert(id.into());
        Ok(())
    }
    let mut done = HashSet::new();
    visit(task_id, tasks, &mut HashSet::new(), &mut done)?;
    Ok(done.into_iter().collect())
}

pub(crate) fn identifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// Validate structured fork/join regions, including calls hidden in subflows.
pub fn parallel_errors(task: &Value, tasks: &HashMap<String, Value>) -> Vec<String> {
    fn calls_parallel(
        id: &str,
        tasks: &HashMap<String, Value>,
        seen: &mut HashSet<String>,
    ) -> bool {
        if !seen.insert(id.into()) {
            return false;
        }
        tasks.get(id).is_some_and(|task| {
            arr(task, "nodes").iter().any(|node| {
                s(node, "type") == "parallel"
                    || ["loop", "subflow"].contains(&s(node, "type"))
                        && calls_parallel(s(&node["params"], "taskId"), tasks, seen)
            })
        })
    }
    fn walk(
        id: &str,
        join: &str,
        nodes: &HashMap<String, Value>,
        edges: &[Value],
        region: &mut HashSet<String>,
        errors: &mut Vec<String>,
    ) {
        if id == join || !region.insert(id.into()) {
            return;
        }
        let Some(node) = nodes.get(id) else {
            errors.push("并行分支引用不存在的节点".into());
            return;
        };
        if ["parallel", "join", "end"].contains(&s(node, "type")) {
            errors.push("并行分支不能包含嵌套并行、其他汇合或结束节点".into());
            return;
        }
        let outgoing: Vec<_> = edges.iter().filter(|e| s(e, "source") == id).collect();
        let required: &[&str] = if s(node, "type") == "condition" {
            &["true", "false"]
        } else {
            &["success"]
        };
        for handle in required {
            if !outgoing.iter().any(|e| {
                s(e, "sourceHandle") == *handle
                    || s(e, "sourceHandle").is_empty() && *handle == "success"
            }) {
                errors.push(format!(
                    "{}: 并行分支的 {handle} 路径必须连接到汇合",
                    s(node, "label")
                ));
            }
        }
        for edge in outgoing {
            walk(s(edge, "target"), join, nodes, edges, region, errors);
        }
    }
    let nodes: HashMap<String, Value> = arr(task, "nodes")
        .into_iter()
        .map(|n| (s(&n, "id").into(), n))
        .collect();
    let edges = arr(task, "edges");
    let mut errors = Vec::new();
    let mut joins = HashSet::new();
    let mut all_regions = HashSet::new();
    for node in nodes.values() {
        if s(node, "type") == "subflow"
            && b(&node["params"], "exclusive")
            && calls_parallel(s(&node["params"], "taskId"), tasks, &mut HashSet::new())
        {
            errors.push("独占子流程及其引用不能包含并行节点".into());
        }
        if s(node, "type") != "parallel" {
            continue;
        }
        let id = s(node, "id");
        let p = &node["params"];
        let join = s(p, "joinId");
        if !nodes
            .get(join)
            .is_some_and(|j| s(j, "type") == "join" && s(&j["params"], "parallelId") == id)
            || !joins.insert(join.to_string())
        {
            errors.push("并行开始与汇合必须一一配对".into());
        }
        let branches = arr(p, "branches");
        if !(2..=4).contains(&branches.len()) {
            errors.push("并行执行需要 2–4 条分支".into());
        }
        if !identifier(s(p, "output")) {
            errors.push("并行结果变量须以文字或下划线开头，仅含文字、数字、下划线".into());
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        let mut regions = Vec::new();
        for branch in branches {
            let branch_id = s(&branch, "id");
            let name = s(&branch, "name");
            if branch_id.is_empty() || branch_id == "main" || !ids.insert(branch_id.to_string()) {
                errors.push("分支 ID 为空、重复或使用保留名称".into());
            }
            if !identifier(name) || name == "error" || !names.insert(name.to_string()) {
                errors.push(
                    "分支名称须唯一，仅含文字、数字、下划线，不能以数字开头或使用 error".into(),
                );
            }
            let outgoing: Vec<_> = edges
                .iter()
                .filter(|e| s(e, "source") == id && s(e, "sourceHandle") == branch_id)
                .collect();
            if outgoing.len() != 1 {
                errors.push(format!("分支 {name} 必须连接一个入口"));
            }
            let mut region = HashSet::new();
            for edge in outgoing {
                walk(
                    s(edge, "target"),
                    join,
                    &nodes,
                    &edges,
                    &mut region,
                    &mut errors,
                );
            }
            for member in &region {
                if !all_regions.insert(member.clone()) {
                    errors.push("并行分支不能交叉、共享节点或嵌套".into());
                }
                if let Some(n) = nodes.get(member) {
                    if ["loop", "subflow"].contains(&s(n, "type"))
                        && calls_parallel(s(&n["params"], "taskId"), tasks, &mut HashSet::new())
                    {
                        errors.push("并行分支引用的子流程不能包含并行节点".into());
                    }
                }
                if task["entryNodeId"] == *member {
                    errors.push("任务入口不能位于并行分支内部".into());
                }
                for edge in edges.iter().filter(|e| s(e, "target") == member) {
                    if !region.contains(s(edge, "source"))
                        && !(s(edge, "source") == id && s(edge, "sourceHandle") == branch_id)
                    {
                        errors.push("禁止从外部或其他分支连入并行分支".into());
                    }
                }
            }
            regions.extend(region);
        }
        for edge in edges.iter().filter(|e| s(e, "target") == join) {
            if s(edge, "source") != id && !regions.iter().any(|member| member == s(edge, "source"))
            {
                errors.push("汇合节点不能接收并行区域外部的连线".into());
            }
        }
    }
    for node in nodes.values().filter(|n| s(n, "type") == "join") {
        if !joins.contains(s(node, "id")) {
            errors.push("汇合节点缺少对应的并行开始".into());
        }
        if task["entryNodeId"] == node["id"] {
            errors.push("汇合节点不能作为任务入口".into());
        }
    }
    errors.sort();
    errors.dedup();
    errors
}
