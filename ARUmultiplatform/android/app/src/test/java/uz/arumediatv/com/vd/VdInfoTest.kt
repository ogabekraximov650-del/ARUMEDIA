package uz.arumediatv.com.vd

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VdInfoTest {
    private val key = "0123456789abcdef0123456789abcdef"

    @Test
    fun storingWithKeyWaitsForFirstChunk() {
        val info = VdApi.Info("ep_5_1_1590_1080p_339.mp4", 1000, key, "storing", 1, 0)

        assertFalse(info.playable)
        assertTrue(info.preparing)
    }

    @Test
    fun readyWithoutKeyUsesLegacyFallback() {
        val info = VdApi.Info("ep_5_1_1590_1080p_339.mp4", 1000, "", "ready", 1, 0)

        assertFalse(info.playable)
        assertFalse(info.preparing)
    }

    @Test
    fun unknownStateDoesNotBlockLegacyFallback() {
        val info = VdApi.Info("ep_5_1_1590_1080p_339.mp4", 0, "", "", 0, 0)

        assertFalse(info.playable)
        assertFalse(info.preparing)
    }

    @Test
    fun uploadedFirstChunkIsPlayable() {
        val info = VdApi.Info("ep_5_1_1590_1080p_339.mp4", 1000, key, "uploaded", 1, 1)

        assertTrue(info.playable)
        assertFalse(info.preparing)
    }
}
