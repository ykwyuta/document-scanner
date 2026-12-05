//! 四隅の調整画面。角 (または辺の中央) のハンドルをドラッグし、拡大鏡で位置を合わせる。

use crate::app::{self, EditTarget};
use crate::dom::{self, el, on};
use crate::imgio::{self, Source};
use docscan_core::{Line, Point, Quad};
use std::cell::RefCell;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{CanvasRenderingContext2d, CanvasWindingRule, HtmlCanvasElement, HtmlElement, PointerEvent};

/// 画像の周りの余白 (CSS px)。画像の端にある角もつかめるようにする
const PAD: f64 = 18.0;
const LOUPE: f64 = 140.0;
const ZOOM: f64 = 3.0;

#[derive(Clone, Copy, PartialEq)]
enum Handle {
    Corner(usize),
    /// 辺 i (角 i → 角 i+1)
    Side(usize),
}

struct Drag {
    handle: Handle,
    pointer: i32,
    start_ptr: Point,
    start_quad: Quad,
}

struct Edit {
    target: EditTarget,
    w: f64,
    h: f64,
    quad: Quad,
    auto: Option<Quad>,
    /// 表示倍率 (CSS px / 画像 px)
    k: f64,
    dpr: f64,
    drag: Option<Drag>,
}

thread_local! {
    static ED: RefCell<Option<Edit>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Edit) -> R) -> Option<R> {
    ED.with(|e| e.borrow_mut().as_mut().map(f))
}

pub fn is_open() -> bool {
    ED.with(|e| e.borrow().is_some())
}

pub fn init() {
    let ov: HtmlElement = el("edit-overlay");
    dom::on_target(&ov, "pointerdown", |e| pointer_down(e.unchecked_ref()));
    dom::on_target(&ov, "pointermove", |e| pointer_move(e.unchecked_ref()));
    dom::on_target(&ov, "pointerup", |e| pointer_up(e.unchecked_ref()));
    dom::on_target(&ov, "pointercancel", |e| pointer_up(e.unchecked_ref()));
    dom::on_target(&dom::window(), "resize", |_| {
        if is_open() && !el::<HtmlElement>("view-edit").hidden() {
            layout();
        }
    });

    on("edit-auto", "click", |_| {
        let auto = with(|e| e.auto).flatten();
        match auto {
            Some(q) => {
                with(|e| e.quad = q);
                draw();
            }
            None => dom::toast("書類を検出できませんでした。四隅を手で合わせてください", true),
        }
    });
    on("edit-full", "click", |_| {
        with(|e| e.quad = Quad::from_rect(0.0, 0.0, e.w, e.h));
        draw();
    });
    on("edit-cancel", "click", |_| {
        if let Some(t) = with(|e| e.target) {
            app::cancel_edit(t);
        }
    });
    on("edit-ok", "click", |_| {
        let Some((target, quad)) = with(|e| (e.target, e.quad)) else { return };
        if !quad.is_convex() {
            dom::toast("四隅がねじれています。角の位置を確認してください", true);
            return;
        }
        spawn_local(app::commit_edit(target, quad));
    });
}

/// 画像と初期の四隅で調整画面を準備する (表示は `crate::go("edit")` で)。
pub fn open(src: &Source, target: EditTarget, quad: Quad, auto: Option<Quad>) {
    let canvas: HtmlCanvasElement = el("edit-img");
    if let Err(e) = imgio::put_rgba(&canvas, src) {
        dom::toast(&e, true);
    }
    let dpr = dom::window().device_pixel_ratio().max(1.0);
    ED.with(|e| {
        *e.borrow_mut() =
            Some(Edit { target, w: src.width as f64, h: src.height as f64, quad, auto, k: 1.0, dpr, drag: None })
    });
    dom::set_text("edit-cancel", if target == EditTarget::New { "撮り直す" } else { "キャンセル" });
    dom::set_text(
        "edit-hint",
        if auto.is_some() {
            "● をドラッグして書類の四隅に合わせてください (辺の中央の ● で辺ごと移動)"
        } else {
            "書類を自動検出できませんでした。● をドラッグして四隅に合わせてください"
        },
    );
}

/// 画面に収まるよう表示サイズを決めて描き直す (表示時・画面回転時)。
pub fn layout() {
    let Some((w, h)) = with(|e| (e.w, e.h)) else { return };
    let wrap: HtmlElement = el("edit-wrap");
    let avail_w = (wrap.client_width() as f64 - 2.0 * PAD).max(100.0);
    let inner_h = dom::window().inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(700.0);
    let avail_h = (inner_h - 290.0).max(220.0);
    let k = (avail_w / w).min(avail_h / h);
    let (cw, ch) = (w * k, h * k);
    let dpr = dom::window().device_pixel_ratio().max(1.0);
    with(|e| {
        e.k = k;
        e.dpr = dpr;
    });

    let stage: HtmlElement = el("edit-stage");
    let _ = stage.style().set_property("width", &format!("{}px", cw + 2.0 * PAD));
    let _ = stage.style().set_property("height", &format!("{}px", ch + 2.0 * PAD));
    let img: HtmlElement = el("edit-img");
    let st = img.style();
    let _ = st.set_property("width", &format!("{cw}px"));
    let _ = st.set_property("height", &format!("{ch}px"));
    let _ = st.set_property("margin", &format!("{PAD}px"));
    let ov: HtmlCanvasElement = el("edit-overlay");
    ov.set_width(((cw + 2.0 * PAD) * dpr).round() as u32);
    ov.set_height(((ch + 2.0 * PAD) * dpr).round() as u32);
    let st = ov.style();
    let _ = st.set_property("left", "0");
    let _ = st.set_property("top", "0");
    let _ = st.set_property("width", &format!("{}px", cw + 2.0 * PAD));
    let _ = st.set_property("height", &format!("{}px", ch + 2.0 * PAD));
    let loupe: HtmlCanvasElement = el("loupe");
    loupe.set_width((LOUPE * dpr).round() as u32);
    loupe.set_height((LOUPE * dpr).round() as u32);
    draw();
}

fn to_css(e: &Edit, p: Point) -> Point {
    Point::new(PAD + p.x * e.k, PAD + p.y * e.k)
}

fn to_img(e: &Edit, x: f64, y: f64) -> Point {
    Point::new((x - PAD) / e.k, (y - PAD) / e.k)
}

fn mid(q: &Quad, i: usize) -> Point {
    let (a, b) = q.side(i);
    a.lerp(b, 0.5)
}

fn ctx_of(c: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    imgio::ctx2d(c)
}

/// 四角形と操作ハンドルを描く。
fn draw() {
    let ov: HtmlCanvasElement = el("edit-overlay");
    let Some(ctx) = ctx_of(&ov) else { return };
    with(|e| {
        let (cw, ch) = (e.w * e.k, e.h * e.k);
        let _ = ctx.set_transform(e.dpr, 0.0, 0.0, e.dpr, 0.0, 0.0);
        ctx.clear_rect(0.0, 0.0, cw + 2.0 * PAD, ch + 2.0 * PAD);
        let pts: Vec<Point> = e.quad.0.iter().map(|&p| to_css(e, p)).collect();
        let ok = e.quad.is_convex();

        // 四角形の外側を暗くする
        ctx.begin_path();
        ctx.rect(PAD, PAD, cw, ch);
        ctx.move_to(pts[0].x, pts[0].y);
        for p in &pts[1..] {
            ctx.line_to(p.x, p.y);
        }
        ctx.close_path();
        ctx.set_fill_style_str("rgba(2, 6, 23, 0.55)");
        ctx.fill_with_canvas_winding_rule(CanvasWindingRule::Evenodd);

        // 辺
        ctx.begin_path();
        ctx.move_to(pts[0].x, pts[0].y);
        for p in &pts[1..] {
            ctx.line_to(p.x, p.y);
        }
        ctx.close_path();
        ctx.set_line_width(2.5);
        ctx.set_stroke_style_str(if ok { "#22c55e" } else { "#f87171" });
        ctx.stroke();

        let active = e.drag.as_ref().map(|d| d.handle);
        // 辺の中央のハンドル
        for i in 0..4 {
            let m = to_css(e, mid(&e.quad, i));
            let on = active == Some(Handle::Side(i));
            circle(&ctx, m, if on { 11.0 } else { 8.0 }, "rgba(255,255,255,0.85)", "#16a34a");
        }
        // 角のハンドル
        for (i, p) in pts.iter().enumerate() {
            let on = active == Some(Handle::Corner(i));
            circle(&ctx, *p, if on { 17.0 } else { 13.0 }, "rgba(34,197,94,0.35)", "#ffffff");
            circle(&ctx, *p, 2.5, "#ffffff", "#ffffff");
        }
    });
}

fn circle(ctx: &CanvasRenderingContext2d, p: Point, r: f64, fill: &str, stroke: &str) {
    ctx.begin_path();
    let _ = ctx.arc(p.x, p.y, r, 0.0, std::f64::consts::TAU);
    ctx.set_fill_style_str(fill);
    ctx.fill();
    ctx.set_line_width(2.5);
    ctx.set_stroke_style_str(stroke);
    ctx.stroke();
}

fn pointer_down(ev: &PointerEvent) {
    let (x, y) = (ev.offset_x() as f64, ev.offset_y() as f64);
    let hit = with(|e| {
        let p = Point::new(x, y);
        let corner = (0..4)
            .map(|i| (i, to_css(e, e.quad.0[i]).dist(p)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|c| c.1 < 44.0)
            .map(|c| Handle::Corner(c.0));
        let side = || {
            (0..4)
                .map(|i| (i, to_css(e, mid(&e.quad, i)).dist(p)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|c| c.1 < 34.0)
                .map(|c| Handle::Side(c.0))
        };
        let handle = corner.or_else(side)?;
        e.drag = Some(Drag { handle, pointer: ev.pointer_id(), start_ptr: to_img(e, x, y), start_quad: e.quad });
        Some(())
    })
    .flatten();
    if hit.is_some() {
        ev.prevent_default();
        let ov: HtmlElement = el("edit-overlay");
        let _ = ov.set_pointer_capture(ev.pointer_id());
        draw();
        draw_loupe();
    }
}

fn pointer_move(ev: &PointerEvent) {
    let (x, y) = (ev.offset_x() as f64, ev.offset_y() as f64);
    let moved = with(|e| {
        let d = e.drag.as_ref().filter(|d| d.pointer == ev.pointer_id())?;
        let cur = to_img(e, x, y);
        let delta = cur - d.start_ptr;
        let mut q = d.start_quad;
        let clamp = |p: Point| Point::new(p.x.clamp(0.0, e.w), p.y.clamp(0.0, e.h));
        match d.handle {
            Handle::Corner(i) => q.0[i] = clamp(q.0[i] + delta),
            Handle::Side(i) => {
                // 辺に垂直な方向にだけ平行移動し、両端は隣の辺に沿って動かす
                let (a, b) = d.start_quad.side(i);
                let line = Line::through(a, b);
                let shift = line.n * delta.dot(line.n);
                let moved = Line { n: line.n, c: line.c + delta.dot(line.n) };
                let j = (i + 1) % 4;
                let prev = Line::through(d.start_quad.0[(i + 3) % 4], a);
                let next = Line::through(b, d.start_quad.0[(j + 1) % 4]);
                q.0[i] =
                    clamp(moved.intersect(&prev).filter(|p| p.dist(a) < 4.0 * shift.len() + 1.0).unwrap_or(a + shift));
                q.0[j] =
                    clamp(moved.intersect(&next).filter(|p| p.dist(b) < 4.0 * shift.len() + 1.0).unwrap_or(b + shift));
            }
        }
        e.quad = q;
        Some(())
    })
    .flatten();
    if moved.is_some() {
        ev.prevent_default();
        draw();
        draw_loupe();
    }
}

fn pointer_up(ev: &PointerEvent) {
    let ended = with(|e| {
        if e.drag.as_ref().is_some_and(|d| d.pointer == ev.pointer_id()) {
            e.drag = None;
            true
        } else {
            false
        }
    });
    if ended == Some(true) {
        dom::show("loupe", false);
        draw();
    }
}

/// ドラッグ中の点の周りを拡大して表示する (指で隠れる部分を確認できるように)。
fn draw_loupe() {
    let loupe: HtmlCanvasElement = el("loupe");
    let img: HtmlCanvasElement = el("edit-img");
    let Some(ctx) = ctx_of(&loupe) else { return };
    let info = with(|e| {
        let d = e.drag.as_ref()?;
        let center = match d.handle {
            Handle::Corner(i) => e.quad.0[i],
            Handle::Side(i) => mid(&e.quad, i),
        };
        Some((center, e.k, e.dpr, e.quad, to_css(e, center), e.w * e.k + 2.0 * PAD))
    })
    .flatten();
    let Some((center, k, dpr, quad, css, stage_w)) = info else { return };

    // 指の近くを避けて左上か右上に出す
    let left = if css.x < LOUPE + 40.0 && css.y < LOUPE + 60.0 { stage_w - LOUPE - 8.0 } else { 8.0 };
    let st = loupe.style();
    let _ = st.set_property("left", &format!("{left}px"));
    let _ = st.set_property("top", "8px");
    loupe.set_hidden(false);

    let scale = k * ZOOM; // 拡大鏡の CSS px / 画像 px
    let half = LOUPE / 2.0 / scale;
    let _ = ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
    ctx.set_fill_style_str("#000");
    ctx.fill_rect(0.0, 0.0, LOUPE, LOUPE);
    ctx.set_image_smoothing_enabled(scale < 1.5);
    let _ = ctx.draw_image_with_html_canvas_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
        &img,
        center.x - half,
        center.y - half,
        2.0 * half,
        2.0 * half,
        0.0,
        0.0,
        LOUPE,
        LOUPE,
    );
    let tr = |p: Point| Point::new((p.x - center.x) * scale + LOUPE / 2.0, (p.y - center.y) * scale + LOUPE / 2.0);
    ctx.begin_path();
    let p0 = tr(quad.0[0]);
    ctx.move_to(p0.x, p0.y);
    for p in &quad.0[1..] {
        let p = tr(*p);
        ctx.line_to(p.x, p.y);
    }
    ctx.close_path();
    ctx.set_line_width(1.5);
    ctx.set_stroke_style_str("#22c55e");
    ctx.stroke();
    // 十字線
    ctx.begin_path();
    let c = LOUPE / 2.0;
    ctx.move_to(c - 12.0, c);
    ctx.line_to(c + 12.0, c);
    ctx.move_to(c, c - 12.0);
    ctx.line_to(c, c + 12.0);
    ctx.set_line_width(1.5);
    ctx.set_stroke_style_str("#ffffff");
    ctx.stroke();
}
