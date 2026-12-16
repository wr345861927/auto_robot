//! 默认目录保留位置配置。所有 IPC 和调度通过同一个入口取得当前 Core，
//! 迁移时独占它，直到新库与对应的文件都可以使用。
use crate::{
    core::Core,
    storage::Store,
    util::{self, Result},
};
use rusqlite::{
    backup::{Backup, StepResult},
    params, Connection,
};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
    time::{Duration, Instant},
};

pub const DATABASE: &str = "auto-robot.sqlite3";
pub const FOLDERS: [&str; 3] = ["assets", "frames", "runs"];
const LOCATION: &str = "data-location.json";
const BUSY: &str = "正在读写应用数据，请等待当前操作完成后再迁移";

pub struct Workspace {
    core: RwLock<Arc<Core>>,
    pub default_dir: PathBuf,
    pub from_environment: bool,
    cancelled: AtomicBool,
}

impl Workspace {
    pub fn open(app_data: PathBuf, resource: PathBuf) -> Result<Arc<Self>> {
        let override_dir = std::env::var_os("AUTO_ROBOT_DATA_DIR");
        let from_environment = override_dir.is_some();
        let default_dir = override_dir.map(PathBuf::from).unwrap_or(app_data);
        let default_dir = std::path::absolute(default_dir).map_err(|e| e.to_string())?;
        // 原生自检只访问显式传入的隔离目录，不能跟随用户的目录配置。
        let data = if crate::diagnostics::enabled() {
            default_dir.clone()
        } else {
            read_location(&default_dir)?
        };
        let core = Core::open(data.clone(), resource)
            .map_err(|e| format!("无法打开应用数据目录「{}」：{e}", data.display()))?;
        Ok(Self::new(core, default_dir, from_environment))
    }

    pub fn new(core: Arc<Core>, default_dir: PathBuf, from_environment: bool) -> Arc<Self> {
        Arc::new(Self {
            core: RwLock::new(core),
            default_dir,
            from_environment,
            cancelled: AtomicBool::new(false),
        })
    }

    pub fn current(&self) -> Result<Arc<Core>> {
        let core = self.core.try_read().map_err(|_| "数据迁移中，请稍后再试")?;
        Ok(core.clone())
    }

    pub fn cancel_migration(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn shutdown(&self) {
        self.cancel_migration();
        if let Ok(core) = self.core.read() {
            core.shutdown();
        }
    }

    pub fn migrate(&self, path: Option<PathBuf>, progress: impl Fn(Value)) -> Result<Value> {
        let mut current = self.core.try_write().map_err(|_| BUSY)?;
        self.cancelled.store(false, Ordering::Release);
        if current.exiting.load(Ordering::SeqCst) || crate::diagnostics::enabled() {
            return Err("应用退出或诊断期间无法迁移数据".into());
        }
        if !current.active.lock().map_err(|e| e.to_string())?.is_empty() {
            return Err("请先停止运行中、已暂停和排队中的任务，再迁移数据".into());
        }
        current.verification.ensure_idle()?;
        // 写锁禁止新请求进入。任何未结束的工作线程、导入或调度仍持有引用时，
        // 都无法取得独占可变引用，避免复制期间漏掉一次写入。
        let core = Arc::get_mut(&mut current).ok_or(BUSY)?;
        let source = core.data.clone();
        if read_location(&self.default_dir)? != source {
            return Err("数据目录配置已在应用外更改，请重新启动后再操作".into());
        }
        let target = path.unwrap_or_else(|| self.default_dir.clone());
        let target = validate_target(&source, &target, &self.default_dir)?;
        let frames = core.frames.get_mut().map_err(|e| e.to_string())?;
        checked_metadata(&source.join(DATABASE))?;
        let database = target.join(DATABASE);
        File::create_new(&database).map_err(|e| format!("无法在目标目录创建数据库：{e}"))?;
        let mut transfer = Transfer {
            source: &source,
            target: &target,
            files: Vec::new(),
            directories: Vec::new(),
            cancelled: &self.cancelled,
            progress: &progress,
        };
        let result = transfer.copy(&core.store, &database).and_then(|store| {
            transfer.check_cancelled()?;
            progress(json!({"phase":"commit"}));
            save_location(&self.default_dir, &target)?;
            Ok(store)
        });
        let store = match result {
            Ok(store) => store,
            Err(error) => {
                if let Err(cleanup) = transfer.cleanup(&target) {
                    return Err(format!(
                        "{error}。原目录未切换，目标目录有残留文件：{cleanup}"
                    ));
                }
                return Err(error);
            }
        };
        // 位置配置提交之后只做内存切换。先关闭原连接，由 SQLite 回收 WAL 与共享内存。
        core.store = store;
        core.data = target.clone();
        core.verification.relocate(&target);
        frames.clear();
        let warning = transfer.cleanup(&source).err().map(|error| {
            format!(
                "已迁移到新目录，原目录「{}」有文件未能清理：{error}",
                source.display()
            )
        });
        Ok(json!({"dataDir":target, "warning":warning}))
    }
}

fn read_location(default_dir: &Path) -> Result<PathBuf> {
    let config = default_dir.join(LOCATION);
    let bytes = match fs::read(&config) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(default_dir.to_owned());
        }
        Err(error) => {
            return Err(format!(
                "无法读取数据目录配置「{}」：{error}",
                config.display()
            ));
        }
    };
    let path: PathBuf = serde_json::from_slice(&bytes)
        .map_err(|e| format!("数据目录配置「{}」损坏：{e}", config.display()))?;
    if !path.is_absolute() || !path.join(DATABASE).is_file() {
        return Err(format!(
            "找不到「{}」中的数据库。请连接原磁盘或恢复原数据目录后重新启动，避免创建空数据库。",
            path.display()
        ));
    }
    Ok(path)
}

fn save_location(default_dir: &Path, target: &Path) -> Result<()> {
    let config = default_dir.join(LOCATION);
    if target == default_dir {
        return fs::remove_file(config).map_err(|e| format!("无法恢复默认目录配置：{e}"));
    }
    let bytes = serde_json::to_vec(target).map_err(|e| e.to_string())?;
    let temp = default_dir.join(format!(".location-{}.tmp", util::id()));
    let mut file = File::create_new(&temp).map_err(|e| format!("无法写入目录配置：{e}"))?;
    let written = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    if let Err(error) = written.and_then(|_| fs::rename(&temp, config)) {
        let _ = fs::remove_file(&temp);
        return Err(format!("保存数据目录配置失败：{error}"));
    }
    Ok(())
}

fn checked_metadata(path: &Path) -> Result<fs::Metadata> {
    let metadata =
        fs::symlink_metadata(path).map_err(|e| format!("无法访问「{}」：{e}", path.display()))?;
    if util::is_link(&metadata) {
        return Err(format!("不能迁移链接或联接点「{}」", path.display()));
    }
    Ok(metadata)
}

fn directory_key(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() || path.file_name().is_none() || !checked_metadata(path)?.is_dir() {
        return Err("请选择具体的本地文件夹，不能使用磁盘根目录".into());
    }
    let resolved = fs::canonicalize(path).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let resolved = PathBuf::from(resolved.to_string_lossy().to_lowercase());
    Ok(resolved)
}

fn validate_target(source: &Path, target: &Path, default_dir: &Path) -> Result<PathBuf> {
    let old = directory_key(source)?;
    let new = directory_key(target)?;
    let base = directory_key(default_dir)?;
    if old == new {
        return Err("所选文件夹已经是当前数据目录".into());
    }
    if new.starts_with(&old)
        || old.starts_with(&new)
        || (new != base && (new.starts_with(&base) || base.starts_with(&new)))
    {
        return Err("新目录不能与当前目录或默认目录互相包含".into());
    }
    if new != base {
        if fs::read_dir(target)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
        {
            return Err("请选择空文件夹，避免覆盖已有数据".into());
        }
        return Ok(target.to_owned());
    }
    // 返回默认目录时，位置配置和其余非应用文件必须保留。
    for name in FOLDERS.into_iter().chain([
        DATABASE,
        "auto-robot.sqlite3-wal",
        "auto-robot.sqlite3-shm",
        "auto-robot.sqlite3-journal",
    ]) {
        match fs::symlink_metadata(default_dir.join(name)) {
            Ok(_) => {
                return Err(format!(
                    "默认目录已有「{name}」，请先备份并移出该项，避免覆盖"
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!("检查默认目录失败：{error}"));
            }
        }
    }
    Ok(default_dir.to_owned())
}

fn data_version(store: &Store) -> Result<i64> {
    let connection = store.connection.lock().map_err(|e| e.to_string())?;
    connection
        .query_row("PRAGMA data_version", [], |row| row.get(0))
        .map_err(|e| e.to_string())
}

struct CopiedFile {
    relative: PathBuf,
    original: fs::Metadata,
    size: u64,
}

struct Transfer<'a> {
    source: &'a Path,
    target: &'a Path,
    files: Vec<CopiedFile>,
    directories: Vec<PathBuf>,
    cancelled: &'a AtomicBool,
    progress: &'a dyn Fn(Value),
}

impl Transfer<'_> {
    fn check_cancelled(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err("已取消迁移，仍使用原数据目录".into());
        }
        Ok(())
    }

    fn copy(&mut self, source_store: &Store, database: &Path) -> Result<Store> {
        (self.progress)(json!({"phase":"database"}));
        let version = data_version(source_store)?;
        self.backup(source_store, database)?;
        let store = Store::open(database)?;
        self.update_records(&store)?;
        (self.progress)(json!({"phase":"files","files":0}));
        let mut last = Instant::now();
        let mut stack: Vec<_> = FOLDERS.iter().map(PathBuf::from).collect();
        while let Some(relative) = stack.pop() {
            self.check_cancelled()?;
            let source = self.source.join(&relative);
            let target = self.target.join(&relative);
            let metadata = checked_metadata(&source)?;
            if relative.components().count() == 1 && !metadata.is_dir() {
                return Err(format!("应用子目录「{}」无效", source.display()));
            }
            if metadata.is_dir() {
                fs::create_dir(&target)
                    .map_err(|e| format!("无法创建「{}」：{e}", target.display()))?;
                self.directories.push(relative.clone());
                let entries = fs::read_dir(&source)
                    .map_err(|e| format!("无法读取「{}」：{e}", source.display()))?;
                for entry in entries {
                    let entry = entry.map_err(|e| e.to_string())?;
                    stack.push(relative.join(entry.file_name()));
                }
            } else if metadata.is_file() {
                let file = File::create_new(&target)
                    .map_err(|e| format!("无法创建「{}」：{e}", target.display()))?;
                let result = self.copy_file(&source, file, &metadata);
                self.files.push(CopiedFile {
                    relative: relative.clone(),
                    original: metadata,
                    size: result.as_ref().copied().unwrap_or_default(),
                });
                result.map_err(|e| format!("迁移「{}」失败：{e}", relative.display()))?;
            } else {
                return Err(format!("无法迁移非常规文件「{}」", source.display()));
            }
            if last.elapsed() >= Duration::from_millis(150) {
                (self.progress)(json!({"phase":"files","files":self.files.len()}));
                last = Instant::now();
            }
        }
        (self.progress)(json!({"phase":"verify","files":self.files.len()}));
        // 用户仍可能在资源管理器或数据库工具中修改文件。切换前再次核对两端。
        for file in &self.files {
            self.check_cancelled()?;
            let source = checked_metadata(&self.source.join(&file.relative))?;
            let target = checked_metadata(&self.target.join(&file.relative))?;
            if !source.is_file()
                || !target.is_file()
                || source.len() != file.original.len()
                || source.modified().ok() != file.original.modified().ok()
                || target.len() != file.size
            {
                return Err(format!("迁移期间文件发生变化：{}", file.relative.display()));
            }
        }
        if data_version(source_store)? != version {
            return Err("迁移期间数据库被其他程序修改，请关闭相关程序后重试".into());
        }
        Ok(store)
    }

    fn copy_file(&self, path: &Path, mut output: File, metadata: &fs::Metadata) -> Result<u64> {
        let size = if path.file_name().is_some_and(|name| name == "snapshot.json")
            && path.parent().and_then(Path::parent) == Some(self.source.join("runs").as_path())
        {
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            let mut snapshot: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if let Some(assets) = snapshot.get_mut("assets") {
                self.rebase_paths(assets);
            }
            let bytes = serde_json::to_vec_pretty(&snapshot).map_err(|e| e.to_string())?;
            output.write_all(&bytes).map_err(|e| e.to_string())?;
            bytes.len() as u64
        } else {
            let mut input = File::open(path).map_err(|e| e.to_string())?;
            let size = io::copy(&mut input, &mut output).map_err(|e| e.to_string())?;
            if size != metadata.len() {
                return Err("复制字节数与源文件不一致".into());
            }
            size
        };
        // 历史清理使用原截图的修改时间。
        let modified = metadata.modified().map_err(|e| e.to_string())?;
        output.set_modified(modified).map_err(|e| e.to_string())?;
        output.sync_all().map_err(|e| e.to_string())?;
        Ok(size)
    }

    fn backup(&self, store: &Store, destination: &Path) -> Result<()> {
        // SQLite 在线备份包含已经提交、尚未写回主文件的 WAL 页。
        let source = store.connection.lock().map_err(|e| e.to_string())?;
        let mut target = Connection::open(destination).map_err(|e| e.to_string())?;
        let backup = Backup::new(&source, &mut target).map_err(|e| e.to_string())?;
        loop {
            self.check_cancelled()?;
            match backup
                .step(256)
                .map_err(|e| format!("备份数据库失败：{e}"))?
            {
                StepResult::Done => {
                    return Ok(());
                }
                StepResult::More => {}
                _ => {
                    return Err("数据库正被占用，请关闭其他访问数据库的程序后重试".into());
                }
            }
        }
    }

    fn update_records(&self, store: &Store) -> Result<()> {
        let mut db = store.connection.lock().map_err(|e| e.to_string())?;
        let tx = db.transaction().map_err(|e| e.to_string())?;
        // 只修改应用生成的路径字段，保留任务文本、设备参数、外部文件路径等用户内容。
        for (select, update) in [
            ("SELECT rowid, body FROM documents WHERE kind='asset'",
             "UPDATE documents SET body=?1 WHERE rowid=?2"),
            ("SELECT rowid, body FROM logs WHERE instr(body, '\"path\"') OR instr(body, '\"screenshot\"')",
             "UPDATE logs SET body=?1 WHERE rowid=?2"),
        ] {
            let mut query = tx.prepare(select).map_err(|e| e.to_string())?;
            let mut write = tx.prepare(update).map_err(|e| e.to_string())?;
            let mut rows = query.query([]).map_err(|e| e.to_string())?;
            while let Some(row) = rows.next().map_err(|e| e.to_string())? {
                self.check_cancelled()?;
                let id: i64 = row.get(0).map_err(|e| e.to_string())?;
                let body: String = row.get(1).map_err(|e| e.to_string())?;
                let mut record: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
                if self.rebase_paths(&mut record) {
                    write.execute(params![record.to_string(), id]).map_err(|e| e.to_string())?;
                }
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        let check: String = db
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(|e| format!("校验数据库失败：{e}"))?;
        if check != "ok" {
            return Err(format!("迁移后的数据库未通过完整性检查：{check}"));
        }
        Ok(())
    }

    fn rebase_paths(&self, value: &mut Value) -> bool {
        let mut changed = false;
        match value {
            Value::Object(fields) => {
                for (key, item) in fields {
                    if matches!(key.as_str(), "path" | "screenshot") && item.is_string() {
                        let path = Path::new(item.as_str().unwrap_or_default());
                        if let Ok(relative) = path.strip_prefix(self.source) {
                            if FOLDERS.iter().any(|folder| relative.starts_with(folder))
                                && relative
                                    .components()
                                    .all(|part| matches!(part, Component::Normal(_)))
                            {
                                *item = json!(self.target.join(relative));
                                changed = true;
                            }
                        }
                    } else {
                        changed |= self.rebase_paths(item);
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    changed |= self.rebase_paths(item);
                }
            }
            _ => {}
        }
        changed
    }

    // 只移除本次成功创建的条目。目录中若有其他文件，保留目录及文件并提示。
    fn cleanup(&self, root: &Path) -> Result<()> {
        let mut failure = fs::remove_file(root.join(DATABASE))
            .err()
            .map(|e| format!("{DATABASE}：{e}"));
        for file in self.files.iter().rev() {
            if let Err(error) = fs::remove_file(root.join(&file.relative)) {
                failure.get_or_insert_with(|| format!("{}：{error}", file.relative.display()));
            }
        }
        for relative in self.directories.iter().rev() {
            if let Err(error) = fs::remove_dir(root.join(relative)) {
                failure.get_or_insert_with(|| format!("{}：{error}", relative.display()));
            }
        }
        match failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}
