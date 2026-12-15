use crate::util::{self, n, s, Result};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
#[derive(Clone)]
pub struct Adb {
    pub path: PathBuf,
}
impl Adb {
    pub fn execute(
        &self,
        serial: Option<&str>,
        args: &[String],
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<u8>> {
        if cancelled() {
            return Err("运行已停止".into());
        }
        let mut command = Command::new(&self.path);
        util::hide(&mut command);
        command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());
        if let Some(serial) = serial {
            if serial.trim().is_empty() || serial.starts_with('-') {
                return Err("设备 serial 无效".into());
            }
            command.arg("-s").arg(serial);
        }
        command.args(args);
        if cancelled() {
            return Err("运行已停止".into());
        }
        let child = command
            .spawn()
            .map_err(|e| format!("无法启动 ADB ({}): {e}", self.path.display()))?;
        util::finish_process(child, Duration::from_secs(30), cancelled)
    }
    pub fn text(&self, serial: Option<&str>, args: &[&str]) -> Result<String> {
        self.execute(
            serial,
            &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            || false,
        )
        .map(|b| String::from_utf8_lossy(&b).trim().to_string())
    }
    /// This host-side query does not interact with the phone's current screen.
    pub fn connected(&self, serial: &str, cancelled: impl Fn() -> bool) -> Result<bool> {
        self.execute(Some(serial), &["get-state".into()], cancelled)
            .map(|bytes| String::from_utf8_lossy(&bytes).trim() == "device")
    }
    pub fn devices(&self) -> Result<Vec<Value>> {
        let raw = self.text(None, &["devices", "-l"])?;
        let mut devices = Vec::new();
        for line in raw.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 2 || fields[0].starts_with('*') {
                continue;
            }
            let serial = fields[0];
            let state = fields[1];
            let mut device = json!({"serial":serial,"state":state,"model":fields.iter().find_map(|p|p.strip_prefix("model:")).unwrap_or(serial)});
            if let Some(id) = fields
                .iter()
                .find_map(|field| field.strip_prefix("transport_id:"))
            {
                device["transportId"] = json!(id);
            }
            if state == "device" {
                if let Ok(version) = self.text(
                    Some(serial),
                    &["shell", "getprop", "ro.build.version.release"],
                ) {
                    device["androidVersion"] = json!(version);
                }
                if let Ok(size) = self.text(Some(serial), &["shell", "wm", "size"]) {
                    if let Some((w, h)) = parse_size(&size) {
                        device["width"] = json!(w);
                        device["height"] = json!(h);
                    }
                }
            }
            devices.push(device);
        }
        Ok(devices)
    }
    pub fn screen(&self, serial: &str, cancelled: impl Fn() -> bool) -> Result<Vec<u8>> {
        let bytes = self.execute(
            Some(serial),
            &vec!["exec-out".into(), "screencap".into(), "-p".into()],
            cancelled,
        )?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(format!(
                "设备未返回 PNG: {}",
                String::from_utf8_lossy(&bytes[..bytes.len().min(300)])
            ));
        }
        Ok(bytes)
    }
    pub fn ui(&self, serial: &str) -> Result<Vec<Value>> {
        self.text(
            Some(serial),
            &[
                "shell",
                "uiautomator",
                "dump",
                "/sdcard/auto_robot_window.xml",
            ],
        )?;
        let xml = self.text(
            Some(serial),
            &["exec-out", "cat", "/sdcard/auto_robot_window.xml"],
        )?;
        let doc = roxmltree::Document::parse(&xml).map_err(|e| format!("设备控件树不可用: {e}"))?;
        let re = regex::Regex::new(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]").unwrap();
        let mut nodes = Vec::new();
        for node in doc.descendants().filter(|n| n.has_tag_name("node")) {
            let bounds = node.attribute("bounds").unwrap_or("");
            if let Some(c) = re.captures(bounds) {
                let v: Vec<i64> = (1..5).map(|i| c[i].parse().unwrap_or(0)).collect();
                nodes.push(json!({"text":node.attribute("text").unwrap_or(""),"resourceId":node.attribute("resource-id").unwrap_or(""),"contentDesc":node.attribute("content-desc").unwrap_or(""),"className":node.attribute("class").unwrap_or(""),"bounds":{"x":v[0],"y":v[1],"width":v[2]-v[0],"height":v[3]-v[1]}}));
            }
        }
        Ok(nodes)
    }
    pub fn action_args(kind: &str, p: &Value) -> Result<Vec<String>> {
        let coordinate = |key: &str| -> Result<String> {
            let v = p
                .get(key)
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("缺少坐标 {key}"))?;
            if !v.is_finite() || v < 0.0 || v > 32767.0 {
                return Err(format!("坐标 {key} 无效"));
            }
            Ok(v.round().to_string())
        };
        let duration = || {
            n(p, "durationMs", 500.0)
                .clamp(1.0, 60000.0)
                .round()
                .to_string()
        };
        let args: Vec<String> = match kind {
            "click" => vec![
                "shell".into(),
                "input".into(),
                "tap".into(),
                coordinate("x")?,
                coordinate("y")?,
            ],
            "longPress" => vec![
                "shell".into(),
                "input".into(),
                "swipe".into(),
                coordinate("x")?,
                coordinate("y")?,
                coordinate("x")?,
                coordinate("y")?,
                duration(),
            ],
            "swipe" => vec![
                "shell".into(),
                "input".into(),
                "swipe".into(),
                coordinate("x1")?,
                coordinate("y1")?,
                coordinate("x2")?,
                coordinate("y2")?,
                duration(),
            ],
            "key" => {
                let key = s(p, "code");
                let code = match key {
                    "BACK" => "4",
                    "HOME" => "3",
                    "ENTER" => "66",
                    "MENU" => "82",
                    "POWER" => "26",
                    "VOLUME_UP" => "24",
                    "VOLUME_DOWN" => "25",
                    "APP_SWITCH" => "187",
                    _ => return Err("不支持的按键".into()),
                };
                vec![
                    "shell".into(),
                    "input".into(),
                    "keyevent".into(),
                    code.into(),
                ]
            }
            "text" => {
                let text = s(p, "text");
                if text.is_empty()
                    || text.len() > 1000
                    || !text
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || " ._@+-,:/=".contains(c))
                {
                    return Err(
                        "ADB 文本仅支持英文、数字、空格和 ._@+-,:/=；暂不支持中文或 shell 特殊字符"
                            .into(),
                    );
                }
                vec![
                    "shell".into(),
                    "input".into(),
                    "text".into(),
                    text.replace(' ', "%s"),
                ]
            }
            "launch" => {
                let package = s(p, "packageName");
                if package.is_empty()
                    || !package.contains('.')
                    || !package
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
                {
                    return Err("应用包名无效".into());
                }
                vec![
                    "shell".into(),
                    "monkey".into(),
                    "-p".into(),
                    package.into(),
                    "-c".into(),
                    "android.intent.category.LAUNCHER".into(),
                    "1".into(),
                ]
            }
            _ => return Err(format!("不支持的设备操作: {kind}")),
        };
        Ok(args)
    }
    pub fn action(
        &self,
        serial: &str,
        kind: &str,
        p: &Value,
        cancelled: impl Fn() -> bool,
    ) -> Result<()> {
        let args = Self::action_args(kind, p)?;
        self.execute(Some(serial), &args, cancelled)?;
        Ok(())
    }
}
fn parse_size(text: &str) -> Option<(u32, u32)> {
    let regex = regex::Regex::new(r"(\d+)x(\d+)").ok()?;
    let c = regex.captures_iter(text).last()?;
    Some((c[1].parse().ok()?, c[2].parse().ok()?))
}
pub fn address(address: &str) -> Result<()> {
    if address.len() > 255
        || !address.contains(':')
        || !address
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(c))
    {
        return Err("请输入 host:port 形式的设备地址".into());
    }
    Ok(())
}
