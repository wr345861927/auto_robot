//! Coordinate transforms are applied only to authoring coordinates, never detector output.
use crate::util::{n, s, Result};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug)]
pub struct Transform {
    pub sx: f64,
    pub sy: f64,
    pub tx: f64,
    pub ty: f64,
}
impl Transform {
    pub fn point(&self, x: f64, y: f64) -> (f64, f64) {
        (x * self.sx + self.tx, y * self.sy + self.ty)
    }
    pub fn rect(&self, r: &Value) -> Value {
        let (x, y) = self.point(n(r, "x", f64::NAN), n(r, "y", f64::NAN));
        json!({"x":x,"y":y,"width":n(r,"width",0.0)*self.sx,"height":n(r,"height",0.0)*self.sy})
    }
    pub fn json(&self) -> Value {
        json!({"scaleX":self.sx,"scaleY":self.sy,"offsetX":self.tx,"offsetY":self.ty})
    }
}
pub fn full(width: f64, height: f64) -> Value {
    json!({"x":0,"y":0,"width":width,"height":height})
}
pub fn rect_valid(r: &Value, width: f64, height: f64) -> bool {
    let values: Vec<_> = ["x", "y", "width", "height"]
        .iter()
        .map(|key| n(r, key, f64::NAN))
        .collect();
    values.iter().all(|v| v.is_finite())
        && values[0] >= 0.0
        && values[1] >= 0.0
        && values[2] > 0.0
        && values[3] > 0.0
        && values[0] + values[2] <= width
        && values[1] + values[3] <= height
}
pub fn transform(
    frame: &Value,
    params: &Value,
    viewport: &Value,
    anchor: Option<&Value>,
) -> Result<Transform> {
    let fw = n(frame, "width", 0.0);
    let fh = n(frame, "height", 0.0);
    let rw = n(params, "calibrationWidth", fw);
    let rh = n(params, "calibrationHeight", fh);
    if rw <= 0.0 || rh <= 0.0 || fw <= 0.0 || fh <= 0.0 {
        return Err("坐标适配缺少有效参考尺寸".into());
    }
    if (rw > rh) != (fw > fh) {
        return Err("屏幕方向与任务参考方向不同，请恢复方向后运行".into());
    }
    let reference = if s(params, "viewportMode") == "blackBars" {
        params
            .get("calibrationViewport")
            .filter(|r| r.is_object())
            .cloned()
            .ok_or("黑边适配缺少制作设备显示区域，请重新记录屏幕")?
    } else {
        full(rw, rh)
    };
    if !rect_valid(&reference, rw, rh) || !rect_valid(viewport, fw, fh) {
        return Err("游戏显示区域无效，请检查任务屏幕设置".into());
    }
    let a = &params["adaptation"];
    let mode = s(a, "mode");
    if mode == "anchor" {
        let reference = &a["referenceRect"];
        if !rect_valid(reference, rw, rh)
            || n(a, "referenceWidth", 0.0) != rw
            || n(a, "referenceHeight", 0.0) != rh
        {
            return Err("图片锚点参考区域与任务校准不一致，请在制作设备重新记录锚点".into());
        }
        let found = anchor.ok_or("当前页面未找到可信图片锚点，没有发送操作")?;
        if !rect_valid(found, fw, fh) {
            return Err("图片锚点定位框无效".into());
        }
        let sx = n(found, "width", 0.0) / n(reference, "width", 1.0);
        let sy = n(found, "height", 0.0) / n(reference, "height", 1.0);
        return Ok(Transform {
            sx,
            sy,
            tx: n(found, "x", 0.0) - n(reference, "x", 0.0) * sx,
            ty: n(found, "y", 0.0) - n(reference, "y", 0.0) * sy,
        });
    }
    let sx = n(viewport, "width", 0.0) / n(&reference, "width", 1.0);
    let sy = if mode.is_empty() || mode == "stretch" {
        n(viewport, "height", 0.0) / n(&reference, "height", 1.0)
    } else {
        sx
    };
    let align = match mode {
        "" | "stretch" | "top" => 0.0,
        "center" => 0.5,
        "bottom" => 1.0,
        _ => return Err("未知坐标适配方式".into()),
    };
    Ok(Transform {
        sx,
        sy,
        tx: n(viewport, "x", 0.0) - n(&reference, "x", 0.0) * sx,
        ty: n(viewport, "y", 0.0) - n(&reference, "y", 0.0) * sy
            + (n(viewport, "height", 0.0) - n(&reference, "height", 0.0) * sy) * align,
    })
}
/// Preserve all explicit centres before adding bounded neighbouring scales.
pub fn scales(base: &[f64], short: f64, long: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let mut add = |v: f64| {
        if v.is_finite()
            && (0.1..=5.0).contains(&v)
            && !out.iter().any(|x: &f64| (x - v).abs() < 0.002)
        {
            out.push(v);
        }
    };
    for &b in base {
        add(b * short);
        add(b * long);
        add(b);
    }
    for &b in base {
        for ratio in [short, long] {
            for offset in [0.9, 0.95, 0.97, 1.03, 1.05, 1.1] {
                add(b * ratio * offset);
            }
        }
    }
    out.truncate(256);
    out
}
