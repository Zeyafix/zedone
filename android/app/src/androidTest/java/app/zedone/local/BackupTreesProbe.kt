package app.zedone.local

import android.app.Activity
import android.app.Instrumentation
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract as Docs
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import java.security.MessageDigest
import java.util.UUID

private class LocalTreeResolver(
    private val treeUri: Uri,
    private val rootDir: File,
    private val rootDocId: String,
) : TreeResolver {
    var granted: Boolean = true
    var failNextInputStreamRead: Boolean = false

    private fun resolveFile(documentId: String): File {
        if (documentId == rootDocId) return rootDir
        val prefix = "$rootDocId/"
        if (!documentId.startsWith(prefix)) throw FileNotFoundException(documentId)
        val relative = documentId.removePrefix(prefix)
        val target = File(rootDir, relative)
        val canonicalRoot = rootDir.canonicalPath
        val canonicalTarget = target.canonicalPath
        if (canonicalTarget != canonicalRoot && !canonicalTarget.startsWith(canonicalRoot + File.separator)) {
            throw FileNotFoundException(documentId)
        }
        return target
    }

    private fun docIdFor(file: File): String {
        val canonicalRoot = rootDir.canonicalPath
        val canonicalTarget = file.canonicalPath
        if (canonicalTarget == canonicalRoot) return rootDocId
        val relative = canonicalTarget.removePrefix(canonicalRoot + File.separator).replace(File.separatorChar, '/')
        return "$rootDocId/$relative"
    }

    private fun addRow(cursor: MatrixCursor, file: File, documentId: String) {
        val mime = if (file.isDirectory) Docs.Document.MIME_TYPE_DIR else "application/octet-stream"
        val flags = Docs.Document.FLAG_SUPPORTS_DELETE or
            Docs.Document.FLAG_SUPPORTS_RENAME or
            if (file.isDirectory) Docs.Document.FLAG_DIR_SUPPORTS_CREATE else Docs.Document.FLAG_SUPPORTS_WRITE
        val row = cursor.newRow()
        for (column in cursor.columnNames) {
            when (column) {
                Docs.Document.COLUMN_DOCUMENT_ID -> row.add(documentId)
                Docs.Document.COLUMN_DISPLAY_NAME -> row.add(if (documentId == rootDocId) "ZeDone-CI-Probe" else file.name)
                Docs.Document.COLUMN_MIME_TYPE -> row.add(mime)
                Docs.Document.COLUMN_FLAGS -> row.add(flags)
                Docs.Document.COLUMN_SIZE -> row.add(if (file.isFile) file.length() else 0L)
                else -> row.add(null)
            }
        }
    }

    override fun hasReadPermission(tree: Uri): Boolean = granted && tree == treeUri

    override fun query(uri: Uri, projection: Array<String>): Cursor {
        val segments = uri.pathSegments
        val isChildren = segments.size == 5 && segments[4] == "children"
        val documentId = Docs.getDocumentId(uri)
        val file = resolveFile(documentId)
        if (!file.exists()) throw FileNotFoundException(documentId)
        val cursor = MatrixCursor(projection)
        if (isChildren) {
            if (!file.isDirectory) throw FileNotFoundException(documentId)
            val entries = file.listFiles()?.sortedBy { it.name } ?: emptyList()
            for (child in entries) {
                addRow(cursor, child, docIdFor(child))
            }
        } else {
            addRow(cursor, file, documentId)
        }
        return cursor
    }

    override fun openInputStream(uri: Uri): InputStream {
        val file = resolveFile(Docs.getDocumentId(uri))
        if (!file.isFile) throw FileNotFoundException(uri.toString())
        val base = FileInputStream(file)
        if (!failNextInputStreamRead) return base
        failNextInputStreamRead = false
        return object : InputStream() {
            private var emitted = false
            override fun read(): Int {
                if (emitted) throw IOException("injected-read-failure")
                emitted = true
                return base.read()
            }
            override fun read(b: ByteArray, off: Int, len: Int): Int {
                if (emitted) throw IOException("injected-read-failure")
                emitted = true
                return base.read(b, off, minOf(len, 2))
            }
            override fun close() = base.close()
        }
    }

    override fun openFileDescriptor(uri: Uri, mode: String): ParcelFileDescriptor {
        val file = resolveFile(Docs.getDocumentId(uri))
        if (!file.isFile) throw FileNotFoundException(uri.toString())
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.parseMode(mode))
    }

    override fun createDocument(parentUri: Uri, mimeType: String, displayName: String): Uri? {
        val parent = resolveFile(Docs.getDocumentId(parentUri))
        val child = File(parent, displayName)
        val created = if (mimeType == Docs.Document.MIME_TYPE_DIR) child.mkdir() else child.createNewFile()
        if (!created) return null
        return Docs.buildDocumentUriUsingTree(treeUri, docIdFor(child))
    }

    override fun renameDocument(documentUri: Uri, displayName: String): Uri? {
        val source = resolveFile(Docs.getDocumentId(documentUri))
        val target = File(source.parentFile ?: return null, displayName)
        if (!source.renameTo(target)) return null
        return Docs.buildDocumentUriUsingTree(treeUri, docIdFor(target))
    }

    override fun deleteDocument(documentUri: Uri): Boolean {
        val target = resolveFile(Docs.getDocumentId(documentUri))
        return target.delete()
    }
}

fun verifyBackupTrees(instrumentation: Instrumentation) {
    val result = Bundle()
    val context = instrumentation.targetContext
    val rootDir = File(context.cacheDir, "zedone-backup-trees-probe-${UUID.randomUUID()}")
    var stage = "setup"
    try {
        check(rootDir.mkdirs())
        val authority = "com.android.externalstorage.documents"
        val docId = "primary:ZeDone-CI-Probe"
        val treeUri = Docs.buildTreeDocumentUri(authority, docId)
        val resolver = LocalTreeResolver(treeUri, rootDir, docId)
        val rootHex = treeUri.toString().toByteArray(Charsets.UTF_8).joinToString("") { "%02x".format(it.toInt() and 255) }

        fun execute(
            operation: String,
            path: List<String> = emptyList(),
            bytes: List<Int>? = null,
            offset: Long = 0,
            limit: Int = 0,
            data: String? = null,
            stream: String? = null,
            writeMode: String? = null,
            sync: Boolean? = null,
            maxBytes: Long? = null,
            customRoot: String = rootHex,
        ): JSONObject = BackupTrees.executeWith(
            resolver,
            BackupTreeArgs().apply {
                this.root = customRoot
                this.operation = operation
                this.path = path
                this.bytes = bytes
                this.offset = offset
                this.limit = limit
                this.data = data
                this.stream = stream
                this.writeMode = writeMode
                this.sync = sync
                this.maxBytes = maxBytes
            },
        )

        fun denied(work: () -> Unit) {
            check(runCatching(work).isFailure)
        }

        stage = "permission-and-authority-guards"
        resolver.granted = false
        denied { execute("directory") }
        denied { execute("list") }
        resolver.granted = true
        val badAuthority = Uri.parse("content://com.example.evil/tree/primary%3ABad")
            .toString()
            .toByteArray(Charsets.UTF_8)
            .joinToString("") { "%02x".format(it.toInt() and 255) }
        denied { execute("exists", customRoot = badAuthority) }
        execute("directory")
        val labelBytes = execute("label").getJSONArray("bytes")
        val label = String(ByteArray(labelBytes.length()) { labelBytes.getInt(it).toByte() }, Charsets.UTF_8)
        check(label == "ZeDone-CI-Probe")
        check(execute("list").getJSONArray("entries").length() == 0)

        stage = "json-wire-contract-and-basic-ops"
        val dirName = "backup-${UUID.randomUUID()}"
        val mkdirJson = JSONObject()
            .put("root", rootHex)
            .put("path", JSONArray(listOf(dirName)))
            .put("operation", "mkdir")
            .put("limit", 0)
            .put("offset", 0)
            .toString()
        BackupTrees.executeWith(resolver, BackupTreeArgs.fromJson(mkdirJson))
        execute("create", listOf(dirName, "small.bin"), listOf(10, 20, 30))
        check(execute("exists", listOf(dirName, "small.bin")).getBoolean("exists"))
        check(execute("read", listOf(dirName, "small.bin"), limit = 3).getJSONArray("bytes").toString() == "[10,20,30]")
        denied { execute("read", listOf(dirName, "small.bin"), limit = 2) }
        execute("append", listOf(dirName, "small.bin"), listOf(40, 50), offset = 3)
        denied { execute("append", listOf(dirName, "small.bin"), listOf(60), offset = 3) }
        check(execute("read_chunk", listOf(dirName, "small.bin"), offset = 2, limit = 65536).getJSONArray("bytes").toString() == "[30,40,50]")
        denied { execute("read", listOf("..", "small.bin"), limit = 3) }
        denied { execute("read", listOf(dirName, "sub", "small.bin"), limit = 3) }
        denied { execute("remove_dir", listOf(dirName)) }

        stage = "rename-and-remove-checked"
        execute("cleanup_capable", listOf(dirName, "small.bin"))
        execute("rename_file", listOf(dirName, "small.bin"), "checked.bin".toByteArray().map { it.toInt() and 255 })
        val expectedDigest = MessageDigest.getInstance("SHA-256").digest(byteArrayOf(10, 20, 30, 40, 50))
            .map { it.toInt() and 255 }
        denied { execute("remove_checked", listOf(dirName, "checked.bin"), expectedDigest, maxBytes = 4) }
        denied { execute("remove_checked", listOf(dirName, "checked.bin"), List(32) { 0 }, maxBytes = 5) }
        denied { execute("remove_checked", listOf(dirName, "checked.bin"), expectedDigest) }
        resolver.failNextInputStreamRead = true
        denied { execute("remove_checked", listOf(dirName, "checked.bin"), expectedDigest, maxBytes = 5) }
        check(execute("exists", listOf(dirName, "checked.bin")).getBoolean("exists"))
        execute("remove_checked", listOf(dirName, "checked.bin"), expectedDigest, maxBytes = 5)
        check(!execute("exists", listOf(dirName, "checked.bin")).getBoolean("exists"))

        stage = "streaming-write-append-measure-read"
        denied { execute("open_write", listOf(dirName, "stream.bin"), offset = 0) }
        denied { execute("open_write", listOf(dirName, "stream.bin"), writeMode = "invalid", offset = 0) }
        val openWriteJson = JSONObject()
            .put("root", rootHex)
            .put("path", JSONArray(listOf(dirName, "stream.bin")))
            .put("operation", "open_write")
            .put("write_mode", BackupTrees.WRITE_MODE_CREATE)
            .put("offset", 0)
            .put("limit", 0)
            .toString()
        val writeToken = BackupTrees.executeWith(resolver, BackupTreeArgs.fromJson(openWriteJson)).getString("stream")
        val streamDigest = MessageDigest.getInstance("SHA-256")
        var streamOffset = 0L
        for (chunkIndex in 0 until 3) {
            val size = if (chunkIndex == 2) 12345 else BackupTrees.MAX_STREAM_CHUNK
            val chunk = ByteArray(size) { ((chunkIndex * 524288 + it) % 241).toByte() }
            streamDigest.update(chunk)
            execute(
                "stream_write",
                stream = writeToken,
                offset = streamOffset,
                data = Base64.encodeToString(chunk, Base64.NO_WRAP),
            )
            streamOffset += size
        }
        denied { execute("close_stream", stream = writeToken) }
        val closeWriteJson = JSONObject()
            .put("root", rootHex)
            .put("operation", "close_stream")
            .put("stream", writeToken)
            .put("sync", true)
            .put("offset", 0)
            .put("limit", 0)
            .toString()
        BackupTrees.executeWith(resolver, BackupTreeArgs.fromJson(closeWriteJson))
        denied { execute("close_stream", stream = writeToken, sync = true) }
        execute("close_stream", stream = writeToken, sync = false)

        val tail = ByteArray(257) { ((it * 19) % 251).toByte() }
        streamDigest.update(tail)
        val appendToken = execute(
            "open_write",
            listOf(dirName, "stream.bin"),
            writeMode = BackupTrees.WRITE_MODE_APPEND,
            offset = streamOffset,
        ).getString("stream")
        execute(
            "stream_write",
            stream = appendToken,
            offset = streamOffset,
            data = Base64.encodeToString(tail, Base64.NO_WRAP),
        )
        streamOffset += tail.size
        execute("close_stream", stream = appendToken, sync = true)

        denied { execute("measure", listOf(dirName, "stream.bin")) }
        denied { execute("measure", listOf(dirName, "stream.bin"), maxBytes = streamOffset - 1) }
        val measureJson = JSONObject()
            .put("root", rootHex)
            .put("path", JSONArray(listOf(dirName, "stream.bin")))
            .put("operation", "measure")
            .put("max_bytes", streamOffset)
            .put("offset", 0)
            .put("limit", 0)
            .toString()
        val expectedStreamHash = streamDigest.digest()
        val measured = BackupTrees.executeWith(resolver, BackupTreeArgs.fromJson(measureJson)).getJSONArray("bytes")
        check(measured.length() == 40)
        val measuredBytes = ByteArray(40) { measured.getInt(it).toByte() }
        var measuredSize = 0L
        for (i in 0 until 8) measuredSize = measuredSize or ((measuredBytes[i].toLong() and 255L) shl (i * 8))
        check(measuredSize == streamOffset)
        check(measuredBytes.copyOfRange(8, 40).contentEquals(expectedStreamHash))

        val readOpen = execute("open_read", listOf(dirName, "stream.bin"), offset = 0)
        val readToken = readOpen.getString("stream")
        val readDigest = MessageDigest.getInstance("SHA-256")
        var readPos = 0L
        while (true) {
            val encoded = execute("stream_read", stream = readToken, offset = readPos, limit = BackupTrees.MAX_STREAM_CHUNK)
                .getString("data")
            if (encoded.isEmpty()) break
            val decoded = Base64.decode(encoded, Base64.NO_WRAP)
            readDigest.update(decoded)
            readPos += decoded.size
        }
        check(readPos == streamOffset)
        check(readDigest.digest().contentEquals(expectedStreamHash))
        denied { execute("close_stream", stream = readToken, sync = true) }
        execute("close_stream", stream = readToken, sync = false)

        stage = "truncate-and-close-all"
        val truncToken = execute(
            "open_write",
            listOf(dirName, "stream.bin"),
            writeMode = BackupTrees.WRITE_MODE_TRUNCATE,
            offset = 0,
        ).getString("stream")
        BackupTrees.closeAll()
        denied { execute("stream_write", stream = truncToken, offset = 0, data = "AAAA") }

        execute("remove_file", listOf(dirName, "stream.bin"))
        execute("remove_dir", listOf(dirName))
        check(execute("list").getJSONArray("entries").length() == 0)

        result.putString("zedone_backup_trees", "passed")
        instrumentation.finish(Activity.RESULT_OK, result)
    } catch (error: Throwable) {
        result.putString("zedone_backup_trees", "failed")
        result.putString("stage", stage)
        result.putString("failure_type", error.javaClass.simpleName)
        result.putString("failure_message", error.message ?: "")
        result.putString("failure", "${error.javaClass.simpleName}: ${error.message ?: ""}")
        instrumentation.finish(Activity.RESULT_CANCELED, result)
    } finally {
        BackupTrees.closeAll()
        rootDir.deleteRecursively()
    }
}
