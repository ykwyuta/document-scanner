package dev.docscan.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.docscan.Filter
import dev.docscan.Page
import dev.docscan.ScanViewModel
import dev.docscan.Screen
import dev.docscan.humanSize

/** 補正結果 (1 ページ)。 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ResultScreen(vm: ScanViewModel, page: Page) = Column(
    Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp),
    horizontalAlignment = Alignment.CenterHorizontally,
) {
    val index = vm.pages.indexOfFirst { it.id == page.id }
    val file = vm.jpegFile(page)
    Column(Modifier.widthIn(max = 720.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        FileImage(
            file,
            "補正結果",
            Modifier
                .fillMaxWidth()
                .height(with(LocalDensity.current) { (LocalWindowInfo.current.containerSize.height * 0.48f).toDp() })
                .clip(Radius)
                .background(Palette.well)
                .padding(10.dp),
        )
        val position = if (index >= 0) "${index + 1} / ${vm.pages.size} ページ · " else ""
        Note(
            "$position${page.width} × ${page.height} px · ${humanSize(file.length())}",
            Modifier.fillMaxWidth(),
            TextAlign.Center,
        )
        Segments {
            Filter.entries.forEach { f ->
                Segment(f.label, page.filter == f, selectedColor = Palette.accent2) { vm.changeCurrent(filter = f) }
            }
        }
        FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
            Chip("↺ 左に回転") { vm.changeCurrent(rotateBy = 3) }
            Chip("↻ 右に回転") { vm.changeCurrent(rotateBy = 1) }
            Chip("✂️ 四隅を調整") { vm.adjustCurrent() }
        }
        val wide = Modifier.fillMaxWidth()
        if (index < 0) {
            BigButton("💾 JPG を保存", wide, primary = true) { vm.exportJpg(share = false) }
            BigButton("📤 共有", wide) { vm.exportJpg(share = true) }
            BigButton("📄 PDF で保存", wide) { vm.exportPdf(share = false, currentOnly = true) }
            BigButton("📷 次を撮影", wide) { vm.go(Screen.Camera) }
        } else {
            BigButton("✓ ページ一覧へ", wide, primary = true) { vm.go(Screen.Pages) }
            BigButton("📷 撮影を続ける", wide) { vm.go(Screen.Camera) }
            BigButton("🗑 このページを削除", wide, danger = true) { vm.deletePage(page.id) }
        }
    }
}
