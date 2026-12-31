package dev.docscan

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import androidx.core.content.FileProvider
import java.io.File
import java.io.IOException
import kotlin.math.max
import kotlin.math.roundToInt

/** 読み込む画像の長辺の上限 (px)。これより大きな写真は縮小してメモリを節約する。 */
private const val MAX_SOURCE_SIDE = 4000

/** 画像 (JPEG / PNG / HEIC など) をデコードする。EXIF の向きは ImageDecoder が適用する。 */
fun decodeSource(file: File): Bitmap {
    val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { d, info, _ ->
        d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        d.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
        val (w, h) = info.size.width to info.size.height
        val k = MAX_SOURCE_SIDE.toDouble() / max(w, h)
        if (k < 1) d.setTargetSize(max(1, (w * k).roundToInt()), max(1, (h * k).roundToInt()))
    }
    val argb = if (bitmap.config == Bitmap.Config.ARGB_8888) bitmap else bitmap.copy(Bitmap.Config.ARGB_8888, false)
    // 調整画面で大きく縮小して表示するため
    argb.setHasMipMap(true)
    return argb
}

enum class Output(val mime: String, val ext: String, val label: String) {
    Jpg("image/jpeg", "jpg", "写真/DocumentScanner"),
    Pdf("application/pdf", "pdf", "ダウンロード/DocumentScanner"),
}

/** 端末の共有の保存先 (JPG は写真、PDF はダウンロード) に保存する。権限は要らない。 */
fun saveToDevice(context: Context, file: File, name: String, type: Output) {
    val (collection, dir) = when (type) {
        Output.Jpg -> MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY) to
            Environment.DIRECTORY_PICTURES
        Output.Pdf -> MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY) to
            Environment.DIRECTORY_DOWNLOADS
    }
    val resolver = context.contentResolver
    val values = ContentValues().apply {
        put(MediaStore.MediaColumns.DISPLAY_NAME, name)
        put(MediaStore.MediaColumns.MIME_TYPE, type.mime)
        put(MediaStore.MediaColumns.RELATIVE_PATH, "$dir/DocumentScanner")
        put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    val uri = resolver.insert(collection, values) ?: throw IOException("保存先を作れません")
    try {
        (resolver.openOutputStream(uri) ?: throw IOException("保存先に書き込めません")).use { out ->
            file.inputStream().use { it.copyTo(out) }
        }
        resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
    } catch (e: Exception) {
        resolver.delete(uri, null, null)
        throw e
    }
}

/** 共有シートに渡すファイルの置き場所。前に共有したものは、読み終わっているはずの 1 時間後以降に消す。 */
fun shareFile(context: Context, name: String): File {
    val dir = File(context.cacheDir, "share").apply { mkdirs() }
    val limit = System.currentTimeMillis() - 3_600_000
    dir.listFiles()?.filter { it.lastModified() < limit }?.forEach { it.delete() }
    return File(dir, name)
}

fun openShareSheet(context: Context, file: File, type: Output) {
    val uri: Uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    val send = Intent(Intent.ACTION_SEND).apply {
        this.type = type.mime
        putExtra(Intent.EXTRA_STREAM, uri)
        clipData = android.content.ClipData.newRawUri(file.name, uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    context.startActivity(Intent.createChooser(send, file.name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

/** ファイル名に使えない文字を置き換える。 */
fun sanitize(s: String) = s.map { if (it in "\\/:*?\"<>|" || it.isISOControl()) '_' else it }.joinToString("")

fun humanSize(n: Long) =
    if (n >= 1024 * 1024) "%.1f MB".format(n / (1024.0 * 1024.0)) else "${(n + 1023) / 1024} KB"
