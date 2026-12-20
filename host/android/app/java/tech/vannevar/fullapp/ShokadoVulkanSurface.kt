package tech.vannevar.fullapp

import android.content.Context
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView

// r[impl android.native-app.shokado-vulkan-surface]
/**
 * Validation helpers for SPIR-V 1.3 modules produced by `shokado-spirv`
 * before passing bytes across the Vulkan JNI boundary.
 */
object SpirvHeaderCheck {
    const val MAGIC_LE: Int = 0x07230203
    const val VERSION_1_3: Int = 0x00010300
    const val HEADER_BYTES: Int = 20

    fun isValidSpirv13(bytes: ByteArray): Boolean {
        if (bytes.size < HEADER_BYTES || bytes.size % 4 != 0) return false
        val magic = readIntLe(bytes, 0)
        val version = readIntLe(bytes, 4)
        val idBound = readIntLe(bytes, 12)
        return magic == MAGIC_LE && version == VERSION_1_3 && idBound > 0
    }

    private fun readIntLe(bytes: ByteArray, offset: Int): Int {
        val b0 = bytes[offset].toInt() and 0xFF
        val b1 = bytes[offset + 1].toInt() and 0xFF
        val b2 = bytes[offset + 2].toInt() and 0xFF
        val b3 = bytes[offset + 3].toInt() and 0xFF
        return b0 or (b1 shl 8) or (b2 shl 16) or (b3 shl 24)
    }
}

enum class VulkanSurfaceState {
    DETACHED,
    READY,
    ACTIVE,
    DESTROYED,
}

/**
 * JNI boundary hook connecting Android's `ANativeWindow` (`Surface`) directly
 * to the native Vulkan presenter running `shokado-spirv` SPIR-V 1.3 modules
 * with zero WebView indirection.
 */
interface VulkanNativeBridge {
    fun onSurfaceCreated(surface: Surface): Boolean
    fun onSurfaceChanged(surface: Surface, width: Int, height: Int, format: Int)
    fun onSurfaceRedrawNeeded(surface: Surface)
    fun onSurfaceDestroyed()
    fun uploadSpirvModule(entryPoint: String, spirvBytes: ByteArray): Boolean
}

/**
 * Safe default bridge used before a native Vulkan `.so` library is attached.
 */
object NoOpVulkanBridge : VulkanNativeBridge {
    override fun onSurfaceCreated(surface: Surface): Boolean = surface.isValid
    override fun onSurfaceChanged(surface: Surface, width: Int, height: Int, format: Int) = Unit
    override fun onSurfaceRedrawNeeded(surface: Surface) = Unit
    override fun onSurfaceDestroyed() = Unit
    override fun uploadSpirvModule(entryPoint: String, spirvBytes: ByteArray): Boolean =
        entryPoint.isNotBlank() && SpirvHeaderCheck.isValidSpirv13(spirvBytes)
}

/**
 * Hardware-backed `SurfaceView` wrapper prepared for zero-copy Vulkan swapchain
 * presentation via `SurfaceHolder.Callback2`.
 */
class ShokadoVulkanSurface(
    context: Context,
    private val bridge: VulkanNativeBridge = NoOpVulkanBridge,
    private val onStateChanged: (VulkanSurfaceState) -> Unit = {},
) : SurfaceView(context), SurfaceHolder.Callback2 {
    var surfaceState: VulkanSurfaceState = VulkanSurfaceState.DETACHED
        private set

    init {
        holder.addCallback(this)
        setZOrderMediaOverlay(false)
    }

    fun submitSpirvModule(entryPoint: String, spirvBytes: ByteArray): Boolean {
        if (entryPoint.isBlank() || !SpirvHeaderCheck.isValidSpirv13(spirvBytes)) return false
        return bridge.uploadSpirvModule(entryPoint, spirvBytes)
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        val ok = bridge.onSurfaceCreated(holder.surface)
        updateState(if (ok) VulkanSurfaceState.READY else VulkanSurfaceState.DETACHED)
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (width <= 0 || height <= 0) return
        bridge.onSurfaceChanged(holder.surface, width, height, format)
        updateState(VulkanSurfaceState.ACTIVE)
    }

    override fun surfaceRedrawNeeded(holder: SurfaceHolder) {
        bridge.onSurfaceRedrawNeeded(holder.surface)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        bridge.onSurfaceDestroyed()
        updateState(VulkanSurfaceState.DESTROYED)
    }

    fun release() {
        holder.removeCallback(this)
        bridge.onSurfaceDestroyed()
        updateState(VulkanSurfaceState.DESTROYED)
    }

    private fun updateState(next: VulkanSurfaceState) {
        surfaceState = next
        onStateChanged(next)
    }
}

@Composable
fun ShokadoVulkanHost(
    modifier: Modifier = Modifier,
    bridge: VulkanNativeBridge = NoOpVulkanBridge,
    onStateChanged: (VulkanSurfaceState) -> Unit = {},
) {
    val holderRef = remember { arrayOfNulls<ShokadoVulkanSurface>(1) }
    AndroidView(
        modifier = modifier,
        factory = { ctx ->
            ShokadoVulkanSurface(
                context = ctx,
                bridge = bridge,
                onStateChanged = onStateChanged,
            ).also { holderRef[0] = it }
        },
    )
    DisposableEffect(Unit) {
        onDispose {
            holderRef[0]?.release()
            holderRef[0] = null
        }
    }
}
