package com.nexuslink.app

import android.app.Application
import android.os.Build
import com.nexuslink.app.rust.RustBridge
import com.nexuslink.app.services.AndroidPlatformHandler
import com.nexuslink.app.services.NsdHelper

class NexusLinkApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        AndroidPlatformHandler.init(this)
        val deviceName = "${Build.MANUFACTURER} ${Build.MODEL}".trim()
        RustBridge.init(filesDir.absolutePath, deviceName)
        NsdHelper.start(this)
    }
}
