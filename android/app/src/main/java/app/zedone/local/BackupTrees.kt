package app.zedone.local

import android.content.ContentResolver
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract as Docs
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.security.MessageDigest
import java.util.UUID

class BackupTreeArgs {
    var root: String = ""
    var path: List<String> = emptyList()
    var operation: String = ""
    var bytes: List<Int>? = null
    var data: String? = null
    var stream: String? = null
    var limit: Int = 0
    var offset: Long = 0

    companion object {
        fun fromJson(raw: String): BackupTreeArgs {
            val obj = JSONObject(raw)
            val pathArr = obj.optJSONArray("path")
            val pathList = ArrayList<String>()
            if (pathArr != null) {
                for (i in 0 until pathArr.length()) {
                    pathList.add(pathArr.getString(i))
                }
            }
            val bytesList = if (obj.isNull("bytes") || !obj.has("bytes")) {
                null
            } else {
                val arr = obj.getJSONArray("bytes")
                List(arr.length()) { arr.getInt(it) }
            }
            return BackupTreeArgs().apply {
                root = obj.optString("root", "")
                path = pathList
                operation = obj.optString("operation", "")
                bytes = bytesList
                data = if (obj.isNull("data") || !obj.has("data")) null else obj.getString("data")
                stream = if (obj.isNull("stream") || !obj.has("stream")) null else obj.getString("stream")
                limit = obj.optInt("limit", 0)
                offset = obj.optLong("offset", 0L)
            }
        }
    }
}

object BackupTrees {
    private const val MAX_STREAM_CHUNK = 524288
    private const val MAX_BASE64_CHUNK = 699052
    private const val MAX_OPEN_STREAMS = 16
    private val projection = arrayOf(
        Docs.Document.COLUMN_DOCUMENT_ID,
        Docs.Document.COLUMN_DISPLAY_NAME,
        Docs.Document.COLUMN_MIME_TYPE,
    )

    private sealed class OpenStream {
        class Reader(
            val descriptor: ParcelFileDescriptor,
            val input: FileInputStream,
            var position: Long,
        ) : OpenStream()

        class Writer(
            val descriptor: ParcelFileDescriptor,
            val output: FileOutputStream,
            var position: Long,
        ) : OpenStream()
    }

    private val streams = HashMap<String, OpenStream>()

    private fun validToken(token: String?): String {
        require(token != null && token.length == 32 && token.all { it in '0'..'9' || it in 'a'..'f' })
        return token
    }

    private fun closeHandle(handle: OpenStream, sync: Boolean) {
        when (handle) {
            is OpenStream.Reader -> {
                try {
                    handle.input.close()
                } finally {
                    handle.descriptor.close()
                }
            }
            is OpenStream.Writer -> {
                try {
                    if (sync) {
                        handle.output.flush()
                        handle.output.fd.sync()
                    }
                } finally {
                    try {
                        handle.output.close()
                    } finally {
                        handle.descriptor.close()
                    }
                }
            }
        }
    }

    fun closeAll() {
        val active = synchronized(streams) {
            val copy = streams.values.toList()
            streams.clear()
            copy
        }
        for (handle in active) {
            try {
                closeHandle(handle, false)
            } catch (_: Exception) {
            }
        }
    }

    private fun children(resolver: ContentResolver, tree: Uri, id: String): List<Triple<String, String, Boolean>> {
        val result = ArrayList<Triple<String, String, Boolean>>()
        resolver.query(Docs.buildChildDocumentsUriUsingTree(tree, id), projection, null, null, null)?.use { cursor ->
            while (cursor.moveToNext()) {
                require(result.size < 10000)
                result.add(Triple(cursor.getString(0), cursor.getString(1), cursor.getString(2) == Docs.Document.MIME_TYPE_DIR))
            }
        } ?: throw IOException()
        require(result.map { it.second }.distinct().size == result.size)
        return result
    }

    private fun executeStream(args: BackupTreeArgs): JSONObject {
        val reply = JSONObject().put("entries", JSONArray()).put("bytes", JSONArray()).put("exists", true)
        val token = validToken(args.stream)
        when (args.operation) {
            "stream_read" -> {
                require(args.limit in 1..MAX_STREAM_CHUNK && args.offset >= 0)
                val handle = synchronized(streams) { streams[token] } as? OpenStream.Reader ?: throw IOException()
                val buffer = ByteArray(args.limit)
                try {
                    if (handle.position != args.offset) {
                        handle.input.channel.position(args.offset)
                        handle.position = args.offset
                    }
                    var count = 0
                    while (count < buffer.size) {
                        val n = handle.input.read(buffer, count, buffer.size - count)
                        if (n < 0) break
                        require(n > 0)
                        count += n
                    }
                    handle.position += count
                    val encoded = if (count == 0) "" else Base64.encodeToString(buffer, 0, count, Base64.NO_WRAP)
                    reply.put("data", encoded)
                } catch (error: Exception) {
                    val removed = synchronized(streams) { streams.remove(token) }
                    if (removed != null) {
                        try {
                            closeHandle(removed, false)
                        } catch (_: Exception) {
                        }
                    }
                    throw error
                } finally {
                    buffer.fill(0)
                }
            }
            "stream_write" -> {
                require(args.offset >= 0)
                val text = args.data ?: throw IOException()
                require(text.isNotEmpty() && text.length <= MAX_BASE64_CHUNK && text.length % 4 == 0)
                val handle = synchronized(streams) { streams[token] } as? OpenStream.Writer ?: throw IOException()
                require(handle.position == args.offset)
                val decoded = Base64.decode(text, Base64.NO_WRAP)
                try {
                    require(decoded.size in 1..MAX_STREAM_CHUNK)
                    handle.output.write(decoded)
                    handle.position += decoded.size
                } catch (error: Exception) {
                    val removed = synchronized(streams) { streams.remove(token) }
                    if (removed != null) {
                        try {
                            closeHandle(removed, false)
                        } catch (_: Exception) {
                        }
                    }
                    throw error
                } finally {
                    decoded.fill(0)
                }
            }
            "close_stream" -> {
                require(args.limit == 0 || args.limit == 1)
                val sync = args.limit == 1
                val handle = synchronized(streams) { streams.remove(token) }
                if (handle == null) {
                    require(!sync)
                    return reply
                }
                if (sync) require(handle is OpenStream.Writer)
                closeHandle(handle, sync)
            }
            else -> throw IllegalArgumentException()
        }
        return reply
    }

    fun executeJson(resolver: ContentResolver, requestJson: String): String =
        execute(resolver, BackupTreeArgs.fromJson(requestJson)).toString()

    fun execute(resolver: ContentResolver, args: BackupTreeArgs): JSONObject {
        if (args.operation == "stream_read" || args.operation == "stream_write" || args.operation == "close_stream") {
            return executeStream(args)
        }
        require(args.root.length in 2..16384 && args.root.length % 2 == 0)
        val tree = Uri.parse(
            String(
                ByteArray(args.root.length / 2) { args.root.substring(it * 2, it * 2 + 2).toInt(16).toByte() },
                Charsets.UTF_8,
            ),
        )
        require(
            tree.scheme == "content" &&
                tree.authority in setOf("com.android.externalstorage.documents", "com.android.providers.downloads.documents"),
        )
        require(
            args.path.size <= 2 && args.path.all {
                it.length in 1..180 && it != "." && it != ".." &&
                    it.all { c -> c.isLetterOrDigit() && c.code < 128 || c in "-._" }
            },
        )
        if (args.path.isEmpty() && args.operation in setOf("list", "directory")) {
            require(resolver.persistedUriPermissions.any { it.uri == tree && it.isReadPermission })
        }
        var id = Docs.getTreeDocumentId(tree)
        var directory = true
        var exists = true
        var parentId = id
        args.path.forEachIndexed { index, name ->
            require(directory)
            parentId = id
            val child = children(resolver, tree, id).singleOrNull { it.second == name }
            if (child == null) {
                require(index == args.path.lastIndex)
                exists = false
            } else {
                id = child.first
                directory = child.third
            }
        }
        val reply = JSONObject().put("entries", JSONArray()).put("bytes", JSONArray()).put("exists", exists)
        val uri = Docs.buildDocumentUriUsingTree(tree, id)
        when (args.operation) {
            "exists" -> Unit
            "directory" -> {
                require(exists && directory)
                resolver.query(uri, projection, null, null, null)?.use { cursor ->
                    require(cursor.moveToFirst() && cursor.getString(2) == Docs.Document.MIME_TYPE_DIR)
                } ?: throw IOException()
            }
            "label" -> {
                require(exists && directory)
                val document = Docs.getTreeDocumentId(tree)
                val label = if (document.contains(":")) {
                    document.substringAfter(":").ifEmpty { "Память устройства" }
                } else {
                    resolver.query(uri, projection, null, null, null)?.use { cursor ->
                        require(cursor.moveToFirst())
                        cursor.getString(1)
                    } ?: throw IOException()
                }
                reply.put("bytes", JSONArray(label.toByteArray(Charsets.UTF_8).map { it.toInt() and 255 }))
            }
            "list" -> {
                require(exists && directory)
                val entries = JSONArray()
                children(resolver, tree, id).forEach {
                    entries.put(JSONObject().put("name", it.second).put("directory", it.third))
                }
                reply.put("entries", entries)
            }
            "measure" -> {
                require(exists && !directory && args.offset in 1..68719476736L)
                val digest = MessageDigest.getInstance("SHA-256")
                var count = 0L
                resolver.openInputStream(uri)?.use { input ->
                    val buffer = ByteArray(262144)
                    try {
                        while (true) {
                            val size = input.read(buffer)
                            if (size < 0) break
                            require(size > 0)
                            count += size
                            require(count <= args.offset)
                            digest.update(buffer, 0, size)
                        }
                    } finally {
                        buffer.fill(0)
                    }
                } ?: throw IOException()
                val out = ByteArray(40)
                for (i in 0 until 8) out[i] = ((count ushr (i * 8)) and 255L).toByte()
                System.arraycopy(digest.digest(), 0, out, 8, 32)
                reply.put("bytes", JSONArray(out.map { it.toInt() and 255 }))
            }
            "open_read" -> {
                require(exists && !directory && args.offset >= 0)
                synchronized(streams) { require(streams.size < MAX_OPEN_STREAMS) }
                val descriptor = resolver.openFileDescriptor(uri, "r") ?: throw IOException()
                var input: FileInputStream? = null
                try {
                    input = FileInputStream(descriptor.fileDescriptor)
                    val size = input.channel.size()
                    if (args.offset > 0) input.channel.position(args.offset)
                    val token = UUID.randomUUID().toString().replace("-", "")
                    synchronized(streams) {
                        require(streams.size < MAX_OPEN_STREAMS)
                        streams[token] = OpenStream.Reader(descriptor, input, args.offset)
                    }
                    val lenBytes = ByteArray(8)
                    val safeSize = if (size >= 0L) size else 0L
                    for (i in 0 until 8) lenBytes[i] = ((safeSize ushr (i * 8)) and 255L).toByte()
                    reply.put("stream", token).put("bytes", JSONArray(lenBytes.map { it.toInt() and 255 }))
                } catch (error: Exception) {
                    try {
                        input?.close()
                    } finally {
                        descriptor.close()
                    }
                    throw error
                }
            }
            "open_write" -> {
                require(args.path.isNotEmpty() && args.limit in 1..3 && args.offset >= 0)
                synchronized(streams) { require(streams.size < MAX_OPEN_STREAMS) }
                if (args.limit == 1) require(!exists && args.offset == 0L)
                if (args.limit == 2) {
                    require(args.offset == 0L)
                    if (exists) require(!directory)
                }
                if (args.limit == 3) require(exists && !directory)
                val target = if (exists) {
                    uri
                } else {
                    Docs.createDocument(resolver, uri, "application/octet-stream", args.path.last()) ?: throw IOException()
                }
                resolver.query(target, projection, null, null, null)?.use { cursor ->
                    require(cursor.moveToFirst() && cursor.getString(1) == args.path.last())
                } ?: throw IOException()
                val mode = if (args.limit == 3) "wa" else "rwt"
                val descriptor = resolver.openFileDescriptor(target, mode) ?: throw IOException()
                var output: FileOutputStream? = null
                try {
                    output = FileOutputStream(descriptor.fileDescriptor)
                    require(output.channel.size() == args.offset)
                    val token = UUID.randomUUID().toString().replace("-", "")
                    synchronized(streams) {
                        require(streams.size < MAX_OPEN_STREAMS)
                        streams[token] = OpenStream.Writer(descriptor, output, args.offset)
                    }
                    reply.put("stream", token)
                } catch (error: Exception) {
                    try {
                        output?.close()
                    } finally {
                        descriptor.close()
                    }
                    throw error
                }
            }
            "read", "read_chunk" -> {
                require(exists && !directory && args.limit in 1..67108864)
                val bytes = if (args.operation == "read_chunk") {
                    require(args.offset >= 0 && args.limit == 65536)
                    resolver.openFileDescriptor(uri, "r")?.use { descriptor ->
                        FileInputStream(descriptor.fileDescriptor).use { input ->
                            if (args.offset > 0) input.channel.position(args.offset)
                            val buffer = ByteArray(args.limit)
                            var count = 0
                            while (count < buffer.size) {
                                val n = input.read(buffer, count, buffer.size - count)
                                if (n < 0) break
                                require(n > 0)
                                count += n
                            }
                            if (count == buffer.size) buffer else buffer.copyOf(count)
                        }
                    } ?: throw IOException()
                } else {
                    resolver.openInputStream(uri)?.use { input ->
                        val output = java.io.ByteArrayOutputStream()
                        val buffer = ByteArray(8192)
                        val boundary = args.limit + 1
                        while (output.size() < boundary) {
                            val count = input.read(buffer, 0, minOf(buffer.size, boundary - output.size()))
                            if (count < 0) break
                            require(count > 0)
                            output.write(buffer, 0, count)
                        }
                        require(output.size() <= args.limit)
                        output.toByteArray()
                    } ?: throw IOException()
                }
                try {
                    reply.put("bytes", JSONArray(bytes.map { it.toInt() and 255 }))
                } finally {
                    bytes.fill(0)
                }
            }
            "append" -> {
                require(exists && !directory && args.offset >= 0)
                val bytes = args.bytes ?: throw IOException()
                require(bytes.size <= 65536 && bytes.all { it in 0..255 })
                resolver.openFileDescriptor(uri, "wa")?.use { descriptor ->
                    FileOutputStream(descriptor.fileDescriptor).use { output ->
                        require(output.channel.size() == args.offset)
                        output.write(ByteArray(bytes.size) { bytes[it].toByte() })
                        output.flush()
                        output.fd.sync()
                    }
                } ?: throw IOException()
            }
            "mkdir", "create", "write" -> {
                require(args.path.isNotEmpty())
                val writing = args.operation != "mkdir"
                if (args.operation != "write") require(!exists)
                if (exists) require(!directory)
                val target = if (exists) {
                    uri
                } else {
                    Docs.createDocument(
                        resolver,
                        uri,
                        if (writing) "application/octet-stream" else Docs.Document.MIME_TYPE_DIR,
                        args.path.last(),
                    ) ?: throw IOException()
                }
                resolver.query(target, projection, null, null, null)?.use { cursor ->
                    require(cursor.moveToFirst() && cursor.getString(1) == args.path.last())
                } ?: throw IOException()
                if (writing) {
                    val input = args.bytes ?: throw IOException()
                    require(input.size <= 67108864 && input.all { it in 0..255 })
                    val bytes = ByteArray(input.size) { input[it].toByte() }
                    try {
                        resolver.openFileDescriptor(target, "rwt")?.use { descriptor ->
                            FileOutputStream(descriptor.fileDescriptor).use {
                                it.write(bytes)
                                it.flush()
                                it.fd.sync()
                            }
                        } ?: throw IOException()
                    } finally {
                        bytes.fill(0)
                    }
                }
            }
            "remove_file", "remove_dir" -> {
                require(exists && args.path.isNotEmpty())
                require(directory == (args.operation == "remove_dir"))
                if (directory) require(children(resolver, tree, id).isEmpty())
                require(Docs.deleteDocument(resolver, uri))
            }
            "rename_file" -> {
                require(exists && !directory && args.path.isNotEmpty())
                val raw = args.bytes ?: throw IOException()
                require(raw.size in 1..180 && raw.all { it in 0..127 })
                val name = String(ByteArray(raw.size) { raw[it].toByte() }, Charsets.UTF_8)
                require(name != "." && name != ".." && name.all { it.isLetterOrDigit() || it in "-._" })
                require(children(resolver, tree, parentId).none { it.second == name })
                val renamed = Docs.renameDocument(resolver, uri, name) ?: throw IOException()
                resolver.query(renamed, projection, null, null, null)?.use { cursor ->
                    require(cursor.moveToFirst() && cursor.getString(1) == name && cursor.getString(2) != Docs.Document.MIME_TYPE_DIR)
                } ?: throw IOException()
            }
            "cleanup_capable" -> {
                require(exists && !directory && args.path.isNotEmpty())
                resolver.query(uri, arrayOf(Docs.Document.COLUMN_FLAGS), null, null, null)?.use { cursor ->
                    require(cursor.moveToFirst())
                    val flags = cursor.getInt(0)
                    require(flags and Docs.Document.FLAG_SUPPORTS_RENAME != 0 && flags and Docs.Document.FLAG_SUPPORTS_DELETE != 0)
                } ?: throw IOException()
            }
            "remove_checked" -> {
                require(exists && !directory && args.path.isNotEmpty() && args.offset in 0..68719476736L)
                val expected = args.bytes ?: throw IOException()
                require(expected.size == 32 && expected.all { it in 0..255 })
                val digest = MessageDigest.getInstance("SHA-256")
                var count = 0L
                resolver.openInputStream(uri)?.use { input ->
                    val buffer = ByteArray(262144)
                    while (true) {
                        val size = input.read(buffer)
                        if (size < 0) break
                        require(size > 0)
                        count += size
                        require(count <= args.offset)
                        digest.update(buffer, 0, size)
                    }
                    buffer.fill(0)
                } ?: throw IOException()
                require(count == args.offset && MessageDigest.isEqual(digest.digest(), ByteArray(32) { expected[it].toByte() }))
                require(children(resolver, tree, parentId).singleOrNull { it.second == args.path.last() }?.first == id)
                require(Docs.deleteDocument(resolver, uri))
            }
            "sync" -> require(exists && directory)
            else -> throw IllegalArgumentException()
        }
        return reply
    }
}
