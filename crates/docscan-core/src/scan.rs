//! 撮影画像 1 枚を処理する一連の流れ (検出 → 精密化 → 射影補正 → 回転 → フィルタ)。

use crate::detect::{Detection, Detector};
use crate::enhance::{self, Filter, Processed};
use crate::geom::Quad;
use crate::refine::refine_quad;
use crate::{RgbaView, output, warp};

/// 補正のオプション。
#[derive(Clone, Copy, Debug)]
pub struct ScanOptions {
    /// 出力画像の長辺の上限 (px)
    pub max_side: u32,
    pub filter: Filter,
    /// 時計回りの 90° 回転数
    pub rotation: u8,
    /// 縦横比 (幅/高さ, 回転前)。`None` なら四隅から推定
    pub aspect: Option<f64>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self { max_side: 2400, filter: Filter::Color, rotation: 0, aspect: None }
    }
}

/// 書類の四隅を自動検出し、元の解像度で精密化する。
pub fn auto_quad(img: &RgbaView) -> Detection {
    let detector = Detector::default();
    let mut det = detector.detect(img);
    if det.found {
        let scale = img.width.max(img.height) as f64 / detector.work_size as f64;
        det.quad = refine_quad(img, &det.quad, (scale * 2.5).max(6.0));
    }
    det
}

/// 射影補正と回転だけを行う (フィルタ前)。フィルタを切り替えて試すときはこの結果を使い回す。
pub fn rectify(img: &RgbaView, quad: &Quad, opts: &ScanOptions) -> image::RgbImage {
    let (w, h) = warp::output_size(quad, img.width, img.height, opts.aspect, opts.max_side);
    let flat = warp::warp(img, quad, w, h);
    output::rotate(&flat, opts.rotation)
}

/// 補正済み画像にフィルタをかける。
pub fn finish(rectified: &image::RgbImage, filter: Filter) -> Processed {
    enhance::apply(rectified, filter)
}

/// 検出済みの四隅で 1 枚を仕上げる。
pub fn process(img: &RgbaView, quad: &Quad, opts: &ScanOptions) -> Processed {
    finish(&rectify(img, quad, opts), opts.filter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::tests::synth_scene;
    use crate::geom::Point;

    #[test]
    fn end_to_end_a4_page() {
        let (w, h) = (1600u32, 1200u32);
        let truth = Quad([
            Point::new(420.0, 130.0),
            Point::new(1180.0, 170.0),
            Point::new(1260.0, 1100.0),
            Point::new(330.0, 1060.0),
        ]);
        let data = synth_scene(w, h, &truth, [236, 234, 226], [80, 60, 50], 11);
        let img = RgbaView::new(w, h, &data).unwrap();
        let det = auto_quad(&img);
        assert!(det.found);
        assert!(det.quad.max_corner_dist(&truth) < 2.5, "{:?}", det.quad);
        let out = process(&img, &det.quad, &ScanOptions { max_side: 1000, ..Default::default() });
        let (ow, oh) = out.dimensions();
        assert_eq!(oh, 1000);
        // 合成シーンは正面から見た長方形を射影したものではないが、縦長であること
        assert!(ow < oh, "{ow}x{oh}");
        let Processed::Color(img) = out else { panic!() };
        // 余白 (紙) は白く、背景 (茶色) が写り込んでいない
        for (x, y) in [(5, 5), (ow - 6, 5), (5, oh - 6), (ow - 6, oh - 6)] {
            let p = img.get_pixel(x, y).0;
            assert!(p.iter().all(|&c| c > 200), "({x},{y}) = {p:?}");
        }
    }
}
