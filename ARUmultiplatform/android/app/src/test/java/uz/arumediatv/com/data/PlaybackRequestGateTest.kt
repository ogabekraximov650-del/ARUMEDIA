package uz.arumediatv.com.data

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PlaybackRequestGateTest {
    @Test
    fun olderRequestCanNotOpenAfterNewRequest() {
        val gate = PlaybackRequestGate()
        val first = gate.next()
        val second = gate.next()

        assertFalse(gate.isCurrent(first))
        assertTrue(gate.isCurrent(second))
    }

    @Test
    fun cancelInvalidatesPendingRequest() {
        val gate = PlaybackRequestGate()
        val token = gate.next()

        gate.cancel()

        assertFalse(gate.isCurrent(token))
    }
}
