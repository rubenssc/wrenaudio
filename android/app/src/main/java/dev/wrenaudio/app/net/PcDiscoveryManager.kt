package dev.wrenaudio.app.net

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume

class PcDiscoveryManager(context: Context) {
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val main = Handler(Looper.getMainLooper())

    data class Endpoint(val name: String, val host: String, val port: Int, val attributes: Map<String, ByteArray>)

    @Suppress("DEPRECATION")
    suspend fun discover(matches: (Endpoint) -> Boolean = { true }): Endpoint? =
        suspendCancellableCoroutine { result ->
            val scan = object : NsdManager.DiscoveryListener {
                private val pending = ArrayDeque<NsdServiceInfo>()
                private var resolving = false
                private var started = false
                private var finished = false
                private val timeout = Runnable { finish(null) }

                fun start() {
                    if (!result.isActive) return
                    try {
                        nsd.discoverServices("_wrenaudio._tcp.", NsdManager.PROTOCOL_DNS_SD, this)
                        started = true
                        main.postDelayed(timeout, 5_000)
                    } catch (_: RuntimeException) {
                        finish(null)
                    }
                }

                fun finish(endpoint: Endpoint?) {
                    if (finished) return
                    finished = true
                    pending.clear()
                    main.removeCallbacks(timeout)
                    if (started) runCatching { nsd.stopServiceDiscovery(this) }
                    if (result.isActive) result.resume(endpoint)
                }

                private fun resolveNext() {
                    if (finished || resolving) return
                    val service = pending.removeFirstOrNull() ?: return
                    resolving = true
                    try {
                        nsd.resolveService(service, object : NsdManager.ResolveListener {
                            override fun onResolveFailed(info: NsdServiceInfo, error: Int) {
                                main.post {
                                    resolving = false
                                    resolveNext()
                                }
                            }

                            override fun onServiceResolved(info: NsdServiceInfo) {
                                main.post {
                                    resolving = false
                                    if (!finished) {
                                        val endpoint = info.host?.hostAddress?.let {
                                            Endpoint(info.serviceName, it, info.port, info.attributes)
                                        }
                                        if (endpoint != null && matches(endpoint)) finish(endpoint)
                                        else resolveNext()
                                    }
                                }
                            }
                        })
                    } catch (_: RuntimeException) {
                        resolving = false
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
                    main.post { pending.removeAll { it.serviceName == info.serviceName } }
                }

                override fun onDiscoveryStarted(type: String) = Unit
                override fun onStartDiscoveryFailed(type: String, error: Int) { main.post { finish(null) } }
                override fun onDiscoveryStopped(type: String) { main.post { finish(null) } }
                override fun onStopDiscoveryFailed(type: String, error: Int) = Unit
            }
            result.invokeOnCancellation { main.post { scan.finish(null) } }
            main.post { scan.start() }
        }
}
