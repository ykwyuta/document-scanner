//! Document Scanner — WebAssembly フロントエンド (スマートフォン最適化)。
//!
//! HTML (web/index.html) は画面の骨組みだけを持ち、ロジックはすべて Rust で実装している。
//! 画像処理 (検出・補正・JPEG/PDF 生成) は `docscan-core`。

mod app;
mod camera;
mod dom;
mod editor;
mod imgio;
mod platform;

use dom::{doc, el, window};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

const VIEWS: [&str; 5] = ["home", "camera", "edit", "result", "pages"];

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();

    app::init();
    camera::init();
    editor::init();

    let backs = doc().query_selector_all("[data-go]").unwrap();
    for i in 0..backs.length() {
        let node: web_sys::Element = backs.item(i).unwrap().unchecked_into();
        let target = node.get_attribute("data-go").unwrap_or_else(|| "home".into());
        dom::on_target(&node, "click", move |_| go(&target));
    }
    dom::on_target(&window(), "hashchange", |_| show_view(&current_hash()));

    show_view(&current_hash());
}

fn current_hash() -> String {
    window().location().hash().unwrap_or_default().trim_start_matches('#').to_string()
}

/// 画面遷移 (ブラウザの戻るボタンでも戻れるよう hash を使う)。
pub(crate) fn go(view: &str) {
    if current_hash() == view {
        show_view(view);
    } else {
        let _ = window().location().set_hash(view);
    }
}

fn show_view(view: &str) {
    let mut view = if VIEWS.contains(&view) { view } else { "home" };
    // 状態の無い画面 (再読み込み直後など) はホームへ
    if (view == "edit" && !editor::is_open()) || (view == "result" && !app::has_current()) {
        view = "home";
    }
    for v in VIEWS {
        let e: web_sys::HtmlElement = el(&format!("view-{v}"));
        e.set_hidden(v != view);
    }
    if view != "camera" {
        camera::stop();
    }
    window().scroll_to_with_x_and_y(0.0, 0.0);
    match view {
        "camera" => camera::enter(),
        "edit" => editor::layout(),
        "result" => app::render_result(),
        "pages" => app::render_pages(),
        _ => app::update_home(),
    }
}
