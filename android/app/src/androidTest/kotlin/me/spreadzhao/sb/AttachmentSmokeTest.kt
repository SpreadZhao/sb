package me.spreadzhao.sb

import android.app.Application
import android.content.Context
import android.net.Uri
import android.util.Base64
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeout
import java.io.File
import java.io.IOException
import java.security.KeyStore
import java.security.MessageDigest
import java.security.cert.CertificateFactory
import java.util.zip.CRC32
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManagerFactory

private fun key(text: String): AnnexKey {
    val data = text.encodeToByteArray()
    val hash = MessageDigest.getInstance("SHA-256").digest(data).joinToString("") { "%02x".format(it) }
    return AnnexKey.fromName("SHA256E-s${data.size}--$hash.txt")
}

private fun pointer(key: AnnexKey) = "../.git/annex/objects/00/11/${key.name}/${key.name}"

internal suspend fun attachmentSmokeTest(context: Context, certificate: String?) {
    val annex = Annex(context.applicationContext as Application)
    val root = File(context.cacheDir, "pointers").apply { mkdirs() }
    val tree = Uri.fromFile(root)
    val pack = File(context.cacheDir, "attachments.zip")
    val offline = key("known")
    val path = pointer(offline)
    check(AnnexKey.fromPointer(path.byteInputStream())?.name == offline.name)
    check(AnnexKey.fromPointer("ordinary".byteInputStream()) == null)
    File(root, "first.txt").writeText(path)

    suspend fun importPack(text: String): String {
        val data = text.encodeToByteArray()
        ZipOutputStream(pack.outputStream()).use { zip ->
            zip.putNextEntry(ZipEntry(offline.name).apply {
                method = ZipEntry.STORED
                size = data.size.toLong()
                crc = CRC32().apply { update(data) }.value
            })
            zip.write(data)
        }
        annex.importZip(Uri.fromFile(pack))
        return withTimeout(10000) { annex.status.first { !it.active }.text }
    }
    try {
        check(importPack("known").startsWith("Imported 1 verified"))
        check(importPack("wrong").contains("verification failed"))
        check(annex.resolve(offline, tree).readText() == "known")
        check(annex.checkObjects(root, tree, false) == "1 verified · 0 missing · 0 damaged")
        if (certificate != null) testWebDav(annex, root, tree, certificate)
    } finally {
        annex.dav.forget(tree)
        root.deleteRecursively()
        pack.delete()
    }
}

/** Trust the test server's certificate only for the duration of this debug instrumentation. */
private suspend fun testWebDav(annex: Annex, root: File, tree: Uri, certificate: String) {
    val cert = CertificateFactory.getInstance("X.509")
        .generateCertificate(Base64.decode(certificate, Base64.DEFAULT).inputStream())
    val store = KeyStore.getInstance(KeyStore.getDefaultType()).apply {
        load(null)
        setCertificateEntry("localhost", cert)
    }
    val factory = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm()).apply { init(store) }
    val tls = SSLContext.getInstance("TLS").apply { init(null, factory.trustManagers, null) }
    val previous = HttpsURLConnection.getDefaultSSLSocketFactory()
    try {
        HttpsURLConnection.setDefaultSSLSocketFactory(tls.socketFactory)
        val dav = annex.dav
        check(runCatching { dav.configure(tree, "http://localhost/", "", "") }.isFailure)
        dav.configure(tree, "https://localhost:38474/annex", "reader", "fixture")
        check(dav.configured(tree) && !dav.configured(Uri.EMPTY))
        val remote = key("download")
        val cached = annex.resolve(remote, tree)
        check(cached.readText() == "download")
        cached.writeText("damaged!")
        for (value in listOf("404", "bad!", "download")) {
            File(root, value).writeText(pointer(key(value)))
        }
        check(annex.checkObjects(root, tree, false) == "1 verified · 2 missing · 1 damaged")
        val report = annex.checkObjects(root, tree, true)
        check(report == "2 available · 1 missing · 1 damaged") { report }
        check(cached.readText() == "download")
        val error = runCatching { annex.resolve(key("redirect"), tree) }.exceptionOrNull()
        check(error is IOException && error.message?.contains("302") == true)
        dav.forget(tree)
        check(annex.resolve(remote, tree).readText() == "download")
        check(runCatching { annex.resolve(key("bad!"), tree) }.isFailure)
        cached.delete()
    } finally {
        HttpsURLConnection.setDefaultSSLSocketFactory(previous)
    }
}
