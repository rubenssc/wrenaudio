package dev.wrenaudio.app.audio

import dev.wrenaudio.app.protocol.CodecPreset
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicInteger

data class SpeakerPlaybackStats(
    val starvationEvents: Long = 0L,
    val starvationCallbacks: Long = 0L,
    val starvationZeroFrames: Long = 0L,
    val deviceXruns: Int = -1,
)

class NativeAudioEngine : AutoCloseable {
    private val micBuffer = ByteBuffer.allocateDirect(4096)
    private val speakerBuffer = ByteBuffer.allocateDirect(4096)
    private val micLock = Any()
    private val speakerLock = Any()
    private val lifecycleLock = Any()
    private val leases = AtomicInteger()
    private val drained = CountDownLatch(1)
    private val handle = nativeCreate().also { check(it != 0L) { "Could not create audio engine" } }

    // Keep the native handle alive without taking a lifecycle monitor on the hot path.
    private inline fun withHandle(call: (Long) -> Unit) {
        while (true) {
            val count = leases.get()
            if (count < 0) return
            if (leases.compareAndSet(count, count + 1)) break
        }
        try {
            call(handle)
        } finally {
            if (leases.decrementAndGet() == Int.MIN_VALUE) drained.countDown()
        }
    }

    fun startMic(codec: CodecPreset, noiseSuppression: Boolean, gainDb: Float): Boolean {
        synchronized(lifecycleLock) {
            withHandle {
                return nativeStartMic(it, codec.frameSamples.toInt(), codec == CodecPreset.RawPcm5ms, noiseSuppression, gainDb)
            }
        }
        return false
    }

    fun stopMic(): Boolean {
        synchronized(lifecycleLock) { withHandle { return nativeStopMic(it) } }
        return false
    }

    fun startSpeaker(codec: CodecPreset): Boolean {
        synchronized(lifecycleLock) {
            withHandle { return nativeStartSpeaker(it, codec.frameSamples.toInt(), codec == CodecPreset.RawPcm5ms) }
        }
        return false
    }

    fun stopSpeaker(): Boolean {
        synchronized(lifecycleLock) { withHandle { return nativeStopSpeaker(it) } }
        return false
    }

    fun setRecoveryPaused(paused: Boolean) = withHandle { nativeSetRecoveryPaused(it, paused) }

    fun setMicGain(gainDb: Float) = withHandle { nativeSetMicGain(it, gainDb) }

    fun setSpeakerGain(gain: Float) = withHandle { nativeSetSpeakerGain(it, gain) }

    fun queuedSpeakerFrames(): Int {
        withHandle { return nativeQueuedSpeakerFrames(it) }
        return 0
    }

    fun waitReadEncodedMicFrame(destination: ByteArray): Int {
        synchronized(micLock) {
            withHandle {
                val capacity = minOf(destination.size, micBuffer.capacity())
                if (capacity == 0) return 0
                val size = nativeWaitReadEncodedMicFrame(it, micBuffer, capacity, MIC_WAIT_MS)
                if (size > 0) {
                    micBuffer.clear()
                    micBuffer.get(destination, 0, size)
                }
                return size
            }
        }
        return 0
    }

    fun wakeMic() = withHandle(::nativeWakeMic)

    fun isLastMicFrameSilent(): Boolean {
        withHandle { return nativeIsLastMicFrameSilent(it) }
        return false
    }

    fun writeEncodedSpeakerFrame(source: ByteArray, size: Int = source.size): Boolean =
        writeSpeaker(source, size, fec = false)

    fun writeEncodedSpeakerFec(source: ByteArray, size: Int = source.size): Boolean =
        writeSpeaker(source, size, fec = true)

    private fun writeSpeaker(source: ByteArray, size: Int, fec: Boolean): Boolean {
        if (size <= 0 || size > source.size || size > speakerBuffer.capacity()) return false
        synchronized(speakerLock) {
            withHandle {
                speakerBuffer.clear()
                speakerBuffer.put(source, 0, size)
                return if (fec) nativeWriteEncodedSpeakerFec(it, speakerBuffer, size)
                else nativeWriteEncodedSpeakerFrame(it, speakerBuffer, size)
            }
        }
        return false
    }

    fun decodeSpeakerPlc(): Boolean {
        withHandle { return nativeDecodeSpeakerPlc(it) }
        return false
    }

    fun updateSpeakerDriftHint(totalBufferedFrames: Int, targetFrames: Int) = withHandle {
        nativeUpdateSpeakerDriftHint(it, totalBufferedFrames, targetFrames)
    }

    fun speakerPlaybackStats(): SpeakerPlaybackStats {
        val values = LongArray(4) { -1L }
        withHandle {
            nativeGetSpeakerPlaybackStats(it, values)
            return SpeakerPlaybackStats(
                starvationEvents = values[0],
                starvationCallbacks = values[1],
                starvationZeroFrames = values[2],
                deviceXruns = values[3].toInt(),
            )
        }
        return SpeakerPlaybackStats()
    }

    /** Upper and lower halves contain the mic and speaker peaks in Q15 units. */
    fun packedLevels(): Long {
        withHandle { return nativeGetLevels(it) }
        return 0L
    }

    override fun close() {
        synchronized(lifecycleLock) {
            val count = leases.getAndUpdate { it or Int.MIN_VALUE }
            if (count < 0) return
            nativeWakeMic(handle)
            var interrupted = false
            if (count > 0) {
                while (true) {
                    try {
                        drained.await()
                        break
                    } catch (_: InterruptedException) {
                        interrupted = true
                    }
                }
            }
            nativeDestroy(handle)
            if (interrupted) Thread.currentThread().interrupt()
        }
    }

    private external fun nativeCreate(): Long
    private external fun nativeDestroy(handle: Long)
    private external fun nativeStartMic(handle: Long, samples: Int, raw: Boolean, ns: Boolean, gain: Float): Boolean
    private external fun nativeStopMic(handle: Long): Boolean
    private external fun nativeStartSpeaker(handle: Long, samples: Int, raw: Boolean): Boolean
    private external fun nativeStopSpeaker(handle: Long): Boolean
    private external fun nativeSetRecoveryPaused(handle: Long, paused: Boolean)
    private external fun nativeSetMicGain(handle: Long, gain: Float)
    private external fun nativeSetSpeakerGain(handle: Long, gain: Float)
    private external fun nativeQueuedSpeakerFrames(handle: Long): Int
    private external fun nativeWaitReadEncodedMicFrame(handle: Long, buffer: ByteBuffer, capacity: Int, timeoutMs: Int): Int
    private external fun nativeWakeMic(handle: Long)
    private external fun nativeIsLastMicFrameSilent(handle: Long): Boolean
    private external fun nativeWriteEncodedSpeakerFrame(handle: Long, buffer: ByteBuffer, size: Int): Boolean
    private external fun nativeWriteEncodedSpeakerFec(handle: Long, buffer: ByteBuffer, size: Int): Boolean
    private external fun nativeUpdateSpeakerDriftHint(handle: Long, totalBufferedFrames: Int, targetFrames: Int)
    private external fun nativeGetSpeakerPlaybackStats(handle: Long, out: LongArray)
    private external fun nativeDecodeSpeakerPlc(handle: Long): Boolean
    private external fun nativeGetLevels(handle: Long): Long

    companion object {
        private const val MIC_WAIT_MS = 50
        init { System.loadLibrary("wrenaudio_native") }
    }
}
