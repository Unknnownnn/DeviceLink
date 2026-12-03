package com.nexuslink.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.nexuslink.app.rust.RemoteDesktop
import com.nexuslink.app.rust.RustBridge
import com.nexuslink.app.ui.screens.RemoteDesktopScreen
import com.nexuslink.app.ui.theme.DeviceLinkTheme

class RemoteDesktopActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            DeviceLinkTheme {
                val snapshot by RustBridge.snapshot.collectAsStateWithLifecycle()
                RemoteDesktopScreen(snapshot.connection, onBack = { finish() })
            }
        }
    }

    override fun onStop() {
        RemoteDesktop.stop()
        super.onStop()
    }

    override fun onDestroy() {
        RemoteDesktop.stop()
        super.onDestroy()
    }
}
