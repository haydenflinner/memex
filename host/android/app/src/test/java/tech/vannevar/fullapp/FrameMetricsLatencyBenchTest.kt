package tech.vannevar.fullapp

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

// r[verify android.native-app.framemetrics-bench]
class FrameMetricsLatencyBenchTest {
    @Test
    fun percentileMathHandlesEmptyAndSingleSample() {
        assertEquals(0.0, LatencyMath.percentileMs(emptyList(), 50.0), 0.0001)
        assertEquals(4.5, LatencyMath.percentileMs(listOf(4_500_000L), 99.0), 0.0001)
    }

    @Test
    fun percentileMathMatchesNearestRank() {
        val values = (1..100).map { it * 1_000_000L }
        assertEquals(50.0, LatencyMath.percentileMs(values, 50.0), 0.0001)
        assertEquals(95.0, LatencyMath.percentileMs(values, 95.0), 0.0001)
        assertEquals(99.0, LatencyMath.percentileMs(values, 99.0), 0.0001)
    }

    @Test
    fun reportCountsMissedVsyncAndComparesToWebViewBaseline() {
        val nativeSamples = listOf(
            FrameSample(
                durationsNs = mapOf(
                    FrameStage.INPUT_HANDLING_DURATION to 500_000L,
                    FrameStage.ANIMATION_DURATION to 400_000L,
                    FrameStage.LAYOUT_MEASURE_DURATION to 1_100_000L,
                    FrameStage.DRAW_DURATION to 1_200_000L,
                    FrameStage.SYNC_DURATION to 300_000L,
                    FrameStage.COMMAND_ISSUE_DURATION to 800_000L,
                    FrameStage.TOTAL_DURATION to 4_300_000L,
                ),
                missedVsync = false,
            ),
            FrameSample(
                durationsNs = mapOf(
                    FrameStage.INPUT_HANDLING_DURATION to 1_200_000L,
                    FrameStage.TOTAL_DURATION to 9_500_000L,
                ),
                missedVsync = true,
            ),
        )
        val baselineSamples = listOf(
            FrameSample(
                durationsNs = mapOf(FrameStage.TOTAL_DURATION to 18_500_000L),
                missedVsync = true,
            ),
        )

        val nativeReport = LatencyMath.buildReport("native-compose", nativeSamples, frameBudgetMs = 8.333)
        val baselineReport = LatencyMath.buildReport("webview", baselineSamples, frameBudgetMs = 8.333)

        assertEquals(2, nativeReport.sampleCount)
        assertEquals(1, nativeReport.missedVsyncCount)
        assertEquals(FrameStage.entries.size, nativeReport.stages.size)

        val json = JSONObject(LatencyMath.formatJsonReport(nativeReport, baselineReport))
        assertEquals("native-compose", json.getString("label"))
        assertEquals(1, json.getInt("missed_vsync"))

        val md = LatencyMath.formatMarkdownComparison(nativeReport, baselineReport)
        assertTrue(md.contains("WebView p95 (ms)"))
        assertTrue(md.contains("TOTAL_DURATION"))

        val logLine = JSONObject(LatencyMath.formatLogcatLine(nativeReport))
        assertEquals("native-compose", logLine.getString("label"))
        assertEquals(2, logLine.getInt("samples"))
        assertEquals(1, logLine.getInt("missed_vsync"))
        assertEquals(9.5, logLine.getDouble("total_p95_ms"), 0.01)
    }
}
