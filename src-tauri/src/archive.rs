use crate::{
    core::Core,
    util::{self, arr, b, s, Result},
    validation,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};
/// 移除仅本机有意义的素材字段，避免本地状态随任务包扩散。
fn strip_local_fields(asset: &mut Value) {
    if let Some(object) = asset.as_object_mut() {
        object.remove("importedAt");
        object.remove("matchHistory");
        object.remove("profileRevision");
    }
}
/// 参考分辨率必须为正的有限数值，且不超过截图尺寸上限。
fn valid_reference(asset: &Value, key: &str) -> bool {
    asset
        .get(key)
        .and_then(Value::as_f64)
        .is_some_and(|value| value.is_finite() && value > 0.0 && value <= 16384.0)
}
/// 只有同时具备成功验证记录和有效参考分辨率时，才沿用任务包内的校准结论。
fn trusted_calibration(asset: &Value) -> bool {
    b(asset, "calibrated")
        && !s(asset, "verifiedAt").trim().is_empty()
        && valid_reference(asset, "referenceWidth")
        && valid_reference(asset, "referenceHeight")
}
pub fn export(core: &Core, task_id: &str, path: &Path) -> Result<()> {
    let (tasks, assets) = validation::maps(core)?;
    let errors = validation::portable_errors(task_id, &tasks, &assets);
    if !errors.is_empty() {
        return Err(format!(
            "请制作方完成分享准备后再导出：{}",
            errors.join("；")
        ));
    }
    let closure = validation::closure(task_id, &tasks)?;
    let settings = core.settings();
    let mut exported = Vec::new();
    let mut ids = HashSet::new();
    for id in closure {
        let task = tasks.get(&id).unwrap();
        for node in arr(task, "nodes") {
            ids.extend(validation::expanded_ids(&node["params"], &assets));
        }
        let mut copy = task.clone();
        copy["capturePolicy"] = crate::runtime::resolve_capture_policy(task, &settings)?;
        exported.push(copy);
    }
    if ids.len() + 1 > 2000 {
        return Err("任务包最多包含 1999 个素材，请拆分任务".into());
    }
    let mut files = Vec::new();
    let mut total = 0usize;
    let mut asset_values = Vec::new();
    for id in ids {
        let mut asset = assets.get(&id).cloned().ok_or("导出素材不存在")?;
        let bytes = fs::read(s(&asset, "path")).map_err(|e| e.to_string())?;
        if bytes.len() > 30 * 1024 * 1024 {
            return Err(format!(
                "素材「{}」超过任务包单文件 30MB 限制",
                crate::assets::label(&asset)
            ));
        }
        total += bytes.len();
        if total > 300 * 1024 * 1024 {
            return Err("任务包内容超过 300MB，请拆分任务".into());
        }
        let relative = format!("assets/{}.png", util::id());
        files.push((relative.clone(), bytes));
        strip_local_fields(&mut asset);
        asset["path"] = json!(relative);
        asset_values.push(asset);
    }
    let manifest = serde_json::to_vec_pretty(
        &json!({"schemaVersion":3,"rootTaskId":task_id,"tasks":exported,"assets":asset_values}),
    )
    .map_err(|e| e.to_string())?;
    if manifest.len() > 30 * 1024 * 1024 || total + manifest.len() > 300 * 1024 * 1024 {
        return Err("任务包描述或总内容超过导入限制，请拆分任务".into());
    }
    files.push(("manifest.json".into(), manifest));
    // 在创建目标文件前生成完整 ZIP，避免导出一个接收端必然拒绝的包。
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(&name, options).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    let bytes = zip.finish().map_err(|e| e.to_string())?.into_inner();
    if bytes.len() > 300 * 1024 * 1024 {
        return Err("压缩任务包超过 300MB，请拆分任务".into());
    }
    fs::write(path, bytes).map_err(|e| e.to_string())?;
    Ok(())
}
pub fn import(core: &Core, path: &Path) -> Result<Value> {
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > 300 * 1024 * 1024 {
        return Err("导入包不能超过 300MB".into());
    }
    let mut zip =
        ZipArchive::new(File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if zip.len() > 2000 {
        return Err("导入包文件数过多".into());
    }
    let mut entries = HashMap::new();
    let mut total = 0u64;
    for index in 0..zip.len() {
        let mut item = zip.by_index(index).map_err(|e| e.to_string())?;
        let name = item.name().to_string();
        if item.is_dir() {
            continue;
        }
        if item.enclosed_name().is_none()
            || name.contains('\\')
            || name.starts_with('/')
            || name.contains(':')
        {
            return Err("导入包含不安全路径".into());
        }
        if item.size() > 30 * 1024 * 1024 {
            return Err("导入包单个文件过大".into());
        }
        total += item.size();
        if total > 300 * 1024 * 1024 {
            return Err("导入包解压尺寸过大".into());
        }
        let mut bytes = Vec::new();
        item.by_ref()
            .take(30 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > 30 * 1024 * 1024 {
            return Err("导入包文件超过限制".into());
        }
        if entries.insert(name, bytes).is_some() {
            return Err("导入包包含重复路径".into());
        }
    }
    let manifest: Value = serde_json::from_slice(
        entries
            .get("manifest.json")
            .ok_or("导入包缺少 manifest.json")?,
    )
    .map_err(|e| e.to_string())?;
    let manifest_version = manifest["schemaVersion"].as_u64().unwrap_or(0);
    if !matches!(manifest_version, 1 | 2 | 3) {
        return Err("不支持的导入包版本".into());
    }
    let original_tasks = arr(&manifest, "tasks");
    let original_assets = arr(&manifest, "assets");
    if !manifest["tasks"].is_array()
        || !manifest["assets"].is_array()
        || original_tasks.iter().any(|v| {
            !v.is_object()
                || s(v, "id").is_empty()
                || !v["nodes"].is_array()
                || arr(v, "nodes")
                    .iter()
                    .any(|node| !node.is_object() || !node["params"].is_object())
        })
        || original_assets
            .iter()
            .any(|v| !v.is_object() || s(v, "id").is_empty())
    {
        return Err("导入任务或素材结构无效".into());
    }
    if original_tasks.is_empty() || original_tasks.len() > 100 {
        return Err("导入任务数量应为 1–100".into());
    }
    let task_ids: HashMap<String, String> = original_tasks
        .iter()
        .map(|v| (s(v, "id").to_string(), util::id()))
        .collect();
    let asset_ids: HashMap<String, String> = original_assets
        .iter()
        .map(|v| (s(v, "id").to_string(), util::id()))
        .collect();
    if task_ids.len() != original_tasks.len() || asset_ids.len() != original_assets.len() {
        return Err("导入 ID 重复".into());
    }
    let root_id = task_ids
        .get(s(&manifest, "rootTaskId"))
        .ok_or("导入包根任务不存在")?
        .clone();
    if manifest_version == 3
        && original_tasks
            .iter()
            .any(|task| !task["capturePolicy"].is_object())
    {
        return Err("版本 3 任务包缺少制作方运行取屏配置".into());
    }
    let stage = core.data.join(format!("import-{}", util::id()));
    util::mkdir(&stage)?;
    let result = (|| {
        let mut assets = HashMap::new();
        let mut folders = HashSet::new();
        let mut imported_assets = Vec::new();
        let mut verified = 0u64;
        let mut pending = 0u64;
        for mut asset in original_assets {
            // 只还原被引用素材的相对目录，永远不将它用作磁盘或 ZIP 路径。
            if let Some(value) = asset.get("folderPath") {
                let mut path = value.as_str().ok_or("素材目录格式无效")?;
                crate::assets::validate_folder(path)?;
                while !path.is_empty() && folders.insert(path.to_owned()) {
                    path = path.rsplit_once('/').map_or("", |(parent, _)| parent);
                }
            }
            let bytes = entries.get(s(&asset, "path")).ok_or("导入包缺少引用图片")?;
            let img = image::load_from_memory(bytes).map_err(|e| format!("导入图片无效: {e}"))?;
            let id = asset_ids.get(s(&asset, "id")).unwrap().clone();
            if !asset["referenceViewport"].is_null()
                && !crate::adaptation::rect_valid(
                    &asset["referenceViewport"],
                    util::n(&asset, "referenceWidth", 0.0),
                    util::n(&asset, "referenceHeight", 0.0),
                )
            {
                return Err(format!("素材「{}」的原始内容区无效", crate::assets::label(&asset)));
            }
            let file = stage.join(format!("{id}.png"));
            let target = core.data.join("assets").join(format!("{id}.png"));
            img.save(&file).map_err(|e| e.to_string())?;
            asset["id"] = json!(id);
            asset["path"] = json!(target);
            asset["width"] = json!(img.width());
            asset["height"] = json!(img.height());
            // 沿用导出方的校准结论；记录不可信时降级，避免绕过运行前的素材校验。
            if trusted_calibration(&asset) {
                asset["calibrated"] = json!(true);
                verified += 1;
            } else {
                asset["calibrated"] = json!(false);
                if let Some(object) = asset.as_object_mut() {
                    object.remove("referenceWidth");
                    object.remove("referenceHeight");
                    object.remove("verifiedAt");
                    object.remove("referenceViewport");
                }
                pending += 1;
            }
            crate::matching::mask(&asset)?;
            if let Some(values) = asset.get_mut("versionIds") {
                let versions = values.as_array_mut().ok_or("素材外观列表格式无效")?;
                if versions.len() > 5 {
                    return Err("素材外观版本过多".into());
                }
                let mut seen = HashSet::new();
                for version in versions {
                    let remapped = asset_ids
                        .get(version.as_str().ok_or("外观版本格式无效")?)
                        .ok_or("任务包缺少关联的素材版本")?;
                    if remapped == &id || !seen.insert(remapped) {
                        return Err("素材不能关联自身或重复版本".into());
                    }
                    *version = json!(remapped);
                }
            }
            strip_local_fields(&mut asset);
            asset["importedAt"] = json!(util::now());
            imported_assets.push(asset.clone());
            assets.insert(id, asset);
        }
        for asset in assets.values() {
            for version in crate::matching::versions(asset) {
                if !crate::matching::versions(&assets[&version]).is_empty() {
                    return Err("任务包包含嵌套外观版本".into());
                }
            }
        }
        let mut tasks = HashMap::new();
        let mut imported = Vec::new();
        for mut task in original_tasks {
            let id = task_ids.get(s(&task, "id")).unwrap().clone();
            task["id"] = json!(id);
            task["updatedAt"] = json!(util::now());
            let nodes = task["nodes"]
                .as_array_mut()
                .ok_or("任务 nodes 必须是数组")?;
            for node in nodes {
                let p = &mut node["params"];
                if let Some(task_id) = p.get("taskId").and_then(Value::as_str) {
                    let remapped = task_ids
                        .get(task_id)
                        .ok_or("导入包未包含完整子流程")?
                        .clone();
                    p["taskId"] = json!(remapped);
                }
                if s(&p["adaptation"], "mode") == "anchor" {
                    let id = asset_ids
                        .get(s(&p["adaptation"], "assetId"))
                        .ok_or("导入包缺少图片锚点素材")?
                        .clone();
                    p["adaptation"]["assetId"] = json!(id);
                }
                if let Some(ids) = p.get_mut("assetIds").and_then(Value::as_array_mut) {
                    for asset in ids {
                        let remapped = asset_ids
                            .get(asset.as_str().ok_or("素材 ID 格式无效")?)
                            .ok_or("导入包缺少素材定义")?
                            .clone();
                        *asset = json!(remapped);
                    }
                }
            }
            tasks.insert(id, task.clone());
            imported.push(task);
        }
        for task in tasks.values() {
            let errors = validation::task_errors(task, &tasks, &assets);
            if !errors.is_empty() {
                return Err(errors.join("；"));
            }
            validation::closure(s(task, "id"), &tasks)?;
        }
        if manifest_version == 3 {
            let errors = validation::portable_errors(&root_id, &tasks, &assets);
            if !errors.is_empty() {
                return Err(format!("任务包尚未在制作端准备完整：{}", errors.join("；")));
            }
        }
        let _guard = core.lock_folder("")?;
        let mut batch: Vec<_> = folders.into_iter().map(crate::assets::folder_document).collect();
        for (id, asset) in &assets {
            fs::rename(stage.join(format!("{id}.png")), s(asset, "path"))
                .map_err(|e| e.to_string())?;
            batch.push(("asset", id.clone(), asset.clone()));
        }
        for (id, task) in tasks {
            batch.push(("task", id, task));
        }
        core.store.put_batch(&batch)?;
        Ok((imported, imported_assets, verified, pending))
    })();
    let _ = fs::remove_dir_all(stage);
    let (tasks, assets, verified, pending) = result?;
    Ok(json!({
        "tasks": tasks,
        "assets": assets,
        "verifiedAssetCount": verified,
        "pendingAssetCount": pending,
        "manifestVersion": manifest_version,
        "rootTaskId": root_id,
    }))
}
