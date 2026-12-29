package app.zedone.local

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.SurfaceTexture
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.DocumentsContract
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.util.Log
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.Surface
import android.view.TextureView
import android.view.View
import android.view.WindowInsetsController
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import java.io.File
import java.util.concurrent.Executors
import kotlin.math.max
import kotlin.math.roundToInt

class MainActivity : Activity() {
    private val ioWorker = Executors.newSingleThreadExecutor()
    private val mainHandler = Handler(Looper.getMainLooper())
    private val qrCamera = QrCameraBridge()

    private lateinit var rootContainer: FrameLayout
    internal lateinit var boardView: BoardCanvasView
    private lateinit var qrPreviewView: TextureView
    internal lateinit var titleEdit: EditText
    internal lateinit var descEdit: EditText

    private var density = 1f
    private var lastAppliedRevision = -1L
    private var lastAppliedCardId: String? = null
    private var suppressingTextEvents = false
    private var hostReady = false
    private var safInFlight = false
    private var pendingQrPermissionGen = 0L
    private var pendingCameraStartGen = 0L
    private var pendingCameraFallback: Runnable? = null
    private var previewSurface: Surface? = null
    private var backCallbackRegistered = false
    private var backCallback: OnBackInvokedCallback? = null
    private var clearedWindowBackground = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        density = resources.displayMetrics.density
        NativeBridge.attachActivity(this)

        rootContainer = FrameLayout(this)

        boardView = BoardCanvasView(
            context = this,
            onTap = { x, y -> if (hostReady) applyEncoded(NativeBridge.nativeTap(x, y), "tap") },
            onScroll = { dx, dy, x, y ->
                if (hostReady) applyEncoded(NativeBridge.nativeScroll(dx, dy, x, y), "scroll", isScrollStep = true)
            },
            onScrollEnd = {
                boardView.frame?.let { logFrame(it, "scroll_end") }
            },
            onInvokeNode = { id -> if (hostReady) applyEncoded(NativeBridge.nativeInvokeNode(id), "a11y_invoke") },
            onViewportChanged = { w, h ->
                if (hostReady) applyEncoded(NativeBridge.nativeSetViewport(w, h), "viewport")
            },
        )
        rootContainer.addView(
            boardView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT,
            ),
        )

        qrPreviewView = TextureView(this).apply {
            visibility = View.GONE
            surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) {
                    surface.setDefaultBufferSize(640, 480)
                    previewSurface?.release()
                    previewSurface = Surface(surface)
                    val pending = pendingCameraStartGen
                    if (pending != 0L) {
                        cancelPendingCameraStart()
                        startQrCameraWithSurface(pending)
                    }
                }

                override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) {}

                override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean {
                    previewSurface?.release()
                    previewSurface = null
                    return true
                }

                override fun onSurfaceTextureUpdated(surface: SurfaceTexture) {}
            }
        }
        rootContainer.addView(qrPreviewView)

        titleEdit = createNativeEditText(multiline = false, label = "Заголовок") { text ->
            if (hostReady) applyEncoded(NativeBridge.nativeEditorTextChanged(0, text), "title_input")
        }
        descEdit = createNativeEditText(multiline = true, label = "Описание") { text ->
            if (hostReady) applyEncoded(NativeBridge.nativeEditorTextChanged(1, text), "desc_input")
        }
        rootContainer.addView(titleEdit)
        rootContainer.addView(descEdit)

        rootContainer.setOnApplyWindowInsetsListener { view, insets ->
            @Suppress("DEPRECATION")
            val top = if (Build.VERSION.SDK_INT >= 30) {
                insets.getInsets(android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.ime()).top
            } else {
                insets.systemWindowInsetTop
            }
            @Suppress("DEPRECATION")
            val bottom = if (Build.VERSION.SDK_INT >= 30) {
                insets.getInsets(android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.ime()).bottom
            } else {
                insets.systemWindowInsetBottom
            }
            view.setPadding(0, top, 0, bottom)
            insets
        }

        if (Build.VERSION.SDK_INT >= 33) {
            backCallback = OnBackInvokedCallback {
                handleBackNavigation()
            }
        }

        setContentView(rootContainer)

        val appLabel = applicationInfo.loadLabel(packageManager)?.toString()?.ifBlank { "ZeDone" } ?: "ZeDone"
        val probe = probeDirectory?.takeIf {
            applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE != 0
        }
        val dataRoot = (probe ?: File(applicationInfo.dataDir)).canonicalFile
        val dataRootPath = dataRoot.absolutePath

        val initialNightMode = isNightMode(resources.configuration)

        ioWorker.execute {
            val initial = NativeBridge.nativeOpenOrAttach(dataRootPath, appLabel, initialNightMode)
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                hostReady = initial != null
                if (!hostReady) return@runOnUiThread
                val wDp = if (boardView.width > 0) boardView.width / density else resources.displayMetrics.widthPixels / density
                val hDp = if (boardView.height > 0) boardView.height / density else resources.displayMetrics.heightPixels / density
                val themed = NativeBridge.nativeSetSystemTheme(isNightMode(resources.configuration))
                val scaled = NativeBridge.nativeSetFontScale(resources.configuration.fontScale)
                val resized = NativeBridge.nativeSetViewport(wDp, hDp) ?: NativeBridge.nativeRenderForce()
                applyEncoded(resized ?: scaled ?: themed ?: initial, "init")
            }
        }
    }

    override fun onResume() {
        super.onResume()
        NativeBridge.attachActivity(this)
        if (hostReady) {
            applyEncoded(NativeBridge.nativeOnResume(), "resume")
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        val outcome = AppUpdateInstaller.handleCommitIntent(this, intent)
        if (outcome != null && hostReady) {
            applyEncoded(NativeBridge.nativeUpdateInstallResult(outcome), "update_install_result")
        }
    }

    @Suppress("DEPRECATION")
    fun requestInstallPackagesPermission() {
        mainHandler.post {
            if (isFinishing || isDestroyed) return@post
            try {
                startActivityForResult(
                    AppUpdateInstaller.buildInstallPermissionIntent(this),
                    REQ_INSTALL_PACKAGES,
                )
            } catch (_: Exception) {
                if (hostReady) {
                    applyEncoded(
                        NativeBridge.nativeUpdateInstallPermissionResult(false),
                        "update_perm_err",
                    )
                }
            }
        }
    }

    override fun onStop() {
        super.onStop()
        if (hostReady) {
            NativeBridge.nativeOnBackground()
        }
    }

    override fun onDestroy() {
        unregisterBackCallback()
        cancelPendingCameraStart()
        qrCamera.shutdown()
        previewSurface?.release()
        previewSurface = null
        ioWorker.execute {
            try {
                BackupTrees.closeAll()
            } catch (_: Exception) {
            }
        }
        ioWorker.shutdown()
        NativeBridge.detachActivity(this)
        super.onDestroy()
    }

    private fun isNightMode(config: Configuration): Boolean =
        (config.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        density = resources.displayMetrics.density
        val nightMode = isNightMode(newConfig)
        mainHandler.post {
            if (hostReady && !isFinishing && !isDestroyed) {
                val themed = NativeBridge.nativeSetSystemTheme(nightMode)
                val scaled = NativeBridge.nativeSetFontScale(newConfig.fontScale)
                val resized = if (boardView.width > 0 && boardView.height > 0) {
                    NativeBridge.nativeSetViewport(boardView.width / density, boardView.height / density)
                } else {
                    null
                }
                applyEncoded(resized ?: scaled ?: themed, "config_changed")
            }
        }
    }

    @Deprecated("Handled via OnBackInvokedCallback on API 33+")
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        if (!handleBackNavigation()) {
            super.onBackPressed()
        }
    }

    private fun handleBackNavigation(): Boolean {
        if (!hostReady) return false
        val updated = NativeBridge.nativeBackPressed() ?: return false
        applyEncoded(updated, "back")
        return true
    }

    private fun syncBackCallback(hasOverlay: Boolean) {
        if (Build.VERSION.SDK_INT < 33) return
        val callback = backCallback ?: return
        if (hasOverlay && !backCallbackRegistered) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                callback,
            )
            backCallbackRegistered = true
        } else if (!hasOverlay && backCallbackRegistered) {
            onBackInvokedDispatcher.unregisterOnBackInvokedCallback(callback)
            backCallbackRegistered = false
        }
    }

    private fun unregisterBackCallback() {
        if (Build.VERSION.SDK_INT >= 33 && backCallbackRegistered) {
            val callback = backCallback
            if (callback != null) {
                try {
                    onBackInvokedDispatcher.unregisterOnBackInvokedCallback(callback)
                } catch (_: Exception) {
                }
            }
            backCallbackRegistered = false
        }
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent?): Boolean {
        if (!hostReady) return super.onKeyDown(keyCode, event)
        when (keyCode) {
            KeyEvent.KEYCODE_TAB -> {
                val forward = event?.isShiftPressed != true
                applyEncoded(NativeBridge.nativeFocusMove(forward), "focus")
                return true
            }
            KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER -> {
                if (titleEdit.visibility != View.VISIBLE) {
                    applyEncoded(NativeBridge.nativeActivateFocused(), "activate")
                    return true
                }
            }
            KeyEvent.KEYCODE_ESCAPE -> {
                if (handleBackNavigation()) return true
            }
        }
        return super.onKeyDown(keyCode, event)
    }

    fun pullFrameUpdate(reason: String) {
        if (!hostReady || isFinishing || isDestroyed) return
        applyEncoded(NativeBridge.nativeRenderIfDirty(), reason)
    }

    private fun createNativeEditText(multiline: Boolean, label: String, onChanged: (String) -> Unit): EditText {
        val edit = EditText(this)
        edit.visibility = View.GONE
        edit.contentDescription = label
        edit.hint = label
        edit.setBackgroundColor(Color.TRANSPARENT)
        edit.setTextSize(TypedValue.COMPLEX_UNIT_DIP, if (multiline) 14f else 15f)
        val pad = (10f * density).roundToInt()
        edit.setPadding(pad, pad, pad, pad)
        if (multiline) {
            edit.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            edit.gravity = Gravity.TOP or Gravity.START
            edit.isVerticalScrollBarEnabled = true
            edit.isSingleLine = false
        } else {
            edit.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            edit.gravity = Gravity.CENTER_VERTICAL or Gravity.START
            edit.isSingleLine = true
        }
        edit.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) {
                if (!suppressingTextEvents) {
                    onChanged(s?.toString() ?: "")
                }
            }
        })
        return edit
    }

    internal fun applyEncoded(bytes: ByteArray?, reason: String, isScrollStep: Boolean = false) {
        if (bytes == null || bytes.isEmpty()) return
        val decoded = FrameDecoder.decode(bytes)
        boardView.applyFrame(decoded, announceAccessibility = !isScrollStep)
        if (!clearedWindowBackground) {
            clearedWindowBackground = true
            window.setBackgroundDrawable(null)
            rootContainer.background = null
        }
        if (!isScrollStep) {
            syncSystemBars(decoded)
            syncEditorOverlay(decoded)
            syncQrOverlay(decoded)
            val hasBackTarget = decoded.editor != null ||
                decoded.qrOverlay != null ||
                decoded.semantics.any {
                    it.role == 6 ||
                        it.label == "Закрыть поиск" ||
                        it.label == "Закрыть корзину" ||
                        it.label == "Закрыть теги"
                }
            syncBackCallback(hasBackTarget)
            logFrame(decoded, reason)
        }
    }

    private fun logFrame(decoded: DecodedFrame, reason: String) {
        Log.i(
            TAG,
            "frame reason=$reason seq=${decoded.frameSeq} theme=${if (decoded.isDark) "dark" else "light"} " +
                "vis_cols=${decoded.visibleColumns}/${decoded.totalColumns} vis_cards=${decoded.visibleCards}/${decoded.totalCards} " +
                "cmds=${decoded.drawCommandsCount} a11y=${decoded.semanticNodesCount} layout_us=${decoded.layoutUs} " +
                "paint_us=${boardView.lastPaintUs} paints=${boardView.paintCount} idle_skips=${decoded.idleSkips} " +
                "last_cmd=${decoded.lastCommand} last_cmd_us=${decoded.lastCommandUs}",
        )
    }

    private fun syncSystemBars(frame: DecodedFrame) {
        rootContainer.setBackgroundColor(frame.canvasArgb)
        @Suppress("DEPRECATION")
        window.statusBarColor = frame.canvasArgb
        @Suppress("DEPRECATION")
        window.navigationBarColor = frame.canvasArgb
        if (Build.VERSION.SDK_INT >= 30) {
            val mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            window.insetsController?.setSystemBarsAppearance(if (frame.isDark) 0 else mask, mask)
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = if (frame.isDark) 0 else View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
        }
    }

    private fun syncEditorOverlay(frame: DecodedFrame) {
        val editor = frame.editor
        if (editor == null || editor.readOnlyPreview) {
            if (titleEdit.visibility == View.VISIBLE || descEdit.visibility == View.VISIBLE) {
                titleEdit.visibility = View.GONE
                descEdit.visibility = View.GONE
                val imm = getSystemService(INPUT_METHOD_SERVICE) as? InputMethodManager
                imm?.hideSoftInputFromWindow(rootContainer.windowToken, 0)
            }
            if (editor == null) {
                if (lastAppliedCardId == "pairing-code") {
                    suppressingTextEvents = true
                    try {
                        descEdit.setText("")
                    } finally {
                        suppressingTextEvents = false
                    }
                }
                lastAppliedCardId = null
                lastAppliedRevision = -1L
            }
            return
        }

        titleEdit.setTextSize(TypedValue.COMPLEX_UNIT_DIP, 15f * frame.fontScale)
        descEdit.setTextSize(TypedValue.COMPLEX_UNIT_DIP, 14f * frame.fontScale)
        positionOverlayView(titleEdit, editor.titleX, editor.titleY, editor.titleW, editor.titleH)
        if (editor.hasSecondary) {
            positionOverlayView(descEdit, editor.descX, editor.descY, editor.descW, editor.descH)
        } else if (descEdit.visibility == View.VISIBLE) {
            descEdit.visibility = View.GONE
        }
        titleEdit.setTextColor(frame.inkArgb)
        titleEdit.setHintTextColor(frame.mutedArgb)
        descEdit.setTextColor(frame.inkArgb)
        descEdit.setHintTextColor(frame.mutedArgb)

        val needSync = lastAppliedCardId != editor.cardId || lastAppliedRevision != editor.textSyncRevision
        if (needSync) {
            suppressingTextEvents = true
            try {
                val sensitive = editor.cardId == "pairing-code"
                descEdit.transformationMethod = if (sensitive) android.text.method.PasswordTransformationMethod.getInstance() else null
                descEdit.isSaveEnabled = !sensitive
                descEdit.imeOptions = if (sensitive) android.view.inputmethod.EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING else android.view.inputmethod.EditorInfo.IME_NULL
                if (titleEdit.text.toString() != editor.title) {
                    titleEdit.setText(editor.title)
                    titleEdit.setSelection(titleEdit.text.length)
                }
                if (editor.hasSecondary && descEdit.text.toString() != editor.description) {
                    descEdit.setText(editor.description)
                    descEdit.setSelection(descEdit.text.length)
                } else if (!editor.hasSecondary && descEdit.text.isNotEmpty()) {
                    descEdit.setText("")
                }
            } finally {
                suppressingTextEvents = false
            }
            lastAppliedCardId = editor.cardId
            lastAppliedRevision = editor.textSyncRevision
        }
    }

    private fun syncQrOverlay(frame: DecodedFrame) {
        val qr = frame.qrOverlay
        if (qr == null || qr.phase != 2) {
            if (qrPreviewView.visibility == View.VISIBLE) {
                qrPreviewView.visibility = View.GONE
            }
            return
        }
        positionOverlayView(qrPreviewView, qr.previewX, qr.previewY, qr.previewW, qr.previewH)
    }

    private fun positionOverlayView(view: View, xDp: Float, yDp: Float, wDp: Float, hDp: Float) {
        val left = (xDp * density).roundToInt()
        val top = (yDp * density).roundToInt()
        val width = max(1, (wDp * density).roundToInt())
        val height = max(1, (hDp * density).roundToInt())
        val lp = FrameLayout.LayoutParams(width, height).apply {
            leftMargin = left
            topMargin = top
            gravity = Gravity.TOP or Gravity.START
        }
        if (view is EditText) {
            view.maxHeight = height
            view.maxWidth = width
        }
        view.layoutParams = lp
        if (view.visibility != View.VISIBLE) {
            view.visibility = View.VISIBLE
        }
        view.requestLayout()
    }

    @Suppress("DEPRECATION")
    fun launchSafPicker(kind: Int, suggestedName: String) {
        if (safInFlight) {
            when (kind) {
                SAF_KIND_FOLDER -> applyEncoded(NativeBridge.nativeSafFolderResult(2, null), "saf_busy")
                SAF_KIND_IMPORT -> applyEncoded(NativeBridge.nativeSafImportResult(2, 0), "saf_busy")
                SAF_KIND_EXPORT -> applyEncoded(NativeBridge.nativeSafExportResult(2, null), "saf_busy")
            }
            return
        }
        try {
            val (intent, code) = when (kind) {
                SAF_KIND_FOLDER -> {
                    val i = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
                        addFlags(
                            Intent.FLAG_GRANT_READ_URI_PERMISSION or
                                Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                                Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION,
                        )
                    }
                    i to REQ_SAF_FOLDER
                }
                SAF_KIND_IMPORT -> {
                    val i = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                        addCategory(Intent.CATEGORY_OPENABLE)
                        type = "*/*"
                    }
                    i to REQ_SAF_IMPORT
                }
                SAF_KIND_EXPORT -> {
                    val i = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                        addCategory(Intent.CATEGORY_OPENABLE)
                        type = "application/octet-stream"
                        putExtra(Intent.EXTRA_TITLE, suggestedName.ifBlank { "space.zedspace" })
                    }
                    i to REQ_SAF_EXPORT
                }
                else -> return
            }
            safInFlight = true
            startActivityForResult(intent, code)
        } catch (_: Exception) {
            safInFlight = false
            when (kind) {
                SAF_KIND_FOLDER -> applyEncoded(NativeBridge.nativeSafFolderResult(2, null), "saf_err")
                SAF_KIND_IMPORT -> applyEncoded(NativeBridge.nativeSafImportResult(2, 0), "saf_err")
                SAF_KIND_EXPORT -> applyEncoded(NativeBridge.nativeSafExportResult(2, null), "saf_err")
            }
        }
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        when (requestCode) {
            REQ_SAF_FOLDER -> {
                safInFlight = false
                if (resultCode != RESULT_OK) {
                    applyEncoded(NativeBridge.nativeSafFolderResult(1, null), "saf_folder_cancel")
                    return
                }
                try {
                    val uri = data?.data ?: throw java.io.IOException()
                    require(
                        uri.scheme == "content" &&
                            uri.authority in setOf(
                                "com.android.externalstorage.documents",
                                "com.android.providers.downloads.documents",
                            ),
                    )
                    val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                    require((data.flags and flags) == flags)
                    contentResolver.takePersistableUriPermission(uri, flags)
                    val canonical = DocumentsContract.buildTreeDocumentUri(
                        uri.authority,
                        DocumentsContract.getTreeDocumentId(uri),
                    )
                    val root = "saf-" + canonical.toString().toByteArray(Charsets.UTF_8)
                        .joinToString("") { "%02x".format(it.toInt() and 255) }
                    applyEncoded(NativeBridge.nativeSafFolderResult(0, root), "saf_folder_ok")
                } catch (_: Exception) {
                    applyEncoded(NativeBridge.nativeSafFolderResult(2, null), "saf_folder_err")
                }
            }
            REQ_SAF_IMPORT -> {
                safInFlight = false
                if (resultCode != RESULT_OK) {
                    applyEncoded(NativeBridge.nativeSafImportResult(1, 0), "saf_import_cancel")
                    return
                }
                val uri = data?.data
                ioWorker.execute {
                    val total = try {
                        require(uri != null && uri.scheme == "content")
                        val input = contentResolver.openInputStream(uri) ?: throw java.io.IOException()
                        val transfer = SnapshotTransfer(MAX_ARCHIVE_BYTES, input = input)
                        try {
                            while (true) {
                                val offset = transfer.offset
                                val chunk = transfer.read(offset)
                                if (chunk.bytes.isNotEmpty()) check(NativeBridge.nativeImportChunk(offset, chunk.bytes))
                                if (chunk.done) break
                            }
                            transfer.offset
                        } finally {
                            transfer.close(false)
                        }
                    } catch (_: Exception) {
                        0
                    }
                    val updated = NativeBridge.nativeSafImportResult(if (total > 0) 0 else 2, total)
                    runOnUiThread {
                        if (!isFinishing && !isDestroyed) {
                            applyEncoded(updated, "saf_import_done")
                        }
                    }
                }
            }
            REQ_SAF_EXPORT -> {
                safInFlight = false
                if (resultCode != RESULT_OK) {
                    applyEncoded(NativeBridge.nativeSafExportResult(1, null), "saf_export_cancel")
                    return
                }
                val uri = data?.data
                ioWorker.execute {
                    val ok = try {
                        require(uri != null && uri.scheme == "content")
                        var chunk = NativeBridge.nativeExportChunk(0) ?: throw java.io.IOException()
                        require(chunk.isNotEmpty())
                        val output = contentResolver.openOutputStream(uri, "wt") ?: throw java.io.IOException()
                        val transfer = SnapshotTransfer(MAX_ARCHIVE_BYTES, output = output)
                        try {
                            while (chunk.isNotEmpty()) {
                                val offset = transfer.write(transfer.offset, chunk)
                                chunk = NativeBridge.nativeExportChunk(offset) ?: throw java.io.IOException()
                            }
                            transfer.close(true)
                            true
                        } catch (error: Exception) {
                            runCatching { transfer.close(false) }
                            runCatching { DocumentsContract.deleteDocument(contentResolver, uri) }
                            throw error
                        }
                    } catch (_: Exception) {
                        false
                    }
                    val updated = if (ok) {
                        NativeBridge.nativeSafExportResult(0, uri?.lastPathSegment)
                    } else {
                        NativeBridge.nativeSafExportResult(2, null)
                    }
                    runOnUiThread {
                        if (!isFinishing && !isDestroyed) {
                            applyEncoded(updated, "saf_export_done")
                        }
                    }
                }
            }
            REQ_INSTALL_PACKAGES -> {
                if (hostReady) {
                    val granted = AppUpdateInstaller.canInstallPackages(this)
                    applyEncoded(
                        NativeBridge.nativeUpdateInstallPermissionResult(granted),
                        "update_perm_res",
                    )
                }
            }
        }
    }

    private fun cancelPendingCameraStart() {
        pendingCameraStartGen = 0L
        pendingCameraFallback?.let { mainHandler.removeCallbacks(it) }
        pendingCameraFallback = null
    }

    fun handleQrEffect(effect: Int, generation: Long) {
        when (effect) {
            QR_EFFECT_CHECK_PERMISSION -> {
                val granted = checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
                val state = if (granted) 0 else 2
                applyEncoded(NativeBridge.nativeQrPermissionChecked(generation, state), "qr_perm_check")
            }
            QR_EFFECT_REQUEST_PERMISSION -> {
                pendingQrPermissionGen = generation
                requestPermissions(arrayOf(Manifest.permission.CAMERA), REQ_CAMERA_PERMISSION)
            }
            QR_EFFECT_START_CAMERA -> {
                cancelPendingCameraStart()
                if (qrPreviewView.isAvailable && previewSurface != null) {
                    startQrCameraWithSurface(generation)
                } else {
                    pendingCameraStartGen = generation
                    val fallback = Runnable {
                        if (pendingCameraStartGen == generation && !isFinishing && !isDestroyed) {
                            cancelPendingCameraStart()
                            startQrCameraWithSurface(generation)
                        }
                    }
                    pendingCameraFallback = fallback
                    mainHandler.postDelayed(fallback, 500L)
                }
            }
            QR_EFFECT_STOP_CAMERA -> {
                cancelPendingCameraStart()
                qrCamera.stop(generation) { gen, ok ->
                    if (!isFinishing && !isDestroyed) {
                        applyEncoded(NativeBridge.nativeQrCameraStopped(gen, ok), "qr_stopped")
                    } else {
                        Thread { NativeBridge.nativeQrCameraStopped(gen, ok) }.start()
                    }
                }
            }
        }
    }

    private fun startQrCameraWithSurface(generation: Long) {
        qrCamera.start(
            context = applicationContext,
            generation = generation,
            previewSurface = previewSurface,
            onFrame = { gen, luma, w, h, stride ->
                val updated = NativeBridge.nativeQrFrame(gen, luma, w, h, stride)
                if (updated != null) {
                    runOnUiThread {
                        if (!isFinishing && !isDestroyed) {
                            applyEncoded(updated, "qr_decoded")
                        }
                    }
                }
            },
            onError = { gen ->
                val updated = NativeBridge.nativeQrCameraError(gen)
                runOnUiThread {
                    if (!isFinishing && !isDestroyed) {
                        applyEncoded(updated, "qr_camera_err")
                    }
                }
            },
        )
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == REQ_CAMERA_PERMISSION && pendingQrPermissionGen != 0L) {
            val gen = pendingQrPermissionGen
            pendingQrPermissionGen = 0L
            val granted = grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED
            applyEncoded(NativeBridge.nativeQrPermissionResult(gen, granted), "qr_perm_res")
        }
    }

    companion object {
        @Volatile
        internal var probeDirectory: File? = null
        private const val TAG = "ZeDoneAndroid"
        private const val MAX_ARCHIVE_BYTES = 128 * 1024 * 1024
        private const val SAF_KIND_FOLDER = 0
        private const val SAF_KIND_IMPORT = 1
        private const val SAF_KIND_EXPORT = 2
        private const val QR_EFFECT_CHECK_PERMISSION = 0
        private const val QR_EFFECT_REQUEST_PERMISSION = 1
        private const val QR_EFFECT_START_CAMERA = 2
        private const val QR_EFFECT_STOP_CAMERA = 3
        private const val REQ_SAF_FOLDER = 9101
        private const val REQ_SAF_IMPORT = 9102
        private const val REQ_SAF_EXPORT = 9103
        private const val REQ_CAMERA_PERMISSION = 9104
        private const val REQ_INSTALL_PACKAGES = 9105
    }
}
