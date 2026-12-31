package dev.docscan.ui

import android.content.res.Configuration
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import dev.docscan.EditTarget
import dev.docscan.Native
import dev.docscan.Pt
import dev.docscan.Quad
import dev.docscan.ScanViewModel
import kotlin.math.min
import kotlin.math.roundToInt

/** 画像の周りの余白。画像の端にある角もつかめるようにする */
private val PAD = 18.dp
private val LOUPE = 140.dp
private const val ZOOM = 3f

private val QuadSaver = listSaver<Quad, Double>({ it.toArray().toList() }, { Quad.of(it.toDoubleArray()) })

/** 四隅の調整。角 (または辺の中央) のハンドルをドラッグし、拡大鏡で位置を合わせる。 */
@Composable
fun EditScreen(vm: ScanViewModel, target: EditTarget) {
    var quad by rememberSaveable(target, stateSaver = QuadSaver) { mutableStateOf(target.initial) }
    val hint: @Composable () -> Unit = {
        Note(
            if (target.auto != null) "● をドラッグして書類の四隅に合わせてください (辺の中央の ● で辺ごと移動)"
            else "書類を自動検出できませんでした。● をドラッグして四隅に合わせてください",
            Modifier.fillMaxWidth(),
            TextAlign.Center,
        )
    }
    val stage: @Composable (Modifier) -> Unit = { m -> Stage(target, quad, { quad = it }, m) }
    val auto = {
        if (target.auto != null) quad = target.auto
        else vm.toast("書類を検出できませんでした。四隅を手で合わせてください")
    }
    val full = { quad = Quad.full(target.bitmap.width, target.bitmap.height) }
    val cancel = if (target.page == null) "撮り直す" else "キャンセル"

    if (LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE) {
        Row(Modifier.fillMaxSize().padding(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            stage(Modifier.weight(1f).fillMaxHeight())
            Column(
                Modifier.width(220.dp).fillMaxHeight(),
                verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
            ) {
                hint()
                Chip("🔍 自動検出", Modifier.fillMaxWidth(), onClick = auto)
                Chip("⬜ 画像全体", Modifier.fillMaxWidth(), onClick = full)
                BigButton(cancel, Modifier.fillMaxWidth()) { vm.cancelEdit() }
                BigButton("✓ 補正する", Modifier.fillMaxWidth(), primary = true) { vm.commitEdit(quad) }
            }
        }
    } else {
        Column(Modifier.fillMaxSize().padding(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            hint()
            stage(Modifier.weight(1f).fillMaxWidth())
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
                Chip("🔍 自動検出", onClick = auto)
                Chip("⬜ 画像全体", onClick = full)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                BigButton(cancel, Modifier.weight(1f)) { vm.cancelEdit() }
                BigButton("✓ 補正する", Modifier.weight(1.6f), primary = true) { vm.commitEdit(quad) }
            }
        }
    }
}

@Composable
private fun Stage(target: EditTarget, quad: Quad, onChange: (Quad) -> Unit, modifier: Modifier) {
    val image = remember(target) { target.bitmap.asImageBitmap() }
    BoxWithConstraints(modifier, contentAlignment = Alignment.Center) {
        val density = LocalDensity.current
        val pad = with(density) { PAD.toPx() }
        // 表示倍率 (画面 px / 画像 px)
        val k = min(
            (constraints.maxWidth - 2 * pad) / image.width,
            (constraints.maxHeight - 2 * pad) / image.height,
        ).coerceAtLeast(0.01f)
        val stageSize = with(density) { (image.width * k + 2 * pad).toDp() to (image.height * k + 2 * pad).toDp() }
        var active by remember { mutableStateOf<Int?>(null) }

        fun toScreen(p: Pt) = Offset(pad + p.x.toFloat() * k, pad + p.y.toFloat() * k)
        val current by rememberUpdatedState(quad)

        Box(
            Modifier
                .size(stageSize.first, stageSize.second)
                // 画面の端の近くをドラッグしても「戻る」にならないようにする
                .systemGestureExclusion()
                .pointerInput(target, k) {
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        val start = current
                        val handle = hitTest(start, down.position, 44.dp.toPx(), 34.dp.toPx(), ::toScreen)
                            ?: return@awaitEachGesture
                        down.consume()
                        active = handle
                        try {
                            drag(down.id) { change ->
                                val d = (change.position - down.position) / k
                                change.consume()
                                onChange(
                                    Quad.of(
                                        Native.dragQuad(
                                            start.toArray(), handle, d.x.toDouble(), d.y.toDouble(),
                                            image.width.toDouble(), image.height.toDouble(),
                                        ),
                                    ),
                                )
                            }
                        } finally {
                            active = null
                        }
                    }
                },
        ) {
            // 画像は四隅を動かしても描き直さない
            Canvas(Modifier.fillMaxSize()) {
                drawImage(
                    image,
                    dstOffset = IntOffset(pad.roundToInt(), pad.roundToInt()),
                    dstSize = IntSize((image.width * k).roundToInt(), (image.height * k).roundToInt()),
                )
            }
            Canvas(Modifier.fillMaxSize()) {
                drawQuad(quad, active, Rect(pad, pad, size.width - pad, size.height - pad), ::toScreen)
            }
            active?.let { h ->
                val center = if (h < 4) quad.p[h] else quad.mid(h - 4)
                // 指の近くを避けて左上か右上に出す
                val at = with(density) { toScreen(center).let { it.x.toDp() to it.y.toDp() } }
                val left = if (at.first < LOUPE + 40.dp && at.second < LOUPE + 60.dp) stageSize.first - LOUPE - 8.dp else 8.dp
                Loupe(image, quad, center, k * ZOOM, Modifier.offset(left, 8.dp))
            }
        }
    }
}

/** 触れた位置のハンドル。0..3 が角、4..7 が辺 (角を優先)。 */
private fun hitTest(q: Quad, at: Offset, corner: Float, side: Float, toScreen: (Pt) -> Offset): Int? {
    fun nearest(limit: Float, point: (Int) -> Pt) = (0..3)
        .map { it to (toScreen(point(it)) - at).getDistance() }
        .minBy { it.second }
        .takeIf { it.second < limit }?.first
    return nearest(corner) { q.p[it] } ?: nearest(side) { q.mid(it) }?.plus(4)
}

private fun pathOf(pts: List<Offset>) = Path().apply {
    moveTo(pts[0].x, pts[0].y)
    pts.drop(1).forEach { lineTo(it.x, it.y) }
    close()
}

/** 四角形と操作ハンドルを描く。 */
private fun DrawScope.drawQuad(quad: Quad, active: Int?, image: Rect, toScreen: (Pt) -> Offset) {
    val pts = quad.p.map(toScreen)
    // 四角形の外側を暗くする
    val outside = pathOf(pts).apply {
        addRect(image)
        fillType = PathFillType.EvenOdd
    }
    drawPath(outside, Color(0x8C020617))
    val convex = Native.isConvex(quad.toArray())
    drawPath(pathOf(pts), if (convex) Palette.accent else Palette.err, style = Stroke(2.5.dp.toPx()))

    fun handle(at: Offset, r: Float, fill: Color, line: Color) {
        drawCircle(fill, r.dp.toPx(), at)
        drawCircle(line, r.dp.toPx(), at, style = Stroke(2.5.dp.toPx()))
    }
    for (i in 0..3) {
        handle(toScreen(quad.mid(i)), if (active == i + 4) 11f else 8f, Color(0xD9FFFFFF), Palette.accent2)
    }
    pts.forEachIndexed { i, p ->
        handle(p, if (active == i) 17f else 13f, Palette.accent.copy(alpha = 0.35f), Color.White)
        drawCircle(Color.White, 2.5.dp.toPx(), p)
    }
}

/** ドラッグ中の点の周りを拡大して表示する (指で隠れる部分を確認できるように)。 */
@Composable
private fun Loupe(image: ImageBitmap, quad: Quad, center: Pt, scale: Float, modifier: Modifier) =
    Canvas(modifier.size(LOUPE).clip(CircleShape).border(3.dp, Color.White, CircleShape)) {
        val c = Offset(size.width / 2, size.height / 2)
        val origin = Offset(c.x - center.x.toFloat() * scale, c.y - center.y.toFloat() * scale)
        drawRect(Color.Black, size = Size(size.width, size.height))
        withTransform({
            translate(origin.x, origin.y)
            scale(scale, scale, Offset.Zero)
        }) { drawImage(image) }
        val pts = quad.p.map { Offset(origin.x + it.x.toFloat() * scale, origin.y + it.y.toFloat() * scale) }
        drawPath(pathOf(pts), Palette.accent, style = Stroke(1.5.dp.toPx()))
        // 十字線
        val r = 12.dp.toPx()
        drawLine(Color.White, c - Offset(r, 0f), c + Offset(r, 0f), 1.5.dp.toPx())
        drawLine(Color.White, c - Offset(0f, r), c + Offset(0f, r), 1.5.dp.toPx())
    }
