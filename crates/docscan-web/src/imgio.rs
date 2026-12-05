//! 画像の読み込み・書き出し (ブラウザの画像デコーダ / Canvas を利用)。

use crate::dom::el;
use crate::platform;
use js_sys::Promise;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};

/// 読み込む画像の長辺の上限 (px)。これより大きな写真は縮小してメモリを節約する。
pub const MAX_SOURCE_SIDE: u32 = 4000;

/// 撮影・読み込みした元画像 (RGBA)。
pub struct Source {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Source {
    pub fn view(&self) -> docscan_core::RgbaView<'_> {
        docscan_core::RgbaView::new(self.width, self.height, &self.rgba).expect("valid source")
    }
}

pub fn ctx2d(canvas: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    canvas.get_context("2d").ok().flatten().map(|c| c.unchecked_into())
}

/// 作業用キャンバス (表示しない)。読み出し用に `willReadFrequently` を付けて初期化する。
pub fn cap_canvas() -> HtmlCanvasElement {
    let c: HtmlCanvasElement = el("cap-canvas");
    if c.get_attribute("data-init").is_none() {
        let opts = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&opts, &"willReadFrequently".into(), &JsValue::TRUE);
        let _ = c.get_context_with_context_options("2d", &opts);
        let _ = c.set_attribute("data-init", "1");
    }
    c
}

/// キャンバスの内容を RGBA で読み出す。
pub fn read_canvas(canvas: &HtmlCanvasElement) -> Option<Source> {
    let (w, h) = (canvas.width(), canvas.height());
    let img = ctx2d(canvas)?.get_image_data(0.0, 0.0, w as f64, h as f64).ok()?;
    Some(Source { width: w, height: h, rgba: img.data().0 })
}

/// Blob (JPEG / PNG / HEIC など、ブラウザが表示できる画像) をデコードする。
/// EXIF の向きはブラウザが適用する。長辺が `MAX_SOURCE_SIDE` を超える場合は縮小する。
pub async fn decode_blob(blob: &Blob) -> Result<Source, String> {
    let url = web_sys::Url::create_object_url_with_blob(blob).map_err(|e| platform::err_text(&e))?;
    let img = HtmlImageElement::new().map_err(|e| platform::err_text(&e))?;
    img.set_src(&url);
    let decoded = JsFuture::from(img.decode()).await;
    platform::revoke_url(&url);
    decoded.map_err(|_| "画像を読み込めませんでした (対応していない形式の可能性があります)".to_string())?;
    let (nw, nh) = (img.natural_width(), img.natural_height());
    if nw == 0 || nh == 0 {
        return Err("画像の大きさが 0 です".into());
    }
    let k = (MAX_SOURCE_SIDE as f64 / nw.max(nh) as f64).min(1.0);
    let (w, h) = (((nw as f64 * k).round() as u32).max(1), ((nh as f64 * k).round() as u32).max(1));
    let canvas = cap_canvas();
    canvas.set_width(w);
    canvas.set_height(h);
    let ctx = ctx2d(&canvas).ok_or("Canvas を使えません")?;
    ctx.draw_image_with_html_image_element_and_dw_and_dh(&img, 0.0, 0.0, w as f64, h as f64)
        .map_err(|e| platform::err_text(&e))?;
    let src = read_canvas(&canvas).ok_or("画像を読み出せませんでした")?;
    // 大きなキャンバスのメモリを解放
    canvas.set_width(1);
    canvas.set_height(1);
    Ok(src)
}

/// キャンバスの内容を JPEG の Blob にする (ブラウザのエンコーダを使うので高速)。
pub async fn canvas_to_jpeg(canvas: &HtmlCanvasElement, quality: f64) -> Result<Blob, String> {
    let canvas = canvas.clone();
    let p = Promise::new(&mut |resolve, reject| {
        let cb = Closure::once_into_js(move |b: JsValue| {
            if b.is_null() {
                let _ = reject.call1(&JsValue::NULL, &JsValue::from_str("toBlob failed"));
            } else {
                let _ = resolve.call1(&JsValue::NULL, &b);
            }
        });
        let _ = canvas.to_blob_with_type_and_encoder_options(cb.unchecked_ref(), "image/jpeg", &quality.into());
    });
    JsFuture::from(p).await.map(|b| b.unchecked_into()).map_err(|e| platform::err_text(&e))
}

/// キャンバスの大きさを画像に合わせて RGBA を描く。
pub fn put_rgba(canvas: &HtmlCanvasElement, src: &Source) -> Result<(), String> {
    canvas.set_width(src.width);
    canvas.set_height(src.height);
    let ctx = ctx2d(canvas).ok_or("Canvas を使えません")?;
    let data =
        web_sys::ImageData::new_with_u8_clamped_array_and_sh(wasm_bindgen::Clamped(&src.rgba), src.width, src.height)
            .map_err(|e| platform::err_text(&e))?;
    ctx.put_image_data(&data, 0.0, 0.0).map_err(|e| platform::err_text(&e))
}
