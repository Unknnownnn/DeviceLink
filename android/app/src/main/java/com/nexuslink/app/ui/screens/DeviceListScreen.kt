package com.nexuslink.app.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Computer
import androidx.compose.material.icons.filled.DeleteOutline
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.nexuslink.app.rust.ConnectionState
import com.nexuslink.app.rust.DiscoveredPc
import com.nexuslink.app.rust.UiSnapshot
import com.nexuslink.app.ui.theme.Coral400
import com.nexuslink.app.ui.theme.Emerald400
import com.nexuslink.app.ui.theme.Sky400
import com.nexuslink.app.ui.theme.Slate400
import com.nexuslink.app.ui.theme.Slate700
import com.nexuslink.app.ui.theme.Slate800
import com.nexuslink.app.ui.theme.Slate900

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DeviceListScreen(
    snapshot: UiSnapshot,
    onRefresh: () -> Unit,
    onConnect: (DiscoveredPc) -> Unit,
    onOpenActive: () -> Unit,
    onDeletePeer: (String) -> Unit,
    onOpenScanner: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    val activeFingerprint = (snapshot.connection as? ConnectionState.Connected)?.fingerprint
    val lanPcs = snapshot.discoveredPcs.filter { it.isLanReachable && !it.isSaved }
    val savedPcs = snapshot.discoveredPcs.filter { it.isSaved }

    Scaffold(
        containerColor = Slate900,
        topBar = {
            TopAppBar(
                title = { Text("DeviceLink", fontWeight = FontWeight.Bold) },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = Slate900),
                actions = {
                    IconButton(onClick = onRefresh) {
                        Icon(Icons.Default.Refresh, contentDescription = "Refresh")
                    }
                    IconButton(onClick = onOpenSettings) {
                        Icon(Icons.Default.Settings, contentDescription = "Settings")
                    }
                },
            )
        },
        floatingActionButton = {
            FloatingActionButton(
                onClick = onOpenScanner,
                containerColor = Sky400,
                contentColor = Slate900,
            ) {
                Icon(Icons.Default.QrCodeScanner, contentDescription = "Pair via QR")
            }
        },
    ) { padding ->
        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            when (val conn = snapshot.connection) {
                is ConnectionState.Connecting, is ConnectionState.Handshaking -> {
                    item {
                        StatusBanner(
                            text = if (conn is ConnectionState.Connecting) conn.stage else "Handshaking...",
                            isError = false,
                            busy = true,
                        )
                    }
                }
                is ConnectionState.Error -> {
                    item {
                        StatusBanner(text = conn.message, isError = true, busy = false)
                    }
                }
                else -> {}
            }

            if (lanPcs.isNotEmpty()) {
                item {
                    SectionHeader("Discovered on LAN")
                }
                items(lanPcs, key = { "lan_${it.fingerprint.ifEmpty { it.host }}" }) { pc ->
                    val isActive = activeFingerprint != null && pc.fingerprint.equals(activeFingerprint, ignoreCase = true)
                    PcCard(
                        pc = pc,
                        isPreferred = pc.fingerprint == snapshot.settings.preferredPcFingerprint,
                        isActiveConnected = isActive,
                        showCloudPill = false,
                        onConnect = {
                            when {
                                isActive -> onOpenActive()
                                pc.isSaved -> onConnect(pc)
                                else -> onOpenScanner()
                            }
                        },
                        onDelete = null,
                    )
                }
            }

            if (savedPcs.isNotEmpty()) {
                item {
                    Spacer(Modifier.height(4.dp))
                    SectionHeader("Saved PCs")
                }
                items(savedPcs, key = { "saved_${it.fingerprint.ifEmpty { it.name }}" }) { pc ->
                    val isActive = activeFingerprint != null && pc.fingerprint.equals(activeFingerprint, ignoreCase = true)
                    PcCard(
                        pc = pc,
                        isPreferred = pc.fingerprint == snapshot.settings.preferredPcFingerprint,
                        isActiveConnected = isActive,
                        showCloudPill = true,
                        onConnect = {
                            if (isActive) onOpenActive() else onConnect(pc)
                        },
                        onDelete = if (pc.fingerprint.isNotBlank()) {
                            { onDeletePeer(pc.fingerprint) }
                        } else null,
                    )
                }
            }

            if (lanPcs.isEmpty() && savedPcs.isEmpty()) {
                item {
                    Card(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(top = 32.dp),
                        colors = CardDefaults.cardColors(containerColor = Slate800),
                        border = BorderStroke(1.dp, Slate700),
                    ) {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(24.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Icon(
                                Icons.Default.Computer,
                                contentDescription = null,
                                tint = Sky400,
                                modifier = Modifier.size(48.dp),
                            )
                            Spacer(Modifier.height(12.dp))
                            Text(
                                "No PCs found yet",
                                style = MaterialTheme.typography.titleMedium,
                            )
                            Spacer(Modifier.height(6.dp))
                            Text(
                                "Ensure DeviceLink is running on your PC or tap the QR button to pair.",
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SectionHeader(title: String) {
    Text(
        text = title.uppercase(),
        style = MaterialTheme.typography.labelMedium,
        color = Slate400,
        modifier = Modifier.padding(vertical = 4.dp),
    )
}

@Composable
private fun StatusBanner(text: String, isError: Boolean, busy: Boolean) {
    val accent = if (isError) Coral400 else Sky400
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(12.dp),
        color = Slate800,
        border = BorderStroke(1.dp, accent.copy(alpha = 0.5f)),
    ) {
        Row(
            modifier = Modifier.padding(14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (busy) {
                CircularProgressIndicator(
                    modifier = Modifier.size(18.dp),
                    strokeWidth = 2.dp,
                    color = accent,
                )
                Spacer(Modifier.width(12.dp))
            }
            Text(text = text, color = accent, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

@Composable
private fun PcCard(
    pc: DiscoveredPc,
    isPreferred: Boolean,
    isActiveConnected: Boolean,
    showCloudPill: Boolean,
    onConnect: () -> Unit,
    onDelete: (() -> Unit)?,
) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(
            containerColor = if (isActiveConnected) Emerald400.copy(alpha = 0.08f) else Slate800
        ),
        border = BorderStroke(
            width = if (isActiveConnected) 2.dp else 1.dp,
            color = if (isActiveConnected) Emerald400 else Slate700,
        ),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(
                Icons.Default.Computer,
                contentDescription = null,
                tint = Sky400,
                modifier = Modifier.size(32.dp),
            )
            Spacer(Modifier.width(12.dp))
            Column(modifier = Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(pc.name, style = MaterialTheme.typography.titleMedium)
                    if (isPreferred) {
                        Spacer(Modifier.width(6.dp))
                        Icon(
                            Icons.Default.Star,
                            contentDescription = "Preferred",
                            tint = Sky400,
                            modifier = Modifier.size(16.dp),
                        )
                    }
                }
                Spacer(Modifier.height(2.dp))
                val subtitle = if (pc.host.isNotBlank()) "${pc.host}:${pc.port}" else pc.fingerprint.take(16)
                Text(subtitle, style = MaterialTheme.typography.bodySmall)
                if (showCloudPill) {
                    Spacer(Modifier.height(6.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        if (pc.isLanReachable) {
                            Surface(
                                shape = RoundedCornerShape(999.dp),
                                color = Sky400.copy(alpha = 0.15f),
                            ) {
                                Text(
                                    text = "LAN",
                                    color = Sky400,
                                    style = MaterialTheme.typography.labelMedium,
                                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                                )
                            }
                        }
                        val pillColor = if (pc.isCloudOnline) Emerald400 else Slate400
                        Surface(
                            shape = RoundedCornerShape(999.dp),
                            color = pillColor.copy(alpha = 0.15f),
                        ) {
                            Text(
                                text = if (pc.isCloudOnline) "Cloud Online" else "Cloud Offline",
                                color = pillColor,
                                style = MaterialTheme.typography.labelMedium,
                                modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                            )
                        }
                    }
                }
            }
            if (onDelete != null) {
                IconButton(onClick = onDelete) {
                    Icon(
                        Icons.Default.DeleteOutline,
                        contentDescription = "Remove PC",
                        tint = Slate400,
                    )
                }
            }
            Button(
                onClick = onConnect,
                colors = ButtonDefaults.buttonColors(
                    containerColor = if (isActiveConnected) Emerald400 else Sky400,
                    contentColor = Slate900,
                ),
            ) {
                Text(
                    when {
                        isActiveConnected -> "Open"
                        pc.isSaved -> "Connect"
                        else -> "Pair QR"
                    },
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }
    }
}
