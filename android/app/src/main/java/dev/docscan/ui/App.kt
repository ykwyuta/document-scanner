package dev.docscan.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.docscan.ScanViewModel
import dev.docscan.Screen

@Composable
fun App(vm: ScanViewModel) = DocScanTheme {
    Surface(Modifier.fillMaxSize(), color = Palette.bg) {
        BackHandler(vm.screen != Screen.Home || vm.busy != null) { vm.back() }
        Box(Modifier.safeDrawingPadding()) {
            when (vm.screen) {
                Screen.Home -> HomeScreen(vm)
                Screen.Camera -> CameraScreen(vm)
                Screen.Edit -> vm.edit?.let { EditScreen(vm, it) }
                Screen.Result -> vm.current?.let { ResultScreen(vm, it) }
                Screen.Pages -> PagesScreen(vm)
            }
        }
        vm.busy?.let { Busy(it) }
    }
}

/** 処理中の表示。下の画面を操作できないようにする。 */
@Composable
private fun Busy(text: String) = Column(
    Modifier
        .fillMaxSize()
        .background(Color(0x99020617))
        .clickable(remember { MutableInteractionSource() }, indication = null) {},
    horizontalAlignment = Alignment.CenterHorizontally,
    verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
) {
    CircularProgressIndicator(trackColor = Palette.line)
    Text(text, fontWeight = FontWeight.SemiBold)
}
