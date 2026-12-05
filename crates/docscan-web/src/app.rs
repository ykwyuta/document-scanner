//! アプリの状態 (設定・撮影済みページ) と、補正結果・ページ一覧・保存の画面。

use crate::dom::{self, el, on, set_text, show};
use crate::imgio::{self, Source};
use crate::{camera, editor, platform};
use docscan_core::output::{encode_jpeg, thumbnail};
use docscan_core::{
    Filter, PageSize, PdfImage, Processed, Quad, RgbImage, ScanOptions, auto_quad, build_pdf, finish, rectify,
};
use std::cell::RefCell;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Blob, HtmlElement, HtmlImageElement, HtmlInputElement, HtmlSelectElement};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 1 枚撮影 → JPG
    Single,
    /// 連続撮影 → PDF
    Multi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Small,
    Std,
    High,
}

impl Quality {
    fn key(self) -> &'static str {
        match self {
            Quality::Small => "small",
            Quality::Std => "std",
            Quality::High => "high",
        }
    }
    fn from_key(s: &str) -> Quality {
        match s {
            "small" => Quality::Small,
            "high" => Quality::High,
            _ => Quality::Std,
        }
    }
    fn max_side(self) -> u32 {
        match self {
            Quality::Small => 1400,
            Quality::Std => 2000,
            Quality::High => 3200,
        }
    }
    fn jpeg(self) -> u8 {
        match self {
            Quality::Small => 75,
            Quality::Std => 85,
            Quality::High => 92,
        }
    }
}

pub struct Settings {
    pub mode: Mode,
    pub filter: Filter,
    pub quality: Quality,
    pub page: PageSize,
    /// 連続撮影でも 1 枚ごとに四隅を確認する
    pub confirm: bool,
    /// ImageCapture (静止画撮影) を使う
    pub hires: bool,
    /// 静止したら自動でシャッター
    pub auto: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Single,
            filter: Filter::Color,
            quality: Quality::Std,
            page: PageSize::Fit,
            confirm: false,
            hires: true,
            auto: false,
        }
    }
}

/// 補正済みの 1 ページ。
pub struct Page {
    pub id: u32,
    /// 元画像 (JPEG など)。四隅の再調整・フィルタ変更のときに読み直す
    pub blob: Blob,
    pub quad: Quad,
    pub auto_quad: Option<Quad>,
    pub rotation: u8,
    pub filter: Filter,
    /// 表示・JPG 保存用
    pub jpeg: Vec<u8>,
    /// 白黒のときの PDF 用データ (1 bit)
    pub bilevel: Option<PdfImage>,
    pub gray: bool,
    pub width: u32,
    pub height: u32,
    pub url: String,
    pub thumb_url: String,
}

impl Page {
    fn pdf_image(&self) -> PdfImage {
        self.bilevel.clone().unwrap_or_else(|| PdfImage::Jpeg {
            width: self.width,
            height: self.height,
            gray: self.gray,
            data: self.jpeg.clone(),
        })
    }
    fn release(&self) {
        platform::revoke_url(&self.url);
        platform::revoke_url(&self.thumb_url);
    }
}

/// 四隅調整の対象。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditTarget {
    /// 撮影したばかりの画像 (まだページになっていない)
    New,
    Page(u32),
}

#[derive(Default)]
struct State {
    settings: Settings,
    /// 連続撮影のページ
    pages: Vec<Page>,
    /// 1 枚撮影の結果
    single: Option<Page>,
    next_id: u32,
    /// 読み込み済みの元画像 (どのページのものか, 画像)。None のページ id は撮影直後の新規画像
    source: Option<(Option<u32>, Source)>,
    /// 新規画像の元データ (Blob) と自動検出結果
    new_blob: Option<Blob>,
    new_auto: Option<Quad>,
    /// 結果画面で表示中のページ
    current: Option<u32>,
    /// 表示中のページの補正済み画像 (回転・フィルタ前)。フィルタ切り替えを速くする
    flat: Option<(u32, RgbImage)>,
    /// 保存していないページがある
    dirty: bool,
    can_share: bool,
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    ST.with(|s| f(&mut s.borrow_mut()))
}

pub fn mode() -> Mode {
    with(|s| s.settings.mode)
}

pub fn auto_shutter() -> bool {
    with(|s| s.settings.auto)
}

pub fn set_auto_shutter(on: bool) {
    with(|s| s.settings.auto = on);
    save_settings();
}

pub fn hires() -> bool {
    with(|s| s.settings.hires)
}

pub fn page_count() -> usize {
    with(|s| s.pages.len())
}

pub fn last_thumb() -> Option<String> {
    with(|s| s.pages.last().map(|p| p.thumb_url.clone()))
}

pub fn has_current() -> bool {
    with(|s| s.current.is_some_and(|id| find(s, id).is_some()))
}

fn find(s: &State, id: u32) -> Option<&Page> {
    s.single.as_ref().filter(|p| p.id == id).or_else(|| s.pages.iter().find(|p| p.id == id))
}

fn find_mut(s: &mut State, id: u32) -> Option<&mut Page> {
    if s.single.as_ref().is_some_and(|p| p.id == id) {
        return s.single.as_mut();
    }
    s.pages.iter_mut().find(|p| p.id == id)
}

// ---------------------------------------------------------------- 設定

const SETTINGS_KEY: &str = "docscan.settings.v1";

fn load_settings() {
    let mut st = Settings::default();
    if let Some(raw) = platform::local_storage_get(SETTINGS_KEY) {
        for kv in raw.split(';') {
            let Some((k, v)) = kv.split_once('=') else { continue };
            match k {
                "mode" => st.mode = if v == "multi" { Mode::Multi } else { Mode::Single },
                "filter" => st.filter = Filter::from_key(v).unwrap_or_default(),
                "quality" => st.quality = Quality::from_key(v),
                "page" => st.page = PageSize::from_key(v),
                "confirm" => st.confirm = v == "1",
                "hires" => st.hires = v == "1",
                "auto" => st.auto = v == "1",
                _ => {}
            }
        }
    }
    with(|s| s.settings = st);
}

fn save_settings() {
    let raw = with(|s| {
        let st = &s.settings;
        format!(
            "mode={};filter={};quality={};page={};confirm={};hires={};auto={}",
            if st.mode == Mode::Multi { "multi" } else { "single" },
            st.filter.key(),
            st.quality.key(),
            match st.page {
                PageSize::Fit => "fit",
                PageSize::A4 => "a4",
                PageSize::Letter => "letter",
            },
            st.confirm as u8,
            st.hires as u8,
            st.auto as u8
        )
    });
    platform::local_storage_set(SETTINGS_KEY, &raw);
}

fn sync_settings_ui() {
    let (mode, filter, quality, page, confirm, hires) = with(|s| {
        let st = &s.settings;
        (st.mode, st.filter, st.quality, st.page, st.confirm, st.hires)
    });
    let _ = el::<HtmlElement>("mode-single").class_list().toggle_with_force("on", mode == Mode::Single);
    let _ = el::<HtmlElement>("mode-multi").class_list().toggle_with_force("on", mode == Mode::Multi);
    set_text(
        "go-camera-sub",
        if mode == Mode::Single { "撮影 → 四隅を調整 → JPG" } else { "ページを続けて撮影 → PDF" },
    );
    el::<HtmlSelectElement>("opt-filter").set_value(filter.key());
    el::<HtmlSelectElement>("opt-quality").set_value(quality.key());
    el::<HtmlSelectElement>("opt-page").set_value(match page {
        PageSize::Fit => "fit",
        PageSize::A4 => "a4",
        PageSize::Letter => "letter",
    });
    el::<HtmlInputElement>("opt-confirm").set_checked(confirm);
    el::<HtmlInputElement>("opt-hires").set_checked(hires);
    update_home();
}

pub fn update_home() {
    let (mode, n) = with(|s| (s.settings.mode, s.pages.len()));
    show("go-pages", mode == Mode::Multi && n > 0);
    set_text("go-pages-label", &format!("撮影済みの {n} ページ"));
}

// ---------------------------------------------------------------- 初期化

pub fn init() {
    load_settings();

    on("mode-single", "click", |_| set_mode(Mode::Single));
    on("mode-multi", "click", |_| set_mode(Mode::Multi));
    on("opt-filter", "change", |_| {
        let v = el::<HtmlSelectElement>("opt-filter").value();
        with(|s| s.settings.filter = Filter::from_key(&v).unwrap_or_default());
        save_settings();
    });
    on("opt-quality", "change", |_| {
        let v = el::<HtmlSelectElement>("opt-quality").value();
        with(|s| s.settings.quality = Quality::from_key(&v));
        save_settings();
    });
    on("opt-page", "change", |_| {
        let v = el::<HtmlSelectElement>("opt-page").value();
        with(|s| s.settings.page = PageSize::from_key(&v));
        save_settings();
    });
    on("opt-confirm", "change", |_| {
        let v = el::<HtmlInputElement>("opt-confirm").checked();
        with(|s| s.settings.confirm = v);
        save_settings();
    });
    on("opt-hires", "change", |_| {
        let v = el::<HtmlInputElement>("opt-hires").checked();
        with(|s| s.settings.hires = v);
        save_settings();
    });

    on("go-camera", "click", |_| {
        platform::unlock_audio();
        crate::go("camera");
    });
    on("go-pages", "click", |_| crate::go("pages"));
    on("file-input", "change", |_| {
        let input: HtmlInputElement = el("file-input");
        let Some(list) = input.files() else { return };
        let files: Vec<web_sys::File> = (0..list.length()).filter_map(|i| list.get(i)).collect();
        input.set_value("");
        if !files.is_empty() {
            spawn_local(import_files(files));
        }
    });

    // 補正結果
    let filters = dom::doc().query_selector_all("#filters [data-filter]").unwrap();
    for i in 0..filters.length() {
        let node: web_sys::Element = filters.item(i).unwrap().unchecked_into();
        let key = node.get_attribute("data-filter").unwrap_or_default();
        dom::on_target(&node, "click", move |_| {
            if let Some(f) = Filter::from_key(&key) {
                spawn_local(change_current(Some(f), 0));
            }
        });
    }
    on("res-rot-l", "click", |_| spawn_local(change_current(None, 3)));
    on("res-rot-r", "click", |_| spawn_local(change_current(None, 1)));
    on("res-adjust", "click", |_| spawn_local(adjust_current()));
    on("res-save-jpg", "click", |_| save_jpg());
    on("res-share", "click", |_| spawn_local(share_jpg()));
    on("res-save-pdf", "click", |_| save_pdf(true));
    on("res-again", "click", |_| crate::go("camera"));
    on("res-back-pages", "click", |_| crate::go("pages"));
    on("res-continue", "click", |_| crate::go("camera"));
    on("res-delete", "click", |_| {
        if let Some(id) = with(|s| s.current) {
            delete_page(id);
            crate::go(if page_count() > 0 { "pages" } else { "home" });
        }
    });

    // ページ一覧
    on("pages-grid", "click", |e| {
        let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let Ok(Some(btn)) = t.closest("[data-act]") else { return };
        let act = btn.get_attribute("data-act").unwrap_or_default();
        let Some(id) = btn.get_attribute("data-id").and_then(|v| v.parse::<u32>().ok()) else { return };
        match act.as_str() {
            "open" => open_page(id),
            "up" => move_page(id, -1),
            "down" => move_page(id, 1),
            "del" => {
                delete_page(id);
                render_pages();
            }
            _ => {}
        }
    });
    on("pages-clear", "click", |_| {
        if page_count() == 0 {
            return;
        }
        if dom::window().confirm_with_message("撮影済みのページをすべて削除しますか?").unwrap_or(false)
        {
            let pages = with(|s| std::mem::take(&mut s.pages));
            for p in &pages {
                p.release();
            }
            with(|s| s.dirty = false);
            render_pages();
            update_home();
        }
    });
    on("pages-save", "click", |_| save_pdf(false));
    on("pages-share", "click", |_| spawn_local(share_pdf()));
    on("pages-camera", "click", |_| crate::go("camera"));

    // 保存していないページがあるときは閉じる前に確認する
    dom::on_target(&dom::window(), "beforeunload", |e| {
        if with(|s| s.dirty) {
            e.prevent_default();
            let _ = js_sys::Reflect::set(&e, &"returnValue".into(), &"".into());
        }
    });

    // 共有 (Web Share API) が使えるか
    let can_share =
        platform::make_file(b"%PDF", "a.pdf", "application/pdf").map(|f| platform::can_share_file(&f)).unwrap_or(false);
    with(|s| s.can_share = can_share);
    show("res-share", can_share);
    show("pages-share", can_share);

    sync_settings_ui();
}

fn set_mode(m: Mode) {
    with(|s| s.settings.mode = m);
    save_settings();
    sync_settings_ui();
}

// ---------------------------------------------------------------- 撮影・読み込み → 四隅調整

/// カメラで撮影した画像を受け取る。`live` はプレビューで検出していた四隅 (同じ座標系の場合)。
pub async fn on_captured(src: Source, blob: Blob, live: Option<Quad>) {
    dom::busy(Some("書類を検出しています…"));
    dom::paint().await;
    let det = auto_quad(&src.view());
    let (quad, auto) = if det.found {
        (det.quad, Some(det.quad))
    } else if let Some(q) = live {
        (q, Some(q))
    } else {
        (det.quad, None)
    };
    let (mode, confirm) = with(|s| (s.settings.mode, s.settings.confirm));
    if mode == Mode::Single || confirm {
        dom::busy(None);
        start_edit(src, blob, quad, auto);
    } else {
        // 連続撮影: そのままページにしてカメラに戻る
        dom::busy(Some("補正しています…"));
        dom::paint().await;
        let filter = with(|s| s.settings.filter);
        let page = make_page(&src, blob, quad, auto, 0, filter);
        dom::busy(None);
        if auto.is_none() {
            dom::toast("書類を検出できなかったため画像全体を使いました。一覧から四隅を調整できます", true);
        }
        let thumb = page.thumb_url.clone();
        with(|s| {
            s.source = Some((Some(page.id), src));
            s.pages.push(page);
            s.dirty = true;
        });
        camera::page_added(&thumb, page_count());
    }
}

fn start_edit(src: Source, blob: Blob, quad: Quad, auto: Option<Quad>) {
    editor::open(&src, EditTarget::New, quad, auto);
    with(|s| {
        s.source = Some((None, src));
        s.new_blob = Some(blob);
        s.new_auto = auto;
    });
    crate::go("edit");
}

/// 画像ファイルを読み込む。1 枚撮影モードで 1 ファイルなら四隅調整へ、それ以外は連続撮影のページに追加する。
async fn import_files(files: Vec<web_sys::File>) {
    let single = files.len() == 1 && mode() == Mode::Single;
    if !single && mode() == Mode::Single {
        set_mode(Mode::Multi);
        dom::toast("複数の画像なので連続撮影 (PDF) モードにしました", false);
    }
    let n = files.len();
    let filter = with(|s| s.settings.filter);
    let mut added = 0;
    for (i, f) in files.into_iter().enumerate() {
        dom::busy(Some(&format!("読み込んでいます… ({}/{n})", i + 1)));
        dom::paint().await;
        let blob: Blob = f.clone().into();
        let src = match imgio::decode_blob(&blob).await {
            Ok(s) => s,
            Err(e) => {
                dom::toast(&format!("{}: {e}", f.name()), true);
                continue;
            }
        };
        let det = auto_quad(&src.view());
        let auto = det.found.then_some(det.quad);
        if single {
            dom::busy(None);
            start_edit(src, blob, det.quad, auto);
            return;
        }
        let page = make_page(&src, blob, det.quad, auto, 0, filter);
        with(|s| {
            s.source = Some((Some(page.id), src));
            s.pages.push(page);
            s.dirty = true;
        });
        added += 1;
    }
    dom::busy(None);
    if added > 0 {
        crate::go("pages");
    }
}

/// 四隅調整の「補正する」。
pub async fn commit_edit(target: EditTarget, quad: Quad) {
    dom::busy(Some("補正しています…"));
    dom::paint().await;
    match target {
        EditTarget::New => {
            let Some((None, src)) = with(|s| s.source.take()) else {
                dom::busy(None);
                return;
            };
            let blob = with(|s| s.new_blob.take()).expect("new blob");
            let auto = with(|s| s.new_auto.take());
            let filter = with(|s| s.settings.filter);
            let page = make_page(&src, blob, quad, auto, 0, filter);
            let id = page.id;
            let mode = mode();
            with(|s| {
                s.source = Some((Some(id), src));
                s.current = Some(id);
                s.dirty = true;
                if mode == Mode::Single {
                    if let Some(old) = s.single.replace(page) {
                        old.release();
                    }
                } else {
                    s.pages.push(page);
                }
            });
        }
        EditTarget::Page(id) => {
            if !ensure_source(id).await {
                dom::busy(None);
                return;
            }
            let rendered = with(|s| {
                let p = find(s, id)?;
                let (rot, filter) = (p.rotation, p.filter);
                let src = &s.source.as_ref()?.1;
                let opts = ScanOptions { max_side: s.settings.quality.max_side(), ..Default::default() };
                let flat = rectify(&src.view(), &quad, &opts);
                let r = render(&flat, rot, filter, s.settings.quality);
                Some((flat, r))
            });
            if let Some((flat, r)) = rendered {
                with(|s| {
                    if let Some(p) = find_mut(s, id) {
                        p.quad = quad;
                        apply_render(p, r);
                    }
                    s.flat = Some((id, flat));
                    s.current = Some(id);
                    s.dirty = true;
                });
            }
        }
    }
    dom::busy(None);
    crate::go("result");
}

/// 撮り直し / キャンセル。
pub fn cancel_edit(target: EditTarget) {
    match target {
        EditTarget::New => {
            with(|s| {
                s.source = None;
                s.new_blob = None;
            });
            crate::go("camera");
        }
        EditTarget::Page(_) => crate::go("result"),
    }
}

// ---------------------------------------------------------------- 補正処理

struct Rendered {
    jpeg: Vec<u8>,
    bilevel: Option<PdfImage>,
    gray: bool,
    width: u32,
    height: u32,
    thumb: Vec<u8>,
}

fn render(flat: &RgbImage, rotation: u8, filter: Filter, q: Quality) -> Rendered {
    let rotated = docscan_core::output::rotate(flat, rotation);
    let processed = finish(&rotated, filter);
    let (width, height) = processed.dimensions();
    let jpeg = encode_jpeg(&processed, q.jpeg());
    let bilevel = matches!(processed, Processed::Bilevel(_)).then(|| PdfImage::from_processed(&processed, q.jpeg()));
    let gray = !matches!(processed, Processed::Color(_));
    let thumb = encode_jpeg(&Processed::Color(thumbnail(&processed, 360)), 80);
    Rendered { jpeg, bilevel, gray, width, height, thumb }
}

fn apply_render(p: &mut Page, r: Rendered) {
    p.release();
    p.url = platform::bytes_url(&r.jpeg, "image/jpeg");
    p.thumb_url = platform::bytes_url(&r.thumb, "image/jpeg");
    p.jpeg = r.jpeg;
    p.bilevel = r.bilevel;
    p.gray = r.gray;
    p.width = r.width;
    p.height = r.height;
}

fn make_page(src: &Source, blob: Blob, quad: Quad, auto: Option<Quad>, rotation: u8, filter: Filter) -> Page {
    let q = with(|s| s.settings.quality);
    let opts = ScanOptions { max_side: q.max_side(), ..Default::default() };
    let flat = rectify(&src.view(), &quad, &opts);
    let r = render(&flat, rotation, filter, q);
    let id = with(|s| {
        s.next_id += 1;
        s.next_id
    });
    with(|s| s.flat = Some((id, flat)));
    let mut page = Page {
        id,
        blob,
        quad,
        auto_quad: auto,
        rotation,
        filter,
        jpeg: Vec::new(),
        bilevel: None,
        gray: false,
        width: 0,
        height: 0,
        url: String::new(),
        thumb_url: String::new(),
    };
    apply_render(&mut page, r);
    page
}

/// ページの元画像を読み込む (読み込み済みなら何もしない)。
async fn ensure_source(id: u32) -> bool {
    if with(|s| s.source.as_ref().is_some_and(|(pid, _)| *pid == Some(id))) {
        return true;
    }
    let Some(blob) = with(|s| find(s, id).map(|p| p.blob.clone())) else { return false };
    with(|s| s.source = None); // 先にメモリを解放
    match imgio::decode_blob(&blob).await {
        Ok(src) => {
            with(|s| s.source = Some((Some(id), src)));
            true
        }
        Err(e) => {
            dom::toast(&e, true);
            false
        }
    }
}

/// 表示中のページのフィルタ・回転を変える。
async fn change_current(filter: Option<Filter>, rotate_by: u8) {
    let Some(id) = with(|s| s.current) else { return };
    let need_flat = with(|s| !s.flat.as_ref().is_some_and(|(fid, _)| *fid == id));
    dom::busy(Some("補正しています…"));
    dom::paint().await;
    if need_flat {
        if !ensure_source(id).await {
            dom::busy(None);
            return;
        }
        with(|s| {
            let quad = find(s, id).map(|p| p.quad);
            if let (Some(quad), Some((_, src))) = (quad, s.source.as_ref()) {
                let opts = ScanOptions { max_side: s.settings.quality.max_side(), ..Default::default() };
                s.flat = Some((id, rectify(&src.view(), &quad, &opts)));
            }
        });
    }
    with(|s| {
        let q = s.settings.quality;
        let Some((_, flat)) = s.flat.take() else { return };
        if let Some(p) = find_mut(s, id) {
            if let Some(f) = filter {
                p.filter = f;
            }
            p.rotation = (p.rotation + rotate_by) % 4;
            let r = render(&flat, p.rotation, p.filter, q);
            apply_render(p, r);
        }
        s.flat = Some((id, flat));
        s.dirty = true;
        // 次に撮るページも同じフィルタにする
        if let Some(f) = filter {
            s.settings.filter = f;
        }
    });
    if filter.is_some() {
        save_settings();
        sync_settings_ui();
    }
    dom::busy(None);
    render_result();
}

async fn adjust_current() {
    let Some(id) = with(|s| s.current) else { return };
    dom::busy(Some("読み込んでいます…"));
    dom::paint().await;
    let ok = ensure_source(id).await;
    dom::busy(None);
    if !ok {
        return;
    }
    with(|s| {
        let (Some(p), Some((_, src))) = (find(s, id), s.source.as_ref()) else { return };
        editor::open(src, EditTarget::Page(id), p.quad, p.auto_quad);
    });
    crate::go("edit");
}

// ---------------------------------------------------------------- 結果画面

pub fn open_page(id: u32) {
    with(|s| s.current = Some(id));
    crate::go("result");
}

pub fn render_result() {
    let info = with(|s| {
        let id = s.current?;
        let p = find(s, id)?;
        let multi = s.pages.iter().position(|q| q.id == id).map(|i| (i + 1, s.pages.len()));
        Some((p.url.clone(), p.width, p.height, p.jpeg.len(), p.filter, multi))
    });
    let Some((url, w, h, len, filter, multi)) = info else { return };
    el::<HtmlImageElement>("result-img").set_src(&url);
    let page = multi.map(|(i, n)| format!("{i} / {n} ページ · ")).unwrap_or_default();
    set_text("result-info", &format!("{page}{w} × {h} px · {}", human_size(len)));
    let btns = dom::doc().query_selector_all("#filters [data-filter]").unwrap();
    for i in 0..btns.length() {
        let b: web_sys::Element = btns.item(i).unwrap().unchecked_into();
        let on = b.get_attribute("data-filter").as_deref() == Some(filter.key());
        let _ = b.class_list().toggle_with_force("on", on);
    }
    show("res-single", multi.is_none());
    show("res-multi", multi.is_some());
}

fn human_size(n: usize) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

// ---------------------------------------------------------------- ページ一覧

fn delete_page(id: u32) {
    with(|s| {
        if let Some(i) = s.pages.iter().position(|p| p.id == id) {
            s.pages.remove(i).release();
        } else if s.single.as_ref().is_some_and(|p| p.id == id) {
            s.single.take().unwrap().release();
        }
        if s.current == Some(id) {
            s.current = None;
        }
        if s.pages.is_empty() && s.single.is_none() {
            s.dirty = false;
        }
    });
    update_home();
}

fn move_page(id: u32, delta: isize) {
    with(|s| {
        if let Some(i) = s.pages.iter().position(|p| p.id == id) {
            let j = i as isize + delta;
            if j >= 0 && (j as usize) < s.pages.len() {
                s.pages.swap(i, j as usize);
            }
        }
    });
    render_pages();
}

pub fn render_pages() {
    let (cards, n) = with(|s| {
        let n = s.pages.len();
        let cards: Vec<String> = s
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                format!(
                    r#"<div class="page-card">
  <img src="{url}" alt="{num} ページ" data-act="open" data-id="{id}">
  <div class="page-row">
    <b>{num}</b>
    <button class="mini" data-act="up" data-id="{id}" {up} aria-label="前へ">◀</button>
    <button class="mini" data-act="down" data-id="{id}" {down} aria-label="後ろへ">▶</button>
    <button class="mini" data-act="del" data-id="{id}" aria-label="削除">🗑</button>
  </div>
</div>"#,
                    url = p.thumb_url,
                    num = i + 1,
                    id = p.id,
                    up = if i == 0 { "disabled" } else { "" },
                    down = if i + 1 == n { "disabled" } else { "" },
                )
            })
            .collect();
        (cards, n)
    });
    let html = if n == 0 {
        r#"<p class="page-empty">まだページがありません</p>"#.to_string()
    } else {
        cards.join("")
    };
    dom::set_html("pages-grid", &html);
    set_text("pages-title", &format!("{n} ページ"));
    el::<HtmlElement>("pages-save").set_hidden(n == 0);
    el::<HtmlElement>("pages-share").set_hidden(n == 0 || !with(|s| s.can_share));
    update_home();
}

// ---------------------------------------------------------------- 保存・共有

fn current_jpeg() -> Option<Vec<u8>> {
    with(|s| s.current.and_then(|id| find(s, id)).map(|p| p.jpeg.clone()))
}

fn save_jpg() {
    let Some(jpeg) = current_jpeg() else { return };
    let name = format!("scan-{}.jpg", platform::timestamp());
    let url = platform::bytes_url(&jpeg, "image/jpeg");
    platform::download_url(&url, &name);
    dom::set_timeout(10_000, move || platform::revoke_url(&url));
    with(|s| s.dirty = !s.pages.is_empty() && s.dirty);
    dom::toast(&format!("{name} を保存しました"), false);
}

async fn share_jpg() {
    let Some(jpeg) = current_jpeg() else { return };
    let name = format!("scan-{}.jpg", platform::timestamp());
    match platform::make_file(&jpeg, &name, "image/jpeg") {
        Ok(f) => {
            if let Err(e) = platform::share_file(&f, &name).await {
                dom::toast(&format!("共有できませんでした: {e}"), true);
            }
        }
        Err(e) => dom::toast(&platform::err_text(&e), true),
    }
}

/// PDF を作る。`current_only` なら表示中の 1 ページだけ。
fn make_pdf(current_only: bool) -> Option<(Vec<u8>, String)> {
    let (images, size) = with(|s| {
        let images: Vec<PdfImage> = if current_only {
            s.current.and_then(|id| find(s, id)).map(|p| vec![p.pdf_image()]).unwrap_or_default()
        } else {
            s.pages.iter().map(Page::pdf_image).collect()
        };
        (images, s.settings.page)
    });
    if images.is_empty() {
        return None;
    }
    let typed = if current_only { String::new() } else { el::<HtmlInputElement>("pdf-name").value() };
    let stem = sanitize(typed.trim().trim_end_matches(".pdf"));
    let stem = if stem.is_empty() { format!("scan-{}", platform::timestamp()) } else { stem };
    let pdf = build_pdf(&images, size, &stem);
    Some((pdf, format!("{stem}.pdf")))
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { '_' } else { c }).collect()
}

fn save_pdf(current_only: bool) {
    let Some((pdf, name)) = make_pdf(current_only) else { return };
    let url = platform::bytes_url(&pdf, "application/pdf");
    platform::download_url(&url, &name);
    dom::set_timeout(10_000, move || platform::revoke_url(&url));
    if !current_only {
        with(|s| s.dirty = false);
    }
    dom::toast(&format!("{name} を保存しました ({})", human_size(pdf.len())), false);
}

async fn share_pdf() {
    let Some((pdf, name)) = make_pdf(false) else { return };
    match platform::make_file(&pdf, &name, "application/pdf") {
        Ok(f) => match platform::share_file(&f, &name).await {
            Ok(()) => with(|s| s.dirty = false),
            Err(e) => dom::toast(&format!("共有できませんでした: {e}"), true),
        },
        Err(e) => dom::toast(&platform::err_text(&e), true),
    }
}
