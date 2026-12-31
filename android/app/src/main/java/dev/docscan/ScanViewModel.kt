package dev.docscan

import android.app.Application
import android.graphics.Bitmap
import android.net.Uri
import android.widget.Toast
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import java.io.File
import java.io.IOException
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

enum class Screen { Home, Camera, Edit, Result, Pages }

/** 四隅の調整の対象。[page] が null なら、撮影したばかりでまだページになっていない画像。 */
class EditTarget(val page: Int?, val bitmap: Bitmap, val auto: Quad?, val initial: Quad)

/** アプリの状態と操作の流れ (Web 版 app.rs と同じ)。 */
class ScanViewModel(app: Application) : AndroidViewModel(app) {
    private val store = PageStore(File(app.filesDir, "pages"))

    var screen by mutableStateOf(Screen.Home)
        private set
    var settings by mutableStateOf(Settings.load(app))
        private set

    /** 処理中の表示 (null なら処理していない) */
    var busy by mutableStateOf<String?>(null)
        private set

    /** 連続撮影のページ */
    var pages by mutableStateOf(store.load())
        private set

    /** 1 枚撮影の結果 */
    private var single by mutableStateOf<Page?>(null)

    /** 結果画面で表示中のページ */
    private var currentId by mutableStateOf<Int?>(null)
    var edit by mutableStateOf<EditTarget?>(null)
        private set
    var pdfName by mutableStateOf("")

    val current: Page? get() = currentId?.let(::find)

    private var nextId = (pages.maxOfOrNull { it.id } ?: 0) + 1

    /** 読み込み済みの元画像と、補正済み画像 (回転・フィルタ前)。直近の 1 ページ分だけ持つ */
    private var source: Pair<Int, Bitmap>? = null
    private var flat: Pair<Int, Flat>? = null

    /** 調整中の新規画像の id */
    private var newId: Int? = null

    override fun onCleared() {
        flat?.second?.close()
    }

    private fun find(id: Int) = single?.takeIf { it.id == id } ?: pages.find { it.id == id }

    fun jpegFile(p: Page) = store.jpeg(p)
    fun thumbFile(p: Page) = store.thumb(p)

    fun updateSettings(f: (Settings) -> Settings) {
        settings = f(settings)
        settings.save(getApplication())
    }

    fun toast(text: String) = Toast.makeText(getApplication(), text, Toast.LENGTH_LONG).show()

    // ---------------------------------------------------------------- 画面遷移

    fun go(to: Screen) {
        screen = to
    }

    fun back() {
        if (busy != null) return
        when (screen) {
            Screen.Edit -> cancelEdit()
            Screen.Result -> go(if (pages.any { it.id == currentId }) Screen.Pages else Screen.Home)
            else -> go(Screen.Home)
        }
    }

    /** 処理中の表示を出して [block] を実行する。処理中なら何もしない。 */
    private fun work(text: String, block: suspend () -> Unit) {
        if (busy != null) return
        busy = text
        viewModelScope.launch {
            try {
                block()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                toast("処理できませんでした: ${e.message}")
            } catch (_: OutOfMemoryError) {
                toast("メモリが足りません")
            } finally {
                busy = null
            }
        }
    }

    private suspend fun <T> compute(f: () -> T): T = withContext(Dispatchers.Default) { f() }
    private suspend fun <T> io(f: () -> T): T = withContext(Dispatchers.IO) { f() }

    // ---------------------------------------------------------------- 撮影・読み込み → 四隅の調整

    /** これから撮影する画像の保存先。 */
    fun newSource(): Pair<Int, File> = nextId++.let { it to store.source(it) }

    fun discardSource(id: Int) {
        store.source(id).delete()
    }

    /** 撮影した画像 ([newSource] に保存済み) を受け取る。 */
    fun onCaptured(id: Int) = work("書類を検出しています…") {
        val (bitmap, det) = openNew(id)
        if (settings.mode == Mode.Single || settings.confirm) {
            startEdit(id, bitmap, det)
            return@work
        }
        // 連続撮影: そのままページにしてカメラに戻る
        busy = "補正しています…"
        addPage(makePage(id, bitmap, det.quad, det.quad.takeIf { _ -> det.found }))
        if (!det.found) toast("未検出のため画像全体を使いました。一覧から調整できます")
    }

    /** 画像を読み込む。1 枚撮影モードで 1 つなら四隅の調整へ、それ以外は連続撮影のページに追加する。 */
    fun import(uris: List<Uri>) {
        if (uris.isEmpty()) return
        work("読み込んでいます…") {
            val one = uris.size == 1 && settings.mode == Mode.Single
            if (!one && settings.mode == Mode.Single) {
                updateSettings { it.copy(mode = Mode.Multi) }
                toast("複数の画像なので連続撮影 (PDF) モードにしました")
            }
            var added = 0
            for ((i, uri) in uris.withIndex()) {
                busy = "読み込んでいます… (${i + 1}/${uris.size})"
                val (id, file) = newSource()
                try {
                    io {
                        val input = getApplication<Application>().contentResolver.openInputStream(uri)
                            ?: throw IOException("ファイルを開けません")
                        input.use { file.outputStream().use { out -> it.copyTo(out) } }
                    }
                    val (bitmap, det) = openNew(id)
                    if (one) {
                        startEdit(id, bitmap, det)
                        return@work
                    }
                    addPage(makePage(id, bitmap, det.quad, det.quad.takeIf { _ -> det.found }))
                    added++
                } catch (e: IOException) {
                    discardSource(id)
                    toast("画像を読み込めませんでした: ${e.message}")
                }
            }
            if (added > 0) go(Screen.Pages)
        }
    }

    private suspend fun openNew(id: Int): Pair<Bitmap, Detection> {
        source = null // 先にメモリを解放
        val bitmap = io { decodeSource(store.source(id)) }
        source = id to bitmap
        return bitmap to compute { Detection.of(Native.autoQuad(bitmap)) }
    }

    private fun startEdit(id: Int, bitmap: Bitmap, det: Detection) {
        newId = id
        edit = EditTarget(null, bitmap, det.quad.takeIf { det.found }, det.quad)
        go(Screen.Edit)
    }

    /** 四隅の調整の「補正する」。 */
    fun commitEdit(quad: Quad) {
        val target = edit ?: return
        if (!Native.isConvex(quad.toArray())) {
            toast("四隅がねじれています。角の位置を確認してください")
            return
        }
        work("補正しています…") {
            if (target.page == null) {
                val id = newId ?: return@work
                val page = makePage(id, target.bitmap, quad, target.auto)
                newId = null
                if (settings.mode == Mode.Single) {
                    val old = single
                    single = page
                    old?.let { io { store.delete(it) } }
                } else {
                    addPage(page)
                }
                currentId = id
            } else {
                val page = find(target.page) ?: return@work
                setFlat(page.id, compute { Flat(target.bitmap, quad, settings.quality.maxSide) })
                replacePage(page, render(page.copy(rev = page.rev + 1, quad = quad)))
            }
            edit = null
            go(Screen.Result)
        }
    }

    /** 撮り直す / キャンセル。 */
    fun cancelEdit() {
        val isNew = edit?.page == null
        edit = null
        newId?.let(::discardSource)
        newId = null
        go(if (isNew) Screen.Camera else Screen.Result)
    }

    // ---------------------------------------------------------------- 補正処理

    private fun setFlat(id: Int, f: Flat) {
        flat?.second?.close()
        flat = id to f
    }

    private suspend fun makePage(id: Int, bitmap: Bitmap, quad: Quad, auto: Quad?): Page {
        setFlat(id, compute { Flat(bitmap, quad, settings.quality.maxSide) })
        return render(Page(id, 0, quad, auto, 0, settings.filter, 0, 0, gray = false, bilevel = false))
    }

    /** [flat] を [p] の回転・フィルタで仕上げてファイルに書く。 */
    private suspend fun render(p: Page): Page {
        val f = checkNotNull(flat) { "補正済み画像がありません" }.second
        val q = settings.quality.jpeg
        val (jpeg, thumb, bits) = listOf(store.jpeg(p), store.thumb(p), store.bits(p.id, p.rev)).map { it.path }
        val (w, h, gray, bilevel) = compute { f.render(p.rotation, p.filter.key, q, jpeg, thumb, bits) }
        return p.copy(width = w, height = h, gray = gray != 0, bilevel = bilevel != 0)
    }

    private suspend fun setPages(list: List<Page>) {
        pages = list
        io { store.save(list) }
    }

    private suspend fun addPage(p: Page) = setPages(pages + p)

    private suspend fun replacePage(old: Page, new: Page) {
        if (single?.id == new.id) single = new else setPages(pages.map { if (it.id == new.id) new else it })
        io { store.deleteRendered(old) }
    }

    private suspend fun ensureSource(id: Int): Bitmap {
        source?.let { (sid, b) -> if (sid == id) return b }
        source = null // 先にメモリを解放
        return io { decodeSource(store.source(id)) }.also { source = id to it }
    }

    /** 表示中のページのフィルタ・回転を変える。 */
    fun changeCurrent(filter: Filter? = null, rotateBy: Int = 0) {
        val page = current ?: return
        work("補正しています…") {
            if (flat?.first != page.id) {
                val bitmap = ensureSource(page.id)
                setFlat(page.id, compute { Flat(bitmap, page.quad, settings.quality.maxSide) })
            }
            val next = page.copy(
                rev = page.rev + 1,
                filter = filter ?: page.filter,
                rotation = (page.rotation + rotateBy) % 4,
            )
            replacePage(page, render(next))
            // 次に撮るページも同じフィルタにする
            if (filter != null) updateSettings { it.copy(filter = filter) }
        }
    }

    fun adjustCurrent() {
        val page = current ?: return
        work("読み込んでいます…") {
            edit = EditTarget(page.id, ensureSource(page.id), page.autoQuad, page.quad)
            go(Screen.Edit)
        }
    }

    // ---------------------------------------------------------------- ページ一覧

    fun openPage(id: Int) {
        currentId = id
        go(Screen.Result)
    }

    fun deletePage(id: Int) = work("削除しています…") {
        val page = pages.find { it.id == id } ?: return@work
        val onResult = currentId == id && screen == Screen.Result
        setPages(pages - page)
        io { store.delete(page) }
        if (onResult) go(if (pages.isEmpty()) Screen.Home else Screen.Pages)
    }

    fun movePage(id: Int, delta: Int) {
        val i = pages.indexOfFirst { it.id == id }
        val j = i + delta
        if (busy != null || i < 0 || j !in pages.indices) return
        pages = pages.toMutableList().apply { add(j, removeAt(i)) }
        store.save(pages)
    }

    fun clearPages() = work("削除しています…") {
        val old = pages
        setPages(emptyList())
        io { old.forEach(store::delete) }
    }

    // ---------------------------------------------------------------- 保存・共有

    private fun timestamp() = LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyyMMdd-HHmmss"))

    fun exportJpg(share: Boolean) {
        val page = current ?: return
        export(Output.Jpg, "scan-${timestamp()}", share) { store.jpeg(page).copyTo(it, overwrite = true) }
    }

    /** PDF を作る。[currentOnly] なら表示中の 1 ページだけ。 */
    fun exportPdf(share: Boolean, currentOnly: Boolean = false) {
        val list = if (currentOnly) listOfNotNull(current) else pages
        if (list.isEmpty()) return
        val typed = if (currentOnly) "" else sanitize(pdfName.trim().removeSuffix(".pdf"))
        val stem = typed.ifEmpty { "scan-${timestamp()}" }
        export(Output.Pdf, stem, share) { store.writePdf(list, settings.page, stem, it) }
    }

    private fun export(type: Output, stem: String, share: Boolean, write: (File) -> Unit) =
        work(if (share) "共有の準備をしています…" else "保存しています…") {
            val app = getApplication<Application>()
            val name = "$stem.${type.ext}"
            val file = shareFile(app, name)
            io { write(file) }
            if (share) {
                openShareSheet(app, file, type)
            } else {
                val size = file.length()
                try {
                    io { saveToDevice(app, file, name, type) }
                } finally {
                    file.delete()
                }
                toast("${type.label} に保存しました (${humanSize(size)})")
            }
        }
}
