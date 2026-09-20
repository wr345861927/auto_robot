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
    let border_frame=json!({"path":border_path,"width":720,"height":1600});
    let border_params=json!({"x":540,"y":240,"calibrationWidth":1080,"calibrationHeight":2400,
        "viewportMode":"blackBars","calibrationViewport":{"x":0,"y":120,"width":1080,"height":2160},"adaptation":{"mode":"top"}});
    let border_action=core.adapt_action(&border_frame,&border_params,&border_params,"click",Some(&assets),||false)?;
    if n(&border_action,"x",0.0)!=360.0 || n(&border_action,"y",0.0)!=160.0 {return Err(format!("黑边内容区域换算失败: {border_action}"));}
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
    Ok(
        json!({"ok":true,"screens":reports,"layouts":true,"outOfBoundsRejected":true,"orientationRejected":true,
        "ambiguousAnchorRejected":true,"referenceDimensionsPreserved":true,"anchorOcr":ocr_report,"viewport":view,"anchorBundleRoundtrip":true,"viewportAction":border_action,"limitation":"Generated scenes only; no device input sent."}),
    )
}
