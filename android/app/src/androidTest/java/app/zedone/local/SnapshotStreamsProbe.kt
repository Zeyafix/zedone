package app.zedone.local

import android.app.Activity
import android.app.Instrumentation
import android.os.Bundle
import java.io.ByteArrayInputStream
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest

fun verifySnapshotStreams(instrumentation: Instrumentation) {
    val result = Bundle()
    try {
        fun fails(action: () -> Unit) {
            var failed = false
            try {
                action()
            } catch (_: Exception) {
                failed = true
            }
            check(failed)
        }
        val limit = 128 * 1024 * 1024
        var peak = 0L
        for (size in listOf(1, SnapshotTransfer.CHUNK_BYTES, SnapshotTransfer.CHUNK_BYTES + 1, 18 * 1024 * 1024, limit)) {
            var read = 0
            var inputClosed = false
            var outputClosed = false
            val expected = MessageDigest.getInstance("SHA-256")
            val actual = MessageDigest.getInstance("SHA-256")
            val input = object : InputStream() {
                override fun read(): Int = error("Bulk reads required")
                override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
                    check(length <= SnapshotTransfer.CHUNK_BYTES)
                    if (read == size) return -1
                    val count = minOf(length, size - read, 8191)
                    for (i in 0 until count) buffer[offset + i] = ((read + i) % 251).toByte()
                    expected.update(buffer, offset, count)
                    read += count
                    return count
                }

                override fun close() {
                    inputClosed = true
                }
            }
            val output = object : OutputStream() {
                override fun write(byte: Int) = error("Bulk writes required")
                override fun write(buffer: ByteArray, offset: Int, length: Int) {
                    check(length <= SnapshotTransfer.CHUNK_BYTES)
                    actual.update(buffer, offset, length)
                }

                override fun close() {
                    outputClosed = true
                }
            }
            val reader = SnapshotTransfer(limit, input = input)
            val writer = SnapshotTransfer(limit, output = output)
            while (true) {
                val chunk = reader.read(writer.offset)
                check(chunk.bytes.size <= SnapshotTransfer.CHUNK_BYTES)
                if (chunk.bytes.isNotEmpty()) check(writer.write(writer.offset, chunk.bytes) == reader.offset)
                peak = maxOf(peak, Runtime.getRuntime().totalMemory() - Runtime.getRuntime().freeMemory())
                if (chunk.done) break
            }
            reader.close(false)
            writer.close(true)
            check(read == size && writer.offset == size && inputClosed && outputClosed)
            check(expected.digest().contentEquals(actual.digest()))
        }
        for (size in listOf(0, 4)) {
            val reader = SnapshotTransfer(3, input = ByteArrayInputStream(ByteArray(size)))
            fails { reader.read(0) }
            reader.close(false)
        }
        val reader = SnapshotTransfer(3, input = ByteArrayInputStream(byteArrayOf(0, 127, -1)))
        fails { reader.read(1) }
        check(reader.read(0).bytes.contentEquals(byteArrayOf(0, 127, -1)))
        reader.close(false)
        fails { reader.read(3) }
        val writer = SnapshotTransfer(2, output = java.io.ByteArrayOutputStream())
        for (size in listOf(0, 3, SnapshotTransfer.CHUNK_BYTES + 1)) {
            fails { writer.write(0, ByteArray(size)) }
        }
        fails { writer.write(1, byteArrayOf(0)) }
        check(writer.write(0, byteArrayOf(0, -1)) == 2)
        fails { writer.write(0, byteArrayOf(0)) }
        fails { writer.write(2, byteArrayOf(0)) }
        writer.close(false)
        fails { writer.write(2, byteArrayOf(0)) }
        var closed = false
        val failedOutput = SnapshotTransfer(
            3,
            output = object : OutputStream() {
                override fun write(byte: Int) {
                    throw java.io.IOException()
                }

                override fun flush() {
                    throw java.io.IOException()
                }

                override fun close() {
                    closed = true
                }
            },
        )
        fails { failedOutput.write(0, byteArrayOf(0)) }
        fails { failedOutput.close(true) }
        check(closed)
        result.putString("zedone_snapshot_streams", "passed")
        result.putLong("observed_java_used_peak_bytes", peak)
        instrumentation.finish(Activity.RESULT_OK, result)
    } catch (error: Throwable) {
        result.putString("zedone_snapshot_streams", "failed")
        result.putString("failure", error.toString())
        instrumentation.finish(Activity.RESULT_CANCELED, result)
    }
}
