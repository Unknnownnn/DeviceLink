package com.nexuslink.app.updater

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.util.Log
import androidx.core.content.FileProvider
import com.nexuslink.app.BuildConfig
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL

class GitHubUpdater(
    private val context: Context,
    private val githubOwner: String = "Unknnownnn",
    private val githubRepo: String = "DeviceLink",
    private val apkFileName: String = "app-release.apk",
) {
    private val _state = MutableStateFlow<UpdaterState>(UpdaterState.Idle)
    val state: StateFlow<UpdaterState> = _state.asStateFlow()

    init {
        runCatching {
            val file = File(context.cacheDir, "update.apk")
            if (file.exists()) file.delete()
        }
    }

    fun resetState() {
        _state.value = UpdaterState.Idle
    }

    suspend fun checkForUpdates() {
        _state.value = UpdaterState.Checking
        val apiUrl = "https://api.github.com/repos/$githubOwner/$githubRepo/releases/latest"

        withContext(Dispatchers.IO) {
            try {
                val conn = (URL(apiUrl).openConnection() as HttpURLConnection).apply {
                    connectTimeout = 8000
                    readTimeout = 8000
                    setRequestProperty("Accept", "application/vnd.github.v3+json")
                    setRequestProperty("User-Agent", "DeviceLink-Android/${BuildConfig.VERSION_NAME}")
                }
                val code = conn.responseCode
                if (code !in 200..299) {
                    _state.value = UpdaterState.Error("Server returned code $code")
                    return@withContext
                }
                val body = conn.inputStream.bufferedReader().use { it.readText() }
                conn.disconnect()

                val json = JSONObject(body)
                val tagName = json.optString("tag_name", "")
                if (tagName.isBlank()) {
                    _state.value = UpdaterState.UpToDate
                    return@withContext
                }

                if (!isNewerVersion(BuildConfig.VERSION_NAME, tagName)) {
                    _state.value = UpdaterState.UpToDate
                    return@withContext
                }

                val assets = json.optJSONArray("assets")
                var apkUrl: String? = null
                if (assets != null) {
                    for (i in 0 until assets.length()) {
                        val asset = assets.optJSONObject(i) ?: continue
                        val name = asset.optString("name", "")
                        if (name.equals(apkFileName, ignoreCase = true)) {
                            apkUrl = asset.optString("browser_download_url", "")
                            break
                        } else if (name.endsWith(".apk", ignoreCase = true)) {
                            apkUrl = asset.optString("browser_download_url", "")
                        }
                    }
                }

                if (!apkUrl.isNullOrBlank()) {
                    _state.value = UpdaterState.UpdateAvailable(tagName, apkUrl)
                } else {
                    _state.value = UpdaterState.Error("No APK found in latest release.")
                }
            } catch (e: Exception) {
                Log.w("GitHubUpdater", "Update check failed: ${e.message}")
                _state.value = UpdaterState.Error(e.message ?: "Failed to check for updates.")
            }
        }
    }

    suspend fun downloadAndInstall(downloadUrl: String) {
        _state.value = UpdaterState.Downloading(0f)
        val file = File(context.cacheDir, "update.apk")
        if (file.exists()) file.delete()

        val success = withContext(Dispatchers.IO) {
            try {
                val conn = (URL(downloadUrl).openConnection() as HttpURLConnection).apply {
                    instanceFollowRedirects = true
                    connectTimeout = 15000
                    readTimeout = 30000
                    setRequestProperty("User-Agent", "DeviceLink-Android/${BuildConfig.VERSION_NAME}")
                }
                val code = conn.responseCode
                if (code !in 200..299) {
                    _state.value = UpdaterState.Error("Download failed: HTTP $code")
                    return@withContext false
                }
                val totalBytes = conn.contentLengthLong
                conn.inputStream.use { input ->
                    FileOutputStream(file).use { output ->
                        val buffer = ByteArray(8192)
                        var bytesRead: Int
                        var totalRead = 0L
                        while (input.read(buffer).also { bytesRead = it } != -1) {
                            output.write(buffer, 0, bytesRead)
                            totalRead += bytesRead
                            if (totalBytes > 0) {
                                _state.value = UpdaterState.Downloading(
                                    (totalRead.toFloat() / totalBytes.toFloat()).coerceIn(0f, 1f)
                                )
                            }
                        }
                    }
                }
                conn.disconnect()
                true
            } catch (e: Exception) {
                _state.value = UpdaterState.Error(e.message ?: "Download failed.")
                false
            }
        }

        if (success) {
            _state.value = UpdaterState.ReadyToInstall
            installApk(file)
        }
    }

    fun installApk(file: File) {
        if (!file.exists()) {
            _state.value = UpdaterState.Error("Installer file not found.")
            return
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
            !context.packageManager.canRequestPackageInstalls()
        ) {
            val intent = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES).apply {
                data = Uri.parse("package:${context.packageName}")
                flags = Intent.FLAG_ACTIVITY_NEW_TASK
            }
            context.startActivity(intent)
            return
        }
        try {
            val apkUri = FileProvider.getUriForFile(
                context,
                "${context.packageName}.fileprovider",
                file,
            )
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(apkUri, "application/vnd.android.package-archive")
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION
            }
            context.startActivity(intent)
        } catch (e: Exception) {
            _state.value = UpdaterState.Error("Failed to trigger install: ${e.message}")
        }
    }

    private fun isNewerVersion(current: String, latest: String): Boolean {
        val cleanCurrent = current.trim().trimStart('v', 'V').split("-", "+")[0].split(".")
        val cleanLatest = latest.trim().trimStart('v', 'V').split("-", "+")[0].split(".")
        val maxLen = maxOf(cleanCurrent.size, cleanLatest.size)
        for (i in 0 until maxLen) {
            val currVal = cleanCurrent.getOrNull(i)?.toIntOrNull() ?: 0
            val latVal = cleanLatest.getOrNull(i)?.toIntOrNull() ?: 0
            if (latVal > currVal) return true
            if (currVal > latVal) return false
        }
        return false
    }
}
