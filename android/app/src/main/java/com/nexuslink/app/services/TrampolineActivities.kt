package com.nexuslink.app.services

import android.app.Activity
import android.app.NotificationManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import android.util.Base64
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.FileProvider
import com.nexuslink.app.rust.RustBridge
import org.json.JSONObject
import java.io.File

class PasteActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        handleIntent()
    }

    private fun handleIntent() {
        val text = intent.getStringExtra("CLIPBOARD_TEXT")
        val imageB64 = intent.getStringExtra("CLIPBOARD_IMAGE_B64")
        val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

        try {
            when {
                !text.isNullOrEmpty() -> {
                    clipboard.setPrimaryClip(ClipData.newPlainText("PC Clipboard", text))
                    nm.cancel(2)
                    Toast.makeText(this, "Pasted text from PC", Toast.LENGTH_SHORT).show()
                }
                !imageB64.isNullOrEmpty() -> {
                    val bytes = Base64.decode(imageB64, Base64.DEFAULT)
                    val dir = File(cacheDir, "clipboard_images").apply { mkdirs() }
                    val imgFile = File(dir, "clip_${System.currentTimeMillis()}.png")
                    imgFile.writeBytes(bytes)
                    val uri = FileProvider.getUriForFile(
                        this,
                        "$packageName.fileprovider",
                        imgFile
                    )
                    clipboard.setPrimaryClip(ClipData.newUri(contentResolver, "PC Image", uri))
                    nm.cancel(3)
                    Toast.makeText(this, "Pasted image from PC", Toast.LENGTH_SHORT).show()
                }
            }
        } catch (e: Exception) {
            Toast.makeText(this, "Clipboard paste failed: ${e.message}", Toast.LENGTH_SHORT).show()
        }
        finish()
    }
}

class PushActivity : Activity() {
    private var handled = false

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus || handled) return
        handled = true
        val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val text = clipboard.primaryClip?.getItemAt(0)?.coerceToText(this)?.toString().orEmpty()
        if (text.isNotEmpty()) {
            RustBridge.pushClipboard(text)
            Toast.makeText(this, "Pushed clipboard to PC", Toast.LENGTH_SHORT).show()
        } else {
            Toast.makeText(this, "Clipboard is empty", Toast.LENGTH_SHORT).show()
        }
        finish()
    }
}

class LaunchAppActivity : Activity() {
    companion object {
        const val EXTRA_PACKAGE = "extra_package"
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val pkg = intent.getStringExtra(EXTRA_PACKAGE).orEmpty()
        if (pkg.isNotBlank()) {
            val launch = packageManager.getLaunchIntentForPackage(pkg)?.apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED)
            }
            if (launch != null) {
                startActivity(launch)
            } else {
                Toast.makeText(this, "App not found: $pkg", Toast.LENGTH_SHORT).show()
            }
        }
        finish()
    }
}

class DeleteConsentActivity : ComponentActivity() {
    companion object {
        const val EXTRA_URI = "extra_uri"
    }

    private var targetUriStr: String = ""

    private val deleteLauncher = registerForActivityResult(
        ActivityResultContracts.StartIntentSenderForResult()
    ) { result ->
        if (result.resultCode == RESULT_OK) {
            RustBridge.sendMessage("delete_gallery_response", JSONObject().apply {
                put("uri", targetUriStr)
                put("success", true)
            })
        } else {
            RustBridge.sendMessage("delete_gallery_response", JSONObject().apply {
                put("uri", targetUriStr)
                put("success", false)
                put("error", "user_cancelled")
            })
        }
        finish()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        targetUriStr = intent.getStringExtra(EXTRA_URI).orEmpty()
        if (targetUriStr.isBlank() || Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            finish()
            return
        }
        try {
            val pi = MediaStore.createDeleteRequest(contentResolver, listOf(Uri.parse(targetUriStr)))
            deleteLauncher.launch(IntentSenderRequest.Builder(pi.intentSender).build())
        } catch (e: Exception) {
            RustBridge.sendMessage("delete_gallery_response", JSONObject().apply {
                put("uri", targetUriStr)
                put("success", false)
                put("error", e.message ?: "delete_failed")
            })
            finish()
        }
    }
}
