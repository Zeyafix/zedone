package app.zedone.local

import java.io.InputStream
import java.io.OutputStream

internal class InvalidSnapshot : Exception()

internal class SnapshotTransfer(
    private val limit: Int,
    private val input: InputStream? = null,
    private val output: OutputStream? = null,
) {
    companion object {
        const val CHUNK_BYTES = 256 * 1024
    }

    var offset = 0
        private set
    private var ended = false
    private var closed = false

    data class Chunk(val archive: String, val offset: Int, val done: Boolean)

    fun read(expected: Int): Chunk {
        check(!closed && input != null && !ended && expected == offset)
        val buffer = ByteArray(minOf(CHUNK_BYTES, limit - offset + 1))
        var count = 0
        while (count < buffer.size) {
            val size = input.read(buffer, count, buffer.size - count)
            if (size < 0) {
                ended = true
                break
            }
            if (size == 0) throw java.io.IOException()
            count += size
        }
        if (count > limit - offset || count + offset == 0) throw InvalidSnapshot()
        val digits = "0123456789abcdef"
        val hex = CharArray(count * 2)
        for (i in 0 until count) {
            val byte = buffer[i].toInt() and 255
            hex[i * 2] = digits[byte ushr 4]
            hex[i * 2 + 1] = digits[byte and 15]
        }
        offset += count
        return Chunk(String(hex), offset, ended)
    }

    fun write(expected: Int, archive: String): Int {
        check(!closed && output != null && expected == offset)
        require(archive.isNotEmpty() && archive.length % 2 == 0 && archive.length <= CHUNK_BYTES * 2)
        require(archive.length / 2 <= limit - offset)
        val bytes = ByteArray(archive.length / 2)
        for (i in bytes.indices) {
            val high = "0123456789abcdef".indexOf(archive[i * 2])
            val low = "0123456789abcdef".indexOf(archive[i * 2 + 1])
            require(high >= 0 && low >= 0)
            bytes[i] = ((high shl 4) or low).toByte()
        }
        output.write(bytes)
        offset += bytes.size
        return offset
    }

    fun close(commit: Boolean) {
        if (closed) return
        closed = true
        try {
            if (commit && output != null) {
                check(offset > 0)
                output.flush()
            }
        } finally {
            try {
                input?.close()
            } finally {
                output?.close()
            }
        }
    }
}
