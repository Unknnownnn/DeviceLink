package com.nexuslink.app.rust

import android.os.Build
import android.util.Log
import com.nexuslink.app.services.AndroidPlatformHandler
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject

enum class TransportKind {
    NONE, LAN, UDP, CLOUD;

    companion object {
        fun fromJson(value: String?): TransportKind = when (value?.lowercase()) {
            "lan" -> LAN
            "udp" -> UDP
            "cloud" -> CLOUD
            else -> NONE
        }
    }
}

sealed interface ConnectionState {
    data object Disconnected : ConnectionState
    data class Connecting(val stage: String) : ConnectionState
    data object Handshaking : ConnectionState
    data class Connected(
        val pcName: String,
        val fingerprint: String,
        val transport: TransportKind,
    ) : ConnectionState
    data class Error(val message: String) : ConnectionState
}

data class DiscoveredPc(
    val name: String,
    val host: String,
    val port: Int,
    val fingerprint: String,
    val isSaved: Boolean,
    val isLanReachable: Boolean,
    val isCloudOnline: Boolean,
    val lastSeenMs: Long = 0L,
)

data class DeckShortcut(
    val id: String,
    val label: String,
    val type: String,
    val icon: String = "",
)

data class DesktopApp(
    val label: String,
    val packageName: String,
    val icon: String = "",
) {
    fun toJson(): JSONObject = JSONObject().apply {
        put("label", label)
        put("package", packageName)
        put("icon", icon)
    }
}

data class ChatEntry(
    val prompt: String,
    val response: String,
    val timestampMs: Long,
)

data class ConsentRequest(
    val consentId: String,
    val target: String,
    val arguments: String,
    val appDesc: String,
)

data class AndroidSettings(
    val autoConnect: Boolean = false,
    val preferredPcFingerprint: String? = null,
    val batterySaverEnabled: Boolean = false,
    val bgLaunchEnabled: Boolean = true,
    val notifSyncEnabled: Boolean = true,
    val phoneSyncEnabled: Boolean = true,
    val clipImageSyncEnabled: Boolean = true,
    val desktopDeckApps: List<DesktopApp> = emptyList(),
    val chatHistory: List<ChatEntry> = emptyList(),
) {
    fun toJsonString(): String = JSONObject().apply {
        put("auto_connect", autoConnect)
        if (preferredPcFingerprint != null) {
            put("preferred_pc_fingerprint", preferredPcFingerprint)
        } else {
            put("preferred_pc_fingerprint", JSONObject.NULL)
        }
        put("battery_saver_enabled", batterySaverEnabled)
        put("bg_launch_enabled", bgLaunchEnabled)
        put("notif_sync_enabled", notifSyncEnabled)
        put("phone_sync_enabled", phoneSyncEnabled)
        put("clip_image_sync_enabled", clipImageSyncEnabled)
        put("desktop_deck_apps", JSONArray().apply {
            desktopDeckApps.forEach { put(it.toJson()) }
        })
        put("chat_history", JSONArray().apply {
            chatHistory.forEach { entry ->
                put(JSONObject().apply {
                    put("prompt", entry.prompt)
                    put("response", entry.response)
                    put("timestamp_ms", entry.timestampMs)
                })
            }
        })
    }.toString()
}

data class UiSnapshot(
    val connection: ConnectionState = ConnectionState.Disconnected,
    val discoveredPcs: List<DiscoveredPc> = emptyList(),
    val deckShortcuts: List<DeckShortcut> = emptyList(),
    val logs: List<String> = emptyList(),
    val logsSubscribed: Boolean = false,
    val nlpBusy: Boolean = false,
    val lastNlpResult: String? = null,
    val pendingConsent: ConsentRequest? = null,
    val settings: AndroidSettings = AndroidSettings(),
    val deviceFingerprint: String = "",
)

object RustBridge {
    private const val TAG = "RustBridge"

    init {
        System.loadLibrary("devicelink_android")
    }

    @Volatile
    private var initialized = false

    private val _snapshot = MutableStateFlow(UiSnapshot())
    val snapshot: StateFlow<UiSnapshot> = _snapshot.asStateFlow()

    fun init(filesDir: String, deviceName: String = Build.MODEL ?: "Android") {
        if (initialized) return
        synchronized(this) {
            if (initialized) return
            nativeInit(filesDir, deviceName)
            initialized = true
            val initial = nativeGetSnapshot()
            if (initial.isNotBlank() && initial != "{}") {
                onStateChanged(initial)
            }
        }
    }

    fun connect(host: String, port: Int, fingerprint: String) =
        nativeConnect(host, port, fingerprint)

    fun disconnect() = nativeDisconnect()

    fun refreshDiscovery() = nativeRefreshDiscovery()

    fun rememberPairing(qrJson: String): Result<DiscoveredPc> = try {
        val raw = nativeRememberPairing(qrJson)
        val obj = JSONObject(raw)
        if (obj.optBoolean("ok", false)) {
            val pcObj = obj.optJSONObject("pc")
            val pc = DiscoveredPc(
                name = pcObj?.optString("name", "PC") ?: "PC",
                host = pcObj?.optString("host", "") ?: "",
                port = pcObj?.optInt("port", 47200) ?: 47200,
                fingerprint = pcObj?.optString("fingerprint", "") ?: "",
                isSaved = true,
                isLanReachable = true,
                isCloudOnline = false,
                lastSeenMs = pcObj?.optLong("last_seen_ms", 0L) ?: 0L,
            )
            Result.success(pc)
        } else {
            Result.failure(IllegalArgumentException(obj.optString("error", "Pairing failed")))
        }
    } catch (e: Exception) {
        Result.failure(e)
    }

    fun sendMessage(msgType: String, payload: JSONObject = JSONObject()) =
        nativeSendMessage(msgType, payload.toString())

    fun sendFile(filePath: String, fileName: String, isGallery: Boolean = false) =
        nativeSendFile(filePath, fileName, isGallery)

    fun sendNlp(prompt: String) = nativeSendNlp(prompt)

    fun clearNlpResult() = nativeClearNlpResult()

    fun respondConsent(consentId: String, approved: Boolean) =
        nativeRespondConsent(consentId, approved)

    fun launchApp(appId: String) = nativeLaunchApp(appId)

    fun powerCommand(action: String) = nativePowerCommand(action)

    fun subscribeLogs(enable: Boolean) = nativeSubscribeLogs(enable)

    fun pushClipboard(text: String) = nativePushClipboard(text)

    fun updateSettings(settings: AndroidSettings) =
        nativeUpdateSettings(settings.toJsonString())

    fun deletePeer(fingerprint: String) = nativeDeletePeer(fingerprint)

    fun updateDesktopDeck(apps: List<DesktopApp>) {
        val arr = JSONArray().apply { apps.forEach { put(it.toJson()) } }
        nativeUpdateDesktopDeck(arr.toString())
    }

    fun onNsdFound(name: String, host: String, port: Int, fingerprint: String) =
        nativeOnNsdFound(name, host, port, fingerprint)

    fun onNsdLost(name: String) = nativeOnNsdLost(name)

    // ── JNI Callbacks invoked from Rust ─────────────────────────────────────

    @JvmStatic
    fun onStateChanged(json: String) {
        try {
            _snapshot.value = parseUiSnapshot(json)
        } catch (e: Exception) {
            Log.e(TAG, "Failed to parse UiSnapshot: ${e.message}")
        }
    }

    @JvmStatic
    fun onClipboardReceived(text: String, imageB64: String) {
        AndroidPlatformHandler.handleClipboardReceived(
            text = text.takeIf { it.isNotEmpty() },
            imageB64 = imageB64.takeIf { it.isNotEmpty() },
        )
    }

    @JvmStatic
    fun onFileReceived(fileName: String, tempPath: String, isGallery: Boolean) {
        AndroidPlatformHandler.handleFileReceived(fileName, tempPath, isGallery)
    }

    @JvmStatic
    fun onAndroidAction(payloadJson: String) {
        AndroidPlatformHandler.handleAndroidAction(payloadJson)
    }

    @JvmStatic
    fun onPcRequest(msgType: String, payloadJson: String) {
        AndroidPlatformHandler.handlePcRequest(msgType, payloadJson)
    }

    @JvmStatic
    fun onDesktopStatus(id: String, status: String, message: String) {
        RemoteDesktop.onStatus(id, status, message)
    }

    @JvmStatic
    fun onDesktopDisplays(json: String) {
        RemoteDesktop.onDisplays(json)
    }

    @JvmStatic
    fun onDesktopFrame(id: String, sequence: Long, jpeg: ByteArray?, display: Int) {
        RemoteDesktop.onFrame(id, sequence, jpeg, display)
    }

    // ── External Rust JNI symbols ───────────────────────────────────────────

    @JvmStatic external fun nativeInit(filesDir: String, deviceName: String)
    @JvmStatic external fun nativeGetSnapshot(): String
    @JvmStatic external fun nativeConnect(host: String, port: Int, fingerprint: String)
    @JvmStatic external fun nativeDisconnect()
    @JvmStatic external fun nativeRefreshDiscovery()
    @JvmStatic external fun nativeRememberPairing(qrJson: String): String
    @JvmStatic external fun nativeSendMessage(msgType: String, payloadJson: String)
    @JvmStatic external fun nativeSendFile(filePath: String, fileName: String, isGallery: Boolean)
    @JvmStatic external fun nativeSendNlp(prompt: String)
    @JvmStatic external fun nativeClearNlpResult()
    @JvmStatic external fun nativeRespondConsent(consentId: String, approved: Boolean)
    @JvmStatic external fun nativeLaunchApp(appId: String)
    @JvmStatic external fun nativePowerCommand(action: String)
    @JvmStatic external fun nativeSubscribeLogs(enable: Boolean)
    @JvmStatic external fun nativePushClipboard(text: String)
    @JvmStatic external fun nativeUpdateSettings(settingsJson: String)
    @JvmStatic external fun nativeDeletePeer(fingerprint: String)
    @JvmStatic external fun nativeUpdateDesktopDeck(appsJson: String)
    @JvmStatic external fun nativeOnNsdFound(name: String, host: String, port: Int, fingerprint: String)
    @JvmStatic external fun nativeOnNsdLost(name: String)

    // ── JSON Snapshot Parser ────────────────────────────────────────────────

    private fun parseUiSnapshot(json: String): UiSnapshot {
        val root = JSONObject(json)
        val connection = parseConnection(root.optJSONObject("connection"))

        val pcs = mutableListOf<DiscoveredPc>()
        root.optJSONArray("discovered_pcs")?.let { arr ->
            for (i in 0 until arr.length()) {
                val obj = arr.optJSONObject(i) ?: continue
                pcs.add(
                    DiscoveredPc(
                        name = obj.optString("name", "PC"),
                        host = obj.optString("host", ""),
                        port = obj.optInt("port", 8765),
                        fingerprint = obj.optString("fingerprint", ""),
                        isSaved = obj.optBoolean("is_saved", false),
                        isLanReachable = obj.optBoolean("is_lan_reachable", false),
                        isCloudOnline = obj.optBoolean("is_cloud_online", false),
                        lastSeenMs = obj.optLong("last_seen_ms", 0L),
                    )
                )
            }
        }

        val shortcuts = mutableListOf<DeckShortcut>()
        root.optJSONArray("deck_shortcuts")?.let { arr ->
            for (i in 0 until arr.length()) {
                val obj = arr.optJSONObject(i) ?: continue
                shortcuts.add(
                    DeckShortcut(
                        id = obj.optString("id", ""),
                        label = obj.optString("label", ""),
                        type = obj.optString("type", "app"),
                        icon = obj.optString("icon", ""),
                    )
                )
            }
        }

        val logs = mutableListOf<String>()
        root.optJSONArray("logs")?.let { arr ->
            for (i in 0 until arr.length()) {
                logs.add(arr.optString(i, ""))
            }
        }

        val consent = root.optJSONObject("pending_consent")?.let { obj ->
            ConsentRequest(
                consentId = obj.optString("consent_id", ""),
                target = obj.optString("target", ""),
                arguments = obj.optString("arguments", ""),
                appDesc = obj.optString("app_desc", ""),
            )
        }

        val lastNlp = if (root.isNull("last_nlp_result")) null else root.optString("last_nlp_result", "")
            .takeIf { it.isNotEmpty() }

        return UiSnapshot(
            connection = connection,
            discoveredPcs = pcs,
            deckShortcuts = shortcuts,
            logs = logs,
            logsSubscribed = root.optBoolean("logs_subscribed", false),
            nlpBusy = root.optBoolean("nlp_busy", false),
            lastNlpResult = lastNlp,
            pendingConsent = consent,
            settings = parseSettings(root.optJSONObject("settings")),
            deviceFingerprint = root.optString("device_fingerprint", ""),
        )
    }

    private fun parseConnection(obj: JSONObject?): ConnectionState {
        if (obj == null) return ConnectionState.Disconnected
        return when (obj.optString("state", "disconnected")) {
            "connecting" -> ConnectionState.Connecting(obj.optString("stage", "Connecting..."))
            "handshaking" -> ConnectionState.Handshaking
            "connected" -> ConnectionState.Connected(
                pcName = obj.optString("pc_name", "PC"),
                fingerprint = obj.optString("fingerprint", ""),
                transport = TransportKind.fromJson(obj.optString("transport")),
            )
            "error" -> ConnectionState.Error(obj.optString("message", "Connection failed"))
            else -> ConnectionState.Disconnected
        }
    }

    private fun parseSettings(obj: JSONObject?): AndroidSettings {
        if (obj == null) return AndroidSettings()
        val apps = mutableListOf<DesktopApp>()
        obj.optJSONArray("desktop_deck_apps")?.let { arr ->
            for (i in 0 until arr.length()) {
                val item = arr.optJSONObject(i) ?: continue
                apps.add(
                    DesktopApp(
                        label = item.optString("label", ""),
                        packageName = item.optString("package", ""),
                        icon = item.optString("icon", ""),
                    )
                )
            }
        }
        val history = mutableListOf<ChatEntry>()
        obj.optJSONArray("chat_history")?.let { arr ->
            for (i in 0 until arr.length()) {
                val item = arr.optJSONObject(i) ?: continue
                history.add(
                    ChatEntry(
                        prompt = item.optString("prompt", ""),
                        response = item.optString("response", ""),
                        timestampMs = item.optLong("timestamp_ms", 0L),
                    )
                )
            }
        }
        val preferred = if (obj.isNull("preferred_pc_fingerprint")) null
        else obj.optString("preferred_pc_fingerprint", "").takeIf { it.isNotEmpty() }

        return AndroidSettings(
            autoConnect = obj.optBoolean("auto_connect", false),
            preferredPcFingerprint = preferred,
            batterySaverEnabled = obj.optBoolean("battery_saver_enabled", false),
            bgLaunchEnabled = obj.optBoolean("bg_launch_enabled", true),
            notifSyncEnabled = obj.optBoolean("notif_sync_enabled", true),
            phoneSyncEnabled = obj.optBoolean("phone_sync_enabled", true),
            clipImageSyncEnabled = obj.optBoolean("clip_image_sync_enabled", true),
            desktopDeckApps = apps,
            chatHistory = history,
        )
    }
}
