package app.zedone.prototype

import android.app.Activity
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.util.Log
import android.util.TypedValue
import android.view.FrameMetrics
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.Window
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import java.io.File
import kotlin.math.max
import kotlin.math.roundToInt

class MainActivity : Activity() {
    private var nativeHandle: Long = 0L
    private lateinit var rootContainer: FrameLayout
    private lateinit var boardView: BoardCanvasView
    private lateinit var titleEdit: EditText
    private lateinit var descEdit: EditText

    private var density = 1f
    private var lastAppliedRevision = -1L
    private var lastAppliedCardId: String? = null
    private var suppressingTextEvents = false
    private var insetTopPx = 0
    private var insetBottomPx = 0

    private var totalFrames = 0L
    private var missedFrames = 0L
    private var maxFrameUs = 0L
    private val frameListener = Window.OnFrameMetricsAvailableListener { _, metrics, _ ->
        val totalUs = metrics.getMetric(FrameMetrics.TOTAL_DURATION) / 1000L
        totalFrames += 1L
        if (totalUs > 16_667L) missedFrames += 1L
        if (totalUs > maxFrameUs) maxFrameUs = totalUs
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val createStartNs = System.nanoTime()
        density = resources.displayMetrics.density

        val configFile = File(filesDir, "launch-config.txt")
        val configMap = if (configFile.isFile) {
            configFile.readLines().mapNotNull { line ->
                val parts = line.split("=", limit = 2)
                if (parts.size == 2) parts[0].trim() to parts[1].trim() else null
            }.toMap()
        } else {
            emptyMap()
        }
        val workloadName = intent.getStringExtra("workload") ?: configMap["workload"] ?: "k1"
        val workloadCode = if (workloadName == "small") 0 else 1
        val reset = intent.getBooleanExtra("reset", false) || configMap["reset"] == "true"
        val archivePath = intent.getStringExtra("archive") ?: configMap["archive"]
        val initialTheme = intent.getStringExtra("theme") ?: configMap["theme"]

        val dataDir = File(filesDir, "prototype-$workloadName")
        if (reset && dataDir.exists()) {
            dataDir.deleteRecursively()
        }

        rootContainer = FrameLayout(this)
        rootContainer.setBackgroundColor(if (initialTheme == "dark") 0xFF111514.toInt() else 0xFFE4E8E6.toInt())
        boardView = BoardCanvasView(
            context = this,
            onTap = { x, y -> if (nativeHandle != 0L) applyEncoded(NativeBridge.nativeTap(nativeHandle, x, y), "tap") },
            onScroll = { dx, dy, x, y -> if (nativeHandle != 0L) applyEncoded(NativeBridge.nativeScroll(nativeHandle, dx, dy, x, y), "scroll", isScrollStep = true) },
            onScrollEnd = {
                boardView.frame?.let { logFrame(it, "scroll_end") }
            },
            onInvokeNode = { id -> if (nativeHandle != 0L) applyEncoded(NativeBridge.nativeInvokeNode(nativeHandle, id), "a11y_invoke") },
            onViewportChanged = { w, h -> if (nativeHandle != 0L) applyEncoded(NativeBridge.nativeSetViewport(nativeHandle, w, h), "viewport") },
        )
        rootContainer.addView(
            boardView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT,
            ),
        )

        titleEdit = createNativeEditText(multiline = false, label = "Заголовок") { text ->
            if (nativeHandle != 0L) applyEncoded(NativeBridge.nativeEditorTextChanged(nativeHandle, 0, text), "title_input")
        }
        descEdit = createNativeEditText(multiline = true, label = "Описание") { text ->
            if (nativeHandle != 0L) applyEncoded(NativeBridge.nativeEditorTextChanged(nativeHandle, 1, text), "desc_input")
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
            insetTopPx = top
            insetBottomPx = bottom
            view.setPadding(0, top, 0, bottom)
            insets
        }

        setContentView(rootContainer)
        window.addOnFrameMetricsAvailableListener(frameListener, Handler(Looper.getMainLooper()))

        Thread {
            val archiveBytes = archivePath?.let { File(it) }?.takeIf { it.isFile }?.readBytes()
            val handle = NativeBridge.nativeOpen(dataDir.absolutePath, workloadCode, archiveBytes)
            val openMs = (System.nanoTime() - createStartNs) / 1_000_000.0
            runOnUiThread {
                if (isFinishing || isDestroyed) {
                    if (handle != 0L) NativeBridge.nativeClose(handle)
                    return@runOnUiThread
                }
                nativeHandle = handle
                Log.i(TAG, "open workload=$workloadName open_ms=${"%.2f".format(openMs)} handle_ok=${handle != 0L}")
                if (handle == 0L) return@runOnUiThread
                val wDp = if (boardView.width > 0) boardView.width / density else resources.displayMetrics.widthPixels / density
                val hDp = if (boardView.height > 0) boardView.height / density else resources.displayMetrics.heightPixels / density
                NativeBridge.nativeSetViewport(handle, wDp, hDp)
                if (initialTheme == "dark") {
                    applyEncoded(NativeBridge.nativeSetTheme(handle, true), "init_theme")
                } else {
                    applyEncoded(NativeBridge.nativeRenderForce(handle), "init_render")
                }
                val readyMs = (System.nanoTime() - createStartNs) / 1_000_000.0
                Log.i(TAG, "ready workload=$workloadName ready_ms=${"%.2f".format(readyMs)}")
            }
        }.start()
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

    private fun applyEncoded(bytes: ByteArray?, reason: String, isScrollStep: Boolean = false) {
        if (bytes == null) return
        val decoded = FrameDecoder.decode(bytes)
        boardView.applyFrame(decoded, announceAccessibility = !isScrollStep)
        if (!isScrollStep) {
            syncSystemBars(decoded)
            syncEditorOverlay(decoded)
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
                "last_cmd=${decoded.lastCommand} last_cmd_us=${decoded.lastCommandUs} " +
                "metrics_frames=$totalFrames metrics_missed=$missedFrames metrics_max_us=$maxFrameUs",
        )
    }

    private fun syncSystemBars(frame: DecodedFrame) {
        @Suppress("DEPRECATION")
        window.statusBarColor = frame.canvasArgb
        @Suppress("DEPRECATION")
        window.navigationBarColor = frame.canvasArgb
    }

    private fun syncEditorOverlay(frame: DecodedFrame) {
        val editor = frame.editor
        if (editor == null) {
            if (titleEdit.visibility == View.VISIBLE || descEdit.visibility == View.VISIBLE) {
                titleEdit.visibility = View.GONE
                descEdit.visibility = View.GONE
                lastAppliedCardId = null
                lastAppliedRevision = -1L
                val imm = getSystemService(INPUT_METHOD_SERVICE) as? InputMethodManager
                imm?.hideSoftInputFromWindow(rootContainer.windowToken, 0)
            }
            return
        }

        positionEditText(titleEdit, editor.titleX, editor.titleY, editor.titleW, editor.titleH, frame)
        positionEditText(descEdit, editor.descX, editor.descY, editor.descW, editor.descH, frame)

        val needSync = lastAppliedCardId != editor.cardId || lastAppliedRevision != editor.textSyncRevision
        if (needSync) {
            suppressingTextEvents = true
            try {
                if (titleEdit.text.toString() != editor.title) {
                    titleEdit.setText(editor.title)
                    titleEdit.setSelection(titleEdit.text.length)
                }
                if (descEdit.text.toString() != editor.description) {
                    descEdit.setText(editor.description)
                    descEdit.setSelection(descEdit.text.length)
                }
            } finally {
                suppressingTextEvents = false
            }
            lastAppliedCardId = editor.cardId
            lastAppliedRevision = editor.textSyncRevision
        }
    }

    private fun positionEditText(
        edit: EditText,
        xDp: Float,
        yDp: Float,
        wDp: Float,
        hDp: Float,
        frame: DecodedFrame,
    ) {
        val left = (xDp * density).roundToInt()
        val top = (yDp * density).roundToInt()
        val width = max(1, (wDp * density).roundToInt())
        val height = max(1, (hDp * density).roundToInt())
        val lp = (edit.layoutParams as? FrameLayout.LayoutParams)
            ?: FrameLayout.LayoutParams(width, height)
        if (lp.width != width || lp.height != height || lp.leftMargin != left || lp.topMargin != top) {
            lp.width = width
            lp.height = height
            lp.leftMargin = left
            lp.topMargin = top
            edit.layoutParams = lp
        }
        edit.setTextColor(frame.inkArgb)
        edit.setHintTextColor(frame.mutedArgb)
        if (edit.visibility != View.VISIBLE) {
            edit.visibility = View.VISIBLE
        }
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (nativeHandle != 0L) {
            if (event.isCtrlPressed && keyCode == KeyEvent.KEYCODE_Z) {
                if (event.isShiftPressed) {
                    applyEncoded(NativeBridge.nativeEditorRedo(nativeHandle), "key_redo")
                } else {
                    applyEncoded(NativeBridge.nativeEditorUndo(nativeHandle), "key_undo")
                }
                return true
            }
            if (event.isCtrlPressed && keyCode == KeyEvent.KEYCODE_Y) {
                applyEncoded(NativeBridge.nativeEditorRedo(nativeHandle), "key_redo")
                return true
            }
            if (keyCode == KeyEvent.KEYCODE_TAB && boardView.frame?.editor == null) {
                applyEncoded(NativeBridge.nativeFocusMove(nativeHandle, !event.isShiftPressed), "key_tab")
                return true
            }
            if (keyCode == KeyEvent.KEYCODE_ENTER && boardView.frame?.editor == null) {
                applyEncoded(NativeBridge.nativeActivateFocused(nativeHandle), "key_activate")
                return true
            }
            if (keyCode == KeyEvent.KEYCODE_ESCAPE && boardView.frame?.editor != null) {
                applyEncoded(NativeBridge.nativeEditorCancel(nativeHandle), "key_escape")
                return true
            }
        }
        return super.onKeyDown(keyCode, event)
    }

    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        if (nativeHandle != 0L && boardView.frame?.editor != null) {
            applyEncoded(NativeBridge.nativeEditorCancel(nativeHandle), "back_cancel")
            return
        }
        super.onBackPressed()
    }

    override fun onPause() {
        super.onPause()
        if (nativeHandle != 0L) {
            NativeBridge.nativeOnBackground(nativeHandle)
            Log.i(TAG, "lifecycle onPause draft_persisted=true")
        }
    }

    override fun onResume() {
        super.onResume()
        if (nativeHandle != 0L) {
            applyEncoded(NativeBridge.nativeOnResume(nativeHandle), "resume")
            val idleCheck = NativeBridge.nativeRenderIfDirty(nativeHandle)
            Log.i(TAG, "lifecycle onResume idle_redraw=${idleCheck != null}")
        }
    }

    override fun onDestroy() {
        window.removeOnFrameMetricsAvailableListener(frameListener)
        if (nativeHandle != 0L) {
            NativeBridge.nativeClose(nativeHandle)
            nativeHandle = 0L
        }
        super.onDestroy()
    }

    companion object {
        private const val TAG = "ZeDoneNative"
    }
}
