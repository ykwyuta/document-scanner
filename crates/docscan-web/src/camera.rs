//! カメラ画面: プレビュー中に書類の四隅をリアルタイムに検出して表示し、シャッターで撮影する。

use crate::app::{self, Mode};
use crate::dom::{self, el, on, set_text, show};
use crate::imgio::{self, Source};
use crate::platform;
use docscan_core::{Detector, Point, Quad, RgbaView};
use js_sys::{Array, Object, Reflect};
use std::cell::RefCell;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Blob, CanvasRenderingContext2d, HtmlCanvasElement, HtmlElement, HtmlImageElement, HtmlVideoElement, MediaStream,
    MediaStreamTrack,
};

/// プレビュー解析の縮小サイズ (長辺 px)
const LIVE_SIZE: u32 = 360;
/// プレビュー解析の最小間隔 (ms)
const LIVE_INTERVAL: f64 = 80.0;
/// 自動シャッター: この時間 (ms) 書類が静止していたら撮影
const AUTO_STEADY_MS: f64 = 1200.0;

#[derive(Default)]
struct Cam {
    stream: Option<MediaStream>,
    image_capture: Option<JsValue>,
    running: bool,
    starting: bool,
    capturing: bool,
    torch: bool,
    wake: Option<JsValue>,
    /// 最後の解析時刻
    last_detect: f64,
    /// 平滑化した四隅 (動画の座標)
    quad: Option<Quad>,
    misses: u32,
    /// 自動シャッター用: 静止し始めた時刻
    steady_since: Option<f64>,
    /// 前回の撮影の後に書類が動いた (ページをめくった) か
    moved_since_capture: bool,
    last_capture: f64,
    /// 最後にプレビューへ反映した動画サイズ
    video_dims: (u32, u32),
}

type FrameCallback = Closure<dyn FnMut(f64)>;

thread_local! {
    static CAM: RefCell<Cam> = RefCell::new(Cam::default());
    static RAF: RefCell<Option<FrameCallback>> = const { RefCell::new(None) };
    static WORK: RefCell<Option<CanvasRenderingContext2d>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Cam) -> R) -> R {
    CAM.with(|c| f(&mut c.borrow_mut()))
}

pub fn init() {
    RAF.with(|r| *r.borrow_mut() = Some(Closure::<dyn FnMut(f64)>::new(|_t: f64| tick())));

    let canvas: HtmlCanvasElement = el("work-canvas");
    let opts = Object::new();
    let _ = Reflect::set(&opts, &"willReadFrequently".into(), &JsValue::TRUE);
    let ctx = canvas
        .get_context_with_context_options("2d", &opts)
        .ok()
        .flatten()
        .map(|c| c.unchecked_into::<CanvasRenderingContext2d>());
    WORK.with(|w| *w.borrow_mut() = ctx);

    on("shutter", "click", |_| {
        platform::unlock_audio();
        spawn_local(capture());
    });
    on("torch-btn", "click", |_| toggle_torch());
    on("auto-btn", "click", |_| {
        app::set_auto_shutter(!app::auto_shutter());
        update_auto_btn();
    });
    on("cam-pages", "click", |_| crate::go("pages"));
    on("cam-done", "click", |_| crate::go("pages"));
    update_auto_btn();
}

fn update_auto_btn() {
    let on = app::auto_shutter();
    set_text("auto-btn", if on { "自動: ON" } else { "自動: OFF" });
    let _ = el::<HtmlElement>("auto-btn").class_list().toggle_with_force("on", on);
    let _ = el::<HtmlElement>("shutter").class_list().toggle_with_force("auto", on);
    with(|c| c.steady_since = None);
}

/// カメラ画面を開いたとき。
pub fn enter() {
    let multi = app::mode() == Mode::Multi;
    set_text("cam-mode", if multi { "連続撮影 → PDF" } else { "1 枚撮影 → JPG" });
    refresh_pages_ui();
    spawn_local(start());
}

fn refresh_pages_ui() {
    let multi = app::mode() == Mode::Multi;
    let n = app::page_count();
    show("cam-pages", multi && n > 0);
    show("cam-done", multi && n > 0);
    set_text("cam-count", &n.to_string());
    if let Some(url) = app::last_thumb() {
        el::<HtmlImageElement>("cam-thumb-img").set_src(&url);
    }
}

/// 連続撮影でページが追加されたときの表示更新。
pub fn page_added(_thumb: &str, _count: usize) {
    refresh_pages_ui();
    let t: HtmlElement = el("cam-pages");
    let _ = t.class_list().remove_1("pop");
    let _ = t.offset_width(); // アニメーションをやり直すためにリフローさせる
    let _ = t.class_list().add_1("pop");
}

async fn start() {
    if with(|c| c.running || c.starting) {
        return;
    }
    with(|c| c.starting = true);
    show("cam-placeholder", true);
    set_text("cam-placeholder", "カメラを起動しています…");
    let result = open_stream().await;
    with(|c| c.starting = false);
    // 起動中に画面を離れた場合
    if el::<HtmlElement>("view-camera").hidden() {
        if let Ok(s) = result {
            stop_tracks(&s);
        }
        return;
    }
    let stream = match result {
        Ok(s) => s,
        Err(msg) => {
            set_text("cam-placeholder", &msg);
            dom::toast(&msg, true);
            return;
        }
    };
    let video: HtmlVideoElement = el("video");
    video.set_src_object(Some(&stream));
    if let Ok(p) = video.play() {
        let _ = JsFuture::from(p).await;
    }

    let track = video_track(&stream);
    let mut has_torch = false;
    let mut image_capture = None;
    if let Some(track) = &track {
        // 連続オートフォーカス (対応端末のみ)
        let adv = Object::new();
        let _ = Reflect::set(&adv, &"focusMode".into(), &"continuous".into());
        let c = Object::new();
        let _ = Reflect::set(&c, &"advanced".into(), &Array::of1(&adv));
        if let Ok(p) = platform::call(track, "applyConstraints", &[c.into()])
            && let Ok(p) = p.dyn_into::<js_sys::Promise>()
        {
            let _ = JsFuture::from(p).await;
        }
        let caps = platform::call(track, "getCapabilities", &[]).ok();
        has_torch = caps.as_ref().and_then(|c| platform::get_prop(c, "torch")).is_some_and(|v| v.is_truthy());
        // 静止画撮影 API (Android の Chrome など)
        if let Some(ctor) = platform::get_prop(&dom::window().into(), "ImageCapture")
            && let Ok(ctor) = ctor.dyn_into::<js_sys::Function>()
        {
            image_capture = Reflect::construct(&ctor, &Array::of1(track)).ok();
        }
    }
    show("torch-btn", has_torch);
    let _ = el::<HtmlElement>("torch-btn").class_list().remove_1("on");
    show("cam-placeholder", false);
    with(|c| {
        c.stream = Some(stream);
        c.image_capture = image_capture;
        c.running = true;
        c.torch = false;
        c.quad = None;
        c.misses = 0;
        c.steady_since = None;
        c.moved_since_capture = true;
        c.video_dims = (0, 0);
    });
    spawn_local(async {
        let w = platform::request_wake_lock().await;
        with(|c| c.wake = w);
    });
    request_frame();
}

async fn open_stream() -> Result<MediaStream, String> {
    let devices = dom::window()
        .navigator()
        .media_devices()
        .map_err(|_| "このブラウザはカメラに対応していません (HTTPS で開いているか確認してください)".to_string())?;
    let ideal = |v: JsValue| {
        let o = Object::new();
        let _ = Reflect::set(&o, &"ideal".into(), &v);
        o
    };
    // 静止画撮影 API が無い端末 (iOS など) は動画のフレームをそのまま使うので、なるべく高解像度にする
    let has_ic = platform::get_prop(&dom::window().into(), "ImageCapture").is_some() && app::hires();
    let (w, h) = if has_ic { (1920, 1080) } else { (3840, 2160) };
    let video = Object::new();
    let _ = Reflect::set(&video, &"facingMode".into(), &ideal("environment".into()));
    let _ = Reflect::set(&video, &"width".into(), &ideal(w.into()));
    let _ = Reflect::set(&video, &"height".into(), &ideal(h.into()));
    let constraints = web_sys::MediaStreamConstraints::new();
    constraints.set_video(&video);
    constraints.set_audio(&JsValue::FALSE);
    let p = devices.get_user_media_with_constraints(&constraints).map_err(|e| platform::err_text(&e))?;
    match JsFuture::from(p).await {
        Ok(s) => Ok(s.unchecked_into()),
        Err(e) => {
            let t = platform::err_text(&e);
            Err(if t.starts_with("NotAllowedError") {
                "カメラの使用が許可されていません。ブラウザの設定でカメラを許可してください。".into()
            } else if t.starts_with("NotFoundError") {
                "カメラが見つかりません".into()
            } else {
                format!("カメラを起動できません: {t}")
            })
        }
    }
}

fn video_track(stream: &MediaStream) -> Option<MediaStreamTrack> {
    stream.get_video_tracks().get(0).dyn_into::<MediaStreamTrack>().ok()
}

fn stop_tracks(stream: &MediaStream) {
    for t in stream.get_tracks().iter() {
        if let Ok(t) = t.dyn_into::<MediaStreamTrack>() {
            t.stop();
        }
    }
}

pub fn stop() {
    let (stream, wake) = with(|c| {
        c.running = false;
        c.image_capture = None;
        (c.stream.take(), c.wake.take())
    });
    if let Some(stream) = stream {
        stop_tracks(&stream);
        el::<HtmlVideoElement>("video").set_src_object(None);
    }
    platform::release_wake_lock(wake);
    show("torch-btn", false);
}

fn toggle_torch() {
    let Some(track) = with(|c| c.stream.as_ref().and_then(video_track)) else { return };
    let on = with(|c| {
        c.torch = !c.torch;
        c.torch
    });
    let adv = Object::new();
    let _ = Reflect::set(&adv, &"torch".into(), &JsValue::from_bool(on));
    let c = Object::new();
    let _ = Reflect::set(&c, &"advanced".into(), &Array::of1(&adv));
    let _ = platform::call(&track, "applyConstraints", &[c.into()]);
    let _ = el::<HtmlElement>("torch-btn").class_list().toggle_with_force("on", on);
}

fn request_frame() {
    RAF.with(|r| {
        if let Some(cb) = r.borrow().as_ref() {
            let _ = dom::window().request_animation_frame(cb.as_ref().unchecked_ref());
        }
    });
}

/// 毎フレーム: 一定間隔で縮小画像から四隅を検出し、プレビューに重ねて描く。
fn tick() {
    if !with(|c| c.running) {
        return;
    }
    let video: HtmlVideoElement = el("video");
    let (vw, vh) = (video.video_width(), video.video_height());
    let now = dom::now_ms();
    if video.ready_state() >= 2 && vw > 0 && vh > 0 {
        if with(|c| c.video_dims) != (vw, vh) {
            with(|c| c.video_dims = (vw, vh));
            let stage: HtmlElement = el("cam-stage");
            let _ = stage.style().set_property("aspect-ratio", &format!("{vw} / {vh}"));
        }
        if now - with(|c| c.last_detect) >= LIVE_INTERVAL && !with(|c| c.capturing) {
            with(|c| c.last_detect = now);
            live_detect(&video, vw, vh, now);
        }
    }
    request_frame();
}

fn live_detect(video: &HtmlVideoElement, vw: u32, vh: u32, now: f64) {
    let k = LIVE_SIZE as f64 / vw.max(vh) as f64;
    let (sw, sh) = (((vw as f64 * k).round() as u32).max(1), ((vh as f64 * k).round() as u32).max(1));
    let frame = WORK.with(|w| {
        let w = w.borrow();
        let ctx = w.as_ref()?;
        let canvas = ctx.canvas()?;
        if canvas.width() != sw || canvas.height() != sh {
            canvas.set_width(sw);
            canvas.set_height(sh);
        }
        ctx.draw_image_with_html_video_element_and_dw_and_dh(video, 0.0, 0.0, sw as f64, sh as f64).ok()?;
        Some(ctx.get_image_data(0.0, 0.0, sw as f64, sh as f64).ok()?.data().0)
    });
    let Some(rgba) = frame else { return };
    let Some(view) = RgbaView::new(sw, sh, &rgba) else { return };
    let det = Detector { work_size: LIVE_SIZE, ..Default::default() }.detect(&view);
    let (sx, sy) = (vw as f64 / sw as f64, vh as f64 / sh as f64);
    let found = det.found.then(|| Quad(det.quad.0.map(|p| Point::new(p.x * sx, p.y * sy))));
    let diag = (vw as f64).hypot(vh as f64);

    let shoot = with(|c| {
        match (found, c.quad) {
            (Some(q), Some(prev)) => {
                let d = q.max_corner_dist(&prev);
                if d < 0.06 * diag {
                    // 近ければなめらかに追従
                    let a = if d < 0.01 * diag { 0.3 } else { 0.6 };
                    c.quad = Some(Quad(std::array::from_fn(|i| prev.0[i].lerp(q.0[i], a))));
                } else {
                    c.quad = Some(q);
                }
                c.misses = 0;
                if d < 0.015 * diag {
                    c.steady_since.get_or_insert(now);
                } else {
                    c.steady_since = None;
                    if d > 0.03 * diag {
                        c.moved_since_capture = true;
                    }
                }
            }
            (Some(q), None) => {
                c.quad = Some(q);
                c.misses = 0;
                c.steady_since = None;
            }
            (None, _) => {
                c.misses += 1;
                c.steady_since = None;
                c.moved_since_capture = true;
                if c.misses > 4 {
                    c.quad = None;
                }
            }
        }
        app::auto_shutter()
            && c.moved_since_capture
            && !c.capturing
            && now - c.last_capture > 1500.0
            && c.steady_since.is_some_and(|t| now - t >= AUTO_STEADY_MS)
    });
    draw_overlay(vw, vh, now);
    if shoot {
        spawn_local(capture());
    }
}

fn draw_overlay(vw: u32, vh: u32, now: f64) {
    let canvas: HtmlCanvasElement = el("cam-overlay");
    let (cw, ch) = (canvas.client_width() as f64, canvas.client_height() as f64);
    if cw <= 0.0 || ch <= 0.0 {
        return;
    }
    let dpr = dom::window().device_pixel_ratio().max(1.0);
    let (pw, ph) = ((cw * dpr).round() as u32, (ch * dpr).round() as u32);
    if canvas.width() != pw || canvas.height() != ph {
        canvas.set_width(pw);
        canvas.set_height(ph);
    }
    let Some(ctx) = imgio::ctx2d(&canvas) else { return };
    let _ = ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
    ctx.clear_rect(0.0, 0.0, cw, ch);
    // object-fit: contain と同じ写像
    let k = (cw / vw as f64).min(ch / vh as f64);
    let (ox, oy) = ((cw - vw as f64 * k) / 2.0, (ch - vh as f64 * k) / 2.0);
    let (quad, steady, auto) = with(|c| (c.quad, c.steady_since, app::auto_shutter()));
    let hint: HtmlElement = el("cam-hint");
    match quad {
        Some(q) => {
            let pts: Vec<Point> = q.0.iter().map(|p| Point::new(ox + p.x * k, oy + p.y * k)).collect();
            ctx.begin_path();
            ctx.move_to(pts[0].x, pts[0].y);
            for p in &pts[1..] {
                ctx.line_to(p.x, p.y);
            }
            ctx.close_path();
            ctx.set_fill_style_str("rgba(34, 197, 94, 0.18)");
            ctx.fill();
            ctx.set_line_width(3.0);
            ctx.set_stroke_style_str("#22c55e");
            ctx.stroke();
            for p in &pts {
                ctx.begin_path();
                let _ = ctx.arc(p.x, p.y, 6.0, 0.0, std::f64::consts::TAU);
                ctx.set_fill_style_str("#ffffff");
                ctx.fill();
            }
            let msg = match (auto, steady) {
                (true, Some(t)) => {
                    let left = ((AUTO_STEADY_MS - (now - t)) / 1000.0).max(0.0);
                    format!("そのまま… {left:.1} 秒")
                }
                (true, None) => "書類を検出しました — 動かさずに待つと自動で撮影".to_string(),
                _ => "書類を検出しました — シャッターを押してください".to_string(),
            };
            hint.set_text_content(Some(&msg));
            let _ = hint.class_list().add_1("ok");
        }
        None => {
            hint.set_text_content(Some("書類を枠に入れてください (検出できなくても撮影できます)"));
            let _ = hint.class_list().remove_1("ok");
        }
    }
}

/// シャッター: 静止画 (または動画のフレーム) を取り込み、四隅の検出・補正へ進む。
pub async fn capture() {
    if with(|c| !c.running || c.capturing) {
        return;
    }
    with(|c| {
        c.capturing = true;
        c.last_capture = dom::now_ms();
        c.moved_since_capture = false;
        c.steady_since = None;
    });
    el::<web_sys::HtmlButtonElement>("shutter").set_disabled(true);
    // シャッターの演出
    show("cam-flash", false);
    let flash: HtmlElement = el("cam-flash");
    let _ = flash.offset_width();
    show("cam-flash", true);
    dom::set_timeout(400, || show("cam-flash", false));
    platform::vibrate(&[30]);
    platform::beep(1400.0, 60.0);

    let result = grab().await;
    match result {
        Ok((src, blob, from_video)) => {
            let live = if from_video { with(|c| c.quad) } else { None };
            app::on_captured(src, blob, live).await;
        }
        Err(e) => dom::toast(&format!("撮影できませんでした: {e}"), true),
    }
    with(|c| c.capturing = false);
    el::<web_sys::HtmlButtonElement>("shutter").set_disabled(false);
}

/// 画像を取り込む。戻り値の bool は動画のフレームから取り込んだか (プレビューと同じ座標系)。
async fn grab() -> Result<(Source, Blob, bool), String> {
    if app::hires()
        && let Some(ic) = with(|c| c.image_capture.clone())
        && let Some(blob) = take_photo(&ic).await
    {
        // デコードできなければ動画のフレームで代用する
        if let Ok(src) = imgio::decode_blob(&blob).await {
            return Ok((src, blob, false));
        }
    }
    let video: HtmlVideoElement = el("video");
    let (vw, vh) = (video.video_width(), video.video_height());
    if vw == 0 || vh == 0 {
        return Err("カメラの映像がありません".into());
    }
    let canvas = imgio::cap_canvas();
    canvas.set_width(vw);
    canvas.set_height(vh);
    let ctx = imgio::ctx2d(&canvas).ok_or("Canvas を使えません")?;
    ctx.draw_image_with_html_video_element(&video, 0.0, 0.0).map_err(|e| platform::err_text(&e))?;
    let src = imgio::read_canvas(&canvas).ok_or("画像を読み出せませんでした")?;
    let blob = imgio::canvas_to_jpeg(&canvas, 0.92).await?;
    canvas.set_width(1);
    canvas.set_height(1);
    Ok((src, blob, true))
}

/// ImageCapture.takePhoto() (失敗・タイムアウト時は None)。
async fn take_photo(ic: &JsValue) -> Option<Blob> {
    let p: js_sys::Promise = platform::call(ic, "takePhoto", &[]).ok()?.dyn_into().ok()?;
    let timeout = js_sys::Promise::new(&mut |resolve, _| {
        let _ = dom::window().set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 5000);
    });
    let v = JsFuture::from(js_sys::Promise::race(&Array::of2(&p, &timeout))).await.ok()?;
    v.dyn_into::<Blob>().ok().filter(|b| b.size() > 0.0)
}
