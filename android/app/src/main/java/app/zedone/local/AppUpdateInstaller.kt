package app.zedone.local

import android.app.Activity
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import java.io.File
import java.io.FileInputStream
import java.security.MessageDigest

object AppUpdateInstaller {
    const val ACTION_INSTALL_COMMIT = "app.zedone.local.UPDATE_INSTALL_COMMIT"
    const val RESULT_STARTED = 0
    const val RESULT_PERMISSION_REQUIRED = 1
    const val RESULT_CERT_MISMATCH = 2
    const val RESULT_CHANNEL_MISMATCH = 3
    const val RESULT_DOWNGRADE = 4
    const val RESULT_FAILED = 5

    private const val COMMIT_REQUEST_CODE = 9201

    fun canInstallPackages(context: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.O || context.packageManager.canRequestPackageInstalls()

    fun expectedPackageNameForChannel(channel: String): String? = when (channel) {
        "stable" -> "app.zedone.stable"
        "nightly" -> "app.zedone.nightly"
        else -> null
    }

    private fun singleSignerSha256(info: PackageInfo?): String? {
        if (info == null) return null
        val certBytes = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val signingInfo = info.signingInfo ?: return null
            if (signingInfo.hasMultipleSigners()) return null
            val signers = signingInfo.apkContentsSigners
            if (signers == null || signers.size != 1) return null
            signers[0].toByteArray()
        } else {
            @Suppress("DEPRECATION")
            val signers = info.signatures
            if (signers == null || signers.size != 1) return null
            signers[0].toByteArray()
        }
        val digest = MessageDigest.getInstance("SHA-256").digest(certBytes)
        return digest.joinToString("") { "%02x".format(it.toInt() and 0xff) }
    }

    private fun versionCodeOf(info: PackageInfo): Long =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            info.longVersionCode
        } else {
            @Suppress("DEPRECATION")
            info.versionCode.toLong()
        }

    private fun signingFlags(): Int =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            PackageManager.GET_SIGNING_CERTIFICATES
        } else {
            @Suppress("DEPRECATION")
            PackageManager.GET_SIGNATURES
        }

    fun verifyApkForUpgrade(
        context: Context,
        apkFile: File,
        expectedCertSha256: String,
        expectedChannel: String,
        allowCurrentPackageOverride: Boolean = false,
    ): Int {
        val normalizedCert = expectedCertSha256.trim().lowercase()
        if (!normalizedCert.matches(Regex("^[0-9a-f]{64}$"))) {
            return RESULT_CERT_MISMATCH
        }
        val channelPackage = expectedPackageNameForChannel(expectedChannel) ?: return RESULT_CHANNEL_MISMATCH
        val expectedPackage = if (allowCurrentPackageOverride) context.packageName else channelPackage
        if (!allowCurrentPackageOverride && context.packageName != channelPackage) {
            return RESULT_CHANNEL_MISMATCH
        }
        if (!apkFile.isFile) {
            return RESULT_FAILED
        }
        val pm = context.packageManager
        val flags = signingFlags()
        @Suppress("DEPRECATION")
        val installedInfo = try {
            pm.getPackageInfo(context.packageName, flags)
        } catch (_: Exception) {
            return RESULT_FAILED
        }
        @Suppress("DEPRECATION")
        val archiveInfo = try {
            pm.getPackageArchiveInfo(apkFile.absolutePath, flags)
        } catch (_: Exception) {
            return RESULT_FAILED
        } ?: return RESULT_FAILED

        if (archiveInfo.packageName != expectedPackage) {
            return RESULT_CHANNEL_MISMATCH
        }
        val archiveCode = versionCodeOf(archiveInfo)
        val installedCode = versionCodeOf(installedInfo)
        if (archiveCode <= installedCode) {
            return RESULT_DOWNGRADE
        }
        val archiveSigner = singleSignerSha256(archiveInfo) ?: return RESULT_CERT_MISMATCH
        val installedSigner = singleSignerSha256(installedInfo) ?: return RESULT_CERT_MISMATCH
        if (archiveSigner != normalizedCert || archiveSigner != installedSigner) {
            return RESULT_CERT_MISMATCH
        }
        return RESULT_STARTED
    }

    fun installVerifiedApk(
        context: Context,
        activity: MainActivity?,
        apkPath: String,
        expectedCertSha256: String,
        expectedChannel: String,
    ): Int {
        val apkFile = File(apkPath)
        val verification = verifyApkForUpgrade(context, apkFile, expectedCertSha256, expectedChannel)
        if (verification != RESULT_STARTED) {
            return verification
        }
        if (!canInstallPackages(context)) {
            activity?.requestInstallPackagesPermission()
            return RESULT_PERMISSION_REQUIRED
        }
        return commitPackageInstallerSession(context, apkFile)
    }

    fun commitPackageInstallerSession(context: Context, apkFile: File): Int {
        val installer = context.packageManager.packageInstaller
        for (existing in installer.mySessions) {
            runCatching { installer.abandonSession(existing.sessionId) }
        }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(context.packageName)
            setSize(apkFile.length())
        }
        var sessionId = -1
        return try {
            sessionId = installer.createSession(params)
            installer.openSession(sessionId).use { session ->
                FileInputStream(apkFile).use { input ->
                    session.openWrite("zedone-update.apk", 0, apkFile.length()).use { output ->
                        val buffer = ByteArray(64 * 1024)
                        while (true) {
                            val read = input.read(buffer)
                            if (read <= 0) break
                            output.write(buffer, 0, read)
                        }
                        session.fsync(output)
                    }
                }
                val callbackIntent = Intent(context, MainActivity::class.java).apply {
                    action = ACTION_INSTALL_COMMIT
                    setPackage(context.packageName)
                }
                val pendingFlags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE
                } else {
                    PendingIntent.FLAG_UPDATE_CURRENT
                }
                val pendingIntent = PendingIntent.getActivity(
                    context,
                    COMMIT_REQUEST_CODE,
                    callbackIntent,
                    pendingFlags,
                )
                session.commit(pendingIntent.intentSender)
            }
            RESULT_STARTED
        } catch (_: Exception) {
            if (sessionId >= 0) {
                runCatching { installer.abandonSession(sessionId) }
            }
            RESULT_FAILED
        }
    }

    fun buildInstallPermissionIntent(context: Context): Intent =
        Intent(
            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.parse("package:${context.packageName}"),
        )

    fun handleCommitIntent(activity: Activity, intent: Intent): Int? {
        if (intent.action != ACTION_INSTALL_COMMIT) return null
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        return when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val confirm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra(Intent.EXTRA_INTENT)
                }
                if (confirm != null) {
                    try {
                        activity.startActivity(confirm)
                        null
                    } catch (_: Exception) {
                        2
                    }
                } else {
                    2
                }
            }
            PackageInstaller.STATUS_SUCCESS -> 0
            PackageInstaller.STATUS_FAILURE_ABORTED -> 1
            else -> 2
        }
    }
}
