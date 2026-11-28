package com.nexuslink.app.ui.screens

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.WarningAmber
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import com.nexuslink.app.rust.AndroidSettings
import com.nexuslink.app.rust.UiSnapshot
import com.nexuslink.app.ui.theme.Amber400
import com.nexuslink.app.ui.theme.Emerald400
import com.nexuslink.app.ui.theme.Slate400
import com.nexuslink.app.ui.theme.Slate700
import com.nexuslink.app.ui.theme.Slate800
import com.nexuslink.app.BuildConfig
import com.nexuslink.app.ui.theme.Slate900
import com.nexuslink.app.updater.UpdaterState

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(
    snapshot: UiSnapshot,
    updaterState: UpdaterState,
    onCheckUpdates: () -> Unit,
    onUpdateSettings: (AndroidSettings) -> Unit,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val settings = snapshot.settings
    val savedPcs = snapshot.discoveredPcs.filter { it.isSaved }
    var permTick by remember { mutableIntStateOf(0) }

    val permLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions()
    ) { permTick++ }

    fun hasPerm(p: String) =
        ContextCompat.checkSelfPermission(context, p) == PackageManager.PERMISSION_GRANTED

    val notifGranted = Build.VERSION.SDK_INT < 33 || hasPerm(Manifest.permission.POST_NOTIFICATIONS)
    val cameraGranted = hasPerm(Manifest.permission.CAMERA)
    val smsGranted = hasPerm(Manifest.permission.READ_SMS)
    val mediaGranted = if (Build.VERSION.SDK_INT >= 33) {
        hasPerm(Manifest.permission.READ_MEDIA_IMAGES) && hasPerm(Manifest.permission.READ_MEDIA_VIDEO)
    } else {
        hasPerm(Manifest.permission.READ_EXTERNAL_STORAGE)
    }
    val overlayGranted = Settings.canDrawOverlays(context)
    val isMiui = remember { checkIsMiuiDevice(context) }
    val miuiBgGranted = !isMiui || isMiuiBackgroundStartActivityAllowed(context)
    val notifListenerGranted = Settings.Secure.getString(
        context.contentResolver,
        "enabled_notification_listeners"
    )?.contains(context.packageName) == true

    // Read permTick so recomposition refreshes permission checks
    @Suppress("UNUSED_EXPRESSION")
    permTick

    Scaffold(
        containerColor = Slate900,
        topBar = {
            TopAppBar(
                title = { Text("Settings") },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = Slate900),
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                    }
                },
            )
        },
    ) { padding ->
        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            // Auto-connect & Preferred PC
            item {
                SettingsCard("Connection") {
                    ToggleRow(
                        title = "Auto-connect on launch",
                        subtitle = "Automatically connect to your preferred PC",
                        checked = settings.autoConnect,
                        onCheckedChange = { onUpdateSettings(settings.copy(autoConnect = it)) },
                    )
                    if (savedPcs.isNotEmpty()) {
                        Spacer(Modifier.height(8.dp))
                        Text("Preferred PC", style = MaterialTheme.typography.bodySmall)
                        savedPcs.forEach { pc ->
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable {
                                        onUpdateSettings(settings.copy(preferredPcFingerprint = pc.fingerprint))
                                    }
                                    .padding(vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                RadioButton(
                                    selected = settings.preferredPcFingerprint == pc.fingerprint,
                                    onClick = {
                                        onUpdateSettings(settings.copy(preferredPcFingerprint = pc.fingerprint))
                                    },
                                )
                                Text(pc.name)
                            }
                        }
                    }
                }
            }

            // Battery & Sync toggles
            item {
                SettingsCard("Battery & Sync") {
                    ToggleRow(
                        title = "Battery Saver Mode",
                        subtitle = "Pauses background app launch, notifications, and call sync",
                        checked = settings.batterySaverEnabled,
                        onCheckedChange = { onUpdateSettings(settings.copy(batterySaverEnabled = it)) },
                    )
                    ToggleRow(
                        title = "Background App Launch",
                        subtitle = "Allow PC to launch Android apps",
                        checked = settings.bgLaunchEnabled,
                        onCheckedChange = { onUpdateSettings(settings.copy(bgLaunchEnabled = it)) },
                    )
                    ToggleRow(
                        title = "Notification Sync",
                        subtitle = "Mirror phone notifications to PC",
                        checked = settings.notifSyncEnabled,
                        onCheckedChange = { onUpdateSettings(settings.copy(notifSyncEnabled = it)) },
                    )
                    ToggleRow(
                        title = "Phone & Call Sync",
                        subtitle = "Forward incoming calls and SMS to PC",
                        checked = settings.phoneSyncEnabled,
                        onCheckedChange = { onUpdateSettings(settings.copy(phoneSyncEnabled = it)) },
                    )
                    ToggleRow(
                        title = "Clipboard Image Sync",
                        subtitle = "Receive images copied on PC",
                        checked = settings.clipImageSyncEnabled,
                        onCheckedChange = { onUpdateSettings(settings.copy(clipImageSyncEnabled = it)) },
                    )
                }
            }

            // Permissions checklist
            item {
                SettingsCard("Permissions") {
                    PermissionRow("Post Notifications", notifGranted) {
                        if (Build.VERSION.SDK_INT >= 33) {
                            permLauncher.launch(arrayOf(Manifest.permission.POST_NOTIFICATIONS))
                        }
                    }
                    PermissionRow("Camera (QR Pairing)", cameraGranted) {
                        permLauncher.launch(arrayOf(Manifest.permission.CAMERA))
                    }
                    PermissionRow("SMS Sync", smsGranted) {
                        permLauncher.launch(arrayOf(Manifest.permission.READ_SMS))
                    }
                    PermissionRow("Gallery & Media", mediaGranted) {
                        val perms = if (Build.VERSION.SDK_INT >= 33) {
                            arrayOf(
                                Manifest.permission.READ_MEDIA_IMAGES,
                                Manifest.permission.READ_MEDIA_VIDEO,
                            )
                        } else {
                            arrayOf(Manifest.permission.READ_EXTERNAL_STORAGE)
                        }
                        permLauncher.launch(perms)
                    }
                    PermissionRow("Display Over Other Apps", overlayGranted) {
                        context.startActivity(
                            Intent(
                                Settings.ACTION_MANAGE_OVERLAY_PERMISSION,
                                Uri.parse("package:${context.packageName}")
                            )
                        )
                    }
                    if (isMiui) {
                        PermissionRow("MIUI Background Pop-up", miuiBgGranted) {
                            openMiuiPermissionSettings(context)
                        }
                    }
                    PermissionRow("Notification Listener Access", notifListenerGranted) {
                        context.startActivity(Intent("android.settings.ACTION_NOTIFICATION_LISTENER_SETTINGS"))
                    }
                }
            }

            // App & Updates
            item {
                SettingsCard("App & Updates") {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text("DeviceLink v${BuildConfig.VERSION_NAME}", fontWeight = FontWeight.Medium)
                            val statusText = when (updaterState) {
                                UpdaterState.Checking -> "Checking for updates..."
                                UpdaterState.UpToDate -> "You are up to date"
                                is UpdaterState.UpdateAvailable -> "Update ${updaterState.latestVersion} available"
                                is UpdaterState.Downloading -> "Downloading ${(updaterState.progress * 100).toInt()}%"
                                UpdaterState.ReadyToInstall -> "Ready to install"
                                is UpdaterState.Error -> updaterState.message
                                UpdaterState.Idle -> "GitHub Releases auto-updater"
                            }
                            Text(statusText, style = MaterialTheme.typography.bodySmall)
                        }
                        TextButton(
                            onClick = onCheckUpdates,
                            enabled = updaterState !is UpdaterState.Checking && updaterState !is UpdaterState.Downloading,
                        ) {
                            Text("Check")
                        }
                    }
                }
            }

            // Device Fingerprint
            if (snapshot.deviceFingerprint.isNotBlank()) {
                item {
                    SettingsCard("Device Identity") {
                        Text("Fingerprint", style = MaterialTheme.typography.bodySmall)
                        Spacer(Modifier.height(4.dp))
                        Text(
                            snapshot.deviceFingerprint,
                            fontFamily = FontFamily.Monospace,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun SettingsCard(title: String, content: @Composable () -> Unit) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(containerColor = Slate800),
        border = BorderStroke(1.dp, Slate700),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(title.uppercase(), style = MaterialTheme.typography.labelMedium, color = Slate400)
            Spacer(Modifier.height(10.dp))
            content()
        }
    }
}

@Composable
private fun ToggleRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyMedium)
            Text(subtitle, style = MaterialTheme.typography.bodySmall)
        }
        Spacer(Modifier.width(12.dp))
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}

@Composable
private fun PermissionRow(
    label: String,
    granted: Boolean,
    onGrant: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            imageVector = if (granted) Icons.Default.CheckCircle else Icons.Default.WarningAmber,
            contentDescription = null,
            tint = if (granted) Emerald400 else Amber400,
        )
        Spacer(Modifier.width(10.dp))
        Text(label, modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        if (!granted) {
            TextButton(onClick = onGrant) {
                Text("Grant")
            }
        }
    }
}
