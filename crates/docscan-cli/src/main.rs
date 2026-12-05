//! Document Scanner — コマンドライン版。
//!
//! 撮影済みの画像ファイルから書類を検出・補正し、JPEG または PDF に書き出す。

use clap::{Parser, Subcommand, ValueEnum};
use docscan_core::{
    Filter, PageSize, PdfImage, Point, Quad, RgbaView, ScanOptions, auto_quad, build_pdf, output, process,
};
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "docscan", version, about = "書類の写真を矩形補正して JPEG / PDF にします")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 画像を補正して書き出す (出力が .pdf なら全ページを 1 つの PDF に、.jpg なら 1 枚ずつ)
    Scan {
        /// 入力画像 (JPEG / PNG / WebP)
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// 出力ファイル (.pdf / .jpg)。.jpg で複数入力のときは name-001.jpg … になる
        #[arg(short, long)]
        output: PathBuf,
        #[arg(short, long, value_enum, default_value_t = FilterArg::Color)]
        filter: FilterArg,
        /// PDF の用紙サイズ
        #[arg(long, value_enum, default_value_t = PageArg::Fit)]
        page: PageArg,
        /// 出力画像の長辺の上限 (px)
        #[arg(long, default_value_t = 2400)]
        max_side: u32,
        /// JPEG 品質 (10〜100)
        #[arg(short, long, default_value_t = 85)]
        quality: u8,
        /// 時計回りの回転 (0, 90, 180, 270)
        #[arg(long, default_value_t = 0)]
        rotate: u32,
        /// 四隅を手動で指定 "x1,y1,x2,y2,x3,y3,x4,y4" (左上・右上・右下・左下)。入力が 1 枚のときのみ
        #[arg(long)]
        corners: Option<String>,
    },
    /// 四隅を検出して表示する (`--overlay` で確認用画像も書き出す)
    Detect {
        input: PathBuf,
        /// 検出結果を描き込んだ JPEG
        #[arg(long)]
        overlay: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum FilterArg {
    /// 照明ムラを除去して地を白く (既定)
    Color,
    /// 補正なし
    Original,
    /// グレースケール
    Gray,
    /// 白黒 (二値化)
    Bw,
}

#[derive(Clone, Copy, ValueEnum)]
enum PageArg {
    /// 画像の縦横比のまま
    Fit,
    A4,
    Letter,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("エラー: {e}");
            ExitCode::FAILURE
        }
    }
}

fn load(path: &Path) -> Result<image::RgbaImage, String> {
    let reader = ImageReader::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut dec = reader.into_decoder().map_err(|e| format!("{}: {e}", path.display()))?;
    let orientation = dec.orientation().ok();
    let mut img = DynamicImage::from_decoder(dec).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Ok(img.to_rgba8())
}

fn parse_corners(s: &str) -> Result<Quad, String> {
    let v: Vec<f64> =
        s.split(',').map(|t| t.trim().parse::<f64>()).collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    if v.len() != 8 {
        return Err("--corners には 8 個の数値が必要です".into());
    }
    Ok(Quad([Point::new(v[0], v[1]), Point::new(v[2], v[3]), Point::new(v[4], v[5]), Point::new(v[6], v[7])]))
}

fn fmt_quad(q: &Quad) -> String {
    q.0.iter().map(|p| format!("{:.1},{:.1}", p.x, p.y)).collect::<Vec<_>>().join(",")
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.cmd {
        Cmd::Detect { input, overlay } => {
            let img = load(&input)?;
            let view = RgbaView::new(img.width(), img.height(), img.as_raw()).ok_or("空の画像です")?;
            let det = auto_quad(&view);
            println!(
                "{}\t{}\tscore={:.3}\tcorners={}",
                input.display(),
                if det.found { "found" } else { "not-found" },
                det.score,
                fmt_quad(&det.quad)
            );
            if let Some(path) = overlay {
                let mut rgb = DynamicImage::ImageRgba8(img).to_rgb8();
                draw_quad(&mut rgb, &det.quad, if det.found { [0, 220, 80] } else { [240, 60, 60] });
                rgb.save(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            Ok(())
        }
        Cmd::Scan { inputs, output: out, filter, page, max_side, quality, rotate, corners } => {
            let manual = corners.as_deref().map(parse_corners).transpose()?;
            if manual.is_some() && inputs.len() != 1 {
                return Err("--corners は入力が 1 枚のときだけ使えます".into());
            }
            if rotate % 90 != 0 {
                return Err("--rotate は 0 / 90 / 180 / 270 のいずれかです".into());
            }
            let ext = out.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let is_pdf = ext == "pdf";
            if !is_pdf && !matches!(ext.as_str(), "jpg" | "jpeg") {
                return Err("出力ファイルの拡張子は .pdf か .jpg にしてください".into());
            }
            let opts = ScanOptions {
                max_side,
                filter: match filter {
                    FilterArg::Color => Filter::Color,
                    FilterArg::Original => Filter::Original,
                    FilterArg::Gray => Filter::Gray,
                    FilterArg::Bw => Filter::Bw,
                },
                rotation: ((rotate / 90) % 4) as u8,
                aspect: None,
            };
            let mut pages = Vec::new();
            for (i, path) in inputs.iter().enumerate() {
                let img = load(path)?;
                let view = RgbaView::new(img.width(), img.height(), img.as_raw()).ok_or("空の画像です")?;
                let quad = match manual {
                    Some(q) => q,
                    None => {
                        let det = auto_quad(&view);
                        if !det.found {
                            eprintln!("{}: 書類を検出できませんでした (画像全体を使います)", path.display());
                            Quad::from_rect(0.0, 0.0, img.width() as f64, img.height() as f64)
                        } else {
                            det.quad
                        }
                    }
                };
                let processed = process(&view, &quad, &opts);
                let (w, h) = processed.dimensions();
                eprintln!("{}: {}x{} corners={}", path.display(), w, h, fmt_quad(&quad));
                if is_pdf {
                    pages.push(PdfImage::from_processed(&processed, quality));
                } else {
                    let target = if inputs.len() == 1 {
                        out.clone()
                    } else {
                        let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("scan");
                        out.with_file_name(format!("{stem}-{:03}.{ext}", i + 1))
                    };
                    std::fs::write(&target, output::encode_jpeg(&processed, quality))
                        .map_err(|e| format!("{}: {e}", target.display()))?;
                    println!("{}", target.display());
                }
            }
            if is_pdf {
                let title = out.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let pdf = build_pdf(
                    &pages,
                    PageSize::from_key(match page {
                        PageArg::Fit => "fit",
                        PageArg::A4 => "a4",
                        PageArg::Letter => "letter",
                    }),
                    title,
                );
                std::fs::write(&out, pdf).map_err(|e| format!("{}: {e}", out.display()))?;
                println!("{}", out.display());
            }
            Ok(())
        }
    }
}

/// 四角形を太線で描く (確認用)。
fn draw_quad(img: &mut image::RgbImage, q: &Quad, color: [u8; 3]) {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let t = (w.max(h) / 300).max(2);
    for i in 0..4 {
        let (a, b) = q.side(i);
        let n = a.dist(b).ceil() as usize + 1;
        for k in 0..=n {
            let p = a.lerp(b, k as f64 / n as f64);
            for dy in -t..=t {
                for dx in -t..=t {
                    let (x, y) = (p.x as i64 + dx, p.y as i64 + dy);
                    if x >= 0 && y >= 0 && x < w && y < h {
                        img.put_pixel(x as u32, y as u32, image::Rgb(color));
                    }
                }
            }
        }
    }
}
