package com.nexuslink.app.ui.screens

import android.app.Activity
import android.graphics.BitmapFactory
import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Backspace
import androidx.compose.material.icons.automirrored.filled.KeyboardReturn
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Fullscreen
import androidx.compose.material.icons.filled.FullscreenExit
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.ZoomIn
import androidx.compose.material.icons.filled.ZoomOut
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.nexuslink.app.rust.ConnectionState
import com.nexuslink.app.rust.DesktopDisplay
import com.nexuslink.app.rust.DesktopPhase
import com.nexuslink.app.rust.RemoteDesktop
import com.nexuslink.app.rust.TransportKind
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

private const val CONNECT_TIMEOUT_MS = 8_000L
private const val FRAME_RESPONSE_TIMEOUT_MS = 4_000L
private const val FRAME_STALL_TIMEOUT_MS = 20_000L
private const val FRAME_RETRY_DELAY_MS = 120L
private const val TOOLBAR_AUTO_HIDE_MS = 4_000L
private const val CODE_LENGTH = 4
private const val MAX_FRAME_EDGE = 1280
private const val MAX_TEXT_LENGTH = 256
private const val MAX_ZOOM = 5f

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RemoteDesktopScreen(connection: ConnectionState, onBack: () -> Unit) {
    val session by RemoteDesktop.session.collectAsState()
    val displays by RemoteDesktop.displays.collectAsState()
    val selectedDisplay by RemoteDesktop.selectedDisplay.collectAsState()
    val unavailable = when (connection) {
        is ConnectionState.Connected -> if (connection.transport == TransportKind.LAN) null
            else "Remote Desktop needs a direct LAN connection. Connect your phone and PC to the same network."
        else -> "The PC is disconnected. Reconnect in DeviceLink to use Remote Desktop."
    }
    val sharing = session?.takeIf { unavailable == null && it.phase == DesktopPhase.SHARING }
    val connecting = unavailable == null && session?.phase == DesktopPhase.CONNECTING
    var frame by remember(session?.id, session?.phase) {
        mutableStateOf<ImageBitmap?>(null)
    }
    var waitingForFrame by remember(session?.id, session?.phase) {
        mutableStateOf(false)
    }
    var fullscreen by remember(session?.id) { mutableStateOf(false) }
    val activeFullscreen = fullscreen && sharing != null
    val view = LocalView.current

    DisposableEffect(view, sharing?.id) {
        view.keepScreenOn = sharing != null
        onDispose { view.keepScreenOn = false }
    }
    DisposableEffect(Unit) {
        onDispose { RemoteDesktop.stop() }
    }
    FullscreenBars(activeFullscreen)
    BackHandler(enabled = activeFullscreen) { fullscreen = false }

    LaunchedEffect(unavailable) {
        if (unavailable == null) {
            RemoteDesktop.requestDisplays()
        }
    }

    LaunchedEffect(unavailable, session?.id, session?.phase) {
        if (unavailable != null) {
            RemoteDesktop.stop()
            return@LaunchedEffect
        }
        val current = session ?: return@LaunchedEffect
        when (current.phase) {
            DesktopPhase.CONNECTING -> {
                delay(CONNECT_TIMEOUT_MS)
                RemoteDesktop.fail(
                    current.id, DesktopPhase.CONNECTING,
                    "The PC didn't respond. Check the LAN connection and update both DeviceLink apps.",
                )
            }
            DesktopPhase.SHARING -> receiveFrames(current.id) { bitmap ->
                waitingForFrame = bitmap == null
                if (bitmap != null) frame = bitmap
            }
            DesktopPhase.ENDED -> Unit
        }
    }

    Scaffold(
        topBar = {
            if (!activeFullscreen) {
                TopAppBar(
                    title = { Text("Remote Desktop") },
                    navigationIcon = {
                        IconButton(onClick = onBack) {
                            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                        }
                    },
                    actions = {
                        if (sharing != null) {
                            IconButton(onClick = { fullscreen = true }) {
                                Icon(Icons.Default.Fullscreen, contentDescription = "Fullscreen")
                            }
                        }
                        if (sharing != null || connecting) {
                            TextButton(onClick = RemoteDesktop::stop) { Text("Stop") }
                        }
                    },
                )
            }
        },
    ) { padding ->
        if (sharing != null) {
            DesktopViewer(
                id = sharing.id,
                frame = frame,
                waitingForFrame = waitingForFrame,
                fullscreen = activeFullscreen,
                displays = displays,
                selectedDisplay = selectedDisplay,
                onSelectDisplay = RemoteDesktop::selectDisplay,
                onToggleFullscreen = { fullscreen = !fullscreen },
                onStop = RemoteDesktop::stop,
                modifier = if (activeFullscreen) Modifier.fillMaxSize()
                    else Modifier.fillMaxSize().padding(padding),
            )
        } else {
            Column(
                Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                if (unavailable != null) {
                    Text(unavailable)
                } else {
                    if (session?.phase == DesktopPhase.ENDED) {
                        Text(session?.message.orEmpty(), color = MaterialTheme.colorScheme.error)
                    }
                    DesktopConnectForm(
                        connecting = connecting,
                        displays = displays,
                        selectedDisplay = selectedDisplay,
                        onSelectDisplay = RemoteDesktop::selectDisplay,
                    )
                }
            }
        }
    }
}

@Composable
private fun FullscreenBars(enabled: Boolean) {
    val view = LocalView.current
    DisposableEffect(view, enabled) {
        val window = (view.context as? Activity)?.window
        val controller = window?.let { WindowCompat.getInsetsController(it, view) }
        if (enabled) {
            controller?.systemBarsBehavior =
                WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller?.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            controller?.show(WindowInsetsCompat.Type.systemBars())
        }
        onDispose {
            if (enabled) {
                controller?.show(WindowInsetsCompat.Type.systemBars())
            }
        }
    }
}

@Composable
private fun DesktopConnectForm(
    connecting: Boolean,
    displays: List<DesktopDisplay>,
    selectedDisplay: Int,
    onSelectDisplay: (Int) -> Unit,
) {
    var code by remember { mutableStateOf("") }
    val focus = LocalFocusManager.current
    val connect = {
        if (!connecting && code.length == CODE_LENGTH) {
            focus.clearFocus()
            RemoteDesktop.start(code)
            code = ""
        }
    }
    Text("On Windows, enable Remote Desktop in the Status tab.")
    if (displays.size > 1) {
        Text("Choose the monitor to mirror. You can switch monitors while the session is running.")
        DisplayPicker(
            displays = displays,
            selectedDisplay = selectedDisplay,
            enabled = !connecting,
            onSelect = onSelectDisplay,
            modifier = Modifier.fillMaxWidth(),
        )
    } else if (displays.size == 1) {
        Text("Monitor: ${displayLabel(displays.first())}")
    }
    Text("If this phone is trusted, you can connect without a code unless the PC requires one.")
    OutlinedButton(enabled = !connecting, onClick = {
        focus.clearFocus()
        RemoteDesktop.start()
    }) { Text("Connect without a code") }
    Text("If you need a code, choose RDP Controls → Generate Code on the PC.")
    OutlinedTextField(
        value = code,
        onValueChange = { code = it.filter { digit -> digit in '0'..'9' }.take(CODE_LENGTH) },
        label = { Text("4-digit connection code") },
        enabled = !connecting,
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { connect() }),
        modifier = Modifier.fillMaxWidth(),
    )
    Button(onClick = connect, enabled = !connecting && code.length == CODE_LENGTH) { Text("Connect") }
    if (connecting) Text("Connecting to the desktop…")
    Text("Tap to click, hold to right-click, drag to move, and use two fingers to zoom and pan. Tap the zoom percentage to reset it. The bottom controls hide automatically; tap Controls to show them.", style = MaterialTheme.typography.bodySmall)
    Text(
        "This uses standard Windows input injection. Some anti-cheat systems may detect or block it, so avoid competitive games.",
        style = MaterialTheme.typography.bodySmall,
    )
}

private suspend fun receiveFrames(id: String, display: (ImageBitmap?) -> Unit) {
    // One request is in flight at a time; send the next request before decoding so capture,
    // encryption, transfer and decoding overlap instead of adding up.
    var requestRevision = RemoteDesktop.session.value?.displayRevision ?: 0
    var pending = RemoteDesktop.requestFrame(id) ?: return
    var lastFrameAt = SystemClock.elapsedRealtime()
    while (true) {
        val response = withTimeoutOrNull(FRAME_RESPONSE_TIMEOUT_MS) {
            RemoteDesktop.session.first {
                it?.id != id || it.phase != DesktopPhase.SHARING ||
                    it.frame?.sequence == pending ||
                    it.displayRevision != requestRevision
            }
        }
        if (response != null && (response.id != id || response.phase != DesktopPhase.SHARING)) return
        if (response == null || response.displayRevision != requestRevision) {
            display(null)
            if (SystemClock.elapsedRealtime() - lastFrameAt >= FRAME_STALL_TIMEOUT_MS) {
                RemoteDesktop.fail(
                    id, DesktopPhase.SHARING,
                    "No desktop images received. Check the LAN connection and that the PC is unlocked, then reconnect.",
                )
                return
            }
            if (response == null) delay(FRAME_RETRY_DELAY_MS)
            requestRevision = RemoteDesktop.session.value?.displayRevision ?: requestRevision
            pending = RemoteDesktop.requestFrame(id) ?: return
            continue
        }

        val jpeg = response.frame?.jpeg
        if (jpeg != null) {
            requestRevision = RemoteDesktop.session.value?.displayRevision ?: requestRevision
            pending = RemoteDesktop.requestFrame(id) ?: return
        }
        val bitmap = jpeg?.let { bytes ->
            withContext(Dispatchers.Default) { decodeFrame(bytes) }
        }
        if (bitmap != null) {
            lastFrameAt = SystemClock.elapsedRealtime()
            display(bitmap)
        } else {
            display(null)
            if (SystemClock.elapsedRealtime() - lastFrameAt >= FRAME_STALL_TIMEOUT_MS) {
                RemoteDesktop.fail(
                    id, DesktopPhase.SHARING,
                    "No desktop images received. Check the LAN connection and that the PC is unlocked, then reconnect.",
                )
                return
            }
            if (jpeg == null) {
                delay(FRAME_RETRY_DELAY_MS)
                requestRevision = RemoteDesktop.session.value?.displayRevision ?: requestRevision
                pending = RemoteDesktop.requestFrame(id) ?: return
            }
        }
    }
}

private fun decodeFrame(jpeg: ByteArray): ImageBitmap? {
    if (jpeg.size < 4 || jpeg[0] != 0xFF.toByte() || jpeg[1] != 0xD8.toByte()) return null
    val options = BitmapFactory.Options().apply {
        inPreferredConfig = android.graphics.Bitmap.Config.ARGB_8888
    }
    val bitmap = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size, options) ?: return null
    if (bitmap.width !in 1..MAX_FRAME_EDGE || bitmap.height !in 1..MAX_FRAME_EDGE) {
        bitmap.recycle()
        return null
    }
    return bitmap.asImageBitmap()
}

@Composable
private fun DesktopViewer(
    id: String,
    frame: ImageBitmap?,
    waitingForFrame: Boolean,
    fullscreen: Boolean,
    displays: List<DesktopDisplay>,
    selectedDisplay: Int,
    onSelectDisplay: (Int) -> Unit,
    onToggleFullscreen: () -> Unit,
    onStop: () -> Unit,
    modifier: Modifier,
) {
    var showKeyboard by remember(id) { mutableStateOf(false) }
    var toolbarVisible by remember(id) { mutableStateOf(true) }
    var toolbarInteractions by remember(id) { mutableIntStateOf(0) }
    val controlsEnabled = frame != null && !waitingForFrame
    val imageSize = frame?.let { IntSize(it.width, it.height) }
    val transform = remember(id, imageSize) { DesktopTransform() }

    // Keep the bottom controls out of the way during normal navigation, but reset
    // the timer whenever one of them is used.
    LaunchedEffect(toolbarVisible, toolbarInteractions) {
        if (toolbarVisible) {
            delay(TOOLBAR_AUTO_HIDE_MS)
            toolbarVisible = false
        }
    }

    Box(modifier.background(Color.Black)) {
        if (frame != null && imageSize != null) {
            Canvas(
                Modifier
                    .fillMaxSize()
                    .onSizeChanged {
                        transform.viewport = it
                        transform.clamp(imageSize)
                    }
                    .pointerInput(id, imageSize, controlsEnabled, transform) {
                        desktopGestures(id, imageSize, controlsEnabled, transform)
                    },
            ) {
                drawDesktop(frame, transform)
            }
        } else {
            CircularProgressIndicator(Modifier.align(Alignment.Center))
        }

        if (waitingForFrame) {
            Surface(
                modifier = Modifier.align(Alignment.Center),
                shape = MaterialTheme.shapes.small,
                color = Color.Black.copy(alpha = 0.7f),
            ) {
                Text(
                    "Waiting for the desktop image…",
                    Modifier.padding(horizontal = 16.dp, vertical = 10.dp),
                    color = Color.White,
                )
            }
        }

        Surface(
            modifier = Modifier.align(Alignment.TopEnd).padding(8.dp),
            shape = MaterialTheme.shapes.small,
            color = Color.Black.copy(alpha = 0.62f),
        ) {
            Row(
                modifier = Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                if (displays.size > 1) {
                    DisplayPicker(
                        displays = displays,
                        selectedDisplay = selectedDisplay,
                        enabled = controlsEnabled,
                        onSelect = onSelectDisplay,
                    )
                }
                if (imageSize != null) {
                    CompactIconButton(
                        enabled = transform.zoom > 1.05f,
                        onClick = { transform.zoomBy(1 / 1.5f, imageSize) },
                        description = "Zoom out",
                        icon = Icons.Default.ZoomOut,
                    )
                    TextButton(
                        onClick = { transform.reset() },
                        enabled = transform.zoom > 1.01f,
                        modifier = Modifier.widthIn(min = 48.dp),
                    ) {
                        Text(
                            "${(transform.zoom * 100).roundToInt()}%",
                            textAlign = TextAlign.Center,
                            style = MaterialTheme.typography.labelMedium,
                            color = Color.White,
                        )
                    }
                    CompactIconButton(
                        enabled = transform.zoom < MAX_ZOOM - 0.01f,
                        onClick = { transform.zoomBy(1.5f, imageSize) },
                        description = "Zoom in",
                        icon = Icons.Default.ZoomIn,
                    )
                }
                CompactIconButton(
                    enabled = true,
                    onClick = onToggleFullscreen,
                    description = if (fullscreen) "Exit fullscreen" else "Fullscreen",
                    icon = if (fullscreen) Icons.Default.FullscreenExit else Icons.Default.Fullscreen,
                )
                if (fullscreen) {
                    TextButton(onClick = onStop) { Text("Stop", color = Color.White) }
                }
            }
        }

        if (toolbarVisible) {
            Surface(
                modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth(),
                color = Color.Black.copy(alpha = 0.62f),
            ) {
                DesktopToolbar(
                    id = id,
                    controlsEnabled = controlsEnabled,
                    onInteraction = { toolbarInteractions++ },
                    onHide = { toolbarVisible = false },
                    onShowKeyboard = { showKeyboard = true },
                )
            }
        } else {
            Surface(
                modifier = Modifier.align(Alignment.BottomEnd).padding(12.dp),
                shape = MaterialTheme.shapes.small,
                color = Color.Black.copy(alpha = 0.62f),
            ) {
                TextButton(
                    onClick = {
                        toolbarInteractions++
                        toolbarVisible = true
                    },
                ) {
                    Icon(
                        Icons.Default.KeyboardArrowUp,
                        contentDescription = null,
                        tint = Color.White,
                    )
                    Text("Controls", color = Color.White)
                }
            }
        }
    }
    if (showKeyboard) DesktopTextDialog(id, controlsEnabled, onDismiss = { showKeyboard = false })
}

private fun DrawScope.drawDesktop(frame: ImageBitmap, transform: DesktopTransform) {
    val imageSize = IntSize(frame.width, frame.height)
    val rect = imageRect(Size(size.width, size.height), imageSize, transform.zoom, transform.pan)
    val width = rect.width.roundToInt().coerceAtLeast(1)
    val height = rect.height.roundToInt().coerceAtLeast(1)
    drawImage(
        image = frame,
        srcOffset = IntOffset.Zero,
        srcSize = imageSize,
        dstOffset = IntOffset(rect.left.roundToInt(), rect.top.roundToInt()),
        dstSize = IntSize(width, height),
        filterQuality = FilterQuality.Low,
    )
}

@Composable
private fun DesktopToolbar(
    id: String,
    controlsEnabled: Boolean,
    onInteraction: () -> Unit,
    onHide: () -> Unit,
    onShowKeyboard: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 4.dp),
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(
            enabled = controlsEnabled,
            onClick = {
                onInteraction()
                RemoteDesktop.input(id, "scroll") { put("direction", "up") }
            },
        ) {
            Icon(Icons.Default.KeyboardArrowUp, contentDescription = "Scroll up")
        }
        IconButton(
            enabled = controlsEnabled,
            onClick = {
                onInteraction()
                RemoteDesktop.input(id, "scroll") { put("direction", "down") }
            },
        ) {
            Icon(Icons.Default.KeyboardArrowDown, contentDescription = "Scroll down")
        }
        TextButton(
            enabled = controlsEnabled,
            onClick = {
                onInteraction()
                onShowKeyboard()
            },
        ) { Text("Type") }
        IconButton(
            enabled = controlsEnabled,
            onClick = {
                onInteraction()
                RemoteDesktop.input(id, "key") { put("key", "backspace") }
            },
        ) {
            Icon(Icons.AutoMirrored.Filled.Backspace, contentDescription = "Backspace")
        }
        IconButton(
            enabled = controlsEnabled,
            onClick = {
                onInteraction()
                RemoteDesktop.input(id, "key") { put("key", "enter") }
            },
        ) {
            Icon(Icons.AutoMirrored.Filled.KeyboardReturn, contentDescription = "Enter")
        }
        IconButton(onClick = onHide) {
            Icon(Icons.Default.Close, contentDescription = "Hide controls")
        }
    }
}

@Composable
private fun DisplayPicker(
    displays: List<DesktopDisplay>,
    selectedDisplay: Int,
    enabled: Boolean,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    var expanded by remember { mutableStateOf(false) }
    val selected = displays.firstOrNull { it.index == selectedDisplay } ?: displays.firstOrNull()
    Box(modifier) {
        OutlinedButton(
            enabled = enabled && displays.isNotEmpty(),
            onClick = { expanded = true },
            modifier = Modifier.widthIn(min = 72.dp),
        ) {
            Text(
                selected?.let { "Display ${it.index + 1}" } ?: "Display",
                maxLines = 1,
            )
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            displays.forEach { display ->
                DropdownMenuItem(
                    text = { Text(displayLabel(display)) },
                    onClick = {
                        expanded = false
                        onSelect(display.index)
                    },
                )
            }
        }
    }
}

private fun displayLabel(display: DesktopDisplay): String {
    val friendly = display.name
        .takeIf { it.isNotBlank() && !it.startsWith("DISPLAY") }
        ?.let { " · $it" }
        .orEmpty()
    val primary = if (display.primary) " · Primary" else ""
    return "Display ${display.index + 1}$friendly · ${display.width}×${display.height}$primary"
}

@Composable
private fun CompactIconButton(
    enabled: Boolean,
    onClick: () -> Unit,
    description: String,
    icon: ImageVector,
) {
    IconButton(
        enabled = enabled,
        onClick = onClick,
        modifier = Modifier.size(36.dp),
    ) {
        Icon(icon, contentDescription = description, modifier = Modifier.size(20.dp))
    }
}

@Composable
private fun DesktopTextDialog(id: String, controlsEnabled: Boolean, onDismiss: () -> Unit) {
    var text by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Type on the PC") },
        text = {
            OutlinedTextField(
                value = text,
                onValueChange = { if (it.length <= MAX_TEXT_LENGTH) text = it },
                singleLine = true,
                label = { Text("Text") },
            )
        },
        confirmButton = {
            TextButton(enabled = controlsEnabled && text.isNotEmpty(), onClick = {
                RemoteDesktop.input(id, "text") { put("text", text) }
                onDismiss()
            }) { Text("Send") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

private class DesktopTransform {
    var zoom by mutableFloatStateOf(1f)
    var pan by mutableStateOf(Offset.Zero)
    var viewport by mutableStateOf(IntSize.Zero)

    fun reset() {
        zoom = 1f
        pan = Offset.Zero
    }

    fun zoomBy(factor: Float, imageSize: IntSize) {
        zoom = (zoom * factor).coerceIn(1f, MAX_ZOOM)
        if (zoom <= 1f) {
            pan = Offset.Zero
        } else {
            clamp(imageSize)
        }
    }

    fun applyGesture(
        zoomChange: Float,
        panChange: Offset,
        centroid: Offset,
        imageSize: IntSize,
    ) {
        if (viewport.width <= 0 || viewport.height <= 0) return
        val previous = zoom
        val next = (zoom * zoomChange).coerceIn(1f, MAX_ZOOM)
        if (next != previous) {
            val center = Offset(viewport.width / 2f, viewport.height / 2f)
            val anchor = centroid - center
            pan += anchor * (1f - next / previous)
            zoom = next
        }
        pan += panChange
        if (zoom <= 1f) {
            zoom = 1f
            pan = Offset.Zero
        } else {
            clamp(imageSize)
        }
    }

    fun clamp(imageSize: IntSize) {
        if (viewport.width <= 0 || viewport.height <= 0) return
        val fit = min(
            viewport.width.toFloat() / imageSize.width,
            viewport.height.toFloat() / imageSize.height,
        )
        val width = imageSize.width * fit * zoom
        val height = imageSize.height * fit * zoom
        val maxX = max(0f, (width - viewport.width) / 2f)
        val maxY = max(0f, (height - viewport.height) / 2f)
        pan = Offset(pan.x.coerceIn(-maxX, maxX), pan.y.coerceIn(-maxY, maxY))
    }
}

private suspend fun PointerInputScope.desktopGestures(
    id: String,
    imageSize: IntSize,
    controlsEnabled: Boolean,
    transform: DesktopTransform,
) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false)
        down.consume()
        val start = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
            while (true) {
                val event = awaitPointerEvent()
                val pressed = event.changes.filter { it.pressed }
                if (pressed.size >= 2) {
                    event.changes.forEach { it.consume() }
                    return@withTimeoutOrNull TouchStart.Transform(event)
                }
                val change = event.changes.firstOrNull { it.id == down.id }
                    ?: return@withTimeoutOrNull TouchStart.Cancel
                change.consume()
                if (!change.pressed) return@withTimeoutOrNull TouchStart.Tap(down.position)
                if ((change.position - down.position).getDistance() > viewConfiguration.touchSlop) {
                    return@withTimeoutOrNull TouchStart.Drag(down.position)
                }
            }
            @Suppress("UNREACHABLE_CODE")
            TouchStart.Cancel
        }
        when (start) {
            null -> {
                if (controlsEnabled) {
                    sendPointer(id, "right_click", down.position, imageSize, transform)
                }
                awaitAllPointersUp()
            }
            is TouchStart.Tap -> {
                if (controlsEnabled) {
                    sendPointer(id, "click", start.position, imageSize, transform)
                }
            }
            is TouchStart.Drag -> {
                if (controlsEnabled) {
                    dragDesktop(id, down, imageSize, transform)
                } else {
                    awaitAllPointersUp()
                }
            }
            is TouchStart.Transform -> {
                transformGesture(start.event, imageSize, transform)
            }
            TouchStart.Cancel -> Unit
        }
    }
}

private sealed interface TouchStart {
    data class Tap(val position: Offset) : TouchStart
    data class Drag(val position: Offset) : TouchStart
    data class Transform(val event: PointerEvent) : TouchStart
    object Cancel : TouchStart
}

private suspend fun AwaitPointerEventScope.awaitAllPointersUp() {
    while (true) {
        val event = awaitPointerEvent()
        event.changes.forEach { it.consume() }
        if (event.changes.none { it.pressed }) return
    }
}

private suspend fun AwaitPointerEventScope.transformGesture(
    initial: PointerEvent,
    imageSize: IntSize,
    transform: DesktopTransform,
) {
    var event = initial
    while (true) {
        val changes = event.changes
        if (changes.any { it.pressed }) {
            val zoom = event.calculateZoom()
            val pan = event.calculatePan()
            val centroid = event.calculateCentroid(useCurrent = true)
            if (zoom.isFinite() && pan.x.isFinite() && pan.y.isFinite() &&
                centroid.x.isFinite() && centroid.y.isFinite()
            ) {
                transform.applyGesture(zoom, pan, centroid, imageSize)
            }
        }
        changes.forEach { it.consume() }
        if (changes.none { it.pressed }) return
        event = awaitPointerEvent()
    }
}

private suspend fun AwaitPointerEventScope.dragDesktop(
    id: String,
    down: PointerInputChange,
    imageSize: IntSize,
    transform: DesktopTransform,
) {
    sendPointer(id, "drag_start", down.position, imageSize, transform)
    try {
        var lastMove = 0L
        while (true) {
            val event = awaitPointerEvent()
            val change = event.changes.firstOrNull { it.id == down.id } ?: return
            change.consume()
            if (!change.pressed) {
                sendPointer(id, "drag_end", change.position, imageSize, transform)
                return
            }
            if (change.uptimeMillis - lastMove >= 24) {
                sendPointer(id, "drag_move", change.position, imageSize, transform)
                lastMove = change.uptimeMillis
            }
        }
    } finally {
        RemoteDesktop.input(id, "release")
    }
}

private fun sendPointer(
    id: String,
    action: String,
    point: Offset,
    imageSize: IntSize,
    transform: DesktopTransform,
) {
    val viewport = transform.viewport
    if (viewport.width <= 0 || viewport.height <= 0) return
    val rect = imageRect(
        Size(viewport.width.toFloat(), viewport.height.toFloat()),
        imageSize,
        transform.zoom,
        transform.pan,
    )
    if (!rect.contains(point)) return
    RemoteDesktop.input(id, "pointer") {
        put("action", action)
        put("x", ((point.x - rect.left) / rect.width * 65535).roundToInt().coerceIn(0, 65535))
        put("y", ((point.y - rect.top) / rect.height * 65535).roundToInt().coerceIn(0, 65535))
    }
}

private fun imageRect(viewport: Size, imageSize: IntSize, zoom: Float, pan: Offset): Rect {
    val fit = min(viewport.width / imageSize.width, viewport.height / imageSize.height)
    val width = imageSize.width * fit * zoom
    val height = imageSize.height * fit * zoom
    val left = (viewport.width - width) / 2f + pan.x
    val top = (viewport.height - height) / 2f + pan.y
    return Rect(left, top, left + width, top + height)
}
