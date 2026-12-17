package dev.wrenaudio.app.ui

import dev.wrenaudio.app.data.PairedPc
import dev.wrenaudio.app.protocol.CodecPreset
import dev.wrenaudio.app.service.ConnectionPhase
import dev.wrenaudio.app.service.StandbySnapshot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class UiLogicTest {
    private val pc = PairedPc("pc-1", "Studio PC", "pubkey", "192.168.1.20", null, 48120)

    @Test
    fun homeStatusCoversUnpairedAndConnectionPhases() {
        val unpaired = deriveHomeStatus(StandbySnapshot(), emptyList())
        assertEquals("Not paired", unpaired.status)
        assertEquals(HomeStatusTone.Neutral, unpaired.tone)
        assertNull(unpaired.targetPcName)
        assertFalse(unpaired.isConnected)

        val stopped = deriveHomeStatus(StandbySnapshot(phase = ConnectionPhase.Stopped), listOf(pc))
        assertEquals("Off", stopped.status)
        assertEquals(HomeStatusTone.Neutral, stopped.tone)
        assertEquals("Studio PC", stopped.targetPcName)
        assertFalse(stopped.isConnected)

        val connecting = deriveHomeStatus(StandbySnapshot(phase = ConnectionPhase.Connecting), listOf(pc))
        assertEquals("Connecting", connecting.status)
        assertEquals(HomeStatusTone.Neutral, connecting.tone)
        assertEquals("Studio PC", connecting.targetPcName)
        assertFalse(connecting.isConnected)

        val reconnecting = deriveHomeStatus(StandbySnapshot(phase = ConnectionPhase.Reconnecting), listOf(pc))
        assertEquals("Reconnecting", reconnecting.status)
        assertEquals(HomeStatusTone.Neutral, reconnecting.tone)
        assertEquals("Studio PC", reconnecting.targetPcName)
        assertFalse(reconnecting.isConnected)

        val standby = deriveHomeStatus(StandbySnapshot(phase = ConnectionPhase.Standby, pc = pc), listOf(pc))
        assertEquals("Ready", standby.status)
        assertEquals(HomeStatusTone.Live, standby.tone)
        assertTrue(standby.isConnected)

        val activeIdle = deriveHomeStatus(StandbySnapshot(phase = ConnectionPhase.Active, pc = pc), listOf(pc))
        assertEquals("Ready", activeIdle.status)
        assertEquals(HomeStatusTone.Live, activeIdle.tone)
        assertTrue(activeIdle.isConnected)
    }

    @Test
    fun homeStatusCoversActiveStreamsAndMuteCombinations() {
        val micOnly = deriveHomeStatus(
            StandbySnapshot(
                phase = ConnectionPhase.Active,
                pc = pc,
                micActive = true,
                speakerActive = false,
            ),
            listOf(pc),
        )
        assertEquals("Mic live", micOnly.status)
        assertEquals(HomeStatusTone.Live, micOnly.tone)
        assertTrue(micOnly.micLive)
        assertFalse(micOnly.speakerLive)

        val speakerOnly = deriveHomeStatus(
            StandbySnapshot(
                phase = ConnectionPhase.Active,
                pc = pc,
                micActive = false,
                speakerActive = true,
            ),
            listOf(pc),
        )
        assertEquals("Speaker live", speakerOnly.status)
        assertEquals(HomeStatusTone.Live, speakerOnly.tone)
        assertFalse(speakerOnly.micLive)
        assertTrue(speakerOnly.speakerLive)

        val twoWay = deriveHomeStatus(
            StandbySnapshot(
                phase = ConnectionPhase.Active,
                pc = pc,
                micActive = true,
                speakerActive = true,
            ),
            listOf(pc),
        )
        assertEquals("Two-way audio", twoWay.status)
        assertEquals(HomeStatusTone.Live, twoWay.tone)
        assertTrue(twoWay.micLive)
        assertTrue(twoWay.speakerLive)

        val micMutedSpeakerLive = deriveHomeStatus(
            StandbySnapshot(
                phase = ConnectionPhase.Active,
                pc = pc,
                micActive = true,
                privacyMuted = true,
                speakerActive = true,
                speakerMuted = false,
            ),
            listOf(pc),
        )
        assertEquals("Speaker live", micMutedSpeakerLive.status)
        assertEquals(HomeStatusTone.Live, micMutedSpeakerLive.tone)
        assertFalse(micMutedSpeakerLive.micLive)
        assertTrue(micMutedSpeakerLive.speakerLive)

        val speakerMutedMicLive = deriveHomeStatus(
            StandbySnapshot(
                phase = ConnectionPhase.Active,
                pc = pc,
                micActive = true,
                privacyMuted = false,
                speakerActive = true,
                speakerMuted = true,
            ),
            listOf(pc),
        )
        assertEquals("Mic live", speakerMutedMicLive.status)
        assertEquals(HomeStatusTone.Live, speakerMutedMicLive.tone)
        assertTrue(speakerMutedMicLive.micLive)
        assertFalse(speakerMutedMicLive.speakerLive)

        val micOnlyMuted = deriveHomeStatus(
            StandbySnapshot(
                phase = ConnectionPhase.Active,
                pc = pc,
                micActive = true,
                privacyMuted = true,
                speakerActive = false,
            ),
            listOf(pc),
        )
        assertEquals("Muted", micOnlyMuted.status)
        assertEquals(HomeStatusTone.Danger, micOnlyMuted.tone)

        val speakerOnlyMuted = deriveHomeStatus(
            StandbySnapshot(
                phase = ConnectionPhase.Active,
                pc = pc,
                micActive = false,
                speakerActive = true,
                speakerMuted = true,
            ),
            listOf(pc),
        )
        assertEquals("Muted", speakerOnlyMuted.status)
        assertEquals(HomeStatusTone.Danger, speakerOnlyMuted.tone)

        val bothMutedActive = deriveHomeStatus(
            StandbySnapshot(
                phase = ConnectionPhase.Active,
                pc = pc,
                micActive = true,
                privacyMuted = true,
                speakerActive = true,
                speakerMuted = true,
            ),
            listOf(pc),
        )
        assertEquals("Muted", bothMutedActive.status)
        assertEquals(HomeStatusTone.Danger, bothMutedActive.tone)

        val standbyMicMuted = deriveHomeStatus(
            StandbySnapshot(phase = ConnectionPhase.Standby, pc = pc, privacyMuted = true),
            listOf(pc),
        )
        assertEquals("Ready", standbyMicMuted.status)
        assertEquals(HomeStatusTone.Live, standbyMicMuted.tone)

        val standbySpeakerMuted = deriveHomeStatus(
            StandbySnapshot(phase = ConnectionPhase.Standby, pc = pc, speakerMuted = true),
            listOf(pc),
        )
        assertEquals("Ready", standbySpeakerMuted.status)
        assertEquals(HomeStatusTone.Live, standbySpeakerMuted.tone)

        val standbyBothMuted = deriveHomeStatus(
            StandbySnapshot(
                phase = ConnectionPhase.Standby,
                pc = pc,
                privacyMuted = true,
                speakerMuted = true,
            ),
            listOf(pc),
        )
        assertEquals("Muted", standbyBothMuted.status)
        assertEquals(HomeStatusTone.Danger, standbyBothMuted.tone)
    }

    @Test
    fun homeStatusKeepsLongDeviceNameOutOfStatusHeading() {
        val longName = "Ruben's Primary Recording Studio Workstation Desktop PC"
        val longPc = pc.copy(name = longName)

        val connecting = deriveHomeStatus(
            StandbySnapshot(phase = ConnectionPhase.Connecting, pc = longPc),
            listOf(longPc),
        )
        assertEquals("Connecting", connecting.status)
        assertEquals(longName, connecting.targetPcName)
        assertFalse(connecting.status.contains(longName))

        val active = deriveHomeStatus(
            StandbySnapshot(
                phase = ConnectionPhase.Active,
                pc = longPc,
                micActive = true,
                speakerActive = true,
            ),
            listOf(longPc),
        )
        assertEquals("Two-way audio", active.status)
        assertEquals(longName, active.targetPcName)
        assertFalse(active.status.contains(longName))
    }

    @Test
    fun homeMetricsHideStaleDataWhenDisconnectedAndWhenAllFieldsMissing() {
        val stalePhases = listOf(
            ConnectionPhase.Stopped,
            ConnectionPhase.Connecting,
            ConnectionPhase.Reconnecting,
        )
        for (phase in stalePhases) {
            val stale = StandbySnapshot(
                phase = phase,
                rttMs = 12,
                configuredCodec = CodecPreset.Opus10ms,
                activeCodec = CodecPreset.Opus5ms,
                route = "Speaker",
            )
            assertNull(deriveHomeMetrics(stale))
        }

        val standbyMissing = StandbySnapshot(
            phase = ConnectionPhase.Standby,
            rttMs = null,
            configuredCodec = null,
            activeCodec = null,
            route = "",
        )
        assertNull(deriveHomeMetrics(standbyMissing))

        val activeInvalidOnly = StandbySnapshot(
            phase = ConnectionPhase.Active,
            rttMs = -5,
            configuredCodec = null,
            activeCodec = null,
            route = "   ",
        )
        assertNull(deriveHomeMetrics(activeInvalidOnly))
    }

    @Test
    fun homeMetricsDeriveFullAndPartialReadingsAcrossStandbyAndActive() {
        val activeFull = StandbySnapshot(
            phase = ConnectionPhase.Active,
            rttMs = 9,
            configuredCodec = CodecPreset.Opus5ms,
            activeCodec = CodecPreset.RawPcm5ms,
            route = "Speaker",
        )
        assertEquals(
            HomeMetricsSummary(ping = "9 ms", quality = "Fast", output = "Speaker"),
            deriveHomeMetrics(activeFull),
        )

        val standbyZeroPingTrimmedRoute = StandbySnapshot(
            phase = ConnectionPhase.Standby,
            rttMs = 0,
            configuredCodec = CodecPreset.Opus10ms,
            route = "  Wired Headset  ",
        )
        assertEquals(
            HomeMetricsSummary(ping = "0 ms", quality = "Balanced", output = "Wired Headset"),
            deriveHomeMetrics(standbyZeroPingTrimmedRoute),
        )

        val fallbackActiveCodecNegativePing = StandbySnapshot(
            phase = ConnectionPhase.Standby,
            rttMs = -1,
            configuredCodec = null,
            activeCodec = CodecPreset.RawPcm5ms,
            route = "Bluetooth",
        )
        assertEquals(
            HomeMetricsSummary(ping = "—", quality = "Lossless", output = "Bluetooth"),
            deriveHomeMetrics(fallbackActiveCodecNegativePing),
        )

        val pingOnly = StandbySnapshot(
            phase = ConnectionPhase.Active,
            rttMs = 123,
            configuredCodec = null,
            activeCodec = null,
            route = "   ",
        )
        assertEquals(
            HomeMetricsSummary(ping = "123 ms", quality = "—", output = "—"),
            deriveHomeMetrics(pingOnly),
        )

        val qualityOnly = StandbySnapshot(
            phase = ConnectionPhase.Standby,
            rttMs = null,
            configuredCodec = CodecPreset.Opus10ms,
            activeCodec = null,
            route = "",
        )
        assertEquals(
            HomeMetricsSummary(ping = "—", quality = "Balanced", output = "—"),
            deriveHomeMetrics(qualityOnly),
        )

        val routeOnly = StandbySnapshot(
            phase = ConnectionPhase.Active,
            rttMs = null,
            configuredCodec = null,
            activeCodec = null,
            route = "Wired Headset",
        )
        assertEquals(
            HomeMetricsSummary(ping = "—", quality = "—", output = "Wired Headset"),
            deriveHomeMetrics(routeOnly),
        )
    }

    @Test
    fun manualPairingValidationChecksHostPortBoundsAndSixDigitPin() {
        assertEquals(48120, parseValidPort("48120"))
        assertEquals(1, parseValidPort("1"))
        assertEquals(65535, parseValidPort("65535"))
        assertNull(parseValidPort("0"))
        assertNull(parseValidPort("65536"))
        assertNull(parseValidPort("abc"))

        assertEquals("192.168.1.20", validateManualHost(" 192.168.1.20 "))
        assertEquals("::1", validateManualHost("[::1]"))
        assertNull(validateManualHost("http://192.168.1.20"))
        assertNull(validateManualHost("", allowBlank = false))
        assertEquals("", validateManualHost("   ", allowBlank = true))

        val valid = validateManualPairing("192.168.1.20", "48120", "123456")
        assertTrue(valid.isValid)
        assertNull(valid.hostError)
        assertNull(valid.portError)

        val badPort = validateManualPairing("192.168.1.20", "65536", "123456")
        assertFalse(badPort.isValid)
        assertEquals("Port must be 1–65535.", badPort.portError)

        val zeroPort = validateManualPairing("192.168.1.20", "0", "123456")
        assertFalse(zeroPort.isValid)
        assertEquals("Port must be 1–65535.", zeroPort.portError)

        val blankPort = validateManualPairing("192.168.1.20", "", "123456")
        assertFalse(blankPort.isValid)
        assertEquals("Enter a port (1–65535).", blankPort.portError)

        val shortPin = validateManualPairing("192.168.1.20", "48120", "12345")
        assertFalse(shortPin.isValid)
        assertNull(shortPin.hostError)
        assertNull(shortPin.portError)
    }

    @Test
    fun audioDirectionSubtitlePrefersMutedOverLiveOverIdle() {
        assertEquals("Muted", audioDirectionSubtitle(live = true, muted = true, idleDirection = "Phone to PC"))
        assertEquals("Live", audioDirectionSubtitle(live = true, muted = false, idleDirection = "Phone to PC"))
        assertEquals("Phone to PC", audioDirectionSubtitle(live = false, muted = false, idleDirection = "Phone to PC"))
    }
}
