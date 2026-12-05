//! 画像だけの PDF を生成する最小限の PDF ライタ。
//!
//! カラー・グレーは JPEG をそのまま (DCTDecode) 埋め込み、白黒は 1 bit/画素を Deflate 圧縮
//! (FlateDecode) して埋め込む。1 ページ 1 画像。

use crate::enhance::Processed;
use crate::output::encode_jpeg;
use std::fmt::Write as _;

/// PDF に埋め込む 1 ページ分の画像 (エンコード済み)。
#[derive(Clone, Debug)]
pub enum PdfImage {
    Jpeg {
        width: u32,
        height: u32,
        gray: bool,
        data: Vec<u8>,
    },
    /// 1 bit/画素 (1 = 白), 行ごとにバイト境界で揃えて zlib 圧縮したもの
    Bilevel {
        width: u32,
        height: u32,
        data: Vec<u8>,
    },
}

impl PdfImage {
    pub fn from_processed(img: &Processed, quality: u8) -> PdfImage {
        let (width, height) = img.dimensions();
        match img {
            Processed::Color(_) => PdfImage::Jpeg { width, height, gray: false, data: encode_jpeg(img, quality) },
            Processed::Gray(_) => PdfImage::Jpeg { width, height, gray: true, data: encode_jpeg(img, quality) },
            Processed::Bilevel(g) => {
                let stride = width.div_ceil(8) as usize;
                let mut bits = vec![0u8; stride * height as usize];
                for (y, row) in g.as_raw().chunks_exact(width as usize).enumerate() {
                    for (x, &v) in row.iter().enumerate() {
                        if v >= 128 {
                            bits[y * stride + x / 8] |= 0x80 >> (x % 8);
                        }
                    }
                }
                PdfImage::Bilevel { width, height, data: miniz_oxide::deflate::compress_to_vec_zlib(&bits, 9) }
            }
        }
    }

    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            PdfImage::Jpeg { width, height, .. } | PdfImage::Bilevel { width, height, .. } => (*width, *height),
        }
    }

    /// 埋め込むデータの大きさ (バイト)。
    pub fn byte_len(&self) -> usize {
        match self {
            PdfImage::Jpeg { data, .. } | PdfImage::Bilevel { data, .. } => data.len(),
        }
    }
}

/// 用紙サイズ。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageSize {
    /// 画像の縦横比のまま (長辺 = A4 の長辺)
    #[default]
    Fit,
    /// A4 (画像の向きに合わせて縦/横)。画像は余白を残して中央に収める
    A4,
    /// US レター
    Letter,
}

impl PageSize {
    pub fn from_key(s: &str) -> PageSize {
        match s {
            "a4" => PageSize::A4,
            "letter" => PageSize::Letter,
            _ => PageSize::Fit,
        }
    }
}

const A4: (f64, f64) = (595.276, 841.89);
const LETTER: (f64, f64) = (612.0, 792.0);

/// ページの大きさと画像の配置 (pt): (page_w, page_h, x, y, w, h)
fn layout(img_w: u32, img_h: u32, size: PageSize) -> (f64, f64, f64, f64, f64, f64) {
    let (iw, ih) = (img_w as f64, img_h as f64);
    let landscape = iw > ih;
    let paper = match size {
        PageSize::Fit => {
            let k = A4.1 / iw.max(ih);
            return (iw * k, ih * k, 0.0, 0.0, iw * k, ih * k);
        }
        PageSize::A4 => A4,
        PageSize::Letter => LETTER,
    };
    let (pw, ph) = if landscape { (paper.1, paper.0) } else { paper };
    let k = (pw / iw).min(ph / ih);
    let (w, h) = (iw * k, ih * k);
    (pw, ph, (pw - w) / 2.0, (ph - h) / 2.0, w, h)
}

/// PDF の文字列 (UTF-16BE の 16 進表記)。
fn pdf_text(s: &str) -> String {
    let mut out = String::from("<FEFF");
    for u in s.encode_utf16() {
        let _ = write!(out, "{u:04X}");
    }
    out.push('>');
    out
}

struct Writer {
    buf: Vec<u8>,
    offsets: Vec<usize>,
}

impl Writer {
    fn begin(&mut self, id: usize) {
        if self.offsets.len() < id + 1 {
            self.offsets.resize(id + 1, 0);
        }
        self.offsets[id] = self.buf.len();
        self.buf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
    }
    fn raw(&mut self, s: &str) {
        self.buf.extend_from_slice(s.as_bytes());
    }
    fn obj(&mut self, id: usize, body: &str) {
        self.begin(id);
        self.raw(body);
        self.raw("\nendobj\n");
    }
    fn stream(&mut self, id: usize, dict: &str, data: &[u8]) {
        self.begin(id);
        self.raw(&format!("<< {dict} /Length {} >>\nstream\n", data.len()));
        self.buf.extend_from_slice(data);
        self.raw("\nendstream\nendobj\n");
    }
}

/// 画像を 1 ページずつ並べた PDF を作る。`title` は文書のタイトル (空なら省略)。
pub fn build_pdf(pages: &[PdfImage], size: PageSize, title: &str) -> Vec<u8> {
    let mut w = Writer { buf: Vec::new(), offsets: vec![0] };
    w.buf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    // 1: Catalog, 2: Pages, 3: Info, 4 + 3k..: Page / Contents / Image
    let page_ids: Vec<usize> = (0..pages.len()).map(|k| 4 + 3 * k).collect();
    w.obj(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = page_ids.iter().map(|id| format!("{id} 0 R")).collect();
    w.obj(2, &format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()));
    let mut info = String::from("<< /Producer (document-scanner)");
    if !title.is_empty() {
        let _ = write!(info, " /Title {}", pdf_text(title));
    }
    info.push_str(" >>");
    w.obj(3, &info);

    for (k, img) in pages.iter().enumerate() {
        let (pid, cid, iid) = (page_ids[k], page_ids[k] + 1, page_ids[k] + 2);
        let (iw, ih) = img.dimensions();
        let (pw, ph, x, y, dw, dh) = layout(iw, ih, size);
        w.obj(
            pid,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] \
                 /Resources << /XObject << /Im0 {iid} 0 R >> >> /Contents {cid} 0 R >>"
            ),
        );
        let content = format!("q {dw:.3} 0 0 {dh:.3} {x:.3} {y:.3} cm /Im0 Do Q");
        w.stream(cid, "", content.as_bytes());
        match img {
            PdfImage::Jpeg { gray, data, .. } => {
                let cs = if *gray { "/DeviceGray" } else { "/DeviceRGB" };
                w.stream(
                    iid,
                    &format!(
                        "/Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace {cs} \
                         /BitsPerComponent 8 /Filter /DCTDecode"
                    ),
                    data,
                );
            }
            PdfImage::Bilevel { data, .. } => {
                w.stream(
                    iid,
                    &format!(
                        "/Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceGray \
                         /BitsPerComponent 1 /Filter /FlateDecode"
                    ),
                    data,
                );
            }
        }
    }

    let xref = w.buf.len();
    let n = w.offsets.len();
    let mut tail = format!("xref\n0 {n}\n0000000000 65535 f \n");
    for off in &w.offsets[1..] {
        let _ = writeln!(tail, "{off:010} 00000 n ");
    }
    let _ = write!(tail, "trailer\n<< /Size {n} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n");
    w.raw(&tail);
    w.buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma, Rgb, RgbImage};

    #[test]
    fn builds_valid_structure() {
        let color = Processed::Color(RgbImage::from_fn(100, 140, |x, y| Rgb([x as u8, y as u8, 0])));
        let bw = Processed::Bilevel(GrayImage::from_fn(90, 50, |x, _| Luma([if x % 2 == 0 { 0 } else { 255 }])));
        let pages = [PdfImage::from_processed(&color, 80), PdfImage::from_processed(&bw, 80)];
        let pdf = build_pdf(&pages, PageSize::A4, "スキャン");
        // バイナリ (JPEG) を含むのでバイト列のまま調べる
        let find = |hay: &[u8], pat: &str| hay.windows(pat.len()).position(|w| w == pat.as_bytes());
        assert!(pdf.starts_with(b"%PDF-1.4"));
        for pat in ["/Count 2", "/DCTDecode", "/BitsPerComponent 1", "/MediaBox [0 0 841.89 595.28]"] {
            assert!(find(&pdf, pat).is_some(), "{pat}");
        }
        // xref の各オフセットが "N 0 obj" を指していること
        let sx = find(&pdf, "startxref\n").unwrap() + 10;
        let tail = std::str::from_utf8(&pdf[sx..]).unwrap();
        let xref_pos: usize = tail.lines().next().unwrap().parse().unwrap();
        let xref = std::str::from_utf8(&pdf[xref_pos..]).unwrap();
        assert!(xref.starts_with("xref"));
        for (id, line) in xref.lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
            let off: usize = line[..10].parse().unwrap();
            assert!(pdf[off..].starts_with(format!("{} 0 obj", id + 1).as_bytes()), "object {}", id + 1);
        }
    }
}
