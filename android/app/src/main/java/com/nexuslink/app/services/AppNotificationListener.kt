package com.nexuslink.app.services

import android.app.Notification
import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.provider.Settings
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log
import com.nexuslink.app.rust.RustBridge
import org.json.JSONArray
import org.json.JSONObject

class AppNotificationListener : NotificationListenerService() {
    companion object {
        private const val TAG = "NotificationListener"

        @Volatile
        var instance: AppNotificationListener? = null

        fun dismissNotification(key: String) {
            try {
                instance?.cancelNotification(key)
            } catch (e: Exception) {
                Log.e(TAG, "Failed to dismiss notification: ${e.message}")
            }
        }

        fun requestPush(): Boolean {
            val inst = instance ?: return false
            inst.pushActiveNotifications()
            return true
        }

        fun tryRebind(context: Context) {
            if (instance != null) return
            val appCtx = context.applicationContext
            val enabled = Settings.Secure.getString(
                appCtx.contentResolver,
                "enabled_notification_listeners"
            )?.contains(appCtx.packageName) == true
            if (!enabled) return
            try {
                val cn = ComponentName(appCtx, AppNotificationListener::class.java)
                val pm = appCtx.packageManager
                pm.setComponentEnabledSetting(
                    cn,
                    PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                    PackageManager.DONT_KILL_APP
                )
                pm.setComponentEnabledSetting(
                    cn,
                    PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
                    PackageManager.DONT_KILL_APP
                )
                requestRebind(cn)
            } catch (e: Exception) {
                Log.e(TAG, "tryRebind failed: ${e.message}")
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        instance = this
    }

    override fun onDestroy() {
        instance = null
        super.onDestroy()
    }

    override fun onListenerConnected() {
        super.onListenerConnected()
        instance = this
        pushActiveNotifications()
    }

    override fun onListenerDisconnected() {
        instance = null
        super.onListenerDisconnected()
    }

    override fun onNotificationPosted(sbn: StatusBarNotification?) {
        super.onNotificationPosted(sbn)
        pushActiveNotifications()
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification?) {
        super.onNotificationRemoved(sbn)
        pushActiveNotifications()
    }

    fun pushActiveNotifications() {
        try {
            val settings = RustBridge.snapshot.value.settings
            if (settings.batterySaverEnabled || !settings.notifSyncEnabled) {
                RustBridge.sendMessage(
                    "sync_notifications",
                    JSONObject().apply { put("notifications", JSONArray()) }
                )
                return
            }

            val activeNotifs = activeNotifications ?: return
            val array = JSONArray()
            for (sbn in activeNotifs) {
                val extras = sbn.notification.extras
                val title = extras.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty()
                val text = extras.getCharSequence(Notification.EXTRA_TEXT)?.toString().orEmpty()
                if (title.isBlank() && text.isBlank()) continue

                array.put(JSONObject().apply {
                    put("id", sbn.key)
                    put("package", sbn.packageName)
                    put("title", title)
                    put("text", text)
                    put("post_time", sbn.postTime)
                    put("is_clearable", sbn.isClearable)
                })
            }

            RustBridge.sendMessage(
                "sync_notifications",
                JSONObject().apply { put("notifications", array) }
            )
        } catch (e: Exception) {
            Log.e(TAG, "Error pushing notifications: ${e.message}")
        }
    }
}
