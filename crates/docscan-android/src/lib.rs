//! Document Scanner — Android ネイティブアプリ用の JNI ブリッジ。
//!
//! 画面・カメラ・保存は Kotlin (`android/`)、画像処理 (検出・補正・JPEG/PDF 生成) は `docscan-core`。
//! ここは両者をつなぐだけで、関数は `dev.docscan.Native` の `external fun` と 1 対 1 に対応する。

#[cfg(target_os = "android")]
mod bridge;
pub mod ops;
