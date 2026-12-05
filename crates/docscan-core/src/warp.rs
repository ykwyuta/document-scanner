//! 射影補正 (台形補正)。四隅から元の書類の縦横比を推定し、長方形の画像に変換する。

use crate::RgbaView;
use crate::geom::{Homography, Point, Quad};
use image::{Rgb, RgbImage};

/// 透視投影された長方形の縦横比 (幅 / 高さ) を推定する。
///
/// Zhang & He, "Whiteboard scanning and image enhancement" (2007) の方法で、画像中心を主点として
/// 焦点距離を求め、それを使って本来の縦横比を復元する。正面に近く焦点距離が求まらない場合は
/// 向かい合う辺の長さの平均の比を使う。
pub fn estimate_aspect(q: &Quad, img_w: u32, img_h: u32) -> f64 {
    let c = Point::new(img_w as f64 / 2.0, img_h as f64 / 2.0);
    let [tl, tr, br, bl] = q.0.map(|p| p - c);
    let h3 = |p: Point| [p.x, p.y, 1.0];
    let (m1, m2, m3, m4) = (h3(tl), h3(tr), h3(bl), h3(br));
    let cross =
        |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

    let fallback = {
        let top = tl.dist(tr);
        let bottom = bl.dist(br);
        let left = tl.dist(bl);
        let right = tr.dist(br);
        if left + right > 0.0 { (top + bottom) / (left + right) } else { 1.0 }
    };

    let m14 = cross(m1, m4);
    let den2 = dot(cross(m2, m4), m3);
    let den3 = dot(cross(m3, m4), m2);
    if den2.abs() < 1e-9 || den3.abs() < 1e-9 {
        return fallback;
    }
    let k2 = dot(m14, m3) / den2;
    let k3 = dot(m14, m2) / den3;
    let n2 = [k2 * m2[0] - m1[0], k2 * m2[1] - m1[1], k2 * m2[2] - m1[2]];
    let n3 = [k3 * m3[0] - m1[0], k3 * m3[1] - m1[1], k3 * m3[2] - m1[2]];
    let zz = n2[2] * n3[2];
    let size = img_w.max(img_h) as f64;
    // 焦点距離: 四隅から求まればそれを、求まらない (向かい合う辺が画像上で平行) 場合は
    // スマートフォンの標準的な画角 (長辺方向 約 65°) を仮定する
    let mut f2 = (0.8 * size).powi(2);
    if zz.abs() > 1e-12 {
        let est = -(n2[0] * n3[0] + n2[1] * n3[1]) / zz;
        if est > (0.3 * size).powi(2) && est < (8.0 * size).powi(2) {
            f2 = est;
        }
    }
    let a = ((n2[0] * n2[0] + n2[1] * n2[1]) / f2 + n2[2] * n2[2]).sqrt();
    let b = ((n3[0] * n3[0] + n3[1] * n3[1]) / f2 + n3[2] * n3[2]).sqrt();
    if b > 0.0 {
        let r = a / b;
        // 推定が辺の長さの比から極端に離れる場合は信用しない
        if r.is_finite() && r / fallback < 2.0 && fallback / r < 2.0 {
            return r;
        }
    }
    fallback
}

/// 出力画像の大きさ。元画像での辺の長さに合わせ (拡大しすぎない)、長辺を `max_side` 以下にする。
/// `aspect` が `None` なら推定値を使う。
pub fn output_size(q: &Quad, img_w: u32, img_h: u32, aspect: Option<f64>, max_side: u32) -> (u32, u32) {
    let ratio = aspect.unwrap_or_else(|| estimate_aspect(q, img_w, img_h)).clamp(0.05, 20.0);
    let [tl, tr, br, bl] = q.0;
    let w0 = tl.dist(tr).max(bl.dist(br));
    let h0 = tl.dist(bl).max(tr.dist(br));
    let mut oh = h0.max(w0 / ratio).max(16.0);
    let mut ow = oh * ratio;
    let long = ow.max(oh);
    if long > max_side as f64 {
        let k = max_side as f64 / long;
        ow *= k;
        oh *= k;
    }
    ((ow.round() as u32).max(1), (oh.round() as u32).max(1))
}

/// 四隅 `q` で囲まれた領域を `out_w × out_h` の長方形に射影変換する。
pub fn warp(img: &RgbaView, q: &Quad, out_w: u32, out_h: u32) -> RgbImage {
    let (ow, oh) = (out_w as f64, out_h as f64);
    let rect = Quad::from_rect(0.0, 0.0, ow, oh);
    let Some(hm) = Homography::from_points(&rect.0, &q.0) else {
        return RgbImage::from_pixel(out_w, out_h, Rgb([255, 255, 255]));
    };
    // 元画像の方が細かい場合は複数点を平均してエイリアシングを防ぐ
    let [tl, tr, br, bl] = q.0;
    let src_scale = (tl.dist(tr).max(bl.dist(br)) / ow).max(tl.dist(bl).max(tr.dist(br)) / oh);
    // (1.8 倍までの縮小は双一次補間 1 点で十分。それ以上は 2×2 / 3×3 点の平均)
    let ss = (src_scale / 1.8 + 0.5).floor().clamp(1.0, 3.0) as usize;
    let h = hm.0;
    let mut out = RgbImage::new(out_w, out_h);
    let row_len = out_w as usize * 3;
    let (iw, ih) = (img.width as i64, img.height as i64);
    let stride = img.width as usize * 4;
    let d = img.data;
    for (y, row) in out.chunks_exact_mut(row_len).enumerate() {
        for x in 0..out_w as usize {
            let mut acc = [0u32; 3];
            for j in 0..ss {
                let v = y as f64 + (j as f64 + 0.5) / ss as f64;
                for i in 0..ss {
                    let u = x as f64 + (i as f64 + 0.5) / ss as f64;
                    let inv = 1.0 / (h[6] * u + h[7] * v + h[8]);
                    // 画素中心を基準にした元画像の座標
                    let fx = (h[0] * u + h[1] * v + h[2]) * inv - 0.5;
                    let fy = (h[3] * u + h[4] * v + h[5]) * inv - 0.5;
                    let (x0, y0) = (fx.floor(), fy.floor());
                    // 小数部を 8 bit 固定小数点の重みにする
                    let ax = ((fx - x0) * 256.0) as u32;
                    let ay = ((fy - y0) * 256.0) as u32;
                    let (x0, y0) = (x0 as i64, y0 as i64);
                    let (cx0, cx1) = (x0.clamp(0, iw - 1) as usize, (x0 + 1).clamp(0, iw - 1) as usize);
                    let (cy0, cy1) = (y0.clamp(0, ih - 1) as usize, (y0 + 1).clamp(0, ih - 1) as usize);
                    let (r0, r1) = (cy0 * stride, cy1 * stride);
                    let (p00, p01, p10, p11) = (r0 + cx0 * 4, r0 + cx1 * 4, r1 + cx0 * 4, r1 + cx1 * 4);
                    for c in 0..3 {
                        let top = d[p00 + c] as u32 * (256 - ax) + d[p01 + c] as u32 * ax;
                        let bot = d[p10 + c] as u32 * (256 - ax) + d[p11 + c] as u32 * ax;
                        acc[c] += top * (256 - ay) + bot * ay;
                    }
                }
            }
            let n = (ss * ss) as u32 * 65536;
            let k = x * 3;
            for c in 0..3 {
                row[k + c] = ((acc[c] + n / 2) / n).min(255) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    /// ピンホールカメラで 3D の長方形 (幅 w, 高さ h) を傾けて撮影したときの四隅。
    fn project(w: f64, h: f64, f: f64, rx: f64, ry: f64, dist: f64, cx: f64, cy: f64) -> Quad {
        let pts = [(-w / 2.0, -h / 2.0), (w / 2.0, -h / 2.0), (w / 2.0, h / 2.0), (-w / 2.0, h / 2.0)];
        Quad(pts.map(|(x, y)| {
            // y 軸まわり → x 軸まわりに回転
            let (x1, z1) = (x * ry.cos(), -x * ry.sin());
            let (y2, z2) = (y * rx.cos() - z1 * rx.sin(), y * rx.sin() + z1 * rx.cos());
            let z = z2 + dist;
            Point::new(cx + f * (x1 + 40.0) / z, cy + f * (y2 - 30.0) / z)
        }))
    }

    #[test]
    fn aspect_of_tilted_a4() {
        let (iw, ih) = (1920u32, 1080u32);
        for (rx, ry) in [(0.5, 0.0), (0.0, 0.45), (0.35, -0.3), (-0.4, 0.2), (0.6, 0.05)] {
            let q = project(210.0, 297.0, 1550.0, rx, ry, 600.0, iw as f64 / 2.0, ih as f64 / 2.0);
            let r = estimate_aspect(&q, iw, ih);
            assert!((r - 210.0 / 297.0).abs() < 0.02, "rx={rx} ry={ry}: {r}");
        }
        // 正面 (焦点距離が求まらない) は辺の比
        let q = Quad::from_rect(100.0, 100.0, 400.0, 300.0);
        assert!((estimate_aspect(&q, 800, 600) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn warp_recovers_pattern() {
        // 4 象限が別の色の長方形を射影して描き、補正後に各象限の色が戻ることを確認
        let (w, h) = (640u32, 480u32);
        let q =
            Quad([Point::new(100.0, 60.0), Point::new(540.0, 90.0), Point::new(600.0, 420.0), Point::new(60.0, 400.0)]);
        let hm = Homography::from_points(&q.0, &Quad::from_rect(0.0, 0.0, 1.0, 1.0).0).unwrap();
        let mut data = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let u = hm.apply(Point::new(x as f64 + 0.5, y as f64 + 0.5));
                let c = if !(0.0..1.0).contains(&u.x) || !(0.0..1.0).contains(&u.y) {
                    [0, 0, 0]
                } else {
                    match (u.x < 0.5, u.y < 0.5) {
                        (true, true) => [255, 0, 0],
                        (false, true) => [0, 255, 0],
                        (false, false) => [0, 0, 255],
                        (true, false) => [255, 255, 0],
                    }
                };
                let i = ((y * w + x) * 4) as usize;
                data[i..i + 3].copy_from_slice(&c);
                data[i + 3] = 255;
            }
        }
        let img = RgbaView::new(w, h, &data).unwrap();
        let out = warp(&img, &q, 200, 160);
        assert_eq!(out.get_pixel(50, 40).0, [255, 0, 0]);
        assert_eq!(out.get_pixel(150, 40).0, [0, 255, 0]);
        assert_eq!(out.get_pixel(150, 120).0, [0, 0, 255]);
        assert_eq!(out.get_pixel(50, 120).0, [255, 255, 0]);
        // 端の画素も背景 (黒) が混ざらない
        assert!(out.get_pixel(1, 1).0[0] > 200);
        assert!(out.get_pixel(198, 158).0[2] > 200);
    }

    #[test]
    fn output_size_caps() {
        let q = Quad::from_rect(0.0, 0.0, 3000.0, 4000.0);
        assert_eq!(output_size(&q, 3000, 4000, None, 2000), (1500, 2000));
        assert_eq!(output_size(&q, 3000, 4000, Some(1.0), 5000), (4000, 4000));
    }
}
#[cfg(test)]
mod bench {
    use super::*;
    #[test]
    #[ignore]
    fn bench_warp() {
        let (w, h) = (4000u32, 3000u32);
        let data = vec![128u8; (w * h * 4) as usize];
        let img = RgbaView::new(w, h, &data).unwrap();
        let q = Quad([
            Point::new(500.0, 600.0),
            Point::new(3600.0, 350.0),
            Point::new(3700.0, 2500.0),
            Point::new(350.0, 2700.0),
        ]);
        let t = std::time::Instant::now();
        let out = warp(&img, &q, 2000, 1500);
        println!("warp {:?} {:?}", t.elapsed(), out.dimensions());
    }
}
