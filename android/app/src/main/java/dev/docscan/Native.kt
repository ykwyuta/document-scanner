package dev.docscan

import android.graphics.Bitmap
import java.nio.ByteBuffer

/**
 * `docscan-core` (Rust) の呼び出し口。実装は `crates/docscan-android`。
 *
 * 四隅は長さ 8 の配列 (x0, y0, … 左上から時計回り)。検出結果は先頭に 1 (検出) / 0 (未検出) を足した長さ 9。
 * Bitmap は ARGB_8888 (ハードウェア Bitmap は不可)。
 */
object Native {
    init {
        System.loadLibrary("docscan_android")
    }

    external fun detectLive(rgba: ByteBuffer, width: Int, height: Int, rowStride: Int, workSize: Int): DoubleArray
    external fun autoQuad(bitmap: Bitmap): DoubleArray
    external fun rectify(bitmap: Bitmap, quad: DoubleArray, maxSide: Int): Long
    external fun freeFlat(flat: Long)

    /** 戻り値は [幅, 高さ, グレーか, 白黒か] */
    external fun render(
        flat: Long, rotation: Int, filter: String, quality: Int, jpeg: String, thumb: String, bits: String,
    ): IntArray

    /** [meta] は [render] の戻り値をページ順につないだもの */
    external fun buildPdf(files: Array<String>, meta: IntArray, pageSize: String, title: String, out: String)

    /** [handle] は 0..3 が角、4..7 が辺 */
    external fun dragQuad(
        start: DoubleArray, handle: Int, dx: Double, dy: Double, width: Double, height: Double,
    ): DoubleArray

    external fun isConvex(quad: DoubleArray): Boolean
}

/** 射影補正した画像 (回転・フィルタ前)。画素は Rust 側にある。 */
class Flat(bitmap: Bitmap, quad: Quad, maxSide: Int) : AutoCloseable {
    private var handle = Native.rectify(bitmap, quad.toArray(), maxSide)

    @Synchronized
    fun render(rotation: Int, filter: String, quality: Int, jpeg: String, thumb: String, bits: String): IntArray {
        check(handle != 0L) { "closed" }
        return Native.render(handle, rotation, filter, quality, jpeg, thumb, bits)
    }

    @Synchronized
    override fun close() {
        Native.freeFlat(handle)
        handle = 0
    }
}
