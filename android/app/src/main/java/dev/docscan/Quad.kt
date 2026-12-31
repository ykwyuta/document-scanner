package dev.docscan

import kotlin.math.hypot

data class Pt(val x: Double, val y: Double) {
    fun dist(o: Pt) = hypot(x - o.x, y - o.y)
    fun lerp(o: Pt, t: Double) = Pt(x + (o.x - x) * t, y + (o.y - y) * t)
}

/** 書類の四隅。左上・右上・右下・左下の順。 */
data class Quad(val p: List<Pt>) {
    fun toArray() = DoubleArray(8) { if (it % 2 == 0) p[it / 2].x else p[it / 2].y }

    /** 辺 i (角 i → 角 i+1) の中央 */
    fun mid(i: Int) = p[i].lerp(p[(i + 1) % 4], 0.5)

    fun maxCornerDist(o: Quad) = p.indices.maxOf { p[it].dist(o.p[it]) }

    fun lerp(o: Quad, t: Double) = Quad(p.indices.map { p[it].lerp(o.p[it], t) })

    companion object {
        fun of(a: DoubleArray, offset: Int = 0) = Quad(List(4) { Pt(a[offset + it * 2], a[offset + it * 2 + 1]) })

        fun full(w: Int, h: Int): Quad {
            val (x, y) = w.toDouble() to h.toDouble()
            return Quad(listOf(Pt(0.0, 0.0), Pt(x, 0.0), Pt(x, y), Pt(0.0, y)))
        }
    }
}

class Detection(val quad: Quad, val found: Boolean) {
    companion object {
        fun of(a: DoubleArray) = Detection(Quad.of(a, 1), a[0] != 0.0)
    }
}
