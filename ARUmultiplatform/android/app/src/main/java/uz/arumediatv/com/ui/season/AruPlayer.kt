package uz.arumediatv.com.ui.season

import android.content.Context
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import io.flutter.plugins.videoplayer.AruDataSource

/**
 * Media3 ExoPlayer o'rami: ijro holati Compose `State` sifatida (ekran kuzatadi).
 * Manba — Rust mahalliy serveri (Telegram, Range'ni qo'llaydi) yoki worker `/api/play/...`.
 */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@Stable
class AruPlayer(context: Context) {
    private val appCtx = context.applicationContext
    private val ui = android.os.Handler(android.os.Looper.getMainLooper())
    /** Yangi tizim (vd) fayl nomi (`vd://<nom>` ochilganda); 503 (kesh yo'q) bo'lsa oyna majburan qayta isitiladi, ko'pi bilan 2 marta. */
    private var vdName: String? = null
    private var vdRecoveries = 0
    private var lastRecoveryAt = 0L
    /** 1 daqiqalik oyna ([uz.arumediatv.com.vd.VdAhead]) uchun: ochiq vd faylining hajmi va kaliti. */
    private var vdSize = 0L
    private var vdKey: ByteArray? = null
    private var lastAhead = 0L

    val exo: ExoPlayer = ExoPlayer.Builder(
        context.applicationContext,
        androidx.media3.exoplayer.DefaultRenderersFactory(context.applicationContext)
            .setEnableDecoderFallback(true)
            .setExtensionRendererMode(androidx.media3.exoplayer.DefaultRenderersFactory.EXTENSION_RENDERER_MODE_PREFER),
    ).setLoadControl(
        // Flutterdagi AruLoadControl bilan bir xil: oldinga 15..30 s, orqaga 10 s, xotira chegarasi 24 MB.
        androidx.media3.exoplayer.DefaultLoadControl.Builder()
            .setBufferDurationsMs(15_000, 30_000, 1_000, 2_000)
            .setBackBuffer(10_000, true)
            .setTargetBufferBytes(if (uz.arumediatv.com.core.Perf.low) 12 * 1024 * 1024 else 24 * 1024 * 1024)
            .setPrioritizeTimeOverSizeThresholds(false)
            .build(),
    )    .build()

    var playing by mutableStateOf(false)
        private set
    var buffering by mutableStateOf(false)
        private set
    var ended by mutableStateOf(false)
        private set
    var ready by mutableStateOf(false)
        private set
    var positionMs by mutableLongStateOf(0L)
        private set
    var durationMs by mutableLongStateOf(0L)
        private set
    var speed by mutableFloatStateOf(1f)
        private set

    /** Xato matni (`null` — yo'q). */
    var error by mutableStateOf<String?>(null)

    private val listener = object : Player.Listener {
        override fun onIsPlayingChanged(isPlaying: Boolean) {
            playing = isPlaying
        }

        override fun onPlaybackStateChanged(state: Int) {
            buffering = state == Player.STATE_BUFFERING
            ended = state == Player.STATE_ENDED
            if (state == Player.STATE_READY) {
                ready = true
                tick()
            }
        }

        override fun onTracksChanged(tracks: androidx.media3.common.Tracks) {
            // Ovoz bor, video tanlanmagan (kodek/profil qo'llab-quvvatlanmaydi) — jim qora ekran o'rniga sababni ko'rsatamiz.
            val v = tracks.groups.filter { it.type == androidx.media3.common.C.TRACK_TYPE_VIDEO }
            if (v.isNotEmpty() && v.none { it.isSelected }) {
                val f = v.first().getTrackFormat(0)
                error = "Video kodek qo'llab-quvvatlanmaydi: ${f.sampleMimeType} ${f.width}x${f.height} ${f.codecs ?: ""}".trim()
            }
        }

        override fun onPlayerError(e: PlaybackException) {
            val root = generateSequence<Throwable>(e) { it.cause }.last()
            val http = (e.cause as? androidx.media3.datasource.HttpDataSource.InvalidResponseCodeException)?.responseCode
            val vn = vdName
            // Tarmoq/IO xatolari (2000..2999: uzilish, taymaut, 503, "Kesh tayyor emas") — sekin tarmoqda oddiy hol: oyna qayta isitiladi va davom etadi (3 martagacha).
            val ioErr = e.errorCode in 2000..2999
            // Hisoblagich faqat KETMA-KET xatolarni sanaydi: oxirgi tiklanishdan 1 daqiqadan ko'p o'tgan bo'lsa noldan boshlanadi. Ilgari u butun
            // film davomida yig'ilardi — uzoq ko'rishda 3 ta tasodifiy tarmoq uzilishidan keyin video butunlay to'xtab qolardi.
            val nowMs = android.os.SystemClock.elapsedRealtime()
            if (nowMs - lastRecoveryAt > 60_000) vdRecoveries = 0
            if (vn != null && vdRecoveries < 3) lastRecoveryAt = nowMs
            if (vn != null && vdRecoveries < 3 && (http == 503 || ioErr || generateSequence<Throwable>(e) { it.cause }.any { it.message?.contains("Kesh tayyor emas") == true })) {
                // Kesh o'chib ketgan (yoki oyna isitilmagan): belgi o'chadi, oyna MAJBURAN qayta isitiladi va ijro shu joydan davom etadi.
                vdRecoveries++
                val pos = exo.currentPosition.coerceAtLeast(0)
                val uri = lastUri
                val generation = openGeneration
                Thread {
                    Thread.sleep(1_500L * vdRecoveries)
                    uz.arumediatv.com.vd.VdWarm.forget(vn)
                    uz.arumediatv.com.vd.VdApi.warmBlocking(vn, pos / uz.arumediatv.com.vd.VdApi.WARM_WINDOW, force = true)
                    ui.post {
                        if (generation == openGeneration && lastUri == uri) open(uri, pos, true)
                    }
                }.start()
                return
            }
            val where = when {
                lastUri.startsWith("vd://") -> "yangi tizim"
                lastUri.startsWith("aru://") || (lastUri.contains("127.0.0.1") && lastUri.contains("/tg/")) -> "Telegram"
                lastUri.contains("127.0.0.1") -> "mahalliy kesh"
                else -> "worker"
            }
            error = "Video ochilmadi [$where] ${e.errorCodeName}" +
                (http?.let { " HTTP $it" } ?: "") +
                (root.message?.takeIf { it.isNotBlank() }?.let { " — ${it.take(120)}" } ?: "")
            playing = false
        }
    }

    init {
        exo.addListener(listener)
    }

    private var lastUri = ""
    private var openGeneration = 0L
    private val reporter = java.util.concurrent.Executors.newSingleThreadExecutor()

    fun open(uri: String, startMs: Long, play: Boolean) {
        openGeneration++
        lastUri = uri
        report(close = true)
        posName = if (uri.startsWith("aru://")) uri.substringAfterLast('/').substringBefore('?') else null
        error = null
        ended = false
        ready = false
        positionMs = startMs
        durationMs = 0
        if (!uri.startsWith("vd://") || vdName != uri.removePrefix("vd://")) uz.arumediatv.com.vd.VdAhead.stop(vdName)
        if (!uri.startsWith("vd://")) { vdName = null; vdKey = null }
        if (uri.startsWith("vd://")) {
            // Yangi tizim: 18 MiB shifrlangan bo'laklar (Telegram -> Cloudflare kesh), shifrni ilova ochadi, ko'rilgan joy telefon keshida.
            val name = uri.removePrefix("vd://")
            if (vdName != name) vdRecoveries = 0
            vdName = name
            posName = null
            val info = uz.arumediatv.com.vd.VdApi.cached(name)
            if (info == null) {
                error = "Video ma'lumoti topilmadi"
                return
            }
            vdSize = info.size
            vdKey = uz.arumediatv.com.vd.VdCtr.hex(info.key)
            val item = MediaItem.Builder().setUri(uz.arumediatv.com.vd.VdApi.playUrl(name)).setMimeType(androidx.media3.common.MimeTypes.VIDEO_MP4).build()
            val factory = uz.arumediatv.com.vd.VdWarm.mediaSourceFactory(name, appCtx, info.size, info.key)
            exo.setMediaSource(factory.createMediaSource(item), startMs.coerceAtLeast(0))
        } else if (uri.startsWith("aru://")) {
            val item = MediaItem.Builder().setUri(uri).setMimeType(androidx.media3.common.MimeTypes.VIDEO_MP4).build()
            val factory = androidx.media3.exoplayer.source.ProgressiveMediaSource.Factory(AruDataSource.Factory())
                .setContinueLoadingCheckIntervalBytes(256 * 1024)
            exo.setMediaSource(factory.createMediaSource(item), startMs.coerceAtLeast(0))
        } else {
            exo.setMediaItem(MediaItem.fromUri(uri), startMs.coerceAtLeast(0))
        }
        exo.setPlaybackSpeed(speed)
        exo.prepare()
        exo.playWhenReady = play
    }

    fun reset() {
        openGeneration++
        report(close = true)
        posName = null
        lastUri = ""
        uz.arumediatv.com.vd.VdAhead.stop(vdName)
        vdName = null
        vdKey = null
        vdSize = 0L
        vdRecoveries = 0
        lastRecoveryAt = 0L
        exo.removeListener(listener)
        exo.stop()
        exo.clearMediaItems()
        error = null
        playing = false
        buffering = true
        ended = false
        ready = false
        positionMs = 0L
        durationMs = 0L
        exo.addListener(listener)
    }

    /** Yuklangan (buferdagi) ulush 0..1. */
    fun bufferedRatio(): Float {
        val d = exo.duration
        return if (d > 0) (exo.bufferedPosition.toFloat() / d).coerceIn(0f, 1f) else 0f
    }

    // ── Sirpanuvchi oyna: ijro joyidan ko'pi bilan 1 daqiqa oldinga yuklanadi (Rust `rust_player_position`) ──
    private var posName: String? = null
    private var lastReport = 0L

    private fun report(force: Boolean = false, close: Boolean = false) {
        val n = posName ?: return
        val now = android.os.SystemClock.uptimeMillis()
        if (!force && !close && now - lastReport < 800) return
        lastReport = now
        val pos = exo.currentPosition.coerceAtLeast(0)
        val dur = if (close) 0L else (exo.duration.takeIf { it > 0 } ?: 0L)
        if (!close && dur <= 0) return
        val buf = exo.playbackState == Player.STATE_BUFFERING
        try { reporter.execute { uz.arumediatv.com.core.RustCore.playerPosition(n, pos, dur, buf) } } catch (_: Exception) {}
    }

    /** Yangi tizim: ijro joyidan oldinda 10 MiB dan kam qolsa keyingi 18 MiB oyna fonda olinadi ([uz.arumediatv.com.vd.AheadPlan]). */
    private fun ahead(force: Boolean = false) {
        val n = vdName ?: return
        val k = vdKey ?: return
        val now = android.os.SystemClock.uptimeMillis()
        if (!force && now - lastAhead < 1000) return
        lastAhead = now
        uz.arumediatv.com.vd.VdAhead.onPosition(appCtx, n, vdSize, k, exo.currentPosition.coerceAtLeast(0))
    }

    fun tick() {
        positionMs = exo.currentPosition.coerceAtLeast(0)
        val d = exo.duration
        if (d > 0) durationMs = d
        report()
        ahead()
    }

    fun play() {
        if (ended) exo.seekTo(0)
        exo.playWhenReady = true
    }

    fun pause() {
        exo.playWhenReady = false
    }

    fun toggle() = if (exo.playWhenReady && !ended) pause() else play()

    fun seekTo(ms: Long) {
        val max = if (durationMs > 0) durationMs else Long.MAX_VALUE
        exo.seekTo(ms.coerceIn(0, max))
        positionMs = exo.currentPosition
        report(force = true)
        ahead(force = true)
    }

    fun seekBy(deltaMs: Long) = seekTo(exo.currentPosition + deltaMs)

    fun changeSpeed(v: Float) {
        speed = v
        exo.setPlaybackSpeed(v)
    }

    fun release() {
        openGeneration++
        report(close = true)
        uz.arumediatv.com.vd.VdAhead.stop(vdName)
        reporter.shutdown()
        exo.removeListener(listener)
        exo.release()
    }
}
