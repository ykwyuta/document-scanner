package dev.docscan

import android.util.AtomicFile
import java.io.File
import org.json.JSONArray
import org.json.JSONObject

/** 補正済みの 1 ページ。画像はファイルに置き、ここには情報だけを持つ。 */
data class Page(
    val id: Int,
    /** 補正をやり直すたびに増やす (表示中の画像を差し替えるため、ファイル名に含める) */
    val rev: Int,
    val quad: Quad,
    val autoQuad: Quad?,
    val rotation: Int,
    val filter: Filter,
    val width: Int,
    val height: Int,
    val gray: Boolean,
    val bilevel: Boolean,
)

/**
 * 撮影したページの置き場所 (アプリ専用領域)。
 * 連続撮影のページは一覧も保存し、アプリが終了させられても続きから使えるようにする。
 */
class PageStore(private val dir: File) {
    private val index = AtomicFile(File(dir, "pages.json"))

    init {
        dir.mkdirs()
    }

    /** 元画像。四隅の再調整・フィルタ変更のときに読み直す */
    fun source(id: Int) = File(dir, "$id.src")
    fun jpeg(id: Int, rev: Int) = File(dir, "$id-$rev.jpg")
    fun thumb(id: Int, rev: Int) = File(dir, "$id-$rev.thumb")

    /** 白黒のときの PDF 用データ (1 bit) */
    fun bits(id: Int, rev: Int) = File(dir, "$id-$rev.bits")

    fun jpeg(p: Page) = jpeg(p.id, p.rev)
    fun thumb(p: Page) = thumb(p.id, p.rev)

    fun deleteRendered(p: Page) = listOf(jpeg(p), thumb(p), bits(p.id, p.rev)).forEach { it.delete() }

    fun delete(p: Page) {
        deleteRendered(p)
        source(p.id).delete()
    }

    fun writePdf(pages: List<Page>, size: PageSize, title: String, out: File) {
        val files = pages.map { (if (it.bilevel) bits(it.id, it.rev) else jpeg(it)).path }
        val meta = pages.flatMap { listOf(it.width, it.height, it.gray.toInt(), it.bilevel.toInt()) }
        Native.buildPdf(files.toTypedArray(), meta.toIntArray(), size.key, title, out.path)
    }

    fun save(pages: List<Page>) {
        val out = index.startWrite()
        try {
            out.write(encode(pages).toByteArray())
            index.finishWrite(out)
        } catch (e: Exception) {
            index.failWrite(out)
            throw e
        }
    }

    /** 前回のページを読み込み、どのページのものでもないファイルを片付ける。 */
    fun load(): List<Page> {
        val pages = runCatching { decode(index.readFully().decodeToString()) }.getOrDefault(emptyList())
            .filter { source(it.id).exists() && jpeg(it).exists() && (!it.bilevel || bits(it.id, it.rev).exists()) }
        val keep = pages.flatMap { listOf(source(it.id), jpeg(it), thumb(it), bits(it.id, it.rev)) }.toSet()
        dir.listFiles()?.filter { it !in keep && !it.name.startsWith("pages.json") }?.forEach { it.delete() }
        return pages
    }

    companion object {
        private fun Boolean.toInt() = if (this) 1 else 0

        private fun Quad.json() = JSONArray(toArray().toList())
        private fun JSONArray.quad() = Quad.of(DoubleArray(8) { getDouble(it) })

        private fun encode(pages: List<Page>) = JSONArray(
            pages.map {
                JSONObject()
                    .put("id", it.id).put("rev", it.rev)
                    .put("quad", it.quad.json()).put("auto", it.autoQuad?.json())
                    .put("rotation", it.rotation).put("filter", it.filter.key)
                    .put("width", it.width).put("height", it.height)
                    .put("gray", it.gray).put("bilevel", it.bilevel)
            },
        ).toString()

        private fun decode(text: String): List<Page> {
            val a = JSONArray(text)
            return List(a.length()) { i ->
                val o = a.getJSONObject(i)
                Page(
                    id = o.getInt("id"),
                    rev = o.getInt("rev"),
                    quad = o.getJSONArray("quad").quad(),
                    autoQuad = o.optJSONArray("auto")?.quad(),
                    rotation = o.getInt("rotation"),
                    filter = Filter.entries.first { it.key == o.getString("filter") },
                    width = o.getInt("width"),
                    height = o.getInt("height"),
                    gray = o.getBoolean("gray"),
                    bilevel = o.getBoolean("bilevel"),
                )
            }
        }
    }
}
