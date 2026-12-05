// WebAssembly モジュールの読み込みのみを行う (アプリのロジックはすべて Rust)。
import init from './pkg/docscan_web.js?v=__BUILD_ID__';

init({ module_or_path: new URL('./pkg/docscan_web_bg.wasm?v=__BUILD_ID__', import.meta.url) }).catch((e) => {
  const p = document.createElement('p');
  p.style.cssText = 'padding:1rem;color:#f87171';
  p.textContent = '読み込みに失敗しました: ' + e;
  document.body.append(p);
});

if ('serviceWorker' in navigator && location.protocol === 'https:') {
  navigator.serviceWorker.register('./sw.js').catch(() => {});
}
