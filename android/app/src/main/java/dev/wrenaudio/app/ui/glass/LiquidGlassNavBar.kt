package dev.wrenaudio.app.ui.glass

import android.database.ContentObserver
import android.graphics.Canvas as AndroidCanvas
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.RenderEffect
import android.graphics.RenderNode
import android.graphics.RuntimeShader
import android.graphics.Shader
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.annotation.RequiresApi
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Canvas as ComposeCanvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.sin
import kotlin.math.sqrt

private val BAR_CAPSULE_HEIGHT_DP = 60.dp
private val SEARCH_BUTTON_GAP_DP = 10.dp
private val HIGHLIGHT_INSET_DP = 4.dp
private const val BLUR_DP = 19.2f // Morphe Reddit default: 60% * 32dp
private const val SATURATION = 1.4f // Morphe Reddit GlassNavigationBarBlur.SATURATION
private const val GLASS_OPACITY_BLURRED = 0.42f // Morphe Reddit: 70% * 0.60 frosted
private const val GLASS_OPACITY_FALLBACK = 0.70f // Morphe Reddit: 70% tinted fallback
private const val RIM_BAND = 0.42f
private const val SPRING_MS = 600L
private const val SPRING_SPEED = 2.0 * PI / 0.4
private const val SPRING_DAMPING = 0.65
private const val SLIDE_MS = 280L
private const val HOLD_GROW_MS = 180L
private const val STRETCH_SHARE = 0.22f
private const val STRETCH_THIN = 0.12f
private const val BUBBLE_SWELL = 0.08f
private const val HOLD_SWELL = 0.12f
private const val CENTRE_MAGNIFY = 0.10f
private const val RIM_BEND = 0.14f
private const val HOLD_BEND = 1.5f
private const val MAX_PULL = 0.8f

class LiquidGlassBackdropState internal constructor() {
    internal var pageNode: RenderNode? = null
    internal var blurNode: RenderNode? = null
    internal var rimNode: RenderNode? = null
    internal var actionRimNode: RenderNode? = null
    internal var lensNode: RenderNode? = null
    internal var rimShader: RuntimeShader? = null
    internal var lensShader: RuntimeShader? = null
    internal var shadersBroken = false
    internal var recordedVersion by mutableLongStateOf(0L)
    internal var pageWidth = 0
    internal var pageHeight = 0
    internal var pageOrigin by mutableStateOf(Offset.Zero)
    internal var hasBackdrop by mutableStateOf(false)

    internal fun dispose() {
        pageNode?.discardDisplayList()
        blurNode?.discardDisplayList()
        rimNode?.discardDisplayList()
        actionRimNode?.discardDisplayList()
        lensNode?.discardDisplayList()
        pageNode = null
        blurNode = null
        rimNode = null
        actionRimNode = null
        lensNode = null
        rimShader = null
        lensShader = null
        pageWidth = 0
        pageHeight = 0
        hasBackdrop = false
    }
}

@Composable
fun rememberLiquidGlassBackdropState(): LiquidGlassBackdropState {
    val state = remember { LiquidGlassBackdropState() }
    DisposableEffect(state) { onDispose { state.dispose() } }
    return state
}

/** Apply to the page behind the bar, not to a parent that also contains the bar. */
fun Modifier.recordLiquidGlassBackdrop(state: LiquidGlassBackdropState): Modifier =
    onGloballyPositioned { state.pageOrigin = it.positionInRoot() }.drawWithContent {
        val original = drawContext.canvas
        val native = original.nativeCanvas
        if (Build.VERSION.SDK_INT < 31 || !native.isHardwareAccelerated ||
            size.width <= 0f || size.height <= 0f
        ) {
            state.hasBackdrop = false
            drawContent()
            return@drawWithContent
        }

        val width = ceil(size.width).toInt()
        val height = ceil(size.height).toInt()
        val node = state.pageNode ?: RenderNode("Wren glass page").apply {
            setClipToBounds(false)
            state.pageNode = this
        }
        node.setPosition(0, 0, width, height)
        val recording = try {
            node.beginRecording(width, height)
        } catch (_: RuntimeException) {
            state.hasBackdrop = false
            drawContent()
            return@drawWithContent
        }
        try {
            drawContext.canvas = ComposeCanvas(recording)
            drawContent()
        } finally {
            drawContext.canvas = original
            node.endRecording()
        }
        try {
            native.drawRenderNode(node)
        } catch (_: RuntimeException) {
            state.hasBackdrop = false
            drawContent()
            return@drawWithContent
        }
        state.pageWidth = width
        state.pageHeight = height
        state.hasBackdrop = true
        state.recordedVersion++
    }

@Immutable
data class LiquidGlassTab(
    val label: String,
    val icon: ImageVector,
    val selectedIcon: ImageVector = icon,
)

@Composable
fun LiquidGlassNavBar(
    tabs: List<LiquidGlassTab>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    backdropState: LiquidGlassBackdropState,
    pageBackground: Color,
    actionIcon: ImageVector,
    actionContentDescription: String,
    onActionClick: () -> Unit,
    modifier: Modifier = Modifier,
    actionAccent: Color? = null,
    darkTheme: Boolean = isSystemInDarkTheme(),
) {
    val reduceMotion = rememberReducedMotion()
    val selection = selectedIndex.coerceIn(0, tabs.lastIndex.coerceAtLeast(0))
    val select by rememberUpdatedState(onSelect)
    val haptics by rememberUpdatedState(LocalHapticFeedback.current)
    val bubble = remember { BubbleMotion(selection) }
    val renderer = remember(backdropState) { GlassRenderer(backdropState) }
    var origin by remember { mutableStateOf<Offset?>(null) }
    val primaryText = if (darkTheme) Color(0xFFF5F5F7) else Color(0xFF1D1D1F)
    val secondaryText = if (darkTheme) Color(0xFF8E8E93) else Color(0xFF6E6E73)

    LaunchedEffect(selection, bubble.dragging, reduceMotion) {
        val target = selection.toFloat()
        val start = bubble.center
        bubble.stretch = 0f
        bubble.swell = 0f
        if (!bubble.dragging || reduceMotion) {
            if (!reduceMotion && abs(target - start) > 0.001f) {
                animateFrames(SPRING_MS) { _, elapsed ->
                    val seconds = elapsed / 1_000.0
                    val dampedSpeed = SPRING_SPEED * sqrt(1.0 - SPRING_DAMPING * SPRING_DAMPING)
                    val decay = exp(-SPRING_DAMPING * SPRING_SPEED * seconds)
                    val phase = dampedSpeed * seconds
                    val spring = 1.0 - decay * (
                        cos(phase) + SPRING_DAMPING * SPRING_SPEED / dampedSpeed * sin(phase)
                    )
                    val slide = (elapsed / SLIDE_MS).coerceIn(0f, 1f)
                    val pulse = sin(PI * slide).toFloat()
                    bubble.center = start + (target - start) * spring.toFloat()
                    bubble.stretch = pulse * abs(target - start).coerceAtMost(1f)
                    bubble.swell = BUBBLE_SWELL * pulse
                }
            }
            bubble.center = target
            bubble.stretch = 0f
            bubble.swell = 0f
        }
    }

    LaunchedEffect(bubble.pressed, reduceMotion) {
        val target = if (bubble.pressed && !reduceMotion) 1f else 0f
        val start = bubble.hold
        if (!reduceMotion && start != target) {
            animateFrames(HOLD_GROW_MS) { progress, _ ->
                val eased = 1f - (1f - progress) * (1f - progress)
                bubble.hold = start + (target - start) * eased
            }
        }
        bubble.hold = target
    }

    Box(
        modifier = modifier.fillMaxWidth().navigationBarsPadding()
            .padding(start = 16.dp, end = 16.dp, bottom = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        val layoutDirection = LocalLayoutDirection.current
        CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
            Row(
                modifier = Modifier.widthIn(max = 420.dp).fillMaxWidth()
                    .height(BAR_CAPSULE_HEIGHT_DP)
                    .onGloballyPositioned { origin = it.positionInRoot() }
                    .graphicsLayer { clip = false }
                    .drawBehind {
                        val actionSize = BAR_CAPSULE_HEIGHT_DP.roundToPx().toFloat()
                            .coerceAtMost(size.width)
                        val gap = if (tabs.isEmpty()) 0f else
                            SEARCH_BUTTON_GAP_DP.roundToPx().toFloat()
                                .coerceAtMost(size.width - actionSize)
                        val pillWidth = if (tabs.isEmpty()) 0f else size.width - actionSize - gap
                        renderer.draw(
                            canvas = drawContext.canvas.nativeCanvas,
                            position = origin,
                            width = size.width,
                            height = size.height,
                            pillWidth = pillWidth,
                            actionSize = actionSize,
                            density = density,
                            inset = HIGHLIGHT_INSET_DP.toPx(),
                            tabCount = tabs.size,
                            bubble = bubble,
                            dark = darkTheme,
                            background = pageBackground.toArgb(),
                            accent = actionAccent,
                        )
                    },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (tabs.isNotEmpty()) {
                    Row(
                        modifier = Modifier.weight(1f).fillMaxHeight()
                            .clip(CircleShape)
                            .selectableGroup()
                            .pointerInput(tabs.size, selectedIndex, reduceMotion) {
                                awaitEachGesture {
                                    val down = awaitFirstDown(
                                        requireUnconsumed = false,
                                        pass = PointerEventPass.Initial,
                                    )
                                    val slot = size.width.toFloat() / tabs.size
                                    if (slot <= 0f) return@awaitEachGesture
                                    fun indexAt(x: Float) =
                                        (x / slot).toInt().coerceIn(0, tabs.lastIndex)

                                    var crossedTab = indexAt(down.position.x)
                                    var horizontal = false
                                    bubble.pressed = true
                                    try {
                                        while (true) {
                                            val event = awaitPointerEvent(PointerEventPass.Initial)
                                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                                            if (event.changes.any { it.id != down.id && it.pressed }) break
                                            if (change.isConsumed || !change.position.x.isFinite()) break
                                            if (!change.pressed) {
                                                if (horizontal) {
                                                    change.consume()
                                                    select(indexAt(change.position.x))
                                                }
                                                // Leave ordinary taps to the selectable child.
                                                break
                                            }
                                            if (!horizontal) {
                                                val dx = abs(change.position.x - down.position.x)
                                                val dy = abs(change.position.y - down.position.y)
                                                if (dy > viewConfiguration.touchSlop && dy >= dx) break
                                                horizontal = dx > viewConfiguration.touchSlop && dx > dy
                                            }
                                            if (horizontal) {
                                                change.consume()
                                                val tab = indexAt(change.position.x)
                                                bubble.dragging = true
                                                if (!reduceMotion) {
                                                    bubble.center = (change.position.x / slot - 0.5f)
                                                        .coerceIn(0f, tabs.lastIndex.toFloat())
                                                }
                                                if (tab != crossedTab) {
                                                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                                    crossedTab = tab
                                                }
                                            }
                                        }
                                    } finally {
                                        bubble.pressed = false
                                        bubble.dragging = false
                                    }
                                }
                            },
                    ) {
                        tabs.forEachIndexed { index, tab ->
                            val selected = index == selection
                            val tint = if (selected) primaryText else secondaryText.copy(alpha = 0.72f)
                            var focused by remember { mutableStateOf(false) }
                            val focusOutline = if (focused) {
                                Modifier.border(1.dp, secondaryText, CircleShape)
                            } else {
                                Modifier
                            }
                            Column(
                                modifier = Modifier.weight(1f).fillMaxHeight()
                                    .then(focusOutline)
                                    .onFocusChanged { focused = it.isFocused }
                                    .selectable(
                                        selected = selected,
                                        // The moving glass lens already provides touch feedback.
                                        interactionSource = null,
                                        indication = null,
                                        role = Role.Tab,
                                        onClick = { select(index) },
                                    )
                                    .semantics { contentDescription = tab.label },
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.Center,
                            ) {
                                Icon(
                                    imageVector = if (selected) tab.selectedIcon else tab.icon,
                                    contentDescription = null,
                                    modifier = Modifier.size(22.dp),
                                    tint = tint,
                                )
                                CompositionLocalProvider(LocalLayoutDirection provides layoutDirection) {
                                    Text(
                                        text = tab.label,
                                        color = tint,
                                        fontSize = 10.sp,
                                        fontWeight = FontWeight.Medium,
                                        letterSpacing = 0.4.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.padding(top = 2.dp).clearAndSetSemantics {},
                                    )
                                }
                            }
                        }
                    }
                    Box(Modifier.width(SEARCH_BUTTON_GAP_DP))
                } else {
                    Box(Modifier.weight(1f))
                }
                Box(
                    modifier = Modifier.size(BAR_CAPSULE_HEIGHT_DP).clip(CircleShape)
                        .clickable(role = Role.Button, onClick = onActionClick)
                        .semantics { contentDescription = actionContentDescription },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(actionIcon, contentDescription = null, modifier = Modifier.size(22.dp), tint = primaryText)
                }
            }
        }
    }
}

@Composable
private fun rememberReducedMotion(): Boolean {
    val resolver = LocalContext.current.contentResolver
    val setting = Settings.Global.ANIMATOR_DURATION_SCALE
    fun disabled() = Settings.Global.getFloat(resolver, setting, 1f) == 0f
    var reduced by remember(resolver) { mutableStateOf(disabled()) }
    DisposableEffect(resolver) {
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) { reduced = disabled() }
        }
        resolver.registerContentObserver(Settings.Global.getUriFor(setting), false, observer)
        reduced = disabled()
        onDispose { resolver.unregisterContentObserver(observer) }
    }
    return reduced
}

private class BubbleMotion(selection: Int) {
    var center by mutableFloatStateOf(selection.toFloat())
    var stretch by mutableFloatStateOf(0f)
    var swell by mutableFloatStateOf(0f)
    var hold by mutableFloatStateOf(0f)
    var pressed by mutableStateOf(false)
    var dragging by mutableStateOf(false)
}

private suspend fun animateFrames(durationMs: Long, update: (progress: Float, millis: Float) -> Unit) {
    val start = withFrameNanos { it }
    do {
        val elapsed = withFrameNanos { (it - start) / 1_000_000f }.coerceAtMost(durationMs.toFloat())
        update(elapsed / durationMs, elapsed)
    } while (elapsed < durationMs)
}

private data class BlurRegion(
    val left: Float,
    val top: Float,
    val width: Int,
    val height: Int,
    val radius: Float,
    val background: Int,
    val recording: Long,
)

private data class LensGeometry(
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
    val margin: Int,
    val hold: Float,
)

private class GlassRenderer(private val state: LiquidGlassBackdropState) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val shapes = Path()
    private val lensClip = Path()
    private val pill = RectF()
    private val action = RectF()
    private val bubble = RectF()
    private val edge = RectF()
    private var blurRegion: BlurRegion? = null
    private var blurEffect: RenderEffect? = null
    private var rimDirty = true
    private var lensGeometry: LensGeometry? = null

    fun draw(
        canvas: AndroidCanvas,
        position: Offset?,
        width: Float,
        height: Float,
        pillWidth: Float,
        actionSize: Float,
        density: Float,
        inset: Float,
        tabCount: Int,
        bubble: BubbleMotion,
        dark: Boolean,
        background: Int,
        accent: Color?,
    ) {
        if (width <= 0f || height <= 0f || actionSize <= 0f) return
        pill.set(0f, 0f, pillWidth, height)
        val actionHeight = minOf(actionSize, height)
        action.set(width - actionSize, (height - actionHeight) / 2f, width, (height + actionHeight) / 2f)
        shapes.rewind()
        if (!pill.isEmpty) shapes.addCapsule(pill)
        shapes.addCapsule(action)

        val radius = BLUR_DP * density
        val margin = ceil(radius).toInt()
        val blurred = if (Build.VERSION.SDK_INT >= 31 && position != null &&
            state.hasBackdrop && canvas.isHardwareAccelerated
        ) {
            val relative = position - state.pageOrigin
            drawBlur(canvas, relative, width, height, radius, margin, background)
        } else {
            false
        }

        if (blurred && Build.VERSION.SDK_INT >= 33 && !state.shadersBroken) {
            try {
                drawRims(canvas, margin)
            } catch (_: RuntimeException) {
                state.shadersBroken = true
            }
        }

        val tint = if (dark) {
            Color(0xFF1C1C1E).copy(alpha = if (blurred) GLASS_OPACITY_BLURRED else GLASS_OPACITY_FALLBACK)
        } else {
            Color(0xFFF2F2F7).copy(alpha = if (blurred) GLASS_OPACITY_BLURRED else GLASS_OPACITY_FALLBACK)
        }
        val actionTint = accent?.let { lerp(tint, it.copy(alpha = tint.alpha), 0.22f) } ?: tint
        fill(canvas, pill, tint.toArgb())
        fill(canvas, action, actionTint.toArgb())
        val sheen = if (dark) 0x22FFFFFF else 0x40FFFFFF
        fade(canvas, pill, sheen, 0x00FFFFFF)
        fade(canvas, action, sheen, 0x00FFFFFF)

        if (tabCount > 0 && pillWidth > 0f) {
            drawBubble(canvas, bubble, tabCount, inset, density, margin, blurred, dark, tint)
        }
        drawEdge(canvas, pill, density, dark)
        drawEdge(canvas, action, density, dark)
    }

    @RequiresApi(31)
    private fun drawBlur(
        canvas: AndroidCanvas,
        position: Offset,
        width: Float,
        height: Float,
        radius: Float,
        margin: Int,
        background: Int,
    ): Boolean {
        val page = state.pageNode ?: return false
        if (!page.hasDisplayList()) return false
        val node = state.blurNode ?: RenderNode("Wren glass blur").also { state.blurNode = it }
        val area = BlurRegion(
            left = position.x - margin,
            top = position.y - margin,
            width = ceil(width).toInt() + 2 * margin,
            height = ceil(height).toInt() + 2 * margin,
            radius = radius,
            background = background,
            // Later releases update the shared child display list without rebuilding the crop.
            recording = if (Build.VERSION.SDK_INT == 31) state.recordedVersion else 0L,
        )
        return try {
            if (blurRegion != area || !node.hasDisplayList()) {
                val resetEffect = blurEffect == null || blurRegion?.radius != radius
                if (resetEffect) {
                    val matrix = ColorMatrix().apply { setSaturation(SATURATION) }
                    blurEffect = RenderEffect.createChainEffect(
                        RenderEffect.createBlurEffect(radius, radius, Shader.TileMode.CLAMP),
                        RenderEffect.createColorFilterEffect(ColorMatrixColorFilter(matrix)),
                    )
                }
                node.setPosition(0, 0, area.width, area.height)
                val recording = node.beginRecording(area.width, area.height)
                try {
                    recording.drawColor(background)
                    recording.translate(-area.left, -area.top)
                    recording.drawRenderNode(page)
                } finally {
                    node.endRecording()
                }
                if (resetEffect || Build.VERSION.SDK_INT == 31) node.setRenderEffect(blurEffect)
                rimDirty = rimDirty || blurRegion?.width != area.width ||
                    blurRegion?.height != area.height || blurRegion?.radius != radius
                blurRegion = area
            }
            drawClippedNode(canvas, shapes, node, margin)
            true
        } catch (_: RuntimeException) {
            blurRegion = null
            false
        }
    }

    @RequiresApi(33)
    private fun drawRims(canvas: AndroidCanvas, margin: Int) {
        val source = state.blurNode ?: return
        val shader = state.rimShader ?: RuntimeShader(RIM_SHADER).also { state.rimShader = it }
        if (!pill.isEmpty) {
            val node = state.rimNode ?: RenderNode("Wren glass rim").also { state.rimNode = it }
            drawRim(canvas, source, node, shader, pill, margin)
        }
        val node = state.actionRimNode ?: RenderNode("Wren glass action rim").also { state.actionRimNode = it }
        drawRim(canvas, source, node, shader, action, margin)
        rimDirty = false
    }

    @RequiresApi(33)
    private fun drawRim(
        canvas: AndroidCanvas,
        source: RenderNode,
        node: RenderNode,
        shader: RuntimeShader,
        rect: RectF,
        margin: Int,
    ) {
        if (rimDirty || !node.hasDisplayList()) {
            setBox(shader, rect, margin)
            shader.setFloatUniform("band", radius(rect) * RIM_BAND)
            recordShaderInput(node, source)
            node.setRenderEffect(RenderEffect.createRuntimeShaderEffect(shader, "content"))
        }
        canvas.withSave {
            translate(-margin.toFloat(), -margin.toFloat())
            drawRenderNode(node)
        }
    }

    private fun drawBubble(
        canvas: AndroidCanvas,
        motion: BubbleMotion,
        tabCount: Int,
        inset: Float,
        density: Float,
        margin: Int,
        blurred: Boolean,
        dark: Boolean,
        tint: Color,
    ) {
        val slot = pill.width() / tabCount
        val baseWidth = slot - inset * 2f
        val baseHeight = pill.height() - inset * 2f
        if (baseWidth <= 0f || baseHeight <= 0f) return
        val swell = (1f + motion.swell) * (1f + HOLD_SWELL * motion.hold) - 1f
        val width = (baseWidth * (1f + swell + STRETCH_SHARE * motion.stretch))
            .coerceAtMost(pill.width())
        val height = (baseHeight * (1f + swell - STRETCH_THIN * motion.stretch))
            .coerceAtMost(pill.height())
        val edgeInset = minOf(inset, (pill.width() - width) / 2f)
        val center = ((motion.center + 0.5f) * slot).coerceIn(
            width / 2f + edgeInset,
            (pill.width() - width / 2f - edgeInset).coerceAtLeast(width / 2f + edgeInset),
        )
        bubble.set(center - width / 2f, (pill.height() - height) / 2f,
            center + width / 2f, (pill.height() + height) / 2f)
        if (Build.VERSION.SDK_INT >= 33 && blurred && !state.shadersBroken) {
            try {
                drawLens(canvas, margin, motion)
                fill(canvas, bubble, tint.toArgb())
            } catch (_: RuntimeException) {
                state.shadersBroken = true
            }
        }
        fill(canvas, bubble, if (dark) 0x24FFFFFF else 0x12000000)
        fade(canvas, bubble, if (dark) 0x40FFFFFF else 0x8CFFFFFF.toInt(), 0x00FFFFFF)
        fade(canvas, bubble, if (dark) 0xB0FFFFFF.toInt() else 0xF0FFFFFF.toInt(),
            if (dark) 0x28FFFFFF else 0x66FFFFFF, density)
    }

    @RequiresApi(33)
    private fun drawLens(canvas: AndroidCanvas, margin: Int, motion: BubbleMotion) {
        val source = state.blurNode ?: return
        val shader = state.lensShader ?: RuntimeShader(LENS_SHADER).also { state.lensShader = it }
        val node = state.lensNode ?: RenderNode("Wren glass lens").also { state.lensNode = it }
        val geometry = LensGeometry(bubble.left, bubble.top, bubble.right, bubble.bottom, margin, motion.hold)
        if (!node.hasDisplayList() || node.width != source.width || node.height != source.height) {
            recordShaderInput(node, source)
            lensGeometry = null
        }
        if (lensGeometry != geometry) {
            val strength = 1f + motion.hold * HOLD_BEND
            val middle = (CENTRE_MAGNIFY * strength).coerceAtMost(MAX_PULL)
            val rim = (RIM_BEND * strength).coerceIn(0f, MAX_PULL - middle)
            setBox(shader, bubble, margin)
            shader.setFloatUniform("magnify", middle)
            shader.setFloatUniform("bend", rim)
            node.setRenderEffect(RenderEffect.createRuntimeShaderEffect(shader, "content"))
            lensGeometry = geometry
        }
        lensClip.rewind()
        lensClip.addCapsule(bubble)
        drawClippedNode(canvas, lensClip, node, margin)
    }

    @RequiresApi(33)
    private fun setBox(shader: RuntimeShader, rect: RectF, margin: Int) {
        shader.setFloatUniform("box", rect.left + margin, rect.top + margin,
            rect.right + margin, rect.bottom + margin)
        shader.setFloatUniform("radius", radius(rect))
    }

    private fun recordShaderInput(node: RenderNode, source: RenderNode) {
        node.setPosition(0, 0, source.width, source.height)
        val recording = node.beginRecording()
        try {
            recording.drawRenderNode(source)
        } finally {
            node.endRecording()
        }
    }

    private fun drawClippedNode(canvas: AndroidCanvas, path: Path, node: RenderNode, margin: Int) {
        canvas.withSave {
            clipPath(path)
            translate(-margin.toFloat(), -margin.toFloat())
            drawRenderNode(node)
        }
    }

    // Morphe Reddit GlassStrength.CLEAR + Frosted: no drop shadow or outer outline,
    // only the single 1dp top-lit inner light edge gradient.
    private fun drawEdge(canvas: AndroidCanvas, rect: RectF, density: Float, dark: Boolean) {
        if (rect.isEmpty || rect.width() <= density * 2f || rect.height() <= density * 2f) return
        edge.set(rect)
        edge.inset(density / 2f, density / 2f)
        fade(canvas, edge, if (dark) 0x40FFFFFF else 0xB3FFFFFF.toInt(),
            if (dark) 0x0DFFFFFF else 0x14000000, density)
    }

    private fun fill(canvas: AndroidCanvas, rect: RectF, color: Int) {
        if (rect.isEmpty) return
        paint.color = color
        paint.style = Paint.Style.FILL
        val r = radius(rect)
        canvas.drawRoundRect(rect, r, r, paint)
    }

    private fun fade(canvas: AndroidCanvas, rect: RectF, from: Int, to: Int, stroke: Float = 0f) {
        if (rect.isEmpty) return
        paint.color = android.graphics.Color.WHITE
        paint.shader = LinearGradient(0f, rect.top, 0f, rect.bottom, from, to, Shader.TileMode.CLAMP)
        paint.style = if (stroke > 0f) Paint.Style.STROKE else Paint.Style.FILL
        paint.strokeWidth = stroke
        val r = radius(rect)
        try {
            canvas.drawRoundRect(rect, r, r, paint)
        } finally {
            paint.shader = null
        }
    }

    private fun Path.addCapsule(rect: RectF) {
        val r = radius(rect)
        addRoundRect(rect, r, r, Path.Direction.CW)
    }

    private fun radius(rect: RectF) = minOf(rect.width(), rect.height()) / 2f
}

private inline fun AndroidCanvas.withSave(block: AndroidCanvas.() -> Unit) {
    val checkpoint = save()
    try {
        block()
    } finally {
        restoreToCount(checkpoint)
    }
}

private const val RIM_SHADER = """
    uniform shader content;
    uniform float4 box;
    uniform float radius;
    uniform float band;
    half4 main(float2 p) {
      float2 mid = (box.xy + box.zw) * 0.5;
      float2 hs = (box.zw - box.xy) * 0.5;
      float2 q = abs(p - mid) - (hs - float2(radius));
      float d = length(max(q, float2(0.0))) + min(max(q.x, q.y), 0.0) - radius;
      float inside = clamp(0.5 - d, 0.0, 1.0);
      if (inside <= 0.0) return half4(0.0);
      float2 side = sign(p - mid);
      float2 normal = q.x > 0.0 && q.y > 0.0 ? normalize(q) * side
          : (q.x > q.y ? float2(side.x, 0.0) : float2(0.0, side.y));
      float depth = max(0.0, -d);
      float2 source = depth < band ? p - normal * (2.0 * (band - depth)) : p;
      return content.eval(source) * inside;
    }
"""

private const val LENS_SHADER = """
    uniform shader content;
    uniform float4 box;
    uniform float radius;
    uniform float magnify;
    uniform float bend;

    half4 main(float2 xy) {
      float2 center = mix(box.xy, box.zw, 0.5);
      float2 extent = box.zw - center;
      float2 cornerDelta = abs(xy - center) + radius - extent;
      float2 outer = max(cornerDelta, float2(0.0));
      float distanceToEdge = radius - length(outer)
          - min(0.0, max(cornerDelta.x, cornerDelta.y));
      if (distanceToEdge <= -0.5) {
        return half4(0);
      }
      float edgeFraction = clamp(1.0 - distanceToEdge / max(radius, 1.0), 0.0, 1.0);
      float pull = magnify + bend * edgeFraction * edgeFraction;
      half coverage = half(clamp(distanceToEdge + 0.5, 0.0, 1.0));
      return coverage * content.eval(mix(xy, center, pull));
    }
"""
