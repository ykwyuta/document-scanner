package dev.docscan

import kotlin.math.hypot

/** プレビューで検出した四隅の平滑化と、自動シャッターの判定 (Web 版 camera.rs の live_detect と同じ規則)。 */
class LiveTracker {
    var quad: Quad? = null
        private set

    /** 静止し始めた時刻 (ms) */
    var steadySince: Long? = null
        private set
    private var misses = 0

    /** 前回の撮影の後に書類が動いた (ページをめくった) か */
    private var movedSinceCapture = true
    private var lastCapture = Long.MIN_VALUE / 2

    fun onCapture(now: Long) {
        lastCapture = now
        movedSinceCapture = false
        steadySince = null
    }

    fun resetSteady() {
        steadySince = null
    }

    /** 1 フレーム分の結果 (未検出なら null) を反映し、自動シャッターを切ってよければ true を返す。 */
    fun update(found: Quad?, width: Int, height: Int, now: Long): Boolean {
        val diag = hypot(width.toDouble(), height.toDouble())
        val prev = quad
        if (found == null) {
            misses++
            steadySince = null
            movedSinceCapture = true
            if (misses > 4) quad = null
        } else if (prev == null) {
            quad = found
            misses = 0
            steadySince = null
        } else {
            val d = found.maxCornerDist(prev)
            // 近ければなめらかに追従
            quad = if (d < 0.06 * diag) prev.lerp(found, if (d < 0.01 * diag) 0.3 else 0.6) else found
            misses = 0
            if (d < 0.015 * diag) {
                if (steadySince == null) steadySince = now
            } else {
                steadySince = null
                if (d > 0.03 * diag) movedSinceCapture = true
            }
        }
        val since = steadySince
        return movedSinceCapture && now - lastCapture > 1500 && since != null && now - since >= AUTO_STEADY_MS
    }

    companion object {
        /** 自動シャッター: この時間 (ms) 書類が静止していたら撮影 */
        const val AUTO_STEADY_MS = 1200L
    }
}
