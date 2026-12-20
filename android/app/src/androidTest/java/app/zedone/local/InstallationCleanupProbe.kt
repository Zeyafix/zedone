package app.zedone.local

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle
import java.io.File
import java.security.KeyStore
import java.security.MessageDigest

fun installationCleanupSecrets(instrumentation: Instrumentation, phase: String) {
    val result = Bundle()
    try {
        require(phase in setOf("prepare", "check", "paths", "preserved"))
        val context = instrumentation.targetContext
        val base = File(context.applicationInfo.dataDir)
        val run = File(base, "pairing-ui-run").readText()
        require(run.matches(Regex("[a-f0-9]{32}")))
        val directory = File(base, "pairing-ui-$run")
        require(File(directory, "cleanup-fixture-v1").readText() == "isolated cleanup fixture")
        if (phase == "paths") {
            val canonical = base.canonicalFile
            require(File(canonical, "pairing-ui-$run").canonicalFile == directory.canonicalFile)
            var path = ""
            for (part in canonical.path.split('/').filter { it.isNotEmpty() }) {
                path += "/$part"
                require(android.system.OsConstants.S_ISDIR(android.system.Os.lstat(path).st_mode))
            }
            require(File(canonical, "pairing-ui-$run/zedone.sqlite").isFile)
            result.putString("zedone_installation_cleanup_paths", "passed")
            instrumentation.finish(Activity.RESULT_OK, result)
            return
        }
        val marker = File(directory, "cleanup-secret-check")
        val namespace = if (phase == "prepare") {
            val bytes = File(directory, "host-namespace-v1").readBytes()
            require(bytes.size == 32)
            bytes.joinToString("") { "%02x".format(it.toInt() and 255) }.also {
                require(!marker.exists())
                marker.writeText(it)
            }
        } else {
            marker.readText()
        }
        require(namespace.matches(Regex("[a-f0-9]{64}")))
        val other = MessageDigest.getInstance("SHA-256")
            .digest(("cleanup-other-" + run).toByteArray())
            .joinToString("") { "%02x".format(it.toInt() and 255) }
        val slots = listOf(
            ProtectedSecrets.SLOT,
            ProtectedSecrets.PENDING_SLOT,
            ProtectedSecrets.CONNECTED_SLOT,
            ProtectedSecrets.OUTGOING_SLOT,
        )
        val sentinel = ByteArray(48) { (it + 1).toByte() }
        for (slot in slots) {
            val own = ProtectedSecrets(context, namespace, slot)
            val foreign = ProtectedSecrets(context, other, slot)
            if (phase == "prepare") {
                if (own.load() == null) own.create(sentinel)
                require(own.load() != null)
                foreign.create(sentinel)
            } else if (phase == "preserved") {
                require(own.load() != null)
                require(foreign.load()!!.contentEquals(sentinel))
            } else {
                require(own.load() == null)
                require(!KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.containsAlias("app.zedone.local/$namespace/$slot"))
                require(foreign.load()!!.contentEquals(sentinel))
                foreign.remove()
            }
        }
        sentinel.fill(0)
        result.putString("zedone_installation_cleanup_secrets", phase + "_passed")
        instrumentation.finish(Activity.RESULT_OK, result)
    } catch (error: Throwable) {
        result.putString("failure_type", error.javaClass.simpleName)
        instrumentation.finish(Activity.RESULT_CANCELED, result)
    }
}
