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

    data class Chunk(val bytes: ByteArray, val done: Boolean)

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
        offset += count
        return Chunk(if (count == buffer.size) buffer else buffer.copyOf(count), ended)
    }

    fun write(expected: Int, bytes: ByteArray): Int {
        check(!closed && output != null && expected == offset)
        require(bytes.size in 1..CHUNK_BYTES && bytes.size <= limit - offset)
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
