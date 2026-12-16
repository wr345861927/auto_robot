//! Shared mode validation and device-local scale hints. Every hit is re-scored on the new frame.
use crate::{
    storage::Store,
    util::{n, s, Result},
};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

pub struct Options {
    pub mode: String,
    pub scales: Vec<f64>,
}

impl Options {
    pub fn parse(params: &Value) -> Result<Self> {
        let message = "缩放倍数需要 1 至 32 个 0.1 至 5 之间的数字";
        let scales = match params.get("scales") {
            Some(values) => {
                serde_json::from_value::<Vec<f64>>(values.clone()).map_err(|_| message)?
            }
            None => vec![1.0],
        };
        if scales.is_empty()
            || scales.len() > 32
            || scales
                .iter()
                .any(|v| !v.is_finite() || !(0.1..=5.0).contains(v))
        {
            return Err(message.into());
        }
        // Retain the old relative-scale semantics of previously authored custom lists.
        let mode = match params.get("matchMode") {
            None if scales != [1.0] => "legacy",
            None => "smart",
            Some(value) => value.as_str().ok_or("匹配模式无效")?,
        };
        if !["smart", "original", "manual", "feature", "legacy"].contains(&mode) {
            return Err("匹配模式无效".into());
        }
        Ok(Self {
            mode: mode.to_string(),
            scales,
        })
    }
}

pub fn fingerprint(asset: &Value) -> Option<String> {
    let path = Path::new(s(asset, "path"));
    if fs::metadata(path).ok()?.len() > 64 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    Some(format!("{:x}", Sha256::digest(bytes)))
}

pub fn initialize(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS match_hints (
            asset TEXT NOT NULL, device TEXT NOT NULL, digest TEXT NOT NULL,
            width INTEGER NOT NULL, height INTEGER NOT NULL, viewport TEXT NOT NULL,
            sx REAL NOT NULL, sy REAL NOT NULL,
            UNIQUE(asset, device, width, height, viewport)
        );
        CREATE TRIGGER IF NOT EXISTS clear_match_hints AFTER DELETE ON documents
        WHEN OLD.kind='asset' BEGIN DELETE FROM match_hints WHERE asset=OLD.id; END;",
    )
}

fn area(viewport: &Value) -> Value {
    let mut rect = json!({});
    for key in ["x", "y", "width", "height"] {
        rect[key] = json!(n(viewport, key, 0.).round() as i64);
    }
    rect
}

fn read_hint(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let raw: String = row.get(2)?;
    let viewport: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    Ok(json!({
        "width": row.get::<_, i64>(0)?, "height": row.get::<_, i64>(1)?,
        "viewport": viewport, "x": row.get::<_, f64>(3)?, "y": row.get::<_, f64>(4)?
    }))
}

fn hints(store: &Store, id: &str, serial: &str, digest: &str) -> Vec<Value> {
    let Ok(db) = store.connection.lock() else {
        return vec![];
    };
    let Ok(mut query) = db.prepare_cached(
        "SELECT width, height, viewport, sx, sy FROM match_hints
         WHERE asset=?1 AND device=?2 AND digest=?3 ORDER BY rowid DESC LIMIT 8",
    ) else {
        return vec![];
    };
    let Ok(rows) = query.query_map(params![id, serial, digest], read_hint) else {
        return vec![];
    };
    rows.filter_map(|entry| entry.ok()).collect()
}

// 一轮批量验证只读取一次设备历史，文件指纹在释放数据库锁后核对。
pub fn device_hints(store: &Store, serial: &str) -> Vec<(String, String, Value)> {
    let Ok(db) = store.connection.lock() else {
        return vec![];
    };
    let Ok(mut query) = db.prepare_cached(
        "SELECT width, height, viewport, sx, sy, asset, digest FROM match_hints
         WHERE device=?1 ORDER BY rowid DESC",
    ) else {
        return vec![];
    };
    let Ok(rows) = query.query_map([serial], |row| {
        Ok((row.get(5)?, row.get(6)?, read_hint(row)?))
    }) else {
        return vec![];
    };
    rows.flatten().collect()
}

pub fn lookup(
    store: &Store,
    id: &str,
    digest: &str,
    frame: &Value,
    viewport: &Value,
) -> Option<Value> {
    let viewport = area(viewport);
    hints(store, id, s(frame, "serial"), digest)
        .into_iter()
        .find(|hint| {
            n(hint, "width", 0.) == n(frame, "width", 0.)
                && n(hint, "height", 0.) == n(frame, "height", 0.)
                && hint["viewport"] == viewport
        })
}

pub fn remember(
    db: &Connection,
    id: &str,
    serial: &str,
    digest: &str,
    frame: &Value,
    result: &Value,
) -> rusqlite::Result<()> {
    let sx = n(result, "scaleX", 0.);
    let sy = n(result, "scaleY", 0.);
    if serial.is_empty()
        || digest.is_empty()
        || !result["viewport"].is_object()
        || !(0.1..=5.).contains(&sx)
        || !(0.1..=5.).contains(&sy)
    {
        return Ok(());
    }
    let viewport = area(&result["viewport"]).to_string();
    db.execute(
        "INSERT OR REPLACE INTO match_hints(asset,device,digest,width,height,viewport,sx,sy)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            id,
            serial,
            digest,
            n(frame, "width", 0.) as i64,
            n(frame, "height", 0.) as i64,
            viewport,
            sx,
            sy
        ],
    )?;
    db.execute(
        "DELETE FROM match_hints WHERE asset=?1 AND rowid NOT IN
         (SELECT rowid FROM match_hints WHERE asset=?1 ORDER BY rowid DESC LIMIT 8)",
        [id],
    )?;
    Ok(())
}

pub fn versions(asset: &Value) -> Vec<String> {
    crate::util::arr(asset, "versionIds")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

pub fn mask(asset: &Value) -> Result<String> {
    let learned = s(asset, "learnedMask");
    let manual = s(asset, "manualMask");
    for (encoded, allowed) in [(learned, "01234"), (manual, "-04")] {
        if !encoded.is_empty()
            && (encoded.len() != 256 || !encoded.chars().all(|c| allowed.contains(c)))
        {
            return Err("素材蒙版格式无效，请重置蒙版".into());
        }
    }
    let mut data = String::with_capacity(256);
    let mut total = 0;
    for i in 0..256 {
        let weight = match manual.as_bytes().get(i) {
            Some(b'0') => b'0',
            Some(b'4') => b'4',
            _ => learned.as_bytes().get(i).copied().unwrap_or(b'4'),
        };
        data.push(weight as char);
        total += (weight - b'0') as usize;
    }
    if total < 512 {
        return Err("请至少保留一半的有效素材区域".into());
    }
    if total == 1024 {
        data.clear();
    }
    Ok(data)
}

pub fn record(asset: &mut Value, result: &Value, reviewed: bool, learn: bool) {
    if learn && n(result, "sampleCount", 0.) >= 3. && result["learnedMask"].is_string() {
        let mut candidate = asset.clone();
        candidate["learnedMask"] = result["learnedMask"].clone();
        if mask(&candidate).is_ok() {
            asset["learnedMask"] = candidate["learnedMask"].clone();
            asset["sampleCount"] = result["sampleCount"].clone();
        }
    }
    if reviewed && crate::util::b(result, "requiresReview") {
        asset["stableVerified"] = json!(true);
    }
    let mut history = crate::util::arr(asset, "matchHistory");
    history.insert(
        0,
        json!({
            "at": crate::util::now(), "score": result["score"],
            "pixelScore": result["pixelScore"], "scaleX": result["scaleX"],
            "scaleY": result["scaleY"], "method": result["method"],
            "support": result["support"], "inliers": result["inliers"], "reviewed": reviewed
        }),
    );
    history.truncate(8);
    asset["matchHistory"] = json!(history);
}

pub fn save_profile(store: &Store, id: &str, profile: &Value) -> Result<()> {
    let mut db = store.connection.lock().map_err(|e| e.to_string())?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let load = |key: &str| -> Result<Value> {
        let raw: String = tx
            .query_row(
                "SELECT body FROM documents WHERE kind='asset' AND id=?1",
                [key],
                |r| r.get(0),
            )
            .map_err(|_| "素材已移除，请刷新后重试")?;
        store.decode_document("asset", &raw)
    };
    let mut asset = load(id)?;
    if asset["profileRevision"] != profile["revision"]
        || asset["verifiedAt"] != profile["verifiedAt"]
    {
        return Err("素材已更新，请重新打开匹配设置".into());
    }
    let ids = profile["versionIds"].as_array().ok_or("请选择外观版本")?;
    if ids.len() > 5 {
        return Err("每个素材最多关联 5 个其他外观版本".into());
    }
    let mut selected = std::collections::HashSet::new();
    for value in ids {
        let key = value.as_str().ok_or("外观版本无效")?;
        if id == key || !selected.insert(key) {
            return Err("不能关联自身或重复的外观版本".into());
        }
        let version = load(key)?;
        if !crate::util::b(&version, "calibrated") || s(&version, "verifiedAt").is_empty() {
            return Err("请先验证其他外观，再将其添加为版本".into());
        }
        if !versions(&version).is_empty() {
            return Err("请选择没有关联其他版本的独立素材".into());
        }
        if asset["referenceViewport"].is_object() && !version["referenceViewport"].is_object() {
            return Err("请为黑边模式选择带有原始内容区域的版本".into());
        }
    }
    if !ids.is_empty() {
        let parent: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM documents d, json_each(d.body, '$.versionIds') v
             WHERE d.kind='asset' AND v.value=?1)",
                [id],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if parent {
            return Err("此素材已作为其他素材的版本，不能再关联下一级版本".into());
        }
    }
    let before = mask(&asset)?;
    asset["manualMask"] = json!(s(profile, "manualMask"));
    if crate::util::b(profile, "clearLearned") {
        asset["learnedMask"] = Value::Null;
        asset["sampleCount"] = Value::Null;
    }
    if before != mask(&asset)? || crate::util::b(profile, "recalibrate") {
        asset["calibrated"] = json!(false);
        asset["verifiedAt"] = Value::Null;
        asset["stableVerified"] = json!(false);
        tx.execute("DELETE FROM match_hints WHERE asset=?1", [id])
            .map_err(|e| e.to_string())?;
    }
    asset["versionIds"] = json!(ids);
    asset["profileRevision"] = json!(crate::util::id());
    tx.execute(
        "UPDATE documents SET body=?1 WHERE kind='asset' AND id=?2",
        params![asset.to_string(), id],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}
