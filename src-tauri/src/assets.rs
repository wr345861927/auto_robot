//! 素材目录只描述库内层级。图片统一写入数据目录的 assets/<UUID>.png，
//! 不把用户选择的源路径、目录名或任务包中的路径拼到本地文件名上。
use crate::{
    core::Core,
    util::{self, s, Result},
};
use image::{DynamicImage, ImageFormat, ImageReader};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs::{self, File, Metadata},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Mutex, MutexGuard},
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct AssetLibrary {
    // 解码、写文件时不占用目录锁。提交时再确认目标目录和重名情况。
    write: Mutex<()>,
    active_import: Mutex<Option<String>>,
}

pub fn label(asset: &Value) -> String {
    join_folder(s(asset, "folderPath"), s(asset, "name"))
}

fn join_folder(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        return name.to_owned();
    }
    format!("{parent}/{name}")
}

fn validate_name(name: &str) -> Result<()> {
    if name.trim().is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
    {
        return Err(format!("无效的素材文件夹名称「{name}」"));
    }
    Ok(())
}

pub fn validate_folder(path: &str) -> Result<()> {
    if path.is_empty() {
        return Ok(());
    }
    // 限制外部任务包可能构造的树深度和累计路径大小。
    if path.len() > 4096 || path.split('/').count() > 64 {
        return Err("素材目录超过 64 层或路径过长，请缩短目录层级".into());
    }
    for name in path.split('/') {
        validate_name(name)?;
    }
    Ok(())
}

pub fn folder_document(path: String) -> (&'static str, String, Value) {
    let value = json!({"id":path});
    ("assetFolder", path, value)
}

fn read_image(path: &Path, metadata: &Metadata) -> Result<DynamicImage> {
    if !metadata.is_file() || metadata.len() > 30 * 1024 * 1024 {
        return Err("图片必须是 30MB 以内的文件".into());
    }
    let mut reader = ImageReader::open(path).map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| format!("图片解码失败或尺寸超限（最大 16384 × 16384）：{e}"))
}

// 写入时使用独占创建，失败或取消只清理本批次新建的副本。
#[derive(Default)]
struct PendingImages(Vec<PathBuf>);

impl PendingImages {
    fn write(
        &mut self,
        core: &Core,
        image: &DynamicImage,
        name: &str,
        mut value: Value,
    ) -> Result<Value> {
        let id = util::id();
        let target = core.data.join("assets").join(format!("{id}.png"));
        let file = File::create_new(&target).map_err(|e| format!("无法创建素材副本：{e}"))?;
        self.0.push(target.clone());
        let mut writer = BufWriter::new(file);
        image
            .write_to(&mut writer, ImageFormat::Png)
            .map_err(|e| format!("保存素材失败：{e}"))?;
        writer.flush().map_err(|e| format!("写入素材失败：{e}"))?;
        value["id"] = json!(id);
        value["name"] = json!(name);
        value["path"] = json!(target);
        value["width"] = json!(image.width());
        value["height"] = json!(image.height());
        value["calibrated"] = json!(false);
        value["createdAt"] = json!(util::now());
        Ok(value)
    }
}

impl Drop for PendingImages {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

#[derive(Default)]
struct FolderBatch {
    files: PendingImages,
    folders: Vec<String>,
    assets: Vec<Value>,
    ignored: usize,
    failed: usize,
    failures: Vec<String>,
}

impl FolderBatch {
    fn skip(&mut self, path: &Path, error: String) {
        self.failed += 1;
        if self.failures.len() < 5 {
            self.failures.push(format!("{}：{error}", path.display()));
        }
    }

    fn scan(
        &mut self,
        core: &Core,
        root: &Path,
        job: &str,
        progress: impl Fn(Value),
    ) -> Result<()> {
        let data = fs::canonicalize(&core.data).map_err(|e| e.to_string())?;
        if root == data || root.starts_with(data.join("assets")) {
            return Err("请选择源图片文件夹，不能重复导入应用数据目录或素材副本".into());
        }
        let mut stack = vec![(root.to_owned(), String::new())];
        let mut last = Instant::now();
        while let Some((directory, relative)) = stack.pop() {
            core.check_asset_import(job)?;
            let entries =
                fs::read_dir(&directory).map_err(|e| format!("无法读取目录「{relative}」：{e}"))?;
            self.folders.push(relative.clone());
            for entry in entries {
                core.check_asset_import(job)?;
                if last.elapsed() >= Duration::from_millis(120) {
                    progress(json!({"folders":self.folders.len(),"imported":self.assets.len()}));
                    last = Instant::now();
                }
                let entry = entry.map_err(|e| format!("读取目录「{relative}」失败：{e}"))?;
                let path = entry.path();
                let local = path.strip_prefix(root).map_err(|e| e.to_string())?;
                let metadata = match fs::symlink_metadata(&path) {
                    Ok(value) => value,
                    Err(error) => {
                        self.skip(local, error.to_string());
                        continue;
                    }
                };
                if util::is_link(&metadata) || path == data {
                    self.ignored += 1;
                    continue;
                }
                if metadata.is_dir() {
                    let child = join_folder(&relative, &entry.file_name().to_string_lossy());
                    validate_folder(&child)?;
                    stack.push((path, child));
                    continue;
                }
                let format = ImageFormat::from_path(&path).ok();
                if !matches!(
                    format,
                    Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
                ) {
                    self.ignored += 1;
                    continue;
                }
                match read_image(&path, &metadata) {
                    Ok(image) => {
                        let name = path.file_stem().unwrap_or_default().to_string_lossy();
                        let value = self.files.write(
                            core,
                            &image,
                            &name,
                            json!({"folderPath":relative}),
                        )?;
                        self.assets.push(value);
                    }
                    Err(error) => self.skip(local, error),
                }
            }
        }
        Ok(())
    }

    fn commit(mut self, core: &Core, parent: &str, name: &str, job: &str) -> Result<Value> {
        let _guard = core.lock_folder(parent)?;
        let taken: HashSet<_> = core
            .folder_paths()?
            .iter()
            .map(|path| path.to_lowercase())
            .collect();
        let base = join_folder(parent, name);
        let mut root = base.clone();
        let mut suffix = 2;
        while taken.contains(&root.to_lowercase()) {
            root = format!("{base} ({suffix})");
            suffix += 1;
        }
        let mut batch = Vec::with_capacity(self.folders.len() + self.assets.len());
        for child in &self.folders {
            let path = if child.is_empty() {
                root.clone()
            } else {
                join_folder(&root, child)
            };
            validate_folder(&path)?;
            batch.push(folder_document(path));
        }
        let imported = self.assets.len();
        for mut asset in self.assets {
            let relative = s(&asset, "folderPath");
            asset["folderPath"] = if relative.is_empty() {
                json!(root)
            } else {
                json!(join_folder(&root, relative))
            };
            batch.push(("asset", s(&asset, "id").to_owned(), asset));
        }
        core.check_asset_import(job)?;
        core.store.put_batch(&batch)?;
        self.files.0.clear();
        Ok(json!({
            "folderPath":root, "folders":self.folders.len(), "imported":imported,
            "ignored":self.ignored, "failed":self.failed, "failures":self.failures
        }))
    }
}

impl Core {
    pub fn folder_paths(&self) -> Result<Vec<String>> {
        Ok(self
            .store
            .list("assetFolder")?
            .iter()
            .map(|row| s(row, "id").to_owned())
            .collect())
    }

    pub fn lock_folder(&self, path: &str) -> Result<MutexGuard<'_, ()>> {
        let guard = self.asset_library.write.lock().map_err(|e| e.to_string())?;
        if !path.is_empty() {
            self.store
                .get("assetFolder", path)
                .map_err(|_| "目标文件夹不存在，请刷新素材库")?;
        }
        Ok(guard)
    }

    pub fn create_asset_folder(&self, parent: &str, name: &str) -> Result<String> {
        let _guard = self.lock_folder(parent)?;
        let name = name.trim();
        validate_name(name)?;
        let path = join_folder(parent, name);
        validate_folder(&path)?;
        let key = path.to_lowercase();
        if self
            .folder_paths()?
            .iter()
            .any(|item| item.to_lowercase() == key)
        {
            return Err("当前目录已有同名文件夹，请更换名称".into());
        }
        self.store.put_batch(&[folder_document(path.clone())])?;
        Ok(path)
    }

    pub fn delete_asset_folder(&self, path: &str) -> Result<()> {
        if path.is_empty() {
            return Err("不能删除素材库根目录".into());
        }
        let _guard = self.lock_folder(path)?;
        let prefix = format!("{path}/");
        if self
            .folder_paths()?
            .iter()
            .any(|item| item.starts_with(&prefix))
            || self
                .store
                .list("asset")?
                .iter()
                .any(|item| s(item, "folderPath") == path)
        {
            return Err("只能删除空文件夹，请先移出素材并清空子目录".into());
        }
        self.store.delete("assetFolder", path)
    }

    pub fn move_asset(&self, id: &str, folder: &str) -> Result<()> {
        let _guard = self.lock_folder(folder)?;
        self.store
            .patch("asset", id, &json!({"folderPath":folder}))?;
        Ok(())
    }

    pub fn save_asset(
        &self,
        image: &DynamicImage,
        name: &str,
        folder: &str,
        metadata: Value,
    ) -> Result<Value> {
        let mut files = PendingImages::default();
        let mut asset = files.write(self, image, name, metadata)?;
        let _guard = self.lock_folder(folder)?;
        asset["folderPath"] = json!(folder);
        self.store.put("asset", s(&asset, "id"), &asset)?;
        files.0.clear();
        Ok(asset)
    }

    pub fn import_asset(&self, path: &Path, folder: &str) -> Result<Value> {
        let metadata = fs::metadata(path).map_err(|e| e.to_string())?;
        let image = read_image(path, &metadata)?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        self.save_asset(&image, &name, folder, json!({}))
    }

    fn check_asset_import(&self, job: &str) -> Result<()> {
        let active = self
            .asset_library
            .active_import
            .lock()
            .map_err(|e| e.to_string())?;
        if self.exiting.load(Ordering::SeqCst) || active.as_deref() != Some(job) {
            return Err("已取消导入文件夹".into());
        }
        Ok(())
    }

    pub fn cancel_asset_import(&self, job: &str) -> Result<()> {
        let mut active = self
            .asset_library
            .active_import
            .lock()
            .map_err(|e| e.to_string())?;
        if active.as_deref() == Some(job) {
            *active = None;
        }
        Ok(())
    }

    pub fn import_asset_folder(
        &self,
        path: &Path,
        parent: &str,
        job: &str,
        progress: impl Fn(Value),
    ) -> Result<Value> {
        let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !metadata.is_dir() || util::is_link(&metadata) {
            return Err("请选择普通文件夹，不能导入目录链接或联接点".into());
        }
        let root = fs::canonicalize(path).map_err(|e| e.to_string())?;
        let name = root
            .file_name()
            .ok_or("请选择具体的素材文件夹")?
            .to_string_lossy();
        validate_name(&name)?;
        {
            let mut active = self
                .asset_library
                .active_import
                .lock()
                .map_err(|e| e.to_string())?;
            if active.is_some() {
                return Err("已有文件夹正在导入，请稍后再试".into());
            }
            *active = Some(job.to_owned());
        }
        let mut batch = FolderBatch::default();
        let result = batch
            .scan(self, &root, job, progress)
            .and_then(|()| batch.commit(self, parent, &name, job));
        self.cancel_asset_import(job)?;
        result
    }
}
