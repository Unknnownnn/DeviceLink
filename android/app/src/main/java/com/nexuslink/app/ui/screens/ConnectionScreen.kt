package com.nexuslink.app.ui.screens

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.net.Uri
import android.util.Base64
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Apps
import androidx.compose.material.icons.filled.AttachFile
import androidx.compose.material.icons.filled.AutoAwesome
import androidx.compose.material.icons.filled.Bedtime
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.PowerSettingsNew
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.RestartAlt
import androidx.compose.material.icons.filled.Terminal
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryScrollableTabRow
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.nexuslink.app.RemoteDesktopActivity
import com.nexuslink.app.rust.ConnectionState
import com.nexuslink.app.rust.ConsentRequest
import com.nexuslink.app.rust.DesktopApp
import com.nexuslink.app.rust.RustBridge
import com.nexuslink.app.rust.TransportKind
import com.nexuslink.app.rust.UiSnapshot
import com.nexuslink.app.services.AndroidPlatformHandler
import com.nexuslink.app.ui.theme.Amber400
import com.nexuslink.app.ui.theme.Coral400
import com.nexuslink.app.ui.theme.Emerald400
import com.nexuslink.app.ui.theme.Sky400
import com.nexuslink.app.ui.theme.Slate400
import com.nexuslink.app.ui.theme.Slate700
import com.nexuslink.app.ui.theme.Slate800
import com.nexuslink.app.ui.theme.Slate900
import com.nexuslink.app.ui.theme.Slate950
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConnectionScreen(
    snapshot: UiSnapshot,
    onBack: () -> Unit,
    onDisconnect: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val connected = snapshot.connection as? ConnectionState.Connected
    var selectedTab by remember { mutableIntStateOf(0) }
    var showHistoryDialog by remember { mutableStateOf(false) }
    var dismissedNlpResult by remember { mutableStateOf<String?>(null) }
    var showAppPicker by remember { mutableStateOf(false) }
    var pendingPowerAction by remember { mutableStateOf<String?>(null) }

    val filePicker = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocument()
    ) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val sent = withContext(Dispatchers.IO) {
                runCatching {
                    val name = AndroidPlatformHandler.resolveFileName(uri) ?: "file_${System.currentTimeMillis()}"
                    val temp = File(context.cacheDir, "upload_${System.currentTimeMillis()}_$name")
                    context.contentResolver.openInputStream(uri)?.use { input ->
                        temp.outputStream().use { out -> input.copyTo(out) }
                    } ?: return@runCatching false
                    RustBridge.sendFile(temp.absolutePath, name, isGallery = false)
                    true
                }.getOrDefault(false)
            }
            Toast.makeText(
                context,
                if (sent) "Sending file to PC..." else "Failed to read file",
                Toast.LENGTH_SHORT
            ).show()
        }
    }

    Scaffold(
        containerColor = Slate900,
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
        ) {
            // ── Status Header ───────────────────────────────────────────────
            Surface(
                color = Slate800,
                tonalElevation = 2.dp,
            ) {
                Column(modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        IconButton(onClick = onBack) {
                            Icon(
                                Icons.AutoMirrored.Filled.ArrowBack,
                                contentDescription = "Back to Devices",
                            )
                        }
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = connected?.pcName ?: "Connected PC",
                                style = MaterialTheme.typography.titleLarge,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Spacer(Modifier.height(4.dp))
                            TransportChip(connected?.transport ?: TransportKind.NONE)
                        }
                        OutlinedButton(
                            onClick = onDisconnect,
                            border = BorderStroke(1.dp, Coral400.copy(alpha = 0.6f)),
                            colors = ButtonDefaults.outlinedButtonColors(contentColor = Coral400),
                        ) {
                            Text("Disconnect")
                        }
                    }

                    Spacer(Modifier.height(12.dp))

                    // Quick Actions
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        OutlinedButton(
                            modifier = Modifier.weight(1f),
                            onClick = {
                                val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                                val text = cm.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString().orEmpty()
                                if (text.isNotEmpty()) {
                                    RustBridge.pushClipboard(text)
                                    Toast.makeText(context, "Clipboard pushed", Toast.LENGTH_SHORT).show()
                                } else {
                                    Toast.makeText(context, "Clipboard is empty", Toast.LENGTH_SHORT).show()
                                }
                            },
                            border = BorderStroke(1.dp, Slate700),
                        ) {
                            Icon(Icons.Default.ContentPaste, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Push Clipboard", maxLines = 1)
                        }
                        OutlinedButton(
                            modifier = Modifier.weight(1f),
                            onClick = { filePicker.launch(arrayOf("*/*")) },
                            border = BorderStroke(1.dp, Slate700),
                        ) {
                            Icon(Icons.Default.AttachFile, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Send File", maxLines = 1)
                        }
                    }
                    if (connected?.transport == TransportKind.LAN) {
                        OutlinedButton(
                            modifier = Modifier.fillMaxWidth(),
                            onClick = { context.startActivity(Intent(context, RemoteDesktopActivity::class.java)) },
                            border = BorderStroke(1.dp, Slate700),
                        ) {
                            Text("Remote Desktop")
                        }
                    }
                }
            }

            // ── 4-Tab Bar (scrollable so labels never truncate) ─────────────
            val tabs = listOf("AI", "Deck", "Power", "Phone Link")
            PrimaryScrollableTabRow(
                selectedTabIndex = selectedTab,
                containerColor = Slate800,
                contentColor = Sky400,
                edgePadding = 12.dp,
            ) {
                tabs.forEachIndexed { idx, title ->
                    Tab(
                        selected = selectedTab == idx,
                        onClick = { selectedTab = idx },
                        text = { Text(title, maxLines = 1) },
                    )
                }
            }

            // ── Tab Content ─────────────────────────────────────────────────
            Box(modifier = Modifier.weight(1f).fillMaxWidth()) {
                when (selectedTab) {
                    0 -> AiTab(
                        snapshot = snapshot,
                        onOpenHistory = { showHistoryDialog = true },
                    )
                    1 -> DeckTab(snapshot = snapshot)
                    2 -> PowerTab(
                        onRequestPower = { action ->
                            if (action == "shutdown" || action == "restart") {
                                pendingPowerAction = action
                            } else {
                                RustBridge.powerCommand(action)
                            }
                        },
                    )
                    3 -> PhoneLinkTab(
                        snapshot = snapshot,
                        onOpenAppPicker = { showAppPicker = true },
                    )
                }
            }
        }
    }

    // ── AI Result Dialog ────────────────────────────────────────────────────
    val nlpResult = snapshot.lastNlpResult
    if (nlpResult != null && nlpResult != dismissedNlpResult) {
        val dismiss = {
            dismissedNlpResult = nlpResult
            RustBridge.clearNlpResult()
        }
        AlertDialog(
            onDismissRequest = dismiss,
            containerColor = Slate800,
            title = { Text("AI Response") },
            text = { Text(nlpResult) },
            confirmButton = {
                TextButton(onClick = dismiss) {
                    Text("Close")
                }
            },
        )
    }

    // ── Security Consent Dialog ─────────────────────────────────────────────
    snapshot.pendingConsent?.let { consent ->
        ConsentDialog(
            consent = consent,
            onRespond = { approved -> RustBridge.respondConsent(consent.consentId, approved) },
        )
    }

    // ── Chat History Dialog ─────────────────────────────────────────────────
    if (showHistoryDialog) {
        AlertDialog(
            onDismissRequest = { showHistoryDialog = false },
            containerColor = Slate800,
            title = { Text("AI Chat History") },
            text = {
                val history = snapshot.settings.chatHistory.reversed()
                if (history.isEmpty()) {
                    Text("No AI history yet.", color = Slate400)
                } else {
                    LazyColumn(
                        modifier = Modifier.heightIn(max = 360.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        items(history) { item ->
                            Surface(
                                shape = RoundedCornerShape(10.dp),
                                color = Slate900,
                            ) {
                                Column(modifier = Modifier.padding(10.dp)) {
                                    Text(item.prompt, color = Sky400, fontWeight = FontWeight.SemiBold)
                                    Spacer(Modifier.height(4.dp))
                                    Text(item.response, style = MaterialTheme.typography.bodySmall)
                                }
                            }
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { showHistoryDialog = false }) { Text("Close") }
            },
        )
    }

    // ── Power Confirmation Dialog ───────────────────────────────────────────
    pendingPowerAction?.let { action ->
        AlertDialog(
            onDismissRequest = { pendingPowerAction = null },
            containerColor = Slate800,
            title = { Text("Confirm ${action.replaceFirstChar { it.uppercase() }}") },
            text = { Text("Are you sure you want to $action the connected PC?") },
            confirmButton = {
                Button(
                    onClick = {
                        RustBridge.powerCommand(action)
                        pendingPowerAction = null
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = Coral400, contentColor = Slate950),
                ) {
                    Text("Confirm")
                }
            },
            dismissButton = {
                TextButton(onClick = { pendingPowerAction = null }) { Text("Cancel") }
            },
        )
    }

    // ── Installed App Picker for Desktop Deck ───────────────────────────────
    if (showAppPicker) {
        AppPickerDialog(
            existingPackages = snapshot.settings.desktopDeckApps.map { it.packageName }.toSet(),
            onDismiss = { showAppPicker = false },
            onSelect = { app ->
                val updated = snapshot.settings.desktopDeckApps + app
                RustBridge.updateDesktopDeck(updated)
                showAppPicker = false
            },
        )
    }
}

@Composable
private fun TransportChip(kind: TransportKind) {
    val (label, color) = when (kind) {
        TransportKind.LAN -> "LAN" to Emerald400
        TransportKind.UDP -> "UDP" to Sky400
        TransportKind.CLOUD -> "Cloud" to Amber400
        TransportKind.NONE -> "Offline" to Slate400
    }
    Surface(
        shape = RoundedCornerShape(999.dp),
        color = color.copy(alpha = 0.16f),
    ) {
        Text(
            text = label,
            color = color,
            style = MaterialTheme.typography.labelMedium,
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 3.dp),
        )
    }
}

@Composable
private fun AiTab(
    snapshot: UiSnapshot,
    onOpenHistory: () -> Unit,
) {
    var prompt by remember { mutableStateOf("") }
    val suggestions = listOf(
        "Open YouTube on PC",
        "Open steam and discord on PC",
        "Open file explorer",
    )

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Default.AutoAwesome, contentDescription = null, tint = Sky400)
                Spacer(Modifier.width(8.dp))
                Text("AI Command Center", style = MaterialTheme.typography.titleMedium)
            }
            TextButton(onClick = onOpenHistory) {
                Icon(Icons.Default.History, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(4.dp))
                Text("History")
            }
        }

        OutlinedTextField(
            value = prompt,
            onValueChange = { prompt = it },
            modifier = Modifier.fillMaxWidth(),
            placeholder = { Text("Ask your PC to do something...") },
            minLines = 3,
            maxLines = 5,
        )

        Button(
            onClick = {
                val p = prompt.trim()
                if (p.isNotEmpty()) {
                    RustBridge.sendNlp(p)
                    prompt = ""
                }
            },
            enabled = !snapshot.nlpBusy && prompt.isNotBlank(),
            modifier = Modifier.fillMaxWidth(),
            colors = ButtonDefaults.buttonColors(containerColor = Sky400, contentColor = Slate950),
        ) {
            if (snapshot.nlpBusy) {
                CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp, color = Slate950)
                Spacer(Modifier.width(8.dp))
                Text("Running on PC...")
            } else {
                Icon(Icons.AutoMirrored.Filled.Send, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text("Send Command", fontWeight = FontWeight.SemiBold)
            }
        }

        Text("Quick Prompts", style = MaterialTheme.typography.labelMedium, color = Slate400)
        suggestions.forEach { s ->
            Surface(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { prompt = s },
                shape = RoundedCornerShape(10.dp),
                color = Slate800,
                border = BorderStroke(1.dp, Slate700),
            ) {
                Text(s, modifier = Modifier.padding(12.dp), style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

@Composable
private fun DeckTab(snapshot: UiSnapshot) {
    if (snapshot.deckShortcuts.isEmpty()) {
        Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Text("No Mobile Deck shortcuts synced from PC.", color = Slate400)
        }
        return
    }
    LazyVerticalGrid(
        columns = GridCells.Fixed(2),
        contentPadding = PaddingValues(16.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        items(snapshot.deckShortcuts, key = { it.id }) { shortcut ->
            Card(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { RustBridge.launchApp(shortcut.id) },
                colors = CardDefaults.cardColors(containerColor = Slate800),
                border = BorderStroke(1.dp, Slate700),
            ) {
                Column(
                    modifier = Modifier.padding(16.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    val iconBitmap = remember(shortcut.icon) {
                        if (shortcut.icon.isBlank()) null
                        else runCatching {
                            val bytes = Base64.decode(shortcut.icon, Base64.DEFAULT)
                            BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
                        }.getOrNull()
                    }
                    if (iconBitmap != null) {
                        Image(
                            bitmap = iconBitmap,
                            contentDescription = shortcut.label,
                            modifier = Modifier.size(32.dp),
                        )
                    } else {
                        Icon(
                            Icons.Default.Apps,
                            contentDescription = null,
                            tint = Sky400,
                            modifier = Modifier.size(32.dp),
                        )
                    }
                    Spacer(Modifier.height(8.dp))
                    Text(
                        shortcut.label,
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(shortcut.type, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

@Composable
private fun PowerTab(onRequestPower: (String) -> Unit) {
    val actions = listOf(
        Triple("lock", "Lock PC", Icons.Default.Lock),
        Triple("sleep", "Sleep", Icons.Default.Bedtime),
        Triple("restart", "Restart", Icons.Default.RestartAlt),
        Triple("shutdown", "Shutdown", Icons.Default.PowerSettingsNew),
    )
    LazyVerticalGrid(
        columns = GridCells.Fixed(2),
        contentPadding = PaddingValues(16.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        items(actions) { (id, label, icon) ->
            val tint = if (id == "shutdown") Coral400 else Sky400
            Card(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { onRequestPower(id) },
                colors = CardDefaults.cardColors(containerColor = Slate800),
                border = BorderStroke(1.dp, Slate700),
            ) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(20.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Icon(icon, contentDescription = label, tint = tint, modifier = Modifier.size(32.dp))
                    Spacer(Modifier.height(10.dp))
                    Text(label, style = MaterialTheme.typography.titleMedium)
                }
            }
        }
    }
}

@Composable
private fun PhoneLinkTab(
    snapshot: UiSnapshot,
    onOpenAppPicker: () -> Unit,
) {
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        // Desktop Deck
        item {
            Card(
                colors = CardDefaults.cardColors(containerColor = Slate800),
                border = BorderStroke(1.dp, Slate700),
            ) {
                Column(modifier = Modifier.padding(14.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Text("Desktop Deck (Phone Apps on PC)", style = MaterialTheme.typography.titleMedium)
                        IconButton(onClick = onOpenAppPicker) {
                            Icon(Icons.Default.Add, contentDescription = "Pin App", tint = Sky400)
                        }
                    }
                    if (snapshot.settings.desktopDeckApps.isEmpty()) {
                        Text("Tap + to pin Android apps to your PC.", style = MaterialTheme.typography.bodySmall)
                    } else {
                        snapshot.settings.desktopDeckApps.forEach { app ->
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(app.label, modifier = Modifier.weight(1f))
                                IconButton(
                                    onClick = {
                                        val updated = snapshot.settings.desktopDeckApps
                                            .filterNot { it.packageName == app.packageName }
                                        RustBridge.updateDesktopDeck(updated)
                                    }
                                ) {
                                    Icon(Icons.Default.Delete, contentDescription = "Remove", tint = Slate400)
                                }
                            }
                        }
                    }
                }
            }
        }

        // Live PC Logs
        item {
            Card(
                colors = CardDefaults.cardColors(containerColor = Slate800),
                border = BorderStroke(1.dp, Slate700),
            ) {
                Column(modifier = Modifier.padding(14.dp)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Icon(Icons.Default.Terminal, contentDescription = null, tint = Sky400)
                            Spacer(Modifier.width(8.dp))
                            Text("Live PC Logs", style = MaterialTheme.typography.titleMedium)
                        }
                        Switch(
                            checked = snapshot.logsSubscribed,
                            onCheckedChange = { RustBridge.subscribeLogs(it) },
                        )
                    }
                    Spacer(Modifier.height(8.dp))
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 120.dp, max = 260.dp)
                            .background(Slate950, RoundedCornerShape(8.dp))
                            .padding(10.dp),
                    ) {
                        if (snapshot.logs.isEmpty()) {
                            Text("No logs yet. Enable switch to stream PC logs.", style = MaterialTheme.typography.bodySmall)
                        } else {
                            LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                items(snapshot.logs.takeLast(80)) { line ->
                                    Text(
                                        text = line,
                                        fontFamily = FontFamily.Monospace,
                                        fontSize = 11.sp,
                                        color = Emerald400,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ConsentDialog(
    consent: ConsentRequest,
    onRespond: (Boolean) -> Unit,
) {
    AlertDialog(
        onDismissRequest = { onRespond(false) },
        containerColor = Slate800,
        title = { Text("Security Consent Required") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("AI requested to run:", style = MaterialTheme.typography.bodySmall)
                Text(consent.appDesc.ifBlank { consent.target }, fontWeight = FontWeight.SemiBold)
                if (consent.arguments.isNotBlank()) {
                    Text(
                        "Args: ${consent.arguments}",
                        fontFamily = FontFamily.Monospace,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        },
        confirmButton = {
            Button(
                onClick = { onRespond(true) },
                colors = ButtonDefaults.buttonColors(containerColor = Emerald400, contentColor = Slate950),
            ) {
                Text("Approve")
            }
        },
        dismissButton = {
            TextButton(onClick = { onRespond(false) }) {
                Text("Deny", color = Coral400)
            }
        },
    )
}

@Composable
private fun AppPickerDialog(
    existingPackages: Set<String>,
    onDismiss: () -> Unit,
    onSelect: (DesktopApp) -> Unit,
) {
    val context = LocalContext.current
    var apps by remember { mutableStateOf<List<DesktopApp>>(emptyList()) }
    var loading by remember { mutableStateOf(true) }

    LaunchedEffect(Unit) {
        apps = withContext(Dispatchers.IO) {
            val pm = context.packageManager
            val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
            pm.queryIntentActivities(intent, 0)
                .mapNotNull { ri ->
                    val pkg = ri.activityInfo?.packageName ?: return@mapNotNull null
                    if (pkg in existingPackages || pkg == context.packageName) return@mapNotNull null
                    val label = ri.loadLabel(pm).toString()
                    val iconB64 = runCatching {
                        val drawable = ri.loadIcon(pm)
                        val bmp = Bitmap.createBitmap(64, 64, Bitmap.Config.ARGB_8888)
                        val canvas = Canvas(bmp)
                        drawable.setBounds(0, 0, 64, 64)
                        drawable.draw(canvas)
                        val baos = ByteArrayOutputStream()
                        bmp.compress(Bitmap.CompressFormat.PNG, 90, baos)
                        Base64.encodeToString(baos.toByteArray(), Base64.NO_WRAP)
                    }.getOrDefault("")
                    DesktopApp(label = label, packageName = pkg, icon = iconB64)
                }
                .distinctBy { it.packageName }
                .sortedBy { it.label.lowercase() }
        }
        loading = false
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = Slate800,
        title = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Pin App to PC", modifier = Modifier.weight(1f))
                IconButton(onClick = onDismiss) {
                    Icon(Icons.Default.Close, contentDescription = "Close")
                }
            }
        },
        text = {
            if (loading) {
                Box(Modifier.fillMaxWidth().height(160.dp), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator()
                }
            } else {
                LazyColumn(modifier = Modifier.heightIn(max = 360.dp)) {
                    items(apps, key = { it.packageName }) { app ->
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { onSelect(app) }
                                .padding(vertical = 10.dp),
                        ) {
                            Column {
                                Text(app.label, fontWeight = FontWeight.Medium)
                                Text(app.packageName, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {},
    )
}
