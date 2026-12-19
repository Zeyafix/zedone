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

        stage = "back-discard-warning-and-close"
        main {
            val warned = NativeBridge.nativeBackPressed()
            check(warned != null) { "Back did not trigger discard warning on dirty editor" }
            activity.applyEncoded(warned, "probe_back_warn")
        }
        snap = snapshot()
        check(snap.getBoolean("editor_open")) { "Dirty editor closed without discard warning" }
        check(snap.getBoolean("editor_discard_warning")) { "Expected discard warning on dirty editor" }
        check(snap.getString("editor_title") == draftTitle) { "Discard warning lost unsaved title" }

        clickSemantic(activity, "Отбросить изменения")
        snap = snapshot()
        check(!snap.getBoolean("editor_open")) { "Confirm discard did not close editor" }

        stage = "workspace-225-flows-on-android"
        clickSemantic(activity, "Создать колонку")
        snap = snapshot()
        check(snap.getString("modal") == "prompt") { "Create column prompt did not open" }
        main {
            check(activity.titleEdit.visibility == android.view.View.VISIBLE)
            check(activity.descEdit.visibility != android.view.View.VISIBLE)
            activity.titleEdit.setText("Готово")
        }
        clickSemantic(activity, "Создать")
        snap = snapshot()
        check(snap.getInt("column_count") >= 2) { "Column was not created" }

        clickSemantic(activity, "Создать карточку в колонке «Готово»")
        main {
            check(activity.titleEdit.visibility == android.view.View.VISIBLE)
            check(activity.descEdit.visibility == android.view.View.VISIBLE)
            activity.titleEdit.setText("Карточка 225")
            activity.descEdit.setText("# План\n\n[Ссылка](https://example.org/app) и [Блок](javascript:alert(1))")
        }
        clickSemantic(activity, "Создать")
        snap = snapshot()
        check(snap.getInt("card_count") >= 2) { "Card 225 was not created" }

        clickSemantic(activity, "Отметить выполненной: «Карточка 225»")
        clickSemantic(activity, "Карточка 225")
        snap = snapshot()
        check(snap.getBoolean("editor_open")) { "Card 225 editor did not open" }

        clickSemantic(activity, "Просмотр Markdown")
        snap = snapshot()
        check(snap.getBoolean("editor_preview")) { "Markdown preview did not activate" }
        main {
            check(activity.titleEdit.visibility != android.view.View.VISIBLE)
            check(activity.descEdit.visibility != android.view.View.VISIBLE)
            val labels = activity.boardView.frame!!.semantics.map { it.label }
            check(labels.any { it == "Открыть ссылку: Ссылка" }) { "Safe link missing in preview: $labels" }
            check(labels.none { it.contains("Блок") }) { "Unsafe link leaked into preview: $labels" }
        }
        clickSemantic(activity, "Вернуться к редактированию")
        clickSemantic(activity, "История карточки")
        snap = snapshot()
        check(snap.getString("modal") == "history") { "History modal did not open" }
        clickSemantic(activity, "Вернуться к карточке")
        clickSemantic(activity, "Отмена")
        snap = snapshot()
        check(!snap.getBoolean("editor_open")) { "Clean editor did not close on Cancel" }

        clickSemantic(activity, "Теги пространства")
        snap = snapshot()
        check(snap.getString("screen") == "tags") { "Tags screen did not open" }
        val previousTags = snap.getInt("tag_count")
        clickSemantic(activity, "Создать тег")
        main { activity.titleEdit.setText("Важно ${UUID.randomUUID()}") }
        clickSemantic(activity, "Создать")
        snap = snapshot()
        check(snap.getInt("tag_count") == previousTags + 1) { "Tag was not created" }
        clickSemantic(activity, "Закрыть теги")

        clickSemantic(activity, "Поиск карточек")
        snap = snapshot()
        check(snap.getString("screen") == "search") { "Search screen did not open" }
        main { activity.titleEdit.setText("План") }
        clickSemantic(activity, "Найти карточки")
        val searchHitFound = main {
            activity.boardView.frame!!.semantics.any { it.label == "Открыть из поиска: Карточка 225" }
        }
        check(searchHitFound) { "Search did not find Card 225 by Cyrillic Markdown text" }
        clickSemantic(activity, "Закрыть поиск")

        main {
            activity.applyEncoded(NativeBridge.nativeScroll(320f, 0f, 200f, 400f), "probe_scroll_col2")
        }
        clickSemantic(activity, "В корзину: «Карточка 225»")
        snap = snapshot()
        check(snap.getString("modal") == "confirm") { "Trash confirm modal did not open" }
        clickSemantic(activity, "В корзину")
        snap = snapshot()
        check(snap.getInt("trashed_card_count") >= 1) { "Card 225 not moved to trash" }

        clickSemantic(activity, "Корзина пространства")
        clickSemantic(activity, "Восстановить карточку «Карточка 225»")
        snap = snapshot()
        check(snap.getInt("trashed_card_count") == 0) { "Card 225 was not restored from trash" }
        clickSemantic(activity, "Закрыть корзину")

        clickSemantic(activity, "Масштаб шрифта:")
        snap = snapshot()
        check(snap.getInt("font_scale_pct") != 100) { "Font scale did not change: ${snap.getInt("font_scale_pct")}" }
        main { activity.applyEncoded(NativeBridge.nativeSetFontScale(1.0f), "reset_scale") }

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

        stage = "native-connections"
        clickSemantic(activity, "Доступ, устройства и конфликты")
        check(snapshot().getString("screen") == "connections")
        clickSemantic(activity, "Устройства и сопряжение")
        clickSemantic(activity, "Ввести адрес и код")
        check(snapshot().getString("modal") == "prompt")
        main {
            check(activity.descEdit.transformationMethod is android.text.method.PasswordTransformationMethod)
            activity.descEdit.setText("private-test-code")
            check(activity.boardView.frame!!.semantics.none { it.value.contains("private-test-code") })
        }
        clickSemantic(activity, "Отмена")
        main { check(activity.descEdit.text.isEmpty()) }
        clickSemantic(activity, "Назад")
        clickSemantic(activity, "Ключи доступа")
        clickSemantic(activity, "Выдать ключ")
        clickSemantic(activity, "Назад")
        clickSemantic(activity, "Конфликты")
        clickSemantic(activity, "Назад")
        clickSemantic(activity, "Назад")
        check(snapshot().getString("screen") != "connections")

        stage = "qr-negative-cases"
        main { activity.applyEncoded(NativeBridge.nativeQrPermissionChecked(999L, 1), "qr_stale") }
        snap = snapshot()
        check(snap.getString("qr_phase") == "idle") { "Stale QR callback changed phase" }

        clickSemantic(activity, "Доступ, устройства и конфликты")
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
