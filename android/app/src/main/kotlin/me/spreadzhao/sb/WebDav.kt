package me.spreadzhao.sb

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import org.json.JSONArray
import java.io.IOException
import java.io.InputStream
import java.net.URI
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.net.ssl.HttpsURLConnection

/** Optional HTTPS GET client for a flat WebDAV directory. No configuration is
 * ever read from the notebook or exported to a query's environment. */
internal class WebDav(context: Context) {
    val available = context.checkSelfPermission(Manifest.permission.INTERNET) == PackageManager.PERMISSION_GRANTED
    private val prefs = context.getSharedPreferences("attachment-server", Context.MODE_PRIVATE)
    private val alias = "annex-webdav"
    private val cipher = "AES/GCM/NoPadding"

    fun configured(tree: Uri) = available && prefs.contains(tree.toString())

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .build())
        return generator.generateKey()
    }

    fun configure(tree: Uri, endpoint: String, user: String, password: String) {
        check(available)
        val uri = URI(endpoint.trim().trimEnd('/') + "/")
        require(uri.scheme.equals("https", true) && !uri.host.isNullOrBlank() && uri.userInfo == null &&
            uri.query == null && uri.fragment == null && ':' !in user)
        val data = JSONArray().put(uri.toASCIIString()).put(user).put(password).toString().encodeToByteArray()
        val aes = Cipher.getInstance(cipher)
        aes.init(Cipher.ENCRYPT_MODE, key())
        aes.updateAAD(tree.toString().encodeToByteArray())
        val sealed = aes.iv + aes.doFinal(data)
        prefs.edit { putString(tree.toString(), Base64.encodeToString(sealed, Base64.NO_WRAP)) }
    }

    fun forget(tree: Uri) = prefs.edit { remove(tree.toString()) }

    class Missing : IOException("Attachment missing on WebDAV · HTTP 404")

    suspend fun <T> fetch(tree: Uri, key: AnnexKey, consume: suspend (InputStream) -> T): T {
        val saved = prefs.getString(tree.toString(), null)
        if (!available || saved == null) throw IOException("Offline attachment missing · Open Attachments")
        val data = try {
            val sealed = Base64.decode(saved, Base64.NO_WRAP)
            val aes = Cipher.getInstance(cipher)
            aes.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, 12))
            aes.updateAAD(tree.toString().encodeToByteArray())
            JSONArray(aes.doFinal(sealed, 12, sealed.size - 12).decodeToString())
        } catch (_: Exception) {
            throw IOException("Set up WebDAV again")
        }
        val request = URI(data.getString(0)).resolve(key.name).toURL().openConnection() as HttpsURLConnection
        try {
            request.instanceFollowRedirects = false
            request.useCaches = false
            request.connectTimeout = 10000
            request.readTimeout = 25000
            request.setRequestProperty("Accept-Encoding", "identity")
            if (data.getString(1).isNotEmpty()) {
                val credentials = (data.getString(1) + ":" + data.getString(2)).encodeToByteArray()
                request.setRequestProperty("Authorization", "Basic " + Base64.encodeToString(credentials, Base64.NO_WRAP))
            }
            val code = request.responseCode
            if (code == 404) throw Missing()
            if (code != 200) throw IOException("WebDAV · HTTP $code")
            return request.inputStream.use { consume(it) }
        } finally {
            request.disconnect()
        }
    }
}
