//! 小さな DOM ヘルパー。

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{Document, Element, Event, HtmlElement, Window};

pub fn window() -> Window {
    web_sys::window().expect("no window")
}

pub fn doc() -> Document {
    window().document().expect("no document")
}

/// id で要素を取得してキャストする (見つからなければ panic: HTML と Rust の不整合)。
pub fn el<T: JsCast>(id: &str) -> T {
    doc()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("element #{id} not found"))
        .dyn_into::<T>()
        .unwrap_or_else(|_| panic!("element #{id} has unexpected type"))
}

pub fn show(id: &str, visible: bool) {
    let e: HtmlElement = el(id);
    e.set_hidden(!visible);
}

pub fn set_text(id: &str, text: &str) {
    let e: Element = el(id);
    e.set_text_content(Some(text));
}

pub fn set_html(id: &str, html: &str) {
    let e: Element = el(id);
    e.set_inner_html(html);
}

/// 要素にイベントリスナーを登録する (アプリ存続中ずっと有効)。
pub fn on(id: &str, event: &str, f: impl FnMut(Event) + 'static) {
    let target: Element = el(id);
    on_target(&target, event, f);
}

pub fn on_target(target: &web_sys::EventTarget, event: &str, f: impl FnMut(Event) + 'static) {
    let cb = Closure::<dyn FnMut(Event)>::new(f);
    target.add_event_listener_with_callback(event, cb.as_ref().unchecked_ref()).expect("addEventListener");
    cb.forget();
}

pub fn set_timeout(ms: i32, f: impl FnOnce() + 'static) -> i32 {
    let cb = Closure::once_into_js(f);
    window().set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms).unwrap_or(0)
}

/// 非同期処理の中で UI を一度描画させるための待機。
pub async fn sleep(ms: i32) {
    let p = js_sys::Promise::new(&mut |resolve, _| {
        let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(p).await;
}

thread_local! {
    static TOAST_TIMER: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

pub fn toast(msg: &str, is_err: bool) {
    let t: HtmlElement = el("toast");
    t.set_text_content(Some(msg));
    let _ = t.class_list().toggle_with_force("err", is_err);
    t.set_hidden(false);
    let prev = TOAST_TIMER.with(|c| c.get());
    if prev != 0 {
        window().clear_timeout_with_handle(prev);
    }
    let id = set_timeout(if is_err { 4500 } else { 2500 }, || show("toast", false));
    TOAST_TIMER.with(|c| c.set(id));
}

pub fn now_ms() -> f64 {
    window().performance().map(|p| p.now()).unwrap_or(0.0)
}

/// 画面全体を覆う「処理中」表示。`None` で消す。
pub fn busy(msg: Option<&str>) {
    match msg {
        Some(m) => {
            set_text("busy-text", m);
            show("busy", true);
        }
        None => show("busy", false),
    }
}

/// 重い同期処理の前に呼び、直前の DOM 変更 (処理中表示など) を画面に反映させる。
pub async fn paint() {
    sleep(30).await;
}
