package dev.docscan

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LiveTrackerTest {
    private fun rect(dx: Double = 0.0) =
        Quad(listOf(Pt(100 + dx, 100.0), Pt(400 + dx, 100.0), Pt(400 + dx, 500.0), Pt(100 + dx, 500.0)))

    private fun LiveTracker.feed(q: Quad?, now: Long) = update(q, 480, 640, now)

    /** [from] から [ms] の間、同じ四隅を 100 ms おきに与え、シャッターが切れた時刻を返す。 */
    private fun LiveTracker.hold(q: Quad?, from: Long, ms: Long): Long? =
        (from..from + ms step 100).firstOrNull { feed(q, it) }

    @Test
    fun shootsAfterSteadyPeriod() {
        // 最初のフレームで検出、次のフレームから静止を数える
        assertEquals(100L + LiveTracker.AUTO_STEADY_MS, LiveTracker().hold(rect(), 0, 5000))
    }

    @Test
    fun waitsForPageTurnBeforeNextShot() {
        val t = LiveTracker()
        t.hold(rect(), 0, 5000)
        t.onCapture(1300)
        assertNull(t.hold(rect(), 1400, 5000))
        // ページをめくって (大きく動いて) 静止したら、また撮れる
        assertFalse(t.feed(rect(60.0), 6500))
        assertNotNull(t.hold(rect(60.0), 6600, 3000))
    }

    @Test
    fun smoothsSmallMovesAndDropsLostQuad() {
        val t = LiveTracker()
        t.feed(rect(), 0)
        t.feed(rect(4.0), 100)
        assertEquals(101.2, t.quad!!.p[0].x, 1e-9)
        repeat(4) { t.feed(null, 200L + it) }
        assertNotNull(t.quad)
        t.feed(null, 300)
        assertNull(t.quad)
    }

    @Test
    fun quadArrayRoundTrip() {
        val q = rect()
        assertEquals(q, Quad.of(q.toArray()))
        assertTrue(Detection.of(doubleArrayOf(1.0) + q.toArray()).found)
        assertEquals("a_b_.pdf", sanitize("a/b?.pdf"))
    }
}
