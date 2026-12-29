package app.zedone.local

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper

object NativeBridge {
    private val mainHandler = Handler(Looper.getMainLooper())

    @Volatile
    private var appContext: Context? = null

    @Volatile
    private var activeActivity: MainActivity? = null

    init {
        System.loadLibrary("zedone_shell")
    }

    fun attachActivity(activity: MainActivity) {
        appContext = activity.applicationContext
        activeActivity = activity
    }

    fun detachActivity(activity: MainActivity) {
        if (activeActivity === activity) {
            activeActivity = null
        }
    }

    fun currentActivity(): MainActivity? = activeActivity

    @JvmStatic
    fun hostSecretAccess(op: String, namespace: String, slot: String, data: ByteArray?): ByteArray {
        val context = appContext ?: return byteArrayOf(4)
        return try {
            val store = ProtectedSecrets(context, namespace, slot)
            when (op) {
                "load" -> {
                    val bytes = store.load() ?: return byteArrayOf(1)
                    try {
                        byteArrayOf(0) + bytes
                    } finally {
                        bytes.fill(0)
                    }
                }
                "create" -> {
                    if (data == null) return byteArrayOf(3)
                    store.create(data)
                    byteArrayOf(0)
                }
                "remove" -> {
                    store.remove()
                    byteArrayOf(0)
                }
                else -> byteArrayOf(4)
            }
        } catch (error: SecretFailure) {
            when (error.code) {
                "already_exists" -> byteArrayOf(2)
                "invalid_secret" -> byteArrayOf(3)
                else -> byteArrayOf(4)
            }
        } catch (_: Exception) {
            byteArrayOf(4)
        } finally {
            data?.fill(0)
        }
    }

    @JvmStatic
    fun hostBackupTree(requestJson: String): String? {
        val context = appContext ?: return null
        return try {
            BackupTrees.executeJson(context.contentResolver, requestJson)
        } catch (_: Exception) {
            null
        }
    }

    @JvmStatic
    fun hostCopyToClipboard(text: String): Boolean {
        val context = appContext ?: return false
        val copyAction = Runnable {
            try {
                val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                val clip = ClipData.newPlainText("ZeDone", text)
                clip.description.extras = android.os.PersistableBundle().apply {
                    putBoolean("android.content.extra.IS_SENSITIVE", true)
                }
                manager?.setPrimaryClip(clip)
            } catch (_: Exception) {
            }
        }
        if (Looper.myLooper() == Looper.getMainLooper()) {
            copyAction.run()
        } else {
            mainHandler.post(copyAction)
        }
        return true
    }

    @JvmStatic
    fun hostOpenExternalUrl(url: String): Boolean {
        val context = appContext ?: return false
        val lower = url.trim().lowercase()
        if (!lower.startsWith("https://") && !lower.startsWith("http://")) {
            return false
        }
        return try {
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url.trim())).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.startActivity(intent)
            true
        } catch (_: Exception) {
            false
        }
    }

    @JvmStatic
    fun hostLaunchSaf(kind: Int, suggestedName: String): Boolean {
        if (activeActivity == null) return false
        return mainHandler.post {
            val activity = activeActivity
            if (activity != null && !activity.isFinishing && !activity.isDestroyed) {
                activity.launchSafPicker(kind, suggestedName)
            } else {
                when (kind) {
                    0 -> nativeSafFolderResult(2, null)
                    1 -> nativeSafImportResult(2, 0)
                    2 -> nativeSafExportResult(2, null)
                }
            }
        }
    }

    @JvmStatic
    fun hostQrEffect(effect: Int, generation: Long) {
        mainHandler.post {
            val activity = activeActivity
            if (activity != null && !activity.isFinishing && !activity.isDestroyed) {
                activity.handleQrEffect(effect, generation)
            } else if (effect == 3) {
                Thread { nativeQrCameraStopped(generation, true) }.start()
            }
        }
    }

    @JvmStatic
    fun hostNotifyFrame() {
        mainHandler.post {
            val activity = activeActivity
            if (activity != null && !activity.isFinishing && !activity.isDestroyed) {
                activity.pullFrameUpdate("async_notify")
            }
        }
    }

    @JvmStatic
    fun hostInstallUpdateApk(apkPath: String, expectedCertSha256: String, expectedChannel: String): Int {
        val context = appContext ?: return AppUpdateInstaller.RESULT_FAILED
        return AppUpdateInstaller.installVerifiedApk(
            context,
            activeActivity,
            apkPath,
            expectedCertSha256,
            expectedChannel,
        )
    }

    @JvmStatic
    external fun nativeOpenOrAttach(filesDir: String, appTitle: String, systemDark: Boolean): ByteArray?

    @JvmStatic
    external fun nativeSetViewport(widthDp: Float, heightDp: Float): ByteArray?

    @JvmStatic
    external fun nativeRenderIfDirty(): ByteArray?

    @JvmStatic
    external fun nativeRenderForce(): ByteArray?

    @JvmStatic
    external fun nativeScroll(dxDp: Float, dyDp: Float, xDp: Float, yDp: Float): ByteArray?

    @JvmStatic
    external fun nativeTap(xDp: Float, yDp: Float): ByteArray?

    @JvmStatic
    external fun nativeInvokeNode(nodeId: Int): ByteArray?

    @JvmStatic
    external fun nativeFocusMove(forward: Boolean): ByteArray?

    @JvmStatic
    external fun nativeActivateFocused(): ByteArray?

    @JvmStatic
    external fun nativeBackPressed(): ByteArray?

    @JvmStatic
    external fun nativeSetTheme(dark: Boolean): ByteArray?

    @JvmStatic
    external fun nativeSetSystemTheme(dark: Boolean): ByteArray?

    @JvmStatic
    external fun nativeSetFontScale(scale: Float): ByteArray?

    @JvmStatic
    external fun nativeEditorTextChanged(field: Int, text: String): ByteArray?

    @JvmStatic
    external fun nativeEditorAction(action: Int): ByteArray?

    @JvmStatic
    external fun nativeOnBackground()

    @JvmStatic
    external fun nativeOnResume(): ByteArray?

    @JvmStatic
    external fun nativeSafFolderResult(status: Int, root: String?): ByteArray?

    @JvmStatic
    external fun nativeImportChunk(offset: Int, data: ByteArray): Boolean

    @JvmStatic
    external fun nativeSafImportResult(status: Int, total: Int): ByteArray?

    @JvmStatic
    external fun nativeExportChunk(offset: Int): ByteArray?

    @JvmStatic
    external fun nativeSafExportResult(status: Int, label: String?): ByteArray?

    @JvmStatic
    external fun nativeQrPermissionChecked(generation: Long, state: Int): ByteArray?

    @JvmStatic
    external fun nativeQrPermissionResult(generation: Long, granted: Boolean): ByteArray?

    @JvmStatic
    external fun nativeQrFrame(generation: Long, luma: ByteArray, width: Int, height: Int, rowStride: Int): ByteArray?

    @JvmStatic
    external fun nativeQrCameraError(generation: Long): ByteArray?

    @JvmStatic
    external fun nativeQrCameraStopped(generation: Long, ok: Boolean): ByteArray?

    @JvmStatic
    external fun nativeUpdateInstallPermissionResult(granted: Boolean): ByteArray?

    @JvmStatic
    external fun nativeUpdateInstallResult(status: Int): ByteArray?

    @JvmStatic
    external fun nativeDebugSnapshot(): String

    @JvmStatic
    external fun nativeDebugExecuteCommand(operation: String, bodyJson: String): String

    @JvmStatic
    external fun nativeDebugResetHost()
}
