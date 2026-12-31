package dev.docscan.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.docscan.Page
import dev.docscan.ScanViewModel
import dev.docscan.Screen

/** ページ一覧 (連続撮影)。 */
@Composable
fun PagesScreen(vm: ScanViewModel) {
    var confirmClear by rememberSaveable { mutableStateOf(false) }
    val wide = Modifier.fillMaxWidth()
    LazyVerticalGrid(
        GridCells.Adaptive(130.dp),
        Modifier.fillMaxSize().padding(horizontal = 16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        row {
            Column(Modifier.padding(top = 16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("${vm.pages.size} ページ", Modifier.weight(1f), fontWeight = FontWeight.Bold)
                    if (vm.pages.isNotEmpty()) Chip("すべて削除") { confirmClear = true }
                }
                Note("ページをタップすると補正の変更・四隅の再調整ができます。")
            }
        }
        if (vm.pages.isEmpty()) {
            row { Note("まだページがありません", Modifier.padding(32.dp), TextAlign.Center) }
        }
        itemsIndexed(vm.pages, key = { _, p -> p.id }) { i, p -> PageCard(vm, i, p) }
        row {
            Column(Modifier.padding(bottom = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (vm.pages.isNotEmpty()) {
                    OutlinedTextField(
                        vm.pdfName,
                        { vm.pdfName = it },
                        wide,
                        label = { Text("ファイル名 (空なら日時)") },
                        singleLine = true,
                    )
                    BigButton("📄 PDF を保存", wide, primary = true) { vm.exportPdf(share = false) }
                    BigButton("📤 PDF を共有", wide) { vm.exportPdf(share = true) }
                }
                BigButton("📷 撮影を続ける", wide) { vm.go(Screen.Camera) }
                BigButton("← ホームへ", wide) { vm.go(Screen.Home) }
            }
        }
    }
    if (confirmClear) {
        AlertDialog(
            onDismissRequest = { confirmClear = false },
            text = { Text("撮影済みのページをすべて削除しますか?") },
            confirmButton = {
                TextButton({
                    confirmClear = false
                    vm.clearPages()
                }) { Text("削除", color = Palette.err) }
            },
            dismissButton = { TextButton({ confirmClear = false }) { Text("キャンセル") } },
        )
    }
}

/** 横幅いっぱいの行。 */
private fun LazyGridScope.row(content: @Composable () -> Unit) =
    item(span = { GridItemSpan(maxLineSpan) }) { content() }

@Composable
private fun PageCard(vm: ScanViewModel, i: Int, p: Page) = Column(
    Modifier.clip(RoundedCornerShape(12.dp)).background(Palette.panel).padding(8.dp),
    verticalArrangement = Arrangement.spacedBy(4.dp),
) {
    FileImage(
        vm.thumbFile(p),
        "${i + 1} ページ",
        Modifier
            .fillMaxWidth()
            .aspectRatio(3f / 4)
            .clip(RoundedCornerShape(6.dp))
            .background(Palette.well)
            .clickable(role = Role.Button) { vm.openPage(p.id) },
    )
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("${i + 1}", Modifier.weight(1f), fontWeight = FontWeight.Bold)
        Mini("◀", "前へ", i > 0) { vm.movePage(p.id, -1) }
        Mini("▶", "後ろへ", i < vm.pages.lastIndex) { vm.movePage(p.id, 1) }
        Mini("🗑", "削除", true) { vm.deletePage(p.id) }
    }
}

@Composable
private fun Mini(text: String, label: String, enabled: Boolean, onClick: () -> Unit) = Text(
    text,
    Modifier
        .alpha(if (enabled) 1f else 0.3f)
        .clip(RoundedCornerShape(8.dp))
        .clickable(enabled, role = Role.Button, onClick = onClick)
        .semantics { contentDescription = label }
        .size(38.dp)
        .padding(top = 8.dp),
    textAlign = TextAlign.Center,
)
