package com.nexuslink.app.ui.screens

import android.app.AppOpsManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Process
import android.provider.Settings

/**
 * Checks if the MIUI custom permission "Display pop-up windows while running in the background" is granted.
 * Operation code 10021 = OP_BACKGROUND_START_ACTIVITY.
 */
fun isMiuiBackgroundStartActivityAllowed(context: Context): Boolean {
    return try {
        val mgr = context.getSystemService(Context.APP_OPS_SERVICE) as AppOpsManager
        val m = AppOpsManager::class.java.getMethod(
            "checkOpNoThrow",
            Int::class.javaPrimitiveType,
            Int::class.javaPrimitiveType,
            String::class.java,
        )
        val result = m.invoke(
            mgr,
            10021,
            Process.myUid(),
            context.packageName,
        ) as Int
        result == AppOpsManager.MODE_ALLOWED
    } catch (_: Exception) {
        true
    }
}

/**
 * Detects MIUI / HyperOS devices either by manufacturer/brand or MIUI permission editor availability.
 */
fun checkIsMiuiDevice(context: Context): Boolean {
    val isXiaomiBrand = Build.MANUFACTURER.equals("Xiaomi", ignoreCase = true) ||
        Build.BRAND.equals("Xiaomi", ignoreCase = true) ||
        Build.BRAND.equals("Redmi", ignoreCase = true) ||
        Build.BRAND.equals("POCO", ignoreCase = true)
    if (isXiaomiBrand) return true
    return try {
        val intent = Intent("miui.intent.action.APP_PERM_EDITOR").apply {
            setClassName("com.miui.securitycenter", "com.miui.permcenter.permissions.PermissionsEditorActivity")
            putExtra("extra_pkgname", context.packageName)
        }
        context.packageManager.queryIntentActivities(intent, 0).isNotEmpty()
    } catch (_: Exception) {
        false
    }
}

/**
 * Launches MIUI's App Permission Editor (or falls back to standard App Details settings).
 */
fun openMiuiPermissionSettings(context: Context) {
    try {
        val intent = Intent("miui.intent.action.APP_PERM_EDITOR").apply {
            setClassName("com.miui.securitycenter", "com.miui.permcenter.permissions.PermissionsEditorActivity")
            putExtra("extra_pkgname", context.packageName)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(intent)
    } catch (_: Exception) {
        runCatching {
            context.startActivity(
                Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
                    data = android.net.Uri.fromParts("package", context.packageName, null)
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
            )
        }
    }
}
