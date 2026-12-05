//! JPEG エンコード・回転・サムネイル。

use crate::enhance::Processed;
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, RgbImage, imageops};

/// 画像を JPEG にする (グレー・白黒はグレースケール JPEG)。
pub fn encode_jpeg(img: &Processed, quality: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut out, quality.clamp(10, 100));
    let r = match img {
        Processed::Color(i) => enc.encode(i.as_raw(), i.width(), i.height(), ExtendedColorType::Rgb8),
        Processed::Gray(g) | Processed::Bilevel(g) => {
            enc.encode(g.as_raw(), g.width(), g.height(), ExtendedColorType::L8)
        }
    };
    r.expect("JPEG encode");
    out
}

/// 時計回りに 90° × `quarter` 回転する。
pub fn rotate(img: &RgbImage, quarter: u8) -> RgbImage {
    match quarter % 4 {
        1 => imageops::rotate90(img),
        2 => imageops::rotate180(img),
        3 => imageops::rotate270(img),
        _ => img.clone(),
    }
}

/// 長辺が `max_side` 以下の縮小画像 (一覧表示用)。
pub fn thumbnail(img: &Processed, max_side: u32) -> RgbImage {
    let rgb = img.to_rgb();
    let (w, h) = rgb.dimensions();
    let k = max_side as f64 / w.max(h) as f64;
    if k >= 1.0 {
        return rgb;
    }
    let (tw, th) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
    imageops::thumbnail(&rgb, tw, th)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn jpeg_roundtrip_dimensions() {
        let img = RgbImage::from_fn(120, 80, |x, y| Rgb([x as u8, y as u8, 128]));
        let jpg = encode_jpeg(&Processed::Color(img.clone()), 85);
        assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
        let rot = rotate(&img, 1);
        assert_eq!(rot.dimensions(), (80, 120));
        assert_eq!(rot.get_pixel(79, 0), img.get_pixel(0, 0));
        assert_eq!(thumbnail(&Processed::Color(img), 60).dimensions(), (60, 40));
    }
}
