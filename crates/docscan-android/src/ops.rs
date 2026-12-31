//! JNI に依存しない処理。`docscan-core` の呼び出しをアプリの操作の単位にまとめる。
//! 処理の内容は Web 版 (`docscan-web` の `app.rs` / `editor.rs`) と同じ。

use docscan_core::output::{encode_jpeg, rotate, thumbnail};
use docscan_core::{Filter, Line, PageSize, PdfImage, Point, Processed, Quad, RgbImage, build_pdf, finish};
use std::fs;
use std::io;
use std::path::Path;

/// サムネイルの長辺 (px)
const THUMB_SIDE: u32 = 360;

/// 1 ページ分の出力の情報。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rendered {
    pub width: u32,
    pub height: u32,
    pub gray: bool,
    pub bilevel: bool,
}

/// 補正済み画像を回転・フィルタして、表示用 JPEG・サムネイル・(白黒のとき) PDF 用 1 bit データをファイルに書く。
pub fn render(
    flat: &RgbImage,
    rotation: u8,
    filter: Filter,
    quality: u8,
    jpeg: &Path,
    thumb: &Path,
    bits: &Path,
) -> io::Result<Rendered> {
    let processed = finish(&rotate(flat, rotation), filter);
    let (width, height) = processed.dimensions();
    fs::write(jpeg, encode_jpeg(&processed, quality))?;
    fs::write(thumb, encode_jpeg(&Processed::Color(thumbnail(&processed, THUMB_SIDE)), 80))?;
    let bilevel = matches!(processed, Processed::Bilevel(_));
    if bilevel && let PdfImage::Bilevel { data, .. } = PdfImage::from_processed(&processed, quality) {
        fs::write(bits, data)?;
    }
    Ok(Rendered { width, height, gray: !matches!(processed, Processed::Color(_)), bilevel })
}

/// [`render`] が書いたファイルを順に並べて 1 つの PDF にする。
pub fn write_pdf(pages: &[(String, Rendered)], size: PageSize, title: &str, out: &Path) -> io::Result<()> {
    let images = pages
        .iter()
        .map(|(path, r)| {
            let data = fs::read(path)?;
            let Rendered { width, height, gray, bilevel } = *r;
            Ok(if bilevel {
                PdfImage::Bilevel { width, height, data }
            } else {
                PdfImage::Jpeg { width, height, gray, data }
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    fs::write(out, build_pdf(&images, size, title))
}

/// ハンドルを `delta` だけ動かした四隅。`handle` は 0..4 が角、4..8 が辺 (`handle - 4` 番)。
pub fn drag(start: &Quad, handle: usize, delta: Point, w: f64, h: f64) -> Quad {
    let mut q = *start;
    let clamp = |p: Point| Point::new(p.x.clamp(0.0, w), p.y.clamp(0.0, h));
    if handle < 4 {
        q.0[handle] = clamp(q.0[handle] + delta);
        return q;
    }
    // 辺に垂直な方向にだけ平行移動し、両端は隣の辺に沿って動かす
    let i = handle % 4;
    let j = (i + 1) % 4;
    let (a, b) = start.side(i);
    let line = Line::through(a, b);
    let dist = delta.dot(line.n);
    let shift = line.n * dist;
    let moved = Line { n: line.n, c: line.c + dist };
    let prev = Line::through(start.0[(i + 3) % 4], a);
    let next = Line::through(b, start.0[(j + 1) % 4]);
    let limit = 4.0 * shift.len() + 1.0;
    q.0[i] = clamp(moved.intersect(&prev).filter(|p| p.dist(a) < limit).unwrap_or(a + shift));
    q.0[j] = clamp(moved.intersect(&next).filter(|p| p.dist(b) < limit).unwrap_or(b + shift));
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_corner_is_clamped_to_image() {
        let q = Quad::from_rect(10.0, 10.0, 90.0, 60.0);
        let r = drag(&q, 0, Point::new(-50.0, 5.0), 100.0, 80.0);
        assert_eq!(r.0[0], Point::new(0.0, 15.0));
        assert_eq!(r.0[1..], q.0[1..]);
    }

    #[test]
    fn drag_side_moves_only_perpendicular() {
        let q = Quad::from_rect(10.0, 10.0, 90.0, 60.0);
        // 上の辺を右下へ: 横方向の動きは無視される
        let r = drag(&q, 4, Point::new(7.0, 5.0), 100.0, 80.0);
        assert!(r.max_corner_dist(&Quad::from_rect(10.0, 15.0, 90.0, 60.0)) < 1e-9, "{r:?}");
    }

    #[test]
    fn renders_files_and_pdf() {
        let dir = std::env::temp_dir().join(format!("docscan-android-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let flat = RgbImage::from_fn(200, 120, |x, y| image_px(if (x / 10 + y / 10) % 5 == 0 { 20 } else { 230 }));
        let mut pages = Vec::new();
        for (n, filter) in [Filter::Color, Filter::Gray, Filter::Bw].into_iter().enumerate() {
            let [jpg, thumb, bits] = ["jpg", "t.jpg", "bits"].map(|e| dir.join(format!("{n}.{e}")));
            let r = render(&flat, 1, filter, 85, &jpg, &thumb, &bits).unwrap();
            assert_eq!((r.width, r.height), (120, 200));
            assert_eq!(r.gray, filter != Filter::Color);
            assert_eq!(r.bilevel, filter == Filter::Bw);
            assert_eq!(bits.exists(), r.bilevel);
            assert_eq!(fs::read(&thumb).unwrap()[..2], [0xFF, 0xD8]);
            let data = if r.bilevel { bits } else { jpg };
            pages.push((data.to_string_lossy().into_owned(), r));
        }
        let out = dir.join("out.pdf");
        write_pdf(&pages, PageSize::A4, "テスト", &out).unwrap();
        let pdf = fs::read(&out).unwrap();
        assert!(pdf.starts_with(b"%PDF-1."));
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Count 3") && text.contains("/FlateDecode") && text.contains("/DCTDecode"));
        fs::remove_dir_all(&dir).unwrap();
    }

    fn image_px(v: u8) -> <RgbImage as std::ops::Index<(u32, u32)>>::Output {
        let mut one = RgbImage::new(1, 1);
        one.get_pixel_mut(0, 0).0 = [v; 3];
        *one.get_pixel(0, 0)
    }
}
