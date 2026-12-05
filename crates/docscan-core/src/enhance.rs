//! 画質補正 (フィルタ)。
//!
//! 「補正」系のフィルタはまず紙・ホワイトボードの地の色 (背景) を画像全体で推定し、各画素を
//! 背景で割ることで照明ムラ・影・色かぶりを取り除く。背景はブロックごとの明るい側の分位点を
//! 求め、文字や写真で覆われたブロックは周囲から補間してから滑らかにつないでいる。

use image::{GrayImage, Luma, Rgb, RgbImage};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Filter {
    /// 補正なし (撮影したままの色)
    Original,
    /// 照明ムラを除去し、地を白く・文字やマーカーをくっきりさせたカラー
    #[default]
    Color,
    /// 照明ムラを除去したグレースケール
    Gray,
    /// 白黒 (二値化)。文字だけの書類向け・PDF が小さくなる
    Bw,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::Color, Filter::Original, Filter::Gray, Filter::Bw];

    pub fn key(self) -> &'static str {
        match self {
            Filter::Original => "original",
            Filter::Color => "color",
            Filter::Gray => "gray",
            Filter::Bw => "bw",
        }
    }

    pub fn from_key(s: &str) -> Option<Filter> {
        Filter::ALL.into_iter().find(|f| f.key() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Filter::Original => "元の色",
            Filter::Color => "くっきり",
            Filter::Gray => "グレー",
            Filter::Bw => "白黒",
        }
    }
}

/// フィルタ適用後の画像。
#[derive(Clone, Debug)]
pub enum Processed {
    Color(RgbImage),
    Gray(GrayImage),
    /// 0 か 255 だけを含むグレー画像
    Bilevel(GrayImage),
}

impl Processed {
    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            Processed::Color(i) => i.dimensions(),
            Processed::Gray(i) | Processed::Bilevel(i) => i.dimensions(),
        }
    }

    /// 表示用に RGB に変換する。
    pub fn to_rgb(&self) -> RgbImage {
        match self {
            Processed::Color(i) => i.clone(),
            Processed::Gray(g) | Processed::Bilevel(g) => RgbImage::from_fn(g.width(), g.height(), |x, y| {
                let v = g.get_pixel(x, y)[0];
                Rgb([v, v, v])
            }),
        }
    }
}

pub fn apply(img: &RgbImage, filter: Filter) -> Processed {
    match filter {
        Filter::Original => Processed::Color(img.clone()),
        Filter::Color => Processed::Color(enhance_color(img)),
        Filter::Gray => Processed::Gray(normalized_gray(img, true)),
        Filter::Bw => Processed::Bilevel(binarize(img)),
    }
}

/// 背景 (紙の地の色) を推定して、画素ごとの背景色 [0,255] を返す (RGB 平面)。
fn estimate_background(img: &RgbImage) -> [Vec<f32>; 3] {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let b = (w.max(h) / 40).max(8);
    let (gw, gh) = (w.div_ceil(b), h.div_ceil(b));
    let raw = img.as_raw();

    // ブロックごと・チャンネルごとの明るい側の分位点 (90%)
    let mut grid = vec![[0f32; 3]; gw * gh];
    let mut hist = vec![[0u32; 256]; 3];
    for gy in 0..gh {
        for gx in 0..gw {
            for hc in hist.iter_mut() {
                hc.fill(0);
            }
            let (x0, x1) = (gx * b, ((gx + 1) * b).min(w));
            let (y0, y1) = (gy * b, ((gy + 1) * b).min(h));
            for y in y0..y1 {
                let row = &raw[(y * w + x0) * 3..(y * w + x1) * 3];
                for p in row.chunks_exact(3) {
                    hist[0][p[0] as usize] += 1;
                    hist[1][p[1] as usize] += 1;
                    hist[2][p[2] as usize] += 1;
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            let target = n - n / 10;
            for c in 0..3 {
                let mut acc = 0;
                let mut v = 255;
                for (i, &cnt) in hist[c].iter().enumerate() {
                    acc += cnt;
                    if acc >= target {
                        v = i;
                        break;
                    }
                }
                grid[gy * gw + gx][c] = v as f32;
            }
        }
    }

    // 写真やベタ塗りで地が見えないブロック (周囲より暗い) を無効にして周囲から補間
    let lum = |p: &[f32; 3]| 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2];
    let mut lums: Vec<f32> = grid.iter().map(lum).collect();
    lums.sort_by(f32::total_cmp);
    let ref_lum = lums[(lums.len() as f32 * 0.75) as usize].max(1.0);
    let mut valid: Vec<bool> = grid.iter().map(|p| lum(p) >= ref_lum * 0.7).collect();
    if !valid.iter().any(|&v| v) {
        grid.fill([ref_lum; 3]);
        valid.fill(true);
    }
    for _ in 0..(gw + gh) {
        if valid.iter().all(|&v| v) {
            break;
        }
        let prev = grid.clone();
        let prev_valid = valid.clone();
        for gy in 0..gh {
            for gx in 0..gw {
                let i = gy * gw + gx;
                if prev_valid[i] {
                    continue;
                }
                let mut acc = [0f32; 3];
                let mut n = 0;
                for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                    let (x, y) = (gx as isize + dx, gy as isize + dy);
                    if x < 0 || y < 0 || x >= gw as isize || y >= gh as isize {
                        continue;
                    }
                    let j = y as usize * gw + x as usize;
                    if prev_valid[j] {
                        for c in 0..3 {
                            acc[c] += prev[j][c];
                        }
                        n += 1;
                    }
                }
                if n > 0 {
                    grid[i] = acc.map(|v| v / n as f32);
                    valid[i] = true;
                }
            }
        }
    }

    // 3×3 の平均で 2 回なめらかにする
    for _ in 0..2 {
        let prev = grid.clone();
        for gy in 0..gh {
            for gx in 0..gw {
                let mut acc = [0f32; 3];
                let mut n = 0.0;
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        let (x, y) = (gx as isize + dx, gy as isize + dy);
                        if x < 0 || y < 0 || x >= gw as isize || y >= gh as isize {
                            continue;
                        }
                        let p = prev[y as usize * gw + x as usize];
                        for c in 0..3 {
                            acc[c] += p[c];
                        }
                        n += 1.0;
                    }
                }
                grid[gy * gw + gx] = acc.map(|v| v / n);
            }
        }
    }

    // ブロック中心を格子点として双一次補間で画素ごとに展開
    let mut out = [vec![0f32; w * h], vec![0f32; w * h], vec![0f32; w * h]];
    let bf = b as f32;
    for y in 0..h {
        let fy = ((y as f32 + 0.5) / bf - 0.5).clamp(0.0, (gh - 1) as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(gh - 1);
        let ay = fy - y0 as f32;
        for x in 0..w {
            let fx = ((x as f32 + 0.5) / bf - 0.5).clamp(0.0, (gw - 1) as f32);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(gw - 1);
            let ax = fx - x0 as f32;
            let (p00, p01, p10, p11) = (grid[y0 * gw + x0], grid[y0 * gw + x1], grid[y1 * gw + x0], grid[y1 * gw + x1]);
            for c in 0..3 {
                let v = (p00[c] * (1.0 - ax) + p01[c] * ax) * (1.0 - ay) + (p10[c] * (1.0 - ax) + p11[c] * ax) * ay;
                out[c][y * w + x] = v.max(16.0);
            }
        }
    }
    out
}

/// 背景で割って正規化した値 (地 ≈ 1.0) にトーンカーブをかける。
#[inline]
fn tone(x: f32) -> f32 {
    const BLACK: f32 = 0.12;
    const WHITE: f32 = 0.9;
    let t = ((x - BLACK) / (WHITE - BLACK)).clamp(0.0, 1.0);
    t.powf(1.25)
}

fn enhance_color(img: &RgbImage) -> RgbImage {
    let bg = estimate_background(img);
    let w = img.width() as usize;
    RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let i = y as usize * w + x as usize;
        let p = img.get_pixel(x, y).0;
        let mut v = [0f32; 3];
        for c in 0..3 {
            v[c] = tone(p[c] as f32 / bg[c][i]);
        }
        // 彩度を少し上げてマーカーや写真の色を引き立てる
        let l = 0.299 * v[0] + 0.587 * v[1] + 0.114 * v[2];
        Rgb(v.map(|c| ((l + (c - l) * 1.3).clamp(0.0, 1.0) * 255.0).round() as u8))
    })
}

/// 照明ムラを除いたグレースケール (`curve` が真ならトーンカーブも適用)。
fn normalized_gray(img: &RgbImage, curve: bool) -> GrayImage {
    let bg = estimate_background(img);
    let w = img.width() as usize;
    GrayImage::from_fn(img.width(), img.height(), |x, y| {
        let i = y as usize * w + x as usize;
        let p = img.get_pixel(x, y).0;
        let v = 0.299 * p[0] as f32 / bg[0][i] + 0.587 * p[1] as f32 / bg[1][i] + 0.114 * p[2] as f32 / bg[2][i];
        let v = if curve { tone(v) } else { (v / 0.95).min(1.0) };
        Luma([(v * 255.0).round() as u8])
    })
}

/// 背景正規化 + Sauvola の局所しきい値で二値化する。
fn binarize(img: &RgbImage) -> GrayImage {
    let g = normalized_gray(img, false);
    let (w, h) = (g.width() as usize, g.height() as usize);
    let raw = g.as_raw();
    // 積分画像 (和と二乗和)
    let mut s1 = vec![0f64; (w + 1) * (h + 1)];
    let mut s2 = vec![0f64; (w + 1) * (h + 1)];
    for y in 0..h {
        let (mut r1, mut r2) = (0f64, 0f64);
        for x in 0..w {
            let v = raw[y * w + x] as f64 / 255.0;
            r1 += v;
            r2 += v * v;
            s1[(y + 1) * (w + 1) + x + 1] = s1[y * (w + 1) + x + 1] + r1;
            s2[(y + 1) * (w + 1) + x + 1] = s2[y * (w + 1) + x + 1] + r2;
        }
    }
    let r = (w.max(h) / 60).max(7);
    let k = 0.2;
    GrayImage::from_fn(g.width(), g.height(), |x, y| {
        let (x, y) = (x as usize, y as usize);
        let v = raw[y * w + x] as f64 / 255.0;
        let (x0, x1) = (x.saturating_sub(r), (x + r + 1).min(w));
        let (y0, y1) = (y.saturating_sub(r), (y + r + 1).min(h));
        let n = ((x1 - x0) * (y1 - y0)) as f64;
        let sum = |s: &[f64]| s[y1 * (w + 1) + x1] - s[y0 * (w + 1) + x1] - s[y1 * (w + 1) + x0] + s[y0 * (w + 1) + x0];
        let m = sum(&s1) / n;
        let var = (sum(&s2) / n - m * m).max(0.0);
        let t = m * (1.0 + k * (var.sqrt() / 0.5 - 1.0));
        let black = if v < 0.4 {
            true
        } else if v > 0.88 {
            false
        } else {
            v < t
        };
        Luma([if black { 0 } else { 255 }])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 照明ムラのある紙に文字 (暗い四角) がある画像
    fn page() -> RgbImage {
        RgbImage::from_fn(400, 300, |x, y| {
            let shade = 0.55 + 0.4 * (x as f32 / 400.0);
            let ink = (x / 10) % 3 == 0 && (y / 14) % 2 == 0 && x > 30 && x < 370;
            let base = if ink { [40.0, 40.0, 60.0] } else { [235.0, 230.0, 215.0] };
            Rgb(base.map(|c| (c * shade) as u8))
        })
    }

    #[test]
    fn color_filter_flattens_lighting() {
        let out = enhance_color(&page());
        // 暗い側と明るい側の紙がどちらも白に近くなる
        let dark_side = out.get_pixel(5, 150).0;
        let bright_side = out.get_pixel(395, 150).0;
        assert!(dark_side.iter().all(|&c| c > 235), "{dark_side:?}");
        assert!(bright_side.iter().all(|&c| c > 235), "{bright_side:?}");
        // 文字は暗いまま
        assert!(out.get_pixel(32, 3).0[0] < 80);
    }

    #[test]
    fn bw_separates_ink_and_paper() {
        let out = binarize(&page());
        assert_eq!(out.get_pixel(5, 150)[0], 255);
        assert_eq!(out.get_pixel(395, 150)[0], 255);
        assert_eq!(out.get_pixel(33, 5)[0], 0);
        assert_eq!(out.get_pixel(365, 5)[0], 0);
        assert_eq!(out.get_pixel(345, 5)[0], 255);
    }
}
