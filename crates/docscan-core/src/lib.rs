//! Document Scanner のコア。プラットフォーム非依存 (WebAssembly / ネイティブ共通)。
//!
//! - [`detect`] — カメラ画像から書類 (ホワイトボード・本・雑誌など) の四隅を検出する
//! - [`refine`] — 高解像度画像上で四隅を辺の当てはめにより精密化する
//! - [`warp`] — 四隅から縦横比を推定し、射影変換で長方形に補正する
//! - [`enhance`] — 照明ムラ除去・グレースケール・白黒 (二値化) などの画質補正
//! - [`pdf`] — JPEG / 白黒画像を埋め込んだ PDF を生成する
//! - [`output`] — JPEG エンコード・回転・サムネイル
//! - [`scan`] — 上記をつないだ 1 枚分の処理

pub mod detect;
pub mod enhance;
pub mod geom;
pub mod output;
pub mod pdf;
pub mod refine;
pub mod scan;
pub mod warp;

pub use detect::{Detection, Detector, detect};
pub use enhance::{Filter, Processed};
pub use geom::{Homography, Line, Point, Quad};
pub use image::{GrayImage, RgbImage};
pub use pdf::{PageSize, PdfImage, build_pdf};
pub use scan::{ScanOptions, auto_quad, finish, process, rectify};

/// RGBA (1 画素 4 バイト) の画像データへの参照 (Canvas の ImageData と同じ並び)。
#[derive(Clone, Copy)]
pub struct RgbaView<'a> {
    pub width: u32,
    pub height: u32,
    pub data: &'a [u8],
}

impl<'a> RgbaView<'a> {
    pub fn new(width: u32, height: u32, data: &'a [u8]) -> Option<Self> {
        (width > 0 && height > 0 && data.len() >= width as usize * height as usize * 4).then_some(Self {
            width,
            height,
            data,
        })
    }

    #[inline]
    pub fn px(&self, x: u32, y: u32) -> [u8; 3] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }

    /// 双一次補間でサンプリングする (範囲外は端の画素)。
    #[inline]
    pub fn sample(&self, x: f64, y: f64) -> [f32; 3] {
        let (w, h) = (self.width as i64, self.height as i64);
        let fx = x - 0.5;
        let fy = y - 0.5;
        let x0 = fx.floor();
        let y0 = fy.floor();
        let ax = (fx - x0) as f32;
        let ay = (fy - y0) as f32;
        let (x0, y0) = (x0 as i64, y0 as i64);
        let cx0 = x0.clamp(0, w - 1) as usize;
        let cx1 = (x0 + 1).clamp(0, w - 1) as usize;
        let cy0 = y0.clamp(0, h - 1) as usize;
        let cy1 = (y0 + 1).clamp(0, h - 1) as usize;
        let w = w as usize;
        let d = self.data;
        let (i00, i01, i10, i11) = ((cy0 * w + cx0) * 4, (cy0 * w + cx1) * 4, (cy1 * w + cx0) * 4, (cy1 * w + cx1) * 4);
        let mut out = [0.0f32; 3];
        for c in 0..3 {
            let top = d[i00 + c] as f32 * (1.0 - ax) + d[i01 + c] as f32 * ax;
            let bot = d[i10 + c] as f32 * (1.0 - ax) + d[i11 + c] as f32 * ax;
            out[c] = top * (1.0 - ay) + bot * ay;
        }
        out
    }

    #[inline]
    pub fn luma(&self, x: f64, y: f64) -> f32 {
        let [r, g, b] = self.sample(x, y);
        0.299 * r + 0.587 * g + 0.114 * b
    }
}

/// RGB 画像を RGBA に変換する (Canvas へ描くとき用)。
pub fn rgb_to_rgba(img: &RgbImage) -> Vec<u8> {
    let mut out = Vec::with_capacity(img.width() as usize * img.height() as usize * 4);
    for p in img.pixels() {
        out.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    out
}
