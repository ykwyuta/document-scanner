package dev.docscan.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.media.MediaActionSound
import android.net.Uri
import android.os.SystemClock
import android.provider.Settings
import android.util.Size
import android.view.HapticFeedbackConstants
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.camera.core.AspectRatio
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.camera.view.PreviewView
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import dev.docscan.Detection
import dev.docscan.LiveTracker
import dev.docscan.Mode
import dev.docscan.Native
import dev.docscan.Quad
import dev.docscan.ScanViewModel
import dev.docscan.Screen
import java.util.concurrent.Executors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch

/** プレビュー解析の縮小サイズ (長辺 px) */
private const val LIVE_SIZE = 360

/** プレビュー解析の最小間隔 (ms) */
private const val LIVE_INTERVAL = 80L

/** プレビューの 1 フレームの解析結果 (座標は width × height)。 */
private class Live(val width: Int, val height: Int, val quad: Quad?, val steadyMs: Long?)

@Composable
fun CameraScreen(vm: ScanViewModel) {
    val context = LocalContext.current
    var granted by remember {
        mutableStateOf(
            ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED,
        )
    }
    var asked by remember { mutableStateOf(false) }
    val request = rememberLauncherForActivityResult(RequestPermission()) {
        granted = it
        asked = true
    }
    LaunchedEffect(Unit) { if (!granted) request.launch(Manifest.permission.CAMERA) }
    if (granted) {
        CameraPane(vm)
    } else {
        Column(
            Modifier.fillMaxSize().padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text("撮影するには、カメラの使用を許可してください。", textAlign = TextAlign.Center)
            if (asked) {
                BigButton("アプリの設定を開く", primary = true) {
                    context.startActivity(
                        Intent(
                            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.fromParts("package", context.packageName, null),
                        ),
                    )
                    // 設定から戻ったら、カメラを開き直して許可を確かめる
                    vm.go(Screen.Home)
                }
            }
            BigButton("← ホームへ") { vm.go(Screen.Home) }
        }
    }
}

@Composable
private fun CameraPane(vm: ScanViewModel) {
    val context = LocalContext.current
    val view = LocalView.current
    val owner = LocalLifecycleOwner.current
    val scope = rememberCoroutineScope()
    val settings = vm.settings
    val multi = settings.mode == Mode.Multi

    val previewView = remember {
        PreviewView(context).apply {
            scaleType = PreviewView.ScaleType.FIT_CENTER
            implementationMode = PreviewView.ImplementationMode.COMPATIBLE
        }
    }
    val tracker = remember { LiveTracker() }
    val sound = remember { MediaActionSound() }
    val flash = remember { Animatable(0f) }
    var live by remember { mutableStateOf<Live?>(null) }
    var camera by remember { mutableStateOf<Camera?>(null) }
    var imageCapture by remember { mutableStateOf<ImageCapture?>(null) }
    var message by remember { mutableStateOf<String?>("カメラを起動しています…") }
    var capturing by remember { mutableStateOf(false) }
    var torch by remember { mutableStateOf(false) }

    fun shoot() {
        val capture = imageCapture ?: return
        if (capturing || vm.busy != null) return
        capturing = true
        tracker.onCapture(SystemClock.elapsedRealtime())
        scope.launch {
            flash.snapTo(0.85f)
            flash.animateTo(0f, tween(350))
        }
        view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        sound.play(MediaActionSound.SHUTTER_CLICK)
        val (id, file) = vm.newSource()
        capture.takePicture(
            ImageCapture.OutputFileOptions.Builder(file).build(),
            ContextCompat.getMainExecutor(context),
            object : ImageCapture.OnImageSavedCallback {
                override fun onImageSaved(result: ImageCapture.OutputFileResults) {
                    capturing = false
                    // 保存中に画面を離れていたら捨てる
                    if (vm.screen == Screen.Camera) vm.onCaptured(id) else vm.discardSource(id)
                }

                override fun onError(e: ImageCaptureException) {
                    capturing = false
                    vm.discardSource(id)
                    if (vm.screen == Screen.Camera) vm.toast("撮影できませんでした: ${e.message}")
                }
            },
        )
    }

    // 解析のスレッドから届いた結果を、いまの状態で処理する
    val onFrame by rememberUpdatedState { width: Int, height: Int, found: Quad? ->
        val now = SystemClock.elapsedRealtime()
        val ready = tracker.update(found, width, height, now)
        live = Live(width, height, tracker.quad, tracker.steadySince?.let { now - it })
        if (ready && settings.auto) shoot()
    }
    val paused by rememberUpdatedState(capturing || vm.busy != null)

    DisposableEffect(Unit) {
        sound.load(MediaActionSound.SHUTTER_CLICK)
        view.keepScreenOn = true
        onDispose {
            view.keepScreenOn = false
            sound.release()
        }
    }

    LaunchedEffect(owner, settings.hires) {
        val main = ContextCompat.getMainExecutor(context)
        val worker = Executors.newSingleThreadExecutor()
        var provider: ProcessCameraProvider? = null
        try {
            provider = ProcessCameraProvider.awaitInstance(context)
            val selector = listOf(CameraSelector.DEFAULT_BACK_CAMERA, CameraSelector.DEFAULT_FRONT_CAMERA)
                .firstOrNull(provider::hasCamera)
            if (selector == null) {
                message = "カメラが見つかりません"
                return@LaunchedEffect
            }
            val preview = Preview.Builder().setResolutionSelector(ratio43(null)).build()
            preview.surfaceProvider = previewView.surfaceProvider
            val capture = ImageCapture.Builder()
                .setCaptureMode(
                    if (settings.hires) ImageCapture.CAPTURE_MODE_MAXIMIZE_QUALITY
                    else ImageCapture.CAPTURE_MODE_MINIMIZE_LATENCY,
                )
                .setResolutionSelector(
                    ratio43(
                        if (settings.hires) ResolutionStrategy.HIGHEST_AVAILABLE_STRATEGY
                        else ResolutionStrategy(
                            Size(1920, 1440), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER,
                        ),
                    ),
                )
                .build()
            val analysis = ImageAnalysis.Builder()
                .setResolutionSelector(
                    ratio43(
                        ResolutionStrategy(Size(640, 480), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER),
                    ),
                )
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .setOutputImageFormat(ImageAnalysis.OUTPUT_IMAGE_FORMAT_RGBA_8888)
                // プレビューと同じ向きのフレームを受け取る
                .setOutputImageRotationEnabled(true)
                .build()
            var last = 0L
            analysis.setAnalyzer(worker) { image ->
                image.use {
                    val now = SystemClock.elapsedRealtime()
                    if (paused || now - last < LIVE_INTERVAL) return@setAnalyzer
                    last = now
                    val plane = it.planes[0]
                    val (w, h) = it.width to it.height
                    val det = Detection.of(Native.detectLive(plane.buffer, w, h, plane.rowStride, LIVE_SIZE))
                    main.execute { onFrame(w, h, det.quad.takeIf { det.found }) }
                }
            }
            provider.unbindAll()
            camera = provider.bindToLifecycle(owner, selector, preview, capture, analysis)
            imageCapture = capture
            message = null
            awaitCancellation()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            message = "カメラを起動できません: ${e.message}"
        } finally {
            camera = null
            imageCapture = null
            torch = false
            provider?.unbindAll()
            worker.shutdown()
        }
    }

    val top: @Composable () -> Unit = {
        Chip("✕ 閉じる") { vm.go(Screen.Home) }
        if (camera?.cameraInfo?.hasFlashUnit() == true) {
            Chip("🔦", border = if (torch) Palette.warn else Palette.line,
                container = if (torch) Color(0xFF854D0E) else Palette.panel2) {
                torch = !torch
                camera?.cameraControl?.enableTorch(torch)
            }
        }
        Chip(if (settings.auto) "自動: ON" else "自動: OFF", border = if (settings.auto) Palette.warn else Palette.line,
            container = if (settings.auto) Color(0xFF854D0E) else Palette.panel2) {
            tracker.resetSteady()
            vm.updateSettings { it.copy(auto = !it.auto) }
        }
    }
    val stage: @Composable (Modifier) -> Unit = { modifier ->
        val portrait = LocalConfiguration.current.orientation != Configuration.ORIENTATION_LANDSCAPE
        val ratio = live?.let { it.width.toFloat() / it.height } ?: if (portrait) 3f / 4 else 4f / 3
        Box(modifier, contentAlignment = Alignment.Center) {
            Box(Modifier.aspectRatio(ratio).clip(Radius).background(Color.Black)) {
                AndroidView({ previewView }, Modifier.fillMaxSize())
                live?.quad?.let { Overlay(live!!, it) }
                Box(Modifier.fillMaxSize().alpha(flash.value).background(Color.White))
                val text = message
                if (text != null) {
                    Text(text, Modifier.align(Alignment.Center).padding(16.dp), textAlign = TextAlign.Center)
                } else {
                    Hint(live, settings.auto, Modifier.align(Alignment.BottomCenter))
                }
            }
        }
    }
    val thumb: @Composable () -> Unit = {
        val last = vm.pages.lastOrNull()
        if (multi && last != null) {
            Box(
                Modifier
                    .size(56.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .border(2.dp, Color.White, RoundedCornerShape(10.dp))
                    .clickable(role = Role.Button) { vm.go(Screen.Pages) }
                    .semantics { contentDescription = "撮影済みの ${vm.pages.size} ページ" },
            ) {
                FileImage(vm.thumbFile(last), null, Modifier.fillMaxSize(), ContentScale.Crop)
                Text(
                    "${vm.pages.size}",
                    Modifier.align(Alignment.BottomEnd).padding(3.dp).clip(CircleShape).background(Palette.accent2)
                        .padding(horizontal = 6.dp),
                    fontSize = 13.sp, fontWeight = FontWeight.Bold, color = Color.White,
                )
            }
        }
    }
    val shutter: @Composable () -> Unit = {
        val enabled = imageCapture != null && !capturing
        Box(
            Modifier
                .size(78.dp)
                .alpha(if (enabled) 1f else 0.4f)
                .border(5.dp, Color.White, CircleShape)
                .padding(10.dp)
                .clip(CircleShape)
                .background(if (settings.auto) Palette.accent else Color.White)
                .clickable(enabled, role = Role.Button) { shoot() }
                .semantics { contentDescription = "撮影" },
        )
    }
    val done: @Composable () -> Unit = {
        if (multi && vm.pages.isNotEmpty()) {
            Chip("完了 ▶", container = Palette.accent2, border = Palette.accent) { vm.go(Screen.Pages) }
        }
    }

    if (LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE) {
        Row(Modifier.fillMaxSize().padding(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { top() }
            stage(Modifier.weight(1f).fillMaxHeight())
            Column(
                Modifier.fillMaxHeight(),
                verticalArrangement = Arrangement.SpaceEvenly,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                done()
                shutter()
                thumb()
            }
        }
    } else {
        Column(Modifier.fillMaxSize().padding(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) { top() }
            Note(if (multi) "連続撮影 → PDF" else "1 枚撮影 → JPG")
            stage(Modifier.weight(1f).fillMaxWidth())
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { thumb() }
                shutter()
                Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) { done() }
            }
            Spacer(Modifier.size(4.dp))
        }
    }
}

private fun ratio43(size: ResolutionStrategy?) = ResolutionSelector.Builder()
    // 静止画・解析・プレビューの写る範囲を揃える
    .setAspectRatioStrategy(AspectRatioStrategy(AspectRatio.RATIO_4_3, AspectRatioStrategy.FALLBACK_RULE_AUTO))
    .apply { if (size != null) setResolutionStrategy(size) }
    .build()

/** 検出した四隅の緑の枠。 */
@Composable
private fun Overlay(live: Live, quad: Quad) = Canvas(Modifier.fillMaxSize()) {
    val (kx, ky) = size.width / live.width to size.height / live.height
    val pts = quad.p.map { Offset(it.x.toFloat() * kx, it.y.toFloat() * ky) }
    val path = Path().apply {
        moveTo(pts[0].x, pts[0].y)
        pts.drop(1).forEach { lineTo(it.x, it.y) }
        close()
    }
    drawPath(path, Palette.accent.copy(alpha = 0.18f))
    drawPath(path, Palette.accent, style = Stroke(3.dp.toPx()))
    pts.forEach { drawCircle(Color.White, 6.dp.toPx(), it) }
}

@Composable
private fun Hint(live: Live?, auto: Boolean, modifier: Modifier) {
    val found = live?.quad != null
    val steady = live?.steadyMs
    val text = when {
        !found -> "書類を枠に入れてください (未検出でも撮影可)"
        !auto -> "書類を検出しました — シャッターを押してください"
        steady != null ->
            "そのまま… %.1f 秒".format(((LiveTracker.AUTO_STEADY_MS - steady) / 1000.0).coerceAtLeast(0.0))
        else -> "書類を検出しました — 動かさずに待つと自動で撮影"
    }
    Text(
        text,
        modifier
            .padding(12.dp)
            .clip(CircleShape)
            .background(if (found) Color(0xE015803D) else Color(0xC70F172A))
            .padding(horizontal = 14.dp, vertical = 6.dp),
        fontSize = 13.sp,
        textAlign = TextAlign.Center,
    )
}
