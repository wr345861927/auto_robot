//! 智能识别只保存行名、列和变量。像素框仅由本次运行的视觉进程生成。
use crate::{
    core::Core,
    util::{arr, b, n, parse_number, s, Result},
    validation::identifier,
};
use serde_json::{json, Value};
use std::collections::HashSet;

pub fn validate(params: &Value) -> Result<()> {
    let columns = params["columns"].as_u64().unwrap_or(0);
    let bindings = arr(params, "bindings");
    if !(1..=32).contains(&columns) || !(1..=64).contains(&bindings.len()) {
        return Err("请先识别屏幕并选择 1–64 个字段".into());
    }
    let mut names = HashSet::new();
    let mut cells = HashSet::new();
    for name in
        std::iter::once(s(params, "output")).chain(bindings.iter().map(|f| s(f, "variable")))
    {
        if !identifier(name)
            || matches!(
                name,
                "true"
                    | "false"
                    | "null"
                    | "and"
                    | "or"
                    | "AND"
                    | "OR"
                    | "__proto__"
                    | "constructor"
                    | "prototype"
            )
        {
            return Err("请输入有效的结果变量名，使用文字、数字或下划线且不能以数字开头".into());
        }
        if !names.insert(name) {
            return Err(format!("结果变量「{name}」重复"));
        }
    }
    for field in &bindings {
        let label = s(field, "label");
        let column = field["column"].as_u64().unwrap_or(u64::MAX);
        if label.trim().is_empty()
            || column >= columns
            || !matches!(s(field, "read"), "text" | "number" | "first" | "second")
        {
            return Err("绑定字段的行、列或读取类型无效".into());
        }
        if !cells.insert((label, column)) {
            return Err(format!("重复绑定「{label}」的同一列"));
        }
    }
    Ok(())
}

fn missing(reason: &str) -> Value {
    json!({"found":false,"reason":reason,"data":{},"fields":{}})
}

fn parse_cell(cell: &mut Value) {
    let text = s(cell, "text");
    let mut parts = text.split(['/', '／', '∕']);
    let first = parse_number(parts.next().unwrap_or_default());
    if let Some(rest) = parts.next() {
        let second = parse_number(rest);
        // 只有两边都是完整数字时才允许单独选择，缺半边的读数不能当作单值。
        if parts.next().is_none() && first.is_number() && second.is_number() {
            cell["first"] = first;
            cell["second"] = second;
        }
        cell["number"] = Value::Null;
    } else {
        cell["number"] = first;
    }
}

fn resolve(tables: &[Value], params: &Value) -> Value {
    let bindings = arr(params, "bindings");
    let mut matches = tables.iter().filter(|table| {
        table["columns"] == params["columns"]
            && table["rows"].as_array().is_some_and(|rows| {
                bindings
                    .iter()
                    .all(|f| rows.iter().any(|row| row["label"] == f["label"]))
            })
    });
    let Some(table) = matches.next() else {
        return missing("未找到包含全部绑定字段的表格");
    };
    if matches.next().is_some() {
        return missing("多个表格包含相同字段，无法唯一定位");
    }
    let rows = arr(table, "rows");
    let mut data = json!({});
    let mut fields = json!({});
    for row in &rows {
        let label = s(row, "label");
        if data.get(label).is_some() {
            return missing("发现重复行名，无法唯一定位");
        }
        let values = arr(row, "values");
        data[label] = json!(values.iter().map(|cell| &cell["text"]).collect::<Vec<_>>());
    }
    for field in &bindings {
        let label = s(field, "label");
        let column = field["column"].as_u64().unwrap_or_default() as usize;
        let Some(row) = rows.iter().find(|row| s(row, "label") == label) else {
            return missing("行名不匹配");
        };
        let mut cell = row["values"][column].clone();
        let read = s(field, "read");
        if s(&cell, "text").is_empty() || (read != "text" && !cell[read].is_number()) {
            return missing(&format!("「{label}」第 {} 个数值未可靠识别", column + 1));
        }
        if read == "first" || read == "second" {
            cell["number"] = cell[read].clone();
        }
        cell["found"] = json!(true);
        fields[s(field, "variable")] = cell;
    }
    json!({"found":true,"fields":fields,"data":data,"layout":table["layout"]})
}

pub fn inspect(
    core: &Core,
    frame: &Value,
    params: &Value,
    running: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Value> {
    if running {
        validate(params)?;
    }
    let mut layout = if running {
        &params["_layout"]
    } else {
        &Value::Null
    };
    loop {
        let mut result = core.vision.request(
            json!({"operation":"smart_ocr","imagePath":frame["path"],"layout":layout}),
            n(&core.settings(), "visionWorkers", 2.0) as usize,
            cancelled,
        )?;
        if cancelled() {
            return Err("运行已停止".into());
        }
        let tables = result["tables"]
            .as_array_mut()
            .ok_or("智能识别引擎返回的表格无效")?;
        for table in tables.iter_mut() {
            if !running {
                if let Some(obj) = table.as_object_mut() {
                    obj.remove("layout");
                }
            }
            let rows = table["rows"].as_array_mut().ok_or("智能识别缺少行")?;
            for row in rows {
                let values = row["values"].as_array_mut().ok_or("智能识别缺少列")?;
                for cell in values.iter_mut().filter(|v| v.is_object()) {
                    parse_cell(cell);
                }
            }
        }
        if !running {
            return Ok(result);
        }
        let mut resolved = resolve(tables, params);
        // 复用区域读到了无效数字时，用同一帧重新定位一次。
        if !b(&resolved, "found") && !layout.is_null() && s(&result, "method") == "reuse" {
            layout = &Value::Null;
            continue;
        }
        resolved["method"] = result["method"].clone();
        return Ok(resolved);
    }
}
