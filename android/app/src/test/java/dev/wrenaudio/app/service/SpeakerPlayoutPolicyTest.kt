package dev.wrenaudio.app.service

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.PriorityQueue
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

class SpeakerPlayoutPolicyTest {

    private enum class Mode(val frameMs: Int, val frameSamples: Int, val rawPcm: Boolean) {
        RAW_PCM_5MS(5, 240, true),
        OPUS_5MS(5, 240, false),
        OPUS_10MS(10, 480, false),
    }

    private data class SimResult(
        val playedFrames: Int,
        val postStartupZeroFrames: Long,
        val postStartupStalls: Int,
        val plcOrFec: Int,
        val dropped: Long,
        val missing: Long,
        val avgBufMs: Double,
        val maxBufMs: Double,
        val finalDriftRatio: Double,
    )

    private class NativePlaybackModel(private val frameSamples: Int) {
        companion object {
            const val RATE = 48_000
            const val PLAYBACK_CAPACITY_SAMPLES = 8192
            const val MAX_RESAMPLED_FRAMES = 480 + 8
            const val MAX_QUEUEABLE_FRAMES = (PLAYBACK_CAPACITY_SAMPLES - 2 * MAX_RESAMPLED_FRAMES) / 2
        }

        var queuedFrames: Int = 0
            private set
        private var speakerPhase: Double = 0.0
        var driftRatio: Double = 1.0
            private set
        private var driftErrorMs: Double = 0.0
        private var driftIntegral: Double = 0.0

        fun updateBufferHint(totalBufferedFrames: Int, targetFrames: Int) {
            if (totalBufferedFrames <= 0 || targetFrames <= 0) return
            val tickScale = frameSamples.toDouble() / 480.0
            val errorMs = (totalBufferedFrames.toDouble() - targetFrames.toDouble()) / (RATE / 1000.0)
            driftErrorMs += (0.025 * tickScale) * (errorMs - driftErrorMs)
            driftIntegral = (driftIntegral + driftErrorMs * (3.0e-8 * tickScale)).coerceIn(-0.0012, 0.0012)
            val command = (driftErrorMs * 0.00004 + driftIntegral).coerceIn(-0.0015, 0.0015)
            driftRatio += (0.08 * tickScale) * (1.0 + command - driftRatio)
        }

        fun writeFrame(): Boolean {
            if (queuedFrames > MAX_QUEUEABLE_FRAMES) return false
            val nominal = abs(driftRatio - 1.0) < 1e-6
            val count: Int
            if (nominal && speakerPhase < 1e-6) {
                count = frameSamples
                speakerPhase = 0.0
            } else {
                val limit = if (nominal) frameSamples - speakerPhase.toInt() else MAX_RESAMPLED_FRAMES
                val step = if (nominal) (frameSamples - speakerPhase) / limit else driftRatio
                var c = 0
                while (c < limit && (nominal || speakerPhase < frameSamples)) {
                    c++
                    speakerPhase += step
                }
                speakerPhase = if (nominal) 0.0 else max(0.0, speakerPhase - frameSamples)
                count = c
            }
            if (queuedFrames + count > PLAYBACK_CAPACITY_SAMPLES / 2) return false
            queuedFrames += count
            return true
        }

        fun onAudioReady(callbackFrames: Int): Int {
            val copied = min(queuedFrames, callbackFrames)
            queuedFrames -= copied
            return callbackFrames - copied
        }
    }

    private enum class EventKind { PACKET_ARRIVE, PLAYOUT_TICK, OBOE_CALLBACK }

    private data class Event(
        val timeMs: Double,
        val kind: EventKind,
        val seq: UInt = 0u,
    ) : Comparable<Event> {
        override fun compareTo(other: Event): Int {
            val cmp = timeMs.compareTo(other.timeMs)
            if (cmp != 0) return cmp
            val kindCmp = kind.ordinal.compareTo(other.kind.ordinal)
            if (kindCmp != 0) return kindCmp
            return seq.compareTo(other.seq)
        }
    }

    private fun runSim(
        mode: Mode,
        callbackFrames: Int,
        pcClockPpm: Double = 0.0,
        stallsMs: List<Pair<Double, Double>> = emptyList(),
        reorderDelayMs: Map<UInt, Double> = emptyMap(),
        dropSeqs: Set<UInt> = emptySet(),
        pauseWindowMs: Pair<Double, Double>? = null,
        delayedTickMs: Pair<Double, Double>? = null, // (atTimeMs, delayMs)
        maxBatches: Int? = null,
        durationMs: Double = 30_000.0,
        measureAfterMs: Double = 0.0,
    ): SimResult {
        val policy = SpeakerPlayoutPolicy<Int>(mode.frameMs, 48_000, rawPcm = mode.rawPcm)
        val native = NativePlaybackModel(mode.frameSamples)
        val queue = PriorityQueue<Event>()

        val batchPeriodMs = 10.0 / (1.0 + pcClockPpm * 1e-6)
        val packetsPerBatch = 10 / mode.frameMs
        var seq = 0u
        var batchIdx = 0
        while (true) {
            if (maxBatches != null && batchIdx >= maxBatches) break
            val sendTimeMs = batchIdx * batchPeriodMs
            if (sendTimeMs > durationMs) break
            val inPause = pauseWindowMs != null &&
                sendTimeMs >= pauseWindowMs.first && sendTimeMs < pauseWindowMs.second
            if (!inPause) {
                val lanJitter = ((batchIdx * 37) % 7 - 3) * 0.1
                var arrivalMs = sendTimeMs + 1.0 + lanJitter
                for ((stallStart, stallDur) in stallsMs) {
                    val stallEnd = stallStart + stallDur
                    if (arrivalMs >= stallStart && arrivalMs < stallEnd) {
                        arrivalMs = stallEnd + 0.05 * (batchIdx % 5)
                        break
                    }
                }
                repeat(packetsPerBatch) {
                    if (seq !in dropSeqs) {
                        val extraDelay = reorderDelayMs[seq] ?: 0.0
                        queue.add(Event(arrivalMs + extraDelay, EventKind.PACKET_ARRIVE, seq))
                    }
                    seq++
                }
            }
            batchIdx++
        }

        var playoutTime = mode.frameMs.toDouble()
        var tickDelayApplied = false
        while (playoutTime <= durationMs) {
            if (!tickDelayApplied && delayedTickMs != null && playoutTime >= delayedTickMs.first) {
                playoutTime += delayedTickMs.second
                tickDelayApplied = true
                if (playoutTime > durationMs) break
            }
            queue.add(Event(playoutTime, EventKind.PLAYOUT_TICK))
            playoutTime += mode.frameMs.toDouble()
        }

        val cbPeriodMs = callbackFrames.toDouble() / 48.0
        var cbTime = cbPeriodMs
        while (cbTime <= durationMs) {
            queue.add(Event(cbTime, EventKind.OBOE_CALLBACK))
            cbTime += cbPeriodMs
        }

        var started = false
        var inStall = false
        var playedFrames = 0
        var postStartupZeroFrames = 0L
        var postStartupStalls = 0
        var plcOrFec = 0
        var bufSumMs = 0.0
        var bufSamples = 0
        var maxBufMs = 0.0

        while (queue.isNotEmpty()) {
            val ev = queue.poll()!!
            when (ev.kind) {
                EventKind.PACKET_ARRIVE -> {
                    policy.push(ev.seq, ev.timeMs.toLong().coerceAtLeast(0L).toULong(), 1)
                }

                EventKind.PLAYOUT_TICK -> {
                    var queued = native.queuedFrames
                    val plan = policy.prepareTick(queued)
                    if (started && ev.timeMs >= measureAfterMs) {
                        val totalMs = plan.totalBufferedFrames / 48.0
                        bufSumMs += totalMs
                        bufSamples++
                        if (totalMs > maxBufMs) maxBufMs = totalMs
                    }
                    if (plan.driftTargetFrames > 0) {
                        native.updateBufferHint(plan.totalBufferedFrames, plan.driftTargetFrames)
                    }
                    while (queued < policy.nativeTargetFrames) {
                        val kind = policy.popForNative(queued)
                        if (kind == SpeakerPopKind.NONE) break
                        if (kind == SpeakerPopKind.FRAME) {
                            playedFrames++
                        } else {
                            plcOrFec++
                        }
                        if (!native.writeFrame()) break
                        queued += policy.frameSamples
                    }
                }

                EventKind.OBOE_CALLBACK -> {
                    val hadAudio = native.queuedFrames > 0
                    val zeroFilled = native.onAudioReady(callbackFrames)
                    if (!started && hadAudio) started = true
                    if (started && ev.timeMs >= measureAfterMs) {
                        if (zeroFilled > 0) {
                            postStartupZeroFrames += zeroFilled
                            if (!inStall) {
                                inStall = true
                                postStartupStalls++
                            }
                        } else {
                            inStall = false
                        }
                    }
                }
            }
        }

        val st = policy.stats()
        return SimResult(
            playedFrames = playedFrames,
            postStartupZeroFrames = postStartupZeroFrames,
            postStartupStalls = postStartupStalls,
            plcOrFec = plcOrFec,
            dropped = st.dropped.toLong(),
            missing = st.missing.toLong(),
            avgBufMs = if (bufSamples > 0) bufSumMs / bufSamples else 0.0,
            maxBufMs = maxBufMs,
            finalDriftRatio = native.driftRatio,
        )
    }

    @Test
    fun steadyAndSkewStayContinuousAndBounded() {
        for (mode in Mode.entries) {
            val expectedRange = if (mode.rawPcm) 110.0..135.0 else 55.0..85.0
            for (cb in listOf(192, 240, 256)) {
                for (ppm in listOf(-150.0, 0.0, 150.0)) {
                    val r = runSim(mode, cb, pcClockPpm = ppm)
                    assertEquals("${mode.name} cb=$cb ppm=$ppm zeroFrames", 0L, r.postStartupZeroFrames)
                    assertEquals("${mode.name} cb=$cb ppm=$ppm plc", 0, r.plcOrFec)
                    assertEquals("${mode.name} cb=$cb ppm=$ppm dropped", 0L, r.dropped)
                    assertTrue("${mode.name} cb=$cb ppm=$ppm avgMs=${r.avgBufMs}", r.avgBufMs in expectedRange)
                }
            }
        }
    }

    @Test
    fun nineStallWifiTraceHasZeroPostStartStarvationAndDrops() {
        val stalls = listOf(
            3_000.0 to 35.0,
            6_000.0 to 45.0,
            9_000.0 to 50.0,
            12_000.0 to 60.0,
            15_000.0 to 40.0,
            18_000.0 to 55.0,
            21_000.0 to 45.0,
            24_000.0 to 60.0,
            27_000.0 to 50.0,
        )
        for (mode in Mode.entries) {
            val maxBoundMs = if (mode.rawPcm) 235.0 else 165.0
            for ((cb, ppm) in listOf(192 to 0.0, 240 to -150.0, 192 to 150.0, 256 to 0.0)) {
                val r = runSim(mode, cb, pcClockPpm = ppm, stallsMs = stalls)
                println(
                    "9-STALL ${mode.name} cb=$cb ppm=$ppm: zero=${r.postStartupZeroFrames} " +
                        "stalls=${r.postStartupStalls} plc=${r.plcOrFec} drop=${r.dropped} " +
                        "avgMs=${"%.1f".format(r.avgBufMs)} maxMs=${"%.1f".format(r.maxBufMs)} " +
                        "drift=${"%.5f".format(r.finalDriftRatio)}",
                )
                assertTrue("${mode.name} cb=$cb ppm=$ppm played=${r.playedFrames}", r.playedFrames >= (29_500 / mode.frameMs))
                assertEquals("${mode.name} cb=$cb ppm=$ppm zeroFrames", 0L, r.postStartupZeroFrames)
                assertEquals("${mode.name} cb=$cb ppm=$ppm stalls", 0, r.postStartupStalls)
                assertEquals("${mode.name} cb=$cb ppm=$ppm plc", 0, r.plcOrFec)
                assertEquals("${mode.name} cb=$cb ppm=$ppm drops", 0L, r.dropped)
                assertTrue("${mode.name} cb=$cb ppm=$ppm drift=${r.finalDriftRatio}", abs(r.finalDriftRatio - 1.0) <= 0.0015)
                assertTrue("${mode.name} cb=$cb ppm=$ppm bounded maxMs=${r.maxBufMs}", r.maxBufMs <= maxBoundMs)
            }
        }
    }

    @Test
    fun losslessSurvives90To110msCatchupStallsWith256FrameCallbacks() {
        val heavyStalls = listOf(
            3_000.0 to 90.0,
            8_000.0 to 100.0,
            14_000.0 to 110.0,
            20_000.0 to 100.0,
            25_000.0 to 110.0,
        )
        for (ppm in listOf(-150.0, 0.0, 150.0)) {
            val r = runSim(Mode.RAW_PCM_5MS, callbackFrames = 256, pcClockPpm = ppm, stallsMs = heavyStalls)
            println(
                "LOSSLESS-110MS ppm=$ppm: zero=${r.postStartupZeroFrames} stalls=${r.postStartupStalls} " +
                    "plc=${r.plcOrFec} drop=${r.dropped} avgMs=${"%.1f".format(r.avgBufMs)} " +
                    "maxMs=${"%.1f".format(r.maxBufMs)} drift=${"%.5f".format(r.finalDriftRatio)}",
            )
            assertTrue("played=${r.playedFrames}", r.playedFrames >= 5_900)
            assertEquals("ppm=$ppm zeroFrames", 0L, r.postStartupZeroFrames)
            assertEquals("ppm=$ppm stalls", 0, r.postStartupStalls)
            assertEquals("ppm=$ppm plc", 0, r.plcOrFec)
            assertEquals("ppm=$ppm drops", 0L, r.dropped)
            assertTrue("ppm=$ppm drift=${r.finalDriftRatio}", abs(r.finalDriftRatio - 1.0) <= 0.0015)
            assertTrue("ppm=$ppm maxMs=${r.maxBufMs}", r.maxBufMs <= 235.0)
        }
    }

    @Test
    fun losslessSurvives40msDelayedPlayoutTickWith256FrameCallbacks() {
        val r = runSim(
            mode = Mode.RAW_PCM_5MS,
            callbackFrames = 256,
            delayedTickMs = 2_000.0 to 40.0,
            durationMs = 6_000.0,
        )
        assertEquals("delayed tick zeroFrames", 0L, r.postStartupZeroFrames)
        assertEquals("delayed tick stalls", 0, r.postStartupStalls)
        assertEquals("delayed tick drops", 0L, r.dropped)
        assertTrue("delayed tick avgMs=${r.avgBufMs}", r.avgBufMs in 110.0..145.0)
    }

    @Test
    fun veryLongOutageWithDelayedBurstRemainsBounded() {
        for (mode in Mode.entries) {
            val ceilingMs = if (mode.rawPcm) 235.0 else 190.0
            // 1.5s outage followed by a 200ms delayed burst arriving all at once.
            val r = runSim(
                mode = mode,
                callbackFrames = 256,
                pauseWindowMs = 2_000.0 to 3_500.0,
                stallsMs = listOf(3_500.0 to 200.0),
                durationMs = 8_000.0,
                measureAfterMs = 3_900.0,
            )
            assertEquals("${mode.name} post-outage zeroFrames", 0L, r.postStartupZeroFrames)
            assertTrue("${mode.name} post-outage bounded maxMs=${r.maxBufMs}", r.maxBufMs <= ceilingMs)
        }
    }

    @Test
    fun shortReorderDefersGapAndRealLossTriggersPlcWithoutStarvation() {
        for (mode in Mode.entries) {
            val targetSeq = (1000 / mode.frameMs).toUInt()
            val reordered = runSim(
                mode = mode,
                callbackFrames = 192,
                reorderDelayMs = mapOf(targetSeq to 12.0),
                durationMs = 3_000.0,
            )
            assertEquals("${mode.name} no early PLC", 0, reordered.plcOrFec)
            assertEquals("${mode.name} no late drop", 0L, reordered.dropped)
            assertEquals("${mode.name} no zero fill", 0L, reordered.postStartupZeroFrames)

            val lost = runSim(
                mode = mode,
                callbackFrames = 192,
                dropSeqs = setOf(targetSeq),
                durationMs = 3_000.0,
            )
            assertEquals("${mode.name} real loss uses PLC/FEC once", 1, lost.plcOrFec)
            assertEquals("${mode.name} real loss does not starve", 0L, lost.postStartupZeroFrames)
        }
    }

    @Test
    fun shortClipWithHighJitterStillPlaysAfterIdleRelease() {
        val policy = SpeakerPlayoutPolicy<Int>(frameMs = 5, sampleRate = 48_000, rawPcm = true)
        // Two 5ms packets 50ms apart raise AdaptiveJitterBuffer.targetDepthMs above 10ms span.
        policy.push(0u, 0uL, 1)
        policy.push(1u, 50uL, 2)
        // Advance idle ticks past SHORT_CLIP_RELEASE_MS (60ms).
        repeat(13) { policy.prepareTick(0) }
        val popped = mutableListOf<Int>()
        while (true) {
            val kind = policy.popForNative(0)
            if (kind == SpeakerPopKind.NONE) break
            if (kind == SpeakerPopKind.FRAME) popped += policy.poppedFrame!!
        }
        assertEquals(listOf(1, 2), popped)
    }

    @Test
    fun shortClipPlaysOutWithoutWaitingForever() {
        for (mode in Mode.entries) {
            val batches = 3 // 30ms clip (< prefill floor)
            val expectedFrames = batches * (10 / mode.frameMs)
            val r = runSim(mode = mode, callbackFrames = 192, maxBatches = batches, durationMs = 500.0)
            assertEquals("${mode.name} short clip frames", expectedFrames, r.playedFrames)
        }
    }

    @Test
    fun prolongedPauseRebuffersAndResumesCleanly() {
        for (mode in Mode.entries) {
            val expectedRange = if (mode.rawPcm) 110.0..155.0 else 55.0..95.0
            val r = runSim(
                mode = mode,
                callbackFrames = 192,
                pauseWindowMs = 2_000.0 to 2_600.0,
                durationMs = 6_000.0,
                measureAfterMs = 2_800.0,
            )
            assertEquals("${mode.name} post-resume zeroFrames", 0L, r.postStartupZeroFrames)
            assertEquals("${mode.name} post-resume drops", 0L, r.dropped)
            assertTrue("${mode.name} post-resume avgMs=${r.avgBufMs}", r.avgBufMs in expectedRange)
        }
    }
}
