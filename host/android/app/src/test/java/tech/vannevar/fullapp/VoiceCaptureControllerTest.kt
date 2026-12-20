package tech.vannevar.fullapp

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

// r[verify android.native-app.chat-voice-composer]
// r[verify android.native-app.full-app-zero-chrome]
class VoiceCaptureControllerTest {
    @Test
    fun formatElapsedMmSsFormatsMinutesAndSeconds() {
        assertEquals("0:00", VoiceStateMachine.formatElapsedMmSs(0L))
        assertEquals("0:09", VoiceStateMachine.formatElapsedMmSs(9_400L))
        assertEquals("0:39", VoiceStateMachine.formatElapsedMmSs(39_000L))
        assertEquals("2:05", VoiceStateMachine.formatElapsedMmSs(125_999L))
        assertEquals("0:00", VoiceStateMachine.formatElapsedMmSs(-1_000L))
    }

    @Test
    fun voiceStateTransitionsMergeTranscriptsAndTrackTimer() {
        var state = VoiceStateMachine.begin("Hello")
        assertEquals(VoiceMode.RECORDING, state.mode)
        assertEquals("Hello", state.settledText)

        state = VoiceStateMachine.tick(state, 5_000L)
        assertEquals(5_000L, state.elapsedMs)

        state = VoiceStateMachine.withAmplitude(state, 10f)
        assertEquals(VoiceStateMachine.WAVEFORM_BARS, state.amplitudeLevels.size)
        assertEquals(1.0f, state.amplitudeLevels.last(), 0.001f)

        state = VoiceStateMachine.withPartial(state, "world")
        assertEquals("world", state.interimText)

        state = VoiceStateMachine.withFinal(state, "world today")
        assertEquals("Hello world today", state.settledText)
        assertEquals("", state.interimText)

        val (stopped, merged) = VoiceStateMachine.stop(state)
        assertEquals(VoiceMode.IDLE, stopped.mode)
        assertEquals("Hello world today", merged)
    }

    @Test
    fun cancelAndPermissionDeniedResetCleanly() {
        val canceled = VoiceStateMachine.cancel()
        assertEquals(VoiceMode.IDLE, canceled.mode)
        assertEquals("", canceled.settledText)

        val denied = VoiceStateMachine.permissionDenied()
        assertEquals(VoiceMode.PERMISSION_DENIED, denied.mode)
        assertTrue(denied.statusNote.isNotBlank())

        val unavailable = VoiceStateMachine.unavailable("Missing service")
        assertEquals(VoiceMode.UNAVAILABLE, unavailable.mode)
        assertEquals("Missing service", unavailable.statusNote)
    }
}
