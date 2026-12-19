package app.zedone.local

import android.app.Activity
import android.app.Instrumentation
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import org.json.JSONObject
import java.security.MessageDigest
import java.util.UUID

fun verifyNativeHost(instrumentation: Instrumentation) {
    fun <T> main(work: () -> T): T {
        var out: Result<T>? = null
        instrumentation.runOnMainSync { out = runCatching(work) }
        return out!!.getOrThrow()
    }

    fun waitForFrame(activity: MainActivity) {
        val deadline = SystemClock.uptimeMillis() + 10_000L
        while (SystemClock.uptimeMillis() < deadline) {
            if (main { activity.boardView.frame != null }) return
            SystemClock.sleep(25L)
        }
        error("Frame did not arrive in time")
    }

    fun snapshot(): JSONObject = JSONObject(NativeBridge.nativeDebugSnapshot())

    fun clickSemantic(activity: MainActivity, labelPrefix: String) {
        val clicked = main {
            val frame = activity.boardView.frame ?: return@main false
            val node = frame.semantics.firstOrNull { it.clickable && it.label.startsWith(labelPrefix) }
                ?: return@main false
            activity.boardView.accessibilityNodeProvider.performAction(
                node.id,
                AccessibilityNodeInfo.ACTION_CLICK,
                null,
            )
        }
        check(clicked) { "TalkBack node not found or failed click: $labelPrefix" }
    }

    val result = Bundle()
    var stage = "launch"
    try {
        var activity = instrumentation.startActivitySync(
            Intent(instrumentation.targetContext, MainActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
            },
        ) as MainActivity
        waitForFrame(activity)

        stage = "bootstrap-and-board"
        var snap = snapshot()
        if (snap.getString("view_state") == "unconfigured") {
            clickSemantic(activity, "Создать администратора")
            snap = snapshot()
        }
        check(snap.getString("view_state") == "board") { "Expected board view, got ${snap.getString("view_state")}" }

        if (snap.getInt("space_count") == 0) {
            clickSemantic(activity, "Создать пространство")
            snap = snapshot()
        }
        check(snap.getInt("space_count") >= 1) { "Expected at least one space" }

        if (snap.getInt("card_count") == 0) {
            val spaceId = "1".repeat(32)
            val colId = "2".repeat(32)
            val cardId = "3".repeat(32)
            NativeBridge.nativeDebugExecuteCommand(
                "space.create",
                """{"id":[1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1],"operation":"space.create","parameters":{"space":"$spaceId","name":"AndroidTest"}}""",
            )
            NativeBridge.nativeDebugExecuteCommand(
                "column.create",
                """{"id":[2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2],"operation":"column.create","parameters":{"space":"$spaceId","column":"$colId","name":"Входящие"}}""",
            )
            NativeBridge.nativeDebugExecuteCommand(
                "card.create",
                """{"id":[3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3],"operation":"card.create","parameters":{"space":"$spaceId","column":"$colId","card":"$cardId","title":"Тестовая карточка","description":"Начальный текст"}}""",
            )
            main { activity.applyEncoded(NativeBridge.nativeRenderForce(), "probe_seed") }
            snap = snapshot()
            if (snap.getInt("card_count") == 0) {
                clickSemantic(activity, "Пространство: AndroidTest")
                snap = snapshot()
            }
        }
        check(snap.getInt("card_count") >= 1) { "Expected seeded card on board" }

        stage = "talkback-open-and-edit"
        val cardLabel = main {
            activity.boardView.frame!!.semantics.first { it.role == 5 && it.clickable }.label
        }
        clickSemantic(activity, cardLabel)
        snap = snapshot()
        check(snap.getBoolean("editor_open")) { "Editor did not open via TalkBack click" }

        stage = "ime-text-undo-redo-clipboard"
        val draftTitle = "Кириллица 🚀 Черновик"
        val draftBody = "Строка 1\nСтрока 2 с эмодзи 🎯"
        main {
            activity.titleEdit.setText(draftTitle)
            activity.descEdit.setText(draftBody)
        }
        snap = snapshot()
        check(snap.getString("editor_title") == draftTitle) { "Title mismatch" }
        check(snap.getString("editor_description") == draftBody) { "Description mismatch" }
        check(snap.getBoolean("editor_dirty")) { "Editor should be dirty" }

        clickSemantic(activity, "Копировать текст карточки")
        SystemClock.sleep(100L)
        val clipText = main {
            val cm = instrumentation.targetContext.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            cm.primaryClip?.getItemAt(0)?.text?.toString()
        }
        check(clipText == "$draftTitle\n$draftBody") { "Clipboard mismatch: $clipText" }

        clickSemantic(activity, "Назад")
        snap = snapshot()
        check(snap.getString("editor_description") != draftBody) { "Undo did not revert description" }
        clickSemantic(activity, "Повтор")
        snap = snapshot()
        check(snap.getString("editor_description") == draftBody) { "Redo did not restore description" }

        stage = "activity-recreate-no-duplicate-commands"
        val cmdBeforeRecreate = snap.getLong("command_count")
        val recreateMonitor = instrumentation.addMonitor(MainActivity::class.java.name, null, false)
        val recreated: MainActivity
        try {
            main { activity.recreate() }
            recreated = (recreateMonitor.waitForActivityWithTimeout(10_000L) as? MainActivity)
                ?: error("Recreated Activity missing")
        } finally {
            instrumentation.removeMonitor(recreateMonitor)
        }
        waitForFrame(recreated)
        activity = recreated
        snap = snapshot()
        check(NativeBridge.currentActivity() === activity) { "NativeBridge did not update active Activity" }
        check(snap.getBoolean("editor_open")) { "Editor lost across Activity.recreate" }
        check(snap.getString("editor_title") == draftTitle) { "Draft title lost across Activity.recreate" }
        check(snap.getString("editor_description") == draftBody) { "Draft body lost across Activity.recreate" }
        check(snap.getLong("command_count") == cmdBeforeRecreate) {
            "Commands duplicated during recreate: $cmdBeforeRecreate -> ${snap.getLong("command_count")}"
        }

        stage = "background-and-cold-process-recreation"
        main { NativeBridge.nativeOnBackground() }
        val cmdBeforeResume = snapshot().getLong("command_count")
        main { activity.applyEncoded(NativeBridge.nativeOnResume(), "probe_resume") }
        check(snapshot().getLong("command_count") == cmdBeforeResume) {
            "Background/resume issued duplicate commands"
        }

        main { NativeBridge.nativeOnBackground() }
        NativeBridge.nativeDebugResetHost()
        val coldMonitor = instrumentation.addMonitor(MainActivity::class.java.name, null, false)
        val coldActivity: MainActivity
        try {
            main { activity.recreate() }
            coldActivity = (coldMonitor.waitForActivityWithTimeout(10_000L) as? MainActivity)
                ?: error("Cold recreated Activity missing")
        } finally {
            instrumentation.removeMonitor(coldMonitor)
        }
        waitForFrame(coldActivity)
        activity = coldActivity
        snap = snapshot()
        check(snap.getBoolean("editor_open")) { "Draft was not restored after full host recreation" }
        check(snap.getString("editor_title") == draftTitle) { "Restored draft title mismatch: ${snap.getString("editor_title")}" }
        check(snap.getString("editor_description") == draftBody) { "Restored draft body mismatch" }

        stage = "back-dismisses-editor"
        main {
            val updated = NativeBridge.nativeBackPressed()
            check(updated != null) { "Back did not consume open editor" }
            activity.applyEncoded(updated, "probe_back")
        }
        snap = snapshot()
        check(!snap.getBoolean("editor_open")) { "Back did not close editor" }

        stage = "saf-cancel-and-invalid-archive"
        main {
            activity.applyEncoded(NativeBridge.nativeSafFolderResult(1, null), "saf_folder_cancel")
            activity.applyEncoded(NativeBridge.nativeSafImportResult(1, null), "saf_import_cancel")
            activity.applyEncoded(NativeBridge.nativeSafImportResult(0, "invalid".toByteArray()), "saf_import_bad")
            activity.applyEncoded(NativeBridge.nativeSafExportResult(1, null), "saf_export_cancel")
        }
        snap = snapshot()
        check(snap.getString("view_state") == "board") { "SAF negative cases corrupted board state" }

        stage = "jni-keystore-roundtrip"
        val ns = MessageDigest.getInstance("SHA-256")
            .digest(UUID.randomUUID().toString().toByteArray())
            .joinToString("") { "%02x".format(it) }
        val payload = ByteArray(64) { (it * 3 + 5).toByte() }
        try {
            check(NativeBridge.hostSecretAccess("load", ns, ProtectedSecrets.SLOT, null).contentEquals(byteArrayOf(1)))
            check(NativeBridge.hostSecretAccess("create", ns, ProtectedSecrets.SLOT, payload.clone()).contentEquals(byteArrayOf(0)))
            check(NativeBridge.hostSecretAccess("create", ns, ProtectedSecrets.SLOT, payload.clone()).contentEquals(byteArrayOf(2)))
            val loaded = NativeBridge.hostSecretAccess("load", ns, ProtectedSecrets.SLOT, null)
            check(loaded.size == 65 && loaded[0] == 0.toByte() && loaded.copyOfRange(1, 65).contentEquals(payload))
            check(NativeBridge.hostSecretAccess("remove", ns, ProtectedSecrets.SLOT, null).contentEquals(byteArrayOf(0)))
            check(NativeBridge.hostSecretAccess("load", ns, ProtectedSecrets.SLOT, null).contentEquals(byteArrayOf(1)))
        } finally {
            runCatching { NativeBridge.hostSecretAccess("remove", ns, ProtectedSecrets.SLOT, null) }
        }

        stage = "qr-negative-cases"
        main { activity.applyEncoded(NativeBridge.nativeQrPermissionChecked(999L, 1), "qr_stale") }
        snap = snapshot()
        check(snap.getString("qr_phase") == "idle") { "Stale QR callback changed phase" }

        clickSemantic(activity, "Сканировать QR")
        SystemClock.sleep(150L)
        main {
            val cancelled = NativeBridge.nativeBackPressed()
            if (cancelled != null) activity.applyEncoded(cancelled, "qr_back_cancel")
        }
        SystemClock.sleep(250L)
        snap = snapshot()
        check(snap.getString("qr_phase") == "idle") { "QR cancel via Back did not return to idle: ${snap.getString("qr_phase")}" }

        main { activity.applyEncoded(NativeBridge.nativeQrPermissionResult(999L, false), "qr_perm_deny_stale") }
        check(snapshot().getString("qr_phase") == "idle") { "Stale permission denial corrupted phase" }

        result.putString("zedone_native_host", "passed")
        result.putLong("command_count", snap.getLong("command_count"))
        instrumentation.finish(Activity.RESULT_OK, result)
    } catch (error: Throwable) {
        result.putString("zedone_native_host", "failed")
        result.putString("stage", stage)
        result.putString("failure", error.toString())
        instrumentation.finish(Activity.RESULT_CANCELED, result)
    }
}
