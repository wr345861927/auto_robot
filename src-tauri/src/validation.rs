use crate::{
    core::Core,
    expression,
    util::{arr, n, s, Result},
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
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
        ]
        .contains(&kind)
        {
            errors.push(format!("未知节点类型: {kind}"));
        }
        let p = &node["params"];
        if ["loop", "subflow"].contains(&kind) {
            if !tasks.contains_key(s(p, "taskId")) {
                errors.push(format!("{}: 子流程不存在", s(node, "label")));
            }
            if kind == "loop" && n(p, "count", 0.0) <= 0.0 && n(p, "durationSecs", 0.0) <= 0.0 {
                errors.push(format!("{}: 循环必须限制次数或时长", s(node, "label")));
            }
        }
        if kind == "match" {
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
        if !["success", "notFound", "true", "false", "error"].contains(&handle) {
            errors.push(format!("未知出口: {handle}"));
        }
        if let Some(source) = nodes.iter().find(|node| s(node, "id") == s(edge, "source")) {
            let allowed: &[&str] = match s(source, "type") {
                "condition" => &["true", "false", "error"],
                "match" | "ocr" | "locate" => &["success", "notFound", "error"],
                "end" => &[],
                _ => &["success", "error"],
            };
            if !allowed.contains(&handle) {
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
