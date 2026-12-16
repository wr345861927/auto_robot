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
pub fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Windows 联接点和其他重解析点也可能跳出所选目录或形成循环。
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.is_symlink()
    }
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
    let mut normalized = text
        .trim()
        .replace('−', "-")
        .replace('－', "-")
        .replace('＋', "+")
        .replace('％', "%")
        .replace('．', ".")
        .replace('，', ",");
    // OCR often appends a direction arrow after the value. Only that trailing
    // decoration is dropped, so `-4,560 ↓` still parses while labels such as
    // `12abc` or `4,560元` continue to reject instead of silently losing text.
    while let Some(last) = normalized.chars().last() {
        if last.is_alphanumeric() || ".,%+-".contains(last) {
            break;
        }
        normalized.pop();
    }
    // Accept one complete numeric token with strict grouping: thousand separators
    // must split the integer part into groups of exactly three digits, so labels,
    // multiple values, OCR debris and ambiguous forms such as `1,56` never
    // silently become a decision-making number.
    let token = normalized.strip_suffix('%').unwrap_or(&normalized);
    let unsigned = token.strip_prefix(['+', '-']).unwrap_or(token);
    let digits = |value: &str| !value.is_empty() && value.bytes().all(|unit| unit.is_ascii_digit());
    let integer = if let Some((integer, fraction)) = unsigned.split_once('.') {
        if !digits(fraction) {
            return Value::Null;
        }
        integer
    } else {
        unsigned
    };
    if integer.contains(',') {
        let mut groups = integer.split(',');
        let first = groups.next().unwrap_or_default();
        if !digits(first) || first.len() > 3 || !groups.all(|g| g.len() == 3 && digits(g)) {
            return Value::Null;
        }
    } else if !digits(integer) && !unsigned.starts_with('.') {
        return Value::Null;
    }
    match token.replace(',', "").parse::<f64>() {
        Ok(value) if value.is_finite() => json!(value),
        _ => Value::Null,
    }
}
