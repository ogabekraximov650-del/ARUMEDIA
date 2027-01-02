package uz.arumediatv.com.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

class PlaybackCacheIdentityTest {
    private fun ep(id: Long, views: Long = 0, watchMs: Long = 0, url: String = "https://x/$id.mp4") = Episode(
        id = id, number = id.toInt(), name = id.toString(), urls = mapOf("1080p" to url), sizes = emptyMap(),
        intro = emptyList(), originVideo = "", views = views, watchMs = watchMs,
    )

    @Test
    fun progressChangesDoNotChangeCacheIdentity() {
        val before = listOf(ep(1), ep(2))
        val after = listOf(ep(1, views = 10, watchMs = 5_000), ep(2, views = 3, watchMs = 2_000))

        assertEquals(before.playbackCacheIdentity(), after.playbackCacheIdentity())
    }

    @Test
    fun urlChangesDoChangeCacheIdentity() {
        val before = listOf(ep(1))
        val after = listOf(ep(1, url = "https://x/new.mp4"))

        assertNotEquals(before.playbackCacheIdentity(), after.playbackCacheIdentity())
    }
}
