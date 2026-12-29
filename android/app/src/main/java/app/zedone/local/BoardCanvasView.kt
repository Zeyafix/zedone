package app.zedone.local

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.os.Bundle
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import android.util.LruCache
import android.view.Choreographer
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeProvider
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt

data class DecodedEditor(
    val cardId: String,
    val titleX: Float,
    val titleY: Float,
    val titleW: Float,
    val titleH: Float,
    val descX: Float,
    val descY: Float,
    val descW: Float,
    val descH: Float,
    val title: String,
    val description: String,
    val textSyncRevision: Long,
    val canUndo: Boolean,
    val canRedo: Boolean,
    val dirty: Boolean,
    val hasSecondary: Boolean,
    val readOnlyPreview: Boolean,
)

data class DecodedQrOverlay(
    val previewX: Float,
    val previewY: Float,
    val previewW: Float,
    val previewH: Float,
    val phase: Int,
    val blocked: Boolean,
    val message: String,
)

sealed class DecodedCommand {
    data class FillRect(
        val x: Float,
        val y: Float,
        val w: Float,
        val h: Float,
        val argb: Int,
        val radius: Float,
    ) : DecodedCommand()

    data class StrokeRect(
        val x: Float,
        val y: Float,
        val w: Float,
        val h: Float,
        val argb: Int,
        val width: Float,
        val radius: Float,
    ) : DecodedCommand()

    data class Text(
        val x: Float,
        val y: Float,
        val w: Float,
        val h: Float,
        val argb: Int,
        val role: Int,
        val maxLines: Int,
        val text: String,
    ) : DecodedCommand()

    data class PushClip(val x: Float, val y: Float, val w: Float, val h: Float) : DecodedCommand()
    data object PopClip : DecodedCommand()
}

data class DecodedSemantic(
    val id: Int,
    val parentId: Int,
    val role: Int,
    val focusable: Boolean,
    val focused: Boolean,
    val clickable: Boolean,
    val x: Float,
    val y: Float,
    val w: Float,
    val h: Float,
    val label: String,
    val value: String,
)

data class DecodedFrame(
    val isDark: Boolean,
    val fontScale: Float,
    val canvasArgb: Int,
    val surfaceArgb: Int,
    val inkArgb: Int,
    val mutedArgb: Int,
    val accentArgb: Int,
    val borderArgb: Int,
    val totalColumns: Int,
    val visibleColumns: Int,
    val totalCards: Int,
    val visibleCards: Int,
    val drawCommandsCount: Int,
    val semanticNodesCount: Int,
    val layoutUs: Long,
    val frameSeq: Long,
    val idleSkips: Long,
    val lastCommandUs: Long,
    val lastCommand: String,
    val editor: DecodedEditor?,
    val qrOverlay: DecodedQrOverlay?,
    val commands: List<DecodedCommand>,
    private val rawBytes: ByteArray,
    private val semanticsOffset: Int,
) {
    val semantics: List<DecodedSemantic> by lazy(LazyThreadSafetyMode.NONE) {
        FrameDecoder.decodeSemantics(rawBytes, semanticsOffset)
    }
}

object FrameDecoder {
    private fun readString(buf: ByteBuffer): String {
        val len = buf.int
        if (len <= 0) return ""
        val bytes = ByteArray(len)
        buf.get(bytes)
        return String(bytes, Charsets.UTF_8)
    }

    fun decode(raw: ByteArray): DecodedFrame {
        val buf = ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN)
        val isDark = buf.get().toInt() != 0
        val fontScale = buf.float
        val canvasArgb = buf.int
        val surfaceArgb = buf.int
        val inkArgb = buf.int
        val mutedArgb = buf.int
        val accentArgb = buf.int
        val borderArgb = buf.int

        val totalColumns = buf.int
        val visibleColumns = buf.int
        val totalCards = buf.int
        val visibleCards = buf.int
        val drawCommandsCount = buf.int
        val semanticNodesCount = buf.int
        val layoutUs = buf.long
        val frameSeq = buf.long
        val idleSkips = buf.long
        val lastCommandUs = buf.long
        val lastCommand = readString(buf)

        val hasEditor = buf.get().toInt() != 0
        val editor = if (hasEditor) {
            val cardId = readString(buf)
            val tx = buf.float
            val ty = buf.float
            val tw = buf.float
            val th = buf.float
            val dx = buf.float
            val dy = buf.float
            val dw = buf.float
            val dh = buf.float
            val title = readString(buf)
            val description = readString(buf)
            val rev = buf.long
            val flags = buf.get().toInt() and 0xff
            DecodedEditor(
                cardId = cardId,
                titleX = tx,
                titleY = ty,
                titleW = tw,
                titleH = th,
                descX = dx,
                descY = dy,
                descW = dw,
                descH = dh,
                title = title,
                description = description,
                textSyncRevision = rev,
                canUndo = (flags and 1) != 0,
                canRedo = (flags and 2) != 0,
                dirty = (flags and 4) != 0,
                hasSecondary = (flags and 8) != 0,
                readOnlyPreview = (flags and 16) != 0,
            )
        } else {
            null
        }

        val hasQr = buf.get().toInt() != 0
        val qrOverlay = if (hasQr) {
            val px = buf.float
            val py = buf.float
            val pw = buf.float
            val ph = buf.float
            val phase = buf.get().toInt() and 0xff
            val blocked = buf.get().toInt() != 0
            val message = readString(buf)
            DecodedQrOverlay(
                previewX = px,
                previewY = py,
                previewW = pw,
                previewH = ph,
                phase = phase,
                blocked = blocked,
                message = message,
            )
        } else {
            null
        }

        val cmdCount = buf.int
        val commands = ArrayList<DecodedCommand>(cmdCount)
        for (i in 0 until cmdCount) {
            when (buf.get().toInt()) {
                0 -> commands.add(
                    DecodedCommand.FillRect(buf.float, buf.float, buf.float, buf.float, buf.int, buf.float),
                )
                1 -> commands.add(
                    DecodedCommand.StrokeRect(buf.float, buf.float, buf.float, buf.float, buf.int, buf.float, buf.float),
                )
                2 -> {
                    val x = buf.float
                    val y = buf.float
                    val w = buf.float
                    val h = buf.float
                    val argb = buf.int
                    val role = buf.get().toInt() and 0xff
                    val maxLines = buf.short.toInt() and 0xffff
                    val text = readString(buf)
                    commands.add(DecodedCommand.Text(x, y, w, h, argb, role, maxLines, text))
                }
                3 -> commands.add(DecodedCommand.PushClip(buf.float, buf.float, buf.float, buf.float))
                4 -> commands.add(DecodedCommand.PopClip)
            }
        }

        val semanticsOffset = buf.position()

        return DecodedFrame(
            isDark = isDark,
            fontScale = fontScale,
            canvasArgb = canvasArgb,
            surfaceArgb = surfaceArgb,
            inkArgb = inkArgb,
            mutedArgb = mutedArgb,
            accentArgb = accentArgb,
            borderArgb = borderArgb,
            totalColumns = totalColumns,
            visibleColumns = visibleColumns,
            totalCards = totalCards,
            visibleCards = visibleCards,
            drawCommandsCount = drawCommandsCount,
            semanticNodesCount = semanticNodesCount,
            layoutUs = layoutUs,
            frameSeq = frameSeq,
            idleSkips = idleSkips,
            lastCommandUs = lastCommandUs,
            lastCommand = lastCommand,
            editor = editor,
            qrOverlay = qrOverlay,
            commands = commands,
            rawBytes = raw,
            semanticsOffset = semanticsOffset,
        )
    }

    fun decodeSemantics(raw: ByteArray, offset: Int): List<DecodedSemantic> {
        val buf = ByteBuffer.wrap(raw, offset, raw.size - offset).order(ByteOrder.LITTLE_ENDIAN)
        val semCount = buf.int
        val semantics = ArrayList<DecodedSemantic>(semCount)
        for (i in 0 until semCount) {
            val id = buf.int
            val parentId = buf.int
            val role = buf.get().toInt() and 0xff
            val flags = buf.get().toInt() and 0xff
            val x = buf.float
            val y = buf.float
            val w = buf.float
            val h = buf.float
            val label = readString(buf)
            val value = readString(buf)
            semantics.add(
                DecodedSemantic(
                    id = id,
                    parentId = parentId,
                    role = role,
                    focusable = (flags and 1) != 0,
                    focused = (flags and 2) != 0,
                    clickable = (flags and 4) != 0,
                    x = x,
                    y = y,
                    w = w,
                    h = h,
                    label = label,
                    value = value,
                ),
            )
        }
        return semantics
    }
}

class BoardCanvasView(
    context: Context,
    private val onTap: (Float, Float) -> Unit,
    private val onScroll: (Float, Float, Float, Float) -> Unit,
    private val onScrollEnd: () -> Unit,
    private val onInvokeNode: (Int) -> Unit,
    private val onViewportChanged: (Float, Float) -> Unit,
) : View(context) {

    var frame: DecodedFrame? = null
        private set

    var paintCount: Long = 0
        private set

    var lastPaintUs: Long = 0
        private set

    private val density = resources.displayMetrics.density
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val rectFillPaint = Paint().apply { style = Paint.Style.FILL }
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val rectStrokePaint = Paint().apply { style = Paint.Style.STROKE }
    private val scratchRect = RectF()
    private val screenLoc = IntArray(2)
    private val fontMetrics = Paint.FontMetrics()
    private val roleAscent = FloatArray(6)
    private val roleDescent = FloatArray(6)
    private val roleEllipsisWidth = FloatArray(6)

    private var downX = 0f
    private var downY = 0f
    private var lastX = 0f
    private var lastY = 0f
    private var dragging = false
    private var pendingScrollDx = 0f
    private var pendingScrollDy = 0f
    private var pendingScrollX = 0f
    private var pendingScrollY = 0f
    private var scrollScheduled = false
    private val scrollFrameCallback = Choreographer.FrameCallback {
        scrollScheduled = false
        flushPendingScroll()
    }

    private val sansRegular = Typeface.create(Typeface.SANS_SERIF, Typeface.NORMAL)
    private val sansBold = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
    private val serifBold = Typeface.create(Typeface.SERIF, Typeface.BOLD)
    private val rolePaints = Array(6) { role ->
        TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
            typeface = when (role) {
                0 -> serifBold
                1, 2, 4 -> sansBold
                else -> sansRegular
            }
        }
    }
    private var configuredFontScalePct = -1

    private data class SingleLineKey(
        val role: Int,
        val scalePct: Int,
        val widthPx: Int,
        val text: String,
    )

    private class SingleLineEntry(
        val text: String,
        val widthPx: Float,
    )

    private data class MultiLineKey(
        val role: Int,
        val scalePct: Int,
        val widthPx: Int,
        val maxLines: Int,
        val argb: Int,
        val text: String,
    )

    private val singleLineCache = LruCache<SingleLineKey, SingleLineEntry>(512)
    private val multiLineCache = LruCache<MultiLineKey, StaticLayout>(256)
    private val deferredStrokes = ArrayList<DecodedCommand.StrokeRect>(64)
    private val deferredTexts = ArrayList<DecodedCommand.Text>(96)

    private val a11yProvider = object : AccessibilityNodeProvider() {
        override fun createAccessibilityNodeInfo(virtualViewId: Int): AccessibilityNodeInfo? {
            val current = frame ?: return null
            getLocationOnScreen(screenLoc)
            val ox = screenLoc[0]
            val oy = screenLoc[1]
            if (virtualViewId == HOST_VIEW_ID) {
                val info = AccessibilityNodeInfo.obtain(this@BoardCanvasView)
                onInitializeAccessibilityNodeInfo(info)
                info.className = "android.view.ViewGroup"
                info.contentDescription = "ZeDone"
                info.setBoundsInScreen(Rect(ox, oy, ox + width, oy + height))
                for (node in current.semantics) {
                    if (node.parentId == 0) {
                        info.addChild(this@BoardCanvasView, node.id)
                    }
                }
                return info
            }
            val node = current.semantics.firstOrNull { it.id == virtualViewId } ?: return null
            val info = AccessibilityNodeInfo.obtain(this@BoardCanvasView, virtualViewId)
            info.packageName = context.packageName
            info.className = when (node.role) {
                2 -> "android.widget.Button"
                7 -> "android.widget.EditText"
                3, 8 -> "android.widget.TextView"
                else -> "android.view.ViewGroup"
            }
            info.text = node.label
            info.contentDescription = if (node.value.isNotEmpty()) "${node.label}, ${node.value}" else node.label
            info.isVisibleToUser = true
            info.isEnabled = true
            info.isFocusable = node.focusable
            info.isFocused = node.focused
            info.isClickable = node.clickable
            if (node.clickable) {
                info.addAction(AccessibilityNodeInfo.ACTION_CLICK)
            }
            if (node.role == 0 || node.role == 4) {
                info.isScrollable = true
                info.addAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                info.addAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD)
            }
            val left = ox + (node.x * density).roundToInt()
            val top = oy + (node.y * density).roundToInt()
            val right = ox + ((node.x + node.w) * density).roundToInt()
            val bottom = oy + ((node.y + node.h) * density).roundToInt()
            info.setBoundsInParent(
                Rect(
                    (node.x * density).roundToInt(),
                    (node.y * density).roundToInt(),
                    ((node.x + node.w) * density).roundToInt(),
                    ((node.y + node.h) * density).roundToInt(),
                ),
            )
            info.setBoundsInScreen(Rect(left, top, right, bottom))
            if (node.parentId > 0) {
                info.setParent(this@BoardCanvasView, node.parentId)
            } else {
                info.setParent(this@BoardCanvasView)
            }
            for (child in current.semantics) {
                if (child.parentId == node.id && child.role != 7) {
                    info.addChild(this@BoardCanvasView, child.id)
                }
            }
            return info
        }

        override fun performAction(virtualViewId: Int, action: Int, arguments: Bundle?): Boolean {
            if (virtualViewId == HOST_VIEW_ID) {
                return performAccessibilityAction(action, arguments)
            }
            if (action == AccessibilityNodeInfo.ACTION_CLICK) {
                onInvokeNode(virtualViewId)
                return true
            }
            if (action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) {
                val node = frame?.semantics?.firstOrNull { it.id == virtualViewId }
                if (node?.role == 4) {
                    onScroll(0f, 320f, node.x + node.w * 0.5f, node.y + node.h * 0.5f)
                } else {
                    onScroll(280f, 0f, width / density * 0.5f, height / density * 0.5f)
                }
                return true
            }
            if (action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD) {
                val node = frame?.semantics?.firstOrNull { it.id == virtualViewId }
                if (node?.role == 4) {
                    onScroll(0f, -320f, node.x + node.w * 0.5f, node.y + node.h * 0.5f)
                } else {
                    onScroll(-280f, 0f, width / density * 0.5f, height / density * 0.5f)
                }
                return true
            }
            return false
        }
    }

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
    }

    override fun isOpaque(): Boolean = frame != null

    override fun getAccessibilityNodeProvider(): AccessibilityNodeProvider = a11yProvider

    fun applyFrame(next: DecodedFrame, announceAccessibility: Boolean = true) {
        frame = next
        invalidate()
        if (announceAccessibility) {
            sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED)
        }
    }

    fun notifyAccessibilityTreeChanged() {
        sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED)
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        if (w > 0 && h > 0) {
            onViewportChanged(w / density, h / density)
        }
    }

    private fun flushPendingScroll() {
        val dx = pendingScrollDx
        val dy = pendingScrollDy
        pendingScrollDx = 0f
        pendingScrollDy = 0f
        if (dx != 0f || dy != 0f) {
            onScroll(dx, dy, pendingScrollX, pendingScrollY)
        }
    }

    private fun cancelPendingScrollCallback() {
        if (scrollScheduled) {
            Choreographer.getInstance().removeFrameCallback(scrollFrameCallback)
            scrollScheduled = false
        }
    }

    override fun onDetachedFromWindow() {
        cancelPendingScrollCallback()
        pendingScrollDx = 0f
        pendingScrollDy = 0f
        super.onDetachedFromWindow()
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                cancelPendingScrollCallback()
                pendingScrollDx = 0f
                pendingScrollDy = 0f
                downX = event.x
                downY = event.y
                lastX = event.x
                lastY = event.y
                dragging = false
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val totalDx = event.x - downX
                val totalDy = event.y - downY
                if (!dragging && (abs(totalDx) > touchSlop || abs(totalDy) > touchSlop)) {
                    dragging = true
                }
                if (dragging) {
                    val stepX = (lastX - event.x) / density
                    val stepY = (lastY - event.y) / density
                    lastX = event.x
                    lastY = event.y
                    pendingScrollDx += stepX
                    pendingScrollDy += stepY
                    pendingScrollX = event.x / density
                    pendingScrollY = event.y / density
                    if (!scrollScheduled) {
                        scrollScheduled = true
                        Choreographer.getInstance().postFrameCallback(scrollFrameCallback)
                    }
                }
                return true
            }
            MotionEvent.ACTION_UP -> {
                if (!dragging) {
                    onTap(event.x / density, event.y / density)
                } else {
                    cancelPendingScrollCallback()
                    flushPendingScroll()
                    notifyAccessibilityTreeChanged()
                    onScrollEnd()
                }
                dragging = false
                return true
            }
            MotionEvent.ACTION_CANCEL -> {
                if (dragging) {
                    cancelPendingScrollCallback()
                    flushPendingScroll()
                    notifyAccessibilityTreeChanged()
                    onScrollEnd()
                }
                dragging = false
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    private fun ensureRolePaints(fontScale: Float): Int {
        val scalePct = (fontScale * 100f).roundToInt()
        if (configuredFontScalePct != scalePct) {
            for (role in 0 until rolePaints.size) {
                val paint = rolePaints[role]
                paint.textSize = roleFontDp(role) * fontScale * density
                paint.getFontMetrics(fontMetrics)
                roleAscent[role] = fontMetrics.ascent
                roleDescent[role] = fontMetrics.descent
                roleEllipsisWidth[role] = paint.measureText("\u2026")
            }
            configuredFontScalePct = scalePct
        }
        return scalePct
    }

    private fun ellipsizeSingleLine(text: String, paint: TextPaint, role: Int, widthPx: Float): SingleLineEntry {
        val fullWidth = paint.measureText(text)
        if (fullWidth <= widthPx) {
            return SingleLineEntry(text, fullWidth)
        }
        val ellipsisW = roleEllipsisWidth[role]
        val avail = (widthPx - ellipsisW).coerceAtLeast(0f)
        val count = if (avail > 0f) paint.breakText(text, true, avail, null) else 0
        val truncated = if (count > 0) text.substring(0, count) + "\u2026" else "\u2026"
        return SingleLineEntry(truncated, paint.measureText(truncated))
    }

    private fun rectsOverlap(ax: Float, ay: Float, aw: Float, ah: Float, bx: Float, by: Float, bw: Float, bh: Float): Boolean {
        return ax < bx + bw && ax + aw > bx && ay < by + bh && ay + ah > by
    }

    private fun overlapsDeferredText(x: Float, y: Float, w: Float, h: Float): Boolean {
        for (i in 0 until deferredTexts.size) {
            val t = deferredTexts[i]
            if (rectsOverlap(x, y, w, h, t.x, t.y, t.w, t.h)) return true
        }
        return false
    }

    private fun overlapsStrokeBorder(x: Float, y: Float, w: Float, h: Float): Boolean {
        for (i in 0 until deferredStrokes.size) {
            val s = deferredStrokes[i]
            val sw = max(1f, s.width)
            if (!rectsOverlap(x, y, w, h, s.x - sw, s.y - sw, s.w + sw * 2f, s.h + sw * 2f)) continue
            val strictlyInside = x >= s.x + sw && y >= s.y + sw && x + w <= s.x + s.w - sw && y + h <= s.y + s.h - sw
            if (!strictlyInside) return true
        }
        return false
    }

    private fun flushDeferred(canvas: Canvas, scalePct: Int) {
        if (deferredStrokes.isNotEmpty()) {
            for (i in 0 until deferredStrokes.size) {
                val cmd = deferredStrokes[i]
                scratchRect.set(
                    cmd.x * density,
                    cmd.y * density,
                    (cmd.x + cmd.w) * density,
                    (cmd.y + cmd.h) * density,
                )
                val sw = max(1f, cmd.width * density)
                if (cmd.radius > 0f) {
                    strokePaint.color = cmd.argb
                    strokePaint.strokeWidth = sw
                    val r = cmd.radius * density
                    canvas.drawRoundRect(scratchRect, r, r, strokePaint)
                } else {
                    rectStrokePaint.color = cmd.argb
                    rectStrokePaint.strokeWidth = sw
                    canvas.drawRect(scratchRect, rectStrokePaint)
                }
            }
            deferredStrokes.clear()
        }
        if (deferredTexts.isNotEmpty()) {
            for (i in 0 until deferredTexts.size) {
                drawTextCommand(canvas, deferredTexts[i], scalePct)
            }
            deferredTexts.clear()
        }
    }

    private fun drawTextCommand(canvas: Canvas, cmd: DecodedCommand.Text, scalePct: Int) {
        val widthPx = max(1, (cmd.w * density).toInt())
        val maxLines = max(1, cmd.maxLines)
        val paintIndex = cmd.role.coerceIn(0, rolePaints.lastIndex)
        val paint = rolePaints[paintIndex]
        if (maxLines == 1 && !cmd.text.contains('\n')) {
            val key = SingleLineKey(paintIndex, scalePct, widthPx, cmd.text)
            var entry = singleLineCache.get(key)
            if (entry == null) {
                entry = ellipsizeSingleLine(cmd.text, paint, paintIndex, widthPx.toFloat())
                singleLineCache.put(key, entry)
            }
            paint.color = cmd.argb
            val drawX = if (paintIndex == 4) {
                cmd.x * density + ((cmd.w * density - entry.widthPx) * 0.5f).coerceAtLeast(0f)
            } else {
                cmd.x * density
            }
            val baseline = if (paintIndex == 4) {
                cmd.y * density + (cmd.h * density - (roleAscent[paintIndex] + roleDescent[paintIndex])) * 0.5f
            } else {
                cmd.y * density - roleAscent[paintIndex]
            }
            canvas.drawText(entry.text, drawX, baseline, paint)
        } else {
            val key = MultiLineKey(paintIndex, scalePct, widthPx, maxLines, cmd.argb, cmd.text)
            var layout = multiLineCache.get(key)
            if (layout == null) {
                val tp = TextPaint(paint)
                tp.color = cmd.argb
                layout = StaticLayout.Builder
                    .obtain(cmd.text, 0, cmd.text.length, tp, widthPx)
                    .setAlignment(if (paintIndex == 4) Layout.Alignment.ALIGN_CENTER else Layout.Alignment.ALIGN_NORMAL)
                    .setMaxLines(maxLines)
                    .setEllipsize(TextUtils.TruncateAt.END)
                    .setIncludePad(false)
                    .build()
                multiLineCache.put(key, layout)
            }
            canvas.save()
            canvas.translate(cmd.x * density, cmd.y * density)
            canvas.clipRect(0f, 0f, cmd.w * density, cmd.h * density)
            layout.draw(canvas)
            canvas.restore()
        }
    }

    private fun strictlyInsideOpaqueFill(cmd: DecodedCommand.FillRect, parent: DecodedCommand.FillRect): Boolean {
        if (cmd.argb != parent.argb) return false
        val r = parent.radius
        val inVerticalCore = cmd.x >= parent.x + r &&
            cmd.x + cmd.w <= parent.x + parent.w - r &&
            cmd.y >= parent.y &&
            cmd.y + cmd.h <= parent.y + parent.h
        if (inVerticalCore) return true
        return cmd.x >= parent.x &&
            cmd.x + cmd.w <= parent.x + parent.w &&
            cmd.y >= parent.y + r &&
            cmd.y + cmd.h <= parent.y + parent.h - r
    }

    override fun onDraw(canvas: Canvas) {
        val current = frame ?: return
        val started = System.nanoTime()
        val scalePct = ensureRolePaints(current.fontScale)
        deferredStrokes.clear()
        deferredTexts.clear()
        var lastOpaqueFill: DecodedCommand.FillRect? = null
        for (cmd in current.commands) {
            when (cmd) {
                is DecodedCommand.FillRect -> {
                    val opaque = (cmd.argb ushr 24) == 0xFF
                    if (
                        (deferredTexts.isNotEmpty() && (!opaque || overlapsDeferredText(cmd.x, cmd.y, cmd.w, cmd.h))) ||
                        (deferredStrokes.isNotEmpty() && (!opaque || overlapsStrokeBorder(cmd.x, cmd.y, cmd.w, cmd.h)))
                    ) {
                        flushDeferred(canvas, scalePct)
                        lastOpaqueFill = null
                    }
                    if (opaque && lastOpaqueFill != null && strictlyInsideOpaqueFill(cmd, lastOpaqueFill)) {
                        continue
                    }
                    scratchRect.set(
                        cmd.x * density,
                        cmd.y * density,
                        (cmd.x + cmd.w) * density,
                        (cmd.y + cmd.h) * density,
                    )
                    if (cmd.radius > 0f) {
                        fillPaint.color = cmd.argb
                        val r = cmd.radius * density
                        canvas.drawRoundRect(scratchRect, r, r, fillPaint)
                    } else {
                        rectFillPaint.color = cmd.argb
                        canvas.drawRect(scratchRect, rectFillPaint)
                    }
                    lastOpaqueFill = if (opaque) cmd else null
                }
                is DecodedCommand.StrokeRect -> {
                    if (deferredTexts.isNotEmpty() && overlapsDeferredText(cmd.x, cmd.y, cmd.w, cmd.h)) {
                        flushDeferred(canvas, scalePct)
                        lastOpaqueFill = null
                    }
                    deferredStrokes.add(cmd)
                }
                is DecodedCommand.Text -> {
                    if (cmd.text.isEmpty()) continue
                    deferredTexts.add(cmd)
                }
                is DecodedCommand.PushClip -> {
                    flushDeferred(canvas, scalePct)
                    lastOpaqueFill = null
                    canvas.save()
                    canvas.clipRect(
                        cmd.x * density,
                        cmd.y * density,
                        (cmd.x + cmd.w) * density,
                        (cmd.y + cmd.h) * density,
                    )
                }
                DecodedCommand.PopClip -> {
                    flushDeferred(canvas, scalePct)
                    lastOpaqueFill = null
                    canvas.restore()
                }
            }
        }
        flushDeferred(canvas, scalePct)
        lastPaintUs = (System.nanoTime() - started) / 1000L
        paintCount += 1L
    }

    private fun roleFontDp(role: Int): Float = when (role) {
        0 -> 18f
        1 -> 15f
        2 -> 14f
        3 -> 13f
        4 -> 13f
        else -> 11.5f
    }
}
