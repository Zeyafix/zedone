package app.zedone.local

import android.app.Activity
import android.content.Intent
import android.provider.DocumentsContract
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.util.concurrent.Executors

@InvokeArg
class SnapshotFileArgs {
  var write: Boolean = false
  var limit: Int = 0
}

@InvokeArg
class SnapshotChunkArgs {
  var token: String = ""
  var offset: Int = 0
  var archive: String = ""
  var commit: Boolean = false
}

@TauriPlugin
class SnapshotFilesPlugin(private val activity: Activity) : Plugin(activity) {
  private val worker = Executors.newSingleThreadExecutor()
  private var active = false
  private data class Transfer(val token: String, val stream: SnapshotTransfer, val output: android.net.Uri?)
  private var transfer: Transfer? = null

  private fun closeTransfer(commit: Boolean) {
    val current = transfer ?: return
    transfer = null
    var saved = false
    try { current.stream.close(commit); saved = commit }
    finally {
      if (!saved && current.output != null) {
        check(DocumentsContract.deleteDocument(activity.contentResolver, current.output))
      }
    }
  }

  private fun chunk(invoke: Invoke, action: (SnapshotChunkArgs, Transfer) -> JSObject) {
    worker.execute {
      val args = try { invoke.parseArgs(SnapshotChunkArgs::class.java) }
      catch (_: Exception) { invoke.resolve(JSObject().put("status", "unavailable")); return@execute }
      val current = transfer
      if (current == null || args.token != current.token) {
        invoke.resolve(JSObject().put("status", "unavailable")); return@execute
      }
      try { invoke.resolve(action(args, current)) }
      catch (error: Exception) {
        try { closeTransfer(false) } catch (_: Exception) { }
        invoke.resolve(JSObject().put("status", if (error is InvalidSnapshot) "invalid_file" else "unavailable"))
      }
    }
  }

  @Command
  fun read(invoke: Invoke) = chunk(invoke) { args, current ->
    val result = current.stream.read(args.offset)
    JSObject().put("status", "ok").put("archive", result.archive).put("offset", result.offset).put("done", result.done)
  }

  @Command
  fun write(invoke: Invoke) = chunk(invoke) { args, current ->
    JSObject().put("status", "ok").put("offset", current.stream.write(args.offset, args.archive))
  }

  @Command
  fun close(invoke: Invoke) = chunk(invoke) { args, _ ->
    closeTransfer(args.commit)
    JSObject().put("status", "ok")
  }

  @Command
  fun selectFolder(invoke: Invoke) {
    activity.runOnUiThread {
      if(active) { invoke.resolve(JSObject().put("status","unavailable"));return@runOnUiThread }
      try {
        val args=invoke.parseArgs(BackupFolderArgs::class.java)
        val intent=Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
          addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
          if(args.writable) addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        }
        active=true
        startActivityForResult(invoke,intent,"folderSelected")
      } catch (_: Exception) { active=false;invoke.resolve(JSObject().put("status","unavailable")) }
    }
  }

  @ActivityCallback
  private fun folderSelected(invoke: Invoke,result: ActivityResult) {
    val reply=JSObject()
    try {
      if(result.resultCode!=Activity.RESULT_OK) reply.put("status","cancelled") else {
        val uri=result.data?.data ?: throw java.io.IOException()
        require(uri.scheme=="content" && uri.authority in setOf("com.android.externalstorage.documents","com.android.providers.downloads.documents"))
        val args=invoke.parseArgs(BackupFolderArgs::class.java)
        val flags=Intent.FLAG_GRANT_READ_URI_PERMISSION or if(args.writable) Intent.FLAG_GRANT_WRITE_URI_PERMISSION else 0
        require((result.data!!.flags and flags)==flags)
        activity.contentResolver.takePersistableUriPermission(uri,flags)
        val canonical=DocumentsContract.buildTreeDocumentUri(uri.authority,DocumentsContract.getTreeDocumentId(uri))
        val root="saf-"+canonical.toString().toByteArray(Charsets.UTF_8).joinToString("") { "%02x".format(it.toInt() and 255) }
        reply.put("status","ok").put("root",root)
      }
    } catch (_: Exception) { reply.put("status","unavailable") }
    active=false
    invoke.resolve(reply)
  }

  @Command
  fun tree(invoke: Invoke) {
    worker.execute {
      try { invoke.resolve(BackupTrees.execute(activity.contentResolver,invoke.parseArgs(BackupTreeArgs::class.java))) }
      catch (_: Exception) { invoke.reject("backup folder unavailable") }
    }
  }

  override fun onDestroy(activity: androidx.appcompat.app.AppCompatActivity) {
    worker.execute {
      try { closeTransfer(false) } catch (_: Exception) { }
      try { BackupTrees.closeAll() } catch (_: Exception) { }
    }
    worker.shutdown()
  }

  @Command
  fun select(invoke: Invoke) {
    activity.runOnUiThread {
      if (active) { invoke.resolve(JSObject().put("status", "unavailable")); return@runOnUiThread }
      active = true
      worker.execute {
        try { closeTransfer(false) }
        catch (_: Exception) {
          activity.runOnUiThread { active = false; invoke.resolve(JSObject().put("status", "unavailable")) }
          return@execute
        }
        activity.runOnUiThread { launchSelection(invoke) }
      }
    }
  }

  private fun launchSelection(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(SnapshotFileArgs::class.java)
      require(args.limit > 0)
      val intent = Intent(if (args.write) Intent.ACTION_CREATE_DOCUMENT else Intent.ACTION_OPEN_DOCUMENT).apply {
        addCategory(Intent.CATEGORY_OPENABLE)
        type = if (args.write) "application/octet-stream" else "*/*"
        if (args.write) putExtra(Intent.EXTRA_TITLE, "space.zedspace")
      }
      startActivityForResult(invoke, intent, "selected")
    } catch (_: Exception) {
      active = false
      invoke.resolve(JSObject().put("status", "unavailable"))
    }
  }

  @ActivityCallback
  private fun selected(invoke: Invoke, result: ActivityResult) {
    if (result.resultCode != Activity.RESULT_OK) {
      active = false
      invoke.resolve(JSObject().put("status", "cancelled"))
      return
    }
    worker.execute {
      val reply = JSObject()
      val uri = result.data?.data
      var write = false
      try {
        val args = invoke.parseArgs(SnapshotFileArgs::class.java)
        write = args.write
        closeTransfer(false)
        require(uri != null && uri.scheme == "content")
        val resolver = activity.contentResolver
        val stream = if (args.write) SnapshotTransfer(args.limit, output = resolver.openOutputStream(uri, "w") ?: throw java.io.IOException())
          else SnapshotTransfer(args.limit, input = resolver.openInputStream(uri) ?: throw java.io.IOException())
        val token = java.util.UUID.randomUUID().toString().replace("-", "")
        transfer = Transfer(token, stream, if (args.write) uri else null)
        reply.put("status", "ok").put("token", token)
      } catch (_: Exception) {
        if (write && uri != null) {
          try { DocumentsContract.deleteDocument(activity.contentResolver, uri) } catch (_: Exception) { }
        }
        reply.put("status", "unavailable")
      }
      activity.runOnUiThread { active = false; invoke.resolve(reply) }
    }
  }
}
