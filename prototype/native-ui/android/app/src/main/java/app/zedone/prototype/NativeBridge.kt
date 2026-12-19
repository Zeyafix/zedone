package app.zedone.prototype

object NativeBridge {
    init {
        System.loadLibrary("zedone_native_android")
    }

    external fun nativeOpen(dataDir: String, workload: Int, archive: ByteArray?): Long
    external fun nativeClose(handle: Long)
    external fun nativeSetViewport(handle: Long, widthDp: Float, heightDp: Float): ByteArray?
    external fun nativeRenderIfDirty(handle: Long): ByteArray?
    external fun nativeRenderForce(handle: Long): ByteArray
    external fun nativeScroll(handle: Long, dxDp: Float, dyDp: Float, xDp: Float, yDp: Float): ByteArray?
    external fun nativeTap(handle: Long, xDp: Float, yDp: Float): ByteArray?
    external fun nativeInvokeNode(handle: Long, nodeId: Int): ByteArray?
    external fun nativeFocusMove(handle: Long, forward: Boolean): ByteArray?
    external fun nativeActivateFocused(handle: Long): ByteArray?
    external fun nativeSetTheme(handle: Long, dark: Boolean): ByteArray?
    external fun nativeEditorTextChanged(handle: Long, field: Int, text: String): ByteArray?
    external fun nativeEditorUndo(handle: Long): ByteArray?
    external fun nativeEditorRedo(handle: Long): ByteArray?
    external fun nativeEditorSave(handle: Long): ByteArray?
    external fun nativeEditorCancel(handle: Long): ByteArray?
    external fun nativeOnBackground(handle: Long)
    external fun nativeOnResume(handle: Long): ByteArray?
}
