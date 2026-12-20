package tech.vannevar.fullapp

import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.FrameMetrics
import android.view.Window
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.nio.charset.StandardCharsets
import kotlin.math.ceil

// r[impl android.native-app.framemetrics-bench]
enum class FrameStage(val metricLabel: String) {
    INPUT_HANDLING_DURATION("INPUT_HANDLING_DURATION"),
    ANIMATION_DURATION("ANIMATION_DURATION"),
    LAYOUT_MEASURE_DURATION("LAYOUT_MEASURE_DURATION"),
    DRAW_DURATION("DRAW_DURATION"),
    SYNC_DURATION("SYNC_DURATION"),
    COMMAND_ISSUE_DURATION("COMMAND_ISSUE_DURATION"),
    TOTAL_DURATION("TOTAL_DURATION"),
}

data class FrameSample(
    val durationsNs: Map<FrameStage, Long>,
    val missedVsync: Boolean,
)

data class StagePercentiles(
    val stage: FrameStage,
    val sampleCount: Int,
    val p50Ms: Double,
    val p95Ms: Double,
    val p99Ms: Double,
)

data class FrameLatencyReport(
    val label: String,
    val frameBudgetMs: Double,
    val sampleCount: Int,
    val missedVsyncCount: Int,
    val stages: List<StagePercentiles>,
) {
    fun stage(target: FrameStage): StagePercentiles? = stages.firstOrNull { it.stage == target }
}

/**
 * Pure JVM-testable percentile aggregation and JSON/Markdown comparison
 * formatters for Android `Window.OnFrameMetricsAvailableListener` samples.
 */
object LatencyMath {
    private const val NS_PER_MS = 1_000_000.0

    fun percentileMs(valuesNs: List<Long>, percentile: Double): Double {
        if (valuesNs.isEmpty()) return 0.0
        val sorted = valuesNs.filter { it >= 0L }.sorted()
        if (sorted.isEmpty()) return 0.0
        val p = percentile.coerceIn(0.0, 100.0)
        val rank = ceil((p / 100.0) * sorted.size).toInt().coerceIn(1, sorted.size)
        return sorted[rank - 1] / NS_PER_MS
    }

    fun summarizeStage(stage: FrameStage, samples: List<FrameSample>): StagePercentiles {
        val values = samples.mapNotNull { it.durationsNs[stage] }
        return StagePercentiles(
            stage = stage,
            sampleCount = values.size,
            p50Ms = percentileMs(values, 50.0),
            p95Ms = percentileMs(values, 95.0),
            p99Ms = percentileMs(values, 99.0),
        )
    }

    fun buildReport(
        label: String,
        samples: List<FrameSample>,
        frameBudgetMs: Double = 8.333,
    ): FrameLatencyReport = FrameLatencyReport(
        label = label,
        frameBudgetMs = frameBudgetMs,
        sampleCount = samples.size,
        missedVsyncCount = samples.count { it.missedVsync },
        stages = FrameStage.entries.map { summarizeStage(it, samples) },
    )

    fun formatJsonReport(
        report: FrameLatencyReport,
        webViewBaseline: FrameLatencyReport? = null,
    ): String {
        val stagesArr = JSONArray()
        report.stages.forEach { st ->
            val obj = JSONObject()
                .put("stage", st.stage.metricLabel)
                .put("samples", st.sampleCount)
                .put("p50_ms", round2(st.p50Ms))
                .put("p95_ms", round2(st.p95Ms))
                .put("p99_ms", round2(st.p99Ms))
            webViewBaseline?.stage(st.stage)?.let { base ->
                obj.put("baseline_p50_ms", round2(base.p50Ms))
                obj.put("baseline_p95_ms", round2(base.p95Ms))
                obj.put("baseline_p99_ms", round2(base.p99Ms))
                obj.put("delta_p95_ms", round2(st.p95Ms - base.p95Ms))
            }
            stagesArr.put(obj)
        }
        return JSONObject()
            .put("label", report.label)
            .put("frame_budget_ms", round2(report.frameBudgetMs))
            .put("samples", report.sampleCount)
            .put("missed_vsync", report.missedVsyncCount)
            .put("stages", stagesArr)
            .toString(2)
    }

    fun formatMarkdownComparison(
        report: FrameLatencyReport,
        webViewBaseline: FrameLatencyReport? = null,
    ): String {
        val sb = StringBuilder()
        sb.append("# FrameMetrics Latency: ${report.label}\n\n")
        sb.append("- Samples: ${report.sampleCount}\n")
        sb.append("- Frame budget: ${fmt(report.frameBudgetMs)} ms\n")
        sb.append("- Missed vsyncs: ${report.missedVsyncCount}\n\n")
        if (webViewBaseline != null) {
            sb.append("| Stage | p50 (ms) | p95 (ms) | p99 (ms) | WebView p95 (ms) | Delta p95 (ms) |\n")
            sb.append("|---|---:|---:|---:|---:|---:|\n")
            report.stages.forEach { st ->
                val baseP95 = webViewBaseline.stage(st.stage)?.p95Ms ?: 0.0
                val delta = st.p95Ms - baseP95
                sb.append(
                    "| ${st.stage.metricLabel} | ${fmt(st.p50Ms)} | ${fmt(st.p95Ms)} | ${fmt(st.p99Ms)} | ${fmt(baseP95)} | ${fmt(delta)} |\n",
                )
            }
        } else {
            sb.append("| Stage | p50 (ms) | p95 (ms) | p99 (ms) |\n")
            sb.append("|---|---:|---:|---:|\n")
            report.stages.forEach { st ->
                sb.append("| ${st.stage.metricLabel} | ${fmt(st.p50Ms)} | ${fmt(st.p95Ms)} | ${fmt(st.p99Ms)} |\n")
            }
        }
        return sb.toString()
    }

    fun formatLogcatLine(report: FrameLatencyReport): String {
        val total = report.stage(FrameStage.TOTAL_DURATION)
        val input = report.stage(FrameStage.INPUT_HANDLING_DURATION)
        val anim = report.stage(FrameStage.ANIMATION_DURATION)
        val layout = report.stage(FrameStage.LAYOUT_MEASURE_DURATION)
        val draw = report.stage(FrameStage.DRAW_DURATION)
        val sync = report.stage(FrameStage.SYNC_DURATION)
        val cmd = report.stage(FrameStage.COMMAND_ISSUE_DURATION)
        return JSONObject()
            .put("label", report.label)
            .put("samples", report.sampleCount)
            .put("frame_budget_ms", round2(report.frameBudgetMs))
            .put("missed_vsync", report.missedVsyncCount)
            .put("total_p50_ms", round2(total?.p50Ms ?: 0.0))
            .put("total_p95_ms", round2(total?.p95Ms ?: 0.0))
            .put("total_p99_ms", round2(total?.p99Ms ?: 0.0))
            .put("input_p95_ms", round2(input?.p95Ms ?: 0.0))
            .put("animation_p95_ms", round2(anim?.p95Ms ?: 0.0))
            .put("layout_p95_ms", round2(layout?.p95Ms ?: 0.0))
            .put("draw_p95_ms", round2(draw?.p95Ms ?: 0.0))
            .put("sync_p95_ms", round2(sync?.p95Ms ?: 0.0))
            .put("command_p95_ms", round2(cmd?.p95Ms ?: 0.0))
            .toString()
    }

    private fun round2(value: Double): Double = kotlin.math.round(value * 100.0) / 100.0
    private fun fmt(value: Double): String = String.format(java.util.Locale.US, "%.2f", value)
}

/**
 * Attaches Android's `Window.OnFrameMetricsAvailableListener` to collect `n`
 * real hardware-composited frame timings without WebView instrumentation.
 */
class FrameMetricsLatencyBench(
    private val label: String = "native-compose",
    private val targetSamples: Int = 240,
    private val frameBudgetMs: Double = 8.333,
    private val onComplete: (FrameLatencyReport) -> Unit = {},
) {
    private val samples = mutableListOf<FrameSample>()
    private var attachedWindow: Window? = null
    private var completed: Boolean = false
    private val handler = Handler(Looper.getMainLooper())

    private val listener = Window.OnFrameMetricsAvailableListener { _, metrics, _ ->
        if (completed) return@OnFrameMetricsAvailableListener
        val totalNs = metrics.getMetric(FrameMetrics.TOTAL_DURATION)
        val durations = mapOf(
            FrameStage.INPUT_HANDLING_DURATION to metrics.getMetric(FrameMetrics.INPUT_HANDLING_DURATION),
            FrameStage.ANIMATION_DURATION to metrics.getMetric(FrameMetrics.ANIMATION_DURATION),
            FrameStage.LAYOUT_MEASURE_DURATION to metrics.getMetric(FrameMetrics.LAYOUT_MEASURE_DURATION),
            FrameStage.DRAW_DURATION to metrics.getMetric(FrameMetrics.DRAW_DURATION),
            FrameStage.SYNC_DURATION to metrics.getMetric(FrameMetrics.SYNC_DURATION),
            FrameStage.COMMAND_ISSUE_DURATION to metrics.getMetric(FrameMetrics.COMMAND_ISSUE_DURATION),
            FrameStage.TOTAL_DURATION to totalNs,
        )
        val budgetNs = (frameBudgetMs * 1_000_000.0).toLong()
        samples += FrameSample(durationsNs = durations, missedVsync = totalNs > budgetNs)
        if (samples.size >= targetSamples) {
            completed = true
            val report = snapshot()
            detach()
            onComplete(report)
        }
    }

    fun attach(window: Window) {
        detach()
        samples.clear()
        completed = false
        attachedWindow = window
        window.addOnFrameMetricsAvailableListener(listener, handler)
    }

    fun detach() {
        val window = attachedWindow ?: return
        attachedWindow = null
        runCatching { window.removeOnFrameMetricsAvailableListener(listener) }
    }

    fun snapshot(): FrameLatencyReport = LatencyMath.buildReport(
        label = label,
        samples = samples.toList(),
        frameBudgetMs = frameBudgetMs,
    )

    companion object {
        const val LOGCAT_TAG = "MEMEX_FRAMEMETRICS"

        fun writeReportFiles(
            directory: File,
            report: FrameLatencyReport,
            baseline: FrameLatencyReport? = null,
        ): Pair<File, File> {
            val safeLabel = report.label.replace(Regex("[^A-Za-z0-9._-]"), "_")
            val jsonFile = File(directory, "framemetrics-$safeLabel.json")
            val mdFile = File(directory, "framemetrics-$safeLabel.md")
            jsonFile.writeText(LatencyMath.formatJsonReport(report, baseline), StandardCharsets.UTF_8)
            mdFile.writeText(LatencyMath.formatMarkdownComparison(report, baseline), StandardCharsets.UTF_8)
            return jsonFile to mdFile
        }

        fun emitLogcat(report: FrameLatencyReport) {
            runCatching { Log.i(LOGCAT_TAG, LatencyMath.formatLogcatLine(report)) }
        }
    }
}
