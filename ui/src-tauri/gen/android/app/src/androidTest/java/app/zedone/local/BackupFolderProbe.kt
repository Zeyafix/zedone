package app.zedone.local

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.os.Bundle
import android.provider.DocumentsContract
import java.util.UUID

fun releaseBackupFolderPermission(instrumentation:Instrumentation,tree:String) {
  val result=Bundle()
  try {
    require(tree.matches(Regex("primary:Download/ZeDone-P07(?:06|09)-[a-f0-9]{32}")))
    val resolver=instrumentation.targetContext.contentResolver
    val permission=resolver.persistedUriPermissions.single { it.uri.authority=="com.android.externalstorage.documents" && DocumentsContract.getTreeDocumentId(it.uri)==tree }
    val flags=(if(permission.isReadPermission) Intent.FLAG_GRANT_READ_URI_PERMISSION else 0) or (if(permission.isWritePermission) Intent.FLAG_GRANT_WRITE_URI_PERMISSION else 0)
    resolver.releasePersistableUriPermission(permission.uri,flags)
    check(resolver.persistedUriPermissions.none {it.uri==permission.uri})
    result.putString("zedone_backup_folder_permission","released")
    instrumentation.finish(Activity.RESULT_OK,result)
  } catch(error:Throwable) {
    result.putString("failure_type",error.javaClass.simpleName)
    instrumentation.finish(Activity.RESULT_CANCELED,result)
  }
}

fun verifySelectedBackupFolder(instrumentation: Instrumentation) {
  val result=Bundle()
  var success=false
  try {
    val resolver=instrumentation.targetContext.contentResolver
    val permission=resolver.persistedUriPermissions.single { permission ->
      permission.uri.authority in setOf("com.android.externalstorage.documents","com.android.providers.downloads.documents") && DocumentsContract.getTreeDocumentId(permission.uri).endsWith("/ZeDone-P0705")
    }
    val root=permission.uri.toString().toByteArray(Charsets.UTF_8).joinToString("") { "%02x".format(it.toInt() and 255) }
    fun execute(operation:String,path:List<String> = emptyList(),bytes:List<Int>? = null,offset:Long=0,limit:Int=0)=BackupTrees.execute(resolver,BackupTreeArgs().apply {this.root=root;this.operation=operation;this.path=path;this.bytes=bytes;this.offset=offset;this.limit=limit})
    fun denied(work:()->Unit) {check(runCatching(work).isFailure)}
    execute("directory")
    check(execute("list").getJSONArray("entries").length()==0)
    val directory="zedone-probe-"+UUID.randomUUID().toString()
    try {
      execute("mkdir",listOf(directory))
      execute("create",listOf(directory,"probe.bin"),emptyList())
      execute("append",listOf(directory,"probe.bin"),listOf(0,1,2),0)
      denied {execute("append",listOf(directory,"probe.bin"),listOf(3),0)}
      check(execute("read",listOf(directory,"probe.bin"),limit=3).getJSONArray("bytes").toString()=="[0,1,2]")
      check(execute("read_chunk",listOf(directory,"probe.bin"),offset=1,limit=65536).getJSONArray("bytes").toString()=="[1,2]")
      denied {execute("read",listOf(directory,"probe.bin"),limit=2)}
      denied {execute("create",listOf(directory,"probe.bin"),listOf(9))}
      denied {execute("remove_dir",listOf(directory))}
      denied {execute("read",listOf("..","probe.bin"),limit=3)}
      denied {execute("read",listOf(directory,"nested","probe.bin"),limit=3)}
      execute("cleanup_capable",listOf(directory,"probe.bin"))
      execute("rename_file",listOf(directory,"probe.bin"),"staged.bin".toByteArray().map {it.toInt() and 255})
      denied {execute("remove_checked",listOf(directory,"staged.bin"),List(32){0},offset=3)}
      check(execute("read",listOf(directory,"staged.bin"),limit=3).getJSONArray("bytes").toString()=="[0,1,2]")
      execute("create",listOf(directory,"probe.bin"),listOf(9))
      denied {execute("rename_file",listOf(directory,"staged.bin"),"probe.bin".toByteArray().map {it.toInt() and 255})}
      val hash=java.security.MessageDigest.getInstance("SHA-256").digest(byteArrayOf(0,1,2)).map {it.toInt() and 255}
      execute("remove_checked",listOf(directory,"staged.bin"),hash,offset=3)
      check(execute("read",listOf(directory,"probe.bin"),limit=3).getJSONArray("bytes").toString()=="[9]")
      execute("write",listOf(directory,"probe.bin"),emptyList())
      val expected=java.security.MessageDigest.getInstance("SHA-256")
      val actual=java.security.MessageDigest.getInstance("SHA-256")
      for(index in 0 until 33) {
        val count=if(index==32) 17 else 65536
        val bytes=ByteArray(count){((index*65536+it)%251).toByte()}
        expected.update(bytes)
        execute("append",listOf(directory,"probe.bin"),bytes.map {it.toInt() and 255},index*65536L)
        val read=execute("read_chunk",listOf(directory,"probe.bin"),offset=index*65536L,limit=65536).getJSONArray("bytes")
        check(read.length()==count)
        actual.update(ByteArray(count){read.getInt(it).toByte()})
      }
      check(expected.digest().contentEquals(actual.digest()))
      check(execute("read_chunk",listOf(directory,"probe.bin"),offset=32*65536L+17,limit=65536).getJSONArray("bytes").length()==0)
    } finally {
      execute("remove_file",listOf(directory,"probe.bin"))
      execute("remove_dir",listOf(directory))
    }
    check(execute("list").getJSONArray("entries").length()==0)
    val flags=(if(permission.isReadPermission) Intent.FLAG_GRANT_READ_URI_PERMISSION else 0) or (if(permission.isWritePermission) Intent.FLAG_GRANT_WRITE_URI_PERMISSION else 0)
    resolver.releasePersistableUriPermission(permission.uri,flags)
    denied {execute("directory")}
    check(resolver.persistedUriPermissions.none { it.uri==permission.uri })
    result.putString("zedone_backup_folder","passed")
    result.putString("zedone_backup_folder_permission","released")
    success=true
  } catch (error:Throwable) {
    result.putString("zedone_backup_folder","failed")
    result.putString("failure_type",error.javaClass.simpleName)
  }
  instrumentation.finish(if(success) Activity.RESULT_OK else Activity.RESULT_CANCELED,result)
}
