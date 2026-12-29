package app.zedone.local

import android.app.Activity
import android.app.Instrumentation
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.os.Bundle
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import org.json.JSONObject
import java.security.MessageDigest
import java.util.UUID

fun verifyNativeHost(instrumentation: Instrumentation, folderProbe: String?) {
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

    fun waitFor(description: String, timeout: Long = 15000, ready: () -> Boolean) {
        val end = SystemClock.uptimeMillis() + timeout
        while (SystemClock.uptimeMillis() < end) {
            if (ready()) return
            SystemClock.sleep(50)
        }
        error("Timeout waiting for $description, status ${snapshot().optString("status_message")}")
    }

    fun hasButton(activity: MainActivity, label: String) = main {
        activity.boardView.frame!!.semantics.any { it.clickable && it.label.startsWith(label) }
    }

    fun exerciseFolder(activity: MainActivity, name: String) {
        require(name.matches(Regex("ZeDone-227-[0-9a-f]{12}")))
        val resolver = activity.contentResolver
        val previous = resolver.persistedUriPermissions.map { it.uri }.toSet()
        fun grant() = resolver.persistedUriPermissions.singleOrNull {
            it.uri !in previous && it.uri.authority == "com.android.externalstorage.documents" &&
                DocumentsContract.getTreeDocumentId(it.uri).substringAfterLast('/').substringAfterLast(':') == name
        }
        fun release() {
            val permission = checkNotNull(grant())
            resolver.releasePersistableUriPermission(
                permission.uri,
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
            )
            check(grant() == null)
        }
        val count = snapshot().getInt("space_count")
        clickSemantic(activity, "Настройки")
        clickSemantic(activity, "Резервные копии")
        clickSemantic(activity, "Папки и каталог")
        clickSemantic(activity, "Добавить папку по умолчанию")
        val location = snapshot().getString("backup_folder")
        fun openFolder() {
            repeat(8) {
                val label = main {
                    activity.boardView.frame!!.semantics.singleOrNull {
                        it.clickable && it.label.startsWith("Открыть · ") && it.label.endsWith(name)
                    }?.label
                }
                if (label != null) {
                    clickSemantic(activity, label)
                    return
                }
                main { activity.applyEncoded(NativeBridge.nativeScroll(0f, 160f, 120f, 240f), "probe_folder") }
            }
            error("Missing folder $name")
        }
        try {
            for (button in listOf("Добавить папку", "Выбрать папку заново")) {
                clickSemantic(activity, button)
                waitFor("grant for $name", 300000) {
                    grant() != null && snapshot().getString("status_message").contains(name)
                }
                openFolder()
                check(hasButton(activity, "Вернуться к папкам"))
                check(!hasButton(activity, "Повторить чтение"))
                clickSemantic(activity, "Вернуться к папкам")
                release()
                openFolder()
                check(hasButton(activity, "Выбрать папку заново"))
                check(snapshot().getInt("space_count") == count)
                check(snapshot().getString("backup_folder") == location)
            }
            clickSemantic(activity, "Вернуться к папкам")
            clickSemantic(activity, "Назад")
            clickSemantic(activity, "Назад")
        } finally {
            if (grant() != null) release()
        }
    }

    val result = Bundle()
    val directory = java.io.File(instrumentation.targetContext.cacheDir, "native-probe-${UUID.randomUUID()}")
    check(directory.mkdir())
    MainActivity.probeDirectory = directory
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
        check(snap.getString("view_state") == "unconfigured")
        val credentials = java.io.File(directory, "product/local-session.json")
        check(credentials.createNewFile())
        clickSemantic(activity, "Создать администратора")
        check(credentials.length() == 0L)
        check(hasButton(activity, "Проверить ещё раз"))
        check(credentials.delete())
        clickSemantic(activity, "Проверить ещё раз")
        clickSemantic(activity, "Создать администратора")
        snap = snapshot()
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

        if (folderProbe != null) {
            stage = "native-folder-permission-loss"
            exerciseFolder(activity, folderProbe)
            result.putString("zedone_native_folder", "passed")
        }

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
        check(snap.getBoolean("editor_dirty")) { "Restored draft must remain dirty after full host recreation" }
        check(snap.getString("editor_title") == draftTitle) { "Restored draft title mismatch: ${snap.getString("editor_title")}" }
        check(snap.getString("editor_description") == draftBody) { "Restored draft body mismatch" }
        val cmdAfterCold = snap.getLong("command_count")
        SystemClock.sleep(650L)
        snap = snapshot()
        check(snap.getBoolean("editor_open")) { "Restored draft closed unexpectedly across autosave tick" }
        check(snap.getBoolean("editor_dirty")) { "Restored draft was silently autosaved without user input" }
        check(snap.getLong("command_count") == cmdAfterCold) {
            "Restored draft issued unexpected background commands: $cmdAfterCold -> ${snap.getLong("command_count")}"
        }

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

        stage = "system-theme-and-override"
        val initialNight = main {
            (activity.resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK) ==
                android.content.res.Configuration.UI_MODE_NIGHT_YES
        }
        snap = snapshot()
        check(snap.getString("theme_preference") == "system") { "Expected system theme preference, got ${snap.getString("theme_preference")}" }
        check(snap.getString("resolved_theme") == if (initialNight) "dark" else "light") {
            "Initial resolved theme did not match OS uiMode"
        }
        main { activity.applyEncoded(NativeBridge.nativeSetSystemTheme(!initialNight), "sys_theme_flip") }
        snap = snapshot()
        check(snap.getString("theme_preference") == "system")
        check(snap.getString("resolved_theme") == if (!initialNight) "dark" else "light") {
            "Live system theme change did not update resolved theme"
        }
        check(main { activity.boardView.frame!!.isDark } == !initialNight)
        clickSemantic(activity, "Переключить тему:")
        snap = snapshot()
        val manualTheme = snap.getString("resolved_theme")
        check(snap.getString("theme_preference") == manualTheme) { "Manual toggle did not set explicit override" }
        main { activity.applyEncoded(NativeBridge.nativeSetSystemTheme(initialNight), "sys_theme_under_override") }
        snap = snapshot()
        check(snap.getString("resolved_theme") == manualTheme) { "System theme change overwrote manual override" }
        var returnedToSystem = false
        repeat(3) {
            if (!returnedToSystem) {
                clickSemantic(activity, "Переключить тему:")
                snap = snapshot()
                if (snap.getString("theme_preference") == "system") {
                    returnedToSystem = true
                }
            }
        }
        check(returnedToSystem) { "Could not reversibly return to system theme" }
        check(snap.getString("resolved_theme") == if (initialNight) "dark" else "light") {
            "Returning to system mode did not adopt latest system theme"
        }

        stage = "saf-cancel-and-invalid-archive"
        main {
            activity.applyEncoded(NativeBridge.nativeSafFolderResult(1, null), "saf_folder_cancel")
            activity.applyEncoded(NativeBridge.nativeSafImportResult(1, 0), "saf_import_cancel")
            activity.applyEncoded(NativeBridge.nativeSafImportResult(0, 7), "saf_import_bad")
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

        stage = "native-administration"
        clickSemantic(activity, "Настройки")
        clickSemantic(activity, "Резервные копии и восстановление")
        clickSemantic(activity, "Папки и каталог копий")
        clickSemantic(activity, "Назад")
        clickSemantic(activity, "Лицензии и авторство")
        clickSemantic(activity, "Сторонние компоненты")
        clickSemantic(activity, "Назад")
        clickSemantic(activity, "Обновления")
        clickSemantic(activity, "Назад")
        stage = "android-update-installer-guards"
        check(AppUpdateInstaller.expectedPackageNameForChannel("stable") == "app.zedone.stable")
        check(AppUpdateInstaller.expectedPackageNameForChannel("nightly") == "app.zedone.nightly")
        check(AppUpdateInstaller.expectedPackageNameForChannel("development") == null)
        val permIntent = AppUpdateInstaller.buildInstallPermissionIntent(activity)
        check(permIntent.action == android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES)
        check(permIntent.data?.schemeSpecificPart == activity.packageName)
        check(
            AppUpdateInstaller.verifyApkForUpgrade(
                activity,
                java.io.File(directory, "missing.apk"),
                "a".repeat(64),
                "stable",
                allowCurrentPackageOverride = true,
            ) == AppUpdateInstaller.RESULT_FAILED,
        )
        check(
            AppUpdateInstaller.verifyApkForUpgrade(
                activity,
                java.io.File(activity.applicationInfo.sourceDir),
                "not-hex",
                "stable",
                allowCurrentPackageOverride = true,
            ) == AppUpdateInstaller.RESULT_CERT_MISMATCH,
        )
        check(
            AppUpdateInstaller.verifyApkForUpgrade(
                activity,
                java.io.File(activity.applicationInfo.sourceDir),
                "a".repeat(64),
                "stable",
                allowCurrentPackageOverride = false,
            ) == AppUpdateInstaller.RESULT_CHANNEL_MISMATCH,
        )
        check(
            AppUpdateInstaller.verifyApkForUpgrade(
                activity,
                java.io.File(activity.applicationInfo.sourceDir),
                "a".repeat(64),
                "stable",
                allowCurrentPackageOverride = true,
            ) == AppUpdateInstaller.RESULT_DOWNGRADE,
        )
        clickSemantic(activity, "Обслуживание базы")
        clickSemantic(activity, "Перейти в служебный режим")
        clickSemantic(activity, "Подтвердить")
        check(snapshot().getString("view_state") == "unavailable")
        clickSemantic(activity, "Повторить запуск базы")
        check(snapshot().getString("view_state") == "board")
        clickSemantic(activity, "Назад")
        clickSemantic(activity, "Очистка установки")
        val original = credentials.readBytes()
        clickSemantic(activity, "Только рабочие данные")
        check(snapshot().getString("view_state") == "unavailable")
        clickSemantic(activity, "Отменить подготовку очистки")
        check(original.contentEquals(credentials.readBytes()))
        clickSemantic(activity, "Назад")
        clickSemantic(activity, "Назад")
        check(snapshot().getString("view_state") == "board")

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
        waitFor("QR cancel via Back to return to idle") { snapshot().getString("qr_phase") == "idle" }
        snap = snapshot()
        check(snap.getString("qr_phase") == "idle") { "QR cancel via Back did not return to idle: ${snap.getString("qr_phase")}" }

        main { activity.applyEncoded(NativeBridge.nativeQrPermissionResult(999L, false), "qr_perm_deny_stale") }
        check(snapshot().getString("qr_phase") == "idle") { "Stale permission denial corrupted phase" }

        if (android.os.Build.VERSION.SDK_INT >= 29) {
            stage = "archive-roundtrip"
            if (snapshot().getString("screen") == "connections") clickSemantic(activity, "Назад")
            val resolver = activity.contentResolver
            val document = checkNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, android.content.ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, "ZeDone-${UUID.randomUUID()}.zedspace")
                put(MediaStore.MediaColumns.MIME_TYPE, "application/octet-stream")
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }))
            fun pick(button: String, create: Boolean = false, cancel: Boolean = false) {
                val filter = IntentFilter(if (create) Intent.ACTION_CREATE_DOCUMENT else Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    addDataType("*/*")
                }
                val response = if (cancel) Instrumentation.ActivityResult(Activity.RESULT_CANCELED, null)
                    else Instrumentation.ActivityResult(Activity.RESULT_OK, Intent().setData(document))
                val monitor = instrumentation.addMonitor(filter, response, true)
                try {
                    clickSemantic(activity, button)
                    waitFor("document picker $button") { monitor.hits == 1 }
                } finally {
                    instrumentation.removeMonitor(monitor)
                }
            }
            try {
                val previousCount = snapshot().getInt("space_count")
                pick("Экспортировать архив", create = true)
                waitFor("export") { snapshot().getString("status_message").startsWith("Экспортировано") }
                val saved = checkNotNull(resolver.openInputStream(document)).use { it.readBytes() }
                check(saved.isNotEmpty())
                pick("Импортировать архив", cancel = true)
                waitFor("cancel") { snapshot().getString("status_message").contains("отменён") }
                check(snapshot().getInt("space_count") == previousCount)
                checkNotNull(resolver.openOutputStream(document, "wt")).use { it.write(saved.copyOf(12)) }
                pick("Импортировать архив")
                waitFor("invalid archive") { snapshot().getString("status_message").startsWith("Некорректные") }
                check(snapshot().getInt("space_count") == previousCount)
                checkNotNull(resolver.openOutputStream(document, "wt")).use { it.write(saved) }
                pick("Импортировать архив")
                waitFor("reimport") { snapshot().getInt("space_count") == previousCount + 1 }
                stage = "missing-space-recovery"
                NativeBridge.nativeDebugResetHost()
                MainActivity.probeDirectory = java.io.File(directory, "reinstalled").also { check(it.mkdir()) }
                val monitor = instrumentation.addMonitor(MainActivity::class.java.name, null, false)
                try {
                    main { activity.recreate() }
                    activity = monitor.waitForActivityWithTimeout(10000L) as MainActivity
                } finally {
                    instrumentation.removeMonitor(monitor)
                }
                waitForFrame(activity)
                clickSemantic(activity, "Создать администратора")
                check(snapshot().getInt("space_count") == 0)
                clickSemantic(activity, "Настройки")
                clickSemantic(activity, "Резервные копии")
                pick("Восстановить отсутствующее")
                waitFor("recovery confirmation") { hasButton(activity, "Восстановить пространство") }
                clickSemantic(activity, "Отмена")
                check(snapshot().getInt("space_count") == 0)
                pick("Восстановить отсутствующее")
                waitFor("second recovery confirmation") { hasButton(activity, "Восстановить пространство") }
                clickSemantic(activity, "Восстановить пространство")
                check(snapshot().getInt("space_count") == 1)
                result.putString("zedone_archive_roundtrip", "passed")
            } finally {
                resolver.delete(document, null, null)
            }
        }
        result.putString("zedone_native_host", "passed")
        result.putLong("command_count", snap.getLong("command_count"))
        NativeBridge.nativeDebugResetHost()
        MainActivity.probeDirectory = null
        check(directory.deleteRecursively())
        instrumentation.finish(Activity.RESULT_OK, result)
    } catch (error: Throwable) {
        NativeBridge.nativeDebugResetHost()
        MainActivity.probeDirectory = null
        directory.deleteRecursively()
        result.putString("zedone_native_host", "failed")
        result.putString("stage", stage)
        result.putString("failure", error.toString())
        instrumentation.finish(Activity.RESULT_CANCELED, result)
    }
}
