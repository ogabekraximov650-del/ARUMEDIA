package uz.arumediatv.com.data

import java.util.concurrent.atomic.AtomicLong

class PlaybackRequestGate {
    private val version = AtomicLong(0)

    fun next(): Long = version.incrementAndGet()

    fun isCurrent(token: Long): Boolean = version.get() == token

    fun cancel() {
        version.incrementAndGet()
    }
}
