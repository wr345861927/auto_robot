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
    let rx = n(viewport, "width", 0.0) / n(&reference, "width", 1.0);
    let ry = n(viewport, "height", 0.0) / n(&reference, "height", 1.0);
    let (sx, sy, align_x, align_y) = match mode {
        "" | "stretch" => (rx, ry, 0.0, 0.0),
        "top" => (rx, rx, 0.0, 0.0),
        "center" => (rx, rx, 0.0, 0.5),
        "bottom" => (rx, rx, 0.0, 1.0),
        "layout" => {
            let scale = match s(a, "scaleBy") {
                "width" => rx,
                "height" => ry,
                _ => return Err("等比布局需要选择按宽度或高度缩放".into()),
            };
            let align_x = match s(a, "alignX") {
                "left" => 0.0,
                "center" => 0.5,
                "right" => 1.0,
                _ => return Err("等比布局的水平对齐方式无效".into()),
            };
            let align_y = match s(a, "alignY") {
                "top" => 0.0,
                "center" => 0.5,
                "bottom" => 1.0,
                _ => return Err("等比布局的垂直对齐方式无效".into()),
            };
            (scale, scale, align_x, align_y)
        }
        _ => return Err("未知坐标适配方式".into()),
    };
    Ok(Transform {
        sx,
        sy,
        tx: n(viewport, "x", 0.0) - n(&reference, "x", 0.0) * sx
            + (n(viewport, "width", 0.0) - n(&reference, "width", 0.0) * sx) * align_x,
        ty: n(viewport, "y", 0.0) - n(&reference, "y", 0.0) * sy
            + (n(viewport, "height", 0.0) - n(&reference, "height", 0.0) * sy) * align_y,
    })
}
/// Keep exact author/geometry centres, then cover uniform-scale gaps without a 2-D grid.
pub fn scales_xy(base: &[f64], rx: f64, ry: f64) -> Vec<Value> {
    // Leave ten slots for local refinement; all matching work stays within 256 sizes.
    const LIMIT: usize = 246;
    let valid = |v: f64| v.is_finite() && (0.1..=5.0).contains(&v);
    let mut pairs: Vec<(f64, f64)> = Vec::new();
    let add = |pairs: &mut Vec<(f64, f64)>, x: f64, y: f64| {
        if pairs.len() < LIMIT
            && valid(x)
            && valid(y)
            && !pairs
                .iter()
                .any(|&(px, py)| (px / x - 1.0).abs() < 0.000001 && (py / y - 1.0).abs() < 0.000001)
        {
            pairs.push((x, y));
        }
    };
    // A validated caller supplies at most 32 bases: all 128 exact centres fit.
    for &b in base {
        add(&mut pairs, b, b);
        add(&mut pairs, b * rx, b * rx);
        add(&mut pairs, b * ry, b * ry);
        add(&mut pairs, b * rx, b * ry);
    }
    if rx.is_finite()
        && ry.is_finite()
        && rx > 0.0
        && ry > 0.0
        && ((rx - 1.0).abs() > 0.000001 || (ry - 1.0).abs() > 0.000001)
    {
        let lower = (rx.min(ry) * 0.9).min(1.0);
        let upper = (rx.max(ry) * 1.1).max(1.0);
        let mut intervals: Vec<(f64, f64)> = base
            .iter()
            .filter(|&&b| valid(b))
            .filter_map(|&b| {
                let low = (b * lower).max(0.1);
                let high = (b * upper).min(5.0);
                (high > low).then(|| (low.ln(), high.ln()))
            })
            .collect();
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (low, high) in intervals {
            if let Some(previous) = merged.last_mut() {
                if low <= previous.1 {
                    previous.1 = previous.1.max(high);
                    continue;
                }
            }
            merged.push((low, high));
        }
        let length: f64 = merged.iter().map(|(low, high)| high - low).sum();
        // Aim for 2% spacing; use the whole range at lower density if the cap binds.
        let samples = ((length / 1.02_f64.ln()).ceil() as usize).min(LIMIT - pairs.len());
        if samples > 0 {
            for index in 0..samples {
                let mut distance = length * (index as f64 + 0.5) / samples as f64;
                for &(low, high) in &merged {
                    if distance <= high - low {
                        let scale = (low + distance).exp();
                        add(&mut pairs, scale, scale);
                        break;
                    }
                    distance -= high - low;
                }
            }
        }
    }
    pairs
        .into_iter()
        .map(|(x, y)| json!({"x":x,"y":y}))
        .collect()
}
