package dev.wrenaudio.app.ui

import android.content.Context
import android.net.Uri
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import dev.wrenaudio.app.ui.components.IconWell
import dev.wrenaudio.app.ui.components.PrimaryButton
import dev.wrenaudio.app.ui.components.QuietField
import dev.wrenaudio.app.ui.components.RoundIconAction
import dev.wrenaudio.app.ui.components.SecondaryButton
import dev.wrenaudio.app.ui.components.SectionGap
import dev.wrenaudio.app.ui.components.SegmentedControl
import dev.wrenaudio.app.ui.theme.WrenIcons
import dev.wrenaudio.app.ui.theme.WrenTheme
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

@Immutable
data class ManualPairingInput(val host: String = "", val port: String = "48120", val pin: String = "")

@Composable
fun PairingScreen(
    state: PairingUiState,
    input: ManualPairingInput,
    cameraGranted: Boolean,
    onInput: (ManualPairingInput) -> Unit,
    onTab: (PairingTab) -> Unit,
    onClose: () -> Unit,
    onCameraPermission: () -> Unit,
    onQr: (String) -> Unit,
    onScanFailure: () -> Unit,
    onRetry: () -> Unit,
    onPair: () -> Unit,
    onConfirmCode: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = WrenTheme.colors
    Column(
        modifier.fillMaxSize().statusBarsPadding().verticalScroll(rememberScrollState()).navigationBarsPadding()
            .padding(horizontal = 20.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.spacedBy(SectionGap),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            RoundIconAction(Icons.Rounded.Close, "Close", onClose, enabled = true)
            Text(
                if (state.verificationCode != null) "Confirm pairing" else "Pair a computer",
                style = WrenTheme.type.display,
                color = colors.textPrimary,
            )
            if (state.verificationCode == null) {
                Text("On your PC, open WrenAudio and choose Pair phone.",
                    style = WrenTheme.type.body, color = colors.textSecondary)
            }
        }

        val code = state.verificationCode
        if (code != null) {
            VerificationPane(code, state.awaitingPhoneConfirmation, onConfirmCode, onClose)
        } else {
            SegmentedControl(
                options = listOf("Scan code", "Enter code"),
                selected = state.tab.ordinal,
                onSelect = { onTab(PairingTab.entries[it]) },
                enabled = !state.connecting,
            )

            if (state.tab == PairingTab.Scan) {
                ScanPane(state, cameraGranted, onQr, onScanFailure, onCameraPermission, onRetry)
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        QuietField(input.host, { onInput(input.copy(host = it.take(253))) }, "PC address",
                            KeyboardOptions(keyboardType = KeyboardType.Uri), modifier = Modifier.weight(1f),
                            placeholder = "192.168.1.20", enabled = !state.connecting)
                        QuietField(input.port, { onInput(input.copy(port = digits(it, 5))) }, "Port",
                            KeyboardOptions(keyboardType = KeyboardType.Number), modifier = Modifier.width(112.dp),
                            enabled = !state.connecting)
                    }
                    PinField(input.pin, { onInput(input.copy(pin = it)) }, enabled = !state.connecting)
                    state.error?.let { PairingError(it) }
                    PrimaryButton("Pair", onPair, Modifier.fillMaxWidth(),
                        enabled = input.host.isNotBlank() && input.port.isNotBlank() && input.pin.length == 6,
                        loading = state.connecting)
                }
            }
        }
    }
}

@Composable
private fun VerificationPane(
    code: String,
    awaitingPhoneConfirmation: Boolean,
    onConfirmCode: () -> Unit,
    onCancel: () -> Unit,
) {
    val colors = WrenTheme.colors
    val shape = RoundedCornerShape(20.dp)
    Column(
        Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Box(
            Modifier.fillMaxWidth().background(colors.surfaceRaised, shape)
                .border(1.dp, colors.hairline, shape)
                .padding(horizontal = 20.dp, vertical = 24.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                code,
                style = WrenTheme.type.display.copy(fontFamily = FontFamily.Monospace),
                color = colors.textPrimary,
                textAlign = TextAlign.Center,
            )
        }
        if (awaitingPhoneConfirmation) {
            Text("Only continue if you just matched this code on your PC.",
                style = WrenTheme.type.body, color = colors.textSecondary, textAlign = TextAlign.Center)
            PrimaryButton("Codes match", onConfirmCode, Modifier.fillMaxWidth())
        } else {
            CircularProgressIndicator(Modifier.size(28.dp), color = colors.textPrimary,
                trackColor = Color.Transparent, strokeWidth = 2.dp)
            Text("Check that this code matches, then confirm on your PC.",
                style = WrenTheme.type.body, color = colors.textSecondary, textAlign = TextAlign.Center)
        }
        SecondaryButton("Cancel", onCancel, Modifier.fillMaxWidth())
    }
}

@Composable
private fun ScanPane(
    state: PairingUiState,
    cameraGranted: Boolean,
    onQr: (String) -> Unit,
    onScanFailure: () -> Unit,
    onCameraPermission: () -> Unit,
    onRetry: () -> Unit,
) {
    val colors = WrenTheme.colors
    Column(
        Modifier.fillMaxWidth(),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (cameraGranted || state.connecting) {
            Box(
                Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(28.dp))
                    .background(colors.surfaceRaised),
                contentAlignment = Alignment.Center,
            ) {
                if (state.scanning && cameraGranted) QrPreview(onQr, onScanFailure)
                Canvas(Modifier.matchParentSize()) {
                    val margin = 20.dp.toPx().coerceAtMost(size.minDimension / 4f)
                    val length = 24.dp.toPx().coerceAtMost(size.minDimension / 4f)
                    for (sideX in listOf(1f, -1f)) for (sideY in listOf(1f, -1f)) {
                        val x = if (sideX > 0f) margin else size.width - margin
                        val y = if (sideY > 0f) margin else size.height - margin
                        val start = Offset(x, y)
                        drawLine(Color.White, start, Offset(x + sideX * length, y), 2.dp.toPx(), StrokeCap.Round)
                        drawLine(Color.White, start, Offset(x, y + sideY * length), 2.dp.toPx(), StrokeCap.Round)
                    }
                }
                if (state.connecting) {
                    Box(
                        Modifier.matchParentSize().background(Color.Black.copy(alpha = 0.64f))
                            .semantics { liveRegion = LiveRegionMode.Polite },
                        contentAlignment = Alignment.Center,
                    ) {
                        Column(horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            CircularProgressIndicator(Modifier.size(28.dp), color = Color.White,
                                trackColor = Color.Transparent, strokeWidth = 2.dp)
                            Text("Pairing…", style = WrenTheme.type.body, color = Color.White)
                        }
                    }
                }
            }
            Text("Point your camera at the QR code.", style = WrenTheme.type.caption, color = colors.textSecondary,
                textAlign = TextAlign.Center)
        } else {
            IconWell(WrenIcons.PhotoCamera)
            Text("Camera access is needed to scan.", style = WrenTheme.type.body, color = colors.textSecondary,
                textAlign = TextAlign.Center)
            PrimaryButton("Allow camera", onCameraPermission, Modifier.fillMaxWidth())
        }
        state.error?.let {
            PairingError(it)
            SecondaryButton("Try again", onRetry, Modifier.fillMaxWidth())
        }
    }
}

@Composable
private fun PairingError(message: String) {
    Text(message, Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        style = WrenTheme.type.caption, color = WrenTheme.colors.danger)
}

@Composable
private fun PinField(value: String, onValueChange: (String) -> Unit, enabled: Boolean) {
    val colors = WrenTheme.colors
    var focused by remember { mutableStateOf(false) }
    val shape = RoundedCornerShape(16.dp)
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("PIN", style = WrenTheme.type.caption, color = colors.textSecondary)
        BasicTextField(
            value,
            { onValueChange(digits(it, 6)) },
            modifier = Modifier.fillMaxWidth().onFocusChanged { focused = it.isFocused }
                .semantics { contentDescription = "PIN" },
            enabled = enabled,
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
            decorationBox = { inner ->
                BoxWithConstraints(Modifier.fillMaxWidth()) {
                    val digitWidth = minOf(48.dp, maxWidth / 6f)
                    Row(
                        Modifier.fillMaxWidth().clearAndSetSemantics {},
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        repeat(6) { index ->
                            val active = focused && index == value.length.coerceAtMost(5)
                            Box(Modifier.size(digitWidth, 56.dp).background(colors.surfaceRaised, shape)
                                .border(1.dp, if (active) colors.textPrimary else colors.hairline, shape),
                                contentAlignment = Alignment.Center) {
                                Text(value.getOrNull(index)?.toString().orEmpty(),
                                    style = WrenTheme.type.title, color = colors.textPrimary)
                            }
                        }
                    }
                    Box(Modifier.matchParentSize().alpha(0f), contentAlignment = Alignment.CenterStart) { inner() }
                }
            },
        )
    }
}

private fun digits(text: String, max: Int): String = text.filter { it in '0'..'9' }.take(max)

@Composable
private fun QrPreview(onQr: (String) -> Unit, onFailure: () -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val qrCallback by rememberUpdatedState(onQr)
    val errorCallback by rememberUpdatedState(onFailure)
    val view = remember(context) {
        PreviewView(context).apply {
            scaleType = PreviewView.ScaleType.FILL_CENTER
            implementationMode = PreviewView.ImplementationMode.COMPATIBLE
        }
    }
    DisposableEffect(context, owner, view) {
        bindScanner(context, view, owner, { qrCallback(it) }, { errorCallback() })
    }
    AndroidView(
        factory = { view },
        modifier = Modifier.fillMaxSize().semantics { contentDescription = "QR code scanner preview" },
    )
}

private fun androidx.compose.runtime.DisposableEffectScope.bindScanner(
    context: Context,
    view: PreviewView,
    owner: androidx.lifecycle.LifecycleOwner,
    onQr: (String) -> Unit,
    onFailure: () -> Unit,
): androidx.compose.runtime.DisposableEffectResult {
    val main = ContextCompat.getMainExecutor(context)
    val executor = Executors.newSingleThreadExecutor()
    val disposed = AtomicBoolean(false)
    val emitted = AtomicBoolean(false)
    val preview = Preview.Builder().build()
    val analysis = ImageAnalysis.Builder().setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST).build()
    val future = ProcessCameraProvider.getInstance(context)
    var provider: ProcessCameraProvider? = null
    val reader = QRCodeReader()
    val hints = mapOf(DecodeHintType.TRY_HARDER to true, DecodeHintType.ALSO_INVERTED to true)
    var luma = ByteArray(0)
    val lumaBuffer: (Int) -> ByteArray = { size ->
        if (luma.size != size) luma = ByteArray(size)
        luma
    }
    analysis.setAnalyzer(executor) { image ->
        try {
            if (!disposed.get() && !emitted.get()) {
                val text = decodeQr(image, reader, hints, lumaBuffer)
                if (text != null && emitted.compareAndSet(false, true)) {
                    main.execute { if (!disposed.get()) onQr(text) }
                }
            }
        } finally {
            image.close()
        }
    }
    future.addListener({
        if (!disposed.get()) {
            try {
                val cameraProvider = future.get()
                provider = cameraProvider
                val selector = if (cameraProvider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) {
                    CameraSelector.DEFAULT_BACK_CAMERA
                } else CameraSelector.DEFAULT_FRONT_CAMERA
                preview.setSurfaceProvider(view.surfaceProvider)
                cameraProvider.bindToLifecycle(owner, selector, preview, analysis)
            } catch (_: Exception) {
                onFailure()
            }
        }
    }, main)
    return onDispose {
        disposed.set(true)
        analysis.clearAnalyzer()
        provider?.unbind(preview, analysis)
        executor.shutdown()
    }
}

private fun decodeQr(
    image: ImageProxy,
    reader: QRCodeReader,
    hints: Map<DecodeHintType, Boolean>,
    lumaBuffer: (Int) -> ByteArray,
): String? {
    try {
        val plane = image.planes.firstOrNull() ?: return null
        val width = image.width
        val height = image.height
        val buffer = plane.buffer
        val offset = buffer.position()
        if (width <= 0 || height <= 0 || plane.rowStride <= 0 || plane.pixelStride <= 0) return null
        val last = offset.toLong() + (height - 1L) * plane.rowStride + (width - 1L) * plane.pixelStride
        if (last >= buffer.limit()) return null
        val luma = lumaBuffer(Math.multiplyExact(width, height))
        if (plane.pixelStride == 1) {
            for (row in 0 until height) {
                buffer.position(offset + row * plane.rowStride)
                buffer.get(luma, row * width, width)
            }
        } else {
            for (row in 0 until height) for (col in 0 until width) {
                luma[row * width + col] = buffer.get(offset + row * plane.rowStride + col * plane.pixelStride)
            }
        }
        val source = PlanarYUVLuminanceSource(luma, width, height, 0, 0, width, height, false)
        val text = try {
            reader.decode(BinaryBitmap(HybridBinarizer(source)), hints).text
        } catch (_: ReaderException) {
            // QRCodeReader itself does not act on ALSO_INVERTED.
            reader.decode(BinaryBitmap(HybridBinarizer(source.invert())), hints).text
        }
        val uri = Uri.parse(text)
        return text.takeIf { uri.scheme.equals("wrenaudio", true) && uri.host.equals("pair", true) }
    } catch (_: ReaderException) {
        return null
    } catch (_: RuntimeException) {
        return null
    } finally {
        reader.reset()
    }
}
