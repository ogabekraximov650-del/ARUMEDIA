package uz.arumediatv.com.data

import org.junit.Assert.assertEquals
import org.junit.Test

class PlaybackWarmTest {
    private val window = 480L * 1024L * 1024L

    @Test
    fun joriyQismBarchaOynalarniOladi() {
        assertEquals(1, warmWindowCount(window, window, false))
        assertEquals(2, warmWindowCount(window + 1L, window, false))
        assertEquals(3, warmWindowCount(window * 2L + 1L, window, false))
    }

    @Test
    fun keyingiQismFaqatBirinchiOynaniOladi() {
        assertEquals(1, warmWindowCount(window * 20L, window, true))
        assertEquals(1, warmWindowCount(1L, window, true))
    }

    @Test
    fun notogriHajmOynaHosilQilmaydi() {
        assertEquals(0, warmWindowCount(0L, window, false))
        assertEquals(0, warmWindowCount(-1L, window, true))
        assertEquals(0, warmWindowCount(window, 0L, false))
    }
}
