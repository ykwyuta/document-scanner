package dev.docscan.ui

import android.graphics.BitmapFactory
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** 配色は Web 版 (web/style.css) と同じ。 */
object Palette {
    val bg = Color(0xFF0F172A)
    val well = Color(0xFF0B1222)
    val panel = Color(0xFF1E293B)
    val panel2 = Color(0xFF273449)
    val line = Color(0xFF334155)
    val text = Color(0xFFE2E8F0)
    val muted = Color(0xFF94A3B8)
    val accent = Color(0xFF22C55E)
    val accent2 = Color(0xFF16A34A)
    val warn = Color(0xFFF59E0B)
    val err = Color(0xFFF87171)
}

val Radius = RoundedCornerShape(14.dp)

@Composable
fun DocScanTheme(content: @Composable () -> Unit) = MaterialTheme(
    colorScheme = darkColorScheme(
        primary = Palette.accent,
        onPrimary = Color.White,
        background = Palette.bg,
        onBackground = Palette.text,
        surface = Palette.bg,
        onSurface = Palette.text,
        onSurfaceVariant = Palette.muted,
        surfaceContainer = Palette.panel2,
        surfaceContainerHigh = Palette.panel,
        surfaceContainerHighest = Palette.panel2,
        outline = Palette.line,
        error = Palette.err,
    ),
    content = content,
)

@Composable
fun BigButton(
    text: String,
    modifier: Modifier = Modifier,
    primary: Boolean = false,
    danger: Boolean = false,
    onClick: () -> Unit,
) = OutlinedButton(
    onClick = onClick,
    modifier = modifier.heightIn(min = 56.dp),
    shape = Radius,
    border = BorderStroke(1.dp, if (primary) Palette.accent else Palette.line),
    colors = ButtonDefaults.outlinedButtonColors(
        containerColor = if (primary) Palette.accent2 else Palette.panel,
        contentColor = if (primary) Color.White else if (danger) Palette.err else Palette.text,
    ),
    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 10.dp),
) { Text(text, fontSize = 17.sp, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center) }

/** アイコンと説明の付いた大きなボタン (ホーム画面)。 */
@Composable
fun HomeButton(icon: String, title: String, detail: String, primary: Boolean = false, onClick: () -> Unit) = Row(
    Modifier
        .fillMaxWidth()
        .clip(Radius)
        .background(if (primary) Palette.accent2 else Palette.panel)
        .clickable(role = Role.Button, onClick = onClick)
        .heightIn(min = 88.dp)
        .padding(horizontal = 20.dp, vertical = 14.dp),
    horizontalArrangement = Arrangement.spacedBy(14.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Text(icon, fontSize = 32.sp)
    Column {
        Text(title, fontSize = 17.sp, fontWeight = FontWeight.Bold, color = if (primary) Color.White else Palette.text)
        Text(detail, fontSize = 14.sp, color = if (primary) Color(0xFFDCFCE7) else Palette.muted)
    }
}

@Composable
fun Chip(
    text: String,
    modifier: Modifier = Modifier,
    container: Color = Palette.panel2,
    border: Color = Palette.line,
    onClick: () -> Unit,
) = OutlinedButton(
    onClick = onClick,
    modifier = modifier.heightIn(min = 44.dp),
    shape = CircleShape,
    border = BorderStroke(1.dp, border),
    colors = ButtonDefaults.outlinedButtonColors(containerColor = container, contentColor = Palette.text),
    contentPadding = PaddingValues(horizontal = 14.dp, vertical = 6.dp),
) { Text(text, fontSize = 15.sp, maxLines = 1) }

/** 横に並んだ選択肢 (1 つだけ選べる)。 */
@Composable
fun Segments(content: @Composable RowScope.() -> Unit) = Row(
    Modifier.fillMaxWidth().clip(Radius).background(Palette.panel).padding(4.dp),
    horizontalArrangement = Arrangement.spacedBy(4.dp),
    content = content,
)

@Composable
fun RowScope.Segment(
    text: String,
    selected: Boolean,
    detail: String? = null,
    selectedColor: Color = Palette.panel2,
    onClick: () -> Unit,
) = Column(
    Modifier
        .weight(1f)
        .clip(RoundedCornerShape(10.dp))
        .background(if (selected) selectedColor else Color.Transparent)
        .selectable(selected, role = Role.Tab, onClick = onClick)
        .heightIn(min = 48.dp)
        .padding(4.dp),
    horizontalAlignment = Alignment.CenterHorizontally,
    verticalArrangement = Arrangement.Center,
) {
    val color = if (selected) Palette.text else Palette.muted
    Text(text, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = color, maxLines = 1)
    if (detail != null) Text(detail, fontSize = 12.sp, color = color)
}

@Composable
fun Note(text: String, modifier: Modifier = Modifier, align: TextAlign = TextAlign.Start) =
    Text(text, modifier, color = Palette.muted, fontSize = 14.sp, textAlign = align)

/** ファイルの画像を表示する。 */
@Composable
fun FileImage(file: File, description: String?, modifier: Modifier = Modifier, scale: ContentScale = ContentScale.Fit) {
    // 読み込み終わるまでは前の画像を出しておく
    val image by produceState<ImageBitmap?>(null, file) {
        val loaded = withContext(Dispatchers.IO) { BitmapFactory.decodeFile(file.path) }
        if (loaded != null) {
            loaded.setHasMipMap(true)
            value = loaded.asImageBitmap()
        }
    }
    Box(modifier, contentAlignment = Alignment.Center) {
        image?.let { Image(it, description, Modifier.fillMaxSize(), contentScale = scale) }
    }
}
