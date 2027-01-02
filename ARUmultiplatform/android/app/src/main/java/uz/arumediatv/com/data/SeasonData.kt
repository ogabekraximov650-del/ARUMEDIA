package uz.arumediatv.com.data

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import okhttp3.OkHttpClient
import org.json.JSONArray
import org.json.JSONObject
import uz.arumediatv.com.BuildConfig
import java.io.File

val QUALITIES = listOf("1080p", "720p", "480p", "360p")

/**
 * BOSHQA TARJIMADAGI bir xil qism (server `voices` massividan).
 *
 * Har ovoz O'Z `epizod_id`, O'Z sifatlari va O'Z introlari bilan keladi — serverda
 * hech narsa ko'chirilmaydi: ikki tarjima `epizod_number` bo'yicha moslashadi.
 * Tanlanganda pleyer shu ovozning faylini ochadi, pozitsiya esa saqlanadi.
 */
data class Voice(
    val animeId: Long,
    val seasonId: Long,
    val epizodId: Long,
    val trId: Long,
    val trName: String,
    val trPhoto: String,
    val free: Boolean,
    val urls: Map<String, String>,
    val sizes: Map<String, Long>,
    val intro: List<LongRange>,
) {
    val qualities: List<String> get() = QUALITIES.filter { !urls[it].isNullOrEmpty() }
    val highestQuality: String? get() = qualities.firstOrNull()

    fun urlFor(q: String?): String {
        if (q != null) urls[q]?.takeIf { it.isNotEmpty() }?.let { return it }
        return qualities.firstOrNull()?.let { urls[it] }.orEmpty()
    }
}

/** Bitta qism (`GET /api/epizods/:anime/:season` qatori). */
data class Episode(
    val id: Long,
    val number: Int,
    val name: String,
    val urls: Map<String, String>,
    val sizes: Map<String, Long>,
    /** Intro oraliqlari (millisekund). */
    val intro: List<LongRange>,
    val originVideo: String,
    val views: Long,
    /** Qismning umumiy tomosha vaqti (ms) va joylangan vaqti (ms, 0 — noma'lum). */
    val watchMs: Long = 0,
    val addedAt: Long = 0,
    /** Bepul qismmi (server `free`; eski keshda yo'q — bepul deb olinadi). Pullik bo'limda faqat 1-qism bepul. */
    val free: Boolean = true,
    /** Boshqa tarjimadagi bir xil qismlar (server `voices`); bo'sh — faqat bitta ovoz. */
    val voices: List<Voice> = emptyList(),
) {
    val qualities: List<String> get() = QUALITIES.filter { !urls[it].isNullOrEmpty() }

    /** Eng yuqori sifat (`QUALITIES` yuqoridan pastga): qism BIRINCHI marta ochilganda shu tanlanadi (foydalanuvchi talabi: 360p emas, 1080p). */
    val highestQuality: String? get() = qualities.firstOrNull()

    fun urlFor(q: String?): String {
        if (q != null) urls[q]?.takeIf { it.isNotEmpty() }?.let { return it }
        return qualities.firstOrNull()?.let { urls[it] }.orEmpty()
    }

    fun qualityOf(url: String): String = QUALITIES.firstOrNull { urls[it] == url }.orEmpty()

    /** Qism kodlanayotgan paytda worker ASL videoni sifat o'rnida beradi — ilovada "Original". */
    fun isOrigin(q: String): Boolean {
        if (originVideo.isEmpty()) return false
        val u = urls[q].orEmpty()
        return u == originVideo || u.endsWith("/$originVideo")
    }

    fun qualityTitle(q: String) = if (isOrigin(q)) "Original" else q

    companion object {
        /** `1:23`, `83` (soniya), `1:02:03` -> millisekund; xato -> 0. */
        fun introMs(raw: String?): Long {
            val t = raw?.trim().orEmpty()
            if (t.isEmpty()) return 0
            if (!t.contains(':')) return (t.toLongOrNull() ?: 0).coerceAtLeast(0) * 1000
            val parts = t.split(':')
            if (parts.size > 3) return 0
            var total = 0L
            for (p in parts) {
                val v = p.trim().toLongOrNull() ?: return 0
                if (v < 0) return 0
                total = total * 60 + v
            }
            return total * 1000
        }

        fun from(o: JSONObject): Episode {
            val urls = QUALITIES.associateWith { o.optString("url_$it") }.filterValues { it.isNotEmpty() }
            val sizes = QUALITIES.associateWith { o.optLong("size_$it") }
            return Episode(
                id = o.optLong("epizod_id"),
                number = o.optInt("epizod_number"),
                name = o.optString("epizod_name"),
                urls = urls, sizes = sizes, intro = introsOf(o),
                originVideo = o.optString("origin_video"),
                views = o.optLong("views_total"),
                watchMs = o.optLong("watch_ms_total"),
                addedAt = o.optLong("ready_at").takeIf { it > 0 } ?: o.optLong("created_at"),
                free = o.optBoolean("free", true),
                voices = o.optJSONArray("voices")?.let { a ->
                    (0 until a.length()).mapNotNull { a.optJSONObject(it)?.let(::voiceFrom) }
                }.orEmpty(),
            )
        }

        /** Intro oraliqlari: 5 juftlik (`intro_1`..`intro_10`), matn `5:14` yoki soniya. */
        private fun introsOf(o: JSONObject): List<LongRange> = (1..9 step 2).mapNotNull { i ->
            val a = introMs(o.optString("intro_$i"))
            val b = introMs(o.optString("intro_${i + 1}"))
            if (a > 0 && b > a) a..b else null
        }

        /** `voices` qatori. ID'lari yo'q qator — ovoz emas (o'tkazib yuboriladi). */
        private fun voiceFrom(o: JSONObject): Voice? {
            val aid = o.optLong("anime_id")
            val sid = o.optLong("season_id")
            val eid = o.optLong("epizod_id")
            if (aid <= 0L || sid <= 0L || eid <= 0L) return null
            return Voice(
                animeId = aid, seasonId = sid, epizodId = eid,
                trId = o.optLong("tr_id"),
                trName = o.optString("tr_name").trim(),
                trPhoto = o.optString("tr_photo"),
                free = o.optBoolean("free", true),
                urls = QUALITIES.associateWith { o.optString("url_$it") }.filterValues { it.isNotEmpty() },
                sizes = QUALITIES.associateWith { o.optLong("size_$it") },
                intro = introsOf(o),
            )
        }
    }
}

fun List<Episode>.playbackCacheIdentity(): List<Pair<Long, Map<String, String>>> = map { it.id to it.urls }

/** Bo'lim ma'lumoti (`GET /api/season/:anime/:season`). */
data class SeasonInfo(
    val season: JSONObject,
    val rating: Double,
    val myStars: Int,
    val isFav: Boolean,
) {
    fun long(k: String): Long = season.optLong(k)
    fun str(k: String): String = season.optString(k).takeIf { it != "null" }.orEmpty()
    val views: Long get() = long("views_total")
    val watchMs: Long get() = long("watch_ms_total")
    val favCount: Long get() = long("fav_count")
    val ratingCount: Long get() = long("rating_count")

    fun toJson(): JSONObject = JSONObject().put("season", season).put("rating", rating).put("my_stars", myStars).put("is_fav", isFav)

    companion object {
        fun from(j: JSONObject) = SeasonInfo(
            season = j.optJSONObject("season") ?: JSONObject(),
            rating = j.optDouble("rating", 0.0).let { if (it.isNaN()) 0.0 else it },
            myStars = j.optInt("my_stars"),
            isFav = j.optBoolean("is_fav"),
        )
    }
}

/**
 * Pleyer sahifasi ma'lumotlari: qismlar, bo'lim ma'lumoti, boshqa bo'limlar — hammasi avval DISKDAGI nusxadan (oflayn),
 * keyin serverdan. Baho va sevimli — avval telefonda (`SyncQueue`), serverga bitta paket bo'lib ketadi.
 */
class SeasonRepository(
    context: Context,
    private val auth: AuthService,
    private val sync: () -> SyncQueue,
    private val library: () -> LibraryStore,
    private val seasonsStore: () -> SeasonsStore? = { null },
    private val client: OkHttpClient = Http.client,
    private val base: String = BuildConfig.API_BASE,
) {
    private val dir = File(context.filesDir, "cache").apply { mkdirs() }

    private companion object {
        const val EPISODES_TTL = 10 * 60_000L
        const val SEASONS_TTL = 30 * 60_000L
        const val INFO_TTL = 5 * 60_000L
    }

    private fun read(name: String): String? = try {
        File(dir, name).takeIf { it.exists() }?.readText()
    } catch (_: Exception) {
        null
    }

    /** Diskdagi nusxa shu muddatdan yangi bo'lsa serverga (worker/Turso) bormaymiz. */
    private fun fresh(name: String, ttlMs: Long): Boolean =
        File(dir, name).let { it.exists() && System.currentTimeMillis() - it.lastModified() < ttlMs }

    private fun write(name: String, text: String) {
        try {
            File(dir, name).writeText(text)
        } catch (_: Exception) {
        }
    }

    // ── Qismlar ──
    private fun parseEpisodes(text: String): List<Episode> = try {
        val a = JSONArray(text)
        (0 until a.length()).mapNotNull { a.optJSONObject(it) }.map(Episode::from)
    } catch (_: Exception) {
        emptyList()
    }

    suspend fun cachedEpisodes(a: Long, s: Long): List<Episode>? = withContext(Dispatchers.IO) {
        read("eps_${a}_$s.json")?.let(::parseEpisodes)?.takeIf { it.isNotEmpty() }
    }

    /** `null` — tarmoq xatosi (kesh saqlanib qoladi). */
    suspend fun fetchEpisodes(a: Long, s: Long, force: Boolean = false): List<Episode>? = withContext(Dispatchers.IO) {
        if (!force && fresh("eps_${a}_$s.json", EPISODES_TTL)) return@withContext null // kesh yangi — server so'ralmaydi
        val (code, text) = client.callText("$base/api/epizods/$a/$s")
        if (code != 200) return@withContext null
        val list = parseEpisodes(text)
        write("eps_${a}_$s.json", text)
        list
    }

    // ── Bo'limlar (shu animening boshqa bo'limlari) ──
    private fun parseSeasons(text: String): List<Season> = try {
        Json.parseToJsonElement(text).jsonArray.mapNotNull { it.toSeason() }.sortedBy { it.sectionNo }
    } catch (_: Exception) {
        emptyList()
    }

    suspend fun cachedSeasons(a: Long): List<Season>? = withContext(Dispatchers.IO) {
        read("seasons_anime_$a.json")?.let(::parseSeasons)?.takeIf { it.isNotEmpty() }
    }

    suspend fun fetchSeasons(a: Long, force: Boolean = false): List<Season>? = withContext(Dispatchers.IO) {
        if (!force && fresh("seasons_anime_$a.json", SEASONS_TTL)) return@withContext null
        val (code, text) = client.callText("$base/api/seasons/anime/$a")
        if (code != 200) return@withContext null
        write("seasons_anime_$a.json", text)
        parseSeasons(text)
    }

    // ── Bo'lim ma'lumoti, baho, sevimli ──
    private fun key(a: Long, s: Long) = "season_${a}_$s.json"

    fun infoFromDisk(a: Long, s: Long): SeasonInfo? = try {
        read(key(a, s))?.let { withPending(a, s, SeasonInfo.from(JSONObject(it))) }
    } catch (_: Exception) {
        null
    }

    suspend fun loadInfo(a: Long, s: Long): SeasonInfo? = withContext(Dispatchers.IO) {
        if (fresh(key(a, s), INFO_TTL)) return@withContext infoFromDisk(a, s)
        val (code, text) = client.callText("$base/api/season/$a/$s", auth.sessionToken)
        if (code != 200) return@withContext infoFromDisk(a, s)
        try {
            val j = JSONObject(text)
            write(key(a, s), text)
            withPending(a, s, SeasonInfo.from(j))
        } catch (_: Exception) {
            infoFromDisk(a, s)
        }
    }

    /** Serverdan kelgan javob ustiga hali yuborilmagan baho/sevimli qo'yiladi (yo'qolib qolmasin). */
    private fun withPending(a: Long, s: Long, info: SeasonInfo): SeasonInfo {
        val k = "$a:$s"
        var out = info
        sync().pendingFavorites()[k]?.let { fav ->
            if (fav != out.isFav) out = withFav(out, fav)
        }
        sync().pendingRatings()[k]?.let { stars ->
            if (stars != out.myStars) out = withStars(out, stars)
        }
        // Hali yuborilmagan ko'rish va tomosha vaqti (diskda xom server nusxasi turadi, shuning uchun ikki marta sanalmaydi).
        val h = sync().pendingHistory().filter { it.animeId == a && it.seasonId == s && !it.deleted }
        val v = h.count { it.newView }.toLong()
        val ms = h.sumOf { it.watchedMs }
        if (v > 0 || ms > 0) out = LocalOverlay.addWatch(out, v, ms)
        return out
    }

    private fun withFav(i: SeasonInfo, on: Boolean): SeasonInfo {
        val season = JSONObject(i.season.toString())
        val cnt = if (i.isFav == on) i.favCount else (i.favCount + if (on) 1 else -1).coerceAtLeast(0)
        season.put("fav_count", cnt)
        return SeasonInfo(season, i.rating, i.myStars, on)
    }

    /** Server qoidasi bilan bir xil: oddiy o'rtacha (eski baho ayiriladi, yangisi qo'shiladi). */
    private fun withStars(i: SeasonInfo, stars: Int): SeasonInfo {
        val oldCount = i.ratingCount
        val oldSum = if (i.season.has("rating_sum")) i.season.optLong("rating_sum") else Math.round(i.rating * oldCount)
        val count = oldCount + if (i.myStars > 0) 0 else 1
        val sum = oldSum + stars - i.myStars
        val rating = if (count <= 0) 0.0 else Math.round(sum.toDouble() / count * 100) / 100.0
        val season = JSONObject(i.season.toString())
        season.put("rating_count", count)
        season.put("rating_sum", sum)
        return SeasonInfo(season, rating, stars, i.isFav)
    }

    fun rate(a: Long, s: Long, stars: Int, current: SeasonInfo): SeasonInfo {
        val next = withStars(current, stars)
        write(key(a, s), next.toJson().toString())
        sync().putRating(a, s, stars, current.myStars)
        seasonsStore()?.patch(a, s) { LocalOverlay.rated(it, current.myStars, stars) }
        return next
    }

    fun setFavorite(season: Season, on: Boolean, current: SeasonInfo): SeasonInfo {
        val next = withFav(current, on)
        write(key(season.animeId, season.seasonId), next.toJson().toString())
        sync().putFavorite(season.animeId, season.seasonId, on)
        library().applyFavorite(season, on)
        return next
    }
}

/**
 * UZ: Qurilmadagi o'zgarish DARHOL ko'rinadi (ko'rish, tomosha vaqti, baho); server paketi keyin ketadi.
 * EN: local changes show instantly (views, watch time, rating); the server batch follows later.
 * RU: локальные изменения видны сразу; пакет на сервер уходит позже.
 */
object LocalOverlay {
    fun addWatch(i: SeasonInfo, dViews: Long, dMs: Long): SeasonInfo {
        val season = JSONObject(i.season.toString())
        season.put("views_total", i.views + dViews)
        season.put("watch_ms_total", i.watchMs + dMs)
        return SeasonInfo(season, i.rating, i.myStars, i.isFav)
    }

    /** Ro'yxat kartasi: baho o'zgargach o'rtacha va soni (eski baho ayiriladi, yangisi qo'shiladi). */
    fun rated(s: Season, prev: Int, stars: Int): Season {
        val sum = Math.round(s.ratingAvg * s.ratingCount) - prev + stars
        val count = s.ratingCount + if (prev > 0) 0 else 1
        return s.copy(ratingAvg = if (count <= 0) 0.0 else sum.toDouble() / count, ratingCount = count)
    }

    fun viewed(s: Season, dViews: Long): Season = if (dViews == 0L) s else s.copy(views = s.views + dViews)

    /** Serverdan kelgan ro'yxat ustiga hali yuborilmagan baho va ko'rishlar. */
    fun list(items: List<Season>, ratings: Map<String, Pair<Int, Int>>, history: List<SyncQueue.PendingHistory>): List<Season> {
        if (ratings.isEmpty() && history.none { it.newView && !it.deleted }) return items
        val views = history.filter { it.newView && !it.deleted }.groupingBy { "${it.animeId}:${it.seasonId}" }.eachCount()
        return items.map { s ->
            var out = s
            ratings[s.key]?.let { (p, n) -> out = rated(out, p, n) }
            views[s.key]?.let { out = viewed(out, it.toLong()) }
            out
        }
    }
}

/** Davom etish joyini tanlash (sofi mantiq, test qilinadi). */
object ResumePoint {
    /**
     * BITTA umumiy vaqt (sifatdan mustaqil): aniq so'ralgan joy (`resumeAt`) > qism bo'yicha saqlangan joy > server tarixi (faqat yangiroq bo'lsa
     * yoki mahalliy joy yo'q bo'lsa). Faylga bog'liq joy (`urlPos`) endi YOZILMAYDI; faqat eski o'rnatishlardan qolgan qiymat uchun oxirgi zaxira.
     */
    fun choose(resumeAt: Long?, localPos: Long, localStamp: Long, histPos: Long, histUpdatedAt: Long, urlPos: Long): Long {
        if (resumeAt != null) return resumeAt
        val pick = if (histPos > 0 && (localPos <= 0 || histUpdatedAt > localStamp + 2000)) histPos else localPos
        return if (pick > 0) pick else urlPos
    }

    fun chooseForEpisode(
        resumeAt: Long?, localPos: Long, localStamp: Long, histPos: Long, histUpdatedAt: Long,
        urlPos: Long, hasEpisodeSave: Boolean,
    ): Long = choose(
        resumeAt, localPos, localStamp, histPos, histUpdatedAt,
        if (hasEpisodeSave) urlPos else 0L,
    )
}

/** Qayerda to'xtagani (qism fayli nomi bo'yicha) — keyingi safar shu joydan davom etadi. */
class WatchProgress(context: Context) {
    private val prefs = context.getSharedPreferences("aru_progress", Context.MODE_PRIVATE)

    fun save(url: String, positionMs: Long, durationMs: Long) {
        val n = Names.fileNameOf(url)
        if (n.isEmpty() || durationMs <= 0) return
        prefs.edit().putString(n, "$positionMs/$durationMs").apply()
    }

    fun forget(url: String) {
        val n = Names.fileNameOf(url)
        if (n.isNotEmpty()) prefs.edit().remove(n).apply()
    }

    /** Tugab qolgan (oxirgi 5 soniya) yoki 3 soniyadan kam bo'lsa 0 — boshidan. */
    fun positionOf(url: String): Long {
        val v = prefs.getString(Names.fileNameOf(url), null) ?: return 0
        val p = v.substringBefore('/').toLongOrNull() ?: return 0
        val d = v.substringAfter('/').toLongOrNull() ?: return 0
        return if (p < 3000 || p > d - 5000) 0 else p
    }

    /**
     * QISM bo'yicha ijro joyi (sifatdan mustaqil): har sifat alohida fayl, shu sabab faqat fayl nomi bo'yicha saqlansa boshqa sifatda (yoki oflaynda yuklab olingan sifatda) ochilganda joy topilmasdi.
     * Format: "pozitsiya/davomiylik/sifat/vaqt(ms)". Vaqt — qaysi nusxa (telefon yoki server tarixi) yangiroq ekanini aniqlash uchun.
     */
    fun saveEpisode(key: String, positionMs: Long, durationMs: Long, quality: String) {
        if (key.isEmpty() || durationMs <= 0) return
        prefs.edit().putString("e:$key", "$positionMs/$durationMs/$quality/${System.currentTimeMillis()}").apply()
    }

    /** Qism bo'yicha joy oxirgi marta saqlangan vaqt (ms); eski yozuvlarda yo'q — 0. */
    fun episodeStamp(key: String): Long = prefs.getString("e:$key", null)?.split('/')?.getOrNull(3)?.toLongOrNull() ?: 0L

    /** Qism bo'yicha saqlangan (pozitsiya, sifat); tugab qolgan (oxirgi 5 s) yoki 3 s dan kam bo'lsa pozitsiya 0. */
    fun episodeState(key: String): Pair<Long, String>? {
        val v = prefs.getString("e:$key", null) ?: return null
        val a = v.split('/')
        val p = a.getOrNull(0)?.toLongOrNull() ?: return null
        val d = a.getOrNull(1)?.toLongOrNull() ?: return null
        val q = a.getOrNull(2).orEmpty()
        return (if (p < 3000 || p > d - 5000) 0L else p) to q
    }

    /** (pozitsiya, davomiylik) ms — saqlangan bo'lsa. */
    fun snapshot(url: String): Pair<Long, Long>? {
        val v = prefs.getString(Names.fileNameOf(url), null) ?: return null
        val p = v.substringBefore('/').toLongOrNull() ?: return null
        val d = v.substringAfter('/').toLongOrNull() ?: return null
        return if (d <= 0) null else p to d
    }

    /** 0..1 (qism ro'yxatidagi chiziq uchun). */
    fun fractionOf(url: String): Float {
        val v = prefs.getString(Names.fileNameOf(url), null) ?: return 0f
        val p = v.substringBefore('/').toLongOrNull() ?: return 0f
        val d = v.substringAfter('/').toLongOrNull() ?: return 0f
        return if (d <= 0) 0f else (p.toFloat() / d).coerceIn(0f, 1f)
    }
}

/** Pleyer manbasi: avval Telegram (mahalliy server), bo'lmasa worker `/api/play/...` (Cloudflare keshidan oqim). */
object PlaySource {
    data class Source(val uri: String, val viaTelegram: Boolean, val local: Boolean = false, val viaVd: Boolean = false)
    data class ResolveResult(val source: Source?, val message: String? = null, val autoRetry: Boolean = false)

    /** Yangi tizimda (vd) ochilmagan fayllar: shu ishga tushishda eski yo'l (Telegram) bilan ochiladi. */
    val vdFailed: MutableSet<String> = java.util.concurrent.ConcurrentHashMap.newKeySet()

    /**
     * Qoida: fayl telefonda TO'LIQ bor -> mahalliy kesh serveri (internet kerak emas); aks holda internet bor bo'lsa
     * Telegram, bo'lmasa (yoki xato) worker keshi; internet ham yo'q bo'lsa — `null`.
     */
    suspend fun prepareWorker(url: String): Boolean = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
        if (uz.arumediatv.com.AppServices.videoCache.ensureStarted() <= 0) return@withContext false
        for (attempt in 0 until 2) {
            if (attempt > 0) uz.arumediatv.com.core.RustCore.videoPrepareReset(url)
            if (uz.arumediatv.com.core.RustCore.videoPrepare(url) <= 0) return@withContext false
            val deadline = System.currentTimeMillis() + 16 * 60_000L
            while (true) {
                when (uz.arumediatv.com.core.RustCore.videoPrepareStatus(url)) {
                    1 -> return@withContext true
                    2 -> break
                }
                if (System.currentTimeMillis() >= deadline) break
                kotlinx.coroutines.delay(300)
            }
        }
        false
    }

    suspend fun cacheCloudflare(url: String, expectedSize: Long): Boolean = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
        val name = Names.fileNameOf(url)
        if (name.isNotEmpty()) {
            val result = uz.arumediatv.com.vd.VdApi.lookupDetailed(
                uz.arumediatv.com.AppServices.appContext, name, uz.arumediatv.com.AppServices.auth.sessionToken,
            )
            val info = result.info
            if (info?.playable == true) {
                val windows = if (info.chunks > 0) info.chunks else ((info.size + uz.arumediatv.com.vd.VdApi.WARM_WINDOW - 1) / uz.arumediatv.com.vd.VdApi.WARM_WINDOW).toInt()
                for (window in 0 until windows) {
                    if (!currentCoroutineContext().isActive) return@withContext false
                    if (uz.arumediatv.com.vd.VdWarm.isWarm(name, window.toLong())) continue
                    if (!uz.arumediatv.com.vd.VdApi.warmBlocking(name, window.toLong())) return@withContext false
                    uz.arumediatv.com.vd.VdWarm.markWarm(name, window.toLong())
                }
                return@withContext true
            }
            if (result.state == uz.arumediatv.com.vd.VdApi.LookupState.PENDING) return@withContext false
        }
        if (!url.contains("/api/image/")) return@withContext false
        if (uz.arumediatv.com.AppServices.videoCache.ensureStarted() <= 0) return@withContext false
        if (expectedSize <= 0 && !prepareWorker(url)) return@withContext false
        val total = uz.arumediatv.com.core.RustCore.videoTotal(url).takeIf { it > 0 } ?: expectedSize
        if (total <= 0) return@withContext false
        val windowSize = 480L * 1024 * 1024
        val windows = (total + windowSize - 1) / windowSize
        for (window in 0 until windows) {
            if (!currentCoroutineContext().isActive) return@withContext false
            val status = uz.arumediatv.com.core.RustCore.videoWorkerWindowStatus(url, window)
            if (status == 1) continue
            if (status != 0 && uz.arumediatv.com.core.RustCore.videoWarmWindow(url, window) <= 0) return@withContext false
            val deadline = System.currentTimeMillis() + 16 * 60_000L
            var ready = false
            while (!ready) {
                when (uz.arumediatv.com.core.RustCore.videoWorkerWindowStatus(url, window)) {
                    1 -> ready = true
                    2 -> return@withContext false
                }
                if (!ready) {
                    if (System.currentTimeMillis() >= deadline) return@withContext false
                    kotlinx.coroutines.delay(300)
                }
            }
        }
        true
    }

    suspend fun resolve(url: String, tg: TelegramService, preferWorker: Boolean = false): Source? =
        resolveDetailed(url, tg, preferWorker).source

    suspend fun resolveDetailed(url: String, tg: TelegramService, preferWorker: Boolean = false): ResolveResult {
        val cache = uz.arumediatv.com.AppServices.videoCache
        if (!preferWorker && cache.isComplete(url)) cache.proxyUri(url)?.let {
            return ResolveResult(Source(it, false, local = true))
        }
        run {
            val vname = Names.fileNameOf(url)
            if (vname.isNotEmpty() && (vname !in vdFailed || !tg.state.value.authorized)) {
                val appCtx = uz.arumediatv.com.AppServices.appContext
                val local = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                    uz.arumediatv.com.vd.VdDownloads.isComplete(appCtx, vname) && uz.arumediatv.com.vd.VdApi.stored(appCtx, vname) != null
                }
                if (local) return ResolveResult(Source("vd://$vname", false, local = true, viaVd = true))
                val result = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                    uz.arumediatv.com.vd.VdApi.lookupDetailed(appCtx, vname, uz.arumediatv.com.AppServices.auth.sessionToken)
                }
                if (result.info?.playable == true) return ResolveResult(Source("vd://$vname", false, viaVd = true))
                when (result.state) {
                    uz.arumediatv.com.vd.VdApi.LookupState.PENDING -> return ResolveResult(
                        null, "Video hali tayyorlanmoqda. Birozdan keyin avtomatik qayta uriniladi.", autoRetry = true,
                    )
                    else -> Unit
                }
            }
        }
        if (!Net.isOnline(uz.arumediatv.com.AppServices.appContext)) {
            return ResolveResult(null, "Bu qism yuklab olinmagan — internetga ulaning")
        }
        if (!preferWorker) tg.playUrl(url)?.let {
            val name = Names.fileNameOf(url)
            if (cache.ensureStarted() > 0 && name.isNotEmpty()) return ResolveResult(Source("aru://file/$name", true))
            return ResolveResult(Source(it, true))
        }
        val workerUrl = worker(url) ?: return ResolveResult(null, "Videoni ochib bo'lmadi")
        if (!url.contains("/api/image/")) return ResolveResult(Source(workerUrl, false))
        if (!prepareWorker(url)) {
            return ResolveResult(null, "Video Cloudflare keshiga tayyorlanmadi. Qayta urinishing.", autoRetry = true)
        }
        return ResolveResult(Source(workerUrl, false))
    }

    fun worker(url: String): String? {
        val mark = "/api/image/"
        val i = url.indexOf(mark)
        if (i < 0) return url.takeIf { it.startsWith("http") }
        val name = url.substring(i + mark.length).substringBefore('?')
        val path = "/api/play/$name"
        val token = uz.arumediatv.com.core.RustCore.playToken(path)
        val host = url.substring(0, i).ifEmpty { BuildConfig.API_BASE }
        return if (token.isEmpty()) "$host$path" else "$host$path?t=$token"
    }
}
