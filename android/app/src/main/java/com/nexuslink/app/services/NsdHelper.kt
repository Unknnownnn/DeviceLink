package com.nexuslink.app.services

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.util.Log
import com.nexuslink.app.rust.RustBridge
import java.nio.charset.StandardCharsets

object NsdHelper {
    private const val TAG = "NsdHelper"
    private const val SERVICE_TYPE = "_devicelink._tcp"

    private var nsdManager: NsdManager? = null
    private var discoveryListener: NsdManager.DiscoveryListener? = null
    private var multicastLock: WifiManager.MulticastLock? = null

    fun start(context: Context) {
        if (discoveryListener != null) return
        val appCtx = context.applicationContext
        val mgr = appCtx.getSystemService(Context.NSD_SERVICE) as? NsdManager ?: return
        nsdManager = mgr

        try {
            val wifi = appCtx.getSystemService(Context.WIFI_SERVICE) as? WifiManager
            multicastLock = wifi?.createMulticastLock("DeviceLinkNsd")?.apply {
                setReferenceCounted(true)
                acquire()
            }
        } catch (e: Exception) {
            Log.w(TAG, "MulticastLock acquire failed: ${e.message}")
        }

        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(regType: String) {
                Log.i(TAG, "NSD discovery started")
            }

            override fun onServiceFound(service: NsdServiceInfo) {
                if (!service.serviceType.contains("_devicelink")) return
                mgr.resolveService(service, object : NsdManager.ResolveListener {
                    override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) {
                        Log.w(TAG, "Resolve failed (${info.serviceName}): $errorCode")
                    }

                    override fun onServiceResolved(info: NsdServiceInfo) {
                        val host = info.host?.hostAddress ?: return
                        val port = info.port
                        val fpBytes = info.attributes["fp"]
                        val fp = fpBytes?.toString(StandardCharsets.UTF_8) ?: ""
                        val hostAttr = info.attributes["host"]?.toString(StandardCharsets.UTF_8)
                        val displayName = hostAttr?.takeIf { it.isNotBlank() }
                            ?: info.serviceName.removePrefix("DeviceLink_")
                        RustBridge.onNsdFound(displayName, host, port, fp)
                    }
                })
            }

            override fun onServiceLost(service: NsdServiceInfo) {
                val name = service.serviceName.removePrefix("DeviceLink_")
                RustBridge.onNsdLost(name)
            }

            override fun onDiscoveryStopped(serviceType: String) {
                Log.i(TAG, "NSD discovery stopped")
            }

            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                Log.e(TAG, "NSD start failed: $errorCode")
                stop()
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                Log.e(TAG, "NSD stop failed: $errorCode")
            }
        }
        discoveryListener = listener
        try {
            mgr.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
        } catch (e: Exception) {
            Log.e(TAG, "discoverServices failed: ${e.message}")
            discoveryListener = null
        }
    }

    fun restart(context: Context) {
        stop()
        start(context)
    }

    fun stop() {
        discoveryListener?.let { listener ->
            try {
                nsdManager?.stopServiceDiscovery(listener)
            } catch (_: Exception) {
            }
        }
        discoveryListener = null
        try {
            if (multicastLock?.isHeld == true) multicastLock?.release()
        } catch (_: Exception) {
        }
        multicastLock = null
    }
}
