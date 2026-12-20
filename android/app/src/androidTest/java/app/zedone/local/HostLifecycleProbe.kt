package app.zedone.local

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.os.SystemClock
import org.json.JSONObject

fun verifyHostLifecycle(instrumentation: Instrumentation) {
    fun <T> main(work: () -> T): T {
        var result: Result<T>? = null
        instrumentation.runOnMainSync { result = runCatching(work) }
        return result!!.getOrThrow()
    }

    fun ready(activity: MainActivity) {
        val deadline = SystemClock.uptimeMillis() + 10_000L
        while (SystemClock.uptimeMillis() < deadline) {
            if (main { NativeBridge.currentActivity() === activity && activity.boardView.frame != null }) {
                return
            }
            SystemClock.sleep(25L)
        }
        error("Native host did not render frame for active Activity")
    }

    val initial = instrumentation.startActivitySync(
        Intent(instrumentation.targetContext, MainActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
        },
    ) as MainActivity
    ready(initial)
    val beforeCommands = JSONObject(NativeBridge.nativeDebugSnapshot()).getLong("command_count")

    val monitor = instrumentation.addMonitor(MainActivity::class.java.name, null, false)
    val current: MainActivity
    try {
        main { initial.recreate() }
        current = (monitor.waitForActivityWithTimeout(10_000L) as? MainActivity)
            ?: error("Recreated MainActivity unavailable")
    } finally {
        instrumentation.removeMonitor(monitor)
    }
    ready(current)
    val afterCommands = JSONObject(NativeBridge.nativeDebugSnapshot()).getLong("command_count")

    main {
        check(initial !== current && initial.isDestroyed) { "Initial Activity was not replaced" }
        check(NativeBridge.currentActivity() === current) { "NativeBridge retained a destroyed Activity" }
        check(current.boardView.frame != null) { "Recreated Activity missing frame" }
        check(afterCommands == beforeCommands) { "Activity recreate duplicated commands: $beforeCommands -> $afterCommands" }
    }
}
