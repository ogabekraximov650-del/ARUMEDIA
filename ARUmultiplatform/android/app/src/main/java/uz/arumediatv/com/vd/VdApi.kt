package uz.arumediatv.com.vd

import android.content.Context
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import uz.arumediatv.com.BuildConfig
import uz.arumediatv.com.core.RustCore
import uz.arumediatv.com.core.SecureStore
import uz.arumediatv.com.data.ApiResult
import uz.arumediatv.com.data.Http
import uz.arumediatv.com.data.callJson
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit

/**
 * Video ombori (`vd`, ARUDRIVE uslubi) bilan aloqa: fayl yangi tizimda bormi (`/api/vd/info`), isitish (Telegram -> Cloudflare kesh) va
 * pleyer manzili. Kalit (bitta fayl = bitta kalit) faqat kirgan foydalanuvchiga beriladi; xotirada va Keystore bilan shifrlangan
 * SharedPreferences'da saqlanadi (tarmoqsiz ochish uchun kerak emas: ko'rilgan joy telefon keshida ochilgan holda turadi).
 */
object VdApi {
    private val base = BuildConfig.API_BASE
    private val mem = ConcurrentHashMap<String, Info>()

    /** Pullik bo'lim qismi (`gated`) kaliti diskka YOZILMAYDI va shuncha vaqtdan keyin xotiradan ham yaroqsiz: obuna tugasa qism yopiladi. */
    const val GATED_TTL_MS = 10 * 60 * 1000L

    class Info(
        val name: String, val size: Long, val key: String, val state: String, val chunks: Int, val stored: Int,
        val gated: Boolean = false, val at: Long = System.currentTimeMillis(),
    ) {
        val ready: Boolean get() = state == "ready"
        /** Kalit hali ishonchlimi: oddiy fayl — doim; `gated` — TTL ichida. */
        val fresh: Boolean get() = !gated || System.currentTimeMillis() - at < GATED_TTL_MS
        /** Birinchi bo'lak Telegram'ga saqlangan bo'lsa pleyer ochiladi (qolganlari saqlanguncha kutadi). */
        val playable: Boolean get() = size > 0 && (key.length == 32 || key.length == 64) && (ready || stored > 0)
        val preparing: Boolean get() = size > 0 && (key.length == 32 || key.length == 64) && stored <= 0 && (state == "storing" || state == "uploaded")
    }

    enum class LookupState { PLAYABLE, PENDING, MISSING, ERROR }

    data class LookupResult(val state: LookupState, val info: Info? = null)

    private fun store(ctx: Context) = SecureStore(ctx.applicationContext, "aru_vdinfo", allowPlaintextFallback = false)

    fun cached(name: String): Info? = mem[name]

    private fun parseInfo(name: String, f: JSONObject): Info = Info(
        name, f.optLong("size"), f.optString("key"), f.optString("state"),
        f.optInt("chunks"), f.optInt("stored"), gated = f.optBoolean("gated"),
    )

    private fun rememberInfo(ctx: Context, info: Info) {
        mem[info.name] = info
        noInfo.remove(info.name)
        if (info.gated) store(ctx).remove(info.name)
        else store(ctx).putString(info.name, "${info.size}|${info.key}|${info.state}|${info.chunks}|${info.stored}|1")
    }

    private fun requestInfo(body: JSONObject, bearer: String?): ApiResult {
        var r = Http.client.callJson("$base/api/vd/info", "POST", body, bearer)
        var attempt = 0
        while (!r.ok && r.code != 0 && (r.code >= 500 || r.code == 429) && attempt < 3) {
            attempt++
            try { Thread.sleep(600L * attempt) } catch (_: InterruptedException) { break }
            r = Http.client.callJson("$base/api/vd/info", "POST", body, bearer)
        }
        return r
    }

    fun lookupDetailed(ctx: Context, name: String, bearer: String?): LookupResult {
        mem[name]?.takeIf { it.ready && it.fresh }?.let { return LookupResult(LookupState.PLAYABLE, it) }
        stored(ctx, name)?.takeIf { it.ready && it.fresh }?.let { return LookupResult(LookupState.PLAYABLE, it) }
        val body = JSONObject().put("names", JSONArray().put(name))
        val r = requestInfo(body, bearer)
        if (r.ok) {
            val f = r.json?.optJSONObject("files")?.optJSONObject(name) ?: return LookupResult(LookupState.MISSING)
            val info = parseInfo(name, f)
            if (!info.playable) {
                val state = if (info.preparing) LookupState.PENDING else LookupState.MISSING
                return LookupResult(state, info)
            }
            rememberInfo(ctx, info)
            return LookupResult(LookupState.PLAYABLE, info)
        }
        if (r.code == 0) {
            val info = stored(ctx, name)
            return if (info == null) LookupResult(LookupState.ERROR) else LookupResult(LookupState.PLAYABLE, info)
        }
        return LookupResult(LookupState.ERROR)
    }

    fun lookup(ctx: Context, name: String, bearer: String?): Info? =
        lookupDetailed(ctx, name, bearer).info?.takeIf { it.playable }

    /** Tarmoqsiz: xotiradagi yoki telefonda saqlangan ma'lumot (yuklab olingan faylni oflayn ochish va hajmini bilish uchun). */
    fun stored(ctx: Context, name: String): Info? {
        mem[name]?.let { if (it.fresh) return it else mem.remove(name) }
        if (name in noInfo) return null
        val p = try { store(ctx).getString(name)?.split('|') } catch (_: Exception) { null }
        val i = if (p == null || !validRecord(name, p)) null
        else Info(name, p[0].toLongOrNull() ?: 0, p[1], p[2], p[3].toIntOrNull() ?: 0, p[4].toIntOrNull() ?: 0).takeIf { it.playable }
        if (i == null) noInfo.add(name) else mem[name] = i
        return i
    }

    /**
     * Diskdagi yozuv yaroqlimi. Qism fayllari (`ep_`, `orig_`) uchun faqat yangi format (oxirida `|1` — server pullik emas deb tasdiqlagan):
     * eski ilovada saqlangan pullik qism kalitlari shu tarzda bekor bo'ladi va qayta serverdan so'raladi.
     */
    private fun validRecord(name: String, p: List<String>): Boolean {
        if (p.size < 5) return false
        if ((name.startsWith("ep_") || name.startsWith("orig_")) && p.getOrNull(5) != "1") return false
        return true
    }

    private val noInfo = ConcurrentHashMap.newKeySet<String>()

    fun forget(ctx: Context, name: String) {
        mem.remove(name)
        store(ctx).remove(name)
        BlockCache.remove(ctx, name)
    }

    // ── Isitish (Telegram -> Cloudflare kesh) ──

    const val WARM_WINDOW = VdCtr.CHUNK

    class WarmResult(val ok: Boolean, val text: String, val total: Long = 0, val pending: Boolean = false)

    /** Oxirgi isitish natijasi (tashxis: video ochilmasa foydalanuvchiga sababi ko'rsatiladi). */
    @Volatile
    var lastWarm: String = ""

    fun warmDetailed(name: String, window: Long, force: Boolean = false): WarmResult {
        val r = warmRaw(name, window, force)
        lastWarm = r.text
        return r
    }

    private fun warmRaw(name: String, window: Long, force: Boolean): WarmResult {
        val path = "/api/warm/vd~$name"
        val req = Request.Builder().url("$base$path?w=$window" + if (force) "&force=1" else "").build()
        val t0 = System.currentTimeMillis()
        return try {
            Http.client.newBuilder().readTimeout(15, TimeUnit.MINUTES).callTimeout(0, TimeUnit.SECONDS).build().newCall(req).execute().use { r ->
                val body = r.body?.string().orEmpty()
                val j = runCatching { JSONObject(body) }.getOrNull()
                val st = j?.optString("status").orEmpty()
                val total = j?.optLong("total") ?: 0L
                val ok = r.isSuccessful && (st == "cached" || st == "warmed")
                if (ok && total > 0) VdWarm.totals[name] = total
                WarmResult(ok, "HTTP ${r.code} ${st.ifEmpty { body.take(60) }} · ${(System.currentTimeMillis() - t0) / 1000.0}s", total, st.startsWith("pending"))
            }
        } catch (e: Exception) {
            WarmResult(false, "Xato: ${e.javaClass.simpleName} ${e.message.orEmpty().take(80)}")
        }
    }

    /** Oyna keshga isitilguncha kutadi; bo'lak hali Telegram'ga saqlanmagan bo'lsa ("pending") 10 daqiqagacha qayta so'raydi. */
    fun warmBlocking(name: String, window: Long, force: Boolean = false): Boolean {
        val end = System.currentTimeMillis() + 10 * 60_000
        var first = force
        while (true) {
            val r = warmDetailed(name, window, first)
            first = false
            if (r.ok) return true
            if (!r.pending || System.currentTimeMillis() > end) return false
            Thread.sleep(3000)
        }
    }

    /** ExoPlayer manzili: yo'l imzolangan token bilan (Rust yadrosi, 6 soat). */
    fun playUrl(name: String): String {
        val path = "/api/play/vd~$name"
        val t = RustCore.playToken(path)
        return base + path + if (t.isEmpty()) "" else "?t=$t"
    }
}
