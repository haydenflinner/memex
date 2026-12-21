package tech.vannevar.fullapp

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

// r[verify android.native-app.shokado-vulkan-surface]
class ShokadoVulkanSurfaceTest {
    @Test
    fun acceptsValidSpirv13Header() {
        val words = intArrayOf(
            SpirvHeaderCheck.MAGIC_LE,
            SpirvHeaderCheck.VERSION_1_3,
            0,
            42,
            0,
        )
        val buffer = ByteBuffer.allocate(words.size * 4).order(ByteOrder.LITTLE_ENDIAN)
        words.forEach { buffer.putInt(it) }
        assertTrue(SpirvHeaderCheck.isValidSpirv13(buffer.array()))
    }

    @Test
    fun rejectsBadMagicVersionAlignmentAndLength() {
        assertFalse(SpirvHeaderCheck.isValidSpirv13(ByteArray(12)))
        assertFalse(SpirvHeaderCheck.isValidSpirv13(ByteArray(21)))

        val badVersion = ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(SpirvHeaderCheck.MAGIC_LE)
            .putInt(0x00010500)
            .putInt(0)
            .putInt(8)
            .putInt(0)
            .array()
        assertFalse(SpirvHeaderCheck.isValidSpirv13(badVersion))

        val zeroBound = ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(SpirvHeaderCheck.MAGIC_LE)
            .putInt(SpirvHeaderCheck.VERSION_1_3)
            .putInt(0)
            .putInt(0)
            .putInt(0)
            .array()
        assertFalse(SpirvHeaderCheck.isValidSpirv13(zeroBound))
    }

    @Test
    fun noOpBridgeFailsClosedOnSpirvUpload() {
        val valid = ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(SpirvHeaderCheck.MAGIC_LE)
            .putInt(SpirvHeaderCheck.VERSION_1_3)
            .putInt(0)
            .putInt(16)
            .putInt(0)
            .array()
        assertFalse(NoOpVulkanBridge.uploadSpirvModule("main", valid))
    }
}
