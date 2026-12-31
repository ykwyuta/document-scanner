//! `dev.docscan.Native` の実装。
//!
//! 四隅は長さ 8 の `double[]` (x0, y0, … 左上から時計回り)、検出結果は先頭に 1 (検出) / 0 (未検出) を足した長さ 9。
//! Rust の panic やエラーは `RuntimeException` にして Kotlin 側へ返す。

use crate::ops::{self, Rendered};
use docscan_core::{
    Detection, Detector, Filter, PageSize, Point, Quad, RgbImage, RgbaView, ScanOptions, auto_quad, rectify,
};
use jni::JNIEnv;
use jni::objects::{JByteBuffer, JDoubleArray, JIntArray, JObject, JObjectArray, JString};
use jni::sys::{jboolean, jdouble, jdoubleArray, jint, jintArray, jlong};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr::null_mut;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// 処理を実行し、失敗したら Java の例外を投げて `default` を返す。
fn guard<T>(env: &mut JNIEnv, default: T, f: impl FnOnce(&mut JNIEnv) -> Res<T>) -> T {
    let msg = match catch_unwind(AssertUnwindSafe(|| f(env))) {
        Ok(Ok(v)) => return v,
        Ok(Err(e)) => e.to_string(),
        Err(p) => p
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_else(|| "panic".into()),
    };
    if !env.exception_check().unwrap_or(true) {
        let _ = env.throw_new("java/lang/RuntimeException", msg);
    }
    default
}

// ---------------------------------------------------------------- Bitmap

#[repr(C)]
#[derive(Default)]
struct AndroidBitmapInfo {
    width: u32,
    height: u32,
    stride: u32,
    format: i32,
    flags: u32,
}

const RGBA_8888: i32 = 1;

#[link(name = "jnigraphics")]
unsafe extern "C" {
    fn AndroidBitmap_getInfo(
        env: *mut jni::sys::JNIEnv,
        bitmap: jni::sys::jobject,
        info: *mut AndroidBitmapInfo,
    ) -> i32;
    fn AndroidBitmap_lockPixels(env: *mut jni::sys::JNIEnv, bitmap: jni::sys::jobject, addr: *mut *mut c_void) -> i32;
    fn AndroidBitmap_unlockPixels(env: *mut jni::sys::JNIEnv, bitmap: jni::sys::jobject) -> i32;
}

/// ARGB_8888 の Bitmap (メモリ上の並びは RGBA) を、コピーせずに `RgbaView` として読む。
fn with_bitmap<R>(env: &mut JNIEnv, bitmap: &JObject, f: impl FnOnce(&RgbaView) -> R) -> Res<R> {
    struct Lock(*mut jni::sys::JNIEnv, jni::sys::jobject);
    impl Drop for Lock {
        fn drop(&mut self) {
            // SAFETY: 同じスレッドで lockPixels に成功したときだけ作られる
            unsafe { AndroidBitmap_unlockPixels(self.0, self.1) };
        }
    }

    let (raw_env, raw) = (env.get_raw(), bitmap.as_raw());
    if raw.is_null() {
        return Err("Bitmap is null".into());
    }
    let mut info = AndroidBitmapInfo::default();
    let mut addr: *mut c_void = null_mut();
    // SAFETY: raw_env と raw はこの JNI 呼び出しの間有効
    unsafe {
        if AndroidBitmap_getInfo(raw_env, raw, &mut info) != 0 || info.format != RGBA_8888 {
            return Err("ARGB_8888 の Bitmap ではありません".into());
        }
        if AndroidBitmap_lockPixels(raw_env, raw, &mut addr) != 0 || addr.is_null() {
            return Err("Bitmap の画素を読めません".into());
        }
    }
    let _lock = Lock(raw_env, raw);
    // SAFETY: ロック中は stride × height バイトが有効
    let data = unsafe { std::slice::from_raw_parts(addr as *const u8, info.stride as usize * info.height as usize) };
    let packed = pack_rows(data, info.width as usize, info.height as usize, info.stride as usize);
    let view =
        RgbaView::new(info.width, info.height, packed.as_deref().unwrap_or(data)).ok_or("画像の大きさが 0 です")?;
    Ok(f(&view))
}

/// 行末に余白がある画像を詰め直す (余白が無ければ `None`)。
fn pack_rows(data: &[u8], w: usize, h: usize, stride: usize) -> Option<Vec<u8>> {
    (stride != w * 4).then(|| data.chunks(stride).take(h).flat_map(|row| &row[..w * 4]).copied().collect())
}

// ---------------------------------------------------------------- 値の受け渡し

fn get_quad(env: &mut JNIEnv, a: &JDoubleArray) -> Res<Quad> {
    let mut v = [0.0f64; 8];
    env.get_double_array_region(a, 0, &mut v)?;
    Ok(Quad(std::array::from_fn(|i| Point::new(v[i * 2], v[i * 2 + 1]))))
}

fn flatten(q: &Quad) -> [f64; 8] {
    std::array::from_fn(|i| if i % 2 == 0 { q.0[i / 2].x } else { q.0[i / 2].y })
}

fn new_doubles(env: &mut JNIEnv, v: &[f64]) -> Res<jdoubleArray> {
    let a = env.new_double_array(v.len() as i32)?;
    env.set_double_array_region(&a, 0, v)?;
    Ok(a.into_raw())
}

fn new_detection(env: &mut JNIEnv, d: &Detection) -> Res<jdoubleArray> {
    let mut v = vec![d.found as u8 as f64];
    v.extend(flatten(&d.quad));
    new_doubles(env, &v)
}

fn get_string(env: &mut JNIEnv, s: &JString) -> Res<String> {
    Ok(env.get_string(s)?.into())
}

fn get_path(env: &mut JNIEnv, s: &JString) -> Res<PathBuf> {
    Ok(get_string(env, s)?.into())
}

// ---------------------------------------------------------------- external fun

/// プレビューのフレーム (RGBA) から四隅を検出する。
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_docscan_Native_detectLive(
    mut env: JNIEnv,
    _this: JObject,
    buffer: JByteBuffer,
    width: jint,
    height: jint,
    row_stride: jint,
    work_size: jint,
) -> jdoubleArray {
    guard(&mut env, null_mut(), |env| {
        let (w, h, stride) = (usize::try_from(width)?, usize::try_from(height)?, usize::try_from(row_stride)?);
        let (ptr, cap) = (env.get_direct_buffer_address(&buffer)?, env.get_direct_buffer_capacity(&buffer)?);
        // 最後の行は余白が省かれていることがある
        if w == 0 || h == 0 || stride < w * 4 || cap < stride * (h - 1) + w * 4 {
            return Err("フレームの大きさが不正です".into());
        }
        // SAFETY: buffer は呼び出し中は解放されず、cap バイトが有効
        let data = unsafe { std::slice::from_raw_parts(ptr as *const u8, cap) };
        let packed = pack_rows(data, w, h, stride);
        let view =
            RgbaView::new(w as u32, h as u32, packed.as_deref().unwrap_or(data)).ok_or("フレームの大きさが不正です")?;
        let det = Detector { work_size: work_size as u32, ..Default::default() }.detect(&view);
        new_detection(env, &det)
    })
}

/// 撮影画像の四隅を検出し、元の解像度で精密化する。
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_docscan_Native_autoQuad(
    mut env: JNIEnv,
    _this: JObject,
    bitmap: JObject,
) -> jdoubleArray {
    guard(&mut env, null_mut(), |env| {
        let det = with_bitmap(env, &bitmap, auto_quad)?;
        new_detection(env, &det)
    })
}

/// 射影補正した画像 (フィルタ前) を作り、そのハンドルを返す。`freeFlat` で解放する。
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_docscan_Native_rectify(
    mut env: JNIEnv,
    _this: JObject,
    bitmap: JObject,
    quad: JDoubleArray,
    max_side: jint,
) -> jlong {
    guard(&mut env, 0, |env| {
        let quad = get_quad(env, &quad)?;
        let opts = ScanOptions { max_side: max_side as u32, ..Default::default() };
        let flat = with_bitmap(env, &bitmap, |v| rectify(v, &quad, &opts))?;
        Ok(Box::into_raw(Box::new(flat)) as jlong)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_docscan_Native_freeFlat(_env: JNIEnv, _this: JObject, flat: jlong) {
    if flat != 0 {
        // SAFETY: rectify が返したハンドルで、Kotlin 側 (Flat) が 1 度だけ解放する
        drop(unsafe { Box::from_raw(flat as *mut RgbImage) });
    }
}

/// 回転・フィルタしてファイルに書く。戻り値は [幅, 高さ, グレー, 白黒]。
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_docscan_Native_render(
    mut env: JNIEnv,
    _this: JObject,
    flat: jlong,
    rotation: jint,
    filter: JString,
    quality: jint,
    jpeg: JString,
    thumb: JString,
    bits: JString,
) -> jintArray {
    guard(&mut env, null_mut(), |env| {
        // SAFETY: Kotlin 側 (Flat) が解放前のハンドルだけを渡す
        let flat = unsafe { (flat as *const RgbImage).as_ref() }.ok_or("補正済み画像がありません")?;
        let filter = Filter::from_key(&get_string(env, &filter)?).unwrap_or_default();
        let (jpeg, thumb, bits) = (get_path(env, &jpeg)?, get_path(env, &thumb)?, get_path(env, &bits)?);
        let r = ops::render(flat, rotation.rem_euclid(4) as u8, filter, quality as u8, &jpeg, &thumb, &bits)?;
        let a = env.new_int_array(4)?;
        env.set_int_array_region(&a, 0, &[r.width as i32, r.height as i32, r.gray as i32, r.bilevel as i32])?;
        Ok(a.into_raw())
    })
}

/// ページのファイルをまとめて PDF を書く。`meta` は `render` の戻り値をページ順につないだもの。
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_docscan_Native_buildPdf(
    mut env: JNIEnv,
    _this: JObject,
    files: JObjectArray,
    meta: JIntArray,
    page_size: JString,
    title: JString,
    out: JString,
) {
    guard(&mut env, (), |env| {
        let n = env.get_array_length(&files)?;
        let mut m = vec![0i32; n as usize * 4];
        env.get_int_array_region(&meta, 0, &mut m)?;
        let mut pages = Vec::with_capacity(n as usize);
        for (i, m) in m.chunks_exact(4).enumerate() {
            let s: JString = env.get_object_array_element(&files, i as i32)?.into();
            let path = get_string(env, &s)?;
            env.delete_local_ref(s)?;
            pages.push((
                path,
                Rendered { width: m[0] as u32, height: m[1] as u32, gray: m[2] != 0, bilevel: m[3] != 0 },
            ));
        }
        let size = PageSize::from_key(&get_string(env, &page_size)?);
        let (title, out) = (get_string(env, &title)?, get_path(env, &out)?);
        Ok(ops::write_pdf(&pages, size, &title, &out)?)
    })
}

/// 四隅の調整: ハンドルを動かした後の四隅。
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_docscan_Native_dragQuad(
    mut env: JNIEnv,
    _this: JObject,
    start: JDoubleArray,
    handle: jint,
    dx: jdouble,
    dy: jdouble,
    width: jdouble,
    height: jdouble,
) -> jdoubleArray {
    guard(&mut env, null_mut(), |env| {
        let start = get_quad(env, &start)?;
        let q = ops::drag(&start, usize::try_from(handle)?, Point::new(dx, dy), width, height);
        new_doubles(env, &flatten(&q))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_docscan_Native_isConvex(
    mut env: JNIEnv,
    _this: JObject,
    quad: JDoubleArray,
) -> jboolean {
    guard(&mut env, 0, |env| Ok(get_quad(env, &quad)?.is_convex() as jboolean))
}
