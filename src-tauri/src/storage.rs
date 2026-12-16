use crate::util::{self, s, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};
pub struct Store {
    pub connection: Mutex<Connection>,
    asset_dir: PathBuf,
}
fn versioned(kind: &str, value: &Value) -> Result<Value> {
    let mut value = value.clone();
    if ["task", "asset", "assetFolder", "profile", "schedule", "run", "settings", "ocrTemplate"].contains(&kind) {
        if !value.is_object() {
            return Err(format!("{kind} 配置必须为对象"));
        }
        if value
            .get("schemaVersion")
            .is_some_and(|version| version.as_u64() != Some(1))
        {
            return Err(format!("不支持此 {kind} 配置版本"));
        }
        value["schemaVersion"] = json!(1);
    }
    Ok(value)
}
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if version > 1 {
            return Err("数据库版本高于当前应用支持的版本，请使用较新版本的 Auto Robot".into());
        }
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; CREATE TABLE IF NOT EXISTS documents(kind TEXT NOT NULL,id TEXT NOT NULL,body TEXT NOT NULL,PRIMARY KEY(kind,id)); CREATE TABLE IF NOT EXISTS logs(id TEXT PRIMARY KEY,run_id TEXT NOT NULL,at TEXT NOT NULL,body TEXT NOT NULL); CREATE INDEX IF NOT EXISTS logs_run ON logs(run_id,at);").map_err(|e|e.to_string())?;
        crate::matching::initialize(&conn).map_err(|e| e.to_string())?;
        conn.pragma_update(None, "user_version", 1)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            connection: Mutex::new(conn),
            asset_dir: path.with_file_name("assets"),
        })
    }
    pub(crate) fn decode_document(&self, kind: &str, body: &str) -> Result<Value> {
        let mut value: Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
        // 迁移数据目录后，库内图片仍与数据库相邻，旧记录中的绝对路径可能已失效。
        if kind == "asset" {
            if let Ok(id) = uuid::Uuid::parse_str(s(&value, "id")) {
                let filename = format!("{id}.png");
                let stored = Path::new(s(&value, "path"));
                if stored.ends_with(Path::new("assets").join(&filename)) {
                    value["path"] = json!(self.asset_dir.join(filename));
                }
            }
        }
        Ok(value)
    }
    pub fn list(&self, kind: &str) -> Result<Vec<Value>> {
        let conn = self.connection.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT body FROM documents WHERE kind=?1 ORDER BY rowid DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([kind], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.map(|r| self.decode_document(kind, &r.map_err(|e| e.to_string())?))
            .collect()
    }
    pub fn get(&self, kind: &str, id: &str) -> Result<Value> {
        let conn = self.connection.lock().map_err(|e| e.to_string())?;
        let body: String = conn
            .query_row(
                "SELECT body FROM documents WHERE kind=?1 AND id=?2",
                params![kind, id],
                |r| r.get(0),
            )
            .map_err(|_| format!("找不到 {kind}: {id}"))?;
        self.decode_document(kind, &body)
    }
    pub fn put(&self, kind: &str, id: &str, value: &Value) -> Result<()> {
        let value = versioned(kind, value)?;
        self.connection.lock().map_err(|e|e.to_string())?.execute("INSERT INTO documents(kind,id,body) VALUES (?1,?2,?3) ON CONFLICT(kind,id) DO UPDATE SET body=excluded.body",params![kind,id,value.to_string()]).map_err(|e|e.to_string())?;
        Ok(())
    }
    pub fn patch(&self, kind: &str, id: &str, updates: &Value) -> Result<Value> {
        let updates = updates.as_object().ok_or("更新内容必须为对象")?;
        let mut connection = self.connection.lock().map_err(|e| e.to_string())?;
        let transaction = connection.transaction().map_err(|e| e.to_string())?;
        let body: String = transaction
            .query_row(
                "SELECT body FROM documents WHERE kind=?1 AND id=?2",
                params![kind, id],
                |row| row.get(0),
            )
            .map_err(|_| format!("找不到 {kind}: {id}"))?;
        let mut value: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        let object = value.as_object_mut().ok_or("存储记录不是对象")?;
        for (key, update) in updates {
            object.insert(key.clone(), update.clone());
        }
        transaction
            .execute(
                "UPDATE documents SET body=?3 WHERE kind=?1 AND id=?2",
                params![kind, id, value.to_string()],
            )
            .map_err(|e| e.to_string())?;
        transaction.commit().map_err(|e| e.to_string())?;
        Ok(value)
    }
    pub fn put_batch(&self, items: &[(&str, String, Value)]) -> Result<()> {
        let mut conn = self.connection.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for (kind, id, value) in items {
            let value = versioned(kind, value)?;
            tx.execute("INSERT INTO documents(kind,id,body) VALUES (?1,?2,?3) ON CONFLICT(kind,id) DO UPDATE SET body=excluded.body",params![kind,id,value.to_string()]).map_err(|e|e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }
    pub fn delete(&self, kind: &str, id: &str) -> Result<()> {
        self.connection
            .lock()
            .map_err(|e| e.to_string())?
            .execute(
                "DELETE FROM documents WHERE kind=?1 AND id=?2",
                params![kind, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn log(
        &self,
        run_id: &str,
        level: &str,
        node: Option<&str>,
        message: &str,
        data: Value,
    ) -> Result<Value> {
        let value = json!({"id":util::id(),"runId":run_id,"at":util::now(),"level":level,"nodeId":node,"message":message,"data":data});
        self.connection
            .lock()
            .map_err(|e| e.to_string())?
            .execute(
                "INSERT INTO logs(id,run_id,at,body) VALUES (?1,?2,?3,?4)",
                params![s(&value, "id"), run_id, s(&value, "at"), value.to_string()],
            )
            .map_err(|e| e.to_string())?;
        Ok(value)
    }
    pub fn logs(&self, run_id: &str) -> Result<Vec<Value>> {
        let conn = self.connection.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT body FROM logs WHERE run_id=?1 ORDER BY at,rowid LIMIT 20000")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([run_id], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.map(|r| {
            serde_json::from_str(&r.map_err(|e| e.to_string())?).map_err(|e| e.to_string())
        })
        .collect()
    }
    pub fn clear_run_logs(&self, run_id: &str) -> Result<Vec<String>> {
        let conn = self.connection.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("DELETE FROM logs WHERE run_id=?1 RETURNING id")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([run_id], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.map(|r| r.map_err(|e| e.to_string())).collect()
    }
    pub fn delete_run(&self, id: &str) -> Result<()> {
        let mut conn = self.connection.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM logs WHERE run_id=?1", [id])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM documents WHERE kind='run' AND id=?1", [id])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }
}
