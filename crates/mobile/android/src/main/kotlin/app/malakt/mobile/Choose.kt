package app.malakt.mobile

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.io.File
import java.util.UUID
import kotlin.math.floor
import kotlin.math.roundToInt
import org.json.JSONArray
import org.json.JSONObject

const val OWN_SCENE = "file:"
private const val PHOTO = 2048

fun sceneFile(context: Context, scene: String): File {
    val path = scene.removePrefix(OWN_SCENE)
    return if (path.startsWith("/")) File(path) else File(context.filesDir, path)
}

fun readScene(context: Context, scene: String, dark: Boolean, most: Int): Bitmap? {
    val read = { options: BitmapFactory.Options ->
        if (scene.startsWith(OWN_SCENE)) BitmapFactory.decodeFile(sceneFile(context, scene).path, options)
        else context.assets.open("$scene-${if (dark) "dark" else "light"}.jpg").use { BitmapFactory.decodeStream(it, null, options) }
    }
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    read(bounds)
    if (bounds.outWidth <= 0) return null
    var sample = 1
    while (bounds.outWidth / (sample * 2) >= most) sample *= 2
    return read(BitmapFactory.Options().apply { inSampleSize = sample })
}

@Composable
fun ScenePicture(scene: String, dark: Boolean, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val picture by produceState<ImageBitmap?>(null, scene, dark) {
        value = offMain { runCatching { readScene(context, scene, dark, 480)?.asImageBitmap() }.getOrNull() }
    }
    picture?.let { Image(it, null, modifier, contentScale = ContentScale.Crop) }
}

@Composable
private fun Tile(on: Boolean, tag: String, run: () -> Unit, picture: @Composable () -> Unit, label: @Composable () -> Unit) = Column(
    Modifier.fillMaxWidth().semantics { selected = on }.press(tag, active = C.primary.copy(alpha = .4f), corner = Round.lg, run = run),
    Arrangement.spacedBy(s(.5f)),
) {
    Box(Modifier.edge(2.dp, if (on) C.primary else Color.Transparent, RoundedCornerShape(Round.md + 3.dp)).padding(3.dp)) {
        picture()
        if (on) Box(Modifier.align(Alignment.BottomEnd).padding(s(2)).size(s(5)).clip(CircleShape).background(C.primary), contentAlignment = Alignment.Center) {
            Icon("check", size = rem(.8f), tint = C.primaryText)
        }
    }
    Box(Modifier.padding(horizontal = 2.dp)) { label() }
}

@Composable
private fun Tiles(least: Dp, gap: Dp = s(1), content: @Composable () -> Unit) = Layout(content, Modifier.fillMaxWidth()) { measurables, limits ->
    val between = gap.roundToPx()
    val wide = if (limits.hasBoundedWidth) limits.maxWidth else least.roundToPx() * 2 + between
    val columns = maxOf(2, (wide + between) / (least.roundToPx() + between))
    val each = maxOf(0, (wide - between * (columns - 1)) / columns)
    val rows = measurables.map { it.measure(Constraints.fixedWidth(each)) }.chunked(columns)
    val high = rows.sumOf { row -> row.maxOf { it.height } } + between * maxOf(0, rows.size - 1)
    layout(wide, high) {
        var top = 0
        for (row in rows) {
            row.forEachIndexed { column, tile -> tile.placeRelative(column * (each + between), top) }
            top += row.maxOf { it.height } + between
        }
    }
}

@Composable
private fun Bar(wide: Float, high: Float, color: Color) = Box(Modifier.fillMaxWidth(wide).height(u(high)).clip(CircleShape).background(color))

private fun frame(high: Int, fill: Color) = Modifier.fillMaxWidth().height(u(high)).clip(RoundedCornerShape(Round.md)).background(fill).border(1.dp, C.border, RoundedCornerShape(Round.md))

@Composable
fun Themes(m: Mobile, row: JSONObject, saves: Boolean = true) = Tiles(u(124)) {
    for (choice in row.rows("choices")) {
        val id = choice.text("id")
        val own = choice.optBoolean("own")
        val on = choice.optBoolean("on")
        val name = choice.text("name")
        Box {
            Tile(on, "theme:$id", { m.act("put", "kind" to "settings", "id" to "", "key" to "preset", "value" to id) }, { ThemePicture(choice) }) {
                Box(Modifier.heightIn(min = s(6)).then(if (own) Modifier.tap(tag = "theme-name:$id") { m.naming = id } else Modifier), contentAlignment = Alignment.CenterStart) {
                    Name(m, id, name, Modifier.fillMaxWidth(), whole = true) {
                        m.act("put", "kind" to "settings", "id" to "", "key" to "rename.$id", "value" to it)
                    }
                }
            }
            if (own) Box(Modifier.align(Alignment.TopEnd).padding(6.dp)) {
                Btn(icon = "trash", size = Big.XS, tip = tr("削除"), tag = "theme-remove:$id") {
                    m.layers.confirm(tr("テーマを削除"), tr("「{name}」を削除します。元に戻せません。", "name" to name), tr("削除する")) {
                        m.act("put", "kind" to "settings", "id" to "", "key" to "remove.$id", "value" to name)
                    }
                }
            }
        }
    }
    if (saves) Tile(false, "theme-save", {
        val names = row.rows("choices").map { it.text("name") }.toSet()
        val name = generateSequence(1) { it + 1 }.map { if (it == 1) tr("新しいテーマ") else tr("新しいテーマ {n}", "n" to it) }.first { it !in names }
        m.act("put", "kind" to "settings", "id" to "", "key" to "presetName", "value" to name) {
            m.run {
                val all = m.read(screen("settings", "q" to "")).rows("pages").flatMap { it.rows("sections") }.flatMap { it.rows("rows") }
                m.naming = all.first { it.text("id") == "Themes" }.rows("choices").firstOrNull { it.text("name") == name }?.text("id").orEmpty()
            }
        }
    }, {
        Box(Modifier.fillMaxWidth().height(u(56)).dashed(C.border, Round.md), contentAlignment = Alignment.Center) { Icon("plus", size = rem(1), tint = C.mutedText) }
    }) {
        Box(Modifier.heightIn(min = s(6)), contentAlignment = Alignment.CenterStart) { Txt(tr("今のテーマを保存"), lines = 1) }
    }
}

@Composable
private fun ThemePicture(choice: JSONObject) {
    val dark = when (choice.text("mode")) {
        "dark" -> true
        "light" -> false
        else -> Look.dark
    }
    val colors = choice.obj(if (dark) "dark" else "light")
    val page = hex(colors.text("page"))
    val ink = if (dark) Color.White else Color.Black
    val scene = choice.text("scene")
    val floating = choice.optBoolean("floating")
    val panel = if (scene.isEmpty()) ink.copy(alpha = .06f).compositeOver(page) else page.copy(alpha = 1f - choice.optInt("clear", 40) / 100f)
    val shape = RoundedCornerShape(if (floating) u(4) else 0.dp)
    Box(frame(56, page)) {
        if (scene.isNotEmpty()) ScenePicture(scene, dark, Modifier.fillMaxSize())
        Row(Modifier.fillMaxSize().padding(if (floating) u(6) else 1.dp), Arrangement.spacedBy(if (floating) u(3) else u(1))) {
            Box(Modifier.width(u(22)).fillMaxHeight().clip(shape).background(panel))
            Column(Modifier.weight(1f).fillMaxHeight().clip(shape).background(panel).padding(u(5)), Arrangement.spacedBy(u(4))) {
                Box(Modifier.size(u(26), u(5)).clip(CircleShape).background(hex(colors.text("accent"))))
                Bar(1f, 3f, ink.copy(alpha = .45f))
                Bar(.6f, 3f, ink.copy(alpha = .3f))
            }
        }
    }
}

@Composable
fun Layouts(m: Mobile, row: JSONObject) = Tiles(u(124)) {
    for (choice in row.rows("choices")) {
        val id = choice.text("id")
        Tile(id == row.text("value"), "layout:$id", { m.put(row, id) }, { LayoutPicture(id) }) {
            Box(Modifier.heightIn(min = s(6)), contentAlignment = Alignment.CenterStart) { Txt(choice.text("name"), lines = 1) }
        }
    }
}

@Composable
private fun LayoutPicture(id: String) {
    val float = id == "float"
    val part = { round: Boolean ->
        val shape = RoundedCornerShape(if (round) u(4) else 0.dp)
        Modifier.clip(shape).background(C.background).edge(1.dp, C.border, shape).padding(u(4))
    }
    val dim = C.mutedText.copy(alpha = .5f)
    val side: @Composable (Modifier, Boolean) -> Unit = { modifier, accent ->
        Column(modifier.fillMaxHeight().then(part(float)), Arrangement.spacedBy(u(3))) {
            Bar(.7f, 4f, if (accent) C.primary else dim)
            Bar(1f, 3f, dim)
            Bar(.8f, 3f, dim)
        }
    }
    val over = id == "overlay" || id == "cards" || float
    Box(frame(56, C.muted)) {
        Row(Modifier.fillMaxSize().padding(if (float) u(5) else 0.dp), Arrangement.spacedBy(if (float) u(4) else 0.dp)) {
            if (id == "cards") Column(Modifier.weight(1f).fillMaxHeight().padding(u(3)), Arrangement.spacedBy(u(3))) {
                repeat(3) { Box(Modifier.weight(1f).fillMaxWidth().then(part(true)), contentAlignment = Alignment.CenterStart) { Bar(.7f, 3f, dim) } }
            } else Column(Modifier.weight(1f).fillMaxHeight().then(part(float)), Arrangement.spacedBy(u(3))) {
                for (wide in listOf(.8f, .6f, .7f, .5f)) Bar(wide, 3f, dim)
            }
            if (!over) side(Modifier.width(u(30)), true)
            if (id == "three") side(Modifier.width(u(30)), false)
        }
        if (over) Box(Modifier.align(Alignment.CenterEnd).width(u(44)).fillMaxHeight().rise(Rise.High, 0.dp)) { side(Modifier.fillMaxWidth(), true) }
    }
}

fun Mobile.pickScene(row: JSONObject) = layers.dialog(tr("背景の画像")) { layer ->
    val m = this@pickScene
    val now = Look.scene
    val put = { scene: String -> m.act("put", "kind" to "settings", "id" to "", "key" to "Scene", "value" to scene) }
    val context = LocalContext.current
    val pick = rememberLauncherForActivityResult(OpenDocument()) { uri ->
        if (uri != null) m.run {
            m.staged(uri) { file ->
                val name = "scenes/${UUID.randomUUID()}/${file.nameWithoutExtension}.jpg"
                offMain { keepPhoto(file, File(context.filesDir, name)) }
                put(OWN_SCENE + if (m.mirrored) File(context.filesDir, name).path else name)
            }
        }
    }
    val tile: @Composable (Boolean, String, String, () -> Unit, @Composable BoxScope.() -> Unit) -> Unit = { on, tag, label, run, picture ->
        Tile(on, tag, run, { Box(frame(80, C.muted), contentAlignment = Alignment.Center, content = picture) }) {
            Txt(label, lines = 1)
        }
    }
    Tiles(u(152)) {
        for (choice in row.rows("choices")) {
            val id = choice.text("id")
            tile(id == now, "scene:$id", choice.text("name"), { put(id) }) {
                if (id.isEmpty()) Icon("x", tint = C.mutedText) else ScenePicture(id, Look.dark, Modifier.fillMaxSize())
            }
        }
        val own = now.startsWith(OWN_SCENE)
        tile(own, "scene:file", if (own) now.substringAfterLast('/') else tr("画像を選ぶ"), { pick.launch(arrayOf("image/*")) }) {
            if (own) ScenePicture(now, Look.dark, Modifier.fillMaxSize()) else Icon("upload", tint = C.mutedText)
        }
    }
}

fun keepPhoto(from: File, to: File) {
    val image = checkNotNull(BitmapFactory.decodeFile(from.path)) { tr("画像を読めませんでした") }
    val scale = PHOTO / maxOf(image.width, image.height).toFloat()
    val fitted = if (scale >= 1f) image else Bitmap.createScaledBitmap(image, (image.width * scale).roundToInt(), (image.height * scale).roundToInt(), true)
    checkNotNull(to.parentFile).mkdirs()
    to.outputStream().use { check(fitted.compress(Bitmap.CompressFormat.JPEG, 90, it)) { tr("画像を保存できませんでした") } }
}

internal val Navy = Color(0xff17223b)

fun Mobile.pickAppIcon(row: JSONObject) = layers.dialog(row.text("name"), 520.dp) { AppIcons(this@pickAppIcon, row) }

@Composable
private fun AppIcons(m: Mobile, row: JSONObject) {
    var icon by remember { mutableStateOf(row.text("value")) }
    var color by remember { mutableStateOf(palette.firstOrNull { it.second == row.text("tint") }?.first.orEmpty()) }
    var find by remember { mutableStateOf("") }
    val drawn = icon.isNotEmpty() && !icon.startsWith("custom")
    val put = { next: String, name: String ->
        icon = next
        color = name
        m.act("app_icon", "icon" to next.ifEmpty { null }, "color" to name.ifEmpty { null })
    }
    val image = rememberLauncherForActivityResult(OpenDocument()) { uri ->
        if (uri != null) m.run { m.staged(uri) { file -> put(m.send(edit("add_icon", "path" to file.absolutePath)).text("name"), "") } }
    }
    val found = view(m, screen("glyphs", "q" to find, "category" to null, "limit" to 320)) ?: return
    val names = found.strings("own") + found.strings("icons").filter { !it.startsWith("emoji-") }.take(160)
    val tint = if (drawn) palette.firstOrNull { it.first == color }?.second.orEmpty() else ""
    val home = found.strings("home").toSet()
    val cell: @Composable (String) -> Unit = { name ->
        AppCell(name, name, icon == name, tint) { put(name, if (name.startsWith("custom") || !drawn) "" else color) }
    }
    LaunchedEffect(names) { offMain { Art.load(names) } }
    Wrap(gap = s(1)) {
        val glyph = if (drawn) icon else "folder"
        Dot(Navy, drawn && color.isEmpty(), tr("標準")) { put(glyph, "") }
        for (choice in found.rows("colors")) Dot(hex(choice.text("tint")), drawn && color == choice.text("name"), choice.text("name")) { put(glyph, choice.text("name")) }
    }
    Line(Modifier.fillMaxWidth()) {
        Entry(find, { find = it }, Modifier.weight(1f), tr("アイコンを検索"), tag = "icon-search", icon = "search", clear = true)
        Btn(icon = "image-plus", fill = Fill.Ghost, tip = tr("画像を追加")) { image.launch(arrayOf("image/*")) }
    }
    val scroll = rememberLazyGridState()
    val outside = names.filter { it in home }
    val inside = names.filter { it !in home }
    LazyVerticalGrid(
        GridCells.FixedSize(u(52)), Modifier.fillMaxWidth().height(u(320)).fadingBar(scroll).testTag("app-icons"), scroll,
        verticalArrangement = Arrangement.spacedBy(s(1)), horizontalArrangement = Arrangement.spacedBy(s(1)),
    ) {
        val wide = { text: String, modifier: Modifier -> item(span = { GridItemSpan(maxLineSpan) }) { Quiet(text, modifier, Size.SM) } }
        if (names.isEmpty()) wide(tr("見つかりません。"), Modifier)
        if (find.isBlank() || home.isNotEmpty()) wide(tr("ホーム画面とアプリの中"), Modifier.padding(bottom = s(1)))
        if (find.isBlank()) item { AppCell("", tr("標準"), icon.isEmpty(), "") { put("", "") } }
        items(outside) { cell(it) }
        if (inside.isNotEmpty()) {
            wide(tr("アプリの中だけ"), Modifier.padding(vertical = s(1)))
            items(inside) { cell(it) }
        }
    }
}

@Composable
private fun AppCell(name: String, tip: String, on: Boolean, tint: String, run: () -> Unit) = Box(
    Modifier.size(u(52)).press("app-icon:$name", tip, active = C.secondaryHover, corner = Round.md, run = run)
        .border(1.dp, if (on) C.foreground else Color.Transparent, RoundedCornerShape(Round.md)).semantics { selected = on },
    contentAlignment = Alignment.Center,
) { AppFace(name, tint, u(34)) }

@Composable
private fun Dot(color: Color, on: Boolean, tip: String, run: () -> Unit) = Box(
    Modifier.size(u(40)).press("color:$tip", tip, active = C.secondaryHover, corner = Round.md, run = run)
        .border(1.dp, if (on) C.foreground else Color.Transparent, RoundedCornerShape(Round.md)).semantics { selected = on },
    contentAlignment = Alignment.Center,
) { Box(Modifier.size(u(24)).clip(CircleShape).background(color)) }

fun Mobile.pickFont(row: JSONObject) = layers.dialog(row.text("name"), u(440)) { FontPicker(this@pickFont, row) }

@Composable
private fun FontPicker(m: Mobile, first: JSONObject) {
    val id = first.text("id")
    val rows = view(m, screen("settings", "q" to ""))?.rows("pages").orEmpty().flatMap { it.rows("sections") }.flatMap { it.rows("rows") }
    val row = rows.firstOrNull { it.text("id") == id } ?: first
    val stock = row.text("stock")
    val saved = row.strings("fonts")
    var list by remember(saved) { mutableStateOf(saved) }
    var find by remember { mutableStateOf("") }
    val names = remember { Fonts.names }
    val shown = names.filter { it.contains(find.trim(), true) }
    val put: (List<String>) -> Unit = { next ->
        val before = list
        list = next
        m.run {
            try {
                m.send(edit("put", "kind" to "settings", "id" to "", "key" to id, "value" to if (next == listOf(stock)) "" else JSONArray(next).toString()))
                m.load()
            } catch (failure: Exception) {
                list = before
                throw failure
            }
        }
    }
    FontChain(list, put)
    Box(Modifier.fillMaxWidth().height(u(1)).background(C.border))
    Entry(find, { find = it }, Modifier.fillMaxWidth(), tr("フォントを検索"), icon = "search", clear = true)
    val scroll = rememberLazyListState()
    LazyColumn(Modifier.fillMaxWidth().height(u(300)).fadingBar(scroll).testTag("fonts"), scroll) {
        items(shown, key = { it }) { name ->
            val on = name in list
            Row(
                Modifier.fillMaxWidth().padding(end = s(4)).heightIn(min = u(40)).press("font:$name", active = C.primary.copy(alpha = .4f), corner = Round.md) {
                    if (!on) put(list + name) else if (list.size > 1) put(list - name)
                }.semantics { selected = on }.padding(horizontal = s(3)),
                Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
            ) {
                FontName(name, Modifier.weight(1f))
                Icon(if (on) "check" else "plus", size = rem(.875f), tint = if (on) C.primary else C.mutedText)
            }
        }
        if (shown.isEmpty()) item { Quiet(tr("見つかりません。"), size = Size.SM) }
    }
}

@Composable
private fun FontName(name: String, modifier: Modifier, missing: Boolean = false) = BasicText(
    name, modifier, style(Size.BASE, if (missing) C.mutedText else ink(), strike = missing).copy(fontFamily = Fonts.family(listOf(name)) ?: Look.family),
    overflow = TextOverflow.Ellipsis, maxLines = 1,
)

private fun <T> List<T>.moved(from: Int, to: Int) = toMutableList().also { it.add(to, it.removeAt(from)) }

@Composable
private fun FontChain(list: List<String>, put: (List<String>) -> Unit) {
    var from by remember(list) { mutableIntStateOf(-1) }
    var over by remember(list) { mutableIntStateOf(-1) }
    val high = u(40)
    val gap = s(1)
    val now by rememberUpdatedState(list)
    val save by rememberUpdatedState(put)
    Stack(Modifier.fillMaxWidth().testTag("font-chain"), gap) {
        list.forEachIndexed { index, name ->
            key(name) {
                val show = remember { Animatable(0f) }
                LaunchedEffect(Unit) { show.animateTo(1f, tween(Look.span(200), easing = Quint)) }
                Box(Modifier.graphicsLayer { alpha = show.value; translationY = (show.value - 1) * 7.5.dp.toPx() }) {
                    FontRow(index, name, list.size > 1, from == index, high, {
                        from = index
                        over = index
                    }, { over = (index + floor(it / (high + gap).toPx()).toInt()).coerceIn(now.indices) }, { kept ->
                        if (kept && from >= 0 && over != from) save(now.moved(from, over))
                        from = -1
                    }, { put(list - name) }, listOfNotNull(
                        CustomAccessibilityAction(tr("上へ")) { put(list.moved(index, index - 1)); true }.takeIf { index > 0 },
                        CustomAccessibilityAction(tr("下へ")) { put(list.moved(index, index + 1)); true }.takeIf { index < list.lastIndex },
                    ))
                    if (from >= 0 && over == index && from != index) Box(
                        Modifier.align(if (from < index) Alignment.BottomStart else Alignment.TopStart).offset(y = if (from < index) u(3) - 1.dp else 1.dp - u(3))
                            .padding(horizontal = s(2) + 1.dp).fillMaxWidth().height(u(2)).clip(CircleShape).background(C.ring).testTag("font-mark"),
                    )
                }
            }
        }
    }
}

@Composable
private fun FontRow(
    index: Int, name: String, many: Boolean, held: Boolean, high: Dp, start: () -> Unit, drag: Density.(Float) -> Unit, end: (Boolean) -> Unit, remove: () -> Unit,
    actions: List<CustomAccessibilityAction>,
) {
    val missing = !Fonts.has(name)
    val layers = LocalLayers.current
    val first by rememberUpdatedState(start)
    val along by rememberUpdatedState(drag)
    val last by rememberUpdatedState(end)
    Row(
        Modifier.fillMaxWidth().height(high).alpha(if (held) .4f else 1f).panel(C.background, C.border, Round.md)
            .semantics(true) { customActions = actions }.testTag("font-row:$index").padding(end = s(1)),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            Modifier.fillMaxHeight().testTag("font-grip:$index").pointerInput(Unit) {
                var at = 0f
                detectDragGestures({ first(); at = it.y }, { last(true) }, { last(false) }) { change, by ->
                    change.consume()
                    at += by.y
                    along(at)
                }
            }.padding(start = s(2), end = s(2)),
            Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
        ) {
            Icon("grip-vertical", size = rem(.875f), tint = C.mutedText)
            Quiet("${index + 1}", Modifier.width(u(16)), lines = 1)
        }
        Line(Modifier.weight(1f)) {
            FontName(name, Modifier.weight(1f), missing)
            if (missing) {
                var bounds by remember { mutableStateOf(Rect.Zero) }
                Icon(
                    "triangle-exclamation-point", Modifier.keep { bounds = it }.tap(tag = "font-missing:$index", label = tr("この端末にありません")) { layers.tip(tr("この端末にありません"), bounds) },
                    rem(.875f), C.warning,
                )
            }
            if (many) RemoveX(tr("外す"), "font-remove:$index", remove)
        }
    }
}

fun Mobile.pickPlace(row: JSONObject) = layers.dialog(row.text("name")) { layer ->
    val places = view(this@pickPlace, screen("places"))?.rows("rows") ?: return@dialog
    Stack(gap = s(.5f)) {
        for (place in places) {
            val id = place.text("id")
            SpaceChoice(place, id == row.text("value")) {
                layers.close(layer)
                put(row, id)
            }
        }
    }
}

fun Mobile.pickSpace(name: String) = layers.dialog(name) { layer ->
    val spaces = shell.rows("workspaces")
    if (spaces.isEmpty()) Quiet(tr("ワークスペースはありません。"), size = Size.SM)
    Stack(gap = s(.5f)) {
        for (space in spaces) SpaceChoice(space, false, "chevron-right") {
            layers.close(layer)
            spaceSettings(space.text("id"))
        }
    }
}

@Composable
private fun SpaceChoice(place: JSONObject, on: Boolean, trail: String = "check", run: () -> Unit) = Row(
    Modifier.fillMaxWidth().press("place:${place.text("id")}", active = C.accent, corner = Round.md, run = run).heightIn(min = u(36))
        .padding(start = u(12) + u(16) * place.optInt("depth"), end = s(3)),
    Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
) {
    Icon(place.text("icon"), size = u(16), tint = tint(place.text("tint"), C.foreground))
    Txt(place.text("name"), Modifier.weight(1f), Size.BASE, lines = 1)
    if (on || trail != "check") Icon(trail, size = rem(.875f), tint = if (on) C.primary else C.mutedText)
}

fun Mobile.pickExcept(id: String) = layers.dialog(if (id == "DonePeople") tr("知らせる担当者") else tr("知らせるワークスペース")) {
    val shown = view(this@pickExcept, screen("settings", "q" to "")) ?: return@dialog
    val row = shown.rows("pages").flatMap { it.rows("sections") }.flatMap { it.rows("rows") }.firstOrNull { it.text("id") == id } ?: return@dialog
    val choices = row.rows("choices")
    if (choices.isEmpty()) Quiet(if (id == "DonePeople") tr("ほかの担当者はいません。") else tr("ワークスペースはありません。"), size = Size.SM)
    Stack(gap = s(.5f)) {
        for (choice in choices) {
            val own = choice.text("id")
            Row(
                Modifier.fillMaxWidth().flips(choice.optBoolean("on")).press("except:$own", active = C.accent, corner = Round.md, role = Role.Checkbox) { act(if (id == "DonePeople") "except_person" else "except_workspace", "id" to own) }
                    .heightIn(min = u(36)).padding(start = u(12) + u(16) * choice.optInt("depth"), end = s(3)),
                Arrangement.spacedBy(s(2)), Alignment.CenterVertically,
            ) {
                Txt(choice.text("name"), Modifier.weight(1f), Size.BASE, lines = 1)
                if (choice.optBoolean("on")) Icon("check", size = rem(.875f), tint = C.primary)
            }
        }
    }
}

@Composable
fun Slider(value: Int, range: IntRange, modifier: Modifier = Modifier, tip: String = "", track: Brush? = null, live: Boolean = false, change: (Int) -> Unit) {
    var held by remember { mutableStateOf<Int?>(null) }
    val now = held ?: value
    val part = (now - range.first) / (range.last - range.first).coerceAtLeast(1).toFloat()
    val latest by rememberUpdatedState(change)
    BoxWithConstraints(
        modifier.height(28.dp).semantics {
            contentDescription = tip
            progressBarRangeInfo = ProgressBarRangeInfo(now.toFloat(), range.first.toFloat()..range.last.toFloat())
        }.testTag("slider:$tip").pointerInput(range) {
            awaitEachGesture {
                val at = { x: Float -> range.first + ((x - 8.dp.toPx()) / (size.width - 16.dp.toPx())).coerceIn(0f, 1f).times(range.last - range.first).roundToInt() }
                val down = awaitFirstDown()
                held = at(down.position.x)
                if (live) latest(held!!)
                drag(down.id) {
                    held = at(it.position.x)
                    if (live) latest(held!!)
                    it.consume()
                }
                held?.let(latest)
                held = null
            }
        },
        contentAlignment = Alignment.CenterStart,
    ) {
        val room = maxWidth - 16.dp
        Box(Modifier.fillMaxWidth().height(6.dp).clip(CircleShape).then(if (track != null) Modifier.background(track) else Modifier.background(C.primary.copy(alpha = .2f))))
        if (track == null) Box(Modifier.width(8.dp + room * part).height(6.dp).clip(CircleShape).background(C.primary))
        Box(
            Modifier.offset(x = room * part).size(16.dp).clip(CircleShape).background(C.background).border(1.dp, C.primary.copy(alpha = .5f), CircleShape),
        )
    }
}

private fun hsl(hue: Float, saturation: Float, light: Float) = Color.hsl(hue.coerceIn(0f, 360f), saturation.coerceIn(0f, 1f), light.coerceIn(0f, 1f))

private fun parts(color: Color): FloatArray {
    val most = maxOf(color.red, color.green, color.blue)
    val least = minOf(color.red, color.green, color.blue)
    val light = (most + least) / 2
    val span = most - least
    if (span == 0f) return floatArrayOf(0f, 0f, light)
    val saturation = span / (1 - kotlin.math.abs(2 * light - 1))
    val hue = when (most) {
        color.red -> ((color.green - color.blue) / span + 6) % 6
        color.green -> (color.blue - color.red) / span + 2
        else -> (color.red - color.green) / span + 4
    }
    return floatArrayOf(hue * 60, saturation, light)
}

fun hexText(color: Color) = "#%06x".format(color.toArgb() and 0xffffff)

@Composable
fun ColorWell(value: String, featured: List<String>, tip: String, tag: String, change: (String) -> Unit) {
    var bounds by remember { mutableStateOf(Rect.Zero) }
    val layers = LocalLayers.current
    val color = tint(value, C.foreground)
    Box(
        Modifier.keep { bounds = it }.size(rem(1.75f)).press(tag, tip, base = C.background, active = C.pressed, corner = Round.md) { layers.popup(bounds) { ColorPicker(value, featured, change) } }
            .border(1.dp, C.input, RoundedCornerShape(Round.md)).padding(4.dp),
    ) { Box(Modifier.fillMaxSize().clip(RoundedCornerShape(minOf(4.dp, Round.md))).background(color).border(1.dp, C.foreground.copy(alpha = .15f), RoundedCornerShape(minOf(4.dp, Round.md)))) }
}

@Composable
private fun ColorPicker(first: String, featured: List<String>, change: (String) -> Unit) {
    var color by remember { mutableStateOf(tint(first, C.foreground)) }
    var text by remember { mutableStateOf(hexText(tint(first, C.foreground))) }
    var hsl by remember { mutableStateOf(parts(tint(first, C.foreground))) }
    var kept by remember { mutableStateOf(text) }
    val set = { next: Color, keep: Boolean, save: Boolean ->
        color = next
        text = hexText(next)
        if (!keep) hsl = parts(next)
        if (save) {
            kept = hexText(next)
            change(kept)
        }
    }
    Popover(Modifier.width(u(236)), s(2)) {
        Stack(gap = s(3)) {
            val cell: @Composable RowScope.(Color) -> Unit = { shade ->
                Box(
                    Modifier.weight(1f).aspectRatio(1f).press("shade:${hexText(shade)}", hexText(shade), base = shade, active = shade.copy(alpha = .7f), corner = 4.dp) { set(shade, false, true) }
                        .border(if (hexText(shade) == hexText(color)) 2.dp else 1.dp, if (hexText(shade) == hexText(color)) C.foreground else C.foreground.copy(alpha = .1f), RoundedCornerShape(4.dp)),
                )
            }
            if (featured.isNotEmpty()) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1))) {
                for (shade in featured) cell(hex(shade))
                repeat((8 - featured.size).coerceAtLeast(0)) { Spacer(Modifier.weight(1f)) }
            }
            Stack(gap = s(1)) {
                for (light in listOf(.9f, .75f, .6f, .48f, .36f, .22f)) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(s(1))) {
                    cell(hsl(0f, 0f, light))
                    for (hue in listOf(0f, 28f, 48f, 140f, 190f, 220f, 270f)) cell(hsl(hue, .75f, light))
                }
            }
            Slider(hsl[0].roundToInt(), 0..360, Modifier.fillMaxWidth(), tr("色相"), Brush.horizontalGradient((0..6).map { hsl(it * 60f, 1f, .5f) }), true) {
                hsl = floatArrayOf(it.toFloat(), hsl[1], hsl[2])
                set(hsl(hsl[0], hsl[1], hsl[2]), true, false)
            }
            Slider((hsl[1] * 100).roundToInt(), 0..100, Modifier.fillMaxWidth(), tr("彩度"), Brush.horizontalGradient(listOf(hsl(hsl[0], 0f, hsl[2]), hsl(hsl[0], 1f, hsl[2]))), true) {
                hsl = floatArrayOf(hsl[0], it / 100f, hsl[2])
                set(hsl(hsl[0], hsl[1], hsl[2]), true, false)
            }
            Slider((hsl[2] * 100).roundToInt(), 0..100, Modifier.fillMaxWidth(), tr("明るさ"), Brush.horizontalGradient(listOf(Color.Black, hsl(hsl[0], hsl[1], .5f), Color.White)), true) {
                hsl = floatArrayOf(hsl[0], hsl[1], it / 100f)
                set(hsl(hsl[0], hsl[1], hsl[2]), true, false)
            }
            Line {
                Box(Modifier.size(s(6)).clip(RoundedCornerShape(Round.md)).background(color).border(1.dp, C.border, RoundedCornerShape(Round.md)))
                val fresh = Regex("#?[0-9a-fA-F]{6}").matches(text.trim()) && hexText(hex(text.trim())) != kept
                val typed = { if (fresh) set(hex(text.trim()), false, true) }
                Entry(text, { text = it }, Modifier.weight(1f), "#rrggbb", tr("色のコード"), "color-code", small = true, mono = true, done = typed)
                Btn(icon = "check", size = Big.S, tip = tr("決定"), tag = "color-done", enabled = fresh, fill = Fill.Primary) { typed() }
            }
        }
    }
}
