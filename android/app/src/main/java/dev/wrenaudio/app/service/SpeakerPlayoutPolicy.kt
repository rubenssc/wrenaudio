package dev.wrenaudio.app.service

import dev.wrenaudio.app.protocol.AdaptiveJitterBuffer
import dev.wrenaudio.app.protocol.JitterStats
import dev.wrenaudio.app.protocol.PopOutcome
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min

internal enum class SpeakerPopKind { NONE, FRAME, FEC, PLC }

internal data class SpeakerTickPlan(
    val totalBufferedFrames: Int,
    val driftTargetFrames: Int, // <= 0 means skip drift hint on this tick
)

/**
 * Coordinates prefill, adaptive total buffer target, native queue refill,
 * drift hint target, combined-buffer trimming, and short-reorder gap deferral
 * for PC -> Android speaker playout.
 */
internal class SpeakerPlayoutPolicy<T : Any>(
    val frameMs: Int,
    val sampleRate: Int = 48_000,
    val rawPcm: Boolean = false,
) {
    val frameSamples: Int = sampleRate * frameMs / 1000
    val nativeTargetMs: Int = if (rawPcm) LOSSLESS_NATIVE_TARGET_MS else OPUS_NATIVE_TARGET_MS
    val nativeTargetFrames: Int = sampleRate * nativeTargetMs / 1000
    val gapDeferFrames: Int = frameSamples + sampleRate * GAP_SAFETY_MS / 1000
    private val baseTotalFloorMs: Int = if (rawPcm) LOSSLESS_BASE_FLOOR_MS else OPUS_BASE_FLOOR_MS
    private val maxTotalTargetMs: Int = if (rawPcm) LOSSLESS_MAX_TARGET_MS else OPUS_MAX_TARGET_MS
    private val maxJitterMs: Int = if (rawPcm) LOSSLESS_MAX_JITTER_MS else OPUS_MAX_JITTER_MS
    private val hardCombinedCeilingMs: Int =
        if (rawPcm) LOSSLESS_HARD_COMBINED_MS else OPUS_HARD_COMBINED_MS
    private val nativeLowWaterFrames: Int = nativeTargetFrames - frameSamples
    private val framesPerMs: Int = sampleRate / 1000

    private val jitter = AdaptiveJitterBuffer<T>(
        frameMs = frameMs.toUInt(),
        minMs = frameMs.toUInt(),
        maxMs = maxJitterMs.toUInt(),
    )

    private var hasStarted = false
    private var prefilling = true
    private var trimOnFirstPop = false
    private var lastPrefillReceived = 0uL
    private var prefillIdleMs = 0
    private var stormMarginMs = 0.0
    private var lowWaterArmed = true
    private var currentTotalTargetMs = baseTotalFloorMs
    var poppedFrame: T? = null
        private set

    fun push(seq: UInt, arrivalMs: ULong, frame: T, dtx: Boolean = false): Boolean {
        if (dtx) jitter.resetTiming()
        val pushed = jitter.push(seq, arrivalMs, frame)
        if (dtx) jitter.resetTiming()
        return pushed
    }

    fun stats(): JitterStats = jitter.stats()

    fun totalTargetMs(): Int = currentTotalTargetMs

    fun totalBufferedMs(queuedNativeFrames: Int): Int =
        queuedNativeFrames / framesPerMs + jitter.bufferedSpanMs().toInt()

    fun prepareTick(queuedNativeFrames: Int): SpeakerTickPlan {
        val st = jitter.stats()
        val spanMs = jitter.bufferedSpanMs().toInt()

        // Cap jitter influence (ignore ordinary 10ms batch jitter <= 6ms) and add slow-decaying storm margin.
        val excessJitterMs = max(0.0, st.jitterMs - BATCH_JITTER_IGNORE_MS)
        val jitterContribution = min(MAX_JITTER_CONTRIBUTION_MS, excessJitterMs * 1.5)

        if (hasStarted && !prefilling) {
            if (spanMs == 0) {
                if (lowWaterArmed) {
                    stormMarginMs = min(MAX_STORM_MARGIN_MS, stormMarginMs + STORM_BUMP_MS)
                    lowWaterArmed = false
                }
            } else if (queuedNativeFrames >= nativeLowWaterFrames) {
                lowWaterArmed = true
                // Slow decay (~1 ms/s) so periodic Wi-Fi stalls retain headroom.
                stormMarginMs = max(0.0, stormMarginMs - (STORM_DECAY_MS_PER_SEC * frameMs / 1000.0))
            }
        }

        currentTotalTargetMs = (baseTotalFloorMs + ceil(jitterContribution + stormMarginMs).toInt())
            .coerceIn(baseTotalFloorMs, maxTotalTargetMs)

        // Trim based on combined buffered audio (~60ms above target + tolerance, hard-bounded).
        val queuedMs = queuedNativeFrames / framesPerMs
        val maxCombinedMs = (currentTotalTargetMs + TRIM_HEADROOM_MS + TRIM_TOLERANCE_MS)
            .coerceAtMost(hardCombinedCeilingMs)
        val allowedJitterMs = (maxCombinedMs - queuedMs).coerceAtLeast(frameMs)
        jitter.trimExcess((allowedJitterMs / frameMs).coerceAtLeast(1))

        val postTrimSpanMs = jitter.bufferedSpanMs().toInt()
        val totalBufferedFrames = queuedNativeFrames + postTrimSpanMs * framesPerMs

        // Re-arm prefill on genuine starvation (both native and jitter empty).
        if (hasStarted && !prefilling && queuedNativeFrames == 0 && postTrimSpanMs == 0) {
            prefilling = true
            prefillIdleMs = 0
            lastPrefillReceived = st.received
            jitter.resetTiming()
            if (lowWaterArmed) {
                stormMarginMs = min(MAX_STORM_MARGIN_MS, stormMarginMs + STORM_BUMP_MS)
                lowWaterArmed = false
            }
        }

        // Release prefill once total target is buffered, or after short-clip idle timeout.
        if (prefilling) {
            if (st.received != lastPrefillReceived) {
                lastPrefillReceived = st.received
                prefillIdleMs = 0
            } else if (postTrimSpanMs > 0) {
                prefillIdleMs += frameMs
            }
            val prefillGoalMs = currentTotalTargetMs.coerceAtMost(maxJitterMs - frameMs)
            if (postTrimSpanMs >= prefillGoalMs ||
                (postTrimSpanMs > 0 && prefillIdleMs >= SHORT_CLIP_RELEASE_MS)
            ) {
                prefilling = false
                prefillIdleMs = 0
                trimOnFirstPop = true
            }
        }

        val driftTargetFrames = if (!prefilling && hasStarted && totalBufferedFrames > 0) {
            currentTotalTargetMs * framesPerMs
        } else {
            0
        }

        return SpeakerTickPlan(
            totalBufferedFrames = totalBufferedFrames,
            driftTargetFrames = driftTargetFrames,
        )
    }

    /**
     * Decide the next playout action for the current refill step.
     * When returning [SpeakerPopKind.FRAME] or [SpeakerPopKind.FEC], [poppedFrame] holds
     * the popped or peeked frame until the next call (zero-allocation under caller's lock).
     */
    fun popForNative(queuedNativeFrames: Int): SpeakerPopKind {
        poppedFrame = null
        if (prefilling) return SpeakerPopKind.NONE
        if (jitter.bufferedSpanMs() == 0u) {
            if (queuedNativeFrames == 0 && hasStarted) {
                prefilling = true
                prefillIdleMs = 0
                lastPrefillReceived = jitter.stats().received
                jitter.resetTiming()
            }
            return SpeakerPopKind.NONE
        }
        // Defer missing head packet while native queue still has > one tick + safety.
        if (jitter.peekNext() == null && queuedNativeFrames > gapDeferFrames) {
            return SpeakerPopKind.NONE
        }
        return when (val outcome = jitter.pop(allowImmediateStart = true)) {
            is PopOutcome.Frame -> {
                hasStarted = true
                poppedFrame = outcome.value
                trimAfterPrefillIfNeeded(queuedNativeFrames)
                SpeakerPopKind.FRAME
            }
            PopOutcome.MissingForPlc -> {
                hasStarted = true
                val next = jitter.peekNext()
                poppedFrame = next
                trimAfterPrefillIfNeeded(queuedNativeFrames)
                if (next != null) SpeakerPopKind.FEC else SpeakerPopKind.PLC
            }
            PopOutcome.Underrun -> SpeakerPopKind.NONE
        }
    }

    private fun trimAfterPrefillIfNeeded(queuedNativeFrames: Int) {
        if (!trimOnFirstPop) return
        trimOnFirstPop = false
        // Prevent a large delayed catchup burst on rebuffer from doubling total latency.
        val combinedAfterPopMs = queuedNativeFrames / framesPerMs + frameMs + jitter.bufferedSpanMs().toInt()
        val rebufferCeilingMs = currentTotalTargetMs + TRIM_TOLERANCE_MS
        if (combinedAfterPopMs > rebufferCeilingMs) {
            val allowedRemainingMs = (currentTotalTargetMs - queuedNativeFrames / framesPerMs - frameMs)
                .coerceAtLeast(frameMs)
            jitter.trimExcess((allowedRemainingMs / frameMs).coerceAtLeast(1))
        }
    }

    companion object {
        const val OPUS_NATIVE_TARGET_MS = 30
        const val LOSSLESS_NATIVE_TARGET_MS = 55
        const val GAP_SAFETY_MS = 4
        const val OPUS_BASE_FLOOR_MS = 70
        const val OPUS_MAX_TARGET_MS = 115
        const val OPUS_MAX_JITTER_MS = 160
        const val OPUS_HARD_COMBINED_MS = 185
        const val LOSSLESS_BASE_FLOOR_MS = 120
        const val LOSSLESS_MAX_TARGET_MS = 150
        const val LOSSLESS_MAX_JITTER_MS = 240
        const val LOSSLESS_HARD_COMBINED_MS = 230
        const val TRIM_HEADROOM_MS = 60
        const val TRIM_TOLERANCE_MS = 10
        const val SHORT_CLIP_RELEASE_MS = 60
        private const val BATCH_JITTER_IGNORE_MS = 6.0
        private const val MAX_JITTER_CONTRIBUTION_MS = 15.0
        private const val MAX_STORM_MARGIN_MS = 30.0
        private const val STORM_BUMP_MS = 10.0
        private const val STORM_DECAY_MS_PER_SEC = 1.0
    }
}
