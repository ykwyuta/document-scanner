package dev.docscan.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.docscan.Filter
import dev.docscan.Mode
import dev.docscan.PageSize
import dev.docscan.Quality
import dev.docscan.ScanViewModel
import dev.docscan.Screen

@Composable
fun HomeScreen(vm: ScanViewModel) {
    val s = vm.settings
    val picker = rememberLauncherForActivityResult(PickMultipleVisualMedia()) { vm.import(it) }
    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(Modifier.widthIn(max = 720.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Document Scanner", fontSize = 18.sp, fontWeight = FontWeight.Bold)
                Text(
                    "端末内で処理",
                    Modifier.clip(CircleShape).background(Color(0xFF134E2A)).padding(horizontal = 8.dp),
                    color = Color(0xFF86EFAC),
                    fontSize = 11.sp,
                )
            }
            Note(
                "書類・ホワイトボード・本や雑誌を撮影して、\nまっすぐに補正した JPG / PDF にします。",
                Modifier.fillMaxWidth(),
                TextAlign.Center,
            )
            Segments {
                Segment("📄 1 枚撮影", s.mode == Mode.Single, "JPG で保存") {
                    vm.updateSettings { it.copy(mode = Mode.Single) }
                }
                Segment("📚 連続撮影", s.mode == Mode.Multi, "PDF にまとめる") {
                    vm.updateSettings { it.copy(mode = Mode.Multi) }
                }
            }
            HomeButton(
                "📷",
                "カメラで撮影",
                if (s.mode == Mode.Single) "撮影 → 四隅を調整 → JPG" else "ページを続けて撮影 → PDF",
                primary = true,
            ) { vm.go(Screen.Camera) }
            HomeButton("🖼️", "画像を読み込む", "撮影済みの写真を補正する") {
                picker.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
            }
            if (s.mode == Mode.Multi && vm.pages.isNotEmpty()) {
                HomeButton("📚", "撮影済みの ${vm.pages.size} ページ", "確認・並べ替え・PDF 保存") { vm.go(Screen.Pages) }
            }
            Details("⚙️ 設定") { SettingsPanel(vm) }
            Details("使い方") { HowTo() }
            val uri = LocalUriHandler.current
            Note(
                "GPL-3.0-or-later · ソースコード",
                Modifier.fillMaxWidth().clickable { uri.openUri("https://github.com/ykwyuta/document-scanner") }
                    .padding(8.dp),
                TextAlign.Center,
            )
        }
    }
}

@Composable
private fun Details(title: String, content: @Composable () -> Unit) {
    var open by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().clip(Radius).background(Palette.panel)) {
        Text(
            (if (open) "▾ " else "▸ ") + title,
            Modifier.fillMaxWidth().clickable(role = Role.Button) { open = !open }.padding(16.dp),
            fontWeight = FontWeight.SemiBold,
        )
        if (open) {
            Column(
                Modifier.padding(start = 16.dp, end = 16.dp, bottom = 16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) { content() }
        }
    }
}

@Composable
private fun SettingsPanel(vm: ScanViewModel) {
    val s = vm.settings
    Select("補正 (フィルタ) の初期値", Filter.entries, s.filter, { it.detail }) { v ->
        vm.updateSettings { it.copy(filter = v) }
    }
    Select("画質", Quality.entries, s.quality, { it.label }) { v -> vm.updateSettings { it.copy(quality = v) } }
    Select("PDF の用紙", PageSize.entries, s.page, { it.label }) { v -> vm.updateSettings { it.copy(page = v) } }
    Check("連続撮影でも 1 枚ごとに四隅を確認する", s.confirm) { v -> vm.updateSettings { it.copy(confirm = v) } }
    Check("カメラの最大解像度で撮影する", s.hires) { v -> vm.updateSettings { it.copy(hires = v) } }
}

@Composable
private fun <T> Select(label: String, options: List<T>, value: T, text: (T) -> String, onSelect: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Note(label)
        Box {
            Text(
                text(value) + "  ▾",
                Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(Palette.panel2)
                    .clickable(role = Role.DropdownList) { open = true }
                    .padding(12.dp),
            )
            DropdownMenu(open, { open = false }) {
                options.forEach {
                    DropdownMenuItem({ Text(text(it)) }, onClick = {
                        open = false
                        onSelect(it)
                    })
                }
            }
        }
    }
}

@Composable
private fun Check(label: String, checked: Boolean, onChange: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().toggleable(checked, role = Role.Checkbox, onValueChange = onChange).heightIn(min = 48.dp),
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Checkbox(checked, null)
    Text(label, fontSize = 15.sp)
}

@Composable
private fun HowTo() {
    listOf(
        "「1 枚撮影」か「連続撮影」を選んで「カメラで撮影」。書類が枠内に入ると緑の枠で検出されます。",
        "シャッターを押すと、四隅の調整画面になります。● をドラッグすると拡大鏡を見ながら角を合わせられます (辺の中央の ● で辺ごと移動)。",
        "「補正する」で長方形に補正。くっきり / 元の色 / グレー / 白黒 を選び、必要なら回転します。",
        "1 枚撮影は JPG、連続撮影は撮ったページをまとめて PDF で保存・共有できます。連続撮影ではページを後から開いて四隅を調整し直せます。",
        "「自動」を ON にすると、書類が静止したときに自動でシャッターを切ります (ページをめくりながらの連続撮影に便利)。",
    ).forEachIndexed { i, t -> Text("${i + 1}. $t", fontSize = 15.sp) }
    Note("画像は端末の外に送信されません (このアプリは通信の権限を持っていません)。")
}
