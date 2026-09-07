use serde_json::{json, Value};
use std::{
    fs,
    io::Read,
    path::Path,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
pub type Result<T> = std::result::Result<T, String>;
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
pub fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}
pub fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}
pub fn n(v: &Value, key: &str, default: f64) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(default)
}
pub fn b(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}
pub fn arr(v: &Value, key: &str) -> Vec<Value> {
    v.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}
pub fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path).map_err(|e| format!("读取 {}: {e}", path.display()))?)
        .map_err(|e| e.to_string())
}
pub fn write_json(path: &Path, value: &Value) -> Result<()> {
    fs::write(
        path,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}
pub fn mkdir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| e.to_string())
}
pub fn hide(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
}
pub fn finish_process(
    mut child: Child,
    timeout: Duration,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<u8>> {
    let mut stdout = child.stdout.take().ok_or("子进程 stdout 不可用")?;
    let mut stderr = child.stderr.take().ok_or("子进程 stderr 不可用")?;
    let out = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let err = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    let start = Instant::now();
    let status = loop {
        if cancelled() || start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancelled() {
                "运行已停止"
            } else {
                "设备命令超时；操作可能已发送，请检查设备状态"
            }
            .into());
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        thread::sleep(Duration::from_millis(25));
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    if status.success() {
        Ok(out)
    } else {
        Err(format!(
            "命令失败: {} {}",
            String::from_utf8_lossy(&err).trim(),
            String::from_utf8_lossy(&out).trim()
        ))
    }
}
pub fn parse_number(text: &str) -> Value {
    let normalized = text
        .trim()
        .replace('−', "-")
        .replace('－', "-")
        .replace('＋', "+")
        .replace('％', "%")
        .replace('．', ".");
    // Accept one complete numeric token; labels, multiple values, OCR debris and
    // ambiguous commas must never silently become a decision-making number.
    let regex = regex::Regex::new(r"\A([+-]?(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+))%?\z").unwrap();
    let Some(captures) = regex.captures(&normalized) else {
        return Value::Null;
    };
    match captures[1].parse::<f64>() {
        Ok(value) if value.is_finite() => json!(value),
        _ => Value::Null,
    }
}
