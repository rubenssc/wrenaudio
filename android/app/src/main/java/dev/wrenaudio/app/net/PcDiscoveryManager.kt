package dev.wrenaudio.app.net

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.suspendCancellableCoroutine
import java.net.Inet4Address
import kotlin.coroutines.resume

class PcDiscoveryManager(context: Context) {
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val main = Handler(Looper.getMainLooper())

    data class DiscoveredPc(val name: String, val host: String, val port: Int, val id: String? = null)

    @Suppress("DEPRECATION")
    suspend fun discover(): List<DiscoveredPc> =
        suspendCancellableCoroutine { result ->
            val scan = object : NsdManager.DiscoveryListener {
                private val pending = ArrayDeque<NsdServiceInfo>()
                private val endpoints = linkedMapOf<NsdServiceInfo, DiscoveredPc>()
                private var resolving = false
                private var started = false
                private var finished = false
                private val timeout = Runnable { finish() }
                private var resolver: NsdManager.ResolveListener? = null

                fun start() {
                    if (!result.isActive) return
                    try {
                        nsd.discoverServices("_wrenaudio._tcp.", NsdManager.PROTOCOL_DNS_SD, this)
                        started = true
                        main.postDelayed(timeout, 5_000)
                    } catch (_: RuntimeException) {
                        finish()
                    }
                }

                fun finish() {
                    if (finished) return
                    finished = true
                    pending.clear()
                    main.removeCallbacks(timeout)
                    if (Build.VERSION.SDK_INT >= 34) {
                        resolver?.let { runCatching { nsd.stopServiceResolution(it) } }
                    }
                    if (started) runCatching { nsd.stopServiceDiscovery(this) }
                    if (result.isActive) result.resume(endpoints.values.distinct())
                }

                private fun resolveNext() {
                    if (finished || resolving) return
                    val service = pending.removeFirstOrNull() ?: return
                    resolving = true
                    try {
                        val listener = object : NsdManager.ResolveListener {
                            override fun onResolveFailed(info: NsdServiceInfo, error: Int) {
                                main.post {
                                    resolving = false
                                    resolver = null
                                    resolveNext()
                                }
                            }

                            override fun onServiceResolved(info: NsdServiceInfo) {
                                main.post {
                                    resolving = false
                                    resolver = null
                                    if (!finished) {
                                        val addresses = if (Build.VERSION.SDK_INT >= 34) {
                                            info.hostAddresses
                                        } else listOfNotNull(info.host)
                                        val preferred = addresses.firstOrNull { it is Inet4Address && !it.isLinkLocalAddress }
                                            ?: addresses.firstOrNull { !it.isLinkLocalAddress }
                                            ?: addresses.firstOrNull { it is Inet4Address }
                                            ?: addresses.firstOrNull()
                                        preferred?.hostAddress?.let { host ->
                                            val name = info.attributes["name"]?.decodeToString()?.takeIf(String::isNotBlank)
                                            val id = info.attributes["id"]?.decodeToString()?.trim()?.takeIf(String::isNotEmpty)
                                            endpoints[service] = DiscoveredPc(name ?: info.serviceName, host, info.port, id)
                                        }
                                        resolveNext()
                                    }
                                }
                            }
                        }
                        nsd.resolveService(service, listener)
                        resolver = listener
                    } catch (_: RuntimeException) {
                        resolving = false
                        resolver = null
                        main.post { resolveNext() }
                    }
                }

                override fun onServiceFound(info: NsdServiceInfo) {
                    main.post {
                        if (!finished) {
                            pending.addLast(info)
                            resolveNext()
                        }
                    }
                }

                override fun onServiceLost(info: NsdServiceInfo) {
                    main.post {
                        pending.removeAll { it.serviceName == info.serviceName }
                        endpoints.keys.removeAll { it.serviceName == info.serviceName }
                    }
                }

                override fun onDiscoveryStarted(type: String) = Unit
                override fun onStartDiscoveryFailed(type: String, error: Int) { main.post { finish() } }
                override fun onDiscoveryStopped(type: String) { main.post { finish() } }
                override fun onStopDiscoveryFailed(type: String, error: Int) = Unit
            }
            result.invokeOnCancellation { main.post { scan.finish() } }
            main.post { scan.start() }
        }
}
