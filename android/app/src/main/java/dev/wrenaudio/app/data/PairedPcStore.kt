package dev.wrenaudio.app.data

import android.content.Context
import android.os.Build
import android.security.KeyStoreException
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.util.Base64
import dev.wrenaudio.app.protocol.IdentityKeypair
import org.json.JSONArray
import org.json.JSONObject
import java.security.KeyStore
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException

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

class PairedPcStore(context: Context) {
    private val crypto = KeystoreCrypto(IDENTITY_KEY_ALIAS)
    private val prefs = context.getSharedPreferences("wrenaudio.paired", Context.MODE_PRIVATE)

    fun identity(): IdentityKeypair = synchronized(lock) {
        val saved = prefs.getString("identity", null)
        if (saved != null) {
            try {
                val seed = crypto.decrypt(Base64.decode(saved, Base64.NO_WRAP))
                try { return@synchronized IdentityKeypair.fromBytes(seed) }
                finally { seed.fill(0) }
            } catch (e: Exception) {
                if (!isPermanentIdentityFailure(e)) throw e
                KeyStore.getInstance("AndroidKeyStore").apply {
                    load(null)
                    deleteEntry(IDENTITY_KEY_ALIAS)
                }
            }
        }
        val identity = IdentityKeypair.generate()
        val seed = identity.toBytes()
        try {
            val encoded = Base64.encodeToString(crypto.encrypt(seed), Base64.NO_WRAP)
            val edit = prefs.edit().putString("identity", encoded)
            if (saved != null) edit.remove("pcs")
            check(edit.commit()) { "Could not persist identity" }
            identity
        } finally {
            seed.fill(0)
        }
    }

    private fun isPermanentIdentityFailure(error: Exception): Boolean {
        val causes = generateSequence<Throwable>(error) { it.cause }.take(16).toList()
        if (causes.any {
            it is KeyPermanentlyInvalidatedException || it is AEADBadTagException ||
                (it is IllegalStateException && it.message == "Identity encryption key is missing")
        }) return true
        if (Build.VERSION.SDK_INT >= 33) {
            val failure = causes.filterIsInstance<KeyStoreException>().firstOrNull()
            if (failure != null) {
                return failure.numericErrorCode == KeyStoreException.ERROR_KEY_CORRUPTED ||
                    failure.numericErrorCode == KeyStoreException.ERROR_KEY_DOES_NOT_EXIST
            }
        }
        return causes.any { it is UnrecoverableKeyException && it.cause == null }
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

    fun reorder(ids: List<String>) = synchronized(lock) {
        val items = list()
        val byId = items.associateBy { it.id }
        val ordered = ids.distinct().mapNotNull { byId[it] } + items.filterNot { it.id in ids }
        save(ordered.mapIndexed { index, pc -> pc.copy(priority = ordered.size - index) })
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

    private companion object {
        const val IDENTITY_KEY_ALIAS = "wrenaudio.identity.v1"
        val lock = Any()
    }
}
