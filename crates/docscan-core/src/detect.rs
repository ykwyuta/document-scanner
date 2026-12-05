//! 書類の四隅の自動検出。
//!
//! 1. 縮小 (長辺 ~400px) → ガウスぼかし
//! 2. RGB 各チャンネルの Sobel 勾配のうち最大のものを採用 (白い紙と白っぽい机のように
//!    明るさが近くても色の違いで輪郭を拾える)
//! 3. 非極大抑制 + ヒステリシスしきい値 (Canny) でエッジを細線化
//! 4. 勾配方向つきの Hough 変換で直線候補を抽出
//! 5. 「ほぼ向かい合う 2 本 × 2 組」の組み合わせから凸四角形を作り、
//!    各辺に沿ったエッジの連続性 (勾配の向き・極性が辺と揃っているか) と面積で採点
//! 6. 最良の四角形を、辺の近くのエッジ画素への直線当てはめでサブピクセル精度に補正

use crate::RgbaView;
use crate::geom::{Line, Point, Quad};
use std::f64::consts::PI;

/// 検出結果。`found == false` のときの `quad` は画像の少し内側の長方形 (手動調整の初期値)。
#[derive(Clone, Copy, Debug)]
pub struct Detection {
    pub quad: Quad,
    pub score: f64,
    pub found: bool,
}

#[derive(Clone, Debug)]
pub struct Detector {
    /// 解析に使う縮小画像の長辺 (px)
    pub work_size: u32,
    /// 書類とみなす最小面積 (画像面積に対する割合)
    pub min_area: f64,
    /// これ以上のスコアで「検出できた」とする
    pub min_score: f64,
}

impl Default for Detector {
    fn default() -> Self {
        Self { work_size: 400, min_area: 0.08, min_score: 0.12 }
    }
}

/// 既定の設定で四隅を検出する。
pub fn detect(img: &RgbaView) -> Detection {
    Detector::default().detect(img)
}

const N_THETA: usize = 180;
const MAX_LINES: usize = 28;

/// 縮小した RGB 画像 (チャンネルごとの f32 平面)。
struct Planes {
    w: usize,
    h: usize,
    c: [Vec<f32>; 3],
}

/// エッジ解析結果。
struct Edges {
    w: usize,
    h: usize,
    /// 単位勾配ベクトル (エッジ画素のみ有効)
    gx: Vec<f32>,
    gy: Vec<f32>,
    edge: Vec<bool>,
}

#[derive(Clone, Copy, Debug)]
struct HLine {
    theta: f64,
    rho: f64,
    line: Line,
}

impl Detector {
    pub fn detect(&self, img: &RgbaView) -> Detection {
        let (planes, sx, sy) = downscale(img, self.work_size.max(64));
        let fallback = Detection { quad: Quad::default_for(img.width, img.height, 0.1), score: 0.0, found: false };
        let Some((q, score)) = self.detect_planes(&planes) else { return fallback };
        // 縮小画像の座標 → 元画像の座標
        let quad = Quad(q.0.map(|p| Point::new(p.x * sx, p.y * sy))).clamped(img.width as f64, img.height as f64);
        Detection { quad, score, found: score >= self.min_score }
    }

    fn detect_planes(&self, planes: &Planes) -> Option<(Quad, f64)> {
        let edges = edge_map(planes);
        let lines = hough_lines(&edges);
        if lines.len() < 4 {
            return None;
        }
        let (w, h) = (edges.w as f64, edges.h as f64);
        let img_area = w * h;
        let margin = 0.04 * w.max(h);

        let angle_diff = |a: f64, b: f64| {
            let d = (a - b).rem_euclid(PI);
            d.min(PI - d)
        };
        // 向かい合う辺の組 (角度差 45° 以内)
        let mut pairs = Vec::new();
        for i in 0..lines.len() {
            for j in i + 1..lines.len() {
                if angle_diff(lines[i].theta, lines[j].theta) <= 45f64.to_radians() {
                    pairs.push((i, j));
                }
            }
        }

        let mut cands: Vec<(Quad, f64, f64)> = Vec::new();
        for (pi, &(a, b)) in pairs.iter().enumerate() {
            for &(c, d) in &pairs[pi + 1..] {
                if [c, d].contains(&a) || [c, d].contains(&b) {
                    continue;
                }
                // 隣り合う辺どうしは 30° 以上ずれていること
                let ok = [a, b]
                    .iter()
                    .all(|&x| [c, d].iter().all(|&y| angle_diff(lines[x].theta, lines[y].theta) >= 30f64.to_radians()));
                if !ok {
                    continue;
                }
                let (la, lb, lc, ld) = (&lines[a].line, &lines[b].line, &lines[c].line, &lines[d].line);
                let pts = [la.intersect(lc), la.intersect(ld), lb.intersect(lc), lb.intersect(ld)];
                let [Some(p0), Some(p1), Some(p2), Some(p3)] = pts else { continue };
                let pts = [p0, p1, p2, p3];
                if pts.iter().any(|p| p.x < -margin || p.y < -margin || p.x > w + margin || p.y > h + margin) {
                    continue;
                }
                let q = Quad::ordered(pts);
                if !q.is_convex() {
                    continue;
                }
                let area = q.area() / img_area;
                if area < self.min_area {
                    continue;
                }
                if let Some(s) = score_quad(&edges, &q, area) {
                    cands.push((q, s, area));
                }
            }
        }
        // 書類の内側にある文字の行や枠線も四角形を作るので、十分なスコアのうち最も外側 (面積最大) を選ぶ
        let top = cands.iter().map(|c| c.1).fold(0.0, f64::max);
        let (q, s, _) = cands.into_iter().filter(|c| c.1 >= top * 0.5).max_by(|a, b| a.2.total_cmp(&b.2))?;
        Some((refine_on_edges(&edges, &q), s))
    }
}

/// 長辺が `target` 程度になるよう平均縮小する。戻り値の (sx, sy) は 縮小座標 → 元座標 の倍率。
fn downscale(img: &RgbaView, target: u32) -> (Planes, f64, f64) {
    let (sw, sh) = (img.width as usize, img.height as usize);
    let s = (sw.max(sh) as f64 / target as f64).max(1.0);
    let w = ((sw as f64 / s).round() as usize).max(8);
    let h = ((sh as f64 / s).round() as usize).max(8);
    let sx = sw as f64 / w as f64;
    let sy = sh as f64 / h as f64;
    let nx = (sx.ceil() as usize).clamp(1, 4);
    let ny = (sy.ceil() as usize).clamp(1, 4);
    let mut c = [vec![0f32; w * h], vec![0f32; w * h], vec![0f32; w * h]];
    let inv = 1.0 / (nx * ny) as f32;
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 3];
            for j in 0..ny {
                let yy = (((y as f64) + (j as f64 + 0.5) / ny as f64) * sy) as usize;
                let row = yy.min(sh - 1) * sw;
                for i in 0..nx {
                    let xx = (((x as f64) + (i as f64 + 0.5) / nx as f64) * sx) as usize;
                    let k = (row + xx.min(sw - 1)) * 4;
                    acc[0] += img.data[k] as u32;
                    acc[1] += img.data[k + 1] as u32;
                    acc[2] += img.data[k + 2] as u32;
                }
            }
            for ch in 0..3 {
                c[ch][y * w + x] = acc[ch] as f32 * inv;
            }
        }
    }
    (Planes { w, h, c }, sx, sy)
}

/// 5 タップの分離型ガウスぼかし (σ ≈ 1)。
fn blur(src: &[f32], w: usize, h: usize) -> Vec<f32> {
    const K: [f32; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
    let mut tmp = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (k, kv) in K.iter().enumerate() {
                let xx = (x as isize + k as isize - 2).clamp(0, w as isize - 1) as usize;
                s += src[y * w + xx] * kv;
            }
            tmp[y * w + x] = s;
        }
    }
    let mut out = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (k, kv) in K.iter().enumerate() {
                let yy = (y as isize + k as isize - 2).clamp(0, h as isize - 1) as usize;
                s += tmp[yy * w + x] * kv;
            }
            out[y * w + x] = s;
        }
    }
    out
}

fn edge_map(p: &Planes) -> Edges {
    let (w, h) = (p.w, p.h);
    let bl: Vec<Vec<f32>> = p.c.iter().map(|c| blur(c, w, h)).collect();
    let mut gx = vec![0f32; w * h];
    let mut gy = vec![0f32; w * h];
    let mut mag = vec![0f32; w * h];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let (mut bx, mut by, mut bm) = (0f32, 0f32, -1f32);
            for c in &bl {
                let a = |dx: isize, dy: isize| c[(i as isize + dy * w as isize + dx) as usize];
                let sxv = (a(1, -1) + 2.0 * a(1, 0) + a(1, 1)) - (a(-1, -1) + 2.0 * a(-1, 0) + a(-1, 1));
                let syv = (a(-1, 1) + 2.0 * a(0, 1) + a(1, 1)) - (a(-1, -1) + 2.0 * a(0, -1) + a(1, -1));
                let m = sxv * sxv + syv * syv;
                if m > bm {
                    (bx, by, bm) = (sxv, syv, m);
                }
            }
            gx[i] = bx;
            gy[i] = by;
            mag[i] = bm.sqrt();
        }
    }

    // 非極大抑制
    let mut thin = vec![0f32; w * h];
    let mut strengths = 0usize;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let m = mag[i];
            if m < 4.0 {
                continue;
            }
            let (ax, ay) = (gx[i].abs(), gy[i].abs());
            let (o1, o2): (isize, isize) = if ax > 2.414 * ay {
                (1, -1)
            } else if ay > 2.414 * ax {
                (w as isize, -(w as isize))
            } else if gx[i] * gy[i] > 0.0 {
                (w as isize + 1, -(w as isize) - 1)
            } else {
                (w as isize - 1, -(w as isize) + 1)
            };
            let n1 = mag[(i as isize + o1) as usize];
            let n2 = mag[(i as isize + o2) as usize];
            if m >= n1 && m > n2 {
                thin[i] = m;
                strengths += 1;
            }
        }
    }

    // ヒステリシスしきい値 (上位の強いエッジを核に、つながった弱いエッジも採用)
    // しきい値は文字などの強いエッジではなく、平坦部のノイズの大きさ (勾配の中央値) を基準にする。
    // こうしないと文字の多いページで、背景との差が小さい紙の輪郭が落ちてしまう
    let mut edge = vec![false; w * h];
    if strengths > 0 {
        let mut all: Vec<f32> = mag.iter().copied().filter(|&m| m > 0.0).collect();
        let mid = all.len() / 2;
        let noise = if all.is_empty() { 0.0 } else { *all.select_nth_unstable_by(mid, f32::total_cmp).1 };
        let high = (noise * 6.0).clamp(30.0, 120.0);
        let low = (high * 0.5).max(15.0);
        let mut stack = Vec::new();
        for i in 0..w * h {
            if thin[i] >= high && !edge[i] {
                edge[i] = true;
                stack.push(i);
                while let Some(j) = stack.pop() {
                    let (x, y) = (j % w, j / w);
                    for dy in -1isize..=1 {
                        for dx in -1isize..=1 {
                            let (nx, ny) = (x as isize + dx, y as isize + dy);
                            if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                                continue;
                            }
                            let k = ny as usize * w + nx as usize;
                            if !edge[k] && thin[k] >= low {
                                edge[k] = true;
                                stack.push(k);
                            }
                        }
                    }
                }
            }
        }
    }
    for i in 0..w * h {
        if edge[i] {
            let m = mag[i].max(1e-6);
            gx[i] /= m;
            gy[i] /= m;
        }
    }
    Edges { w, h, gx, gy, edge }
}

/// 勾配方向を使った Hough 変換で直線を抽出する (票の多い順)。
fn hough_lines(e: &Edges) -> Vec<HLine> {
    let (w, h) = (e.w, e.h);
    let diag = ((w * w + h * h) as f64).sqrt().ceil() as usize;
    let n_rho = 2 * diag + 1;
    let mut acc = vec![0u32; N_THETA * n_rho];
    let trig: Vec<(f64, f64)> =
        (0..N_THETA).map(|t| t as f64 * PI / N_THETA as f64).map(|a| (a.cos(), a.sin())).collect();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !e.edge[i] {
                continue;
            }
            let ang = (e.gy[i] as f64).atan2(e.gx[i] as f64).rem_euclid(PI);
            let tb = (ang / PI * N_THETA as f64).round() as isize;
            for dt in -2..=2 {
                let t = (tb + dt).rem_euclid(N_THETA as isize) as usize;
                let (c, s) = trig[t];
                let rho = x as f64 * c + y as f64 * s;
                let r = (rho.round() as isize + diag as isize) as usize;
                acc[t * n_rho + r] += 1;
            }
        }
    }

    let min_votes = ((w.min(h) as f64) * 0.12).max(10.0) as u32;
    let mut peaks = Vec::new();
    for t in 0..N_THETA {
        for r in 1..n_rho - 1 {
            let v = acc[t * n_rho + r];
            if v < min_votes {
                continue;
            }
            let mut is_max = true;
            'n: for dt in -2isize..=2 {
                let tt = t as isize + dt;
                if tt < 0 || tt >= N_THETA as isize {
                    continue;
                }
                for dr in -2isize..=2 {
                    let rr = r as isize + dr;
                    if (dt, dr) == (0, 0) || rr < 0 || rr >= n_rho as isize {
                        continue;
                    }
                    let o = acc[tt as usize * n_rho + rr as usize];
                    if o > v || (o == v && (dt, dr) < (0, 0)) {
                        is_max = false;
                        break 'n;
                    }
                }
            }
            if is_max {
                peaks.push((v, t, r));
            }
        }
    }
    peaks.sort_by_key(|p| std::cmp::Reverse(p.0));

    let mut out: Vec<HLine> = Vec::new();
    for (_, t, r) in peaks {
        let theta = t as f64 * PI / N_THETA as f64;
        let rho = r as f64 - diag as f64;
        // 近い直線 (θ ±6°, ρ ±10px) は同一とみなす。θ が 0/180° をまたぐ場合は ρ の符号が反転する
        let dup = out.iter().any(|o| {
            let dt = (o.theta - theta).abs();
            (dt < 6f64.to_radians() && (o.rho - rho).abs() < 10.0)
                || (PI - dt < 6f64.to_radians() && (o.rho + rho).abs() < 10.0)
        });
        if dup {
            continue;
        }
        out.push(HLine { theta, rho, line: Line::from_polar(theta, rho) });
        if out.len() >= MAX_LINES {
            break;
        }
    }
    out
}

/// 辺 `a→b` に沿ったエッジの支持率 (0〜1)。勾配の極性が揃っている側だけを数える。
fn side_support(e: &Edges, a: Point, b: Point) -> f64 {
    let len = a.dist(b);
    let n = ((len / 2.0) as usize).clamp(16, 80);
    let d = (b - a).normalized();
    let nrm = Point::new(-d.y, d.x);
    let (mut pos, mut neg) = (0usize, 0usize);
    for k in 0..n {
        let t = 0.03 + 0.94 * (k as f64 + 0.5) / n as f64;
        let p = a.lerp(b, t);
        let (mut hp, mut hn) = (false, false);
        for off in [-1.0, 0.0, 1.0] {
            let q = p + nrm * off;
            let (x, y) = (q.x.round(), q.y.round());
            if x < 0.0 || y < 0.0 || x >= e.w as f64 || y >= e.h as f64 {
                continue;
            }
            let i = y as usize * e.w + x as usize;
            if !e.edge[i] {
                continue;
            }
            let c = e.gx[i] as f64 * nrm.x + e.gy[i] as f64 * nrm.y;
            hp |= c >= 0.9;
            hn |= c <= -0.9;
        }
        pos += hp as usize;
        neg += hn as usize;
    }
    pos.max(neg) as f64 / n as f64
}

fn score_quad(e: &Edges, q: &Quad, area_frac: f64) -> Option<f64> {
    let mut weighted = 0.0;
    let mut min_s: f64 = 1.0;
    for i in 0..4 {
        let (a, b) = q.side(i);
        let s = side_support(e, a, b);
        if s < 0.3 {
            return None;
        }
        weighted += s * a.dist(b);
        min_s = min_s.min(s);
    }
    let ws = weighted / q.perimeter();
    Some(ws * ws * min_s.sqrt() * area_frac.powf(0.3))
}

/// 各辺の近くにある (極性の揃った) エッジ画素に直線を当てはめ直し、角を交点として求め直す。
fn refine_on_edges(e: &Edges, q: &Quad) -> Quad {
    let mut lines = [Line::through(q.0[0], q.0[1]); 4];
    for (i, line) in lines.iter_mut().enumerate() {
        let (a, b) = q.side(i);
        let base = Line::through(a, b);
        *line = base;
        let d = (b - a).normalized();
        let len = a.dist(b);
        let (x0, x1) = (a.x.min(b.x).floor() as isize - 3, a.x.max(b.x).ceil() as isize + 3);
        let (y0, y1) = (a.y.min(b.y).floor() as isize - 3, a.y.max(b.y).ceil() as isize + 3);
        let mut pos = Vec::new();
        let mut neg = Vec::new();
        for y in y0.max(0)..=y1.min(e.h as isize - 1) {
            for x in x0.max(0)..=x1.min(e.w as isize - 1) {
                let k = y as usize * e.w + x as usize;
                if !e.edge[k] {
                    continue;
                }
                let p = Point::new(x as f64, y as f64);
                if base.signed_dist(p).abs() > 2.5 {
                    continue;
                }
                let t = (p - a).dot(d) / len;
                if !(0.05..=0.95).contains(&t) {
                    continue;
                }
                let c = e.gx[k] as f64 * base.n.x + e.gy[k] as f64 * base.n.y;
                if c >= 0.85 {
                    pos.push((p, 1.0));
                } else if c <= -0.85 {
                    neg.push((p, 1.0));
                }
            }
        }
        let pts = if pos.len() >= neg.len() { pos } else { neg };
        if pts.len() >= 8
            && let Some(l) = Line::fit(&pts)
            && l.n.dot(base.n).abs() > 0.98
        {
            *line = l;
        }
    }
    let mut out = [Point::default(); 4];
    for (i, o) in out.iter_mut().enumerate() {
        let prev = &lines[(i + 3) % 4];
        *o = match prev.intersect(&lines[i]) {
            // 画素の中心座標 → 連続座標 (+0.5)
            Some(p) if p.dist(q.0[i]) < 6.0 => p + Point::new(0.5, 0.5),
            _ => q.0[i] + Point::new(0.5, 0.5),
        };
    }
    Quad(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::geom::Homography;

    /// テスト用の合成シーン: 背景 (模様付き) の上に、文字のような模様を持つ紙を射影して描く。
    pub fn synth_scene(w: u32, h: u32, quad: &Quad, paper: [u8; 3], bg: [u8; 3], seed: u32) -> Vec<u8> {
        let (pw, ph) = (210.0, 297.0);
        let hmg = Homography::from_points(&quad.0, &Quad::from_rect(0.0, 0.0, pw, ph).0).unwrap();
        let mut rng = seed;
        let mut rnd = move || {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (rng >> 8) as f32 / (1u32 << 24) as f32
        };
        let mut out = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let p = Point::new(x as f64 + 0.5, y as f64 + 0.5);
                let u = hmg.apply(p);
                // 照明ムラ (左上が明るい)
                let shade = 1.0 - 0.25 * (x as f32 / w as f32 + y as f32 / h as f32) / 2.0;
                let noise = (rnd() - 0.5) * 10.0;
                let col = if (0.0..pw).contains(&u.x) && (0.0..ph).contains(&u.y) {
                    // 文字列風の横縞 (行) と単語の区切り
                    let line = (u.y - 20.0).rem_euclid(12.0) < 4.0 && u.y > 20.0 && u.y < 270.0;
                    let word = ((u.x * 0.37).sin() + (u.y * 1.3).cos()) > -0.6;
                    let margin = u.x > 18.0 && u.x < 192.0;
                    if line && word && margin { [40, 40, 50] } else { paper }
                } else {
                    // 机の木目のような背景
                    let g = ((x as f32 * 0.05 + (y as f32 * 0.013).sin() * 4.0).sin() * 12.0) as i32;
                    bg.map(|c| (c as i32 + g).clamp(0, 255) as u8)
                };
                let i = ((y * w + x) * 4) as usize;
                for c in 0..3 {
                    out[i + c] = ((col[c] as f32 * shade) + noise).clamp(0.0, 255.0) as u8;
                }
                out[i + 3] = 255;
            }
        }
        out
    }

    fn check(w: u32, h: u32, quad: Quad, paper: [u8; 3], bg: [u8; 3], tol: f64) {
        let data = synth_scene(w, h, &quad, paper, bg, 7);
        let img = RgbaView::new(w, h, &data).unwrap();
        let det = detect(&img);
        assert!(det.found, "not found (score {})", det.score);
        let err = det.quad.max_corner_dist(&quad);
        assert!(err < tol, "corner error {err:.2} > {tol}: got {:?} want {:?}", det.quad, quad);
    }

    #[test]
    fn detects_tilted_paper_on_dark_desk() {
        let q = Quad([
            Point::new(210.0, 90.0),
            Point::new(610.0, 130.0),
            Point::new(650.0, 560.0),
            Point::new(160.0, 520.0),
        ]);
        check(800, 600, q, [235, 235, 228], [90, 60, 40], 4.0);
    }

    #[test]
    fn detects_low_contrast_by_color() {
        // 明るさの近い (色だけが違う) 背景
        let q = Quad([
            Point::new(150.0, 120.0),
            Point::new(700.0, 80.0),
            Point::new(760.0, 520.0),
            Point::new(120.0, 560.0),
        ]);
        check(900, 640, q, [230, 230, 230], [200, 225, 245], 5.0);
    }

    #[test]
    fn detects_in_high_resolution() {
        let q = Quad([
            Point::new(500.0, 300.0),
            Point::new(1500.0, 250.0),
            Point::new(1600.0, 1400.0),
            Point::new(420.0, 1300.0),
        ]);
        check(2000, 1500, q, [240, 238, 230], [60, 60, 70], 10.0);
    }

    #[test]
    fn plain_background_is_not_detected() {
        let (w, h) = (400u32, 300u32);
        let data: Vec<u8> = (0..w * h).flat_map(|i| [120, 120, 120 + (i % 3) as u8, 255]).collect();
        let det = detect(&RgbaView::new(w, h, &data).unwrap());
        assert!(!det.found);
    }
}
#[cfg(test)]
mod stress {
    use super::*;

    /// ランダムな傾き・位置・色の組み合わせで検出率と誤差を測る。
    /// `cargo test -p docscan-core --release stress -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn stress_random_scenes() {
        let mut rng = 12345u32;
        let mut rnd = move || {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (rng >> 8) as f64 / (1u32 << 24) as f64
        };
        let (w, h) = (960u32, 720u32);
        let (mut ok, mut total, mut err_sum) = (0, 0, 0.0);
        for case in 0..200 {
            let cx = w as f64 * (0.4 + 0.2 * rnd());
            let cy = h as f64 * (0.4 + 0.2 * rnd());
            let s = 0.35 + 0.25 * rnd();
            let pts = [(-0.7, -1.0), (0.7, -1.0), (0.7, 1.0), (-0.7, 1.0)].map(|(x, y): (f64, f64)| {
                Point::new(
                    cx + (x + (rnd() - 0.5) * 0.3) * h as f64 * s,
                    cy + (y + (rnd() - 0.5) * 0.3) * h as f64 * s * 0.8,
                )
            });
            let q = Quad::ordered(pts);
            let inside = q.0.iter().all(|p| p.x > 10.0 && p.y > 10.0 && p.x < w as f64 - 10.0 && p.y < h as f64 - 10.0);
            if !q.is_convex() || !inside {
                continue;
            }
            let paper = [220 + (rnd() * 30.0) as u8, 220 + (rnd() * 30.0) as u8, 210 + (rnd() * 40.0) as u8];
            let bg = [(rnd() * 255.0) as u8, (rnd() * 255.0) as u8, (rnd() * 255.0) as u8];
            let data = tests::synth_scene(w, h, &q, paper, bg, case);
            let det = detect(&RgbaView::new(w, h, &data).unwrap());
            total += 1;
            let err = det.quad.max_corner_dist(&q);
            if det.found && err < 8.0 {
                ok += 1;
                err_sum += err;
            } else {
                println!(
                    "case {case}: found={} err={err:.1} score={:.3} paper={paper:?} bg={bg:?}",
                    det.found, det.score
                );
            }
        }
        println!("detected {ok}/{total}, mean error {:.2}px", err_sum / ok.max(1) as f64);
    }
}
