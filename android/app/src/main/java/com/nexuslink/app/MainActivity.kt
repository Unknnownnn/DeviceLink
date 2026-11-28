package com.nexuslink.app

import android.Manifest
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.nexuslink.app.rust.ConnectionState
import com.nexuslink.app.rust.RustBridge
import com.nexuslink.app.services.AppNotificationListener
import com.nexuslink.app.services.NsdHelper
import com.nexuslink.app.ui.screens.ConnectionScreen
import com.nexuslink.app.ui.screens.DeviceListScreen
import com.nexuslink.app.ui.screens.QrScannerScreen
import com.nexuslink.app.ui.screens.SettingsScreen
import com.nexuslink.app.ui.theme.DeviceLinkTheme
import com.nexuslink.app.ui.theme.Sky400
import com.nexuslink.app.ui.theme.Slate800
import com.nexuslink.app.updater.GitHubUpdater
import com.nexuslink.app.updater.UpdaterState
import kotlinx.coroutines.launch

private enum class ScreenRoute {
    DEVICES,
    CONNECTION,
    SCANNER,
    SETTINGS,
}

class MainActivity : ComponentActivity() {
    private val permissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions()
    ) { }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        if (Build.VERSION.SDK_INT >= 33) {
            permissionLauncher.launch(arrayOf(Manifest.permission.POST_NOTIFICATIONS))
        }
        AppNotificationListener.tryRebind(this)

        setContent {
            DeviceLinkTheme {
                val snapshot by RustBridge.snapshot.collectAsState()
                val updater = remember { GitHubUpdater(applicationContext) }
                val updaterState by updater.state.collectAsState()
                val updateScope = rememberCoroutineScope()
                var route by remember { mutableStateOf(ScreenRoute.DEVICES) }
                var wasConnected by remember { mutableStateOf(false) }

                LaunchedEffect(Unit) {
                    updater.checkForUpdates()
                }

                LaunchedEffect(snapshot.connection) {
                    val isConnected = snapshot.connection is ConnectionState.Connected
                    if (isConnected && !wasConnected) {
                        NsdHelper.stop()
                        route = ScreenRoute.CONNECTION
                    } else if (!isConnected && wasConnected) {
                        NsdHelper.start(this@MainActivity)
                        if (route == ScreenRoute.CONNECTION) {
                            route = ScreenRoute.DEVICES
                        }
                    } else if (!isConnected && route == ScreenRoute.CONNECTION) {
                        route = ScreenRoute.DEVICES
                    }
                    wasConnected = isConnected
                }

                BackHandler(enabled = route != ScreenRoute.DEVICES) {
                    route = ScreenRoute.DEVICES
                }

                when (route) {
                    ScreenRoute.CONNECTION -> ConnectionScreen(
                        snapshot = snapshot,
                        onBack = { route = ScreenRoute.DEVICES },
                        onDisconnect = { RustBridge.disconnect() },
                    )
                    ScreenRoute.DEVICES -> DeviceListScreen(
                        snapshot = snapshot,
                        onRefresh = {
                            NsdHelper.restart(this)
                            RustBridge.refreshDiscovery()
                        },
                        onConnect = { pc ->
                            RustBridge.connect(pc.host, pc.port, pc.fingerprint)
                        },
                        onOpenActive = { route = ScreenRoute.CONNECTION },
                        onDeletePeer = { fp -> RustBridge.deletePeer(fp) },
                        onOpenScanner = { route = ScreenRoute.SCANNER },
                        onOpenSettings = { route = ScreenRoute.SETTINGS },
                    )
                    ScreenRoute.SCANNER -> QrScannerScreen(
                        onBack = { route = ScreenRoute.DEVICES },
                    )
                    ScreenRoute.SETTINGS -> SettingsScreen(
                        snapshot = snapshot,
                        updaterState = updaterState,
                        onCheckUpdates = { updateScope.launch { updater.checkForUpdates() } },
                        onUpdateSettings = { RustBridge.updateSettings(it) },
                        onBack = { route = ScreenRoute.DEVICES },
                    )
                }

                when (val u = updaterState) {
                    is UpdaterState.UpdateAvailable -> {
                        AlertDialog(
                            onDismissRequest = { updater.resetState() },
                            containerColor = Slate800,
                            title = { Text("Update Available") },
                            text = {
                                Text("DeviceLink ${u.latestVersion} is available (current: v${BuildConfig.VERSION_NAME}). Download and install now?")
                            },
                            confirmButton = {
                                TextButton(onClick = {
                                    updateScope.launch { updater.downloadAndInstall(u.downloadUrl) }
                                }) {
                                    Text("Update", color = Sky400)
                                }
                            },
                            dismissButton = {
                                TextButton(onClick = { updater.resetState() }) {
                                    Text("Later")
                                }
                            },
                        )
                    }
                    is UpdaterState.Downloading -> {
                        AlertDialog(
                            onDismissRequest = {},
                            containerColor = Slate800,
                            title = { Text("Downloading Update...") },
                            text = {
                                Column {
                                    LinearProgressIndicator(
                                        progress = { u.progress },
                                        modifier = Modifier.fillMaxWidth(),
                                        color = Sky400,
                                    )
                                    Spacer(Modifier.height(8.dp))
                                    Text("${(u.progress * 100).toInt()}%")
                                }
                            },
                            confirmButton = {},
                        )
                    }
                    else -> {}
                }
            }
        }
    }
}
