//! Explicit offline integration diagnostic. Exercises production vision, geometry and ZIP code.
use crate::{
    adaptation, archive,
    core::Core,
    util::{self, n, s, Result},
    validation,
};
use serde_json::{json, Value};
use std::collections::HashMap;

pub fn run(core: &Core) -> Result<Value> {
    let template = image::RgbImage::from_fn(90, 60, |x, y| {
        let color = if x < 12 || y < 8 {
            [240, 210, 50]
        } else if (x / 15 + y / 10) % 3 == 0 {
            [30, 90, 200]
        } else {
            [180, 40, 70]
        };
        image::Rgb(color)
    });
    let path = core.data.join("template.png");
    template.save(&path).map_err(|e| e.to_string())?;
    let asset = json!({"id":"anchor","name":"跨设备诊断锚点","path":path,"width":90,"height":60,
        "calibrated":true,"verifiedAt":util::now(),"referenceWidth":1080,"referenceHeight":2400});
    core.store.put("asset", "anchor", &asset)?;
    let assets = HashMap::from([("anchor".to_string(), asset)]);
    let mut reports = Vec::new();
    for (w, h, x, y) in [
        (720, 1600, 400, 800),
        (720, 1280, 400, 700),
        (1080, 1920, 600, 1100),
    ] {
        let tw = w / 12;
        let th = tw * 2 / 3;
        let scaled =
            image::imageops::resize(&template, tw, th, image::imageops::FilterType::Triangle);
        let mut scene = image::RgbImage::from_pixel(w, h, image::Rgb([42, 47, 53]));
        image::imageops::replace(&mut scene, &scaled, x, y);
        let scene_path = core.data.join(format!("scene-{w}-{h}.png"));
        scene.save(&scene_path).map_err(|e| e.to_string())?;
        let frame = json!({"width":w,"height":h,"path":scene_path});
        let result = core.inspect(
            &frame,
            "match",
            &json!({"assetIds":["anchor"],"threshold":0.8,"requireUnique":true,
            "calibrationWidth":500,"calibrationHeight":900}),
            Some(&assets),
            || false,
        )?;
        if result["found"] != true
            || (n(&result["bounds"], "x", 0.0) - x as f64).abs() > 1.0
            || (n(&result["bounds"], "y", 0.0) - y as f64).abs() > 1.0
        {
            return Err(format!("跨尺寸匹配失败: {w}x{h}: {result}"));
        }
        let bx = n(&result["bounds"], "x", 0.0);
        let by = n(&result["bounds"], "y", 0.0);
        let cx = bx + n(&result["bounds"], "width", 0.0) / 2.0;
        let cy = by + n(&result["bounds"], "height", 0.0) / 2.0;
        let located = json!({"x":cx,"y":cy});
        let prepared = core.adapt_action(
            &frame,
            &json!({"target":"match","calibrationWidth":1080,"calibrationHeight":2400}),
            &located,
            "click",
            Some(&assets),
            || false,
        )?;
        if prepared["x"] != located["x"] || prepared["y"] != located["y"] {
            return Err("识别坐标被重复缩放".into());
        }
        let p = json!({"x":235,"y":320,"calibrationWidth":1080,"calibrationHeight":2400,
            "adaptation":{"mode":"anchor","assetId":"anchor","threshold":0.8,"referenceWidth":1080,"referenceHeight":2400,
                "referenceRect":{"x":100,"y":200,"width":90,"height":60}}});
        let action = core.adapt_action(&frame, &p, &p, "click", Some(&assets), || false)?;
        let expected_x = (bx + 135.0 * n(&result["bounds"], "width", 0.0) / 90.0).round();
        let expected_y = (by + 120.0 * n(&result["bounds"], "height", 0.0) / 60.0).round();
        if n(&action, "x", 0.0) != expected_x || n(&action, "y", 0.0) != expected_y {
            return Err("锚点相对点击换算失败".into());
        }
        let mut swipe = p.clone();
        swipe["x1"] = json!(235);
        swipe["y1"] = json!(320);
        swipe["x2"] = json!(235);
        swipe["y2"] = json!(380);
        let swipe_result =
            core.adapt_action(&frame, &swipe, &swipe, "swipe", Some(&assets), || false)?;
        if n(&swipe_result, "y2", 0.0) - n(&swipe_result, "y1", 0.0)
            != n(&result["bounds"], "height", 0.0)
        {
            return Err("锚点滑动换算失败".into());
        }
        let mut roi = p.clone();
        roi["roi"] = json!({"x":100,"y":200,"width":90,"height":60});
        roi["assetIds"] = json!(["anchor"]);
        roi["threshold"] = json!(0.8);
        let roi_result = core.inspect(&frame, "match", &roi, Some(&assets), || false)?;
        if roi_result["found"] != true || (n(&roi_result["roi"], "x", 0.0) - bx).abs() > 1.0 {
            return Err(format!("锚点识别区域换算失败: {roi_result}"));
        }
        reports.push(json!({"screen":[w,h],"match":result,"click":prepared,"anchorClick":action,"anchorSwipe":swipe_result,"roi":roi_result["roi"]}));
        core.inspect(
            &frame,
            "match",
            &json!({"assetIds":["anchor"],"threshold":0.8}),
            None,
            || false,
        )?;
        let verified = core.store.get("asset", "anchor")?;
        if verified["referenceWidth"] != 1080 || verified["referenceHeight"] != 2400 {
            return Err("跨设备验证改写了素材原始尺寸".into());
        }
        // Second equal target must be rejected, never picked arbitrarily.
        image::imageops::replace(&mut scene, &scaled, 20, 30);
        scene.save(&scene_path).map_err(|e| e.to_string())?;
        let duplicate = core.inspect(
            &frame,
            "match",
            &json!({"assetIds":["anchor"],"threshold":0.8,"requireUnique":true}),
            Some(&assets),
            || false,
        )?;
        if duplicate["found"] != false || duplicate["reason"] != "ambiguous" {
            return Err(format!("重复锚点未被拒绝: {duplicate}"));
        }
        if core
            .adapt_action(&frame, &p, &p, "click", Some(&assets), || false)
            .is_ok()
        {
            return Err("歧义锚点未阻止动作".into());
        }
    }
    let frame = json!({"width":720,"height":1280});
    for (mode, expected) in [
        ("top", 800.0),
        ("center", 640.0),
        ("bottom", 480.0),
        ("stretch", 640.0),
    ] {
        let params = json!({"x":540,"y":1200,"calibrationWidth":1080,"calibrationHeight":2400,"adaptation":{"mode":mode}});
        let result =
            core.adapt_action(&frame, &params, &params, "click", Some(&assets), || false)?;
        if n(&result, "x", 0.0) != 360.0 || n(&result, "y", 0.0) != expected {
            return Err(format!("{mode} 布局换算失败: {result}"));
        }
    }
    let params = json!({"x":540,"y":20,"calibrationWidth":1080,"calibrationHeight":2400,"adaptation":{"mode":"bottom"}});
    if core
        .adapt_action(&frame, &params, &params, "click", Some(&assets), || false)
        .is_ok()
    {
        return Err("越界动作未被拒绝".into());
    }
    let source = adaptation::full(1080.0, 2400.0);
    if adaptation::transform(
        &json!({"width":1600,"height":720}),
        &json!({"calibrationWidth":1080,"calibrationHeight":2400}),
        &source,
        None,
    )
    .is_ok()
    {
        return Err("方向变化未被拒绝".into());
    }
    let mut bordered = image::RgbImage::from_pixel(720, 1600, image::Rgb([0, 0, 0]));
    image::imageops::replace(
        &mut bordered,
        &image::RgbImage::from_pixel(720, 1440, image::Rgb([40, 50, 60])),
        0,
        80,
    );
    let border_path = core.data.join("black-bars.png");
    bordered.save(&border_path).map_err(|e| e.to_string())?;
    let view = core.inspect(
        &json!({"path":border_path}),
        "viewport",
        &json!({}),
        None,
        || false,
    )?;
    if view["bounds"] != json!({"x":0,"y":80,"width":720,"height":1440}) {
        return Err(format!("黑边检测失败: {view}"));
    }
    let border_frame = json!({"path":border_path,"width":720,"height":1600});
    let border_params = json!({"x":540,"y":240,"calibrationWidth":1080,"calibrationHeight":2400,
        "viewportMode":"blackBars","calibrationViewport":{"x":0,"y":120,"width":1080,"height":2160},"adaptation":{"mode":"top"}});
    let border_action = core.adapt_action(
        &border_frame,
        &border_params,
        &border_params,
        "click",
        Some(&assets),
        || false,
    )?;
    if n(&border_action, "x", 0.0) != 360.0 || n(&border_action, "y", 0.0) != 160.0 {
        return Err(format!("黑边内容区域换算失败: {border_action}"));
    }
    let mut ocr_report = Value::Null;
    if let Some(sample) = std::env::var_os("AUTO_ROBOT_ADAPTATION_OCR_SAMPLE") {
        let text = image::open(sample).map_err(|e| e.to_string())?.to_rgb8();
        let text = image::imageops::resize(&text, 600, 160, image::imageops::FilterType::Triangle);
        let small =
            image::imageops::resize(&template, 60, 40, image::imageops::FilterType::Triangle);
        let mut scene = image::RgbImage::from_pixel(720, 1280, image::Rgb([42, 47, 53]));
        image::imageops::replace(&mut scene, &small, 40, 300);
        image::imageops::replace(&mut scene, &text, 40, 400);
        let path = core.data.join("anchor-ocr.png");
        scene.save(&path).map_err(|e| e.to_string())?;
        let frame = json!({"path":path,"width":720,"height":1280});
        let params = json!({"calibrationWidth":1080,"calibrationHeight":2400,"roi":{"x":100,"y":350,"width":900,"height":240},
            "minConfidence":0.6,"adaptation":{"mode":"anchor","assetId":"anchor","threshold":0.8,"referenceWidth":1080,"referenceHeight":2400,
            "referenceRect":{"x":100,"y":200,"width":90,"height":60}}});
        ocr_report = core.inspect(&frame, "ocr", &params, Some(&assets), || false)?;
        if ocr_report["found"] != true || !s(&ocr_report, "text").contains("2026") {
            return Err(format!("锚点 OCR 识别失败: {ocr_report}"));
        }
        // A default OCR value must not hide a missing anchor.
        image::imageops::replace(
            &mut scene,
            &image::RgbImage::from_pixel(60, 40, image::Rgb([42, 47, 53])),
            40,
            300,
        );
        scene.save(&path).map_err(|e| e.to_string())?;
        let mut missing = params.clone();
        missing["defaultValue"] = json!("0");
        if core
            .inspect(&frame, "ocr", &missing, Some(&assets), || false)
            .is_ok()
        {
            return Err("锚点缺失被 OCR 默认值掩盖".into());
        }
    }
    let task = json!({"schemaVersion":1,"id":"portable","name":"跨设备诊断包","category":"general","entryNodeId":"click","variables":{},
        "calibration":{"width":1080,"height":2400},"limits":{"maxSteps":10,"maxDurationSecs":30},"edges":[],
        "nodes":[{"id":"click","type":"click","params":{"x":235,"y":320,"adaptation":{"mode":"anchor","assetId":"anchor","threshold":0.8,
            "referenceRect":{"x":100,"y":200,"width":90,"height":60},"referenceWidth":1080,"referenceHeight":2400}}}]});
    core.store.put("task", "portable", &task)?;
    let zip = core.data.join("portable.zip");
    archive::export(core, "portable", &zip)?;
    let imported = archive::import(core, &zip)?;
    let imported_task = &imported["tasks"][0];
    let imported_asset = &imported["assets"][0];
    let ids = validation::asset_ids(&imported_task["nodes"][0]["params"]);
    if ids != vec![s(imported_asset, "id").to_string()]
        || ids[0] == "anchor"
        || imported_asset["calibrated"] != true
        || imported_task["nodes"][0]["params"]["adaptation"]["referenceRect"]
            != task["nodes"][0]["params"]["adaptation"]["referenceRect"]
    {
        return Err("锚点素材与参考区域 ZIP 往返失败".into());
    }
    let portable_scenes = portable_scenes(core, &template)?;
    let capture_policy = crate::runtime::check_capture_policy(core)?;
    let stream_policy = core.streams.check_policy_isolation()?;
    Ok(
        json!({"ok":true,"screens":reports,"layouts":true,"outOfBoundsRejected":true,"orientationRejected":true,
        "ambiguousAnchorRejected":true,"referenceDimensionsPreserved":true,"anchorOcr":ocr_report,"viewport":view,"anchorBundleRoundtrip":true,"viewportAction":border_action,"portableScenes":portable_scenes,
        "capturePolicy":capture_policy,"streamPolicyIsolation":stream_policy,"limitation":"Generated scenes only; no device input sent."}),
    )
}

/// Exercise author capture and recipient recognition with separate stores and local settings.
fn portable_scenes(core: &Core, other_template: &image::RgbImage) -> Result<Value> {
    let close_fields = |value: &Value, expected: &[(&str, f64)]| {
        expected.iter().all(|(key, expected)| {
            let actual = n(value, key, f64::NAN);
            actual.is_finite() && (actual - expected).abs() <= 0.01
        })
    };
    let author = Core::open(core.data.join("author-A"), core.resource.clone())?;
    let recipient = Core::open(core.data.join("recipient-B"), core.resource.clone())?;
    author.store.put(
        "settings",
        "app",
        &json!({"screenSource":"video","streamFps":17}),
    )?;
    recipient.store.put(
        "settings",
        "app",
        &json!({"screenSource":"screenshot","streamFps":5}),
    )?;
    let glyphs = [
        [14u8, 17, 16, 23, 17, 17, 14],
        [14u8, 17, 17, 17, 17, 17, 14],
    ];
    let template = image::RgbImage::from_fn(120, 90, |x, y| {
        let mut color = [220, 220, 220];
        if x < 3 || x >= 117 || y < 3 || y >= 87 {
            color = [25, 70, 120];
        }
        for (index, glyph) in glyphs.iter().enumerate() {
            let left = 12 + index as u32 * 48;
            if (left..left + 40).contains(&x) && (16..72).contains(&y) {
                let column = (x - left) / 8;
                let row = (y - 16) / 8;
                if glyph[row as usize] & (1 << (4 - column)) != 0 {
                    color = [20, 20, 20];
                }
            }
        }
        image::Rgb(color)
    });
    let reference_viewport = json!({"x":0,"y":240,"width":1080,"height":1920});
    let mut scene_a = image::RgbImage::from_pixel(1080, 2400, image::Rgb([0, 0, 0]));
    image::imageops::replace(
        &mut scene_a,
        &image::RgbImage::from_pixel(1080, 1920, image::Rgb([70, 70, 70])),
        0,
        240,
    );
    image::imageops::replace(&mut scene_a, &template, 400, 800);
    let path_a = author.data.join("source-A.png");
    scene_a.save(&path_a).map_err(|e| e.to_string())?;
    let frame_a = json!({"id":"source-A","path":path_a,"width":1080,"height":2400});
    author
        .frames
        .lock()
        .map_err(|e| e.to_string())?
        .insert("source-A".into(), frame_a.clone());
    let parent = author.create_asset_folder("", "制作方")?;
    let folder = author.create_asset_folder(&parent, "按钮")?;
    let asset = author.crop(
        "source-A",
        "制作方原始按钮",
        &json!({"x":400,"y":800,"width":120,"height":90}),
        "blackBars",
        &folder,
    )?;
    let author_asset_id = s(&asset, "id");
    if asset["referenceViewport"] != reference_viewport {
        return Err(format!("采集没有保存素材自己的原始内容区: {asset}"));
    }
    let verified_a = author.inspect(&frame_a, "match", &json!({"assetIds":[author_asset_id],"viewportMode":"blackBars","threshold":0.95,"requireUnique":true}), None, || false)?;
    if verified_a["found"] != true {
        return Err(format!("制作方源画面验证失败: {verified_a}"));
    }
    let task = json!({"schemaVersion":1,"id":"content-portable","name":"内容区与取屏策略诊断包","category":"general","entryNodeId":"click","variables":{},
        "viewportMode":"blackBars","calibration":{"width":1080,"height":2400,"viewport":reference_viewport},
        "limits":{"maxSteps":10,"maxDurationSecs":30},"edges":[],
        "nodes":[{"id":"click","type":"click","params":{"x":460,"y":980,"adaptation":{"mode":"anchor","assetId":author_asset_id,"threshold":0.95,
            "referenceRect":{"x":400,"y":800,"width":120,"height":90},"referenceWidth":1080,"referenceHeight":2400}}}]});
    author.store.put("task", "content-portable", &task)?;
    let archive_path = author.data.join("content-portable.zip");
    archive::export(&author, "content-portable", &archive_path)?;
    let imported = archive::import(&recipient, &archive_path)?;
    let recipient_task = &imported["tasks"][0];
    let recipient_asset = &imported["assets"][0];
    let recipient_id = s(recipient_asset, "id");
    let expected_policy = json!({"screenSource":"video","streamFps":17});
    if recipient_task["capturePolicy"] != expected_policy
        || crate::runtime::resolve_capture_policy(recipient_task, &recipient.settings())?
            != expected_policy
        || recipient.settings()["screenSource"] != "screenshot"
        || recipient_asset["referenceViewport"] != reference_viewport
        || recipient_asset["folderPath"] != folder
        || !recipient.folder_paths()?.contains(&folder)
        || !recipient.folder_paths()?.contains(&parent)
        || recipient_id == author_asset_id
        || !std::path::Path::new(s(recipient_asset, "path")).starts_with(&recipient.data)
    {
        return Err("独立接收端没有保留素材目录、来源、重映射路径或制作方取屏策略".into());
    }
    let mut assets = HashMap::from([(recipient_id.to_string(), recipient_asset.clone())]);
    let mut scene_b = image::RgbImage::from_pixel(1080, 1440, image::Rgb([0, 0, 0]));
    image::imageops::replace(
        &mut scene_b,
        &image::RgbImage::from_pixel(810, 1440, image::Rgb([70, 70, 70])),
        135,
        0,
    );
    let scaled = image::imageops::resize(&template, 90, 68, image::imageops::FilterType::Triangle);
    image::imageops::replace(&mut scene_b, &scaled, 435, 420);
    let path_b = recipient.data.join("screen-B.png");
    scene_b.save(&path_b).map_err(|e| e.to_string())?;
    let frame_b = json!({"path":path_b,"width":1080,"height":1440});
    let match_params = json!({"assetIds":[recipient_id],"viewportMode":"blackBars","threshold":0.95,"requireUnique":true,
        "calibrationWidth":1080,"calibrationHeight":2400,"calibrationViewport":reference_viewport});
    let matched = recipient.inspect(&frame_b, "match", &match_params, Some(&assets), || false)?;
    if matched["found"] != true
        || matched["matchingVersion"] != 3
        || !close_fields(
            &matched["bounds"],
            &[
                ("x", 435.0),
                ("y", 420.0),
                ("width", 90.0),
                ("height", 68.0),
            ],
        )
        || matched["viewport"] != json!({"x":135,"y":0,"width":810,"height":1440})
    {
        return Err(format!("黑边占比变化后无法直接识别导入素材: {matched}"));
    }
    let mut anchor_params = recipient_task["nodes"][0]["params"].clone();
    anchor_params["calibrationWidth"] = json!(1080);
    anchor_params["calibrationHeight"] = json!(2400);
    anchor_params["calibrationViewport"] = reference_viewport.clone();
    anchor_params["viewportMode"] = json!("blackBars");
    let action = recipient.adapt_action(
        &frame_b,
        &anchor_params,
        &anchor_params,
        "click",
        Some(&assets),
        || false,
    )?;
    if !close_fields(&action, &[("x", 480.0), ("y", 556.0)]) {
        return Err(format!("黑边占比变化后的锚点动作错误: {action}"));
    }
    let reference_roi = json!({"x":400,"y":980,"width":600,"height":160});
    let mapped_roi = recipient
        .adapt_geometry(&frame_b, &anchor_params, Some(&assets), || false)?
        .rect(&reference_roi);
    if !close_fields(
        &mapped_roi,
        &[
            ("x", 435.0),
            ("y", 556.0),
            ("width", 450.0),
            ("height", 160.0 * 68.0 / 90.0),
        ],
    ) {
        return Err(format!("黑边占比变化后的 OCR 区域错误: {mapped_roi}"));
    }
    let mut ocr = Value::Null;
    if let Some(sample) = std::env::var_os("AUTO_ROBOT_ADAPTATION_OCR_SAMPLE") {
        let text = image::open(sample).map_err(|e| e.to_string())?.to_rgb8();
        let text = image::imageops::resize(&text, 450, 121, image::imageops::FilterType::Triangle);
        image::imageops::replace(&mut scene_b, &text, 435, 556);
        scene_b.save(&path_b).map_err(|e| e.to_string())?;
        let mut params = anchor_params.clone();
        params["roi"] = reference_roi;
        params["minConfidence"] = json!(0.6);
        ocr = recipient.inspect(&frame_b, "ocr", &params, Some(&assets), || false)?;
        if ocr["found"] != true
            || !s(&ocr, "text").contains("2026")
            || !close_fields(
                &ocr["roi"],
                &[
                    ("x", 435.0),
                    ("y", 556.0),
                    ("width", 450.0),
                    ("height", 121.0),
                ],
            )
        {
            return Err(format!("独立接收端的黑边锚点 OCR 失败: {ocr}"));
        }
    }
    // Full-screen ratios 1 and .6 must also cover the actual uniform scale .75.
    let mut gap_params = match_params.clone();
    gap_params["viewportMode"] = json!("screen");
    let gap = recipient.inspect(&frame_b, "match", &gap_params, Some(&assets), || false)?;
    if gap["found"] != true || gap["bounds"] != matched["bounds"] {
        return Err(format!("宽高比例与原尺寸之间的尺度间隙未覆盖: {gap}"));
    }
    let stretched =
        image::imageops::resize(&template, 80, 48, image::imageops::FilterType::Triangle);
    let mut stretch_scene = image::RgbImage::from_pixel(720, 1280, image::Rgb([70, 70, 70]));
    image::imageops::replace(&mut stretch_scene, &stretched, 350, 500);
    let stretch_path = recipient.data.join("stretch-B.png");
    stretch_scene
        .save(&stretch_path)
        .map_err(|e| e.to_string())?;
    let stretch = recipient.inspect(
        &json!({"path":stretch_path,"width":720,"height":1280}),
        "match",
        &gap_params,
        Some(&assets),
        || false,
    )?;
    if stretch["found"] != true
        || !close_fields(
            &stretch["bounds"],
            &[
                ("x", 350.0),
                ("y", 500.0),
                ("width", 80.0),
                ("height", 48.0),
            ],
        )
        || (n(&stretch, "scaleX", 0.0) - 2.0 / 3.0).abs() > 0.001
        || (n(&stretch, "scaleY", 0.0) - 1280.0 / 2400.0).abs() > 0.001
    {
        return Err(format!("图片非等比缩放失败: {stretch}"));
    }
    // The second template belongs to a different source screen and content area.
    let other = image::imageops::resize(
        other_template,
        160,
        120,
        image::imageops::FilterType::Triangle,
    );
    let other_path = author.data.join("other-source.png");
    other.save(&other_path).map_err(|e| e.to_string())?;
    let other_asset = json!({"id":"other-source","name":"另一来源分辨率的素材","path":other_path,"width":160,"height":120,
        "calibrated":true,"verifiedAt":util::now(),"referenceWidth":1440,"referenceHeight":2560,
        "referenceViewport":{"x":0,"y":0,"width":1440,"height":2560}});
    assets.insert("other-source".into(), other_asset);
    let other_scaled =
        image::imageops::resize(&other, 90, 68, image::imageops::FilterType::Triangle);
    image::imageops::replace(&mut scene_b, &other_scaled, 700, 1000);
    scene_b.save(&path_b).map_err(|e| e.to_string())?;
    let mut other_params = match_params.clone();
    other_params["assetIds"] = json!(["other-source"]);
    let other_result =
        recipient.inspect(&frame_b, "match", &other_params, Some(&assets), || false)?;
    if other_result["found"] != true
        || !close_fields(
            &other_result["bounds"],
            &[
                ("x", 700.0),
                ("y", 1000.0),
                ("width", 90.0),
                ("height", 68.0),
            ],
        )
    {
        return Err(format!(
            "不同来源素材错误地沿用了根任务内容区: {other_result}"
        ));
    }
    other_params["assetIds"] = json!([recipient_id, "other-source"]);
    let mixed = recipient.inspect(&frame_b, "match", &other_params, Some(&assets), || false)?;
    if mixed["found"] != false || mixed["reason"] != "ambiguous" {
        return Err(format!(
            "同次匹配没有分别处理素材基准或遗漏第二个位置: {mixed}"
        ));
    }
    let mut unknown = recipient_asset.clone();
    unknown.as_object_mut().unwrap().remove("referenceViewport");
    let unknown_assets = HashMap::from([(recipient_id.to_string(), unknown)]);
    if recipient
        .inspect(
            &frame_b,
            "match",
            &match_params,
            Some(&unknown_assets),
            || false,
        )
        .is_ok()
    {
        return Err("缺少素材来源内容区时错误地借用了根任务内容区".into());
    }
    let mut horizontal = Vec::new();
    for (align_x, point_x, expected_x) in [
        ("left", 120, 100),
        ("center", 1200, 800),
        ("right", 2280, 1500),
    ] {
        let params = json!({"x":point_x,"y":120,"calibrationWidth":2400,"calibrationHeight":1080,
            "adaptation":{"mode":"layout","scaleBy":"height","alignX":align_x,"alignY":"top"}});
        let result = recipient.adapt_action(
            &json!({"width":1600,"height":900}),
            &params,
            &params,
            "click",
            Some(&assets),
            || false,
        )?;
        if !close_fields(&result, &[("x", f64::from(expected_x)), ("y", 100.0)]) {
            return Err(format!("横屏 {align_x} 对齐失败: {result}"));
        }
        horizontal.push(result);
    }
    for (align_x, expected_x) in [("left", 760.0), ("center", 1000.0), ("right", 1240.0)] {
        let params = json!({"x":760,"y":440,"calibrationWidth":1920,"calibrationHeight":1080,
            "adaptation":{"mode":"layout","scaleBy":"height","alignX":align_x,"alignY":"center"}});
        let result = recipient.adapt_action(
            &json!({"width":2400,"height":1080}),
            &params,
            &params,
            "click",
            Some(&assets),
            || false,
        )?;
        if !close_fields(&result, &[("x", expected_x), ("y", 440.0)]) {
            return Err(format!(
                "1920×1080 到 2400×1080 的横屏 {align_x} 坐标错误: {result}"
            ));
        }
        horizontal.push(result);
    }
    let stored = recipient.store.get("asset", recipient_id)?;
    if stored["referenceViewport"] != reference_viewport
        || stored["referenceWidth"] != 1080
        || stored["referenceHeight"] != 2400
    {
        return Err("接收端识别改写了素材原始基准".into());
    }
    let return_zip = recipient.data.join("returned-to-A.zip");
    archive::export(&recipient, s(recipient_task, "id"), &return_zip)?;
    let returned = archive::import(&author, &return_zip)?;
    if returned["assets"][0]["referenceViewport"] != reference_viewport
        || returned["tasks"][0]["capturePolicy"] != expected_policy
    {
        return Err("B 再导回 A 后素材内容区或制作方取屏策略漂移".into());
    }
    author.shutdown();
    recipient.shutdown();
    Ok(
        json!({"authorMatch":verified_a,"blackBars":matched,"anchorClick":action,"anchorRoi":mapped_roi,
        "anchorOcr":ocr,"scaleGap":gap,"nonUniform":stretch,"independentAsset":other_result,"mixedTargets":mixed,
        "landscapeLayouts":horizontal,"independentStores":true,"missingAssetViewportRejected":true,
        "capturePolicyPreserved":true,"returnBundlePreserved":true}),
    )
}
