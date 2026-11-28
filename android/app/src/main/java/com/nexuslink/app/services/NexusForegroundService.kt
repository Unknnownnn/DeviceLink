package com.nexuslink.app.services

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothHeadset
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import com.nexuslink.app.MainActivity
import com.nexuslink.app.R
import com.nexuslink.app.rust.ConnectionState
import com.nexuslink.app.rust.RustBridge
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

class NexusForegroundService : Service() {
    companion object {
        const val CHANNEL_ID = "nexus_connection_channel"
        const val CLIP_CHANNEL_ID = "nexus_clipboard_silent_channel"
        const val ACTION_START = "ACTION_START"
        const val ACTION_STOP = "ACTION_STOP"

        fun start(context: Context) {
            val intent = Intent(context, NexusForegroundService::class.java).apply {
                action = ACTION_START
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }

        fun showClipboardNotification(context: Context, text: String?, imageB64: String?) {
            val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                manager.createNotificationChannel(
                    NotificationChannel(
                        CLIP_CHANNEL_ID,
                        "Clipboard Sync",
                        NotificationManager.IMPORTANCE_LOW
                    )
                )
            }
            val pasteIntent = Intent(context, PasteActivity::class.java).apply {
                if (!text.isNullOrEmpty()) putExtra("CLIPBOARD_TEXT", text)
                if (!imageB64.isNullOrEmpty()) putExtra("CLIPBOARD_IMAGE_B64", imageB64)
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK
            }
            val reqCode = if (!text.isNullOrEmpty()) 2 else 4
            val notifId = if (!text.isNullOrEmpty()) 2 else 3
            val pi = PendingIntent.getActivity(
                context,
                reqCode,
                pasteIntent,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
            )
            val title = if (!text.isNullOrEmpty()) "Text received from PC" else "Image received from PC"
            val body = if (!text.isNullOrEmpty()) text.take(80) else "Tap to copy image to clipboard"

            val notification = NotificationCompat.Builder(context, CLIP_CHANNEL_ID)
                .setContentTitle(title)
                .setContentText(body)
                .setSmallIcon(R.drawable.ic_stat_devicelink)
                .setPriority(NotificationCompat.PRIORITY_LOW)
                .setSilent(true)
                .setContentIntent(pi)
                .addAction(android.R.drawable.ic_menu_save, "Copy", pi)
                .setAutoCancel(true)
                .build()
            manager.notify(notifId, notification)
        }
    }

    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    override fun onCreate() {
        super.onCreate()
        createNotificationChannels()

        serviceScope.launch {
            var lastState: ConnectionState? = null
            RustBridge.snapshot.collect { snap ->
                if (snap.connection != lastState) {
                    lastState = snap.connection
                    updateNotification(snap.connection)
                    if (snap.connection is ConnectionState.Disconnected) {
                        stopForeground(STOP_FOREGROUND_REMOVE)
                        stopSelf()
                    }
                }
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_START -> startForeground(1, buildNotification(RustBridge.snapshot.value.connection))
            ACTION_STOP -> {
                RustBridge.disconnect()
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
        }
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun createNotificationChannels() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(NotificationManager::class.java)
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_ID, "DeviceLink Connection", NotificationManager.IMPORTANCE_LOW)
            )
            nm.createNotificationChannel(
                NotificationChannel(CLIP_CHANNEL_ID, "Clipboard Sync", NotificationManager.IMPORTANCE_LOW)
            )
        }
    }

    private fun updateNotification(state: ConnectionState) {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        nm.notify(1, buildNotification(state))
    }

    private fun buildNotification(state: ConnectionState): Notification {
        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
            },
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        val stopIntent = PendingIntent.getService(
            this,
            1,
            Intent(this, NexusForegroundService::class.java).apply { action = ACTION_STOP },
            PendingIntent.FLAG_IMMUTABLE
        )
        val pushIntent = PendingIntent.getActivity(
            this,
            3,
            Intent(this, PushActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK
            },
            PendingIntent.FLAG_IMMUTABLE
        )
        val text = when (state) {
            is ConnectionState.Connected -> "Connected to ${state.pcName} (${state.transport.name})"
            is ConnectionState.Handshaking -> "Performing handshake..."
            is ConnectionState.Connecting -> state.stage
            is ConnectionState.Error -> "Error: ${state.message}"
            ConnectionState.Disconnected -> "Disconnected"
        }
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle("DeviceLink Active")
            .setContentText(text)
            .setSmallIcon(R.drawable.ic_stat_devicelink)
            .setContentIntent(openIntent)
            .addAction(android.R.drawable.ic_menu_send, "Push Clipboard", pushIntent)
            .addAction(android.R.drawable.ic_menu_close_clear_cancel, "Disconnect", stopIntent)
            .setOngoing(true)
            .build()
    }

    override fun onDestroy() {
        serviceScope.cancel()
        super.onDestroy()
    }
}
