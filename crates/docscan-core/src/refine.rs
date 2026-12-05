//! 高解像度画像上での四隅の精密化。
//!
//! 縮小画像で求めた四隅は元画像では数画素ずれるため、各辺に垂直な方向に明るさの断面を取り、
//! 最も急な段差 (極性が辺全体で揃うもの) を探して直線を当てはめ直す。

use crate::RgbaView;
use crate::geom::{Line, Point, Quad};

/// `q` の各辺を ±`radius` 画素の範囲で探索して精密化する。
/// 辺がはっきりしない場合はその辺を元のまま残す。
pub fn refine_quad(img: &RgbaView, q: &Quad, radius: f64) -> Quad {
    let r = radius.max(3.0).round() as i32;
    let mut lines = [Line::through(q.0[0], q.0[1]); 4];
    for (i, line) in lines.iter_mut().enumerate() {
        let (a, b) = q.side(i);
        *line = refine_side(img, a, b, r).unwrap_or_else(|| Line::through(a, b));
    }
    let mut out = q.0;
    for (i, o) in out.iter_mut().enumerate() {
        if let Some(p) = lines[(i + 3) % 4].intersect(&lines[i])
            && p.dist(q.0[i]) <= 3.0 * r as f64
        {
            *o = p;
        }
    }
    Quad(out).clamped(img.width as f64, img.height as f64)
}

fn refine_side(img: &RgbaView, a: Point, b: Point, r: i32) -> Option<Line> {
    let len = a.dist(b);
    if len < 20.0 {
        return None;
    }
    let d = (b - a).normalized();
    let n = Point::new(-d.y, d.x);
    let samples = 48;
    let size = (2 * r + 3) as usize;
    let mut prof = vec![0f32; size];
    // (位置, 強さ) を極性ごとに集める
    let mut cand: [Vec<(Point, f64)>; 2] = [Vec::new(), Vec::new()];
    let mut energy = [0f64; 2];
    for s in 0..samples {
        let t = 0.1 + 0.8 * (s as f64 + 0.5) / samples as f64;
        let base = a.lerp(b, t);
        for (k, v) in prof.iter_mut().enumerate() {
            let off = k as f64 - (r + 1) as f64;
            let p = base + n * off;
            // 辺方向に 3 点平均してノイズを抑える
            *v = (img.luma(p.x - d.x * 1.5, p.y - d.y * 1.5)
                + img.luma(p.x, p.y)
                + img.luma(p.x + d.x * 1.5, p.y + d.y * 1.5))
                / 3.0;
        }
        for (pol, sign) in [(0usize, 1.0f32), (1, -1.0)] {
            let mut best = (0usize, 0f32);
            for k in 1..size - 1 {
                let g = (prof[k + 1] - prof[k - 1]) * 0.5 * sign;
                if g > best.1 {
                    best = (k, g);
                }
            }
            let (k, g) = best;
            if g < 4.0 || k < 2 || k > size - 3 {
                continue;
            }
            // 放物線補間でサブピクセル位置を求める
            let gm = (prof[k] - prof[k - 2]) * 0.5 * sign;
            let gp = (prof[k + 2] - prof[k]) * 0.5 * sign;
            let den = gm - 2.0 * g + gp;
            let delta = if den.abs() > 1e-6 { (0.5 * (gm - gp) / den).clamp(-0.5, 0.5) } else { 0.0 };
            let off = k as f64 + delta as f64 - (r + 1) as f64;
            cand[pol].push((base + n * off, g as f64));
            energy[pol] += g as f64;
        }
    }
    let pts = if energy[0] >= energy[1] { &cand[0] } else { &cand[1] };
    if pts.len() < samples * 2 / 5 {
        return None;
    }
    // 外れ値を除きながら 3 回当てはめる
    let mut cur: Vec<(Point, f64)> = pts.clone();
    let mut line = Line::fit(&cur)?;
    for _ in 0..3 {
        let mut res: Vec<f64> = cur.iter().map(|(p, _)| line.signed_dist(*p).abs()).collect();
        res.sort_by(f64::total_cmp);
        let tol = (res[res.len() / 2] * 2.5).max(1.0);
        let kept: Vec<_> = cur.iter().copied().filter(|(p, _)| line.signed_dist(*p).abs() <= tol).collect();
        if kept.len() < samples / 3 {
            return None;
        }
        cur = kept;
        line = Line::fit(&cur)?;
    }
    // 元の辺から大きく傾いた結果は採用しない
    (line.n.dot(n).abs() > 0.995).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::tests::synth_scene;

    #[test]
    fn refines_rough_quad() {
        let (w, h) = (1600u32, 1200u32);
        let truth = Quad([
            Point::new(300.0, 200.0),
            Point::new(1250.0, 260.0),
            Point::new(1320.0, 1050.0),
            Point::new(220.0, 990.0),
        ]);
        let data = synth_scene(w, h, &truth, [235, 235, 228], [70, 50, 40], 3);
        let img = RgbaView::new(w, h, &data).unwrap();
        let rough = Quad([
            truth.0[0] + Point::new(6.0, -5.0),
            truth.0[1] + Point::new(-4.0, 7.0),
            truth.0[2] + Point::new(5.0, 6.0),
            truth.0[3] + Point::new(-7.0, -3.0),
        ]);
        let r = refine_quad(&img, &rough, 16.0);
        let err = r.max_corner_dist(&truth);
        assert!(err < 2.0, "error {err}: {r:?}");
    }
}
