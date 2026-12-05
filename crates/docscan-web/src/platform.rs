//! ブラウザ API (Wake Lock, 共有, ダウンロード, バイブレーション, 効果音) の薄いラッパー。
//! 未対応ブラウザでも失敗しないよう Reflect 経由で呼び出す。

use crate::dom::{doc, window};
use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

fn get(obj: &JsValue, key: &str) -> Option<JsValue> {
    Reflect::get(obj, &JsValue::from_str(key)).ok().filter(|v| !v.is_undefined() && !v.is_null())
}

pub fn call(obj: &JsValue, method: &str, args: &[JsValue]) -> Result<JsValue, JsValue> {
    let f: Function = get(obj, method).ok_or_else(|| JsValue::from_str("no method"))?.dyn_into()?;
    let arr: Array = args.iter().collect();
    f.apply(obj, &arr)
}

pub fn vibrate(pattern: &[u32]) {
    let nav: JsValue = window().navigator().into();
    let arr: Array = pattern.iter().map(|&v| JsValue::from(v)).collect();
    let _ = call(&nav, "vibrate", &[arr.into()]);
}

/// 画面スリープを抑止する。戻り値の sentinel を `release_wake_lock` に渡す。
pub async fn request_wake_lock() -> Option<JsValue> {
    let nav: JsValue = window().navigator().into();
    let wl = get(&nav, "wakeLock")?;
    let p: js_sys::Promise = call(&wl, "request", &[JsValue::from_str("screen")]).ok()?.dyn_into().ok()?;
    JsFuture::from(p).await.ok()
}

pub fn release_wake_lock(sentinel: Option<JsValue>) {
    if let Some(s) = sentinel {
        let _ = call(&s, "release", &[]);
    }
}

fn bytes_array(data: &[u8]) -> Array {
    let u8a = Uint8Array::new_with_length(data.len() as u32);
    u8a.copy_from(data);
    Array::of1(&u8a)
}

pub fn make_file(data: &[u8], name: &str, mime: &str) -> Result<web_sys::File, JsValue> {
    let bag = web_sys::FilePropertyBag::new();
    bag.set_type(mime);
    web_sys::File::new_with_u8_array_sequence_and_options(&bytes_array(data), name, &bag)
}

/// `<a download>` でファイルを保存する。
pub fn download_url(url: &str, name: &str) {
    let a: web_sys::HtmlAnchorElement = doc().create_element("a").unwrap().unchecked_into();
    a.set_href(url);
    a.set_download(name);
    a.set_rel("noopener");
    let _ = doc().body().unwrap().append_child(&a);
    a.click();
    a.remove();
}

fn share_data(file: &web_sys::File, title: &str) -> Object {
    let data = Object::new();
    let _ = Reflect::set(&data, &"files".into(), &Array::of1(file));
    let _ = Reflect::set(&data, &"title".into(), &JsValue::from_str(title));
    data
}

/// Web Share API でファイル共有が可能か。
pub fn can_share_file(file: &web_sys::File) -> bool {
    let nav: JsValue = window().navigator().into();
    if get(&nav, "share").is_none() {
        return false;
    }
    call(&nav, "canShare", &[share_data(file, "").into()]).map(|v| v.is_truthy()).unwrap_or(false)
}

/// 共有シートを開く。ユーザーがキャンセルした場合も Ok を返す。
pub async fn share_file(file: &web_sys::File, title: &str) -> Result<(), String> {
    let nav: JsValue = window().navigator().into();
    let p: js_sys::Promise = call(&nav, "share", &[share_data(file, title).into()])
        .map_err(|e| format!("{e:?}"))?
        .dyn_into()
        .map_err(|_| "share() が Promise を返しませんでした".to_string())?;
    match JsFuture::from(p).await {
        Ok(_) => Ok(()),
        Err(e) => {
            let name = get(&e, "name").and_then(|n| n.as_string()).unwrap_or_default();
            if name == "AbortError" {
                Ok(())
            } else {
                Err(get(&e, "message").and_then(|m| m.as_string()).unwrap_or(name))
            }
        }
    }
}

pub fn err_text(e: &JsValue) -> String {
    if let Some(m) = get(e, "message").and_then(|m| m.as_string()) {
        let n = get(e, "name").and_then(|n| n.as_string()).unwrap_or_default();
        return if n.is_empty() { m } else { format!("{n}: {m}") };
    }
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

pub fn get_prop(obj: &JsValue, key: &str) -> Option<JsValue> {
    get(obj, key)
}

thread_local! {
    static AUDIO: std::cell::RefCell<Option<web_sys::AudioContext>> = const { std::cell::RefCell::new(None) };
}

/// 効果音を鳴らせるようにする。iOS などはユーザー操作中に呼ぶ必要がある。
pub fn unlock_audio() {
    AUDIO.with(|a| {
        let mut a = a.borrow_mut();
        if a.is_none() {
            *a = web_sys::AudioContext::new().ok();
        }
        if let Some(ctx) = a.as_ref() {
            let _ = ctx.resume();
        }
    });
}

/// 短いビープ音 (シャッター音の代わり)。
pub fn beep(freq: f32, ms: f64) {
    AUDIO.with(|a| {
        if let Some(ctx) = a.borrow().as_ref() {
            let _ = play_tone(ctx, freq, ms / 1000.0);
        }
    });
}

fn play_tone(ctx: &web_sys::AudioContext, freq: f32, dur: f64) -> Result<(), JsValue> {
    let osc = ctx.create_oscillator()?;
    let gain = ctx.create_gain()?;
    osc.set_type(web_sys::OscillatorType::Sine);
    osc.frequency().set_value(freq);
    let t = ctx.current_time();
    let g = gain.gain();
    g.set_value_at_time(0.0001, t)?;
    g.exponential_ramp_to_value_at_time(0.3, t + 0.01)?;
    g.exponential_ramp_to_value_at_time(0.0001, t + dur)?;
    osc.connect_with_audio_node(&gain)?;
    gain.connect_with_audio_node(&ctx.destination())?;
    osc.start()?;
    osc.stop_with_when(t + dur + 0.02)?;
    Ok(())
}

/// バイト列から Blob を作る。
pub fn make_blob(data: &[u8], mime: &str) -> Result<web_sys::Blob, JsValue> {
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type(mime);
    web_sys::Blob::new_with_u8_array_sequence_and_options(&bytes_array(data), &bag)
}

/// バイト列を指す object URL を作る (不要になったら `revoke_url`)。
pub fn bytes_url(data: &[u8], mime: &str) -> String {
    make_blob(data, mime).ok().and_then(|b| web_sys::Url::create_object_url_with_blob(&b).ok()).unwrap_or_default()
}

pub fn revoke_url(url: &str) {
    if !url.is_empty() {
        let _ = web_sys::Url::revoke_object_url(url);
    }
}

/// ファイル名用の日時 "YYYYMMDD-HHMMSS" (端末の現地時刻)。
pub fn timestamp() -> String {
    let d = js_sys::Date::new_0();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        d.get_full_year(),
        d.get_month() + 1,
        d.get_date(),
        d.get_hours(),
        d.get_minutes(),
        d.get_seconds()
    )
}

pub fn local_storage_get(key: &str) -> Option<String> {
    window().local_storage().ok().flatten()?.get_item(key).ok().flatten()
}

pub fn local_storage_set(key: &str, value: &str) {
    if let Some(s) = window().local_storage().ok().flatten() {
        let _ = s.set_item(key, value);
    }
}
