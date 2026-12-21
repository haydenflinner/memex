package family.nina.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

// r[verify host.window.cap-manifest]
class HostBridgeTest {
    @Test
    fun androidManifestMatchesExplicitCapInvokeHandlers() {
        val caps = HostBridge.capabilities()
        val availableNames = mutableSetOf<String>()
        val unavailableNames = mutableSetOf<String>()
        for (i in 0 until caps.length()) {
            val entry = caps.getJSONObject(i)
            val name = entry.getString("name")
            if (entry.getBoolean("available")) {
                availableNames.add(name)
            } else {
                unavailableNames.add(name)
            }
        }
        assertEquals(HostBridge.SUPPORTED_CAP_INVOKE_NAMES, availableNames)
        assertTrue(unavailableNames.contains("notify"))
        assertTrue(unavailableNames.contains("camera"))
        assertFalse(availableNames.contains("notify"))
        assertFalse(availableNames.contains("camera"))
    }

    @Test
    fun glassesManifestMatchesExplicitCapInvokeHandlers() {
        val caps = family.nina.glassesbridge.HostBridge.capabilities()
        val availableNames = mutableSetOf<String>()
        val unavailableNames = mutableSetOf<String>()
        for (i in 0 until caps.length()) {
            val entry = caps.getJSONObject(i)
            val name = entry.getString("name")
            if (entry.getBoolean("available")) {
                availableNames.add(name)
            } else {
                unavailableNames.add(name)
            }
        }
        assertEquals(
            family.nina.glassesbridge.HostBridge.SUPPORTED_CAP_INVOKE_NAMES,
            availableNames,
        )
        assertTrue(unavailableNames.contains("touchpad.events"))
        assertFalse(availableNames.contains("touchpad.events"))
    }
}
