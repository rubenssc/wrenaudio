package dev.wrenaudio.app.data

import android.content.Context
import android.util.Base64
import dev.wrenaudio.app.protocol.IdentityKeypair
import org.json.JSONArray
import org.json.JSONObject

data class PairedPc(
    val id: String,
    val name: String,
    val publicKeyB64: String,
    val lastIp: String,
    val manualHost: String? = null,
    val port: Int,
    val udpPort: Int = 0,
    val priority: Int = 0,
) {
    fun publicKey(): ByteArray = Base64.decode(publicKeyB64, Base64.NO_WRAP)
}

class PairedPcStore(context: Context, private val crypto: KeystoreCrypto = KeystoreCrypto()) {
    private val prefs = context.getSharedPreferences("wrenaudio.paired", Context.MODE_PRIVATE)

    fun identity(): IdentityKeypair = synchronized(lock) {
        val saved = prefs.getString("identity", null)
        if (saved != null) {
            val seed = crypto.decrypt(Base64.decode(saved, Base64.NO_WRAP))
            try { return@synchronized IdentityKeypair.fromBytes(seed.copyOf()) }
            finally { seed.fill(0) }
        }
        val identity = IdentityKeypair.generate()
        val seed = identity.toBytes().copyOf()
        try {
            val encoded = Base64.encodeToString(crypto.encrypt(seed), Base64.NO_WRAP)
            check(prefs.edit().putString("identity", encoded).commit()) { "Could not persist identity" }
            identity
        } finally {
            seed.fill(0)
        }
    }

    fun list(): List<PairedPc> = synchronized(lock) {
        val data = JSONArray(prefs.getString("pcs", "[]") ?: "[]")
        List(data.length()) { index ->
            val item = data.getJSONObject(index)
            PairedPc(item.getString("id"), item.getString("name"), item.getString("publicKeyB64"),
                item.getString("lastIp"), item.optString("manualHost").takeIf(String::isNotBlank),
                item.getInt("port"), item.optInt("udpPort"), item.optInt("priority"))
        }.sortedByDescending { it.priority }
    }

    fun upsert(pc: PairedPc) = synchronized(lock) {
        save(list().filterNot { it.id == pc.id } + pc)
    }

    fun recordEndpoint(id: String, ip: String, port: Int, udpPort: Int) = synchronized(lock) {
        val items = list()
        val old = items.firstOrNull { it.id == id } ?: return@synchronized
        val next = old.copy(lastIp = ip, port = port, udpPort = udpPort)
        if (next != old) save(items.map { if (it.id == id) next else it })
    }

    fun remove(id: String) = synchronized(lock) {
        save(list().filterNot { it.id == id })
    }

    private fun save(items: List<PairedPc>) {
        val data = JSONArray()
        for (item in items) {
            data.put(JSONObject()
                .put("id", item.id).put("name", item.name).put("publicKeyB64", item.publicKeyB64)
                .put("lastIp", item.lastIp).put("manualHost", item.manualHost ?: "")
                .put("port", item.port).put("udpPort", item.udpPort).put("priority", item.priority))
        }
        check(prefs.edit().putString("pcs", data.toString()).commit()) { "Could not persist paired PCs" }
    }

    private companion object { val lock = Any() }
}
