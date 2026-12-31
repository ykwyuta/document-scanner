package dev.docscan

import android.content.Context
import androidx.core.content.edit

enum class Mode(val key: String) {
    /** 1 枚撮影 → JPG */
    Single("single"),

    /** 連続撮影 → PDF */
    Multi("multi"),
}

/** key は `docscan_core::Filter::from_key` と同じ */
enum class Filter(val key: String, val label: String, val detail: String) {
    Color("color", "くっきり", "くっきり (照明ムラ除去・地を白く)"),
    Original("original", "元の色", "元の色"),
    Gray("gray", "グレー", "グレー"),
    Bw("bw", "白黒", "白黒 (文字だけの書類向け・PDF が小さい)"),
}

enum class Quality(val key: String, val label: String, val maxSide: Int, val jpeg: Int) {
    Std("std", "標準 (長辺 2000px)", 2000, 85),
    High("high", "高画質 (長辺 3200px)", 3200, 92),
    Small("small", "小さめ (長辺 1400px・共有向け)", 1400, 75),
}

/** key は `docscan_core::PageSize::from_key` と同じ */
enum class PageSize(val key: String, val label: String) {
    Fit("fit", "画像に合わせる"),
    A4("a4", "A4"),
    Letter("letter", "レター"),
}

data class Settings(
    val mode: Mode = Mode.Single,
    val filter: Filter = Filter.Color,
    val quality: Quality = Quality.Std,
    val page: PageSize = PageSize.Fit,
    /** 連続撮影でも 1 枚ごとに四隅を確認する */
    val confirm: Boolean = false,
    /** カメラの最大解像度で撮影する */
    val hires: Boolean = true,
    /** 静止したら自動でシャッター */
    val auto: Boolean = false,
) {
    fun save(context: Context) = prefs(context).edit {
        putString("mode", mode.key)
        putString("filter", filter.key)
        putString("quality", quality.key)
        putString("page", page.key)
        putBoolean("confirm", confirm)
        putBoolean("hires", hires)
        putBoolean("auto", auto)
    }

    companion object {
        private fun prefs(context: Context) = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

        fun load(context: Context): Settings {
            val p = prefs(context)
            val d = Settings()
            return Settings(
                mode = Mode.entries.find { it.key == p.getString("mode", null) } ?: d.mode,
                filter = Filter.entries.find { it.key == p.getString("filter", null) } ?: d.filter,
                quality = Quality.entries.find { it.key == p.getString("quality", null) } ?: d.quality,
                page = PageSize.entries.find { it.key == p.getString("page", null) } ?: d.page,
                confirm = p.getBoolean("confirm", d.confirm),
                hires = p.getBoolean("hires", d.hires),
                auto = p.getBoolean("auto", d.auto),
            )
        }
    }
}
