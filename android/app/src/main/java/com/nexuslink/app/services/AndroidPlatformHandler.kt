package com.nexuslink.app.services

import android.Manifest
import android.annotation.SuppressLint
import android.app.ActivityOptions
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.RecoverableSecurityException
import android.app.WallpaperManager
import android.content.BroadcastReceiver
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.graphics.Bitmap
import android.hardware.camera2.CameraManager
import android.media.AudioManager
import android.net.Uri
import android.os.BatteryManager
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.AlarmClock
import android.provider.CalendarContract
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.widget.Toast
import android.provider.Settings
import android.util.Base64
import android.util.Log
import android.util.Size
import androidx.core.content.ContextCompat
import com.nexuslink.app.rust.RustBridge
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.TimeZone

object AndroidPlatformHandler {
    private const val TAG = "AndroidPlatformHandler"

    private lateinit var appContext: Context
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @Volatile
    private var telemetryActive = false

    @Volatile
    private var smsSyncActive = false

    private var statusReceiver: BroadcastReceiver? = null
    private var smsObserver: ContentObserver? = null

    fun init(context: Context) {
        appContext = context.applicationContext
    }

    fun handleClipboardReceived(text: String?, imageB64: String?) {
        if (!::appContext.isInitialized) return
        if (text.isNullOrEmpty() && imageB64.isNullOrEmpty()) return
        NexusForegroundService.showClipboardNotification(appContext, text, imageB64)
    }

    fun handleFileReceived(fileName: String, tempPath: String, isGallery: Boolean) {
        if (!::appContext.isInitialized) return
        scope.launch {
            val src = File(tempPath)
            if (!src.exists()) return@launch
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    val resolver = appContext.contentResolver
                    val collection = if (isGallery && isImageName(fileName)) {
                        MediaStore.Images.Media.EXTERNAL_CONTENT_URI
                    } else {
                        MediaStore.Downloads.EXTERNAL_CONTENT_URI
                    }
                    val relPath = if (isGallery && isImageName(fileName)) {
                        "${Environment.DIRECTORY_PICTURES}/DeviceLink"
                    } else {
                        "${Environment.DIRECTORY_DOWNLOADS}/DeviceLink"
                    }
                    val values = ContentValues().apply {
                        put(MediaStore.MediaColumns.DISPLAY_NAME, fileName)
                        put(MediaStore.MediaColumns.RELATIVE_PATH, relPath)
                        put(MediaStore.MediaColumns.IS_PENDING, 1)
                    }
                    val uri = resolver.insert(collection, values)
                    if (uri != null) {
                        resolver.openOutputStream(uri)?.use { out ->
                            src.inputStream().use { input -> input.copyTo(out) }
                        }
                        values.clear()
                        values.put(MediaStore.MediaColumns.IS_PENDING, 0)
                        resolver.update(uri, values, null, null)
                    }
                } else {
                    @Suppress("DEPRECATION")
                    val dir = File(
                        Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
                        "DeviceLink"
                    ).apply { mkdirs() }
                    val dst = File(dir, fileName)
                    src.copyTo(dst, overwrite = true)
                }
                Log.i(TAG, "Saved incoming file: $fileName")
            } catch (e: Exception) {
                Log.e(TAG, "Failed saving incoming file $fileName: ${e.message}")
            } finally {
                src.delete()
            }
        }
    }

    fun handleAndroidAction(payloadJson: String) {
        if (!::appContext.isInitialized) return
        val payload = runCatching { JSONObject(payloadJson) }.getOrNull() ?: return
        val action = payload.optString("action", "")
        when (action) {
            "open_notification_settings" -> runCatching {
                appContext.startActivity(
                    Intent("android.settings.ACTION_NOTIFICATION_LISTENER_SETTINGS")
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                )
            }
            "open_app_details" -> runCatching {
                appContext.startActivity(
                    Intent(
                        Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        Uri.parse("package:${appContext.packageName}")
                    ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                )
            }
            "launch_app" -> handleLaunchApp(payload)
            "toggle_torch" -> handleToggleTorch(payload)
            "volume_control" -> handleVolumeControl(payload)
            "set_ringer_mode" -> handleSetRingerMode(payload)
            "set_vibrate" -> handleSetVibrate(payload)
            "set_dnd" -> handleSetDnd(payload)
            "set_airplane_mode" -> handleSetAirplaneMode()
            "set_alarm" -> handleSetAlarm(payload)
            "create_calendar_event" -> handleCreateCalendarEvent(payload)
        }
    }

    fun handlePcRequest(msgType: String, payloadJson: String) {
        if (!::appContext.isInitialized) return
        val payload = runCatching { JSONObject(payloadJson) }.getOrElse { JSONObject() }
        when (msgType) {
            "connected" -> {
                NexusForegroundService.start(appContext)
                val deckApps = RustBridge.snapshot.value.settings.desktopDeckApps
                if (deckApps.isNotEmpty()) {
                    RustBridge.updateDesktopDeck(deckApps)
                }
                telemetryActive = true
                registerStatusReceiver()
                syncPhoneStatusAndWallpaper()
                pushNotificationsIfAllowed()
            }
            "query_gallery" -> syncGallery(payload)
            "download_gallery_item" -> downloadGalleryItem(payload)
            "delete_gallery_item" -> deleteGalleryItem(payload)
            "telemetry_control" -> {
                val enable = payload.optBoolean("enable", true)
                telemetryActive = enable
                if (enable) {
                    registerStatusReceiver()
                    syncPhoneStatusAndWallpaper()
                    pushNotificationsIfAllowed()
                } else {
                    unregisterStatusReceiver()
                }
            }
            "request_phone_status" -> syncPhoneStatusAndWallpaper()
            "dismiss_notification" -> {
                val key = payload.optString("id", "")
                if (key.isNotBlank()) AppNotificationListener.dismissNotification(key)
            }
            "start_sms_sync" -> {
                smsSyncActive = true
                registerSmsObserver()
                syncSmsMessages()
            }
            "stop_sms_sync" -> {
                smsSyncActive = false
                unregisterSmsObserver()
            }
        }
    }

    // ── Remote Android Actions ──────────────────────────────────────────────

    private fun handleLaunchApp(payload: JSONObject) {
        val settings = RustBridge.snapshot.value.settings
        if (settings.batterySaverEnabled || !settings.bgLaunchEnabled) return

        val appInput = (payload.optString("package_or_app_name").takeIf { it.isNotBlank() }
            ?: payload.optString("package").takeIf { it.isNotBlank() }
            ?: payload.optString("app_name").takeIf { it.isNotBlank() }
            ?: payload.optString("name")).trim()
        if (appInput.isBlank()) return

        val pkg = when (appInput.lowercase()) {
            "whatsapp" -> "com.whatsapp"
            "instagram" -> "com.instagram.android"
            "youtube", "yt" -> "com.google.android.youtube"
            "chrome" -> "com.android.chrome"
            "facebook", "fb" -> "com.facebook.katana"
            "spotify" -> "com.spotify.music"
            "gmail" -> "com.google.android.gm"
            "maps" -> "com.google.android.apps.maps"
            else -> appInput
        }

        val activeCtx = AppNotificationListener.instance ?: appContext
        val launchIntent = Intent(activeCtx, LaunchAppActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
            putExtra(LaunchAppActivity.EXTRA_PACKAGE, pkg)
        }
        try {
            activeCtx.startActivity(launchIntent)
        } catch (_: Exception) {
            try {
                if (Build.VERSION.SDK_INT >= 34) {
                    val opts = ActivityOptions.makeBasic()
                        .setPendingIntentBackgroundActivityStartMode(
                            ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED
                        )
                    val pi = PendingIntent.getActivity(
                        activeCtx,
                        0,
                        launchIntent,
                        PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
                    )
                    pi.send(activeCtx, 0, null, null, null, null, opts.toBundle())
                } else {
                    val pi = PendingIntent.getActivity(
                        activeCtx,
                        0,
                        launchIntent,
                        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
                    )
                    pi.send()
                }
            } catch (e: Exception) {
                Log.e(TAG, "LaunchApp fallback failed: ${e.message}")
            }
        }
    }

    private fun handleToggleTorch(payload: JSONObject) {
        val state = payload.optBoolean("state", false) ||
            payload.optString("state", "").lowercase() in listOf("true", "on", "yes", "1")
        try {
            val cm = appContext.getSystemService(Context.CAMERA_SERVICE) as CameraManager
            val id = cm.cameraIdList.firstOrNull() ?: return
            cm.setTorchMode(id, state)
        } catch (e: Exception) {
            Log.e(TAG, "toggle_torch failed: ${e.message}")
        }
    }

    private fun handleVolumeControl(payload: JSONObject) {
        val streamStr = payload.optString("stream", "media")
        val level = payload.optInt("volume_level", -1).takeIf { it != -1 }
            ?: payload.optInt("level", -1).takeIf { it != -1 }
            ?: payload.optInt("volume", -1)
        if (level !in 0..100) return
        try {
            val am = appContext.getSystemService(Context.AUDIO_SERVICE) as AudioManager
            val stream = if (streamStr.equals("ring", true)) AudioManager.STREAM_RING else AudioManager.STREAM_MUSIC
            val max = am.getStreamMaxVolume(stream)
            am.setStreamVolume(stream, (max * (level / 100.0)).toInt(), AudioManager.FLAG_SHOW_UI)
        } catch (e: Exception) {
            Log.e(TAG, "volume_control failed: ${e.message}")
        }
    }

    private fun handleSetRingerMode(payload: JSONObject) {
        val mode = payload.optString("ringer_mode").ifBlank { payload.optString("mode", "normal") }
        try {
            val am = appContext.getSystemService(Context.AUDIO_SERVICE) as AudioManager
            val target = when (mode.lowercase()) {
                "silent" -> AudioManager.RINGER_MODE_SILENT
                "vibrate" -> AudioManager.RINGER_MODE_VIBRATE
                else -> AudioManager.RINGER_MODE_NORMAL
            }
            if (target == AudioManager.RINGER_MODE_SILENT || am.ringerMode == AudioManager.RINGER_MODE_SILENT) {
                val nm = appContext.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
                if (!nm.isNotificationPolicyAccessGranted) {
                    openDndPolicySettings()
                    return
                }
            }
            am.ringerMode = target
            syncPhoneStatusAndWallpaper()
        } catch (e: Exception) {
            Log.e(TAG, "set_ringer_mode failed: ${e.message}")
        }
    }

    private fun handleSetVibrate(payload: JSONObject) {
        val enable = payload.optBoolean("state", true)
        try {
            val nm = appContext.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            val am = appContext.getSystemService(Context.AUDIO_SERVICE) as AudioManager
            if (am.ringerMode == AudioManager.RINGER_MODE_SILENT && !nm.isNotificationPolicyAccessGranted) {
                openDndPolicySettings()
                return
            }
            am.ringerMode = if (enable) AudioManager.RINGER_MODE_VIBRATE else AudioManager.RINGER_MODE_NORMAL
            syncPhoneStatusAndWallpaper()
        } catch (e: Exception) {
            Log.e(TAG, "set_vibrate failed: ${e.message}")
        }
    }

    private fun handleSetDnd(payload: JSONObject) {
        val enable = payload.optBoolean("state", true)
        try {
            val nm = appContext.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            if (!nm.isNotificationPolicyAccessGranted) {
                openDndPolicySettings()
                return
            }
            nm.setInterruptionFilter(
                if (enable) NotificationManager.INTERRUPTION_FILTER_PRIORITY
                else NotificationManager.INTERRUPTION_FILTER_ALL
            )
            syncPhoneStatusAndWallpaper()
        } catch (e: Exception) {
            Log.e(TAG, "set_dnd failed: ${e.message}")
        }
    }

    private fun handleSetAirplaneMode() {
        runCatching {
            val canWriteSecure = ContextCompat.checkSelfPermission(
                appContext,
                "android.permission.WRITE_SECURE_SETTINGS"
            ) == PackageManager.PERMISSION_GRANTED
            if (canWriteSecure) {
                val current = Settings.Global.getInt(
                    appContext.contentResolver,
                    Settings.Global.AIRPLANE_MODE_ON,
                    0
                ) == 1
                val next = if (current) 0 else 1
                Settings.Global.putInt(
                    appContext.contentResolver,
                    Settings.Global.AIRPLANE_MODE_ON,
                    next
                )
                appContext.sendBroadcast(
                    Intent(Intent.ACTION_AIRPLANE_MODE_CHANGED).putExtra("state", next == 1)
                )
                syncPhoneStatusAndWallpaper()
                return
            }
            android.os.Handler(android.os.Looper.getMainLooper()).post {
                Toast.makeText(
                    appContext,
                    "Grant WRITE_SECURE_SETTINGS via ADB for 1-tap Airplane toggle",
                    Toast.LENGTH_SHORT
                ).show()
            }
            appContext.startActivity(
                Intent(Settings.ACTION_AIRPLANE_MODE_SETTINGS)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
        }.onFailure {
            Log.e(TAG, "set_airplane_mode failed: ${it.message}")
        }
    }

    private fun openDndPolicySettings() {
        runCatching {
            appContext.startActivity(
                Intent(Settings.ACTION_NOTIFICATION_POLICY_ACCESS_SETTINGS)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
        }
    }

    private fun handleSetAlarm(payload: JSONObject) {
        val hour = payload.optInt("alarm_hour", -1).takeIf { it != -1 } ?: payload.optInt("hour", -1)
        val minute = payload.optInt("alarm_minute", -1).takeIf { it != -1 } ?: payload.optInt("minute", 0)
        val message = payload.optString("alarm_message").ifBlank { payload.optString("message", "DeviceLink Alarm") }
        if (hour !in 0..23) return
        runCatching {
            appContext.startActivity(
                Intent(AlarmClock.ACTION_SET_ALARM).apply {
                    putExtra(AlarmClock.EXTRA_HOUR, hour)
                    putExtra(AlarmClock.EXTRA_MINUTES, minute.coerceIn(0, 59))
                    putExtra(AlarmClock.EXTRA_MESSAGE, message)
                    putExtra(AlarmClock.EXTRA_SKIP_UI, true)
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            )
        }
    }

    private fun handleCreateCalendarEvent(payload: JSONObject) {
        val title = payload.optString("event_title").ifBlank { payload.optString("title", "DeviceLink Task") }
        val desc = payload.optString("event_description").ifBlank { payload.optString("description", "") }
        val startStr = payload.optString("event_start_time", "")
        val endStr = payload.optString("event_end_time", "")

        val now = System.currentTimeMillis()
        val startMs = parseIsoLocalMs(startStr) ?: (now + 3600_000)
        val endMs = parseIsoLocalMs(endStr) ?: (startMs + 3600_000)

        val hasRead = ContextCompat.checkSelfPermission(appContext, Manifest.permission.READ_CALENDAR) == PackageManager.PERMISSION_GRANTED
        val hasWrite = ContextCompat.checkSelfPermission(appContext, Manifest.permission.WRITE_CALENDAR) == PackageManager.PERMISSION_GRANTED

        if (hasRead && hasWrite) {
            scope.launch {
                try {
                    var calId = 1L
                    appContext.contentResolver.query(
                        CalendarContract.Calendars.CONTENT_URI,
                        arrayOf(CalendarContract.Calendars._ID, CalendarContract.Calendars.IS_PRIMARY),
                        null,
                        null,
                        null
                    )?.use { c ->
                        if (c.moveToFirst()) {
                            calId = c.getLong(0)
                            do {
                                if (c.getInt(1) == 1) {
                                    calId = c.getLong(0)
                                    break
                                }
                            } while (c.moveToNext())
                        }
                    }
                    val cv = ContentValues().apply {
                        put(CalendarContract.Events.CALENDAR_ID, calId)
                        put(CalendarContract.Events.TITLE, title)
                        put(CalendarContract.Events.DESCRIPTION, desc)
                        put(CalendarContract.Events.DTSTART, startMs)
                        put(CalendarContract.Events.DTEND, endMs)
                        put(CalendarContract.Events.EVENT_TIMEZONE, TimeZone.getDefault().id)
                    }
                    appContext.contentResolver.insert(CalendarContract.Events.CONTENT_URI, cv)
                    return@launch
                } catch (e: Exception) {
                    Log.w(TAG, "Direct calendar insert failed, falling back to intent: ${e.message}")
                }
                launchCalendarIntent(title, desc, startMs, endMs)
            }
        } else {
            launchCalendarIntent(title, desc, startMs, endMs)
        }
    }

    private fun launchCalendarIntent(title: String, desc: String, startMs: Long, endMs: Long) {
        runCatching {
            appContext.startActivity(
                Intent(Intent.ACTION_INSERT).apply {
                    data = CalendarContract.Events.CONTENT_URI
                    putExtra(CalendarContract.Events.TITLE, title)
                    putExtra(CalendarContract.Events.DESCRIPTION, desc)
                    putExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, startMs)
                    putExtra(CalendarContract.EXTRA_EVENT_END_TIME, endMs)
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            )
        }
    }

    private fun parseIsoLocalMs(raw: String): Long? {
        if (raw.isBlank()) return null
        return runCatching {
            val clean = raw.substringBefore("+").substringBefore("Z")
            LocalDateTime.parse(clean, DateTimeFormatter.ISO_LOCAL_DATE_TIME)
                .atZone(ZoneId.systemDefault())
                .toInstant()
                .toEpochMilli()
        }.getOrNull()
    }

    // ── Telemetry & Status ──────────────────────────────────────────────────

    @SuppressLint("MissingPermission")
    fun syncPhoneStatusAndWallpaper() {
        scope.launch {
            val payload = JSONObject()
            runCatching {
                val am = appContext.getSystemService(Context.AUDIO_SERVICE) as AudioManager
                payload.put(
                    "ringer_mode",
                    when (am.ringerMode) {
                        AudioManager.RINGER_MODE_SILENT -> "silent"
                        AudioManager.RINGER_MODE_VIBRATE -> "vibrate"
                        AudioManager.RINGER_MODE_NORMAL -> "normal"
                        else -> "unknown"
                    }
                )
            }.onFailure { payload.put("ringer_mode", "unknown") }

            runCatching {
                val nm = appContext.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
                payload.put("dnd_enabled", nm.currentInterruptionFilter != NotificationManager.INTERRUPTION_FILTER_ALL)
            }.onFailure { payload.put("dnd_enabled", false) }

            runCatching {
                val airplane = Settings.Global.getInt(appContext.contentResolver, Settings.Global.AIRPLANE_MODE_ON, 0) != 0
                payload.put("airplane_mode", airplane)
            }.onFailure { payload.put("airplane_mode", false) }

            runCatching {
                val battery = appContext.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
                val level = battery?.getIntExtra(BatteryManager.EXTRA_LEVEL, -1) ?: -1
                val scale = battery?.getIntExtra(BatteryManager.EXTRA_SCALE, -1) ?: -1
                val pct = if (level >= 0 && scale > 0) (level * 100 / scale.toFloat()).toInt() else 100
                val status = battery?.getIntExtra(BatteryManager.EXTRA_STATUS, -1) ?: -1
                val charging = status == BatteryManager.BATTERY_STATUS_CHARGING ||
                    status == BatteryManager.BATTERY_STATUS_FULL
                payload.put("battery_level", pct)
                payload.put("is_charging", charging)
            }.onFailure {
                payload.put("battery_level", 100)
                payload.put("is_charging", false)
            }

            runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
                    val colors = WallpaperManager.getInstance(appContext).getWallpaperColors(WallpaperManager.FLAG_SYSTEM)
                    payload.put("primary_color", colors?.primaryColor?.let { String.format("#%06X", 0xFFFFFF and it.toArgb()) }.orEmpty())
                    payload.put("secondary_color", colors?.secondaryColor?.let { String.format("#%06X", 0xFFFFFF and it.toArgb()) }.orEmpty())
                    payload.put("tertiary_color", colors?.tertiaryColor?.let { String.format("#%06X", 0xFFFFFF and it.toArgb()) }.orEmpty())
                }
            }

            RustBridge.sendMessage("sync_phone_status", payload)
        }
    }

    private fun pushNotificationsIfAllowed() {
        if (!telemetryActive) return
        val pkg = appContext.packageName
        val enabled = Settings.Secure.getString(appContext.contentResolver, "enabled_notification_listeners")
            ?.contains(pkg) == true
        if (!enabled) {
            RustBridge.sendMessage("sync_notifications", JSONObject().apply { put("error", "permission_denied") })
        } else if (!AppNotificationListener.requestPush()) {
            AppNotificationListener.tryRebind(appContext)
            scope.launch {
                kotlinx.coroutines.delay(700)
                if (!AppNotificationListener.requestPush()) {
                    RustBridge.sendMessage("sync_notifications", JSONObject().apply { put("error", "listener_not_bound") })
                }
            }
        }
    }

    private fun registerStatusReceiver() {
        if (statusReceiver != null) return
        val filter = IntentFilter().apply {
            addAction(AudioManager.RINGER_MODE_CHANGED_ACTION)
            addAction(NotificationManager.ACTION_INTERRUPTION_FILTER_CHANGED)
            addAction(Intent.ACTION_AIRPLANE_MODE_CHANGED)
            addAction(Intent.ACTION_BATTERY_CHANGED)
        }
        val receiver = object : BroadcastReceiver() {
            private var lastBattery = -1
            private var lastCharging = false
            private var lastRinger = ""

            override fun onReceive(context: Context, intent: Intent) {
                if (!telemetryActive) return
                var shouldSync = intent.action != Intent.ACTION_BATTERY_CHANGED
                if (intent.action == Intent.ACTION_BATTERY_CHANGED) {
                    val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
                    val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
                    val pct = if (level >= 0 && scale > 0) (level * 100 / scale.toFloat()).toInt() else 100
                    val status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
                    val charging = status == BatteryManager.BATTERY_STATUS_CHARGING ||
                        status == BatteryManager.BATTERY_STATUS_FULL
                    if (pct != lastBattery || charging != lastCharging) {
                        lastBattery = pct
                        lastCharging = charging
                        shouldSync = true
                    }
                } else {
                    val am = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
                    val ringer = am.ringerMode.toString()
                    if (ringer != lastRinger) {
                        lastRinger = ringer
                        shouldSync = true
                    }
                }
                if (shouldSync) syncPhoneStatusAndWallpaper()
            }
        }
        statusReceiver = receiver
        runCatching { appContext.registerReceiver(receiver, filter) }
    }

    private fun unregisterStatusReceiver() {
        statusReceiver?.let { runCatching { appContext.unregisterReceiver(it) } }
        statusReceiver = null
    }

    // ── SMS Sync ────────────────────────────────────────────────────────────

    private fun registerSmsObserver() {
        if (smsObserver != null) return
        val obs = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                if (smsSyncActive) syncSmsMessages()
            }
        }
        smsObserver = obs
        runCatching {
            appContext.contentResolver.registerContentObserver(Uri.parse("content://sms"), true, obs)
        }
    }

    private fun unregisterSmsObserver() {
        smsObserver?.let { runCatching { appContext.contentResolver.unregisterContentObserver(it) } }
        smsObserver = null
    }

    private fun syncSmsMessages() {
        if (!smsSyncActive) return
        scope.launch {
            if (ContextCompat.checkSelfPermission(appContext, Manifest.permission.READ_SMS)
                != PackageManager.PERMISSION_GRANTED
            ) {
                RustBridge.sendMessage("sync_sms", JSONObject().apply { put("error", "permission_denied") })
                return@launch
            }
            val arr = JSONArray()
            runCatching {
                appContext.contentResolver.query(
                    Uri.parse("content://sms/inbox"),
                    arrayOf("_id", "address", "body", "date", "read"),
                    null,
                    null,
                    "date DESC LIMIT 30"
                )?.use { c ->
                    val idIdx = c.getColumnIndex("_id")
                    val addrIdx = c.getColumnIndex("address")
                    val bodyIdx = c.getColumnIndex("body")
                    val dateIdx = c.getColumnIndex("date")
                    val readIdx = c.getColumnIndex("read")
                    while (c.moveToNext()) {
                        arr.put(JSONObject().apply {
                            put("id", if (idIdx >= 0) c.getString(idIdx) else "")
                            put("sender", if (addrIdx >= 0) c.getString(addrIdx) else "Unknown")
                            put("body", if (bodyIdx >= 0) c.getString(bodyIdx) else "")
                            put("date", if (dateIdx >= 0) c.getLong(dateIdx) else 0L)
                            put("read", if (readIdx >= 0) c.getInt(readIdx) == 1 else true)
                        })
                    }
                }
            }
            RustBridge.sendMessage("sync_sms", JSONObject().apply { put("messages", arr) })
        }
    }

    // ── Gallery Query / Download / Delete ───────────────────────────────────

    private fun hasGalleryPermission(includeImages: Boolean, includeVideos: Boolean): Boolean {
        return if (Build.VERSION.SDK_INT >= 33) {
            var ok = true
            if (includeImages) {
                ok = ok && ContextCompat.checkSelfPermission(
                    appContext, Manifest.permission.READ_MEDIA_IMAGES
                ) == PackageManager.PERMISSION_GRANTED
            }
            if (includeVideos) {
                ok = ok && ContextCompat.checkSelfPermission(
                    appContext, Manifest.permission.READ_MEDIA_VIDEO
                ) == PackageManager.PERMISSION_GRANTED
            }
            ok
        } else {
            ContextCompat.checkSelfPermission(
                appContext, Manifest.permission.READ_EXTERNAL_STORAGE
            ) == PackageManager.PERMISSION_GRANTED
        }
    }

    private fun syncGallery(payload: JSONObject) {
        scope.launch {
            val offset = payload.optInt("offset", 0)
            val limit = payload.optInt("limit", 20)
            val includeImages = payload.optBoolean("include_images", true)
            val includeVideos = payload.optBoolean("include_videos", false)
            val sortBy = payload.optString("sort_by", "date")
            val sortOrder = payload.optString("sort_order", "DESC")
            val excludeThumbnails = payload.optBoolean("exclude_thumbnails", false)

            if (!hasGalleryPermission(includeImages, includeVideos)) {
                RustBridge.sendMessage("sync_gallery", JSONObject().apply { put("error", "permission_denied") })
                return@launch
            }

            val items = JSONArray()
            val mediaItems = mutableListOf<Triple<Long, Boolean, JSONObject>>()
            if (includeImages) {
                queryMediaCollection(
                    MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                    isVideo = false,
                    excludeThumbnails = excludeThumbnails,
                    out = mediaItems
                )
            }
            if (includeVideos) {
                queryMediaCollection(
                    MediaStore.Video.Media.EXTERNAL_CONTENT_URI,
                    isVideo = true,
                    excludeThumbnails = excludeThumbnails,
                    out = mediaItems
                )
            }

            val sorted = when (sortBy.lowercase()) {
                "size" -> if (sortOrder.equals("ASC", true)) mediaItems.sortedBy { it.third.optLong("size") }
                else mediaItems.sortedByDescending { it.third.optLong("size") }
                "name" -> if (sortOrder.equals("ASC", true)) mediaItems.sortedBy { it.third.optString("name") }
                else mediaItems.sortedByDescending { it.third.optString("name") }
                else -> if (sortOrder.equals("ASC", true)) mediaItems.sortedBy { it.first }
                else mediaItems.sortedByDescending { it.first }
            }

            sorted.drop(offset).take(limit).forEach { items.put(it.third) }

            RustBridge.sendMessage("sync_gallery", JSONObject().apply {
                put("items", items)
                put("offset", offset)
                put("limit", limit)
                put("include_images", includeImages)
                put("include_videos", includeVideos)
                put("sort_by", sortBy)
                put("sort_order", sortOrder)
                put("exclude_thumbnails", excludeThumbnails)
            })
        }
    }

    private fun queryMediaCollection(
        collection: Uri,
        isVideo: Boolean,
        excludeThumbnails: Boolean,
        out: MutableList<Triple<Long, Boolean, JSONObject>>,
    ) {
        val proj = arrayOf(
            MediaStore.MediaColumns._ID,
            MediaStore.MediaColumns.DISPLAY_NAME,
            MediaStore.MediaColumns.SIZE,
            MediaStore.MediaColumns.DATE_ADDED,
            MediaStore.MediaColumns.MIME_TYPE,
        )
        runCatching {
            appContext.contentResolver.query(
                collection,
                proj,
                null,
                null,
                "${MediaStore.MediaColumns.DATE_ADDED} DESC"
            )?.use { c ->
                val idIdx = c.getColumnIndexOrThrow(MediaStore.MediaColumns._ID)
                val nameIdx = c.getColumnIndexOrThrow(MediaStore.MediaColumns.DISPLAY_NAME)
                val sizeIdx = c.getColumnIndexOrThrow(MediaStore.MediaColumns.SIZE)
                val dateIdx = c.getColumnIndexOrThrow(MediaStore.MediaColumns.DATE_ADDED)
                val mimeIdx = c.getColumnIndexOrThrow(MediaStore.MediaColumns.MIME_TYPE)
                while (c.moveToNext()) {
                    val id = c.getLong(idIdx)
                    val uri = ContentUris.withAppendedId(collection, id)
                    val date = c.getLong(dateIdx)
                    val thumb = if (excludeThumbnails) "" else loadThumbnailB64(uri, isVideo)
                    val obj = JSONObject().apply {
                        put("id", id.toString())
                        put("uri", uri.toString())
                        put("name", c.getString(nameIdx) ?: "media_$id")
                        put("size", c.getLong(sizeIdx))
                        put("date_added", date)
                        put("mime_type", c.getString(mimeIdx) ?: if (isVideo) "video/mp4" else "image/jpeg")
                        put("is_video", isVideo)
                        if (thumb.isNotEmpty()) put("thumbnail", thumb)
                    }
                    out.add(Triple(date, isVideo, obj))
                }
            }
        }
    }

    private fun loadThumbnailB64(uri: Uri, isVideo: Boolean): String {
        return try {
            val bmp: Bitmap = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                appContext.contentResolver.loadThumbnail(uri, Size(384, 384), null)
            } else {
                val id = ContentUris.parseId(uri)
                @Suppress("DEPRECATION")
                if (isVideo) {
                    MediaStore.Video.Thumbnails.getThumbnail(
                        appContext.contentResolver, id, MediaStore.Video.Thumbnails.MINI_KIND, null
                    )
                } else {
                    MediaStore.Images.Thumbnails.getThumbnail(
                        appContext.contentResolver, id, MediaStore.Images.Thumbnails.MINI_KIND, null
                    )
                }
            } ?: return ""
            val baos = ByteArrayOutputStream()
            bmp.compress(Bitmap.CompressFormat.JPEG, 75, baos)
            Base64.encodeToString(baos.toByteArray(), Base64.NO_WRAP)
        } catch (_: Exception) {
            ""
        }
    }

    private fun downloadGalleryItem(payload: JSONObject) {
        val uriStr = payload.optString("uri", "")
        if (uriStr.isBlank()) return
        scope.launch {
            try {
                val uri = Uri.parse(uriStr)
                val name = resolveFileName(uri) ?: "gallery_${System.currentTimeMillis()}"
                val tempFile = File(appContext.cacheDir, "send_${System.currentTimeMillis()}_$name")
                appContext.contentResolver.openInputStream(uri)?.use { input ->
                    tempFile.outputStream().use { out -> input.copyTo(out) }
                } ?: return@launch
                RustBridge.sendFile(tempFile.absolutePath, name, isGallery = true)
            } catch (e: Exception) {
                Log.e(TAG, "downloadGalleryItem failed: ${e.message}")
            }
        }
    }

    private fun deleteGalleryItem(payload: JSONObject) {
        val uriStr = payload.optString("uri", "")
        if (uriStr.isBlank()) return
        scope.launch {
            try {
                val rows = appContext.contentResolver.delete(Uri.parse(uriStr), null, null)
                if (rows > 0) {
                    RustBridge.sendMessage("delete_gallery_response", JSONObject().apply {
                        put("uri", uriStr)
                        put("success", true)
                    })
                } else {
                    RustBridge.sendMessage("delete_gallery_response", JSONObject().apply {
                        put("uri", uriStr)
                        put("success", false)
                        put("error", "not_found")
                    })
                }
            } catch (e: SecurityException) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && e is RecoverableSecurityException) {
                    appContext.startActivity(
                        Intent(appContext, DeleteConsentActivity::class.java).apply {
                            putExtra(DeleteConsentActivity.EXTRA_URI, uriStr)
                            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        }
                    )
                } else {
                    RustBridge.sendMessage("delete_gallery_response", JSONObject().apply {
                        put("uri", uriStr)
                        put("success", false)
                        put("error", e.message ?: "security_exception")
                    })
                }
            } catch (e: Exception) {
                RustBridge.sendMessage("delete_gallery_response", JSONObject().apply {
                    put("uri", uriStr)
                    put("success", false)
                    put("error", e.message ?: "delete_failed")
                })
            }
        }
    }

    fun resolveFileName(uri: Uri): String? {
        appContext.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) return c.getString(0)
        }
        return uri.lastPathSegment
    }

    private fun isImageName(name: String): Boolean {
        val lower = name.lowercase()
        return lower.endsWith(".jpg") || lower.endsWith(".jpeg") ||
            lower.endsWith(".png") || lower.endsWith(".webp") || lower.endsWith(".gif")
    }
}
