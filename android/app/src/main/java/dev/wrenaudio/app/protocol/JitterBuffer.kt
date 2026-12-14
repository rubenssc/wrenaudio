package dev.wrenaudio.app.protocol

import kotlin.math.abs
import kotlin.math.ceil

sealed interface PopOutcome<out T> {
    data class Frame<T>(val value: T) : PopOutcome<T>
    data object MissingForPlc : PopOutcome<Nothing>
    data object Underrun : PopOutcome<Nothing>
}

data class JitterStats(
    val jitterMs: Double,
    val targetDepthMs: UInt,
    val bufferedFrames: Int,
    val received: ULong,
    val dropped: ULong,
    val missing: ULong,
    val underruns: ULong,
)

class AdaptiveJitterBuffer<T : Any>(
    private val frameMs: UInt,
    private val minMs: UInt,
    private val maxMs: UInt,
) {
    init {
        require(frameMs > 0u && minMs <= maxMs)
    }

    private fun depth(ms: UInt): UInt = (ms / frameMs + if (ms % frameMs == 0u) 0u else 1u).coerceAtLeast(1u)
    private fun distance(seq: UInt, origin: UInt): Int = (seq - origin).toInt()

    private class Slot<T>(var seq: UInt = 0u, var frame: T? = null)

    private val capacity = (depth(maxMs).toULong() * 2uL).coerceAtMost(Int.MAX_VALUE.toULong()).toInt()
    // Allocate the slot objects once; a null frame marks an empty slot.
    private val slots: Array<Slot<T>?> = Array(slotCount(capacity)) { Slot() }
    private val mask = slots.size - 1
    private var len = 0
    // Removal only advances the head, so this stays valid until len reaches zero.
    private var furthest = 0u
    private var hasNext = false
    private var next = 0u
    private var hasTiming = false
    private var lastSeq = 0u
    private var lastArrivalMs = 0uL
    private var playing = false
    private var hasPlayed = false
    private var jitterMs = 0.0
    private var targetDepthMs = minMs
    private var received = 0uL
    private var dropped = 0uL
    private var missing = 0uL
    private var underruns = 0uL

    private fun slotCount(capacity: Int): Int {
        require(capacity <= (1 shl 30))
        return Integer.highestOneBit(capacity - 1) shl 1
    }

    private fun slot(seq: UInt): Slot<T> = checkNotNull(slots[seq.toInt() and mask])

    private fun get(seq: UInt): T? {
        val slot = slot(seq)
        return if (slot.seq == seq) slot.frame else null
    }

    private fun remove(seq: UInt): T? {
        val slot = slot(seq)
        if (slot.seq != seq) return null
        val frame = slot.frame ?: return null
        slot.frame = null
        len--
        return frame
    }

    private fun queuedSpanFrames(): Int = if (len == 0) 0 else
        (furthest - next).coerceAtMost((capacity - 1).toUInt()).toInt() + 1

    /** Arrival time is measured on a monotonic clock in milliseconds. */
    fun push(seq: UInt, arrivalMs: ULong, frame: T): Boolean {
        var origin = if (hasNext) next else seq
        val offset = distance(seq, origin)
        if (get(seq) != null || (offset < 0 && hasPlayed)) {
            dropped++
            return false
        }
        if (offset >= capacity) {
            dropped += len.toULong()
            for (slot in slots) slot?.frame = null
            len = 0
            playing = false
            hasPlayed = false
            hasTiming = false
            origin = seq
        } else if (offset < 0) {
            if (len != 0 && furthest - seq >= capacity.toUInt()) {
                dropped++
                return false
            }
            origin = seq
        }
        next = origin
        hasNext = true
        val timingOffset = distance(seq, lastSeq)
        if (!hasTiming || timingOffset > 0) {
            if (hasTiming) {
                val expected = timingOffset.toDouble() * frameMs.toDouble()
                val elapsed = (arrivalMs - lastArrivalMs.coerceAtMost(arrivalMs)).toDouble()
                val delta = abs(elapsed - expected)
                val divisor = if (delta > jitterMs) 8.0 else 32.0
                jitterMs += (delta - jitterMs) / divisor
            }
            hasTiming = true
            lastSeq = seq
            lastArrivalMs = arrivalMs
        }
        targetDepthMs = ceil(minMs.toDouble() + 4.0 * jitterMs)
            .coerceIn(minMs.toDouble(), maxMs.toDouble()).toUInt()
        if (len == 0 || distance(seq, furthest) > 0) furthest = seq
        val slot = slot(seq)
        slot.seq = seq
        slot.frame = frame
        len++
        received++
        return true
    }

    /**
     * Call once per codec frame on the playout clock.
     * When [allowImmediateStart] is true, an external prefill gate owns startup depth
     * and playback may begin as soon as any frame is queued.
     */
    fun pop(allowImmediateStart: Boolean = false): PopOutcome<T> {
        val origin = next
        if (hasNext) {
            if (!playing) {
                playing = if (allowImmediateStart) {
                    len > 0
                } else {
                    queuedSpanFrames().toUInt() >= depth(targetDepthMs)
                }
            }
            if (playing && len != 0) {
                hasPlayed = true
                next = origin + 1u
                remove(origin)?.let { return PopOutcome.Frame(it) }
                missing++
                return PopOutcome.MissingForPlc
            }
        }
        playing = false
        underruns++
        return PopOutcome.Underrun
    }

    /** After a PLC outcome, this can supply the following frame for in-band FEC. */
    fun peekNext(): T? = if (hasNext) get(next) else null

    fun bufferedMs(): UInt = bufferedSpanMs()

    /** Playout duration through the furthest queued packet, including gaps. */
    fun bufferedSpanMs(): UInt = (queuedSpanFrames().toULong() * frameMs.toULong())
        .coerceAtMost(UInt.MAX_VALUE.toULong()).toUInt()

    fun targetDepthMs(): UInt = targetDepthMs

    /** Re-anchor jitter timing across sparse DTX silence intervals. */
    fun resetTiming() {
        hasTiming = false
    }

    /** Drop old queued frames while playing; skipped gaps are not packet drops. */
    fun trimExcess(maxFrames: Int): Int {
        if (!playing) return 0
        val skip = (queuedSpanFrames() - maxFrames.coerceAtLeast(0)).coerceAtLeast(0)
        var removed = 0
        repeat(skip) {
            if (remove(next) != null) removed++
            next++
        }
        dropped += removed.toULong()
        return removed
    }

    fun stats() = JitterStats(jitterMs, targetDepthMs, len, received, dropped, missing, underruns)
}
