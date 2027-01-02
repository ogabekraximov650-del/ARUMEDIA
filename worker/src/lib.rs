// src/lib.rs — Cloudflare Worker (Rust + WASM)
// worker crate v0.8.5
//
// Jadvallar:
// anime_db — anime registri.
// season_db — bo'limlar. PRIMARY KEY (anime_id, season_id). bolim_id — ko'rsatish raqami.
// epizod_db — epizodlar. PRIMARY KEY (anime_id, season_id, epizod_id).
//
// MUHIM: Turso'da photo_url / url_360p / url_480p / url_720p / url_1080p
// ustunlarida FAQAT B2 fayl nomi saqlanadi (masalan "abc123.mp4"), to'liq
// URL emas — shu tufayli worker domeni o'zgarsa ham eski yozuvlar buzilmaydi.
// Har bir GET/POST/PUT javobida to'liq URL SHU SO'ROVNING domeni asosida
// DINAMIK ravishda quriladi (resolve_url/resolve_fields). Eski (hali
// to'liq URL bilan saqlangan) qatorlar ham to'g'ri ishlaydi — resolve_url
// qiymat allaqachon "http" bilan boshlansa uni o'zgartirmasdan qaytaradi.
//
// /api/image/:filename — B2 proxy, 450MB'lik bo'laklarga bo'lib
// Cloudflare Cache API orqali keshlaydi (1000 kunga). Bo'lak birinchi
// so'ralganda B2'dan OQIM (quvur) orqali — xotiraga to'liq yig'ilmasdan
// — olinib keshga yoziladi; keyingi barcha so'rovlar to'g'ridan-to'g'ri
// keshdan xizmat qiladi va B2'ga umuman murojaat qilinmaydi. Mijoz
// so'ragan 1 MB'lik oraliqni keshdan CLOUDFLARE'NING O'ZI kesib beradi
// (Range so'rovi orqali), shu sabab worker xotirasi bo'lak hajmidan
// mutlaqo mustaqil.
//
// Cascade delete:
// DELETE anime → barcha epizod videolari + season rasmlari B2dan → epizod_db → season_db → anime_db
// DELETE season → barcha epizod videolari B2dan → epizod_db → season rasmi B2dan → season_db
// DELETE epizod → barcha video B2dan → epizod_db

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use worker::*;

// Emoji, GIF va stiker to'plamlari (`packs.rs` boshidagi izohga qarang).
mod packs;
mod emojifont;
mod videoassets;
mod channels;
mod postbot;
mod frames;
mod partdel;
mod tgdl;
mod bridge;
mod pubbot;
mod purge;
mod trbot;
mod cmpbot;
mod dubbot;
mod drivebot;
mod announce;
mod richtest;
mod dbview;
mod sessionbot;
mod encupload;
mod admins;
mod r2;
mod vcache;
mod vd;
mod prefetch;
mod appapk;
// anibla.uz dan qidirib yuklash (kodlash botining uchinchi bo'limi).
mod anibla;
// AniPeak ilovasi API'sidan (rust.ohya.men) qidirib yuklash — SUB/DUB va sifat bilan.
mod anipeak;
// Uchala bo'lim uchun bitta jonli "Holat" xabari.
mod livewatch;
// Telegram Mini App (`web/`, arumediatv.pages.dev) uchun kirish.
mod tma;
// Qismlarning fMP4 nusxasi (Mini App pleyeri uchun) va uning navbati.

// ── CORS + JSON yordamchi ──────────────────────────────────────

fn set_cors(resp: &mut Response) {
    let h = resp.headers_mut();
    let _ = h.set("Access-Control-Allow-Origin", "*");
    let _ = h.set("Access-Control-Allow-Methods", "GET, POST, PUT, DELETE, OPTIONS");
    let _ = h.set("Access-Control-Allow-Headers", "Content-Type, Authorization, Range, X-Tma");
    let _ = h.set("Access-Control-Expose-Headers", "Content-Range, Content-Length, Accept-Ranges");
}

fn json_resp(data: &Value, status: u16) -> Result<Response> {
    let mut resp = Response::from_json(data)?.with_status(status);
    set_cors(&mut resp);
    Ok(resp)
}

fn ok(v: Value) -> Result<Response> { json_resp(&v, 200) }
fn created(v: Value) -> Result<Response> { json_resp(&v, 201) }
fn err404(msg: &str) -> Result<Response> { json_resp(&json!({"error": msg}), 404) }
fn err500(msg: &str) -> Result<Response> { json_resp(&json!({"error": msg}), 500) }

// ── Fayl nomi → to'liq URL (domendan mustaqil) ──────────────────
// Turso'da bare fayl nomi saqlanadi; har bir javobda joriy so'rov
// domeni asosida to'liq URL shu yerda quriladi. Agar qiymat
// allaqachon to'liq URL bo'lsa (eski yozuvlar), o'zgartirilmaydi.
fn resolve_url(origin: &str, value: &str) -> String {
    if value.is_empty() { return String::new(); }
    if value.starts_with("http://") || value.starts_with("https://") {
        value.to_string()
    } else {
        format!("{origin}/api/image/{value}")
    }
}

/// Berilgan JSON obyektdagi ko'rsatilgan kalitlarni (masalan "photo_url",
/// "url_720p") bare fayl nomidan to'liq URL'ga o'giradi.
fn resolve_fields(origin: &str, mut obj: Value, keys: &[&str]) -> Value {
    if let Some(map) = obj.as_object_mut() {
        for k in keys {
            if let Some(v) = map.get(*k).and_then(|v| v.as_str()) {
                let resolved = resolve_url(origin, v);
                map.insert(k.to_string(), json!(resolved));
            }
        }
    }
    obj
}

fn resolve_list(origin: &str, list: Vec<Value>, keys: &[&str]) -> Vec<Value> {
    list.into_iter().map(|o| resolve_fields(origin, o, keys)).collect()
}

/// To'liq manzildan YALANG fayl nomini ajratadi (`resolve_url` ning
/// teskarisi).
///
/// NEGA KERAK: bazada manzil emas, faqat fayl nomi saqlanadi.
/// Ayniqsa `watch_history_db` uchun muhim — u eng tez o'sadigan
/// jadval va har qatorda to'liq manzil ~90 belgi, yalang nom esa
/// ~35 belgi joy egallaydi. Domen o'zgarsa ham eski yozuvlar
/// ishlayveradi, chunki manzil har safar qaytadan yig'iladi.
fn bare_name(value: &str) -> String {
    let v = value.trim();
    if v.is_empty() { return String::new(); }
    // So'rov qismi (`?...`) va yo'lning oxirgi bo'lagi.
    let no_query = v.split('?').next().unwrap_or(v);
    match no_query.rsplit('/').next() {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => no_query.to_string(),
    }
}

const ANIME_URL_KEYS: &[&str] = &["photo_url"];
const SEASON_URL_KEYS: &[&str] = &["photo_url", "tr_photo"];
const TRANSLATOR_URL_KEYS: &[&str] = &["photo_url"];
const EPIZOD_URL_KEYS: &[&str] = &["url_360p", "url_480p", "url_720p", "url_1080p"];

// ── Turso ─────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Debug, Clone)]
struct TursoArg {
    #[serde(rename = "type")]
    type_: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
}

impl TursoArg {
    fn text(v: &str) -> Self { Self { type_: "text".into(), value: Some(v.into()) } }
    fn int(v: i64) -> Self { Self { type_: "integer".into(), value: Some(v.to_string()) } }
}

fn row_to_obj(cols: &[Value], row: &[Value]) -> Value {
    let mut map = serde_json::Map::new();
    for (i, col) in cols.iter().enumerate() {
        let name = col["name"].as_str().unwrap_or("").to_string();
        let cell = &row[i];
        let t = cell["type"].as_str().unwrap_or("null");
        let val = if t == "null" {
            Value::Null
        } else if t == "float" {
            // Hrana kasr sonni JSON RAQAM sifatida beradi (butun sonlar esa matn): avval `as_str()` o'qilsa AVG kabi kasr natijalar 0 bo'lib qolardi.
            cell["value"].as_f64()
                .or_else(|| cell["value"].as_str().and_then(|s| s.parse::<f64>().ok()))
                .map(|f| json!(f))
                .unwrap_or(Value::Null)
        } else if t == "integer" {
            cell["value"].as_i64()
                .or_else(|| cell["value"].as_str().and_then(|s| s.parse::<i64>().ok()))
                .map(|n| json!(n))
                .unwrap_or(Value::Null)
        } else {
            json!(cell["value"].as_str().unwrap_or(""))
        };
        map.insert(name, val);
    }
    Value::Object(map)
}


// ══════════════════════════════════════════════════════════════
//  TURSO SO'ROVLARINI O'LCHASH VA CHAT BELGISI
// ══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "worker va Turso so'rovlarini kamaytirish";
// "worker orqali kuzatilgan so'rovlarni Actions orqali aniqlab ol".
//
// ── O'LCHASH ──────────────────────────────────────────────────
//
// Har bir Turso buyrug'idan keyin bitta qisqa jurnal qatori
// yoziladi: `aru_tq r=<o'qilgan qator> w=<yozilgan qator> <SQL boshi>`.
// Jurnal hech qayerda saqlanmaydi va pul turmaydi — uni faqat
// `wrangler tail` ko'radi. `.github/workflows/worker-stats.yml` bir
// necha daqiqa tinglab, qaysi yo'l (`/api/...`) va qaysi SQL eng ko'p
// qator o'qiyotganini jadval qilib chiqaradi. Jurnal qatori aynan o'sha
// so'rovning hodisasiga tushadi, ya'ni yo'lga to'g'ri bog'lanadi.
//
// ── CHAT BELGISI ──────────────────────────────────────────────
//
// Support chat ochiq turganda uzoq kutish (`chat_wait`) ilgari har 5
// soniyada Turso'dan o'qirdi, o'qilmaganlar nuqtasi (`chat_unread`)
// esa har 45 soniyada. Endi suhbat jadvallariga (`chat_messages`,
// `chat_threads`) har qanday yozuv shu yerda avtomatik seziladi va
// Cloudflare keshiga (bepul) "o'zgarish vaqti" belgisi qo'yiladi.
// Kutish Turso o'rniga shu belgini tekshiradi; Turso faqat belgi
// o'zgarganda (yoki zaxira uchun vaqti-vaqti bilan) o'qiladi.
//
// Kesh har ma'lumot markazida alohida — boshqa markazdagi yozuv bu
// yerda ko'rinmasligi mumkin. Shu sabab belgi o'zgarmasa ham Turso
// baribir `CHAT_FALLBACK_MS` da bir marta tekshiriladi. Belgi
// yo'qolsa (kesh tozalandi) — "hozir o'zgardi" deb hisoblanadi, ya'ni
// eng yomon holatda eski xatti-harakat (xabar yo'qolmaydi).

// ── O'ZGARISH BELGILARI: DURABLE OBJECT (`MarkHub`) + KESH ZAXIRASI ──
//
// TALAB (foydalanuvchi): "kesh faqat o'zgarish bor-yo'qligini aytsin —
// bor bo'lsagina worker Turso'ga so'rov yuborsin"; "har 10 daqiqada
// Turso'ga so'rov yubormasdan"; "DO javob bermasagina 10 daqiqalik
// tekshiruvga o'tilsin" (oylik DO chegarasi keyin olib tashlandi).
//
// Turso'ga har bir YOZUV (`turso_after`) o'zgargan jadvallarning
// belgisini (`t:<jadval>` -> vaqt, ms) yangilaydi:
//   1. `MarkHub` — butun dunyo uchun BITTA Durable Object. Hamma data
//      markazlar bir joyga qaraydi, ya'ni belgi darhol hamma joyda
//      to'g'ri — zaxira tekshiruv KERAK EMAS.
//   2. Cloudflare keshi (har data markazda alohida) + izolyat xotirasi —
//      DO javob bermasa (chegara, xato) ishlatiladi; shu holatdagina
//      10 daqiqalik zaxira Turso tekshiruvi ishlaydi.
//
// O'qishda (`marks_get`) avval DO, bo'lmasa kesh. Belgi bilan ilova
// oxirgi ko'rgan versiyasini solishtiradi (ETag / `mk`): o'zgarish yo'q
// bo'lsa Turso'ga borilmaydi.
//
// DO CHEGARASI YO'Q (foydalanuvchi talabi: "1 mln limitni olib tashla").
// Faqat DO javob bermasa (xato, Cloudflare chegarasi) — 5 daqiqa DO'siz,
// shu paytda kesh belgisi + 10 daqiqalik zaxira Turso tekshiruvi.

/// Belgilar keshi (zaxira): `<MARK_CACHE_BASE><kalit>`.
const MARK_CACHE_BASE: &str = "https://arumediatv-mark.internal/";
/// Belgi o'zgarmasa ham Turso shuncha vaqtda bir marta tekshiriladi —
/// FAQAT DO ishlamayotganda (kesh har data markazda alohida).
const CHAT_FALLBACK_MS: i64 = 10 * 60 * 1000;
/// Nuqta (`chat_unread`) uchun zaxira tekshiruv oralig'i (DO'siz).
const UNREAD_FALLBACK_MS: i64 = 10 * 60 * 1000;
/// Izohlar ro'yxati uchun zaxira tekshiruv oralig'i (DO'siz).
const COMMENTS_FALLBACK_MS: i64 = 10 * 60 * 1000;

const CHAT_TABLES: &[&str] = &["chat_messages", "chat_threads"];
const COMMENT_TABLES: &[&str] = &["comments_db", "comment_likes"];

thread_local! {
    /// Shu izolyatda oxirgi o'zgarish vaqtlari (kalit -> ms).
    static MARK_LOCAL: std::cell::RefCell<std::collections::HashMap<String, i64>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    /// Shu vaqtgacha (ms) DO'ga murojaat qilinmaydi.
    static MARK_DO_OFF: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    /// DO'ga yetib bormagan belgilar (kalit -> vaqt): DO qaytgach birinchi
    /// murojaat bilan yuboriladi — aks holda DO'dagi belgi eskirib, ilova
    /// "o'zgarish yo'q" deb eski ma'lumotni ko'rib qolardi.
    static MARK_PENDING: std::cell::RefCell<std::collections::HashMap<String, i64>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn sql_head(sql: &str) -> String {
    let flat: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(90).collect()
}

/// Yozuv buyrug'i qaysi jadvalga tegadi (`INSERT [OR ..] INTO t`,
/// `REPLACE INTO t`, `UPDATE t`, `DELETE FROM t`). O'qish bo'lsa `None`.
fn sql_write_table(sql: &str) -> Option<String> {
    let words: Vec<String> = sql
        .split(|c: char| c.is_whitespace() || c == '(')
        .filter(|w| !w.is_empty())
        .take(8)
        .map(|w| w.to_ascii_lowercase())
        .collect();
    let first = words.first()?.as_str();
    let after = |kw: &str| -> Option<String> {
        let i = words.iter().position(|w| w == kw)?;
        words.get(i + 1).map(|t| t.trim_matches(|c| c == '"' || c == '`').to_string())
    };
    match first {
        "insert" | "replace" => after("into"),
        "update" => {
            // UPDATE OR IGNORE t ...
            if words.get(1).map(|w| w == "or").unwrap_or(false) {
                words.get(3).cloned()
            } else {
                words.get(1).cloned()
            }
        }
        "delete" => after("from"),
        _ => None,
    }
}

fn mark_key(table: &str) -> String {
    format!("t:{table}")
}

fn mark_do_enabled() -> bool {
    MARK_DO_OFF.with(|c| c.get()) <= now_ms()
}

fn mark_do_disable(until: i64) {
    MARK_DO_OFF.with(|c| c.set(until));
}

// ── O'ZGARISH BELGILARI MARKAZI: Ample (`jobrunner` ichidagi `hub`) — ASOSIY; Durable Object — ZAXIRA ──
//
// TALAB (foydalanuvchi): Durable Object'da limit bor, Ample'da yo'q. Belgilar (`bump`/`get`) va jonli yangilanish (`live_wait`, long-poll) avval Ample'dan
// (`JOBS_URL`) olinadi; u javob bermasa 30 soniyaga zaxira — eski DO yo'li (so'ng kesh). Ample qaytgach unga yetib bormagan belgilar yuboriladi,
// DO'ga esa zaxira davrida ko'rilgan kalitlar BIR MARTA "hozir" deb qo'yiladi (eski qiymatlar ilovani aldab qo'ymasin).
thread_local! {
    static HUB_OFF: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    static HUB_PENDING: std::cell::RefCell<std::collections::HashMap<String, i64>> = std::cell::RefCell::new(std::collections::HashMap::new());
    static DO_SEEDED: std::cell::RefCell<std::collections::HashSet<String>> = std::cell::RefCell::new(std::collections::HashSet::new());
}

/// UZ: Ample ish yurituvchisi manzili. Baza Supabase'da bo'lsa Ample (o'lik server) ISHLATILMAYDI — aks holda belgilar markazi javob bermay,
/// "o'chirilgan fayl" belgilari noto'g'ri qo'yilib, hamma fayl "topilmadi" bo'lib qolardi. EN: ignored when the DB is Supabase.
fn jobs_url_raw(_env: &Env) -> String {
    String::new()
}

fn hub_url(env: &Env) -> Option<String> {
    let u = jobs_url_raw(env);
    let u = u.trim().trim_end_matches('/');
    if u.is_empty() { None } else { Some(u.to_string()) }
}

/// Markaz kaliti: ENCODE_TOKEN dan hosil qilinadi (`/setkey` BIR MARTA o'rnatadi).
fn hub_key(env: &Env) -> String {
    use sha2::Digest;
    let t = tg_secret(env, "ENCODE_TOKEN");
    let mut h = sha2::Sha256::new();
    h.update(b"markhub|");
    h.update(t.as_bytes());
    hex_of(&h.finalize())
}

async fn hub_fetch(url: &str, key: &str, body: &str, timeout_ms: u64) -> Option<Response> {
    use futures_util::future::{select, Either};
    let mut h = Headers::new();
    h.set("Content-Type", "application/json").ok()?;
    h.set("x-hub-key", key).ok()?;
    let rq = Request::new_with_init(url, RequestInit::new().with_method(Method::Post).with_headers(h).with_body(Some(body.to_string().into()))).ok()?;
    let fetch = Fetch::Request(rq);
    let f = Box::pin(fetch.send());
    let t = Box::pin(Delay::from(core::time::Duration::from_millis(timeout_ms)));
    match select(f, t).await {
        Either::Left((Ok(r), _)) => Some(r),
        _ => None,
    }
}

/// Markazga POST; kalit hali o'rnatilmagan bo'lsa (401) `/setkey` bilan o'rnatib bir marta qayta uriniladi.
async fn hub_post(env: &Env, path: &str, body: &Value, timeout_ms: u64) -> Option<Value> {
    let base = hub_url(env)?;
    let key = hub_key(env);
    let body = body.to_string();
    let mut resp = hub_fetch(&format!("{base}{path}"), &key, &body, timeout_ms).await?;
    if resp.status_code() == 401 {
        let _ = hub_fetch(&format!("{base}/setkey"), &key, &json!({"key": key}).to_string(), 3000).await;
        resp = hub_fetch(&format!("{base}{path}"), &key, &body, timeout_ms).await?;
    }
    if resp.status_code() != 200 {
        return None;
    }
    resp.json::<Value>().await.ok()
}

/// Belgilar markaziga BITTA murojaat (`bump` + `get`); javob bermasa `None` (30 soniya zaxira tizimida).
async fn mark_hub_call(env: &Env, bump: &[String], at: i64, get: &[String]) -> Option<std::collections::HashMap<String, i64>> {
    hub_url(env)?;
    let remember = |keys: &[String], t: i64| {
        HUB_PENDING.with(|p| {
            let mut p = p.borrow_mut();
            for k in keys {
                let e = p.entry(k.clone()).or_insert(0);
                if t > *e { *e = t; }
            }
        });
    };
    if HUB_OFF.with(|c| c.get()) > now_ms() {
        remember(bump, at);
        return None;
    }
    let pending: Vec<(String, i64)> = HUB_PENDING.with(|p| p.borrow_mut().drain().collect());
    let mut bump_all: Vec<String> = bump.to_vec();
    let mut at_all = at;
    for (k, t) in &pending {
        if !bump_all.contains(k) { bump_all.push(k.clone()); }
        at_all = at_all.max(*t);
    }
    let v = hub_post(env, "/marks", &json!({"bump": bump_all, "at": at_all.max(1), "get": get}), 4000).await;
    let Some(v) = v else {
        for (k, t) in &pending { remember(std::slice::from_ref(k), *t); }
        remember(bump, at);
        HUB_OFF.with(|c| c.set(now_ms() + 30_000));
        return None;
    };
    Some(v["v"].as_object().map(|m| m.iter().filter_map(|(k, x)| Some((k.clone(), x.as_i64()?))).collect()).unwrap_or_default())
}

/// Uzoq kutish (long-poll): `keys` ichidagi eng katta belgi `since` dan farq qilguncha (<= `timeout_ms`). `None` — markaz javob bermadi.
async fn hub_wait(env: &Env, keys: &[String], since: i64, timeout_ms: u64) -> Option<(i64, bool)> {
    hub_url(env)?;
    if HUB_OFF.with(|c| c.get()) > now_ms() {
        return None;
    }
    let v = hub_post(env, "/wait", &json!({"keys": keys, "since": since, "timeout_ms": timeout_ms}), timeout_ms + 5000).await;
    let Some(v) = v else {
        HUB_OFF.with(|c| c.set(now_ms() + 30_000));
        return None;
    };
    Some((v["max"].as_i64()?, v["changed"].as_bool().unwrap_or(false)))
}

/// `MarkHub` ga BITTA murojaat: `bump` kalitlarini `at` vaqtiga
/// yangilaydi va `get` kalitlarining qiymatlarini qaytaradi.
async fn mark_do_call(env: &Env, bump: &[String], at: i64, get: &[String])
    -> Option<std::collections::HashMap<String, i64>> {
    // ASOSIY: Ample belgilar markazi (Durable Object limiti yo'q).
    if let Some(v) = mark_hub_call(env, bump, at, get).await {
        return Some(v);
    }
    let remember = || {
        MARK_PENDING.with(|p| {
            let mut p = p.borrow_mut();
            for k in bump {
                let e = p.entry(k.clone()).or_insert(0);
                if at > *e {
                    *e = at;
                }
            }
        });
    };
    if !mark_do_enabled() {
        remember();
        return None;
    }
    let Some(stub) = env.durable_object("MARK_HUB").ok().and_then(|ns| ns.get_by_name("marks").ok()) else {
        remember();
        return None;
    };
    // Avval yetib bormagan belgilar ham shu murojaat bilan ketadi.
    let pending: Vec<(String, i64)> = MARK_PENDING.with(|p| p.borrow_mut().drain().collect());
    let mut bump_all: Vec<String> = bump.to_vec();
    let mut at_all = at;
    for (k, t) in &pending {
        if !bump_all.contains(k) {
            bump_all.push(k.clone());
        }
        at_all = at_all.max(*t);
    }
    let restore = || {
        MARK_PENDING.with(|p| {
            let mut p = p.borrow_mut();
            for (k, t) in &pending {
                let e = p.entry(k.clone()).or_insert(0);
                if *t > *e {
                    *e = *t;
                }
            }
        });
        remember();
    };
    // Zaxira DO uzoq vaqt ishlatilmagan bo'lishi mumkin (belgilar Ample'da yangilanardi): so'ralgan kalitlar bir marta "hozir" qilib qo'yiladi.
    if hub_url(env).is_some() {
        for k in get {
            if DO_SEEDED.with(|s| s.borrow_mut().insert(k.clone())) {
                if !bump_all.contains(k) { bump_all.push(k.clone()); }
                at_all = at_all.max(now_ms());
            }
        }
    }
    let body = json!({"bump": bump_all, "at": at_all.max(1), "get": get}).to_string();
    let mut init = RequestInit::new();
    init.with_method(Method::Post).with_body(Some(body.into()));
    let req = Request::new_with_init("https://mark-hub.internal/", &init).ok()?;
    let ok = match stub.fetch_with_request(req).await {
        Ok(r) if r.status_code() == 200 => Some(r),
        _ => None,
    };
    let Some(mut resp) = ok else {
        // DO javob bermadi — 5 daqiqa zaxira tizimida (kesh + 10 daqiqa).
        restore();
        mark_do_disable(now_ms() + 5 * 60 * 1000);
        return None;
    };
    let v: Value = resp.json().await.ok()?;
    Some(
        v["v"].as_object()
            .map(|m| m.iter().filter_map(|(k, x)| Some((k.clone(), x.as_i64()?))).collect())
            .unwrap_or_default(),
    )
}

async fn mark_cache_put(key: &str, at: i64) {
    MARK_LOCAL.with(|m| {
        let mut m = m.borrow_mut();
        let e = m.entry(key.to_string()).or_insert(0);
        if at > *e {
            *e = at;
        }
    });
    let Ok(mut resp) = Response::ok(at.to_string()) else { return };
    let _ = resp.headers_mut().set("Cache-Control", "public, max-age=86400");
    if let Ok(req) = Request::new(&format!("{MARK_CACHE_BASE}{key}"), Method::Get) {
        let _ = Cache::default().put(&req, resp).await;
    }
}

/// Faqat shu data markaz (kesh) + izolyat: belgi yo'q bo'lsa "hozir"
/// qo'yiladi (ehtiyot: o'zgarish bo'lgan deb hisoblanadi).
async fn mark_cache_get(key: &str) -> i64 {
    let local = MARK_LOCAL.with(|m| m.borrow().get(key).copied().unwrap_or(0));
    let cached = async {
        let req = Request::new(&format!("{MARK_CACHE_BASE}{key}"), Method::Get).ok()?;
        let mut hit = Cache::default().get(&req, false).await.ok()??;
        hit.text().await.ok()?.trim().parse::<i64>().ok()
    }
    .await;
    match cached {
        Some(v) => v.max(local),
        None => {
            let now = now_ms();
            mark_cache_put(key, now).await;
            now.max(local)
        }
    }
}

/// Jadvallar o'zgardi: DO (bitta murojaat) + kesh zaxirasi.
async fn marks_bump(env: &Env, tables: &[String]) {
    if tables.is_empty() {
        return;
    }
    let at = now_ms();
    let keys: Vec<String> = tables.iter().map(|t| mark_key(t)).collect();
    let _ = mark_do_call(env, &keys, at, &[]).await;
    for k in &keys {
        mark_cache_put(k, at).await;
    }
}

/// Jadvallar belgisi (eng so'nggi o'zgarish vaqti) va u ISHONCHLImi
/// (`true` — DO dan, hamma data markaz uchun bir xil; `false` — faqat shu
/// data markaz keshi, zaxira tekshiruv kerak).
async fn marks_get(env: &Env, tables: &[&str]) -> (i64, bool) {
    let (each, reliable) = marks_each(env, tables).await;
    (each.into_iter().max().unwrap_or(0), reliable)
}

/// Har bir jadval belgisi alohida — BITTA DO murojaati bilan.
async fn marks_each(env: &Env, tables: &[&str]) -> (Vec<i64>, bool) {
    let keys: Vec<String> = tables.iter().map(|t| mark_key(t)).collect();
    if let Some(v) = mark_do_call(env, &[], 0, &keys).await {
        // Kesh/xotira ham hisobga olinadi (shu izolyatdagi yangi yozuv).
        let out = keys.iter().map(|k| {
            let local = MARK_LOCAL.with(|m| m.borrow().get(k).copied().unwrap_or(0));
            v.get(k).copied().unwrap_or(0).max(local)
        }).collect();
        return (out, true);
    }
    let mut out = Vec::with_capacity(keys.len());
    for k in &keys {
        out.push(mark_cache_get(k).await);
    }
    (out, false)
}

/// Faqat kesh (bepul) — uzoq kutish ichidagi tez-tez tekshiruv uchun.
async fn marks_local(tables: &[&str]) -> i64 {
    let mut max = 0;
    for t in tables {
        max = max.max(mark_cache_get(&mark_key(t)).await);
    }
    max
}

/// Tejash hisobi: Turso'ga BORILMAGAN har bir holat jurnalga yoziladi —
/// `aru_sv <tur> <tejalgan buyruqlar>`. `worker-stats` hisoboti ularni
/// jamlab "qancha tejaldi" jadvalini chiqaradi (`tool/stats`).
fn saved(kind: &str, n: i64) {
    if n > 0 {
        console_log!("aru_sv {} {}", kind, n);
    }
}

/// Har bir buyruq natijasini jurnalga yozadi; yozuv bo'lgan jadvallar
/// belgisini yangilaydi (`marks_bump`).
async fn turso_after(env: &Env, sqls: &[&str], results: &[Value]) {
    let mut tables: Vec<String> = Vec::new();
    for (i, sql) in sqls.iter().enumerate() {
        let r = results.get(i);
        let read = r.and_then(|v| v["rows_read"].as_i64()).unwrap_or(-1);
        let wrote = r.and_then(|v| v["rows_written"].as_i64()).unwrap_or(-1);
        console_log!("aru_tq r={} w={} {}", read, wrote, sql_head(sql));
        // Haqiqatan qator o'zgarmagan bo'lsa (`w=0`) belgi tegilmaydi.
        if wrote == 0 {
            continue;
        }
        if let Some(t) = sql_write_table(sql) {
            // Qator O'CHIRILSA alohida belgi ham (`del_<jadval>`): "faqat
            // o'zgargan qatorlar" (delta) o'chirilganini sezolmaydi —
            // shunda ilova ro'yxatni to'liq qayta oladi.
            if sql.trim_start().get(..6).map(|w| w.eq_ignore_ascii_case("delete")).unwrap_or(false) {
                let d = format!("del_{t}");
                if !tables.contains(&d) {
                    tables.push(d);
                }
            }
            if !tables.contains(&t) {
                tables.push(t);
            }
        }
    }
    marks_bump(env, &tables).await;
}

/// Durable Object: o'zgarish belgilari (butun dunyo uchun bitta).
#[durable_object(fetch)]
pub struct MarkHub {
    state: State,
    marks: std::cell::RefCell<Option<std::collections::HashMap<String, i64>>>,
}

impl DurableObject for MarkHub {
    fn new(state: State, _env: Env) -> Self {
        Self { state, marks: std::cell::RefCell::new(None) }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let storage = self.state.storage();
        // ── BELGILAR ──
        if self.marks.borrow().is_none() {
            let saved: Option<std::collections::HashMap<String, i64>> =
                storage.get("m").await.ok().flatten();
            *self.marks.borrow_mut() = Some(saved.unwrap_or_default());
        }
        let body: Value = req.json().await.unwrap_or(json!({}));
        let at = body["at"].as_i64().unwrap_or(0);
        let mut changed = false;
        if let Some(list) = body["bump"].as_array() {
            let mut m = self.marks.borrow_mut();
            let m = m.get_or_insert_with(Default::default);
            for k in list.iter().filter_map(|k| k.as_str()) {
                let e = m.entry(k.to_string()).or_insert(0);
                // Monoton: soat orqaga ketsa ham belgi kamaymaydi.
                let next = at.max(*e + 1);
                if next != *e {
                    *e = next;
                    changed = true;
                }
            }
        }
        if changed {
            let snapshot = self.marks.borrow().clone().unwrap_or_default();
            let _ = storage.put("m", snapshot).await;
        }
        let mut out = serde_json::Map::new();
        if let Some(list) = body["get"].as_array() {
            let m = self.marks.borrow();
            for k in list.iter().filter_map(|k| k.as_str()) {
                let v = m.as_ref().and_then(|m| m.get(k).copied()).unwrap_or(0);
                out.insert(k.to_string(), json!(v));
            }
        }
        Response::from_json(&json!({"v": out}))
    }
}

/// `epizod_db` ustunlari (tartib bilan) — yaratish va qayta qurish (`mig_epizod_cols_v3`) uchun bitta manba.
macro_rules! epizod_cols {
    () => {
        "anime_id INTEGER, season_id INTEGER, epizod_id INTEGER,
            epizod_number INTEGER, epizod_name TEXT,
            url_360p TEXT, size_360p INTEGER DEFAULT 0, key_360p TEXT DEFAULT '',
            q360_vd_chunks INTEGER DEFAULT 0, q360_vd_ids TEXT DEFAULT '', q360_vd_msgs TEXT DEFAULT '',
            url_480p TEXT, size_480p INTEGER DEFAULT 0, key_480p TEXT DEFAULT '',
            q480_vd_chunks INTEGER DEFAULT 0, q480_vd_ids TEXT DEFAULT '', q480_vd_msgs TEXT DEFAULT '',
            url_720p TEXT, size_720p INTEGER DEFAULT 0, key_720p TEXT DEFAULT '',
            q720_vd_chunks INTEGER DEFAULT 0, q720_vd_ids TEXT DEFAULT '', q720_vd_msgs TEXT DEFAULT '',
            url_1080p TEXT, size_1080p INTEGER DEFAULT 0, key_1080p TEXT DEFAULT '',
            q1080_vd_chunks INTEGER DEFAULT 0, q1080_vd_ids TEXT DEFAULT '', q1080_vd_msgs TEXT DEFAULT '',
            intro_1 TEXT, intro_2 TEXT, intro_3 TEXT, intro_4 TEXT,
            intro_5 TEXT, intro_6 TEXT, intro_7 TEXT, intro_8 TEXT,
            intro_9 TEXT, intro_10 TEXT,
            origin_video TEXT DEFAULT '', origin_key TEXT DEFAULT '',
            origin_size INTEGER DEFAULT 0, origin_height INTEGER DEFAULT 0,
            views_total INTEGER DEFAULT 0,
            watch_ms_total INTEGER DEFAULT 0,
            created_at INTEGER,
            -- Birinchi sifat joylangan vaqt (qism ilovada ko'rinadigan payt).
            -- `created_at` — qator yaratilgan (asl video joylangan) vaqt.
            ready_at INTEGER DEFAULT 0,
            -- Kanal posti uchun 1080p kadrlar kollaji: saqlash kanalidagi rasmning Telegram `file_id` si va xabar raqami.
            collage_file_id TEXT DEFAULT '', collage_msg INTEGER DEFAULT 0, collage_key TEXT DEFAULT '',
            PRIMARY KEY (anime_id, season_id, epizod_id)"
    };
}

/// `epizod_db` ustunlari nomlari (tartib bilan): eski jadvaldan yangisiga ko'chirishda faqat shular olinadi.
const EPIZOD_COL_NAMES: &[&str] = &[
    "anime_id", "season_id", "epizod_id", "epizod_number", "epizod_name",
    "url_360p", "size_360p", "key_360p", "q360_vd_chunks", "q360_vd_ids", "q360_vd_msgs",
    "url_480p", "size_480p", "key_480p", "q480_vd_chunks", "q480_vd_ids", "q480_vd_msgs",
    "url_720p", "size_720p", "key_720p", "q720_vd_chunks", "q720_vd_ids", "q720_vd_msgs",
    "url_1080p", "size_1080p", "key_1080p", "q1080_vd_chunks", "q1080_vd_ids", "q1080_vd_msgs",
    "intro_1", "intro_2", "intro_3", "intro_4", "intro_5", "intro_6", "intro_7", "intro_8", "intro_9", "intro_10",
    "origin_video", "origin_key", "origin_size", "origin_height",
    "views_total", "watch_ms_total", "created_at", "ready_at", "collage_file_id", "collage_msg", "collage_key",
];

/// UZ: qaysi bazaga boriladi. Faqat "Post kodlash" va "Anibla yuklash" navbatlari (`post_jobs`, `anibla_jobs`) Turso'da qoladi; qolgan hamma narsa
/// Ample'da (`AMPLE_URL`/`AMPLE_TOKEN` berilgan bo'lsa). Berilmagan bo'lsa hammasi avvalgidek Turso'da.
/// EN: picks the database. Only the post-encode and anibla job queues stay on Turso; everything else goes to Ample when AMPLE_URL/AMPLE_TOKEN are set (else all Turso).
/// RU: vybor bazy: ocheredi post/anibla ostayutsya na Turso, ostalnoe — na Ample (esli zadany AMPLE_*).
fn db_endpoint(env: &Env, sqls: &[&str]) -> Result<(String, String)> {
    // UZ: Supabase berilgan bo'lsa HAMMA so'rov shu yerga ketadi (`pipeline_post` o'zi RPC chaqiradi). EN: Supabase wins when configured.
    // UZ: Ample asosiy baza bo'lsa (AMPLE_URL + AMPLE_TOKEN) hamma so'rov shu yerga ketadi (Turso-uslubidagi `/v2/pipeline`). EN: Ample wins when configured.
    if let Some(a) = ample_cfg(env) { return Ok(a); }
    if supabase_cfg(env).is_some() || neon_cfg(env).is_some() { return Ok((String::new(), String::new())); }
    let turso_only = sqls.iter().any(|s| { let l = s.to_ascii_lowercase(); l.contains("post_jobs") || l.contains("anibla_jobs") });
    // UZ: Ample berilgan bo'lsa yuqorida allaqachon qaytadi — bu yerga faqat
    // `AMPLE_*` yo'q bo'lsa kelinadi (o'shanda zaxira: Turso). EN: reachable only without Ample.
    let _ = turso_only;
    Ok((env.secret("TURSO_URL")?.to_string(), env.secret("TURSO_TOKEN")?.to_string()))
}

thread_local! {
    /// UZ: Ample yangi (Brotli so'rovni ochadigan) versiyada ekani — javobda `x-req-br` sarlavhasi ko'ringandan keyin `true`. Eski server siqilgan tanani JSON deb o'qib, yozuvni jimgina tashlab yuborardi,
    ///     shuning uchun avval ruxsat bilinadi, keyin siqiladi. EN: set once an Ample response carries `x-req-br` (old servers would misread compressed bodies). RU: flag stavitsya posle zagolovka `x-req-br`.
    static AMPLE_BR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// UZ: Brotli 6 (Ample serverida o'lchandi: gzip 9 dan ~16% kichik va biroz tezroq). EN: Brotli level 6. RU: Brotli uroven 6.
fn brotli6(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut out = Vec::with_capacity(data.len() / 4 + 32);
    {
        let mut w = brotli::CompressorWriter::new(&mut out, 4096, 6, 22);
        let _ = w.write_all(data);
        let _ = w.flush();
    }
    out
}

/// UZ: bazaga `/v2/pipeline` so'rovi. Ample'ga (1 KB dan katta tana) Brotli 6 bilan siqib yuboriladi; Turso'ga hech qachon siqilmaydi.
///     Server `415` desa (siqilgan tanani ochmadi) — belgi o'chadi va shu so'rov siqilmasdan qayta yuboriladi (415 da yozuv bajarilmagan bo'ladi).
/// EN: POSTs a pipeline request; bodies over 1 KB go to Ample Brotli-6 compressed (never to Turso); on 415 the flag is cleared and the request is resent plain.
/// RU: POST pipeline; k Ample >1 KB otpravlyaetsya Brotli-6; pri 415 povtor bez szhatiya.
/// UZ: Supabase (Postgres) sozlamasi: `SUPABASE_URL`, `SUPABASE_ANON` (ochiq apikey), `SUPABASE_DBK` (SQL funksiya kaliti). Uchalasi bo'lsa — baza Supabase'da.
/// EN: Supabase config; when all three secrets exist the database is Supabase (SQL gateway `public.aru_pipeline`).
fn supabase_cfg(env: &Env) -> Option<(String, String, String)> {
    let g = |k: &str| env.secret(k).map(|v| v.to_string().trim().to_string()).unwrap_or_default();
    let (u, a, k) = (g("SUPABASE_URL"), g("SUPABASE_ANON"), g("SUPABASE_DBK"));
    if u.is_empty() || a.is_empty() || k.is_empty() { None } else { Some((u.trim_end_matches('/').to_string(), a, k)) }
}

/// UZ: Neon (Postgres) sozlamasi: `NEON_URL` (ulanish qatori `postgresql://...`) berilsa baza Neon'da. Gateway kaliti — `SUPABASE_DBK` (aynan shu `aru_pipeline` funksiyasi).
///     NEON_URL bo'lmasa — avvalgidek Supabase. Qaytarish: GitHub Secret `NEON_URL` ni o'chirib, worker'dagi sirni `wrangler secret delete NEON_URL` bilan o'chiring.
/// EN: Neon config — when `NEON_URL` is set, the same `public.aru_pipeline` gateway is called over Neon's SQL-over-HTTP endpoint (`https://<host>/sql`), key = `SUPABASE_DBK`.
/// RU: konfiguratsiya Neon: pri zadannom `NEON_URL` shlyuz `aru_pipeline` vyzyvaetsya cherez HTTP-endpoint Neon `/sql`.
/// UZ: Ample (libSQL) asosiy baza sozlamasi: `AMPLE_URL` (https://...) va `AMPLE_TOKEN`. Ikkalasi bo'lsa — baza Ample'da (Supabase/Neon ishlatilmaydi, ular faqat zaxira).
///     Qaytarish: `ci/AMPLE_DB` faylini `0` qiling — deploy `AMPLE_URL` sirini o'chiradi va worker Supabase'ga qaytadi.
/// EN: Ample (libSQL) primary database config; when both secrets exist every query goes to Ample.
fn ample_cfg(env: &Env) -> Option<(String, String)> {
    let g = |k: &str| env.secret(k).map(|v| v.to_string().trim().to_string()).unwrap_or_default();
    let (u, t) = (g("AMPLE_URL"), g("AMPLE_TOKEN"));
    if !u.starts_with("https://") || t.is_empty() { return None; }
    Some((u.trim_end_matches('/').to_string(), t))
}

fn neon_cfg(env: &Env) -> Option<(String, String, String)> {
    let g = |k: &str| env.secret(k).map(|v| v.to_string().trim().to_string()).unwrap_or_default();
    let (u, k) = (g("NEON_URL"), g("SUPABASE_DBK"));
    if u.is_empty() || k.is_empty() { return None; }
    let host = u.split('@').nth(1)?.split(['/', '?']).next()?.to_string();
    if host.is_empty() { return None; }
    Some((u, host, k))
}

async fn pipeline_post(env: &Env, url: &str, token: &str, body: String) -> Result<Response> {
    let use_ample = ample_cfg(env).is_some();
    if let Some((conn, host, key)) = neon_cfg(env).filter(|_| !use_ample) {
        // Neon: bir so'rov = bitta `select public.aru_pipeline($1, $2::json)`; javob Hrana shaklida (`{"results":[...]}`).
        let err = |m: String| Response::from_json(&json!({"results":[{"type":"error","error":{"message":m}}]}));
        let mut h = Headers::new();
        h.set("Content-Type", "application/json")?;
        h.set("Neon-Connection-String", &conn)?;
        let payload = json!({"query": "select public.aru_pipeline($1, $2::json) as r", "params": [&key, &body]}).to_string();
        let r = Request::new_with_init(
            &format!("https://{host}/sql"),
            RequestInit::new().with_method(Method::Post).with_headers(h).with_body(Some(payload.into())),
        )?;
        let mut resp = Fetch::Request(r).send().await?;
        let st = resp.status_code();
        let txt = resp.text().await.unwrap_or_default();
        if st != 200 { return err(format!("Neon HTTP {st}: {}", txt.chars().take(200).collect::<String>())); }
        let v: Value = serde_json::from_str(&txt).unwrap_or(json!({}));
        let out = &v["rows"][0]["r"];
        let out: Value = if out.is_string() { serde_json::from_str(out.as_str().unwrap_or("{}")).unwrap_or(json!({})) } else { out.clone() };
        if out["results"].is_null() { return err("Neon: bo'sh javob".to_string()); }
        return Response::from_json(&out);
    }
    if let Some((su, anon, key)) = supabase_cfg(env).filter(|_| !use_ample) {
        // Supabase: bir so'rov = bitta RPC (`aru_pipeline`): SQLite SQL'ni funksiya o'zi Postgres'ga o'giradi, javob Hrana shaklida.
        let req: Value = serde_json::from_str(&body).unwrap_or(json!({}));
        let mut h = Headers::new();
        h.set("apikey", &anon)?;
        h.set("Authorization", &format!("Bearer {anon}"))?;
        h.set("Content-Type", "application/json")?;
        let payload = json!({"k": key, "req": req}).to_string();
        let r = Request::new_with_init(
            &format!("{su}/rest/v1/rpc/aru_pipeline"),
            RequestInit::new().with_method(Method::Post).with_headers(h).with_body(Some(payload.into())),
        )?;
        return Ok(Fetch::Request(r).send().await?);
    }
    let ample = String::new();
    let is_ample = !ample.is_empty() && url.trim_end_matches('/') == ample.trim_end_matches('/');
    let mut br = is_ample && body.len() >= 1024 && AMPLE_BR.with(|f| f.get());
    loop {
        let mut h = Headers::new();
        h.set("Authorization", &format!("Bearer {token}"))?;
        h.set("Content-Type", "application/json")?;
        let payload: worker::wasm_bindgen::JsValue = if br {
            h.set("Content-Encoding", "br")?;
            worker::js_sys::Uint8Array::from(&brotli6(body.as_bytes())[..]).into()
        } else {
            body.clone().into()
        };
        let req = Request::new_with_init(
            &format!("{url}/v2/pipeline"),
            RequestInit::new().with_method(Method::Post).with_headers(h).with_body(Some(payload)),
        )?;
        let resp = Fetch::Request(req).send().await?;
        if is_ample && resp.headers().get("x-req-br").ok().flatten().is_some() {
            AMPLE_BR.with(|f| f.set(true));
        }
        if br && resp.status_code() == 415 {
            AMPLE_BR.with(|f| f.set(false));
            br = false;
            continue;
        }
        return Ok(resp);
    }
}

async fn turso_exec(env: &Env, sql: &str, args: Vec<TursoArg>) -> Result<Value> {
    let (url, token) = db_endpoint(env, &[sql])?;
    let body = json!({
        "requests": [
            {"type": "execute", "stmt": {"sql": sql, "args": args}},
            {"type": "close"}
        ]
    });
    let mut resp = pipeline_post(env, &url, &token, body.to_string()).await?;
    let data: Value = resp.json().await?;
    let r = &data["results"][0];
    if r["type"] == "error" {
        return Err(Error::RustError(
            r["error"]["message"].as_str().unwrap_or("Turso xato").to_string()
        ));
    }
    let out = r["response"]["result"].clone();
    turso_after(env, &[sql], std::slice::from_ref(&out)).await;
    Ok(out)
}

async fn turso_batch(env: &Env, stmts: &[(&str, Vec<TursoArg>)]) -> Result<()> {
    let (url, token) = db_endpoint(env, &stmts.iter().map(|(s, _)| *s).collect::<Vec<&str>>())?;
    let mut reqs: Vec<Value> = stmts.iter().map(|(sql, args)| {
        json!({"type": "execute", "stmt": {"sql": sql, "args": args}})
    }).collect();
    reqs.push(json!({"type": "close"}));
    let mut r = pipeline_post(env, &url, &token, json!({"requests": reqs}).to_string()).await?;

    // ── HAR BIR BUYRUQ NATIJASI TEKSHIRILADI ──────────────────
    //
    // Turso "pipeline" HTTP darajasida 200 qaytaradi, lekin
    // ichidagi buyruqlardan biri yiqilgan bo'lishi mumkin. Ilgari
    // javob umuman o'qilmasdi — ya'ni INSERT yiqilsa ham chaqiruvchi
    // "hammasi joyida" deb o'ylardi. Kirish jarayonida bu eng
    // yomon xatoni berardi: sessiya YOZILMAGAN bo'lsa ham kirish
    // tokeni "tasdiqlangan" deb belgilanardi va foydalanuvchi
    // ilovaga kira olmay qolardi.
    let d: Value = r.json().await.unwrap_or(json!({}));
    if let Some(list) = d["results"].as_array() {
        for item in list {
            if item["type"] == json!("error") {
                let why = item["error"]["message"].as_str().unwrap_or("noma'lum");
                return Err(Error::RustError(format!("baza xatosi: {why}")));
            }
        }
        let results: Vec<Value> =
            list.iter().map(|i| i["response"]["result"].clone()).collect();
        let sqls: Vec<&str> = stmts.iter().map(|(s, _)| *s).collect();
        turso_after(env, &sqls, &results).await;
    }
    Ok(())
}

/// Bir nechta buyruqni BITTA so'rovda yuboradi va HAR BIRINING
/// natijasini qaytaradi.
///
/// NEGA KERAK: Turso'ga har bir murojaat — alohida HTTP so'rov,
/// ya'ni yo'l kechikishi (100-200 ms). Bir-biriga bog'liq bo'lmagan
/// buyruqlarni bitta "quvur"ga yig'ish javob vaqtini bir necha
/// barobar qisqartiradi. Statistika va tarix yozuvi aynan shunday
/// ishlaydi: 7 ta buyruq — 1 ta so'rov.
async fn turso_many(env: &Env, stmts: &[(&str, Vec<TursoArg>)]) -> Result<Vec<Value>> {
    let (url, token) = db_endpoint(env, &stmts.iter().map(|(s, _)| *s).collect::<Vec<&str>>())?;
    let mut reqs: Vec<Value> = stmts.iter().map(|(sql, args)| {
        json!({"type": "execute", "stmt": {"sql": sql, "args": args}})
    }).collect();
    reqs.push(json!({"type": "close"}));
    let mut r = pipeline_post(env, &url, &token, json!({"requests": reqs}).to_string()).await?;
    let d: Value = r.json().await.unwrap_or(json!({}));
    let mut out = Vec::with_capacity(stmts.len());
    if let Some(list) = d["results"].as_array() {
        for item in list.iter().take(stmts.len()) {
            if item["type"] == json!("error") {
                let why = item["error"]["message"].as_str().unwrap_or("noma'lum");
                return Err(Error::RustError(format!("baza xatosi: {why}")));
            }
            out.push(item["response"]["result"].clone());
        }
    }
    let sqls: Vec<&str> = stmts.iter().map(|(s, _)| *s).collect();
    turso_after(env, &sqls, &out).await;
    Ok(out)
}

/// Natijadagi birinchi qatorning birinchi ustuni — son sifatida.
fn scalar(res: &Value) -> i64 {
    let cell = &res["rows"][0][0];
    match cell["value"].as_str() {
        Some(v) => v.parse::<i64>().unwrap_or(0),
        None => cell.as_i64().unwrap_or(0),
    }
}

/// Jadvallar SHU IZOLYATDA allaqachon tekshirilganmi.
///
/// ═══════════════════════════════════════════════════════════════
///  MIQYOS UCHUN ENG MUHIM TUZATISH
/// ═══════════════════════════════════════════════════════════════
///
/// TOPILGAN XATO: `init_db` HAR BIR API so'rovida chaqirilardi va
/// har safar 10 ta DDL buyrug'ini (CREATE TABLE / CREATE INDEX /
/// ALTER TABLE) Turso'ga yuborardi. Ya'ni foydalanuvchi ilovani
/// ochib ro'yxatni ko'rgani uchun ham bazaga 10 ta ortiqcha
/// so'rov ketardi.
///
/// 1000 foydalanuvchida bu sezilmaydi. 100 ming (yoki 1 million)
/// foydalanuvchida esa bu Turso'ni butunlay to'xtatib qo'yadi:
/// har bir oddiy ro'yxat so'rovi 11 ta baza so'roviga aylanadi va
/// javob vaqti bir necha soniyagacha cho'ziladi.
///
/// YECHIM: jadvallar bir marta yaratilsa yetarli. Cloudflare bitta
/// "izolyat"ni minglab so'rov uchun qayta ishlatadi, shu sabab bu
/// bayroq amalda DDL so'rovlarini MINGLAB BAROBAR kamaytiradi
/// (yangi izolyat ko'tarilganda atigi bir marta ishlaydi).
static DB_READY: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// Jadvallar borligiga BIR MARTA ishonch hosil qiladi.
async fn ensure_db(env: &Env) {
    use core::sync::atomic::Ordering;
    if DB_READY.load(Ordering::Relaxed) {
        return;
    }
    // ── SXEMA BELGISI KESHDA (Turso'ga ortiqcha 30+ buyruq yo'q) ──
    //
    // Worker hisoboti (`worker-stats`) ko'rsatdi: har YANGI izolyat
    // (30 daqiqada 8 marta) ~30 ta "CREATE ... IF NOT EXISTS" va 6 ta
    // `app_config` o'qishini yuborardi. Endi muvaffaqiyatli `init_db`
    // dan keyin Cloudflare keshiga (bepul) belgi qo'yiladi. Kalit — shu
    // worker kodining xeshi: kod (va sxema) o'zgarsa kalit ham
    // o'zgaradi va jadvallar bir marta qayta tekshiriladi.
    let mark = schema_mark_url();
    if let Ok(req) = Request::new(&mark, Method::Get) {
        if let Ok(Some(_)) = Cache::default().get(&req, false).await {
            DB_READY.store(true, Ordering::Relaxed);
            // Sxema paketi (1 so'rov, ~30 buyruq) + 6 ta migratsiya belgisi.
            saved("sxema", 7);
            return;
        }
    }
    // ── BELGI FAQAT MUVAFFAQIYATDA QO'YILADI ──────────────────
    //
    // Ilgari `init_db` yiqilsa ham belgi qo'yilardi va izolyat
    // umrining OXIRIGACHA jadvallar yaratilmagan holda ishlayverardi
    // — keyingi har bir so'rov "no such table" bilan yiqilardi va
    // sababi hech qayerda ko'rinmasdi.
    if init_db(env).await {
        DB_READY.store(true, Ordering::Relaxed);
        if let (Ok(req), Ok(mut resp)) = (Request::new(&mark, Method::Get), Response::ok("1")) {
            let _ = resp.headers_mut().set("Cache-Control", "public, max-age=604800");
            let _ = Cache::default().put(&req, resp).await;
        }
    }
}

/// Sxema belgisi manzili: worker manba kodining FNV xeshi bilan.
fn schema_mark_url() -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for part in [include_str!("lib.rs"), include_str!("channels.rs"), include_str!("packs.rs"), include_str!("postbot.rs"), include_str!("anibla.rs"), include_str!("anipeak.rs")] {
        for b in part.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("https://arumediatv-schema.internal/{h:016x}")
}

async fn init_db(env: &Env) -> bool {
    // ═══════════════════════════════════════════════════════════
    //  SXEMA — BITTA JOYDA, TOZA HOLDA
    // ═══════════════════════════════════════════════════════════
    //
    // Baza bir marta butunlay tozalangan (2026-09), shu sabab bu
    // yerda `ALTER TABLE ... ADD COLUMN` yamoqlari YO'Q: har bir
    // jadval o'zining yakuniy ko'rinishida yaratiladi. Yangi ustun
    // kerak bo'lsa — jadvalga qo'shing va ALOHIDA `ALTER` yozing
    // (eski bazalarda ustun bo'lmasligi mumkin).
    //
    // ── VAQT: UTC+5 ────────────────────────────────────────────
    //
    // Hamma vaqt Unix millisekundda (UTC) saqlanadi. Kunlik
    // hisoblar uchun esa `day` / `hour` ustuni yoziladi va u
    // TOSHKENT vaqti bo'yicha hisoblanadi (`day_key` / `hour_key`)
    // — ya'ni "kun" mahalliy yarim tunda almashadi.
    //
    // ── INDEKSLAR: KAM, LEKIN ANIQ ─────────────────────────────
    //
    // Har bir indeks YOZISHNI sekinlashtiradi, shu sabab bu yerda
    // faqat HAQIQATDA ishlatiladigan so'rovlar uchun indeks bor.
    // Birlamchi kalit (PRIMARY KEY) o'zi indeks bo'lgani uchun
    // uning BOSHIDAGI ustunlar bo'yicha qidiruvga qo'shimcha
    // indeks KERAK EMAS — masalan `epizod_db` dan bo'lim
    // qismlarini olish `PK(anime_id, season_id, ...)` bilan
    // ishlaydi.

    // ── 1. KONTENT ─────────────────────────────────────────────
    let mut ok = turso_batch(env, &[
        // `created_at` YO'Q: anime qachon qo'shilgani hech qayerda
        // ko'rsatilmaydi (pleyerdagi "qo'shilgan sana" BO'LIMniki).
        ("CREATE TABLE IF NOT EXISTS anime_db (
            id INTEGER PRIMARY KEY,
            photo_url TEXT, name TEXT, davlat TEXT, studiya TEXT,
            janri TEXT, tavsif TEXT,
            created_at INTEGER DEFAULT 0
        )", vec![]),
        // Indeks yo'q: ro'yxat `ORDER BY id DESC LIMIT 100` (PK),
        // qidiruv esa ILOVANING O'ZIDA (Rust yadrosi) bajariladi.

        // Tarjimonlar (2026-11): har anime bitta tarjimonga biriktiriladi (`anime_db.translator_id`); bo'lim sahifasida logotip, nom va
        // "haqida" matni ko'rsatiladi.
        ("CREATE TABLE IF NOT EXISTS translator_db (
            id INTEGER PRIMARY KEY,
            name TEXT, photo_url TEXT, bio TEXT,
            created_at INTEGER DEFAULT 0
        )", vec![]),

        ("CREATE TABLE IF NOT EXISTS season_db (
            anime_id INTEGER, season_id INTEGER, bolim_id INTEGER,
            photo_url TEXT, nomi TEXT, studio TEXT, tarjimon TEXT,
            yili TEXT, janri TEXT, turi TEXT, holati TEXT, tavsif TEXT,
            epizod_count INTEGER DEFAULT 0,
            views_total INTEGER DEFAULT 0,
            watch_ms_total INTEGER DEFAULT 0,
            fav_count INTEGER DEFAULT 0,
            rating_sum INTEGER DEFAULT 0,
            rating_count INTEGER DEFAULT 0,
            -- Yosh chegarasi: 0 — belgilanmagan, aks holda 6/12/16/18...
            -- Admin uni BO'LIM qo'shish oynasida yozadi va u butun
            -- bo'limga amal qiladi (foydalanuvchi talabi: yosh
            -- chegarasi bitta bo'lim uchun amal qiladi).
            -- Kartochkada 18+ ko'rinishida chiqadi.
            yosh INTEGER DEFAULT 0,
            created_at INTEGER,
            -- Oxirgi qism joylangan vaqt: ro'yxatlarda eng yangi qism
            -- joylangan anime eng tepada turadi (foydalanuvchi talabi).
            last_ep_at INTEGER DEFAULT 0,
            PRIMARY KEY (anime_id, season_id)
        )", vec![]),
        // Indeks yo'q: "anime bo'limlari" so'rovi PK boshidagi
        // `anime_id` bilan ishlaydi, umumiy ro'yxat esa kichik.

        // ── BO'LIM GURUHI: BIR ANIME, TURLI TARJIMA (2026-12) ──────
        //
        // TALAB (foydalanuvchi): "bitta qism, lekin ovozi har xil" — bir
        // animening turli tarjimondagi bo'limlari bitta qism ro'yxatida
        // ko'rinadi va pleyerda ovoz almashtiriladi.
        //
        // Har bo'lim O'Z qatorida qoladi (`season_db`, `epizod_db`
        // tegilmagan): tarjimon, sifatlar, introlar, statistika —
        // hammasi o'z joyida. Bu jadval faqat "qaysi bo'limlar bir
        // anime" ekanini aytadi: bir xil `gid` = bir guruh.
        //
        // QISM bo'yicha jadval YO'Q va kerak emas: qismlar `epizod_number`
        // bo'yicha o'zi moslashadi (5-qism ikkala tarjimada 5-qism).
        // Shu sabab yangi qism qo'shilsa hech narsa yangilash kerak emas.
        //
        // `PRIMARY KEY (anime_id, season_id)`: bitta bo'lim FAQAT bitta
        // guruhda bo'la oladi — xato bog'lanish bazaning o'zida to'siladi.
        ("CREATE TABLE IF NOT EXISTS season_voice (
            gid INTEGER NOT NULL,
            anime_id INTEGER NOT NULL,
            season_id INTEGER NOT NULL,
            PRIMARY KEY (anime_id, season_id)
        )", vec![]),
        // Guruh a'zolarini `gid` bo'yicha o'qish (indeks PK boshida emas).
        ("CREATE INDEX IF NOT EXISTS season_voice_gid ON season_voice(gid)", vec![]),

        // ── INTRO (OPENING) VAQTLARI ──────────────────────────
        //
        // TALAB (foydalanuvchi): pleyer openingni o'tkazib
        // yuboradigan tugma ko'rsatsin, bitta qismda bunday joy
        // bir nechta bo'lishi mumkin.
        //
        // Shu sabab 5 ta JUFTLIK ustun bor:
        //
        //   intro_1 / intro_2   — 1-oraliqning boshi va oxiri,
        //   intro_3 / intro_4   — 2-oraliq,
        //   ... intro_9 / intro_10 — 5-oraliq.
        //
        // Qiymat — AYNAN admin yozgan MATN: `5:14`, `6:44`
        // (foydalanuvchi talabi: "intro vaqtini 5:14 va 6:44 qilib
        // yoziladigan qil, soniya bilan emas").
        //
        // Ilgari bu yerda soniya saqlanardi va admin oynasi uni
        // ikki marta o'girardi (yozishda -> soniya, ochishda ->
        // matn). Bitta ortiqcha qatlam, bitta ortiqcha xato
        // manbai: endi bazada ham, ekranda ham bir xil matn
        // turadi.
        //
        // Pleyer matnni qism ochilganda BIR MARTA millisekundga
        // o'giradi (`_introsOf`) va keyin tayyor songa qaraydi —
        // ya'ni bu tezlikka ta'sir qilmaydi.
        //
        // Bo'sh satr — "bu oraliq belgilanmagan".
        // ── HAR SIFAT: MANZIL, HAJM, KALIT (2026-09) ──────────
        //
        // TALAB (foydalanuvchi): "epizod_db ustunlarini qayta tuz —
        // fayl yuklash manzili, hajmi va shifrdan ochadigan kalit
        // yozilishi kerak".
        //
        //   url_<q>  — fayl NOMI (Telegram kanalida shu nom bilan
        //              turadi, `tg_files`);
        //   size_<q> — hajm BAYTDA (son). Pleyer uni ochishda
        //              ishlatadi — Telegram'ga hajm so'rovi ketmaydi;
        //   key_<q>  — AES-128-CTR kaliti (32 ta hex belgi). Fayl
        //              yuklanish paytida shu kalit bilan shifrlangan
        //              (`rust/src/telegram.rs`). Kalit RO'YXATDA
        //              BERILMAYDI (`hide_keys`) — faqat faylni ko'rish
        //              ruxsati bor odamga `/api/tg/deliver` javobida.
        // Ustunlar tartibi (2026-11-18): qism -> har sifat uchun [havola, hajm, kalit, bo'laklar soni, Telegram fayl ID'lari, xabar raqamlari] -> o'tkazish vaqtlari -> asl video -> hisoblagichlar -> vaqtlar.
        // Takroriy `q<sifat>_vd_name/size/key` YO'Q: nom/hajm/kalit `url_*`/`size_*`/`key_*` da (`vd.rs` -> `OwnerRef::plain`).
        (concat!("CREATE TABLE IF NOT EXISTS epizod_db (", epizod_cols!(), ")"), vec![]),

        // ── JANRLAR: BITTA BO'LIM — BITTA QATOR ───────────────
        //
        // TALAB (foydalanuvchi): "hozir tursoda bitta bo'lim uchun
        // 4 yoki 5 ta qator yozilyabdi, bu esa harajatni oshiradi".
        //
        // To'g'ri: ilgari bu BOG'LOVCHI jadval edi va har bir janr
        // uchun alohida qator yozilardi. Endi bo'limning hamma
        // janri BITTA qatorga sig'adi — `janr_1 ... janr_10`.
        // Bo'sh ustun = janr yo'q.
        //
        // NEGA 10 TA: ro'yxatda jami 37 janr bor va bitta bo'limga
        // odatda 3-6 tasi qo'yiladi. Bo'sh TEXT ustun SQLite'da
        // bir baytdan oshmaydi, ya'ni zaxira ustunlar deyarli
        // bepul.
        //
        // ── INDEKS OLIB TASHLANDI ─────────────────────────────
        //
        // `idx_janr(janr)` endi ma'nosiz: janr 10 ta ustunning
        // istalganida bo'lishi mumkin va bitta indeks ularni
        // qamrab ololmaydi. Janr bo'yicha filtr — bo'limlar
        // ro'yxati bo'yicha to'liq ko'rib chiqish, lekin bo'limlar
        // soni KICHIK (foydalanuvchilar emas, kontent), shu sabab
        // bu arzon. Yutuq esa katta: har bo'limga bitta qator va
        // bitta yozuv so'rovi.
        ("CREATE TABLE IF NOT EXISTS season_janr (
            anime_id INTEGER, season_id INTEGER,
            janr_1 TEXT, janr_2 TEXT, janr_3 TEXT, janr_4 TEXT, janr_5 TEXT,
            janr_6 TEXT, janr_7 TEXT, janr_8 TEXT, janr_9 TEXT, janr_10 TEXT,
            janr_11 TEXT, janr_12 TEXT, janr_13 TEXT, janr_14 TEXT, janr_15 TEXT,
            janr_16 TEXT, janr_17 TEXT, janr_18 TEXT, janr_19 TEXT, janr_20 TEXT,
            PRIMARY KEY (anime_id, season_id)
        )", vec![]),
    ]).await.is_ok();


    // ── 2. FOYDALANUVCHI ───────────────────────────────────────
    ok &= turso_batch(env, &[
        ("CREATE TABLE IF NOT EXISTS users_db (
            id INTEGER PRIMARY KEY,
            telegram_id INTEGER UNIQUE,
            username TEXT, first_name TEXT, last_name TEXT,
            is_banned INTEGER DEFAULT 0,
            balance INTEGER DEFAULT 0,
            avatar_file TEXT,
            profile_done INTEGER DEFAULT 1,
            traffic_bytes INTEGER DEFAULT 0,
            created_at INTEGER,
            last_login_at INTEGER,
            -- Qaysi statistika yashirilgan (vergul bilan ro'yxat).
            hidden_stats TEXT DEFAULT '',
            -- Kanallarga avtomatik obunaga ruxsat (1 — berilgan).
            chan_consent INTEGER DEFAULT 0,
            -- Animelarni account (obuna) holatiga qarab ko'rsatish (1 — yoqilgan).
            acct_filter INTEGER DEFAULT 0,
            -- Bloklash: 0 — muddatsiz, aks holda shu vaqtgacha.
            ban_until INTEGER DEFAULT 0,
            ban_reason TEXT DEFAULT ''
        )", vec![]),
        // `telegram_id UNIQUE` o'zi indeks — alohida indeks KERAK EMAS.
        // Username takrorlanmasin (bo'shlar indeksga kirmaydi).
        ("CREATE UNIQUE INDEX IF NOT EXISTS idx_users_uname
            ON users_db(LOWER(username)) WHERE username <> ''", vec![]),
        // Statistika: "shu davrda nechta hisob ochilgan".
        ("CREATE INDEX IF NOT EXISTS idx_users_created ON users_db(created_at)", vec![]),

        ("CREATE TABLE IF NOT EXISTS login_tokens (
            token TEXT PRIMARY KEY,
            status TEXT,
            user_id INTEGER,
            session_token TEXT,
            device TEXT, platform TEXT, app_version TEXT,
            created_at INTEGER,
            expires_at INTEGER
        )", vec![]),
        ("CREATE INDEX IF NOT EXISTS idx_login_exp ON login_tokens(expires_at)", vec![]),

        // Qurilmalar ro'yxati. Foydalanuvchining ismi/username'i
        // BU YERDA SAQLANMAYDI — u `users_db` da turadi va kerak
        // bo'lsa `user_id` bo'yicha olinadi. Nusxa saqlash qatorni
        // bekorga kattalashtirardi va nom o'zgarganda eskirib
        // qolardi.
        ("CREATE TABLE IF NOT EXISTS sessions_db (
            id INTEGER PRIMARY KEY,
            user_id INTEGER,
            session_token TEXT UNIQUE,
            device TEXT,
            platform TEXT,
            app_version TEXT,
            created_at INTEGER,
            last_seen_at INTEGER
        )", vec![]),
        // `session_token UNIQUE` o'zi indeks — qo'shimchasi kerak emas.
        // Qurilmalar ro'yxati va 4 ta chegara uchun:
        ("CREATE INDEX IF NOT EXISTS idx_sessions_user
            ON sessions_db(user_id, last_seen_at)", vec![]),
        // KUNLIK FAOL FOYDALANUVCHI: oxirgi 24 soatda kim onlayn
        // bo'lgani AYNAN shu indeks bilan sanaladi.
        ("CREATE INDEX IF NOT EXISTS idx_sessions_seen
            ON sessions_db(last_seen_at)", vec![]),
    ]).await.is_ok();

    // ── 3. TOMOSHA, BAHO, SEVIMLILAR, STATISTIKA ───────────────
    ok &= turso_batch(env, &[
        // Bitta qism uchun HAR DOIM bitta qator.
        //
        //   watched_ms — shu odam shu qismni JAMI qancha ko'rgani
        //                (1x tezlikda, qism uzunligidan oshmaydi);
        //   view_count — necha marta ochib ko'rgani;
        //   deleted_at — 0 bo'lmasa, tarixda KO'RINMAYDI. Yozuv
        //                o'chirilmaydi: qism qayta ko'rilsa yana
        //                paydo bo'ladi va statistika buzilmaydi.
        // ── BU JADVAL ENG TEZ O'SADI ──────────────────────────
        //
        // Qatorlar soni = foydalanuvchilar x ko'rilgan qismlar.
        // Shu sabab bu yerda BITTA HAM ortiqcha ustun yo'q:
        //
        //   * `video_url` — B2'dagi YALANG FAYL NOMI (to'liq
        //     manzil EMAS). To'liq manzil har qatorda ~90 belgi
        //     bo'lardi, yalang nom esa ~35. Ilovaga berishdan
        //     oldin manzil `resolve_list` bilan to'ldiriladi —
        //     `epizod_db.url_*` bilan bir xil qoida.
        //   * `created_at` OLIB TASHLANDI — u yozilar, lekin
        //     hech qayerda o'qilmasdi.
        //
        // ── KALIT `epizod_id`, RAQAM EMAS (TOPILGAN XATO) ─────
        //
        // TALAB (foydalanuvchi): "watch history jurnaliga epizod
        // raqami emas idsi yozilsin — qism raqamini o'zgartirganda
        // tomosha tarixidagi kadrlar qotib qoldi".
        //
        // Sabab aniq: kalit `epizod_number` edi, ya'ni admin
        // "5-qism"ni "6-qism" qilib qo'ysa, tarixdagi yozuv HECH
        // QAYSI qismga tegmay qolardi — kadr ham, davom ettirish
        // ham ishlamasdi.
        //
        // `epizod_id` esa qism qo'shilganda bir marta beriladi va
        // HECH QACHON o'zgarmaydi.
        //
        // ── `epizod_number` USTUNI YO'Q (foydalanuvchi talabi) ─
        //
        // "watch history jurnalidan epizod number'ni olib tashla,
        // epizod id yetadi."
        //
        // To'g'ri: raqam baribir `epizod_db` dan `LEFT JOIN` bilan
        // olinardi (admin raqamni o'zgartirsa tarixda ham darhol
        // yangisi ko'rinsin deb), ya'ni bu ustun faqat o'qilmagan
        // nusxa edi. Bu jadval eng tez o'sadigani — har qatordan
        // bitta ustun tejash arziydi.
        //
        // `last_quality` — foydalanuvchi shu qismni oxirgi marta
        // qaysi sifatda ko'rgani ("720p"). Keyingi safar internet
        // yoqilganda video AYNAN o'sha sifatdan davom etadi.
        ("CREATE TABLE IF NOT EXISTS watch_history_db (
            user_id INTEGER,
            anime_id INTEGER,
            season_id INTEGER,
            epizod_id INTEGER,
            video_url TEXT,
            last_quality TEXT,
            position_ms INTEGER,
            duration_ms INTEGER,
            watched_ms INTEGER DEFAULT 0,
            view_count INTEGER DEFAULT 0,
            deleted_at INTEGER DEFAULT 0,
            updated_at INTEGER,
            PRIMARY KEY (user_id, anime_id, season_id, epizod_id)
        )", vec![]),
        // Tarix ro'yxati AYNAN shu tartibda so'raladi:
        // WHERE user_id=? AND deleted_at=0 ORDER BY updated_at DESC
        ("CREATE INDEX IF NOT EXISTS idx_history_user
            ON watch_history_db(user_id, deleted_at, updated_at DESC)", vec![]),

        // Baho — bitta odam, bitta BO'LIM uchun bitta baho (1..10).
        // O'rtacha qiymat `season_db` da yig'ilib boradi, shu sabab
        // bu jadvalga qo'shimcha indeks kerak emas.
        ("CREATE TABLE IF NOT EXISTS ratings_db (
            user_id INTEGER, anime_id INTEGER, season_id INTEGER,
            stars INTEGER,
            updated_at INTEGER,
            PRIMARY KEY (user_id, anime_id, season_id)
        )", vec![]),

        // Sevimlilar — bo'lim darajasida.
        ("CREATE TABLE IF NOT EXISTS favorites_db (
            user_id INTEGER, anime_id INTEGER, season_id INTEGER,
            created_at INTEGER,
            PRIMARY KEY (user_id, anime_id, season_id)
        )", vec![]),

        // ── STATISTIKA CHELAKLARI ─────────────────────────────
        //
        // Hodisalar RO'YXATI saqlanmaydi (u millionlab qator
        // bo'lardi) — faqat yig'indilar:
        //
        //   stats_hourly — "oxirgi 24 soat" uchun (24 ta qator);
        //   stats_daily  — hafta/oy/jami uchun (yiliga ~365).
        //
        // `metric`: 'views' | 'traffic' | 'watch_ms'.
        ("CREATE TABLE IF NOT EXISTS stats_hourly (
            hour TEXT, metric TEXT, value INTEGER,
            PRIMARY KEY (hour, metric)
        )", vec![]),
        ("CREATE TABLE IF NOT EXISTS stats_daily (
            day TEXT, metric TEXT, value INTEGER,
            PRIMARY KEY (day, metric)
        )", vec![]),

        // ── SINXRONLASH PAKETLARI ─────────────────────────────
        //
        // Ilova hamma yozuvni telefonda yig'ib, kuniga bir necha
        // marta BITTA paket qilib yuboradi. Tarmoq uzilib paket
        // ikki marta kelib qolsa, ko'rishlar va tomosha vaqti IKKI
        // MARTA sanalib ketardi — shu sabab har bir odamning
        // oxirgi paket raqami saqlanadi va takrori rad etiladi.
        ("CREATE TABLE IF NOT EXISTS sync_batches (
            user_id INTEGER PRIMARY KEY,
            batch_id TEXT,
            at INTEGER
        )", vec![]),

        // Worker ichki sozlamalari (webhook siri va manzili).
        ("CREATE TABLE IF NOT EXISTS app_config (
            cfg_key TEXT PRIMARY KEY,
            cfg_value TEXT
        )", vec![]),

        // ── BALANS, OBUNA VA TO'LOVLAR ────────────────────────
        //
        // `payments_db` — tezcheck.uz da yaratilgan har bir to'lov
        // havolasi. `status` faqat `pending` -> `paid` yo'nalishida
        // o'zgaradi, shu sabab balans ikki marta oshmaydi.
        ("CREATE TABLE IF NOT EXISTS payments_db (
            order_id TEXT PRIMARY KEY,
            user_id INTEGER,
            amount INTEGER,
            status TEXT,
            pay_url TEXT,
            created_at INTEGER,
            expires_at INTEGER
        )", vec![]),
        ("CREATE INDEX IF NOT EXISTS idx_pay_user
            ON payments_db(user_id, created_at)", vec![]),

        // Obuna — odamga BITTA qator, tugash vaqti bilan.
        ("CREATE TABLE IF NOT EXISTS subs_db (
            user_id INTEGER PRIMARY KEY,
            expires_at INTEGER
        )", vec![]),

        // Tarix oynasi: har bir to'ldirish va har bir obuna.
        ("CREATE TABLE IF NOT EXISTS billing_log (
            id TEXT PRIMARY KEY,
            user_id INTEGER,
            kind TEXT,
            amount INTEGER,
            days INTEGER,
            note TEXT,
            created_at INTEGER
        )", vec![]),
        ("CREATE INDEX IF NOT EXISTS idx_billing_user
            ON billing_log(user_id, created_at)", vec![]),

        // ══════════════════════════════════════════════════════
        //  IZOHLAR
        // ══════════════════════════════════════════════════════
        //
        // TALAB (foydalanuvchi): "bo'limlar oynasidan keyin izohlar
        // oynasi bo'lsin va xuddi YouTube'dek — izoh yozish, izohga
        // javob qaytarish, layk bosish".
        //
        // ── BITTA JADVAL: IZOH HAM, JAVOB HAM ─────────────────
        //
        // Javob — bu `parent_id` to'ldirilgan oddiy izoh. Alohida
        // jadval kerak emas va bu tartibni ham soddalashtiradi:
        // bitta so'rov bilan ham izohlar, ham javoblar olinadi.
        //
        // CHUQURLIK BIR DARAJA (YouTube'dagidek): javobga javob
        // yozilsa ham u O'SHA bosh izohga biriktiriladi. Aks holda
        // "javobning javobining javobi" ekranga sig'masdi.
        //
        // `likes` — AYRIM ustun. Uni har safar `comment_likes` dan
        // sanash mumkin edi, lekin ro'yxatdagi har bir izoh uchun
        // alohida hisob degani — 20 ta izoh = 20 ta og'ir so'rov.
        // Ustun esa layk bosilganda BIR MARTA yangilanadi.
        ("CREATE TABLE IF NOT EXISTS comments_db (
            id TEXT PRIMARY KEY,
            anime_id INTEGER, season_id INTEGER,
            user_id INTEGER,
            -- Bosh izoh uchun bo'sh satr, javob uchun bosh izohning
            -- `id` si.
            parent_id TEXT DEFAULT '',
            body TEXT,
            -- Stiker (`stk_...`) yoki GIF (`cmt_<id>_...mp4`); bo'sh — matn.
            media_file TEXT DEFAULT '',
            -- 'sticker' yoki 'gif'.
            media_type TEXT DEFAULT '',
            likes INTEGER DEFAULT 0,
            reply_count INTEGER DEFAULT 0,
            -- O'chirilgan izoh QATOR sifatida qoladi: javoblari
            -- yetim qolmasin va hisoblar buzilmasin.
            deleted INTEGER DEFAULT 0,
            created_at INTEGER
        )", vec![]),
        // Ro'yxat AYNAN shu tartibda so'raladi: bitta bo'limning
        // bosh izohlari, yangisidan eskisiga.
        ("CREATE INDEX IF NOT EXISTS idx_comments_season
            ON comments_db(anime_id, season_id, parent_id, created_at DESC)",
         vec![]),

        // ── LAYK: BIR ODAM — BIR MARTA ────────────────────────
        //
        // Birlamchi kalit (izoh + odam) laykni TAKRORLASHNI
        // butunlay imkonsiz qiladi: ikki marta bosilsa ikkinchisi
        // bazaga umuman tushmaydi. Shu sabab hisob hech qachon
        // haqiqatdan chetga chiqmaydi.
        ("CREATE TABLE IF NOT EXISTS comment_likes (
            comment_id TEXT, user_id INTEGER,
            PRIMARY KEY (comment_id, user_id)
        )", vec![]),

        // ══════════════════════════════════════════════════════
        //  SHIKOYATLAR
        // ══════════════════════════════════════════════════════
        //
        // TALAB (foydalanuvchi): "izohning o'ng chetiga 3ta nuqta
        // qo'y, bosganda shikoyat qilish chiqsin; admin panelida
        // esa shikoyatlar bo'limida shikoyat qayerdan kelgani,
        // shikoyat qilingan izoh va shikoyat qiluvchining xabari
        // tursin".
        //
        // ── NEGA IZOH NUSXASI SAQLANADI ───────────────────────
        //
        // `target_body` va `target_user_id` — shikoyat kelgan
        // PAYTDAGI holat. Izohni egasi o'chirib yuborsa ham admin
        // nimadan shikoyat qilinganini ko'radi; aks holda ro'yxatda
        // bo'sh qator turardi va shikoyatni hal qilib bo'lmasdi.
        //
        // `anime_id` / `season_id` — "Tekshirish" tugmasi uchun:
        // izoh QAYSI bo'limda yozilgani.
        ("CREATE TABLE IF NOT EXISTS reports_db (
            id TEXT PRIMARY KEY,
            -- Hozircha faqat 'comment' (izoh).
            kind TEXT DEFAULT 'comment',
            target_id TEXT DEFAULT '',
            target_body TEXT DEFAULT '',
            target_user_id INTEGER DEFAULT 0,
            anime_id INTEGER DEFAULT 0,
            season_id INTEGER DEFAULT 0,
            reporter_id INTEGER DEFAULT 0,
            reason TEXT DEFAULT '',
            created_at INTEGER
        )", vec![]),
        // Yangi shikoyat tepada.
        ("CREATE INDEX IF NOT EXISTS idx_reports_new
            ON reports_db(created_at DESC)", vec![]),
        // BIR ODAM — BIR MARTA. Xuddi laykdagidek: takroriy
        // shikoyat ro'yxatni bir xil qatorlar bilan to'ldirib,
        // adminning ishini qiyinlashtirardi.
        ("CREATE UNIQUE INDEX IF NOT EXISTS idx_reports_once
            ON reports_db(kind, target_id, reporter_id)", vec![]),

        // ══════════════════════════════════════════════════════
        //  ADMIN BILAN YOZISHMA
        // ══════════════════════════════════════════════════════
        //
        // TALAB (foydalanuvchi): "profil sahifasiga admin bilan
        // bog'lanadigan chat qo'sh, admin paneliga esa barcha
        // chatlar bo'limi. Telegram chatidek ishlasin: xabar
        // o'qilmagan bo'lsa profil sahifasida nuqta yonib tursin,
        // admin panelida yangi xabar yuqorida tursin va profil
        // rasmi bilan ko'rinsin".
        //
        // ── NEGA IKKI JADVAL ──────────────────────────────────
        //
        // `chat_messages` — xabarlarning o'zi.
        // `chat_threads`  — har bir odam uchun BITTA qator:
        //                   oxirgi xabar, uning vaqti va
        //                   o'qilmaganlar soni.
        //
        // Jadvalsiz ham bo'lardi: admin ro'yxatini har safar
        // `chat_messages` dan guruhlab olish mumkin. Lekin u
        // butun jadvalni ko'rib chiqish degani va xabarlar soni
        // o'sgani sari sekinlashib borardi. `chat_threads` esa
        // odam soniga teng va AYNAN kerakli tartibda
        // (`last_at DESC`) indekslangan — ya'ni "yangi xabar
        // yuqorida" ro'yxati har doim bir xil tez.
        ("CREATE TABLE IF NOT EXISTS chat_threads (
            user_id INTEGER PRIMARY KEY,
            last_body TEXT,
            last_at INTEGER DEFAULT 0,
            -- Oxirgi xabarni kim yozgan: 1 — admin, 0 — foydalanuvchi.
            last_from_admin INTEGER DEFAULT 0,
            -- Foydalanuvchi o'qimagan (admin yozgan) xabarlar soni.
            unread_user INTEGER DEFAULT 0,
            -- Admin o'qimagan (foydalanuvchi yozgan) xabarlar soni.
            unread_admin INTEGER DEFAULT 0,
            -- ── SUHBAT VERSIYASI ────────────────────────────
            --
            -- Suhbatda BIROR NARSA o'zgarganda (xabar qo'shildi,
            -- o'qildi deb belgilandi, o'chirildi) shu son bittaga
            -- oshadi. Ilova uzoq kutishda AYNAN shu bitta sonni
            -- so'raydi (`chat_wait`) — ilgari har tekshiruvda 200
            -- ta xabar qatori o'qilardi.
            chat_ver INTEGER DEFAULT 0
        )", vec![]),
        ("CREATE INDEX IF NOT EXISTS idx_chat_threads_at
            ON chat_threads(last_at DESC)", vec![]),

        ("CREATE TABLE IF NOT EXISTS chat_messages (
            id TEXT PRIMARY KEY,
            user_id INTEGER,
            from_admin INTEGER DEFAULT 0,
            body TEXT,
            -- Rasm yoki video (B2 fayl nomi). Bo'sh — oddiy matn.
            media_file TEXT DEFAULT '',
            -- 'image' yoki 'video'.
            media_type TEXT DEFAULT '',
            media_ms INTEGER DEFAULT 0,
            seen INTEGER DEFAULT 0,
            created_at INTEGER
        )", vec![]),
        // Suhbat AYNAN shu tartibda so'raladi.
        ("CREATE INDEX IF NOT EXISTS idx_chat_msgs
            ON chat_messages(user_id, created_at DESC)", vec![]),
    ]).await.is_ok();


    // ── 5. TELEGRAM ORQALI VIDEO (`tg_route` izohiga qarang) ───
    ok &= turso_batch(env, &[
        // Yopiq kanaldagi video: fayl nomi (B2 dagi bilan bir xil)
        // -> kanal xabari. Bot kanal postini ko'rganda yoziladi.
        //
        // `file_key` — faylning AES-128-CTR kaliti (hex). Bo'sh —
        // fayl ochiq (masalan admin Telegram ilovasidan o'zi
        // qo'ygan post). `/api/tg/deliver` uni ruxsati bor odamga
        // beradi.
        ("CREATE TABLE IF NOT EXISTS tg_files (
            file_name TEXT PRIMARY KEY,
            msg_id INTEGER NOT NULL,
            file_key TEXT DEFAULT ''
        )", vec![]),
        // ── AVTO-KODLASH NAVBATI (`encode_route`) ─────────────
        //
        // Har qismga bitta yozuv: original fayl (`tg_files` dagi nom),
        // navbatga qo'yilgan vaqt (tartib shu bo'yicha), holat va
        // tayyor bo'lgan sifatlar (`,720p,480p,`) — qayta ishga
        // tushirilganda tayyor sifat QAYTA kodlanmaydi.
        ("CREATE TABLE IF NOT EXISTS encode_jobs (
            anime_id INTEGER, season_id INTEGER, epizod_id INTEGER,
            origin TEXT NOT NULL,
            queued_at INTEGER NOT NULL,
            state TEXT DEFAULT 'queued',
            done TEXT DEFAULT '',
            runner TEXT DEFAULT '',
            lease_until INTEGER DEFAULT 0,
            attempts INTEGER DEFAULT 0,
            error TEXT DEFAULT '',
            PRIMARY KEY (anime_id, season_id, epizod_id)
        )", vec![]),
        ("CREATE INDEX IF NOT EXISTS idx_encode_q ON encode_jobs(state, queued_at)", vec![]),
        // Asl videoning MANBASI (anibla/anipeak raw manzili va target): Bot API qismlari kanaldan yo'qolgan bo'lsa
        // (file_id yaroqsiz, "wrong file_id") ish AVTOMATIK qayta yuklashga navbatga qaytadi (`encode_origin_lost`).
        ("CREATE TABLE IF NOT EXISTS origin_src (origin TEXT PRIMARY KEY, raw TEXT NOT NULL, target TEXT DEFAULT '')", vec![]),
        // UZ: "asl video yo'qoldi" XATOSI jurnali — qayta yuklashga SABAB bo'lgan asl xato matni
        // shu yerga yoziladi (getFile javobi yoki kodlovchining xatosi). Keyin o'qib tahlil qilinadi:
        // vaqtinchalik xatolar (429/5xx)mi yoki haqiqiy "wrong file_id"mi. `confirmed` — 30 daqiqalik
        // tasdiqdan o'tib qayta yuklashga tashlangani.
        ("CREATE TABLE IF NOT EXISTS origin_fail_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            anime_id INTEGER, season_id INTEGER, epizod_id INTEGER,
            origin TEXT DEFAULT '', reason TEXT DEFAULT '',
            confirmed INTEGER DEFAULT 0, created_at INTEGER NOT NULL
        )", vec![]),
        ("CREATE INDEX IF NOT EXISTS idx_ofail_log ON origin_fail_log(created_at)", vec![]),
        // UZ: SIFAT "SKIP" jurnali — qaysi sifat nega o'tkazib yuborilgani (masalan "asl video 720p —
        // 1080p to'g'ri kelmaydi (upsale yo'q)") shu yerga yoziladi. Keyin o'qib tahlil qilinadi.
        ("CREATE TABLE IF NOT EXISTS encode_skip_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            anime_id INTEGER, season_id INTEGER, epizod_id INTEGER,
            quality TEXT DEFAULT '', src_h INTEGER DEFAULT 0,
            reason TEXT DEFAULT '', created_at INTEGER NOT NULL
        )", vec![]),
        ("CREATE INDEX IF NOT EXISTS idx_eskip_log ON encode_skip_log(created_at)", vec![]),
        // Asl video kanaldan yo'qolib qayta yuklanganda (`encode_origin_lost`) tayyor sifatlar ro'yxati
        // shu yerda saqlanadi: qayta yuklangach faqat YETISHMAGAN sifatlar kodlanadi, tayyorlari saqlanadi.
        ("CREATE TABLE IF NOT EXISTS encode_redo (
            anime_id INTEGER, season_id INTEGER, ep_number INTEGER,
            done TEXT DEFAULT '',
            PRIMARY KEY (anime_id, season_id, ep_number)
        )", vec![]),
        // Sifat bo'yicha kodlash (4 ta alohida workflow: 360p/480p/720p/1080p): har qism-sifat uchun
        // alohida ijara va urinishlar. Qism yozuvi (`encode_jobs`) navbat sifatida qoladi.
        ("CREATE TABLE IF NOT EXISTS encode_q (
            anime_id INTEGER, season_id INTEGER, epizod_id INTEGER, quality TEXT,
            queued_at INTEGER NOT NULL,
            state TEXT DEFAULT 'queued',
            runner TEXT DEFAULT '',
            lease_until INTEGER DEFAULT 0,
            attempts INTEGER DEFAULT 0,
            error TEXT DEFAULT '',
            progress TEXT DEFAULT '',
            PRIMARY KEY (anime_id, season_id, epizod_id, quality)
        )", vec![]),
        // ── EMOJI, GIF VA STIKER TO'PLAMLARI (`packs.rs`) ─────
        (packs::DDL[0], vec![]),
        (packs::DDL[1], vec![]),
        (packs::DDL[2], vec![]),
        (packs::DDL[3], vec![]),
        (packs::DDL[4], vec![]),
        (packs::DDL[5], vec![]),
        // ── MAJBURIY OBUNA KANALLARI (`channels.rs`) ──────────
        (channels::DDL[0], vec![]),
        (channels::DDL[1], vec![]),
        // ── POST KODLASH (kodlash botining ikkinchi bo'limi, `postbot.rs`) ──
        (postbot::DDL[0], vec![]),
        (postbot::DDL[1], vec![]),
        (frames::DDL[0], vec![]),
        (trbot::DDL[0], vec![]),
        (trbot::DDL[1], vec![]),
        (trbot::DDL[2], vec![]),
        (trbot::DDL[3], vec![]),
        (cmpbot::DDL[0], vec![]),
        (cmpbot::DDL[1], vec![]),
        (drivebot::DDL[0], vec![]),
        (drivebot::DDL[1], vec![]),
        // ── DUBLYAJ (kodlash botining "🗣 Dublyaj" bo'limi, `dubbot.rs`) ──
        (dubbot::DDL[0], vec![]),
        (dubbot::DDL[1], vec![]),
        // ── ANIBLA YUKLASH NAVBATI (kodlash botining uchinchi bo'limi, `anibla.rs`) ──
        (anibla::DDL[0], vec![]),
        (anibla::DDL[1], vec![]),
        (anibla::DDL[2], vec![]),
        // ── YANGI QISM E'LONI (`announce.rs`) ──
        (announce::DDL[0], vec![]),
        (announce::DDL[1], vec![]),
    ]).await.is_ok();

    // ── USTUN QO'SHISH (eski bazalar uchun, bir marta) ────────
    //
    // Izohlarda stiker va GIF (2026-09-26). `ALTER` ikkinchi marta
    // xato beradi — shu sabab belgi `app_config` da turadi va
    // xatolar e'tiborsiz qoldiriladi (ustun allaqachon bor).
    if ok && config_get(env, "mig_comment_media").await.is_none() {
        for sql in [
            "ALTER TABLE comments_db ADD COLUMN media_file TEXT DEFAULT ''",
            "ALTER TABLE comments_db ADD COLUMN media_type TEXT DEFAULT ''",
        ] {
            let _ = turso_exec(env, sql, vec![]).await;
        }
        config_put(env, "mig_comment_media", "1").await;
    }
    // "Dublyaj" jadvaliga qo'lda tarjima ustunlari (eski baza uchun, bir marta).
    if ok {
        dubbot::migrate(env).await;
    }
    // Oxirgi qism vaqti (2026-10): mavjud bo'limlar uchun bir marta to'ldiriladi.
    // Qism "joylangan sana" = birinchi sifat joylangan vaqt (2026-10).
    if ok && config_get(env, "mig_ready_at").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE epizod_db ADD COLUMN ready_at INTEGER DEFAULT 0", vec![]).await;
        let r = turso_exec(env,
            "UPDATE epizod_db SET ready_at=COALESCE(created_at,0)
              WHERE COALESCE(ready_at,0)=0
                AND (COALESCE(url_360p,'')<>'' OR COALESCE(url_480p,'')<>''
                  OR COALESCE(url_720p,'')<>'' OR COALESCE(url_1080p,'')<>'')", vec![]).await;
        if r.is_ok() { config_put(env, "mig_ready_at", "1").await; }
    }
    // 2-versiya: faqat kodlangan sifati bor qismlar sanaladi.
    if ok && config_get(env, "mig_last_ep_at2").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE season_db ADD COLUMN last_ep_at INTEGER DEFAULT 0", vec![]).await;
        let r = turso_exec(env,
            "UPDATE season_db SET last_ep_at=COALESCE((SELECT MAX(COALESCE(e.created_at,0)) FROM epizod_db e
               WHERE e.anime_id=season_db.anime_id AND e.season_id=season_db.season_id
                 AND (COALESCE(e.url_360p,'')<>'' OR COALESCE(e.url_480p,'')<>''
                   OR COALESCE(e.url_720p,'')<>'' OR COALESCE(e.url_1080p,'')<>'')),0)", vec![]).await;
        if r.is_ok() { config_put(env, "mig_last_ep_at2", "1").await; }
    }
    // Allaqachon o'chirilgan animelarning yetim izohlari bir marta tozalanadi (2026-10).
    if ok && config_get(env, "mig_orphan_comments").await.is_none() {
        let r = turso_batch(env, &[
            ("DELETE FROM comment_likes WHERE comment_id IN
               (SELECT id FROM comments_db WHERE anime_id NOT IN (SELECT id FROM anime_db))", vec![]),
            ("DELETE FROM reports_db WHERE kind='comment' AND target_id IN
               (SELECT id FROM comments_db WHERE anime_id NOT IN (SELECT id FROM anime_db))", vec![]),
            ("DELETE FROM comments_db WHERE anime_id NOT IN (SELECT id FROM anime_db)", vec![]),
        ]).await;
        if r.is_ok() { config_put(env, "mig_orphan_comments", "1").await; }
    }
    // Bo'limi o'chirilgan izohlar ham (yetim) bir marta tozalanadi.
    if ok && config_get(env, "mig_orphan_comments2").await.is_none() {
        let r = turso_batch(env, &[
            ("DELETE FROM comment_likes WHERE comment_id IN
               (SELECT c.id FROM comments_db c WHERE NOT EXISTS
                 (SELECT 1 FROM season_db s WHERE s.anime_id=c.anime_id AND s.season_id=c.season_id))", vec![]),
            ("DELETE FROM reports_db WHERE kind='comment' AND target_id IN
               (SELECT c.id FROM comments_db c WHERE NOT EXISTS
                 (SELECT 1 FROM season_db s WHERE s.anime_id=c.anime_id AND s.season_id=c.season_id))", vec![]),
            ("DELETE FROM comments_db WHERE NOT EXISTS
               (SELECT 1 FROM season_db s WHERE s.anime_id=comments_db.anime_id AND s.season_id=comments_db.season_id)", vec![]),
        ]).await;
        if r.is_ok() { config_put(env, "mig_orphan_comments2", "1").await; }
    }
    // Janrlar 10 tadan 20 tagacha (11-janr saqlanmasdi) (2026-10).
    if ok && config_get(env, "mig_janr_20").await.is_none() {
        for i in 11..=20 {
            let _ = turso_exec(env,
                &format!("ALTER TABLE season_janr ADD COLUMN janr_{i} TEXT"), vec![]).await;
        }
        config_put(env, "mig_janr_20", "1").await;
    }
    // Eski tizim qoldiqlari BIR MARTA tozalanadi (2026-11, foydalanuvchi talabi): fMP4 (endi hamma narsa worker/vd orqali) — jadval va 12 ustun,
    // yetim fayllar jadvali, eskirgan sozlama kalitlari, fayli yo'q (hech qachon yuklanmagan) yozishma xabarlari, muddati o'tgan kirish tokenlari.
    if ok && config_get(env, "mig_cleanup_2611").await.is_none() {
        let _ = turso_exec(env, "DROP TABLE IF EXISTS fmp4_jobs", vec![]).await;
        let _ = turso_exec(env, "DROP TABLE IF EXISTS orphan_files", vec![]).await;
        for q in QUALITIES {
            for col in ["url", "size", "key"] {
                // Ustun allaqachon yo'q bo'lsa xato beradi — e'tiborsiz.
                let _ = turso_exec(env, &format!("ALTER TABLE epizod_db DROP COLUMN fmp4_{col}_{q}"), vec![]).await;
            }
        }
        let r = turso_batch(env, &[
            (r"DELETE FROM app_config WHERE cfg_key IN ('mig_fmp4','fmp4_kicked_at','anibla_kicked_at','emoji_font_kicked_at','post_kicked_at','r2_kicked_at',
                'sess_at','sess_code','sess_phone','sess_pw','sess_state','sess_target')
                OR cfg_key LIKE 'dlv\_msg\_%' ESCAPE '\'", vec![]),
            ("DELETE FROM login_tokens WHERE expires_at<?", vec![TursoArg::int(now_ms())]),
        ]).await;
        // `vd_queue` jadvali kerak bo'lganda yaratiladi (`vd::ensure`). (Eski bir martalik "fayli yo'q yozishma xabarlarini o'chirish" olib tashlandi:
        // endi tayyor fayl ma'lumoti egasining qatorida turadi, navbat jadvaliga qarab o'chirish tayyor xabarlarni ham o'chirib yuborardi.)
        let chat_ok = vd::ensure(env).await.is_ok();
        if r.is_ok() && chat_ok { config_put(env, "mig_cleanup_2611", "1").await; }
    }
    // Anime qo'shilgan vaqt: yangi anime ro'yxatda eng tepaga chiqadi (2026-10).
    if ok && config_get(env, "mig_anime_created_at").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE anime_db ADD COLUMN created_at INTEGER DEFAULT 0", vec![]).await;
        config_put(env, "mig_anime_created_at", "1").await;
    }
    // Google bilan kirish (2026-11): `google_sub` — Google akkauntning o'zgarmas ID'si (`sub`), `email` — faqat hisobni tanish uchun.
    if ok && config_get(env, "mig_users_google").await.is_none() {
        let a = turso_exec(env, "ALTER TABLE users_db ADD COLUMN google_sub TEXT DEFAULT ''", vec![]).await.is_ok();
        let b = turso_exec(env, "ALTER TABLE users_db ADD COLUMN email TEXT DEFAULT ''", vec![]).await.is_ok();
        let c = turso_exec(env, "CREATE UNIQUE INDEX IF NOT EXISTS idx_users_gsub ON users_db(google_sub) WHERE google_sub <> ''", vec![]).await.is_ok();
        if a && b && c { config_put(env, "mig_users_google", "1").await; }
    }
    // Telegram username (faqat ko'rsatish uchun: "Accountlarim" ro'yxati). Kirishda o'zgargan bo'lsa yangilanadi.
    if ok && config_get(env, "mig_users_tgname").await.is_none() {
        if turso_exec(env, "ALTER TABLE users_db ADD COLUMN tg_username TEXT DEFAULT ''", vec![]).await.is_ok() {
            config_put(env, "mig_users_tgname", "1").await;
        }
    }
    // Anime -> tarjimon (2026-11): 0 — tarjimonsiz.
    if ok && config_get(env, "mig_anime_translator").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE anime_db ADD COLUMN translator_id INTEGER DEFAULT 0", vec![]).await;
        config_put(env, "mig_anime_translator", "1").await;
    }
    // Bir martalik (2026-11-15, foydalanuvchi talabi): tarjimonsiz animelar "Anibla.uz" tarjimoniga o'tkaziladi. Tarjimon topilmasa belgi qo'yilmaydi
    // (keyingi ishga tushishda qayta uriniladi). Yozuv `turso_exec` orqali ketadi, shuning uchun o'zgarish belgilari ham yangilanadi.
    if ok && config_get(env, "mig_unassigned_anibla").await.is_none() {
        if let Ok(r) = turso_exec(env, "SELECT id FROM translator_db WHERE LOWER(name) LIKE 'anibla%' ORDER BY id LIMIT 1", vec![]).await {
            if let Some(row) = first_row(&r) {
                let tid = jint(&row, "id");
                if tid > 0 {
                    let done = turso_exec(env,
                        "UPDATE anime_db SET translator_id=? WHERE COALESCE(translator_id,0)=0 OR translator_id NOT IN (SELECT id FROM translator_db)",
                        vec![TursoArg::int(tid)]).await.is_ok();
                    if done { config_put(env, "mig_unassigned_anibla", "1").await; }
                }
            }
        }
    }
    // Avto-kodlash: qismning asl (original) videosi (2026-09).
    if ok && config_get(env, "mig_origin_video").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE epizod_db ADD COLUMN origin_video TEXT DEFAULT ''", vec![]).await;
        config_put(env, "mig_origin_video", "1").await;
    }
    // Asl videoning ochish kaliti — Actions `tg_files` da topa olmasa
    // ham shu yerdan oladi (foydalanuvchi talabi).
    if ok && config_get(env, "mig_origin_key").await.is_none() {
        for sql in [
            "ALTER TABLE epizod_db ADD COLUMN origin_key TEXT DEFAULT ''",
            "ALTER TABLE encode_jobs ADD COLUMN origin_key TEXT DEFAULT ''",
        ] {
            let _ = turso_exec(env, sql, vec![]).await;
        }
        config_put(env, "mig_origin_key", "1").await;
    }
    // Video ombori (`vd`): fayl ma'lumoti (hajm, bo'laklar soni, kalit, Telegram `file_id` va xabar raqamlari) egasining jadvalida turadi
    // (1-qadam: faqat ustunlar qo'shiladi, hali hech narsa yozilmaydi/o'qilmaydi). Har ustun to'plami: `<ref>_vd_{size,chunks,key,ids,msgs}`.
    // Mavjud ustunlar qayta qo'shilmaydi (avval `pragma_table_info` o'qiladi), shu sabab qayta urinish xavfsiz.
    if ok && config_get(env, "mig_vd_owner_cols2").await.is_none() {
        let mut all_ok = true;
        for (table, refs) in vd::OWNER_REFS {
            let have: Vec<String> = match turso_exec(env, &format!("SELECT name FROM pragma_table_info('{table}')"), vec![]).await {
                Ok(r) => rows_of(&r).iter().filter_map(|x| x["name"].as_str().map(String::from)).collect(),
                Err(_) => { all_ok = false; continue }
            };
            if have.is_empty() { all_ok = false; continue }
            let sqls = vd::owner_alter_sqls(table, refs, &have);
            if sqls.is_empty() { continue }
            let stmts: Vec<(&str, Vec<TursoArg>)> = sqls.iter().map(|q| (q.as_str(), vec![])).collect();
            if turso_batch(env, &stmts).await.is_err() { all_ok = false }
        }
        if all_ok { config_put(env, "mig_vd_owner_cols2", "1").await; }
    }
    // `epizod_db` ustunlarini ixchamlash va tartiblash (2026-11-18, foydalanuvchi talabi): takroriy `q<sifat>_vd_name/size/key` olib tashlanadi, ustunlar
    // sifat bo'yicha ketma-ket turadi. SQLite'da ustun tartibi faqat jadvalni qayta qurish bilan o'zgaradi: yangisi yaratiladi, ma'lumot ko'chadi, SO'NG eskisi o'chadi
    // (ko'chirish xato bersa eski jadval TEGILMAYDI va keyingi ishga tushishda qayta uriniladi).
    if ok && config_get(env, "mig_epizod_cols_v3").await.is_none() {
        let have: Vec<String> = match turso_exec(env, "SELECT name FROM pragma_table_info('epizod_db')", vec![]).await {
            Ok(r) => rows_of(&r).iter().filter_map(|x| x["name"].as_str().map(String::from)).collect(),
            Err(_) => Vec::new(),
        };
        if have.is_empty() {
            // jadval hali yo'q (yangi baza) yoki o'qib bo'lmadi: yangi sxema yuqoridagi yaratishda keladi
        } else if !have.iter().any(|c| c == "q360_vd_name") {
            config_put(env, "mig_epizod_cols_v3", "1").await; // allaqachon yangi sxema
        } else {
            let copy: Vec<&str> = EPIZOD_COL_NAMES.iter().copied().filter(|c| have.iter().any(|h| h == c)).collect();
            let list = copy.join(",");
            let _ = turso_exec(env, "DROP TABLE IF EXISTS epizod_db_new", vec![]).await;
            let created = turso_exec(env, concat!("CREATE TABLE epizod_db_new (", epizod_cols!(), ")"), vec![]).await.is_ok();
            let copied = created && turso_exec(env, &format!("INSERT INTO epizod_db_new ({list}) SELECT {list} FROM epizod_db"), vec![]).await.is_ok();
            let n_old = turso_exec(env, "SELECT COUNT(*) AS n FROM epizod_db", vec![]).await.ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "n")).unwrap_or(-1);
            let n_new = turso_exec(env, "SELECT COUNT(*) AS n FROM epizod_db_new", vec![]).await.ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "n")).unwrap_or(-2);
            if copied && n_old >= 0 && n_old == n_new
                && turso_exec(env, "ALTER TABLE epizod_db RENAME TO epizod_db_old", vec![]).await.is_ok()
            {
                if turso_exec(env, "ALTER TABLE epizod_db_new RENAME TO epizod_db", vec![]).await.is_ok() {
                    let _ = turso_exec(env, "DROP TABLE IF EXISTS epizod_db_old", vec![]).await;
                    config_put(env, "mig_epizod_cols_v3", "1").await;
                } else {
                    let _ = turso_exec(env, "ALTER TABLE epizod_db_old RENAME TO epizod_db", vec![]).await; // orqaga: eski jadval qaytadi
                }
            }
        }
    }
    // Ovoz guruhi (`season_voice`): bo'limi o'chib ketgan a'zoliklar qolmasin.
    //
    // Ample'da `pragma foreign_keys=off` (`ample-rs/src/store.rs`) — ya'ni bazaning o'zi
    // "bog'langan bo'lim o'chdi" deb tozalamaydi. Shuning uchun o'chirish yo'llari (bo'lim,
    // anime, to'liq import) yonida bu yerda ham o'zini tozalash ishlaydi: o'lik havola
    // hech qachon qolmaydi.
    if ok && config_get(env, "mig_season_voice").await.is_none() {
        let _ = turso_exec(env,
            "DELETE FROM season_voice WHERE NOT EXISTS (SELECT 1 FROM season_db s WHERE s.anime_id=season_voice.anime_id AND s.season_id=season_voice.season_id)",
            vec![]).await;
        config_put(env, "mig_season_voice", "1").await;
    }
    // Kodlash jarayoni (qaysi sifat, necha foiz) — botning "Holat" xabari uchun.
    if ok && config_get(env, "mig_encode_progress").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE encode_jobs ADD COLUMN progress TEXT DEFAULT ''", vec![]).await;
        config_put(env, "mig_encode_progress", "1").await;
    }
    // Asl video balandligi navbat yozuvida (qaysi sifatlar kodlanishini sifat-workflow'lar shundan biladi).
    if ok && config_get(env, "mig_encode_srch").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE encode_jobs ADD COLUMN src_h INTEGER DEFAULT 0", vec![]).await;
        config_put(env, "mig_encode_srch", "1").await;
    }
    // Asl videoning hajmi va balandligi — sifatlar tayyor bo'lguncha
    // ilovada asl video ko'rsatiladi (`with_origin`).
    if ok && config_get(env, "mig_origin_meta").await.is_none() {
        for sql in [
            "ALTER TABLE epizod_db ADD COLUMN origin_size INTEGER DEFAULT 0",
            "ALTER TABLE epizod_db ADD COLUMN origin_height INTEGER DEFAULT 0",
        ] {
            let _ = turso_exec(env, sql, vec![]).await;
        }
        config_put(env, "mig_origin_meta", "1").await;
    }
    // Manga tarjima: qo'lda tarjima rejimi (2026-11) — ish rejimi, foydalanuvchi tarjimasi, pufakchalar koordinatalari.
    if ok && config_get(env, "mig_tr_manual").await.is_none() {
        for sql in [
            "ALTER TABLE tr_jobs ADD COLUMN mode TEXT DEFAULT ''",
            "ALTER TABLE tr_jobs ADD COLUMN manual TEXT DEFAULT ''",
            "ALTER TABLE tr_jobs ADD COLUMN boxes TEXT DEFAULT ''",
        ] {
            let _ = turso_exec(env, sql, vec![]).await;
        }
        config_put(env, "mig_tr_manual", "1").await;
    }
    // Manga tarjima: natija usuli (2026-11) — 'all' (hammasi bitta fayl) | 'each' (har fayl alohida).
    if ok && config_get(env, "mig_tr_out").await.is_none() {
        let _ = turso_exec(env, "ALTER TABLE tr_jobs ADD COLUMN out TEXT DEFAULT 'all'", vec![]).await;
        config_put(env, "mig_tr_out", "1").await;
    }
    // Kanal posti kollaji (2026-11): qism qatorida saqlash kanalidagi rasm `file_id` si.
    if ok && config_get(env, "mig_collage_cols").await.is_none() {
        for sql in [
            "ALTER TABLE epizod_db ADD COLUMN collage_file_id TEXT DEFAULT ''",
            "ALTER TABLE epizod_db ADD COLUMN collage_msg INTEGER DEFAULT 0",
            "ALTER TABLE epizod_db ADD COLUMN collage_key TEXT DEFAULT ''",
        ] {
            let _ = turso_exec(env, sql, vec![]).await;
        }
        config_put(env, "mig_collage_cols", "1").await;
    }
    // TOPILGAN XATO: `mig_collage_cols` `collage_key` qo'shilishidan OLDIN belgilangan edi — ustun yaratilmay qoldi, kollaj yozuvi saqlanmadi.
    if ok && config_get(env, "mig_collage_key").await.is_none() {
        let _ = turso_exec(env, "ALTER TABLE epizod_db ADD COLUMN collage_key TEXT DEFAULT ''", vec![]).await;
        config_put(env, "mig_collage_key", "1").await;
    }
    // Kollaj xabarlari `tg_files` da ham yozib qo'yiladi (qism o'chganda tozalash `collage_<a>_<s>_<e>.bin` nomi bilan ishlaydi): avvalgilari uchun to'ldirish.
    if ok && config_get(env, "mig_collage_tgfiles").await.is_none() {
        let _ = turso_exec(env,
            "INSERT INTO tg_files (file_name, msg_id, file_key)
             SELECT 'collage_' || anime_id || '_' || season_id || '_' || epizod_id || '.bin', collage_msg, ''
               FROM epizod_db WHERE COALESCE(collage_msg,0) > 0
             ON CONFLICT(file_name) DO UPDATE SET msg_id=excluded.msg_id", vec![]).await;
        config_put(env, "mig_collage_tgfiles", "1").await;
    }
    // Kanallarga obuna ruxsati endi telefonda emas, bazada (2026-10).
    if ok && config_get(env, "mig_chan_consent").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE users_db ADD COLUMN chan_consent INTEGER DEFAULT 0", vec![]).await;
        config_put(env, "mig_chan_consent", "1").await;
    }
    // Sozlama "Animelarni account holatiga qarab ko'rsatish" bazada saqlanadi (2026-12).
    if ok && config_get(env, "mig_acct_filter").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE users_db ADD COLUMN acct_filter INTEGER DEFAULT 0", vec![]).await;
        config_put(env, "mig_acct_filter", "1").await;
    }
    // Tomosha tarixi: SERVER vaqti (`srv_at`) — "faqat o'zgargan qatorlar"
    // (delta) uchun. `updated_at` ilova soatidan keladi, unga tayanib
    // bo'lmaydi. Indekslar: delta (`user_id, srv_at`) va statistikadagi
    // qismlar sahifasi (`user_id, updated_at`) — ikkinchisisiz har sahifa
    // foydalanuvchining BUTUN tarixini saralab o'qirdi (hisobot: 2 so'rovda
    // 630 qator).
    if ok && config_get(env, "mig_hist_srv_at").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE watch_history_db ADD COLUMN srv_at INTEGER DEFAULT 0", vec![]).await;
        let _ = turso_exec(env,
            "CREATE INDEX IF NOT EXISTS idx_history_srv ON watch_history_db(user_id, srv_at)", vec![]).await;
        let _ = turso_exec(env,
            "CREATE INDEX IF NOT EXISTS idx_history_upd ON watch_history_db(user_id, updated_at DESC)", vec![]).await;
        config_put(env, "mig_hist_srv_at", "1").await;
    }
    // Tomosha tarixi kadri (2026-12): foydalanuvchi to'xtagan joydagi kadr shifrlanib kanalga yuklanadi (`frame_<id>_<vaqt>.jpg`, `/api/vd/small`).
    // `thumb_file` — fayl nomi (kalit `vd` jadvalida), `thumb_ms` — kadr qaysi millisekunddan olingan, `thumb_src` — qaysi video fayldan (manba).
    // Yangi o'rnatilgan ilova tayyor kadrni yuklab oladi, yo'q bo'lsa videodan yasab yuklaydi.
    if ok && config_get(env, "mig_hist_thumb").await.is_none() {
        for sql in [
            "ALTER TABLE watch_history_db ADD COLUMN thumb_file TEXT DEFAULT ''",
            "ALTER TABLE watch_history_db ADD COLUMN thumb_ms INTEGER DEFAULT 0",
            "ALTER TABLE watch_history_db ADD COLUMN thumb_src TEXT DEFAULT ''",
        ] {
            let _ = turso_exec(env, sql, vec![]).await;
        }
        config_put(env, "mig_hist_thumb", "1").await;
    }
    // Kadrning Telegram `file_id` si (kanaldagi hujjat; `vd_queue.chunk_ids` ning birinchisi) — qism qatorida ham saqlanadi (foydalanuvchi talabi).
    if ok && config_get(env, "mig_hist_thumb_tg").await.is_none() {
        let _ = turso_exec(env, "ALTER TABLE watch_history_db ADD COLUMN thumb_tg_id TEXT DEFAULT ''", vec![]).await;
        config_put(env, "mig_hist_thumb_tg", "1").await;
    }

    // Anibla'dan to'g'ridan-to'g'ri ilovaga qism (`anibla.rs`, "Anibla orqali"):
    // `target` — "anime/bo'lim" (yangi qism) yoki "anime/bo'lim/raqam" (almashtirish).
    if ok && config_get(env, "mig_anibla_target").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE anibla_jobs ADD COLUMN target TEXT DEFAULT ''", vec![]).await;
        config_put(env, "mig_anibla_target", "1").await;
    }

    // "Anibla'dan post" (`postbot.rs`): post videosi saytdan olinadi — `src` (anibla manbasi JSON).
    if ok && config_get(env, "mig_post_src").await.is_none() {
        let _ = turso_exec(env,
            "ALTER TABLE post_jobs ADD COLUMN src TEXT DEFAULT ''", vec![]).await;
        config_put(env, "mig_post_src", "1").await;
    }

    // Bo'limga davlat va rejissyor (admin "Bo'lim qo'shish/tahrirlash" oynasi).
    if ok && config_get(env, "mig_season_davlat").await.is_none() {
        let _ = turso_exec(env, "ALTER TABLE season_db ADD COLUMN davlat TEXT DEFAULT ''", vec![]).await;
        let _ = turso_exec(env, "ALTER TABLE season_db ADD COLUMN rejissyor TEXT DEFAULT ''", vec![]).await;
        config_put(env, "mig_season_davlat", "1").await;
    }

    ok
}

// ═══════════════════════════════════════════════════════════════
//  VAQT — TOSHKENT (UTC+5)
// ═══════════════════════════════════════════════════════════════
//
// Statistika chelaklari AYNAN shu funksiyalar bilan belgilanadi.
// Ularni o'zgartirmang: eski qatorlar boshqa mintaqada yozilgan
// bo'lsa, hisob siljib ketadi.

const UTC5_OFFSET_MS: i64 = 5 * 3600 * 1000;

/// Unix ms -> "YYYY-MM-DD" (Toshkent vaqti bo'yicha).
fn day_key(ms: i64) -> String {
    let (y, m, d, _, _) = ymdhm(ms + UTC5_OFFSET_MS);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Unix ms -> "YYYY-MM-DDTHH" (Toshkent vaqti bo'yicha).
fn hour_key(ms: i64) -> String {
    let (y, m, d, h, _) = ymdhm(ms + UTC5_OFFSET_MS);
    format!("{y:04}-{m:02}-{d:02}T{h:02}")
}

/// Unix ms (allaqachon siljitilgan) -> (yil, oy, kun, soat, daqiqa).
///
/// Tashqi kutubxonasiz: WASM hajmi ortmasin. Sanani hisoblash
/// "fuqarolik kalendaridan kunlar" algoritmi (Howard Hinnant).
fn ymdhm(ms: i64) -> (i64, i64, i64, i64, i64) {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (h, mi) = (rem / 3600, (rem % 3600) / 60);

    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d, h, mi)
}

async fn next_anime_id(env: &Env) -> Result<i64> {
    let res = turso_exec(env, "SELECT COALESCE(MAX(id), 0) AS max_id FROM anime_db", vec![]).await?;
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() { return Ok(1); }
    Ok(row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![]))["max_id"].as_i64().unwrap_or(0) + 1)
}

async fn next_epizod_id(env: &Env) -> Result<i64> {
    let res = turso_exec(env, "SELECT COALESCE(MAX(epizod_id), 0) AS max_id FROM epizod_db", vec![]).await?;
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() { return Ok(1); }
    Ok(row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![]))["max_id"].as_i64().unwrap_or(0) + 1)
}

// ── B2 ─────────────────────────────────────────────────────────

fn b64(input: &str) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b = input.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        let b0 = b[i] as u32;
        let b1 = if i+1 < b.len() { b[i+1] as u32 } else { 0 };
        let b2 = if i+2 < b.len() { b[i+2] as u32 } else { 0 };
        out.push(T[((b0>>2)&63) as usize] as char);
        out.push(T[(((b0<<4)|(b1>>4))&63) as usize] as char);
        out.push(if i+1 < b.len() { T[(((b1<<2)|(b2>>6))&63) as usize] as char } else { '=' });
        out.push(if i+2 < b.len() { T[(b2&63) as usize] as char } else { '=' });
        i += 3;
    }
    out
}

/// B2 avtorizatsiya tokeni 24 soat amal qiladi, shu sabab u
/// Cloudflare keshida 12 soatga saqlanadi.
///
/// NEGA: har bir kesh-miss uchun B2'ga alohida `b2_authorize_account`
/// so'rovi ketardi. Bu ham qo'shimcha kechikish (har bir bo'lak uchun
/// +1 tashqi so'rov), ham B2 tomonidagi keraksiz tranzaksiya edi.
/// Endi token bir marta olinadi va 12 soat davomida hamma so'rovlar
/// uni baham ko'radi.
const AUTH_CACHE_SECONDS: u64 = 12 * 60 * 60;

async fn b2_auth(env: &Env) -> Result<Value> {
    let cache = Cache::default();
    let key = Request::new("https://fulutter-chunk-cache.internal/_b2auth", Method::Get)?;
    if let Some(mut cached) = cache.get(&key, false).await? {
        if let Ok(v) = cached.json::<Value>().await {
            if v["authorizationToken"].is_string() {
                return Ok(v);
            }
        }
    }
    let fresh = b2_auth_fetch(env).await?;
    if let Ok(mut to_cache) = Response::from_json(&fresh) {
        let h = to_cache.headers_mut();
        let _ = h.set("Cache-Control", &format!("public, max-age={AUTH_CACHE_SECONDS}"));
        let _ = cache.put(&key, to_cache).await;
    }
    Ok(fresh)
}

async fn b2_auth_fetch(env: &Env) -> Result<Value> {
    let cred = b64(&format!("{}:{}", env.secret("B2_KEY_ID")?, env.secret("B2_APPLICATION_KEY")?));
    let mut h = Headers::new();
    h.set("Authorization", &format!("Basic {cred}"))?;
    let req = Request::new_with_init(
        "https://api.backblazeb2.com/b2api/v3/b2_authorize_account",
        RequestInit::new().with_method(Method::Get).with_headers(h),
    )?;
    let mut r = Fetch::Request(req).send().await?;
    let d: Value = r.json().await?;
    if r.status_code() != 200 {
        return Err(Error::RustError(format!("B2 auth xato: {}",
            d["message"].as_str().unwrap_or("unknown"))));
    }
    Ok(d)
}

/// ── B2 OMBORI (BUCKET) NOMI ───────────────────────────────────
///
/// DIQQAT: bu ilovaning nomi EMAS — Backblaze B2'dagi HAQIQIY
/// ombor nomi. Foydalanuvchi B2 panelida `arumedia` nomli yangi,
/// BO'SH ombor yaratdi (2026-09-15) va shu yerga o'tildi.
///
/// ⚠️ Eski omboridagi fayllar (agar bo'lsa) bu yangi
/// omborda YO'Q. Baza ilgari tozalangani uchun bu muammo emas:
/// yangi yuklangan har bir fayl to'g'ridan-to'g'ri shu omborga
/// tushadi.
///
/// Omborni kelajakda yana almashtirish tartibi:
///   1. B2 panelida yangi ombor yaratib fayllar ko'chiriladi
///      (B2 mavjud omborni qayta nomlashga ruxsat bermaydi);
///   2. shu yerdagi qiymat almashtiriladi;
///   3. worker qayta deploy qilinadi.
const B2_BUCKET: &str = "arumedia";

async fn b2_bucket_id(api_url: &str, auth_token: &str, account_id: &str) -> Result<String> {
    let mut h = Headers::new();
    h.set("Authorization", auth_token)?;
    let req = Request::new_with_init(
        &format!("{api_url}/b2api/v3/b2_list_buckets\
             ?accountId={account_id}&bucketName={B2_BUCKET}"),
        RequestInit::new().with_method(Method::Get).with_headers(h),
    )?;
    let mut r = Fetch::Request(req).send().await?;
    let d: Value = r.json().await?;
    if r.status_code() != 200 {
        return Err(Error::RustError(format!("B2 list_buckets xato: {}",
            d["message"].as_str().unwrap_or("unknown"))));
    }
    let bid = d["buckets"][0]["bucketId"].as_str().unwrap_or("").to_string();
    if bid.is_empty() {
        return Err(Error::RustError(format!("B2 bucket '{B2_BUCKET}' topilmadi")));
    }
    Ok(bid)
}

async fn b2_get_upload_url(env: &Env) -> Result<Value> {
    let auth = b2_auth(env).await?;
    let api_url = auth["apiInfo"]["storageApi"]["apiUrl"].as_str().unwrap_or("").to_string();
    let token = auth["authorizationToken"].as_str().unwrap_or("").to_string();
    let acct = auth["accountId"].as_str().unwrap_or("").to_string();
    let bucket_id = b2_bucket_id(&api_url, &token, &acct).await?;
    let mut h = Headers::new();
    h.set("Authorization", &token)?;
    h.set("Content-Type", "application/json")?;
    let req = Request::new_with_init(
        &format!("{api_url}/b2api/v3/b2_get_upload_url"),
        RequestInit::new().with_method(Method::Post).with_headers(h)
            .with_body(Some(json!({"bucketId": bucket_id}).to_string().into())),
    )?;
    let mut r = Fetch::Request(req).send().await?;
    let d: Value = r.json().await?;
    if r.status_code() != 200 || d["uploadUrl"].is_null() {
        return Err(Error::RustError(format!("B2 upload URL xato: {}",
            d["message"].as_str().unwrap_or("uploadUrl topilmadi"))));
    }
    Ok(d)
}

// ── SO'RALGAN ORALIQNI KESHLASH TIZIMI ────────────────────────
//
// Video fayllar Cloudflare Cache API'da MIJOZ SO'RAGAN oraliqlar
// bo'yicha saqlanadi: ilova har doim aniq 4 MiB'lik, tekislangan
// "guruh" so'raydi, shu sabab kesh kalitlari barqaror va qayta
// ishlatiladi. Oraliq birinchi so'ralganda B2'dan BIR MARTA
// olinadi, mijozga darhol beriladi va fon'da (`wait_until`) keshga
// yoziladi (1000 kunga). Keyingi barcha so'rovlar — boshqa
// foydalanuvchilardan ham — B2'ga umuman chiqmasdan Cloudflare
// chekkasidan xizmat qiladi.
//
// Xotira: bir so'rovda eng ko'pi 8 MB (RANGE_MAX) — worker'ning
// 128 MB chegarasidan uzoq. Fayl 166 MB bo'lsin, 10 GB bo'lsin,
// xotira sarfi bir xil.
//
// ── B2 XARAJATI ──────────────────────────────────────────────
// B2'da har bir yuklab olish so'rovi "Class B" tranzaksiya, ya'ni
// pul. Ilova bo'laklarni 4 tadan guruh qilib so'ragani uchun
// 166 MB'lik video B2'ga ATIGI ~42 ta so'rov qiladi (bo'lakma-bo'lak
// bo'lganda 166 ta bo'lardi). Ustiga bu so'rovlar FAQAT keshda
// bo'lmagan oraliqlar uchun ketadi — bir marta keshga tushgach,
// o'sha oraliq 1000 kun davomida barcha foydalanuvchilarga
// Cloudflare chekkasidan, B2'ga umuman chiqmasdan xizmat qiladi.
//
// ✅ NIMA TUZATILDI (yuklab olish 0.2-0.5 MB/s da sudralardi):
//
// Avval fayl 450 MB'lik "virtual oynalarga" bo'linar va kesh bo'sh
// bo'lganda worker fon'da butun oynani B2'dan tortib keshga
// yozishga urinardi ("isitish"). BIRINCHI yuklab olishda bu sof
// zarar edi: har bir bayt baribir bir marta so'raladi, isitish esa
// AYNAN o'sha baytlarni ikkinchi marta B2'dan tortib, mijozning 12
// ta parallel so'rovi bilan bir xil kanalni bo'lishardi. Ustiga
// 450 MB'lik isitish ko'pincha tugamasdan uzilar, "isitish
// belgisi" esa 30 daqiqa qayta urinishni bloklardi — natijada
// yarim soat davomida har bir so'rov B2'ga borardi.
//
// Endi isitish umuman yo'q: B2'dan har bir bayt ATIGI BIR MARTA
// olinadi va mijozning barcha oqimlari to'liq tezlikda ishlaydi.
//
// Diagnostika uchun har bir javobda `X-Cache: HIT|MISS` sarlavhasi
// bo'ladi.

/// Range'siz (butunlay) keshlanadigan eng katta fayl — rasmlar uchun.
const FULL_CACHE_MAX: u64 = 12 * 1024 * 1024; // 12 MiB
const CHUNK_CACHE_SECONDS: u64 = 1000 * 24 * 60 * 60; // 1000 kun

/// ── MIJOZ (TELEFON) KESHI ─────────────────────────────────────
///
/// TOPILGAN XATO (foydalanuvchi: "anime posteri diskda saqlanishi
/// kerak edi, lekin har safar ilovaga kirganda qayta yuklanyapti").
///
/// Sabab: javobda `max-age=86400` turardi — ya'ni BIR KUN. Ertasi
/// kuni `cached_network_image` faylni "eskirgan" deb bilib, uni
/// qaytadan yuklab olardi. Ustiga `ETag` ham yo'q edi, shu sabab
/// "o'zgarmagan" degan arzon javob ham chiqmasdi — har safar
/// to'liq rasm.
///
/// B2'dagi fayl nomi HECH QACHON qayta ishlatilmaydi (poster
/// almashtirilsa YANGI nom yoziladi va eskisi o'chiriladi), ya'ni
/// bitta nom = bitta o'zgarmas mazmun. Shuning uchun `immutable`
/// to'g'ri va xavfsiz: telefon faylni bir marta yuklab oladi va
/// boshqa so'ramaydi.
///
/// Muddat — 1000 kun, Cloudflare keshidagi bilan bir xil
/// (`CHUNK_CACHE_SECONDS`, foydalanuvchi talabi).
const CLIENT_CACHE: &str = "public, max-age=86400000, immutable";

/// "bytes=START-END?" ni (start, end_yoki_None) ga ajratadi.
fn parse_range(range: &str) -> Option<(u64, Option<u64>)> {
    let r = range.strip_prefix("bytes=")?;
    let mut parts = r.splitn(2, '-');
    let start: u64 = parts.next()?.trim().parse().ok()?;
    let end_str = parts.next().unwrap_or("").trim();
    let end = if end_str.is_empty() { None } else { end_str.parse().ok() };
    Some((start, end))
}

/// "bytes X-Y/Z" formatidagi Content-Range headerini (start, end, total) ga ajratadi.
fn parse_content_range(cr: &str) -> Option<(u64, u64, u64)> {
    let rest = cr.strip_prefix("bytes ")?;
    let (range_part, total_part) = rest.split_once('/')?;
    let (start_s, end_s) = range_part.split_once('-')?;
    let start: u64 = start_s.trim().parse().ok()?;
    let end: u64 = end_s.trim().parse().ok()?;
    let total: u64 = total_part.trim().parse().ok()?;
    Some((start, end, total))
}

/// B2 yuklab olish manzili va tokeni (fon vazifasiga uzatish uchun).
struct B2Access {
    dl_url: String,
    token: String,
}

async fn b2_access(env: &Env) -> Result<B2Access> {
    let auth = b2_auth(env).await?;
    Ok(B2Access {
        dl_url: auth["apiInfo"]["storageApi"]["downloadUrl"]
            .as_str()
            .unwrap_or("")
            .to_string(),
        token: auth["authorizationToken"].as_str().unwrap_or("").to_string(),
    })
}

fn b2_range_request(acc: &B2Access, file_name: &str, start: u64, end: u64) -> Result<Request> {
    let mut h = Headers::new();
    h.set("Authorization", &acc.token)?;
    h.set("Range", &format!("bytes={start}-{end}"))?;
    Request::new_with_init(
        &format!("{}/file/{B2_BUCKET}/{file_name}", acc.dl_url),
        RequestInit::new().with_method(Method::Get).with_headers(h),
    )
}

/// B2'dan berilgan ABSOLYUT byte oralig'ini o'qiydi.
/// Qaytaradi: (B2 javobi, faylning umumiy hajmi).
async fn b2_fetch_range(env: &Env, file_name: &str, start: u64, end: u64) -> Result<Option<(Response, u64)>> {
    let acc = b2_access(env).await?;
    let req = b2_range_request(&acc, file_name, start, end)?;
    let b2_resp = Fetch::Request(req).send().await?;
    let status = b2_resp.status_code();
    // TOPILGAN XATO (500 INTERNAL SERVER ERROR): fayl B2'da YO'Q bo'lsa
    // (masalan posterlar endi `vd` omborida, B2'da eskirgan nusxasi
    // o'chirilgan) B2 404 qaytarardi va bu xato sifatida yuqoriga
    // chiqib, ilovaga 500 borardi. Ilova esa "vd"dan chiqmay qolganda
    // ana shu buzilgan fallback'ga tushardi. Endi 404 — TOZA 404.
    if status == 404 {
        return Ok(None);
    }
    if status != 200 && status != 206 {
        return Err(Error::RustError(format!("B2 range xato: {status}")));
    }
    let cr = b2_resp.headers().get("Content-Range")?.unwrap_or_default();
    let total = parse_content_range(&cr).map(|(_, _, t)| t).unwrap_or(0);
    Ok(Some((b2_resp, total)))
}

/// ── YOZISHMADAGI RASM/VIDEO/OVOZ ─────────────────────────────
///
/// TALAB (foydalanuvchi): "chatda yuborilgan video ham surat ham
/// keshga saqlanishi kerak va keshdan olinishi kerak — video
/// CLOUDFLARE keshida saqlanishi kerak, telefon keshida emas".
///
/// ── QANDAY ISHLAYDI ─────────────────────────────────────────
///
/// Fayl BIR MARTA B2'dan olinib, BUTUNLAY Cloudflare keshiga
/// ko'chiriladi (anime qismlari uchun yozilgan `b2_warm` shu
/// ishni qiladi). Shundan keyin har qanday so'rov — to'liq
/// bo'ladimi, oraliq bo'ladimi — AYNAN o'sha kesh yozuvidan
/// kesib beriladi va B2'ga umuman chiqilmaydi.
///
/// Ya'ni:
///   * birinchi ochish  — B2'dan bir marta (pulli);
///   * keyingi hammasi  — Cloudflare keshidan (tekin va tez).
///
/// ── NEGA `/api/image/...` YARAMADI ──────────────────────────
///
/// U yo'l bir so'rovda eng ko'pi 8 MiB beradi, chunki baytlar
/// worker xotirasiga yig'iladi. ExoPlayer esa javobda E'LON
/// QILINGAN uzunlikni faylning qolgan qismi deb biladi — 20 MB
/// lik videoni 8 MB deb o'ylab, MP4'ning oxiridagi
/// ko'rsatkichlarga (`moov`) yetib bormay, xato berardi.
///
/// Bu yerda esa oraliq HECH QACHON qisqartirilmaydi: kesh
/// yozuvidan kesish Cloudflare'ning O'ZIDA bo'ladi va baytlar
/// oqim bilan o'tadi.
///
/// ── NEGA `/api/play/...` EMAS ───────────────────────────────
///
/// U faqat oldindan isitilgan oynadan beradi va isitilmagan
/// bo'lsa 503 qaytaradi — ilova o'zi isitishi kerak. Anime
/// qismlari uchun bu to'g'ri (ular gigabaytlik). Yozishmadagi
/// kichik fayl uchun esa ortiqcha: bu yer keraklisini O'ZI
/// isitadi va darhol beradi.
async fn b2_media(
    env: &Env,
    file_name: &str,
    range: Option<String>,
) -> Result<Response> {
    // 1) Keshda bormi — darhol beramiz.
    if let Some(r) = media_from_cache(file_name, range.as_deref()).await? {
        return Ok(r);
    }

    // ── FAQAT KESHDAN ───────────────────────────────────────────
    //
    // TALAB (foydalanuvchi): "faqatgina keshdan uzatilsin, B2'ga
    // ortiqcha so'rov yuborilmasin".
    //
    // B2'ga murojaat FAQAT bitta joyda — isitishda (`b2_warm`):
    // fayl bir marta keshga ko'chiriladi, keyin hamma narsa
    // keshdan. Boshqa birov allaqachon isitayotgan bo'lsa,
    // `b2_warm` o'sha isitish tugashini KUTADI (B2'ga qayta
    // chiqmaydi).
    //
    // Katta faylda isitish uzoq davom etishi mumkin — shu sabab
    // yadrodagi kadr yasovchi bu so'rovni uzoq kutadi
    // (`THUMB_NET_TIMEOUT`), aks holda ulanish uzilib isitish
    // ham to'xtardi.
    let _ = b2_warm(env, file_name, 0, false).await;
    if let Some(r) = media_from_cache(file_name, range.as_deref()).await? {
        return Ok(r);
    }
    // Keshga tushmadi — B2'dan to'g'ridan-to'g'ri BERILMAYDI.
    // Mijoz keyinroq qayta urinadi.
    let mut r = Response::error("Fayl keshga tayyorlanmoqda", 503)?;
    set_cors(&mut r);
    r.headers_mut().set("Retry-After", "5")?;
    r.headers_mut().set("Cache-Control", "no-store")?;
    Ok(r)
}

/// Kesh yozuvidan (butun fayl) so'ralgan qismni kesib beradi.
///
/// `None` qaytsa — keshda yo'q yoki yaroqsiz.
async fn media_from_cache(
    file_name: &str,
    range: Option<&str>,
) -> Result<Option<Response>> {
    let lookup_h = Headers::new();
    if let Some(r) = range {
        lookup_h.set("Range", r)?;
    }
    let lookup = Request::new_with_init(
        &warm_window_url(file_name, 0),
        RequestInit::new().with_method(Method::Get).with_headers(lookup_h),
    )?;
    let Some(hit) = Cache::default().get(&lookup, false).await? else {
        return Ok(None);
    };
    let status = hit.status_code();
    // Oraliq so'ralgan bo'lsa FAQAT 206 yaraydi: 200 kelsa oraliq
    // kesilmagan va butun faylni oraliq o'rniga yuborish xato
    // bo'lardi.
    if range.is_some() && status != 206 {
        return Ok(None);
    }
    let ct = hit
        .headers()
        .get("Content-Type")?
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let total = hit
        .headers()
        .get("X-Total-Size")?
        .and_then(|t| t.parse::<u64>().ok())
        .unwrap_or(0);
    if total == 0 {
        return Ok(None);
    }

    // Nechta bayt qaytyapti va qaysi oraliq.
    let (start, end) = match hit
        .headers()
        .get("Content-Range")?
        .and_then(|c| parse_content_range(&c))
    {
        Some((s, e, _)) => (s, e),
        None => (0, total - 1),
    };
    let len = end.saturating_sub(start) + 1;
    let src = match hit.body() {
        ResponseBody::Stream(rs) => rs.clone(),
        _ => return Ok(None),
    };
    // Uzunlik OLDINDAN e'lon qilinadi — aks holda javob jimgina
    // uzilib, pleyer faylni kalta deb o'ylardi.
    let readable = fixed_length_stream(&src, len)?;
    let mut resp = Response::from_body(ResponseBody::Stream(readable))?
        .with_status(if range.is_some() { 206 } else { 200 });
    set_cors(&mut resp);
    {
        let h = resp.headers_mut();
        h.set("Content-Type", &ct)?;
        h.set("Accept-Ranges", "bytes")?;
        h.set("Cache-Control", CLIENT_CACHE)?;
        h.set("Content-Length", &len.to_string())?;
        if range.is_some() {
            h.set("Content-Range", &format!("bytes {start}-{end}/{total}"))?;
        }
        h.set("X-Cache", "HIT-MEDIA")?;
    }
    Ok(Some(resp))
}

fn cache_key_url(file_name: &str, suffix: &str) -> String {
    format!("https://fulutter-chunk-cache.internal/{file_name}/{suffix}")
}


/// B2 proxy. Range bor-yo'qligiga qarab ikki yo'ldan biri tanlanadi.
async fn b2_proxy(
    env: &Env,
    ctx: &Context,
    file_name: &str,
    range: Option<String>,
) -> Result<Response> {
    match range.as_deref().and_then(parse_range) {
        Some((start, end_opt)) => b2_proxy_range(env, ctx, file_name, start, end_opt).await,
        None => b2_proxy_full(env, file_name).await,
    }
}

/// ── ISITISH OYNASI: BITTA KESH YOZUVI ─────────────────────────
///
/// Butun fayl (yoki uning 480 MB'lik bo'lagi) BITTA kesh yozuviga
/// yoziladi. Shundan keyin ilova so'raydigan har qanday oraliq
/// AYNAN SHU yozuvdan, Cloudflare chekkasidan kesib beriladi va
/// B2'ga umuman chiqilmaydi.
///
/// NEGA AYNAN 480 MB:
///   * kesh yozuvi qancha KATTA bo'lsa, bitta faylni to'liq
///     qoplash uchun shuncha KAM isitish so'rovi kerak, ya'ni B2
///     tranzaksiyalari shuncha kam;
///   * Cloudflare Cache API'ning eng katta obyekt chegarasi
///     512 MB — 480 bilan 32 MB zaxira qoladi;
///   * 480 MiB aynan 4 MiB'ga karrali (480 / 4 = 120), shu sabab
///     ilovaning 4 MiB'lik guruhlari oyna chegarasini HECH QACHON
///     kesib o'tmaydi.
const WARM_WINDOW: u64 = 480 * 1024 * 1024;

/// Isitish belgisi shu muddat yashaydi — bir vaqtda bitta oyna
/// uchun faqat BITTA isitish ketishini ta'minlaydi.
///
/// AVVAL 15 DAQIQA EDI va bu xato edi: isitish o'rtada uzilib
/// qolsa (tarmoq uzildi, ilova yopildi), belgi yana 15 daqiqa
/// turar va SHU DAVOMIDA qayta isitish umuman boshlanmasdi —
/// kesh esa bo'sh qolaverardi. Endi 2 daqiqa: uzilgan isitish
/// tezda qayta boshlanadi. Bitta isitishning o'zi (480 MiB)
/// odatda 10-30 soniyada tugaydi, ya'ni 2 daqiqa yetarli
/// zaxira.
const WARM_MARKER_SECONDS: u64 = 120;

/// Boshqa birov isitayotganda kutish qadami va qadamlar soni.
///
/// ── NEGA 110 SONIYA (avval 60 edi) ────────────────────────────
///
/// Bir vaqtda minglab foydalanuvchi bitta yangi qismni ochsa,
/// birinchisi "isitish belgisi"ni qo'yadi va oynani keshga
/// ko'chiradi; qolganlari esa kutadi. Kutish belgining muddatidan
/// (`WARM_MARKER_SECONDS` = 120 s) QISQA bo'lsa, kutayotganlar
/// vaqtidan oldin taslim bo'lib, O'ZLARI ham isitishni boshlab
/// yuborardi — ya'ni bitta oyna B2'dan bir necha marta o'qilardi
/// (bu esa to'g'ridan-to'g'ri pul).
///
/// 110 soniya belgining muddatidan bir oz qisqa: hali tirik
/// isitish har doim kutib olinadi, o'lib qolgani esa (belgi
/// muddati o'tgach) qaytadan boshlanadi.
const WARM_WAIT_STEP_MS: u64 = 1000;
const WARM_WAIT_TICKS: u32 = 110;

/// Keshga yozilgandan keyin uni o'qib tasdiqlash urinishlari.
/// Yozuv chekkada ko'rinishi uchun ba'zan bir-ikki soniya kerak.
const WARM_VERIFY_TICKS: u32 = 5;

fn warm_marker_url(file_name: &str, widx: u64) -> String {
    cache_key_url(file_name, &format!("warm{widx}"))
}

fn warm_window_url(file_name: &str, widx: u64) -> String {
    cache_key_url(file_name, &format!("w{widx}"))
}

/// Oyna keshda bo'lsa — faylning umumiy hajmini qaytaradi.
/// Bitta bayt so'raladi, ya'ni tekshiruv juda arzon.
async fn warm_window_total(file_name: &str, widx: u64) -> Option<u64> {
    let mut h = Headers::new();
    h.set("Range", "bytes=0-0").ok()?;
    let probe = Request::new_with_init(
        &warm_window_url(file_name, widx),
        RequestInit::new().with_method(Method::Get).with_headers(h),
    )
    .ok()?;
    let hit = Cache::default().get(&probe, false).await.ok()??;
    let total = hit
        .headers()
        .get("X-Total-Size")
        .ok()
        .flatten()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    Some(total)
}

/// ── UZUNLIGI MA'LUM OQIM (FixedLengthStream) ────────────────────
///
/// MUAMMO: Cloudflare keshidagi yozuvdan ORALIQ kesib olish (206)
/// faqat yozuvning UZUNLIGI ma'lum bo'lsagina ishlaydi. Oqim bilan
/// uzatilayotgan javobga esa `Content-Length` sarlavhasini qo'lda
/// yozib bo'lmaydi — runtime uni tashlab yuboradi (o'lchab
/// tekshirildi: yozib ko'rildi, kesh baribir 200 qaytardi).
///
/// YECHIM: Cloudflare aynan shu holat uchun `FixedLengthStream`
/// beradi — bu uzunligi OLDINDAN e'lon qilingan quvur. Undan
/// o'tgan javobga runtime `Content-Length`ni O'ZI qo'yadi va
/// xotiraga hech narsa yig'ilmaydi.
///
/// Baytlar quvurdan fon'da oqadi (`pipeTo` kutilmaydi) — biz esa
/// o'qish tomonini (readable) javob tanasi sifatida beramiz.
/// `FixedLengthStream` obyektini yaratadi va (readable, writable)
/// juftligini qaytaradi.
///
/// `fixed_length_stream` bundan faqat `readable` tomonini oladi;
/// bir nechta manbani KETMA-KET bitta javobga ulash uchun esa
/// `writable` ham kerak bo'ladi (`stitched_window_stream`ga qarang).
fn fixed_length_pipe(
    len: u64,
) -> Result<(web_sys::ReadableStream, web_sys::WritableStream)> {
    use worker::wasm_bindgen::{JsCast, JsValue};

    let global = js_sys::global();
    let ctor = js_sys::Reflect::get(&global, &JsValue::from_str("FixedLengthStream"))
        .map_err(|_| Error::RustError("FixedLengthStream topilmadi".into()))?;
    let ctor: js_sys::Function = ctor
        .dyn_into()
        .map_err(|_| Error::RustError("FixedLengthStream funksiya emas".into()))?;
    let args = js_sys::Array::new();
    args.push(&JsValue::from_f64(len as f64));
    let obj = js_sys::Reflect::construct(&ctor, &args)
        .map_err(|_| Error::RustError("FixedLengthStream yaratilmadi".into()))?;
    let readable = js_sys::Reflect::get(&obj, &JsValue::from_str("readable"))
        .map_err(|_| Error::RustError("readable yo'q".into()))?
        .dyn_into::<web_sys::ReadableStream>()
        .map_err(|_| Error::RustError("readable noto'g'ri turda".into()))?;
    let writable = js_sys::Reflect::get(&obj, &JsValue::from_str("writable"))
        .map_err(|_| Error::RustError("writable yo'q".into()))?
        .dyn_into::<web_sys::WritableStream>()
        .map_err(|_| Error::RustError("writable noto'g'ri turda".into()))?;
    Ok((readable, writable))
}

fn fixed_length_stream(
    src: &web_sys::ReadableStream,
    len: u64,
) -> Result<web_sys::ReadableStream> {
    use worker::wasm_bindgen::{JsCast, JsValue};

    let global = js_sys::global();
    let ctor = js_sys::Reflect::get(&global, &JsValue::from_str("FixedLengthStream"))
        .map_err(|_| Error::RustError("FixedLengthStream topilmadi".into()))?;
    let ctor: js_sys::Function = ctor
        .dyn_into()
        .map_err(|_| Error::RustError("FixedLengthStream funksiya emas".into()))?;
    let args = js_sys::Array::new();
    args.push(&JsValue::from_f64(len as f64));
    let obj = js_sys::Reflect::construct(&ctor, &args)
        .map_err(|_| Error::RustError("FixedLengthStream yaratilmadi".into()))?;
    let readable = js_sys::Reflect::get(&obj, &JsValue::from_str("readable"))
        .map_err(|_| Error::RustError("readable yo'q".into()))?;
    let writable = js_sys::Reflect::get(&obj, &JsValue::from_str("writable"))
        .map_err(|_| Error::RustError("writable yo'q".into()))?;

    // `pipeTo` dinamik chaqiriladi (WritableStream turi web-sys'da
    // yoqilmagan bo'lishi mumkin). Qaytgan Promise KUTILMAYDI.
    let pipe_to = js_sys::Reflect::get(src, &JsValue::from_str("pipeTo"))
        .map_err(|_| Error::RustError("pipeTo yo'q".into()))?;
    let pipe_to: js_sys::Function = pipe_to
        .dyn_into()
        .map_err(|_| Error::RustError("pipeTo funksiya emas".into()))?;
    pipe_to
        .call1(src, &writable)
        .map_err(|_| Error::RustError("pipeTo ishlamadi".into()))?;

    readable
        .dyn_into::<web_sys::ReadableStream>()
        .map_err(|_| Error::RustError("readable ReadableStream emas".into()))
}

/// ═══════════════════════════════════════════════════════════════
///  GET /api/warm/:filename[?w=N]  — OYNANI KESHGA ISITISH
/// ═══════════════════════════════════════════════════════════════
///
/// ── NEGA ALOHIDA SO'ROV ─────────────────────────────────────────
///
/// Isitish ilgari `wait_until` (fon vazifasi) bilan qilinardi va
/// AYNAN SHU uni buzardi: Cloudflare `waitUntil` uchun javob
/// yuborilgandan keyin ATIGI 30 SONIYA beradi. 450 MB'ni 30
/// soniyada ko'chirib bo'lmasdi — isitish o'rtada uzilar, keshga
/// hech narsa tushmas, "isitish belgisi" esa qayta urinishni
/// bloklab turardi. Natijada kesh HECH QACHON to'lmasdi va har bir
/// so'rov B2'ga borardi.
///
/// Cloudflare qoidasi esa boshqacha: MIJOZ ULANIB TURGANDA
/// so'rovning davomiyligiga CHEGARA YO'Q. Shu sabab isitish endi
/// ALOHIDA, ODDIY so'rov sifatida bajariladi — ilova uni ochadi va
/// tugaguncha ulanib turadi. Worker esa o'sha davomida "uyg'oq"
/// qoladi va 448 MB'ni bemalol ko'chiradi.
///
/// Tana OQIM (quvur) orqali o'tadi — xotiraga umuman yig'ilmaydi,
/// shu sabab worker'ning 128 MB chegarasi muammo bo'lmaydi.
///
/// Javob: {"status":"cached"|"warmed"|"error ...","total":N}
///
/// "warming" holati BOSHQA YO'Q: boshqa birov isitayotgan bo'lsa
/// bu so'rov o'sha isitish tugashini KUTADI va natijani qaytaradi.
/// Faqat "cached"/"warmed" javobi oyna keshda ekanini bildiradi va
/// ilova AYNAN shunga qarab pleyerni ochadi.
async fn b2_warm(env: &Env, file_name: &str, widx: u64, force: bool) -> Result<Response> {
    // Javobda faylning UMUMIY hajmi ham qaytariladi — shu bilan
    // ilova hajmni bilish uchun ALOHIDA so'rov yubormaydi, ya'ni
    // B2'ga bitta ham ortiqcha murojaat bo'lmaydi.
    let reply = |status: &str, total: u64| -> Result<Response> {
        // Diagnostika matni JSON'ni buzmasin.
        let status: String = status
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || " :-_.,()".contains(*c))
            .collect();
        let mut r = Response::ok(format!(
            "{{\"status\":\"{status}\",\"total\":{total}}}"
        ))?;
        set_cors(&mut r);
        r.headers_mut().set("Content-Type", "application/json")?;
        r.headers_mut().set("Cache-Control", "no-store")?;
        Ok(r)
    };

    // 1) Allaqachon keshdami — ish tamom (hajmni keshdagi
    //    yozuvning o'zidan olamiz).
    //
    // `force=1` bo'lsa bu tekshiruvlar o'tkazib yuboriladi: keshdagi
    // yozuv eskirgan yoki noto'g'ri shaklda bo'lsa, uni QAYTADAN
    // yozish uchun kerak.
    if !force {
        // MUHIM: hajmi 0 bo'lgan yozuv "keshda bor" hisoblanmaydi —
        // undan pleyerga oraliq kesib berib bo'lmaydi
        // (`play_from_warm_cache` ham uni rad etadi). Aks holda
        // isitish "cached" deb yolg'on javob qaytarardi.
        if let Some(total) = warm_window_total(file_name, widx).await {
            if total > 0 {
                return reply("cached", total);
            }
        }
    }

    // ── 2) BOSHQA BIROV AYNAN HOZIR ISITAYAPTIMI ─────────────
    //
    // TUZATILGAN XATO (onlayn video ochilmasligining asosiy
    // sababi): ilgari bu yerda shunchaki `{"status":"warming"}`
    // qaytarilardi. Ilova esa buni "tayyor" deb hisoblab pleyerni
    // ochar, `/api/play/...` hali keshsiz bo'lgani uchun 503
    // qaytarar va ekranda "Videoni yuklab bo'lmadi" chiqardi.
    // Bundan ham yomoni: birinchi isitish uzilib qolgan bo'lsa,
    // belgi qayta urinishni bloklab turar va muammo o'z-o'zidan
    // tuzalmasdi.
    //
    // ENDI: belgi turgan bo'lsa, biz KUTAMIZ — oyna keshda paydo
    // bo'lishini har soniyada tekshirib turamiz va paydo bo'lishi
    // bilan "cached" deb javob beramiz. Ya'ni ikkinchi chaqiruvchi
    // ham HAQIQIY natijani oladi va B2'ga BITTA ham qo'shimcha
    // so'rov ketmaydi.
    //
    // Belgi turgani bilan oyna kutish muddati ichida paydo
    // bo'lmasa — demak o'sha isitish o'lgan. Bunday holatda belgi
    // e'tiborsiz qoldiriladi va isitish O'ZIMIZ tomonidan
    // qaytadan boshlanadi (aks holda video hech qachon
    // ochilmasdi).
    let cache = Cache::default();
    let marker_key = Request::new(&warm_marker_url(file_name, widx), Method::Get)?;
    if !force && cache.get(&marker_key, false).await?.is_some() {
        for _ in 0..WARM_WAIT_TICKS {
            Delay::from(core::time::Duration::from_millis(WARM_WAIT_STEP_MS)).await;
            if let Some(total) = warm_window_total(file_name, widx).await {
                if total > 0 {
                    return reply("cached", total);
                }
            }
        }
        // Belgi bor, lekin oyna paydo bo'lmadi — o'sha isitish
        // o'lgan. Pastda o'zimiz isitamiz.
    }
    let mut marker = Response::ok("1")?;
    marker
        .headers_mut()
        .set("Cache-Control", &format!("public, max-age={WARM_MARKER_SECONDS}"))?;
    let _ = cache.put(&marker_key, marker).await;

    let key = Request::new(&warm_window_url(file_name, widx), Method::Get)?;
    let acc = b2_access(env).await?;

    // ── FAYL BITTA OYNAGA SIG'ADIMI ──────────────────────────
    //
    // 3) Oynani B2'dan ORALIQ bilan olamiz va OQIM bilan keshga
    //    yozamiz (xotiraga yig'ilmaydi).
    let win_start = widx * WARM_WINDOW;
    let win_end = win_start + WARM_WINDOW - 1;
    let req = b2_range_request(&acc, file_name, win_start, win_end)?;
    let mut resp = Fetch::Request(req).send().await?;
    let status = resp.status_code();
    if status != 200 && status != 206 {
        return reply("error", 0);
    }
    let ct = resp
        .headers()
        .get("Content-Type")?
        .unwrap_or_else(|| "application/octet-stream".to_string());

    // ── FAYLNING UMUMIY HAJMINI ANIQLASH ─────────────────────
    //
    // TUZATILGAN XATO (qurilmada emas, worker'da o'lchandi):
    // hajm FAQAT `Content-Range` dan olinardi. B2 esa oraliq
    // butun faylni qoplaganda (biz har doim 480 MiB so'raymiz,
    // fayl esa odatda undan kichik) javobni `206 + Content-Range`
    // emas, `200` bilan — Content-Range'siz — qaytarishi mumkin.
    // O'shanda hajm 0 bo'lib chiqar, isitish esa
    // "error hajm noma'lum" bilan tugardi. `?force=1` yo'li AYNAN
    // shu sabab HAR DOIM yiqilardi — ya'ni ilovaning "majburan
    // qayta isitish" yo'li umuman ishlamasdi.
    //
    // Endi uch manba ketma-ket sinaladi:
    //   1) `Content-Range` (206 javob) — eng ishonchlisi;
    //   2) 200 javobda `Content-Length` = FAYLNING to'liq hajmi;
    //   3) 206 bo'lsa-yu Content-Range o'qilmasa — oyna boshi +
    //      uzatilayotgan uzunlik.
    let cr_total = resp
        .headers()
        .get("Content-Range")?
        .and_then(|c| parse_content_range(&c))
        .map(|(_, _, t)| t)
        .filter(|t| *t > 0);
    let content_len = resp
        .headers()
        .get("Content-Length")?
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v > 0);
    let total = match cr_total {
        Some(t) => t,
        None if status == 200 => content_len.unwrap_or(0),
        None => content_len.map(|l| win_start + l).unwrap_or(0),
    };

    // 200 javob BUTUN faylni beradi (0-baytdan boshlab). Bu faqat
    // birinchi oyna uchun to'g'ri keladi; keyingi oynalar uchun
    // baytlar noto'g'ri joydan bo'lardi, shu sabab bunday holatda
    // isitmaymiz (bu amalda faqat 480 MiB'dan katta fayllarda va
    // faqat B2 Range'ni e'tiborsiz qoldirsa yuz beradi).
    if status == 200 && win_start > 0 {
        return reply("error 200 javob oyna uchun yaramaydi", total);
    }

    // ── ENG MUHIM SARLAVHA: `Content-Length` ─────────────────
    //
    // Tekshirib ko'rildi: Cloudflare keshi yozuvdan ORALIQ kesib,
    // 206 bilan qaytara OLADI — lekin faqat yozuvning uzunligi
    // ma'lum bo'lsa. Aks holda u butun javobni 200 bilan beradi va
    // "isitilgan oyna" keshi amalda ishlamaydi (har bir so'rov
    // B2'ga tushadi).
    //
    // B2'ning javobidagi `Content-Length` bu yergacha yetib
    // kelmasligi mumkin (oqim sifatida uzatilganda yo'qoladi), shu
    // sabab uzunlikni O'ZIMIZ hisoblaymiz: oynaning haqiqiy
    // uzunligi = min(oyna oxiri, fayl hajmi) - oyna boshi.
    let win_len = if total > 0 {
        total.min(win_start + WARM_WINDOW).saturating_sub(win_start)
    } else {
        0
    };

    if win_len == 0 {
        // Diagnostika: kelasi safar sabab darhol ko'rinsin.
        return reply(
            &format!(
                "error hajm noma'lum (status {status}, content-length {})",
                content_len.unwrap_or(0)
            ),
            total,
        );
    }
    let src = match resp.body() {
        ResponseBody::Stream(rs) => rs.clone(),
        _ => return reply("error oqim yo'q", total),
    };
    // Uzunligi e'lon qilingan quvur — keshdagi yozuvda
    // `Content-Length` shu tufayli paydo bo'ladi.
    let readable = match fixed_length_stream(&src, win_len) {
        Ok(r) => r,
        Err(e) => return reply(&format!("error {e}"), total),
    };
    let headers = Headers::new();
    headers.set("Content-Type", &ct)?;
    headers.set("Accept-Ranges", "bytes")?;
    headers.set("Cache-Control", &format!("public, max-age={CHUNK_CACHE_SECONDS}"))?;
    headers.set("X-Total-Size", &total.to_string())?;
    headers.set("X-Window-Start", &win_start.to_string())?;
    let to_cache = Response::from_body(ResponseBody::Stream(readable))?
        .with_headers(headers)
        .with_status(200);
    if cache.put(&key, to_cache).await.is_err() {
        return reply("error keshga yozilmadi", total);
    }

    // ── YOZILGANINI TEKSHIRAMIZ ──────────────────────────────
    //
    // `cache.put` xatosiz tugashi yozuv HAQIQATAN o'qiladigan
    // bo'ldi degani emas: Cloudflare uni darhol chetga surib
    // qo'yishi ham mumkin. Ilgari bu tekshirilmasdi va ilova
    // "warmed" javobiga ishonib pleyerni ochar, `/api/play/...`
    // esa 503 qaytarardi.
    //
    // Endi oyna keshdan O'QIB ko'riladi. Tekshiruv juda arzon —
    // atigi bitta bayt so'raladi va u ham keshdan (B2'ga
    // chiqilmaydi).
    for _ in 0..WARM_VERIFY_TICKS {
        if let Some(t) = warm_window_total(file_name, widx).await {
            if t > 0 {
                return reply("warmed", t);
            }
        }
        Delay::from(core::time::Duration::from_millis(WARM_WAIT_STEP_MS)).await;
    }
    reply("error kesh tasdiqlanmadi", total)
}

fn legacy_warm_window(range: Option<&str>, reason: &str) -> Option<u64> {
    if reason != "no-window" && reason != "slice-miss" {
        return None;
    }
    match range {
        None => Some(0),
        Some(raw) => {
            let (start, _) = parse_range(raw)?;
            let end = raw
                .strip_prefix("bytes=")?
                .splitn(2, '-')
                .nth(1)
                .unwrap_or("")
                .trim();
            if !end.is_empty() && end.parse::<u64>().is_err() {
                return None;
            }
            Some(start / WARM_WINDOW)
        }
    }
}

fn warm_status_ok(status: &str) -> bool {
    status == "cached" || status == "warmed"
}

/// ═══════════════════════════════════════════════════════════════
///  GET /api/play/:filename  — PLEYER SHU YERDAN OQIM OLADI
/// ═══════════════════════════════════════════════════════════════
///
/// ── QOIDA: IJRO KESHDAN; MISS'DA OYNA ISITILADI ───────────────
///
/// Javob Cloudflare keshidagi "isitilgan oyna"dan beriladi
/// (`X-Cache: HIT-WINDOW`). B2'ga murojaat faqat `b2_warm` ichida
/// bo'ladi: oyna (480 MiB) B2'dan keshga ko'chiriladi.
/// Kesh miss'da `b2_play` ham shu isitishni chaqiradi, muvaffaqiyat
/// bo'lsa o'qishni bir marta qayta urinib ko'riladi.
///
/// Isitish ham muvaffaqiyatli bo'lmasa 503 qaytadi va javobda
/// `X-Warm-Window` sarlavhasi bo'ladi.
///
/// ── NEGA ALOHIDA MANZIL KERAK BO'LDI ────────────────────────────
///
/// Ilgari pleyer videoni TELEFONDAGI mahalliy (127.0.0.1) kesh
/// serveri orqali ko'rsatardi. U ikkita muammo tug'dirardi:
///
///   1) ORTIQCHA YUKLASH — mahalliy server pleyer so'ramagan
///      baytlarni ham oldindan (8 MiB'lik guruhlar bilan) tortib
///      olardi. Foydalanuvchi videoning 2 daqiqasini ko'rsa ham,
///      trafik ancha ko'p sarflanardi.
///
///   2) "VIDEO TUGADI" DEB QAYTA BOSHLANISH — mahalliy server
///      bo'lakni ololmasa javobni yarmida to'xtatib, ulanishni
///      yopardi. ExoPlayer uchun javobning erta tugashi "FAYL
///      TUGADI" degani: u videoni tugagan deb bilib, yig'ilgan
///      buferni boshidan qayta ko'rsatardi.
///
/// Shu sabab bu yerda javob HECH QACHON sun'iy ravishda kesilmaydi:
/// so'ralgan oraliq keshdan TO'LIQ berilsagina javob qaytadi, aks
/// holda 503. `/api/image/...` (bo'laklab keshlaydigan yo'l)
/// o'zgarishsiz qoladi — undan endi FAQAT "yuklab olish" tugmasi
/// foydalanadi.
async fn b2_play(
    env: &Env,
    ctx: &Context,
    file_name: &str,
    range: Option<String>,
) -> Result<Response> {
    // Nima uchun keshdan berib bo'lmaganini aytadi (diagnostika —
    // `X-Warm-Reason` sarlavhasida ko'rinadi).
    let mut reason = String::new();
    if let Some(resp) =
        play_from_warm_cache(ctx, file_name, range.as_deref(), &mut reason).await?
    {
        return Ok(resp);
    }

    if let Some(widx) = legacy_warm_window(range.as_deref(), &reason) {
        match b2_warm(env, file_name, widx, false).await {
            Ok(mut warm) => {
                let body: Value = warm.json().await.unwrap_or(json!({}));
                let status = body["status"].as_str().unwrap_or("").to_string();
                if warm_status_ok(&status) {
                    reason.clear();
                    if let Some(resp) =
                        play_from_warm_cache(ctx, file_name, range.as_deref(), &mut reason).await?
                    {
                        return Ok(resp);
                    }
                } else {
                    reason = format!(
                        "warm-{}",
                        status
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                            .take(80)
                            .collect::<String>()
                    );
                }
            }
            Err(_) => reason = "warm-error".into(),
        }
    }

    let widx = range
        .as_deref()
        .and_then(parse_range)
        .map(|(start, _)| start / WARM_WINDOW)
        .unwrap_or(0);
    let mut resp = Response::error("Oyna hali keshga isitilmagan", 503)?;
    set_cors(&mut resp);
    {
        let h = resp.headers_mut();
        h.set("Cache-Control", "no-store")?;
        h.set("X-Cache", "NOT-WARMED")?;
        h.set("X-Warm-Reason", &reason)?;
        h.set("X-Warm-Window", &widx.to_string())?;
        // Ilova AYNAN shu oynani keshga oladi va qayta uriniladi.
        // `Retry-After` bo'lmasa ba'zi mijozlar darhol, to'xtovsiz
        // qayta so'rab, bekorga yuk yaratardi.
        h.set("Retry-After", "1")?;
    }
    Ok(resp)
}

// ═══════════════════════════════════════════════════════════════
//  BIR NECHA OYNANI BITTA JAVOBGA ULASH ("stitching")
// ═══════════════════════════════════════════════════════════════
//
// ── MUAMMO ───────────────────────────────────────────────────
//
// Kesh yozuvi eng ko'pi 480 MiB (Cloudflare chegarasi ~512 MB).
// Ya'ni 1.5 GB'lik fayl 4 ta "oyna"ga bo'linadi.
//
// ExoPlayer esa videoni ochganda `Range: bytes=0-` deb so'raydi va
// javobda E'LON QILINGAN uzunlikni FAYLNING QOLGAN QISMI deb
// biladi. Agar biz atigi bitta oynani (480 MiB) berib, javobni
// shu yerda tugatsak — pleyer buni "FAYL TUGADI" deb tushunadi va
// video 480 MiB'da to'xtab qoladi.
//
// Ilgari bu holat umuman ishlamasdi: `play_from_warm_cache`
// so'ralgan oraliq oynadan chiqib ketsa "outside-window" deb
// javob bermasdi va pleyer 503 olardi. Ya'ni 480 MiB'dan KATTA
// videolar UMUMAN OCHILMASDI.
//
// ── YECHIM ───────────────────────────────────────────────────
//
// Javob tanasi bir nechta oynadan KETMA-KET yig'iladi va
// uzunligi oldindan (to'g'ri qiymat bilan) e'lon qilinadi.
// Baytlar oqim bilan o'tadi — worker xotirasiga hech narsa
// yig'ilmaydi.
//
// MUHIM: bu yerda B2'ga BITTA HAM so'rov ketmaydi. Keyingi oyna
// hali keshda bo'lmasa, u KUTILADI (ilova o'sha paytda uni
// keshga oldirayotgan bo'ladi) — foydalanuvchi uchun bu oddiy
// buferlash bo'lib ko'rinadi. Ya'ni "faqat kerak bo'lgan bo'lak
// keshlanadi" qoidasi buzilmaydi.

/// Keyingi oyna keshda paydo bo'lishini eng ko'pi shuncha kutamiz.
const STITCH_WAIT_TICKS: u32 = 60;

/// Oynadan (kesh yozuvidan) nisbiy oraliqni so'raydi.
async fn window_slice(
    file_name: &str,
    widx: u64,
    rel_start: u64,
    rel_end: u64,
) -> Result<Option<Response>> {
    let h = Headers::new();
    h.set("Range", &format!("bytes={rel_start}-{rel_end}"))?;
    let req = Request::new_with_init(
        &warm_window_url(file_name, widx),
        RequestInit::new().with_method(Method::Get).with_headers(h),
    )?;
    Cache::default().get(&req, false).await
}

/// Javob AYNAN so'ralgan baytlarni o'z ichiga oladimi.
fn slice_matches(hit: &Response, rel_start: u64, want_len: u64) -> bool {
    match hit.status_code() {
        200 => {
            let len = hit
                .headers()
                .get("Content-Length")
                .ok()
                .flatten()
                .and_then(|v| v.parse::<u64>().ok());
            rel_start == 0 && len == Some(want_len)
        }
        206 => hit
            .headers()
            .get("Content-Range")
            .ok()
            .flatten()
            .and_then(|c| parse_content_range(&c))
            .map(|(s, e, _)| s == rel_start && e == rel_start + want_len - 1)
            .unwrap_or(false),
        _ => false,
    }
}

/// `src` oqimini `dst`ga quyadi, LEKIN `dst`ni yopmaydi (keyingi
/// oyna ham shu quvurga yozilishi kerak).
fn pipe_keep_open(
    src: &web_sys::ReadableStream,
    dst: &web_sys::WritableStream,
) -> Result<js_sys::Promise> {
    use worker::wasm_bindgen::{JsCast, JsValue};
    let f = js_sys::Reflect::get(src, &JsValue::from_str("pipeTo"))
        .map_err(|_| Error::RustError("pipeTo topilmadi".into()))?;
    let f: js_sys::Function = f
        .dyn_into()
        .map_err(|_| Error::RustError("pipeTo funksiya emas".into()))?;
    let opts = js_sys::Object::new();
    let _ = js_sys::Reflect::set(
        &opts,
        &JsValue::from_str("preventClose"),
        &JsValue::TRUE,
    );
    let p = f
        .call2(src, dst, &opts)
        .map_err(|_| Error::RustError("pipeTo bajarilmadi".into()))?;
    p.dyn_into::<js_sys::Promise>()
        .map_err(|_| Error::RustError("pipeTo Promise qaytarmadi".into()))
}

/// Obyektning metodini nomi bo'yicha chaqiradi (web_sys'da
/// mavjudligiga tayanmaslik uchun).
fn call_method(obj: &worker::wasm_bindgen::JsValue, name: &str) -> Option<worker::wasm_bindgen::JsValue> {
    use worker::wasm_bindgen::{JsCast, JsValue};
    let f = js_sys::Reflect::get(obj, &JsValue::from_str(name)).ok()?;
    let f: js_sys::Function = f.dyn_into().ok()?;
    f.call0(obj).ok()
}

/// Quvurni yopadi (hamma oynalar yozilib bo'lgach).
fn close_pipe(dst: &web_sys::WritableStream) {
    use worker::wasm_bindgen::JsCast;
    let v: &worker::wasm_bindgen::JsValue = dst.unchecked_ref();
    if let Some(writer) = call_method(v, "getWriter") {
        let _ = call_method(&writer, "close");
    }
}

/// Quvurni uzadi (xato bo'lganda) — mijoz javobning tugamaganini
/// ko'radi va qayta uriniladi.
fn abort_pipe(dst: &web_sys::WritableStream) {
    use worker::wasm_bindgen::JsCast;
    let v: &worker::wasm_bindgen::JsValue = dst.unchecked_ref();
    let _ = call_method(v, "abort");
}

/// Isitilgan oyna keshi so'ralgan oraliqni TO'LIQ qoplasa — javobni
/// o'sha yerdan (Cloudflare chekkasidan) beradi.
///
/// "To'liq qoplash" shart: kesh AYNAN so'ralgan boshlanish va
/// tugash nuqtasini qaytarishi kerak. Aks holda javob qisqa
/// bo'lib qolardi — ExoPlayer esa buni "fayl tugadi" deb tushunadi.
/// Shu sabab shubha bo'lsa `None` qaytariladi va baytlar B2'dan
/// oqim bilan olinadi.
async fn play_from_warm_cache(
    ctx: &Context,
    file_name: &str,
    range: Option<&str>,
    reason: &mut String,
) -> Result<Option<Response>> {
    let (req_start, req_end_opt) = match range {
        Some(r) => match parse_range(r) {
            Some(v) => v,
            // "bytes=-N" (oxiridan N bayt) — pleyer bunday
            // so'ramaydi, shu sabab bu yerda ishlamaymiz.
            None => {
                *reason = "bad-range".into();
                return Ok(None);
            }
        },
        None => (0, None),
    };

    let widx = req_start / WARM_WINDOW;
    let win_start = widx * WARM_WINDOW;
    let total = match warm_window_total(file_name, widx).await {
        Some(t) if t > 0 => t,
        _ => {
            *reason = "no-window".into();
            return Ok(None);
        }
    };
    if req_start >= total {
        *reason = "start-past-end".into();
        return Ok(None);
    }
    let req_end = req_end_opt.unwrap_or(total - 1).min(total - 1);
    if req_end < req_start {
        *reason = "bad-end".into();
        return Ok(None);
    }
    // ── SO'ROV BIR NECHA OYNANI QAMRAB OLDIMI ────────────────
    //
    // Pleyer videoni ochganda `bytes=0-` deb so'raydi — 480 MiB'dan
    // katta faylda bu bir necha oynaga tegishli bo'ladi. Ilgari
    // shunday so'rov "outside-window" deb rad etilardi va katta
    // videolar UMUMAN ochilmasdi. Endi javob oynalardan ketma-ket
    // yig'iladi (yuqoridagi "stitching" izohiga qarang).
    if req_end >= win_start + WARM_WINDOW {
        return stitched_response(ctx, file_name, req_start, req_end, total, reason).await;
    }

    let rel_start = req_start - win_start;
    let rel_end = req_end - win_start;
    let lookup_h = Headers::new();
    lookup_h.set("Range", &format!("bytes={rel_start}-{rel_end}"))?;
    let lookup = Request::new_with_init(
        &warm_window_url(file_name, widx),
        RequestInit::new().with_method(Method::Get).with_headers(lookup_h),
    )?;
    let Some(mut hit) = Cache::default().get(&lookup, false).await? else {
        *reason = "slice-miss".into();
        return Ok(None);
    };
    let st = hit.status_code();
    let want_len = rel_end - rel_start + 1;
    if st == 200 {
        // ── BUTUN YOZUV SO'RALGANDA KESH 200 QAYTARADI ───────
        //
        // Bu HTTP bo'yicha to'g'ri: so'ralgan oraliq yozuvning
        // o'zi bilan bir xil bo'lsa, server 206 o'rniga 200
        // berishi mumkin. Pleyer videoni ochganda AYNAN shunday
        // so'raydi ("bytes=0-"), shu sabab bu holat oddiy.
        //
        // Lekin uni faqat javob HAQIQATAN so'ralgan baytlar
        // bo'lgandagina qabul qilamiz: boshlanish nuqtasi 0 va
        // uzunlik so'ralganiga teng. Aks holda pleyer noto'g'ri
        // joydan baytlarni olib qolardi.
        let obj_len = hit
            .headers()
            .get("Content-Length")?
            .and_then(|v| v.parse::<u64>().ok());
        if rel_start != 0 || obj_len != Some(want_len) {
            *reason = format!("full-body-{}-vs-{want_len}", obj_len.unwrap_or(0));
            return Ok(None);
        }
    } else if st == 206 {
        // Kesh AYNAN so'ralgan oraliqni berdimi?
        let Some((c_start, c_end, _)) = hit
            .headers()
            .get("Content-Range")?
            .and_then(|c| parse_content_range(&c))
        else {
            *reason = "slice-no-range".into();
            return Ok(None);
        };
        if c_start != rel_start || c_end != rel_end {
            *reason = format!("slice-mismatch-{c_start}-{c_end}");
            return Ok(None);
        }
    } else {
        *reason = format!("slice-status-{st}");
        return Ok(None);
    }

    let ct = hit
        .headers()
        .get("Content-Type")?
        .unwrap_or_else(|| "application/octet-stream".to_string());
    let len = req_end - req_start + 1;
    let is_range = range.is_some();
    // ── JAVOB UZUNLIGI E'LON QILINISHI SHART ──────────────────
    //
    // TUZATILGAN XATO (o'lchab topildi: bitta 16 MiB so'rovning
    // javobi ~10 holatdan 5 tasida 0.6-1.5 MB da JIM UZILIB
    // qolardi — na xato, na belgi).
    //
    // SABABI: `Response::from_stream` javobni `Transfer-Encoding:
    // chunked` bilan yuboradi, ya'ni uzunlik OLDINDAN e'lon
    // QILINMAYDI (qo'lda yozilgan `Content-Length`ni runtime
    // tashlab yuboradi — yuqoridagi `fixed_length_stream` izohiga
    // qarang). Uzunlik ma'lum bo'lmasa, oqim erta tugasa mijoz
    // buni "fayl tugadi" deb qabul qiladi: yuklovchi 16 MiB
    // o'rniga 1 MB olib, qolganini qayta-qayta so'rardi — yuklash
    // aynan shu sabab sudralib ketardi.
    //
    // YECHIM: oqim `FixedLengthStream` orqali o'tkaziladi. Shunda
    // runtime `Content-Length`ni O'ZI qo'yadi; javob erta uzilsa
    // mijoz buni DARHOL xato deb ko'radi va o'sha joydan davom
    // etadi. Xotiraga hech narsa yig'ilmaydi — bu faqat quvur.
    let src = match hit.body() {
        ResponseBody::Stream(rs) => rs.clone(),
        _ => {
            *reason = "slice-not-stream".into();
            return Ok(None);
        }
    };
    let readable = fixed_length_stream(&src, len)?;
    let mut resp = Response::from_body(ResponseBody::Stream(readable))?
        .with_status(if is_range { 206 } else { 200 });
    set_cors(&mut resp);
    {
        let h = resp.headers_mut();
        h.set("Content-Type", &ct)?;
        h.set("Accept-Ranges", "bytes")?;
        h.set("Cache-Control", "no-store")?;
        h.set("Content-Length", &len.to_string())?;
        if is_range {
            h.set("Content-Range", &format!("bytes {req_start}-{req_end}/{total}"))?;
        }
        h.set("X-Cache", "HIT-WINDOW")?;
    }
    Ok(Some(resp))
}

/// Bir nechta oynadan yig'ilgan BITTA uzluksiz javob.
///
/// Uzunlik oldindan to'g'ri e'lon qilinadi, shu sabab pleyer
/// javobni "fayl tugadi" deb tushunmaydi. Baytlar oqim bilan
/// o'tadi — worker xotirasiga hech narsa yig'ilmaydi va B2'ga
/// BITTA HAM so'rov ketmaydi.
async fn stitched_response(
    ctx: &Context,
    file_name: &str,
    req_start: u64,
    req_end: u64,
    total: u64,
    reason: &mut String,
) -> Result<Option<Response>> {
    let first = req_start / WARM_WINDOW;
    let last = req_end / WARM_WINDOW;

    // ── BIRINCHI OYNA KESHDA BO'LISHI SHART ──────────────────
    // Aks holda javobni umuman boshlab bo'lmaydi: 503 qaytadi va
    // ilova aynan shu oynani keshga oldiradi.
    let fw = first * WARM_WINDOW;
    let f_start = req_start - fw;
    let f_end = (fw + WARM_WINDOW - 1).min(req_end) - fw;
    match window_slice(file_name, first, f_start, f_end).await? {
        Some(probe) if slice_matches(&probe, f_start, f_end - f_start + 1) => {}
        Some(_) => {
            *reason = "stitch-first-mismatch".into();
            return Ok(None);
        }
        None => {
            *reason = "stitch-first-miss".into();
            return Ok(None);
        }
    }

    let len = req_end - req_start + 1;
    let (readable, writable) = fixed_length_pipe(len)?;
    let name = file_name.to_string();

    ctx.wait_until(async move {
        for w in first..=last {
            let ws = w * WARM_WINDOW;
            let s = if w == first { req_start - ws } else { 0 };
            let e = if w == last { req_end - ws } else { WARM_WINDOW - 1 };
            let want = e - s + 1;

            // Oyna hali keshda bo'lmasa — KUTAMIZ. Ayni paytda
            // ilova uni keshga oldirayotgan bo'ladi; foydalanuvchi
            // uchun bu oddiy buferlash bo'lib ko'rinadi. B2'ga bu
            // yerdan hech qachon chiqilmaydi.
            let mut got: Option<Response> = None;
            for _ in 0..STITCH_WAIT_TICKS {
                if let Ok(Some(r)) = window_slice(&name, w, s, e).await {
                    if slice_matches(&r, s, want) {
                        got = Some(r);
                        break;
                    }
                }
                Delay::from(core::time::Duration::from_millis(1000)).await;
            }
            let Some(r) = got else {
                abort_pipe(&writable);
                return;
            };
            let src = match r.body() {
                ResponseBody::Stream(rs) => rs.clone(),
                _ => {
                    abort_pipe(&writable);
                    return;
                }
            };
            match pipe_keep_open(&src, &writable) {
                Ok(pr) => {
                    if worker::wasm_bindgen_futures::JsFuture::from(pr).await.is_err() {
                        abort_pipe(&writable);
                        return;
                    }
                }
                Err(_) => {
                    abort_pipe(&writable);
                    return;
                }
            }
        }
        close_pipe(&writable);
    });

    let mut resp = Response::from_body(ResponseBody::Stream(readable))?.with_status(206);
    set_cors(&mut resp);
    {
        let h = resp.headers_mut();
        h.set("Content-Type", "video/mp4")?;
        h.set("Accept-Ranges", "bytes")?;
        h.set("Cache-Control", "no-store")?;
        h.set("Content-Length", &len.to_string())?;
        h.set("Content-Range", &format!("bytes {req_start}-{req_end}/{total}"))?;
        h.set("X-Cache", "HIT-STITCH")?;
    }
    Ok(Some(resp))
}

/// ── RANGE BILAN (video) ──────────────────────────────────────
///
/// ═════════════════════════════════════════════════════════════
///  NEGA YUKLAB OLISH SEKIN EDI VA NIMA O'ZGARDI
/// ═════════════════════════════════════════════════════════════
///
/// ── ESKI TIZIM ───────────────────────────────────────────────
/// Fayl 450 MB'lik "virtual oynalarga" bo'linardi. Mijoz 1 MiB
/// so'raganda:
///   1) o'sha oyna keshdan qidirilardi (Range bilan kesib);
///   2) topilmasa — mijozga kerakli 1 MiB B2'dan olib berilardi;
///   3) VA YANA fon'da butun 450 MB'lik oyna B2'dan tortilib
///      keshga yozishga urinilardi ("isitish").
///
/// Muammolar:
///   * BIRINCHI yuklab olishda kesh umuman yordam bermaydi —
///     har bir bayt bir marta so'raladi. Isitish esa AYNAN O'SHA
///     baytlarni IKKINCHI marta B2'dan tortadi, ya'ni B2 kanalini
///     ikki barobar band qiladi va mijozning 12 ta parallel
///     so'rovi bilan raqobatlashadi;
///   * 450 MB'lik isitish ko'pincha tugamasdan uzilardi, "isitish
///     belgisi" esa 30 daqiqa yashab, qayta urinishni bloklardi —
///     natijada 30 daqiqa davomida HAR BIR so'rov B2'ga borardi.
///
/// Aynan shu sabab yuklab olish 0.2-0.5 MB/s da sudralardi.
///
/// ── YANGI TIZIM: SODDA VA TO'G'RI ────────────────────────────
/// Endi hech qanday "oyna" ham, "isitish" ham yo'q. Mijoz qaysi
/// oraliqni so'rasa, AYNAN O'SHA oraliq:
///   * keshdan qidiriladi (kalit — oraliqning o'zi);
///   * topilmasa B2'dan BIR MARTA olinadi, mijozga beriladi va
///     shu zahoti (fon'da) keshga yoziladi.
///
/// Ya'ni B2'dan har bir bayt ATIGI BIR MARTA olinadi — mijozning
/// barcha oqimlari to'liq tezlikda ishlaydi. Keyingi ko'rishlarda
/// (va boshqa foydalanuvchilarda) esa hammasi Cloudflare
/// chekkasidan, B2'ga umuman chiqmasdan xizmat qilinadi.
///
/// Ilova har doim aniq 1 MiB'lik, tekislangan oraliqlarni
/// so'raydi — shu sabab kesh kalitlari barqaror va qayta
/// ishlatiladi.
async fn b2_proxy_range(
    env: &Env,
    ctx: &Context,
    file_name: &str,
    req_start: u64,
    req_end_opt: Option<u64>,
) -> Result<Response> {
    // ── BIR SO'ROVDA BERILADIGAN ENG KATTA ORALIQ ─────────────
    //
    // Ilova yuklab olishda 64 MiB'lik oraliq so'raydi (Rust
    // tomondagi `DL_REQUEST_CHUNKS` bilan aynan bir xil). Kesh
    // oynasi 480 MiB va `480 / 64 = 7.5` — ya'ni oraliq oyna
    // chegarasini kesib o'tishi mumkin bo'lardi, lekin ilova uni
    // O'ZI oyna ichida ushlab turadi (yo'laklar oyna-oyna
    // taqsimlanadi), shu sabab bu yerda qo'shimcha kesish shart
    // emas.
    //
    // NEGA 16 -> 64 MiB: bu chegara ISITILGAN OYNADAN kesib berish
    // uchun, u yerda baytlar OQIM bilan o'tadi (`Response::
    // from_stream`) va worker xotirasiga hech narsa yig'ilmaydi —
    // fayl 166 MB bo'ladimi, 5 GB bo'ladimi, xotira sarfi bir xil.
    // Ya'ni chegarani ko'tarish xotiraga UMUMAN ta'sir qilmaydi,
    // lekin so'rovlar sonini keskin kamaytiradi:
    //
    //     166 MB'lik qism:  11 ta so'rov  ->  6 ta
    //     1 GB'lik fayl:    64 ta so'rov  -> 12 ta
    //
    // Har bir so'rov B2/Cloudflare hisobida pul bo'lgani uchun bu
    // to'g'ridan-to'g'ri tejash.
    const RANGE_MAX: u64 = 64 * 1024 * 1024;

    // ── B2'DAN OLINGANDA CHEGARA KICHIKROQ ────────────────────
    //
    // Kesh bo'sh bo'lgan (nodir) holatda baytlar B2'dan olinadi va
    // XOTIRAGA yig'iladi. Worker'ning 128 MB xotirasi barcha bir
    // vaqtdagi so'rovlar orasida bo'linadi, shu sabab bu yo'lda
    // chegara ataylab kichik.
    //
    // Javob qisqaroq kelishi mijoz uchun muammo emas: u
    // `X-Cache: MISS` sarlavhasini ko'rib, buni serverning DOIMIY
    // chegarasi deb HISOBLAMAYDI va keyingi so'rovlarni baribir
    // 16 MiB bilan yuboradi.
    const B2_RANGE_MAX: u64 = 8 * 1024 * 1024;

    let req_end = req_end_opt
        .unwrap_or(req_start + RANGE_MAX - 1)
        .min(req_start + RANGE_MAX - 1);

    let cache = Cache::default();

    // ── 1) ISITILGAN OYNA KESHIDA BORMI ──────────────────────
    //
    // Ilova video ochilganda (va yuklab olish boshlanganda)
    // `/api/warm/...` ni chaqiradi va butun fayl BITTA kesh
    // yozuviga tushadi. Shundan keyin har qanday oraliq AYNAN
    // shu yozuvdan kesib beriladi — B2'ga umuman chiqilmaydi.
    //
    // Kesishni Cloudflare'ning O'ZI bajaradi: kesh so'roviga
    // `Range` qo'yamiz va u faqat kerakli baytlarni 206 bilan
    // qaytaradi. Ya'ni worker 448 MB'ni hech qachon xotiraga
    // olmaydi.
    let widx = req_start / WARM_WINDOW;
    let win_start = widx * WARM_WINDOW;
    if req_end < win_start + WARM_WINDOW {
        let rel_start = req_start - win_start;
        let rel_end = req_end - win_start;
        let lookup_h = Headers::new();
        lookup_h.set("Range", &format!("bytes={rel_start}-{rel_end}"))?;
        let lookup = Request::new_with_init(
            &warm_window_url(file_name, widx),
            RequestInit::new().with_method(Method::Get).with_headers(lookup_h),
        )?;
        if let Some(hit) = cache.get(&lookup, false).await? {
            // FAQAT 206 qabul qilinadi: 200 kelsa oraliq kesilmagan
            // va butun oynani mijozga yuborish xato bo'lardi.
            if hit.status_code() == 206 {
                let ct = hit
                    .headers()
                    .get("Content-Type")?
                    .unwrap_or_else(|| "application/octet-stream".to_string());
                let total = hit
                    .headers()
                    .get("X-Total-Size")?
                    .and_then(|t| t.parse::<u64>().ok())
                    .unwrap_or(0);
                // Keshdagi Content-Range OYNA ichidagi nisbiy
                // oraliqni ko'rsatadi — uni mutlaq oraliqqa
                // o'giramiz.
                let (abs_s, abs_e) = match hit
                    .headers()
                    .get("Content-Range")?
                    .and_then(|c| parse_content_range(&c))
                {
                    Some((s, e, _)) => (win_start + s, win_start + e),
                    None => (req_start, req_end),
                };
                let total_str = if total > 0 {
                    total.to_string()
                } else {
                    (abs_e + 1).to_string()
                };
                // Uzunlik OLDINDAN e'lon qilinadi — yuqoridagi
                // `play_from_warm_cache` izohiga qarang. Aks holda
                // javob jimgina uzilib, yuklovchi 16 MiB o'rniga
                // 1 MB olib qolardi.
                let slice_len = abs_e - abs_s + 1;
                let src = match hit.body() {
                    ResponseBody::Stream(rs) => rs.clone(),
                    _ => return Err(Error::RustError("kesh oqim bermadi".into())),
                };
                let readable = fixed_length_stream(&src, slice_len)?;
                let mut resp = Response::from_body(ResponseBody::Stream(readable))?
                    .with_status(206);
                set_cors(&mut resp);
                let h = resp.headers_mut();
                h.set("Content-Type", &ct)?;
                h.set("Accept-Ranges", "bytes")?;
                h.set("Cache-Control", "no-store")?;
                h.set("Content-Length", &slice_len.to_string())?;
                h.set("Content-Range", &format!("bytes {abs_s}-{abs_e}/{total_str}"))?;
                h.set("X-Cache", "HIT-WINDOW")?;
                return Ok(resp);
            }
        }
    }

    // ── 2) SHU ANIQ ORALIQ KESHIDA BORMI ─────────────────────
    // Oyna hali isitilmagan bo'lsa, oldingi so'rovlardan qolgan
    // aniq oraliqlar shu yerda topiladi.
    //
    // MUHIM: bunday yozuvlar HAR DOIM `B2_RANGE_MAX` o'lchamida
    // saqlanadi (3-bosqichga qarang), shu sabab qidiruv kaliti ham
    // aynan shu o'lchamda hisoblanadi — aks holda yozuv yozilgani
    // bilan hech qachon topilmasdi.
    let miss_end = req_end.min(req_start + B2_RANGE_MAX - 1);
    let cache_url = cache_key_url(file_name, &format!("r{req_start}-{miss_end}"));
    let key = Request::new(&cache_url, Method::Get)?;
    if let Some(hit) = cache.get(&key, false).await? {
        let ct = hit
            .headers()
            .get("Content-Type")?
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let cl = hit.headers().get("Content-Length")?;
        let total = hit
            .headers()
            .get("X-Total-Size")?
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        // Keshda oraliqning O'ZI yotibdi — kesish kerak emas.
        // Bu yozuv HAR DOIM to'liq saqlanadi (3-bosqichga qarang),
        // ya'ni uzunligi aynan `miss_end - req_start + 1`.
        let entry_len = cl
            .as_deref()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(miss_end - req_start + 1);
        let src = match hit.body() {
            ResponseBody::Stream(rs) => rs.clone(),
            _ => return Err(Error::RustError("kesh oqim bermadi".into())),
        };
        let readable = fixed_length_stream(&src, entry_len)?;
        let mut resp = Response::from_body(ResponseBody::Stream(readable))?.with_status(206);
        set_cors(&mut resp);
        let h = resp.headers_mut();
        h.set("Content-Type", &ct)?;
        h.set("Accept-Ranges", "bytes")?;
        h.set("Cache-Control", "no-store")?;
        h.set("Content-Length", &entry_len.to_string())?;
        let total_str = if total > 0 {
            total.to_string()
        } else {
            (miss_end + 1).to_string()
        };
        // MUHIM: bu yozuv HAR DOIM `B2_RANGE_MAX` o'lchamida
        // saqlanadi, ya'ni tana so'ralganidan QISQA bo'lishi
        // mumkin. Sarlavhada so'ralgan (kattaroq) oraliqni e'lon
        // qilish mijozni chalg'itardi: u javobni "server shuncha
        // beradi" deb o'rganib, keyingi so'rovlarni ham
        // kichraytirib yuborardi. Shu sabab HAQIQIY oraliq
        // e'lon qilinadi.
        h.set("Content-Range", &format!("bytes {req_start}-{miss_end}/{total_str}"))?;
        // Diagnostika: javob Cloudflare keshidan keldimi yoki B2'dan.
        h.set("X-Cache", "HIT-RANGE")?;
        return Ok(resp);
    }

    // ── 3) KESH MISS: B2'dan BIR MARTA olamiz ────────────────
    // Bu yo'lda javob xotiraga yig'ilgani uchun oraliq qo'shimcha
    // qisqartiriladi (yuqoridagi `B2_RANGE_MAX` izohiga qarang).
    let req_end = miss_end;
    let Some((mut b2, total)) = b2_fetch_range(env, file_name, req_start, req_end).await? else {
        // B2'da yo'q — 500 emas, toza 404.
        return json_resp(&json!({"error": "not_found"}), 404);
    };
    let ct = b2
        .headers()
        .get("Content-Type")?
        .unwrap_or_else(|| "application/octet-stream".to_string());
    // Eng ko'pi B2_RANGE_MAX (8 MiB) — worker xotirasi uchun
    // xavfsiz. Katta oyna HECH QACHON xotiraga olinmaydi.
    let bytes = b2.bytes().await?;
    let got = bytes.len() as u64;
    if got == 0 {
        return Err(Error::RustError("B2 bo'sh javob qaytardi".into()));
    }
    let actual_end = req_start + got - 1;
    let total_str = if total > 0 {
        total.to_string()
    } else {
        (actual_end + 1).to_string()
    };

    // Keshga yozish MIJOZNI KUTTIRMAYDI (wait_until).
    // MUHIM: Cache API 206 statusli javobni qabul qilmaydi, shu
    // sabab kesh nusxasi 200 sifatida saqlanadi; oraliq ma'lumoti
    // kalitning o'zida va X-Total-Size'da turadi.
    if got == req_end - req_start + 1 {
        let mut to_cache = Response::from_bytes(bytes.clone())?;
        {
            let h = to_cache.headers_mut();
            h.set("Content-Type", &ct)?;
            h.set("Content-Length", &got.to_string())?;
            h.set("Accept-Ranges", "bytes")?;
            h.set("Cache-Control", &format!("public, max-age={CHUNK_CACHE_SECONDS}"))?;
            h.set("X-Total-Size", &total_str)?;
        }
        ctx.wait_until(async move {
            if let Ok(k) = Request::new(&cache_url, Method::Get) {
                let _ = Cache::default().put(&k, to_cache).await;
            }
        });
    }

    let mut resp = Response::from_bytes(bytes)?.with_status(206);
    set_cors(&mut resp);
    let h = resp.headers_mut();
    h.set("Content-Type", &ct)?;
    h.set("Accept-Ranges", "bytes")?;
    h.set("Cache-Control", CLIENT_CACHE)?;
    h.set("Content-Length", &got.to_string())?;
    h.set("Content-Range", &format!("bytes {req_start}-{actual_end}/{total_str}"))?;
    h.set("X-Cache", "MISS")?;
    Ok(resp)
}

/// ── RANGE'SIZ (rasmlar va oddiy yuklashlar) ──────────────────
///
/// Kichik fayl butunligicha keshlanadi. Katta fayl esa XOTIRAGA
/// YIG'ILMASDAN, oqim orqali o'tkaziladi.
async fn b2_proxy_full(env: &Env, file_name: &str) -> Result<Response> {
    let cache = Cache::default();
    let key = Request::new(&cache_key_url(file_name, "full"), Method::Get)?;

    if let Some(mut cached) = cache.get(&key, false).await? {
        let ct = cached
            .headers()
            .get("Content-Type")?
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let cl = cached
            .headers()
            .get("Content-Length")?
            .and_then(|v| v.parse::<u64>().ok());
        // Uzunlik ma'lum bo'lsa — quvur orqali e'lon qilamiz
        // (`fixed_length_stream` izohiga qarang), aks holda
        // odatdagidek oqim bilan.
        let mut resp = match (cl, cached.body()) {
            (Some(len), ResponseBody::Stream(rs)) => {
                let readable = fixed_length_stream(&rs.clone(), len)?;
                Response::from_body(ResponseBody::Stream(readable))?.with_status(200)
            }
            _ => Response::from_stream(cached.stream()?)?.with_status(200),
        };
        set_cors(&mut resp);
        let h = resp.headers_mut();
        h.set("Content-Type", &ct)?;
        h.set("Accept-Ranges", "bytes")?;
        h.set("Cache-Control", CLIENT_CACHE)?;
        if let Some(len) = cl {
            h.set("Content-Length", &len.to_string())?;
        }
        return Ok(resp);
    }

    // Birinchi so'rov: eng ko'pi FULL_CACHE_MAX so'raymiz. Javobning
    // Content-Range'i faylning HAQIQIY hajmini aytadi.
    let Some((mut probe, total)) = b2_fetch_range(env, file_name, 0, FULL_CACHE_MAX - 1).await? else {
        // B2'da yo'q — 500 emas, toza 404 (ilova fallback'ni tushunadi).
        return json_resp(&json!({"error": "not_found"}), 404);
    };
    let ct = probe
        .headers()
        .get("Content-Type")?
        .unwrap_or_else(|| "application/octet-stream".to_string());

    if total > 0 && total <= FULL_CACHE_MAX {
        // Butun fayl qo'limizda (eng ko'pi 12 MB) — keshlaymiz.
        let bytes = probe.bytes().await?;
        let len = bytes.len();
        if !bytes.is_empty() {
            let mut to_cache = Response::from_bytes(bytes.clone())?;
            {
                let h = to_cache.headers_mut();
                h.set("Content-Type", &ct)?;
                h.set("Content-Length", &len.to_string())?;
                h.set("Accept-Ranges", "bytes")?;
                h.set("Cache-Control", &format!("public, max-age={CHUNK_CACHE_SECONDS}"))?;
                h.set("X-Total-Size", &total.to_string())?;
            }
            let _ = cache.put(&key, to_cache).await;
        }
        let mut resp = Response::from_bytes(bytes)?.with_status(200);
        set_cors(&mut resp);
        let h = resp.headers_mut();
        h.set("Content-Type", &ct)?;
        h.set("Accept-Ranges", "bytes")?;
        h.set("Cache-Control", CLIENT_CACHE)?;
        h.set("Content-Length", &len.to_string())?;
        return Ok(resp);
    }

    // Katta fayl Range'siz so'ralgan — oqim orqali o'tkazamiz.
    // ── KATTA FAYL HAM KESH ORQALI ──────────────────────────────
    //
    // TALAB (foydalanuvchi): "B2'dagi barcha fayllar 1000 kunga
    // keshlansin". 12 MiB dan katta faylni OraliQSIZ so'raganda u
    // ilgari B2'dan to'g'ridan-to'g'ri uzatilar va keshlanmasdi.
    // Endi fayl isitish oynasiga (1000 kun) ko'chiriladi va o'sha
    // yerdan beriladi; keyingi so'rovlar B2'ga umuman bormaydi.
    // Oynadan katta (480 MiB+) fayl oraliqsiz so'ralmaydi (pleyer ham,
    // yuklab olish ham oraliq bilan ishlaydi) — u holda eski yo'l.
    if total > 0 && total <= WARM_WINDOW {
        let _ = b2_warm(env, file_name, 0, false).await;
        if let Some(r) = media_from_cache(file_name, None).await? {
            return Ok(r);
        }
    }

    let last = total.saturating_sub(1);
    let Some((mut b2, _)) = b2_fetch_range(env, file_name, 0, last).await? else {
        return json_resp(&json!({"error": "not_found"}), 404);
    };
    let mut resp = match (total, b2.body()) {
        (t, ResponseBody::Stream(rs)) if t > 0 => {
            let readable = fixed_length_stream(&rs.clone(), t)?;
            Response::from_body(ResponseBody::Stream(readable))?.with_status(200)
        }
        _ => Response::from_stream(b2.stream()?)?.with_status(200),
    };
    set_cors(&mut resp);
    let h = resp.headers_mut();
    h.set("Content-Type", &ct)?;
    h.set("Accept-Ranges", "bytes")?;
    h.set("Cache-Control", CLIENT_CACHE)?;
    if total > 0 {
        h.set("Content-Length", &total.to_string())?;
    }
    Ok(resp)
}

/// B2'dan bitta faylni o'chirish. Qiymat bare fayl nomi (yangi format)
/// yoki eski to'liq URL bo'lishi mumkin — ikkalasi ham qo'llab-quvvatlanadi.
///
/// Natijaga qaralmaydigan joylar uchun (anime/epizod o'chirilganda).
async fn b2_delete(env: &Env, value: &str) {
    let _ = b2_delete_checked(env, value).await;
    // Fayl Telegram kanalida ham bo'lsa — o'sha post ham o'chadi
    // (`tg_forget_file`). Rasmlar kabi Telegram'da yo'q fayllar
    // uchun bu bitta bo'sh SELECT.
    tg_forget_file(env, value).await;
}

/// O'shaning O'ZI, lekin NATIJANI QAYTARADI.
///
/// `true` — fayl o'chirildi YOKI omborda umuman yo'q edi (ikkalasi
/// ham "endi yo'q" degani). `false` — B2'ga yetib bo'lmadi yoki u
/// o'chirishni rad etdi.
///
/// NEGA KERAK: hisob o'chirilayotganda profil rasmi B2'da qolib
/// ketsa, uni endi HECH KIM o'chira olmaydi — bazadagi yagona
/// havola ham o'chib ketgan bo'ladi. Ya'ni fayl abadiy yotib,
/// ombor uchun pul yeb turadi. Shu sabab u yerda natija
/// TEKSHIRILADI.
async fn b2_delete_checked(env: &Env, value: &str) -> bool {
    if value.is_empty() { return true; }
    let file_name = match value.find("/api/image/") {
        Some(p) => &value[p + 11..],
        None => value,
    };
    let auth = match b2_auth(env).await { Ok(a) => a, Err(_) => return false };
    let api_url = auth["apiInfo"]["storageApi"]["apiUrl"].as_str().unwrap_or("").to_string();
    let token = auth["authorizationToken"].as_str().unwrap_or("").to_string();
    let acct = auth["accountId"].as_str().unwrap_or("").to_string();
    let bid = match b2_bucket_id(&api_url, &token, &acct).await {
        Ok(id) => id,
        Err(_) => return false,
    };

    let mut h = Headers::new();
    let _ = h.set("Authorization", &token);
    let req = match Request::new_with_init(
        &format!("{api_url}/b2api/v3/b2_list_file_names?bucketId={bid}&prefix={file_name}&maxFileCount=1"),
        RequestInit::new().with_method(Method::Get).with_headers(h),
    ) { Ok(r) => r, Err(_) => return false };
    let mut r = match Fetch::Request(req).send().await { Ok(r) => r, Err(_) => return false };
    let d: Value = match r.json().await { Ok(d) => d, Err(_) => return false };
    // Fayl topilmadi — demak allaqachon yo'q. Bu XATO EMAS.
    let fid = match d["files"][0]["fileId"].as_str() {
        Some(id) => id.to_string(),
        None => return true,
    };

    let mut h2 = Headers::new();
    let _ = h2.set("Authorization", &token);
    let _ = h2.set("Content-Type", "application/json");
    let req2 = match Request::new_with_init(
        &format!("{api_url}/b2api/v3/b2_delete_file_version"),
        RequestInit::new().with_method(Method::Post).with_headers(h2)
            .with_body(Some(json!({"fileName": file_name, "fileId": fid}).to_string().into())),
    ) { Ok(r) => r, Err(_) => return false };
    match Fetch::Request(req2).send().await {
        Ok(resp) => resp.status_code() == 200,
        Err(_) => false,
    }
}

/// So'rov manzilida ishlatish uchun eng zarur belgilarni
/// o'zgartiradi (B2 fayl nomlari odatda oddiy, lekin bo'sh joy
/// va `+` uchrashi mumkin).
fn urlencoding(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for ch in v.chars() {
        match ch {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' | '/' => out.push(ch),
            _ => {
                let mut buf = [0u8; 4];
                for b in ch.encode_utf8(&mut buf).as_bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    out
}

// ── FONDAGI ISHLAR (Ample ish yurituvchisi) ─────────────────────
//
// TALAB (foydalanuvchi): og'ir amallar (o'chirish va shunga o'xshash) worker'da emas, Ample'da to'liq bajarilsin; worker faqat qabul qiladi va tugagach
// ilovaga habar beradi. Bazadagi yozuvlar darhol o'chadi (ilova to'g'ri ko'radi), fayl/kanal tozalash esa `async_jobs` navbatiga tushadi.
// Ample'dagi `jobrunner` (`ARUmultiplatform/jobrunner`) `/api/vd/jobstep` ni takror chaqirib ishni qismlarga bo'lib bajaradi (har qism Cloudflare 50 so'rov
// chegarasiga sig'adi); tugagach `async_jobs` belgisi yangilanadi va ilova jonli yangilanish orqali biladi. `JOBS_URL` (`ci/JOBS_URL`) bo'lmasa — cron qayta uriniladi.

/// Bir qismda tozalanadigan fayllar soni (har fayl ~10 so'rov).
const JOB_BATCH: usize = 3;

/// `rows` dagi (nom ustuni, xabar raqamlari ustuni) juftliklaridan tozalash elementlari: `{"n": nom, "m": "xabar,xabar"}`. Xabar raqamlari qator o'chirilishidan OLDIN olinadi.
fn cleanup_items(rows: &[Value], specs: &[(&str, &str)]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for r in rows {
        for (nc, mc) in specs {
            let n = r[*nc].as_str().unwrap_or("").trim().to_string();
            if n.is_empty() || out.iter().any(|x| x["n"] == json!(n)) {
                continue;
            }
            out.push(json!({"n": n, "m": r[*mc].as_str().unwrap_or("")}));
        }
    }
    out
}

/// Kanal posti kollajlari (saqlash kanalidagi shifrlangan hujjat, `tg_files` da `collage_<a>_<s>_<e>.bin`): qism(lar) o'chganda ular ham tozalanadi.
fn collage_items(rows: &[Value]) -> Vec<Value> {
    rows.iter().filter(|r| jint(r, "collage_msg") > 0 && jint(r, "anime_id") > 0)
        .map(|r| json!({"n": format!("collage_{}_{}_{}.bin", jint(r, "anime_id"), jint(r, "season_id"), jint(r, "epizod_id")), "m": ""}))
        .collect()
}

/// Tozalash ishini navbatga qo'yadi va Ample ish yurituvchisini uyg'otadi (`JOBS_URL`).
async fn job_enqueue_cleanup(env: &Env, items: Vec<Value>) {
    if items.is_empty() {
        return;
    }
    let _ = turso_exec(env,
        "CREATE TABLE IF NOT EXISTS async_jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, payload TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'queued',
          cursor INTEGER NOT NULL DEFAULT 0, total INTEGER NOT NULL DEFAULT 0, err TEXT NOT NULL DEFAULT '', created INTEGER NOT NULL, updated INTEGER NOT NULL)", vec![]).await;
    let now = now_ms();
    let _ = turso_exec(env,
        "INSERT INTO async_jobs (kind, payload, state, total, created, updated) VALUES ('cleanup', ?, 'queued', ?, ?, ?)",
        vec![TursoArg::text(&json!({"items": items}).to_string()), TursoArg::int(items.len() as i64), TursoArg::int(now), TursoArg::int(now)]).await;
    jobs_kick(env).await;
}

/// Ample ish yurituvchisini uyg'otadi: u worker'ning `/api/vd/jobstep` ini ENCODE_TOKEN bilan takror chaqiradi (token xotirada, saqlanmaydi).
pub(crate) async fn jobs_kick(env: &Env) -> bool {
    let url = jobs_url_raw(env);
    let token = tg_secret(env, "ENCODE_TOKEN");
    if url.trim().is_empty() || token.is_empty() {
        return false;
    }
    let mut h = Headers::new();
    let _ = h.set("Content-Type", "application/json");
    let body = json!({"token": token}).to_string();
    let Ok(rq) = Request::new_with_init(&format!("{}/kick", url.trim().trim_end_matches('/')),
        RequestInit::new().with_method(Method::Post).with_headers(h).with_body(Some(body.into()))) else { return false };
    Fetch::Request(rq).send().await.map(|r| r.status_code() < 300).unwrap_or(false)
}

/// Cron (har daqiqada): navbatda tugamagan ish bo'lsa ish yurituvchi qayta uyg'otiladi (u o'lib qolgan yoki uxlagan bo'lishi mumkin).
async fn jobs_cron(env: &Env) {
    if jobs_url_raw(env).trim().is_empty() {
        // Ish yurituvchi sozlanmagan: zaxira — worker o'zi cron'da bir qismni bajaradi (fayllar yetim qolmasin).
        let _ = job_step(env).await;
        return;
    }
    let pending = turso_exec(env, "SELECT COUNT(*) AS n FROM async_jobs WHERE state IN ('queued','running')", vec![]).await
        .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "n")).unwrap_or(0);
    if pending > 0 {
        jobs_kick(env).await;
    }
}

/// Navbatdagi eng eski ishning keyingi qismini bajaradi. Javob: `{idle}` (ish yo'q) yoki `{job, cursor, total, done}`.
pub(crate) async fn job_step(env: &Env) -> Value {
    let Some(row) = turso_exec(env, "SELECT id, payload, cursor, total FROM async_jobs WHERE state IN ('queued','running') ORDER BY id LIMIT 1", vec![]).await
        .ok().and_then(|r| first_row(&r)) else {
        return json!({"ok": true, "idle": true});
    };
    let (id, cursor) = (jint(&row, "id"), jint(&row, "cursor").max(0) as usize);
    let payload: Value = serde_json::from_str(row["payload"].as_str().unwrap_or("{}")).unwrap_or(json!({}));
    let items = payload["items"].as_array().cloned().unwrap_or_default();
    let end = (cursor + JOB_BATCH).min(items.len());
    for it in &items[cursor.min(items.len())..end] {
        let name = it["n"].as_str().unwrap_or("");
        vd::forget_known(env, name, it["m"].as_str().unwrap_or("")).await;
        b2_delete(env, name).await;
    }
    let done = end >= items.len();
    let _ = turso_exec(env, "UPDATE async_jobs SET cursor=?, state=?, updated=? WHERE id=?",
        vec![TursoArg::int(end as i64), TursoArg::text(if done { "done" } else { "running" }), TursoArg::int(now_ms()), TursoArg::int(id)]).await;
    if done {
        // Tugadi: o'zgarish belgisi yangilanadi — ulangan ilovalar jonli yangilanish orqali biladi.
        marks_bump(env, &["async_jobs".to_string()]).await;
    }
    json!({"ok": true, "idle": false, "job": id, "cursor": end, "total": items.len(), "done": done})
}

async fn b2_delete_epizod_files(env: &Env, ep: &Value) {
    for k in &["url_360p", "url_480p", "url_720p", "url_1080p"] {
        let u = ep[k].as_str().unwrap_or("");
        if !u.is_empty() { b2_delete(env, u).await; }
    }
}

// ── season_db yordamchi ──────────────────────────────────────

fn season_fields(b: &Value) -> (i64, i64, String, String, String, String, String, String, String, String, String, String) {
    (
        b["bolim_id"].as_i64().unwrap_or(0),
        b["season_id"].as_i64().unwrap_or(0),
        b["photo_url"].as_str().unwrap_or("").to_string(),
        b["nomi"].as_str().unwrap_or("").to_string(),
        b["studio"].as_str().unwrap_or("").to_string(),
        b["tarjimon"].as_str().unwrap_or("").to_string(),
        b["yili"].as_str().unwrap_or("").to_string(),
        b["janri"].as_str().unwrap_or("").to_string(),
        b["turi"].as_str().unwrap_or("").to_string(),
        b["holati"].as_str().unwrap_or("").to_string(),
        b["tavsif"].as_str().unwrap_or("").to_string(),
        b["anime_id"].as_str().map(|s| s.to_string())
            .or_else(|| b["anime_id"].as_i64().map(|n| n.to_string()))
            .unwrap_or_default(),
    )
}

/// Janrlar ro'yxati: ilova `janrlar: ["Drama", ...]` yuboradi,
/// eski versiyalar esa vergul bilan ajratilgan matn (`janri`).
/// Ikkalasi ham qabul qilinadi.
fn janr_list(b: &Value, janri_text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(arr) = b["janrlar"].as_array() {
        for v in arr {
            if let Some(t) = v.as_str() {
                let t = t.trim();
                if !t.is_empty() && !out.iter().any(|x| x == t) {
                    out.push(t.to_string());
                }
            }
        }
    }
    if out.is_empty() {
        for part in janri_text.split(',') {
            let t = part.trim();
            if !t.is_empty() && !out.iter().any(|x| x == t) {
                out.push(t.to_string());
            }
        }
    }
    // Alifbo tartibida — ilovadagi tugmalar bilan bir xil ko'rinsin.
    out.sort();
    // Ro'yxat qirqilmaydi (`janri` matni to'liq saqlanadi); `season_janr` ga
    // faqat dastlabki `JANR_SLOTS` tasi yoziladi (`save_janrs`).
    out
}

/// `season_janr` dagi janr ustunlari soni.
const JANR_SLOTS: usize = 20;

/// Bo'limning janrlarini BITTA qatorga yozadi.
///
/// Ilgari bu bog'lovchi jadval edi va har janr uchun alohida qator
/// yozilardi (bitta bo'lim = 4-5 qator, 5-6 so'rov). Endi bitta
/// bo'lim = BITTA qator va BITTA so'rov: tanlangan janrlar
/// `janr_1 ... janr_10` ustunlariga ketma-ket joylashadi, qolgani
/// bo'sh qoladi. Janr olib tashlansa qator qaytadan yoziladi —
/// ya'ni "bo'sh ustunga yozish" o'zi-o'zidan hal bo'ladi.
async fn save_janrs(env: &Env, anime_id: i64, season_id: i64, janrs: &[String]) {
    let mut args = vec![TursoArg::int(anime_id), TursoArg::int(season_id)];
    for i in 0..JANR_SLOTS {
        args.push(TursoArg::text(janrs.get(i).map(|s| s.as_str()).unwrap_or("")));
    }
    let cols: Vec<String> = (1..=JANR_SLOTS).map(|i| format!("janr_{i}")).collect();
    let marks = vec!["?"; JANR_SLOTS + 2].join(",");
    let sets: Vec<String> = cols.iter().map(|c| format!("{c}=excluded.{c}")).collect();
    let sql = format!(
        "INSERT INTO season_janr (anime_id,season_id,{}) VALUES ({marks})
         ON CONFLICT(anime_id,season_id) DO UPDATE SET {}",
        cols.join(","), sets.join(","));
    let _ = turso_exec(env, &sql, args).await;
}

/// Yosh chegarasini har qanday ko'rinishdan songa aylantiradi.
///
/// TALAB (foydalanuvchi): "yosh chegarasi bitta BO'LIM uchun amal
/// qiladi" — ya'ni u `season_db` ga yoziladi, qismlarga emas.
///
/// `18`, `"18"`, `"18+"`, `""` — hammasi to'g'ri o'qiladi. Mantiqsiz
/// qiymat (manfiy yoki 21 dan katta) NOLGA tushadi, ya'ni
/// kartochkada belgi umuman ko'rsatilmaydi.
fn yosh_of(v: &Value) -> i64 {
    let n = match v {
        Value::Number(_) => v.as_i64().unwrap_or(0),
        Value::String(t) => t
            .trim()
            .trim_end_matches('+')
            .trim()
            .parse::<i64>()
            .unwrap_or(0),
        _ => 0,
    };
    // Admin raqamni QO'LDA yozadi, shu sabab oraliq keng: 1 dan
    // 99 gacha. Undan tashqarisi (xato bosilgan raqam) 0 bo'ladi —
    // ya'ni kartochkada belgi umuman ko'rsatilmaydi.
    if (1..=99).contains(&n) { n } else { 0 }
}

/// `epizod_db` ga yoziladigan maydonlar.
///
/// Tuple emas, STRUKTURA: ustunlar soni 20 dan oshdi (4 sifat x 2 +
/// 10 ta intro) va tartibda adashish oson bo'lardi.
struct EpizodFields {
    number: i64,
    name: String,
    /// Har sifat (360p, 480p, 720p, 1080p): (fayl nomi, hajm baytda,
    /// kalit). Kalit faqat YANGI yuklangan fayl uchun keladi — bo'sh
    /// bo'lsa va nom o'zgarmagan bo'lsa bazadagisi saqlanadi (PUT).
    media: [(String, i64, String); 4],
    /// `intro_1 ... intro_10` — admin yozgan MATN (`"5:14"`).
    /// Bo'sh satr = belgilanmagan.
    intros: [String; INTRO_SLOTS],
}

/// Qism sifatlari — `epizod_db` dagi tartibda.
const QUALITIES: [&str; 4] = ["360p", "480p", "720p", "1080p"];

/// Hajm: son (bayt). Eski ilova matn yuborsa ("12.34 MB") — 0.
fn size_bytes(v: &Value) -> i64 {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|t| t.trim().parse::<i64>().ok()))
        .unwrap_or(0)
        .max(0)
}

/// AES-128 kaliti: aniq 32 ta hex belgi.
fn valid_file_key(k: &str) -> bool {
    // UZ: 32 belgi = AES-128 kaliti, 64 belgi = AES-256 kaliti. EN: 32 hex = AES-128 key, 64 hex = AES-256 key.
    (k.len() == 32 || k.len() == 64) && k.chars().all(|c| c.is_ascii_hexdigit())
}

/// UZ: 2 GB dan katta asl video Telegram'ga qismlab yuklanadi: qism nomi `<asl>.p<tartib>` (`origin_part_name`).
/// EN: an origin video over 2 GB is uploaded in parts named `<origin>.p<index>`.
pub(crate) fn origin_part_name(origin: &str, idx: usize) -> String {
    format!("{origin}.p{idx}")
}

/// `<asl>.p<tartib>` nomidan tartib raqami (boshqa nom bo'lsa `None`). EN: index from a part name.
pub(crate) fn origin_part_index(origin: &str, name: &str) -> Option<usize> {
    let rest = name.strip_prefix(origin)?.strip_prefix(".p")?;
    if rest.is_empty() || !rest.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    rest.parse().ok()
}

/// Asl videoning qismlari: `(nom, xabar)` tartib bo'yicha. Bitta fayl bo'lsa — bo'sh. EN: ordered `(name, msg_id)` parts; empty for a single file.
pub(crate) async fn origin_part_rows(env: &Env, origin: &str) -> Vec<(String, i64)> {
    let esc: String = origin.chars().flat_map(|c| if matches!(c, '%' | '_' | '\\') { vec!['\\', c] } else { vec![c] }).collect();
    // Bir martalik baza uzilishi bo'laklar ro'yxatini "bo'sh" qilib qo'ymasin (kodlovchi shunda asl videoni noto'g'ri joydan qidirib to'xtardi): 1 marta qayta uriniladi.
    let q = "SELECT file_name, msg_id FROM tg_files WHERE file_name LIKE ? ESCAPE '\\'";
    let arg = format!("{esc}.p%");
    let mut res = turso_exec(env, q, vec![TursoArg::text(&arg)]).await;
    if res.is_err() {
        res = turso_exec(env, q, vec![TursoArg::text(&arg)]).await;
    }
    let mut v: Vec<(usize, String, i64)> = res.map(|r| rows_of(&r)).unwrap_or_default().into_iter()
        .filter_map(|r| {
            let n = r["file_name"].as_str()?.to_string();
            Some((origin_part_index(origin, &n)?, n, r["msg_id"].as_i64()?))
        }).collect();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|(_, n, m)| (n, m)).collect()
}

/// Anibla videosi Bot API orqali ALOHIDA kanalga ~18 MiB li qismlarda yuklanganda (`tool/anibla/botparts.py`) qism xabar raqamlari `tg_files` da shu qadar
/// siljitib saqlanadi: asosiy kanal xabarlari bilan to'qnashmasin. Kod: `msg >= BOT_OFFSET` — qism Bot API kanalida (`ANIBLA_PARTS_CH`).
/// EN: message ids of Bot-API parts are stored shifted by this offset in `tg_files` so they never collide with main-channel ids.
pub(crate) const BOT_OFFSET: i64 = 10_000_000_000;

/// Bot API kanalidagi qism xabarlarini o'chiradi (`deleteMessages` — bitta so'rovda 100 tagacha: worker'da subrequest chegarasi bor). EN: bulk-deletes Bot-API part messages.
pub(crate) async fn anibla_parts_delete(env: &Env, ids: &[i64]) {
    let (tok, ch) = (tg_secret(env, "ANIBLA_PARTS_BOT"), tg_secret(env, "ANIBLA_PARTS_CH"));
    let Ok(chat) = ch.parse::<i64>() else { return };
    if tok.is_empty() {
        return;
    }
    for chunk in ids.chunks(100) {
        let _ = tg_api_tok(&tok, "deleteMessages", json!({"chat_id": chat, "message_ids": chunk})).await;
    }
}

/// Asl videoning qismlari Bot API `file_id` lari (tartib bilan); qismlar Bot API kanalida bo'lmasa yoki to'liq bo'lmasa — bo'sh. EN: ordered Bot API file_ids, empty if not a Bot-API origin.
pub(crate) async fn origin_fids(env: &Env, origin: &str) -> Vec<String> {
    let rows = origin_part_rows(env, origin).await;
    if rows.is_empty() || rows.iter().any(|(_, m)| *m < BOT_OFFSET) {
        return Vec::new();
    }
    let esc: String = origin.chars().flat_map(|c| if matches!(c, '%' | '_' | '\\') { vec!['\\', c] } else { vec![c] }).collect();
    let q = "SELECT file_name, fid FROM bot_parts WHERE file_name LIKE ? ESCAPE '\\'";
    let arg = format!("{esc}.p%");
    let mut res = turso_exec(env, q, vec![TursoArg::text(&arg)]).await;
    if res.is_err() {
        res = turso_exec(env, q, vec![TursoArg::text(&arg)]).await;
    }
    let mut v: Vec<(usize, String)> = res.map(|r| rows_of(&r)).unwrap_or_default().into_iter()
        .filter_map(|r| Some((origin_part_index(origin, r["file_name"].as_str()?)?, r["fid"].as_str()?.to_string())))
        .collect();
    v.sort_by_key(|x| x.0);
    if v.len() != rows.len() {
        return Vec::new();
    }
    v.into_iter().map(|(_, f)| f).collect()
}

/// Kodlovchiga beriladigan qism xabarlari (tartib bilan); bitta fayl bo'lsa bo'sh ro'yxat. EN: ordered part message ids for the encoder.
pub(crate) async fn origin_parts(env: &Env, origin: &str) -> Vec<i64> {
    origin_part_rows(env, origin).await.into_iter().map(|(_, m)| m).collect()
}

/// Bot API qismi `file_id` hali yaroqlimi? Qism xabari kanaldan o'chirilgan bo'lsa `getFile`
/// "wrong file_id or the file is temporarily unavailable" bilan 400 qaytaradi — kodlovchi shunday
/// xato bilan 5 marta urinib to'xtaydi (Bleach 348). `ANIBLA_PARTS_BOT` bo'lmasa tekshiruv o'tkazilmaydi.
/// EN: is the Bot-API part file_id still usable? A deleted channel message makes `getFile` fail with 400.
/// getFile tekshiruv natijasi: `Ok` — yaroqli; `Lost(reason)` — aniq yo'qolgan;
/// `Transient(reason)` — vaqtinchalik xato (yaroqli deb olinadi, lekin SABAB jurnalga yoziladi).
pub(crate) enum FidCheck { Ok, Lost(String), Transient(String) }

/// UZ: "asl video yo'qoldi" XATOSI jurnalga yoziladi — qayta yuklashga sabab bo'lgan
/// asl xato matni shu yerda to'planadi, keyin o'qib tahlil qilinadi.
async fn origin_fail_log_write(env: &Env, a: i64, s: i64, e: i64, origin: &str, reason: &str, confirmed: bool) {
    let r: String = reason.chars().take(400).collect();
    let _ = turso_exec(env,
        "INSERT INTO origin_fail_log (anime_id, season_id, epizod_id, origin, reason, confirmed, created_at)
         VALUES (?,?,?,?,?,?,?)",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(origin),
             TursoArg::text(&r), TursoArg::int(if confirmed { 1 } else { 0 }), TursoArg::int(now_ms())]).await;
}

pub(crate) async fn bot_fid_check(env: &Env, fid: &str) -> FidCheck {
    let tok = tg_secret(env, "ANIBLA_PARTS_BOT");
    if tok.is_empty() {
        return FidCheck::Ok; // tekshirib bo'lmasa — eski xatti-harakat (ish beriladi)
    }
    // UZ: qismlar bir nechta bot bilan yuklanadi (`tool/anibla/bots.enc`) va `file_id` HAR BIR
    // botga xos — shuning uchun barcha tokenlar sinaladi; biri tanisa — qism yaroqli.
    let mut toks = vec![tok];
    for t in tg_secret(env, "ANIBLA_PARTS_BOTS").split(',') {
        let t = t.trim().to_string();
        if !t.is_empty() && !toks.contains(&t) {
            toks.push(t);
        }
    }
    let mut last = String::new();
    let mut lost = true;
    for t in &toks {
        match tg_api_tok(t, "getFile", json!({"file_id": fid})).await {
            Ok(v) if v["file_path"].as_str().is_some() => return FidCheck::Ok,
            Ok(_) => {
                last = "getFile javobida file_path yo'q".into();
                lost = false;
            }
            Err(e) => {
                let m = e.to_string();
                let ml = m.to_ascii_lowercase();
                // UZ: 429/5xx/tarmoq xatosi — VAQTINCHALIK: "yo'qoldi" deb hisoblanmaydi, aks holda
                // o'nlab qismlarning asl videolari BEKORGA qayta yuklanar edi (One Piece sikli).
                // Faqat aniq "wrong file_id / unavailable" xatosi yaroqsizlikning dalili.
                if !(ml.contains("wrong file_id") || ml.contains("wrong file id") || ml.contains("unavailable")) {
                    console_log!("bot_fid_check: vaqtinchalik xato ({m}) — yaroqli deb olindi");
                    return FidCheck::Transient(m);
                }
                last = m;
            }
        }
    }
    if lost { FidCheck::Lost(last) } else { FidCheck::Transient(last) }
}

pub(crate) async fn bot_fid_ok(env: &Env, fid: &str) -> bool {
    !matches!(bot_fid_check(env, fid).await, FidCheck::Lost(_))
}

/// UZ: "asl video yo'qoldi" belgisi 30 daqiqalik TASDIQ bilan ishlaydi: birinchi tekshiruvda faqat
/// vaqt yoziladi va ish navbatda qoladi; belgi 30 daqiqadan keyin ham takrorlansa — endi haqiqatan
/// yo'qolgan (qayta yuklashga tashlanadi). Vaqtinchalik Telegram xatolari (429/5xx/"temporarily
/// unavailable") 500 MB li fayllarni bekorga qayta yuklatmasin. Fayl yaroqli chiqsa belgi o'chadi.
/// EN: 30-minute confirmation before declaring an origin lost and re-downloading it.
const ORIGIN_FAIL_GRACE_MS: i64 = 30 * 60 * 1000;
async fn origin_fail_confirmed(env: &Env, a: i64, s: i64, e: i64) -> bool {
    let k = format!("ofail_{a}_{s}_{e}");
    let now = now_ms();
    let first = config_get(env, &k).await.and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
    if first == 0 {
        config_put(env, &k, &now.to_string()).await;
        return false;
    }
    now - first >= ORIGIN_FAIL_GRACE_MS
}
async fn origin_fail_clear(env: &Env, a: i64, s: i64, e: i64) {
    let _ = config_put(env, &format!("ofail_{a}_{s}_{e}"), "").await;
}

/// Asl video Bot API qismlari YO'QOLGAN (file_id yaroqsiz): ish navbatdan ATOMIK olib tashlanadi,
/// eskirgan yozuvlar tozalanadi va manba ma'lum bo'lsa video QAYTA YUKLASHGA (`anibla_jobs`) tushadi.
/// `true` — shu chaqiruv ishni hal qildi (boshqa workflow'lar uchun ish yo'qoldi).
async fn encode_origin_lost(env: &Env, a: i64, s: i64, e: i64, queued_at: i64, origin: &str) -> bool {
    // 4 ta sifat-workflow bir vaqtda xulosa qilsa — faqat BITTASI ishni oladi (atomik DELETE).
    // Tayyor sifatlar ro'yxati (`done`) shu yerda olinadi: qayta yuklangach faqat yetishmagan sifatlar kodlanadi.
    let gone = turso_exec(env,
        "DELETE FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=? RETURNING done",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(queued_at)]).await
        .ok().and_then(|r| first_row(&r)).map(|r| r["done"].as_str().unwrap_or("").to_string());
    let Some(done_keep) = gone else {
        return false;
    };
    // "Yo'qolish" belgisi tozalanadi: qayta yuklangach yangi grace davri boshlanadi.
    origin_fail_clear(env, a, s, e).await;
    let _ = turso_exec(env, "DELETE FROM encode_q WHERE anime_id=? AND season_id=? AND epizod_id=?",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await;
    // Qism yozuvidan asl video olinadi — yangi yuklama qayta bog'lanadi.
    let _ = turso_exec(env,
        "UPDATE epizod_db SET origin_video='', origin_key='', origin_size=0, origin_height=0
          WHERE anime_id=? AND season_id=? AND epizod_id=? AND origin_video=?",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(origin)]).await;
    // Eskirgan qism yozuvlari va `origin_src` tozalanadi (kanaldagi xabarlar allaqachon yo'q).
    if origin.starts_with("orig_") {
        tg_forget_file(env, origin).await;
    }
    let (an, sn) = encbot_titles(env, a, s).await
        .unwrap_or_else(|| (format!("anime #{a}"), format!("bo'lim #{s}")));
    let num = turso_exec(env,
        "SELECT epizod_number FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await.ok()
        .and_then(|r| first_row(&r)).and_then(|r| r["epizod_number"].as_i64()).unwrap_or(0);
    // Tayyor sifatlar qayta yuklangandan keyin ham saqlansin: `encbot_register` shu ro'yxatni o'qib,
    // faqat yetishmagan sifatlarni kodlashga qo'yadi va tayyor sifat fayllarini O'CHIRMAYDI.
    if num > 0 {
        let _ = turso_exec(env,
            "INSERT INTO encode_redo (anime_id,season_id,ep_number,done) VALUES (?,?,?,?)
             ON CONFLICT(anime_id,season_id,ep_number) DO UPDATE SET done=excluded.done",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(num), TursoArg::text(&done_keep)]).await;
    }
    // Qayta yuklash: manba saqlangan bo'lsa navbatga qo'yiladi (`anibla:` raw yoki `origin_src` dagisi).
    let raw = match origin.strip_prefix("anibla:") {
        Some(r) => Some((r.to_string(), format!("{a}/{s}/{num}"))),
        None => turso_exec(env, "SELECT raw, target FROM origin_src WHERE origin=?",
            vec![TursoArg::text(origin)]).await.ok()
            .and_then(|r| first_row(&r))
            .map(|r| (r["raw"].as_str().unwrap_or("").to_string(), r["target"].as_str().unwrap_or("").to_string()))
            .filter(|(raw, _)| !raw.is_empty()),
    };
    match raw {
        Some((raw, target)) => {
            // Raw (`anibla:` JSON yoki oddiy manzil) yangi yuklovchi manziliga resolve qilinadi:
            // JSON bo'lsa saytdan yangilanadi, oddiy manzil o'zgarmaydi.
            let (url, label) = anibla::resolve_origin(env, &raw).await;
            let caption = if label.is_empty() {
                format!("{an} · {sn} · {num}-qism (qayta yuklash)")
            } else {
                format!("{label} · {num}-qism (qayta yuklash)")
            };
            let ins = turso_exec(env,
                "INSERT INTO anibla_jobs (url, caption, file_name, chat, status_msg, queued_at, target) VALUES (?,?,?,?,?,?,?) RETURNING id",
                vec![TursoArg::text(&url), TursoArg::text(&caption), TursoArg::text(""),
                     TursoArg::int(ADMIN_TELEGRAM_ID), TursoArg::int(0), TursoArg::int(now_ms()),
                     TursoArg::text(&target)]).await;
            let k = anibla::kick(env).await;
            if ins.is_ok() {
                encode_notify(env, &format!(
                    "\u{1F504} <b>{}</b>, {}, {num}-qism — asl video qismlari kanaldan o'chibdi, video QAYTA YUKLASHGA navbatga qo'yildi.\n{k}",
                    html_escape(&an), html_escape(&sn))).await;
            } else {
                encode_notify(env, &format!(
                    "\u{274C} <b>{}</b>, {}, {num}-qism — asl video qismlari kanaldan o'chibdi, qayta yuklash navbatga qo'yilmadi. Qismni qayta qo'shing.",
                    html_escape(&an), html_escape(&sn))).await;
            }
        }
        None => {
            encode_notify(env, &format!(
                "\u{274C} <b>{}</b>, {}, {num}-qism — asl video qismlari kanaldan o'chibdi (file_id yaroqsiz). Kodlash navbatdan olib tashlandi; qismni qayta qo'shing (AniPeak/Anibla yuklash).",
                html_escape(&an), html_escape(&sn))).await;
        }
    }
    true
}

/// Cron: "wrong file_id" bilan allaqachon to'xtab qolgan eski ishlarni bir marta qayta yuklashga ko'chiradi
/// (Bleach 348 kabi tuzatishdan OLDIN xato bo'lib qolganlar). Ishlar shu yerda yeyiladi — takrorlanmaydi.
pub(crate) async fn origin_lost_sweep(env: &Env) {
    let res = turso_exec(env,
        "SELECT anime_id, season_id, epizod_id, queued_at, origin FROM encode_jobs
          WHERE state='error' AND (error LIKE '%wrong file_id%' OR error LIKE '%wrong file id%'
                                   OR error LIKE '%temporarily unavailable%')
          ORDER BY queued_at ASC LIMIT 3", vec![]).await.unwrap_or_default();
    for r in rows_of(&res) {
        let (a, s, e, q) = (jint(&r, "anime_id"), jint(&r, "season_id"), jint(&r, "epizod_id"), jint(&r, "queued_at"));
        let o = r["origin"].as_str().unwrap_or("").to_string();
        if o.is_empty() {
            continue;
        }
        encode_origin_lost(env, a, s, e, q, &o).await;
    }
}

/// Qism yozuvidan kalitlarni olib tashlaydi — ro'yxat hammaga
/// (va chekka keshga) beriladi, kalit esa faqat `/api/tg/deliver`
/// orqali, ruxsat tekshirilgach.
fn hide_keys(mut obj: Value) -> Value {
    if let Some(m) = obj.as_object_mut() {
        for q in QUALITIES {
            m.remove(&format!("key_{q}"));
        }
        // Asl videoning kaliti ham hammaga berilmaydi.
        m.remove("origin_key");
        m.remove("collage_file_id");
        m.remove("collage_msg");
        m.remove("collage_key");
    }
    obj
}

// ── ASL VIDEO: FAQAT SHIFRLANGANI KO'RSATILADI (2026-09-29) ───────
//
// Foydalanuvchi talabi: kodlash botidan kelgan asl video SHIFRLANMAGAN
// — u foydalanuvchining bot chatiga nusxalanganda Telegram'da ochiq
// ko'rinardi, shu sabab u ilovada ko'rsatilmaydi (faqat adminga).
// Ilova orqali yuklangan asl video esa shifrlangan (`origin_key` bor) —
// u kodlanguncha bo'sh sifat o'rnida ("Original") beriladi.
//
// KETMA-KETLIK: bo'limdagi qismlar raqam bo'yicha, birinchi TAYYOR
// BO'LMAGAN qismgacha ko'rsatiladi. Ya'ni 1-qism kodlangan, 2-qism
// kodlanmagan (shifrsiz asl), 3-qism shifrlangan asl bo'lsa — faqat
// 1-qism; 2-qism tayyor bo'lgach 3-qism ham ko'rinadi. Admin
// (`?all=1`) hammasini ko'radi.

/// Asl video qaysi sifat o'rnida — balandligi bo'yicha (noma'lum — 720p).
fn origin_slot(height: i64) -> &'static str {
    match height {
        h if h >= 900 => "1080p",
        h if h >= 600 => "720p",
        h if h >= 420 => "480p",
        h if h > 0 => "360p",
        _ => "720p",
    }
}

/// Shifrlangan asl videoni bo'sh sifat o'rniga qo'yadi. `hide_keys` dan
/// OLDIN chaqiriladi (unga `origin_key` kerak).
fn with_encrypted_origin(mut obj: Value) -> Value {
    let origin = obj["origin_video"].as_str().unwrap_or("").trim().to_string();
    let key = obj["origin_key"].as_str().unwrap_or("").trim().to_string();
    if origin.is_empty() || !valid_file_key(&key) {
        return obj;
    }
    let q = origin_slot(jint(&obj, "origin_height"));
    let size = jint(&obj, "origin_size");
    if let Some(m) = obj.as_object_mut() {
        let empty = m.get(&format!("url_{q}")).and_then(|v| v.as_str()).map(|v| v.is_empty()).unwrap_or(true);
        if empty {
            m.insert(format!("url_{q}"), json!(origin));
            m.insert(format!("size_{q}"), json!(size));
        }
    }
    obj
}

/// Qismda ko'rsatsa bo'ladigan video bormi (kodlangan sifat yoki
/// `with_encrypted_origin` qo'ygan shifrlangan asl video).
fn episode_ready(obj: &Value) -> bool {
    if QUALITIES.iter().any(|q| !obj[format!("url_{q}").as_str()].as_str().unwrap_or("").is_empty()) {
        return true;
    }
    // UZ: BOT BO'LAKLARI bilan yuklangan asl video ham "tayyor" — aks holda bitta
    // sifatlanmagan qism bo'lim ro'yxatini BIRINCHI qadamda to'xtatib, butun bo'lim
    // BO'SH ko'rinardi (One Piece: 1-qism shunday butun 333 qismni yashirgan edi).
    // EN: an origin uploaded as bot parts counts as playable too — otherwise one
    // not-yet-encoded episode makes the whole season look empty.
    let ov = obj["origin_video"].as_str().unwrap_or("");
    if ov.is_empty() {
        return false;
    }
    let oklen = obj["origin_key"].as_str().unwrap_or("").len();
    let osz = obj["origin_size"].as_i64().unwrap_or(0);
    oklen == 32 || oklen == 64 || osz > 0
}

/// `epizod_db` dagi intro ustunlari soni — 5 ta juftlik.
const INTRO_SLOTS: usize = 10;

fn epizod_fields(b: &Value) -> EpizodFields {
    let s = |k: &str| b[k].as_str().unwrap_or("").to_string();
    // Ilova matn yuboradi (`"5:14"`). Eski versiya son yuborgan
    // bo'lsa ham yiqilmaydi — u ham matnga aylantiriladi.
    let mut intros: [String; INTRO_SLOTS] = Default::default();
    for (i, slot) in intros.iter_mut().enumerate() {
        let v = &b[format!("intro_{}", i + 1)];
        *slot = match v.as_str() {
            Some(t) => t.trim().to_string(),
            None => v.as_i64().map(|n| n.to_string()).unwrap_or_default(),
        };
    }
    EpizodFields {
        number: b["epizod_number"].as_i64().unwrap_or(0),
        name: s("epizod_name"),
        media: QUALITIES.map(|q| {
            let key = s(&format!("key_{q}")).to_ascii_lowercase();
            (
                bare_name(&s(&format!("url_{q}"))),
                size_bytes(&b[format!("size_{q}")]),
                if valid_file_key(&key) { key } else { String::new() },
            )
        }),
        intros,
    }
}

// ═══════════════════════════════════════════════════════════════
//  RO'YXATLAR CHEKKADA (CLOUDFLARE) KESHLANMAYDI (2026-09-29)
// ═══════════════════════════════════════════════════════════════
//
// Foydalanuvchi talabi: "Cloudflare keshni o'chirib tashla, keragi
// yo'q". Kesh faqat yozuv bo'lgan data-markazda tozalanardi —
// GitHub Actions / kodlash boti yozgan o'zgarish foydalanuvchiga
// kechikib yetardi. Endi har ro'yxat so'rovi bazadan olinadi.


// ══════════════════════════════════════════════════════════════
//  TELEGRAM ORQALI KIRISH
// ══════════════════════════════════════════════════════════════
//
// OQIM (foydalanuvchi nuqtai nazaridan):
//
//   1. Profil sahifasida "Telegram orqali kirish" bosiladi.
//   2. Ilova POST /api/auth/telegram/start yuboradi va 16 xonali
//      bir martalik token oladi.
//   3. Ilova https://t.me/<bot>?start=<token> manzilini ochadi —
//      Telegram ilovasi ochiladi va START tugmasi ko'rinadi.
//   4. START bosilganda Telegram BIZNING webhook'imizga xabar
//      yuboradi. Worker tokenni topadi, foydalanuvchini bazada
//      yaratadi (yoki topadi) va unga sessiya ochadi.
//   5. Ilova (fon'da 2 soniyada bir marta, hamda Telegram'dan
//      qaytgan zahoti) GET /api/auth/telegram/status?token=... ni
//      so'raydi va sessiya tokenini oladi. Kirish tugadi.
//
// XAVFSIZLIK:
//   • Bot tokeni FAQAT worker ichida (Cloudflare secret). Ilovaga
//     hech qachon yuborilmaydi — APK'ni ochib olib bo'lmaydi.
//   • Webhook'ga kelgan har bir so'rov `X-Telegram-Bot-Api-Secret-
//     Token` sarlavhasi bo'yicha tekshiriladi. Sirni worker o'zi
//     BIR MARTA yaratadi va app_config jadvalida saqlaydi, ya'ni
//     qo'lda qo'shiladigan qo'shimcha secret kerak emas.
//   • Login token bir martalik va 5 daqiqa yashaydi.
//   • Avatar Telegram'dan WORKER orqali uzatiladi (/api/avatar/:id)
//     — Telegram'ning fayl manzilida bot tokeni bo'lgani uchun u
//     manzil hech qachon ilovaga chiqarilmaydi.

/// Kirish botining username'i.
///
/// ARUMEDIATV (foydalanuvchi talabi): bot nomi kodda QOTIRILMAYDI —
/// `TELEGRAM_BOT_TOKEN` qaysi botniki bo'lsa, username o'sha
/// botning `getMe` javobidan olinadi. Ilgari nom qo'lda yozilardi
/// va bot almashganda kirish havolasi eski botga olib borardi.
///
/// Natija izolyat umri davomida xotirada turadi (`getMe` har
/// so'rovda chaqirilmaydi); tarmoq xatosida bo'sh satr qaytadi va
/// keyingi chaqiruv qayta urinadi.
async fn bot_username(env: &Env) -> String {
    thread_local! {
        static NAME: core::cell::RefCell<String> = const { core::cell::RefCell::new(String::new()) };
    }
    let cached = NAME.with(|n| n.borrow().clone());
    if !cached.is_empty() {
        return cached;
    }
    let name = tg_api(env, "getMe", json!({}))
        .await
        .ok()
        .and_then(|me| me["username"].as_str().map(|s| s.to_string()))
        .unwrap_or_default();
    if !name.is_empty() {
        NAME.with(|n| *n.borrow_mut() = name.clone());
    }
    name
}

/// Login tokeni necha millisekund yashaydi (5 daqiqa).
const LOGIN_TOKEN_TTL_MS: i64 = 5 * 60 * 1000;

/// Kirish tasdiqlangandan keyin ilova sessiyani olib ketishi uchun
/// qo'shimcha muhlat (tarmoq uzilib qolsa qayta so'ray oladi).
const LOGIN_CLAIM_TTL_MS: i64 = 5 * 60 * 1000;

/// BITTA HISOB UCHUN ENG KO'PI 4 TA QURILMA.
/// 5-chisi qo'shilganda ENG OLDIN onlayn bo'lgan (ya'ni eng uzoq
/// vaqt oldin ko'rilgan) sessiya hisobdan chiqarib tashlanadi.
const MAX_SESSIONS_PER_USER: i64 = 4;

/// Avatar chekka keshda necha soniya turadi (1 kun).
const AVATAR_CACHE_SECONDS: u64 = 24 * 60 * 60;

fn now_ms() -> i64 {
    Date::now().as_millis() as i64
}

/// Kriptografik tasodifiy hex satr (`crypto.randomUUID` asosida —
/// Workers muhitida har doim mavjud).
fn random_hex(len: usize) -> String {
    use worker::wasm_bindgen::{JsCast, JsValue};

    let mut out = String::new();
    let global = js_sys::global();
    if let Ok(crypto) = js_sys::Reflect::get(&global, &JsValue::from_str("crypto")) {
        if let Ok(f) = js_sys::Reflect::get(&crypto, &JsValue::from_str("randomUUID")) {
            if let Ok(f) = f.dyn_into::<js_sys::Function>() {
                while out.len() < len {
                    match f.call0(&crypto).ok().and_then(|v| v.as_string()) {
                        Some(s) => out.push_str(&s.replace('-', "")),
                        None => break,
                    }
                }
            }
        }
    }
    // Zaxira yo'l — `crypto` topilmasa (amalda bo'lmaydi).
    while out.len() < len {
        let r = js_sys::Math::random();
        out.push_str(&format!("{:08x}", (r * 4_294_967_295.0) as u32));
    }
    out.truncate(len);
    out
}

// ── app_config: kichik kalit/qiymat ombori ─────────────────────

/// Deyarli o'zgarmaydigan sozlamalar — izolyat xotirasida saqlanadi.
///
/// Worker hisoboti: `tg_webhook_secret` HAR BIR Telegram webhook'ida
/// bazadan o'qilardi (30 daqiqada 107 ta `app_config` o'qishi). Faqat
/// shu ro'yxatdagi kalitlar va faqat topilgan qiymat saqlanadi.
/// Admin suhbat holatlari (`chan_wait`, `encbot_target` va h.k.)
/// ATAYLAB saqlanmaydi: ular boshqa izolyatda o'zgaradi va eski qiymat
/// noto'g'ri amalga olib kelardi.
const CONFIG_MEMO_KEYS: &[&str] = &[
    "tg_webhook_secret", "tg_webhook_for", "tg_webhook_url",
    "encbot_secret", "encbot_webhook_for", "encode_log_chat",
    "mig_comment_media", "mig_origin_video", "mig_origin_key",
    "mig_encode_progress", "mig_origin_meta", "mig_chan_consent", "mig_acct_filter", "mig_hist_srv_at",
    "mig_anibla_target", "mig_post_src", "mig_season_davlat",
];
const CONFIG_MEMO_MS: i64 = 10 * 60 * 1000;

thread_local! {
    static CONFIG_MEMO: std::cell::RefCell<std::collections::HashMap<String, (String, i64)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

async fn config_get(env: &Env, key: &str) -> Option<String> {
    let memo = CONFIG_MEMO_KEYS.contains(&key);
    if memo {
        let now = now_ms();
        if let Some(v) = CONFIG_MEMO.with(|m| {
            m.borrow().get(key).filter(|(_, at)| now - *at < CONFIG_MEMO_MS).map(|(v, _)| v.clone())
        }) {
            saved("sozlama", 1);
            return Some(v);
        }
    }
    let v = config_get_db(env, key).await?;
    if memo {
        CONFIG_MEMO.with(|m| m.borrow_mut().insert(key.to_string(), (v.clone(), now_ms())));
    }
    Some(v)
}

async fn config_get_db(env: &Env, key: &str) -> Option<String> {
    let res = turso_exec(env, "SELECT cfg_value FROM app_config WHERE cfg_key=?",
        vec![TursoArg::text(key)]).await.ok()?;
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() { return None; }
    let v = row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![]))["cfg_value"]
        .as_str().unwrap_or("").to_string();
    if v.is_empty() { None } else { Some(v) }
}

async fn config_put(env: &Env, key: &str, value: &str) {
    CONFIG_MEMO.with(|m| m.borrow_mut().remove(key));
    let _ = turso_exec(env,
        "INSERT INTO app_config (cfg_key,cfg_value) VALUES (?,?)
         ON CONFLICT(cfg_key) DO UPDATE SET cfg_value=excluded.cfg_value",
        vec![TursoArg::text(key), TursoArg::text(value)]).await;
}

// ── Telegram Bot API ───────────────────────────────────────────

async fn tg_api(env: &Env, method: &str, body: Value) -> Result<Value> {
    let token = env.secret("TELEGRAM_BOT_TOKEN")?.to_string();
    tg_api_tok(&token, method, body).await
}

/// Bot API chaqiruvi — istalgan bot tokeni bilan (asosiy bot yoki
/// kodlash boti, `encbot_*`).
async fn tg_api_tok(token: &str, method: &str, body: Value) -> Result<Value> {
    let h = Headers::new();
    h.set("Content-Type", "application/json")?;
    let req = Request::new_with_init(
        &format!("https://api.telegram.org/bot{token}/{method}"),
        RequestInit::new().with_method(Method::Post).with_headers(h)
            .with_body(Some(body.to_string().into())),
    )?;
    let mut r = Fetch::Request(req).send().await?;
    let d: Value = r.json().await?;
    if d["ok"] != json!(true) {
        return Err(Error::RustError(format!(
            "Telegram xatosi ({method}): {}",
            d["description"].as_str().unwrap_or("noma'lum")
        )));
    }
    Ok(d["result"].clone())
}

/// Telegram HTML rejimida `< > &` belgilari maxsus. Foydalanuvchi
/// ismi ularni o'z ichiga olishi mumkin — qalqib chiqmasa, xabar
/// umuman yuborilmay qolardi.
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Botga xabar yuboradi. Xatolar e'tiborsiz — kirishning o'zi
/// xabar yuborilmagani uchun buzilmasligi kerak.
async fn tg_send(env: &Env, chat_id: i64, text: &str) {
    let _ = tg_api(env, "sendMessage", json!({
        "chat_id": chat_id,
        "text": text,
        "parse_mode": "HTML",
        "disable_web_page_preview": true,
    })).await;
}

/// Yordam xabari + Mini App'ni ochadigan tugma (`tma.rs`). Chat
/// pastidagi menyu tugmasi ham Mini App'ni ochadigan qilinadi.
async fn tg_send_help(env: &Env, chat_id: i64) {
    // Mini App tugma — hammaga asosiy sayt (`arumediatv.pages.dev`).
    let _ = tg_api(env, "setChatMenuButton", json!({
        "chat_id": chat_id,
        "menu_button": {"type": "web_app", "text": "ARUmediaTV", "web_app": {"url": tma::web_url_for(chat_id)}},
    })).await;
    let _ = tg_api(env, "sendMessage", json!({
        "chat_id": chat_id,
        "text": MSG_HELP,
        "parse_mode": "HTML",
        "disable_web_page_preview": true,
        "reply_markup": tma::open_button(chat_id),
    })).await;
}

/// Webhook SHU IZOLYATDA allaqachon ro'yxatdan o'tkazilganmi.
static WEBHOOK_READY: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// Webhook'ni Telegram'da BIR MARTA ro'yxatdan o'tkazadi.
///
/// Qo'lda hech narsa qilish shart emas: worker o'z domenini kelgan
/// so'rovdan biladi, shu sabab domen o'zgarsa ham o'zi moslashadi.
/// Sir (`secret_token`) ham shu yerda bir marta yaratilib bazaga
/// yoziladi.
async fn ensure_webhook(env: &Env, origin: &str) {
    use core::sync::atomic::Ordering;
    if WEBHOOK_READY.load(Ordering::Relaxed) { return; }

    let secret = match config_get(env, "tg_webhook_secret").await {
        Some(s) => s,
        None => {
            let fresh = random_hex(48);
            // INSERT OR IGNORE — ikki so'rov bir vaqtda kelsa ham
            // bazada BITTA sir qoladi, keyin uni qayta o'qiymiz.
            let _ = turso_exec(env,
                "INSERT OR IGNORE INTO app_config (cfg_key,cfg_value) VALUES (?,?)",
                vec![TursoArg::text("tg_webhook_secret"), TursoArg::text(&fresh)]).await;
            config_get(env, "tg_webhook_secret").await.unwrap_or(fresh)
        }
    };

    let url = format!("{origin}/api/telegram/webhook");

    // ── TOPILGAN XATO: BOT ALMASHSA WEBHOOK QO'YILMASDI ──────
    //
    // Ilgari bu yerda FAQAT manzil solishtirilardi. Bot
    // almashtirilganda manzil esa O'ZGARMAYDI — eski bot
    // allaqachon o'sha manzilga ro'yxatdan o'tgan bo'lardi.
    // Natijada tekshiruv "hammasi joyida" deb o'tkazib yuborar,
    // `setWebhook` YANGI botga hech qachon chaqirilmasdi.
    //
    // Oqibati: foydalanuvchi yangi botda START bosadi, Telegram
    // esa u bot uchun webhook bilmaydi — worker hech narsa
    // eshitmaydi va bot JIM qoladi. Aynan shu bo'ldi.
    //
    // Endi belgi ichiga BOTNING O'ZI ham kiradi. Bot tokeni
    // "<bot_id>:<sir>" ko'rinishida; ':' gacha bo'lgan qism —
    // botning IDsi va u sir EMAS (`getMe` ham shuni qaytaradi),
    // shu sabab uni belgida saqlash xavfsiz. Bot almashsa ID
    // o'zgaradi -> belgi mos kelmaydi -> webhook qayta qo'yiladi.
    let bot_id = env
        .secret("TELEGRAM_BOT_TOKEN")
        .ok()
        .map(|t| t.to_string())
        .and_then(|t| t.split(':').next().map(|s| s.to_string()))
        .unwrap_or_default();

    // Kalit ATAYLAB yangi (`tg_webhook_for`): eskisida faqat
    // manzil yotibdi va uni shu yerda qayta ishlatish eski
    // xatoni tirilishtirib qo'yishi mumkin edi.
    // `|v2`: kanal postlari (`channel_post`) ham kerak bo'ldi —
    // eski ro'yxatdan o'tish ularni olmasdi, shu sabab kalit
    // almashtirildi va webhook bir marta qayta o'rnatiladi.
    // `|v4`: majburiy obuna kanallari — `chat_member` (ochiq kanalga
    // qo'shildi), `chat_join_request` (yopiq kanalga so'rov) va adminning
    // kanal menyusidagi tugmalari (`callback_query`) ham kerak (`channels.rs`).
    let want = format!("{bot_id}|{url}|v4");
    if config_get(env, "tg_webhook_for").await.as_deref() == Some(want.as_str()) {
        WEBHOOK_READY.store(true, Ordering::Relaxed);
        return;
    }

    let res = tg_api(env, "setWebhook", json!({
        "url": url,
        "secret_token": secret,
        "allowed_updates": ["message", "channel_post", "edited_channel_post",
                            "chat_member", "chat_join_request", "my_chat_member",
                            "callback_query"],
        "drop_pending_updates": true,
    })).await;

    if res.is_ok() {
        config_put(env, "tg_webhook_for", &want).await;
        config_put(env, "tg_webhook_url", &url).await;
        WEBHOOK_READY.store(true, Ordering::Relaxed);
    }
}

// ── users_db ───────────────────────────────────────────────────

/// Yangi hisob uchun ID va BO'SH TURGAN ENG KICHIK raqam.
///
/// Qaytaradi: `(id, n)`. `id` — hisob raqami (oxirgi ID + 1,
/// anime/epizodlardagi bilan bir xil tartib). `n` — bazada hali
/// egallanmagan eng kichik son: undan `User n` (ism) va `user_n`
/// (username) yasaladi.
///
/// NEGA `n` alohida hisoblanadi (ID ning o'zi yetmaydimi?):
/// hisob o'chirilganda uning ID'si bo'shab qoladi va keyingi
/// odamga o'sha ID tegishi mumkin. Agar nom ID'dan yasalsa,
/// o'chirilgan odamning nomi yangi odamga tushib qolardi. Bu yerda
/// esa NOMLAR ro'yxati bo'yicha qidiriladi: `user_1` band bo'lsa
/// `user_2`, u ham band bo'lsa `user_3` va hokazo.
///
/// HAMMASI BITTA SO'ROVDA: bazaga ikki marta borish shart emas.
async fn next_user_slot(env: &Env) -> Result<(i64, i64)> {
    // `used` — allaqachon olingan `user_<raqam>` nomlaridagi raqamlar.
    // Faqat TO'LIQ raqamli quyruq hisobga olinadi (`user_7` — ha,
    // `user_7a` — yo'q), registr esa ahamiyatsiz: unikal indeks
    // `LOWER(username)` bo'yicha qurilgan, ya'ni `User_7` ham
    // `user_7` ni band qiladi.
    let res = turso_exec(env,
        "WITH used(n) AS (
             SELECT CAST(SUBSTR(username,6) AS INTEGER) FROM users_db
              WHERE LOWER(SUBSTR(username,1,5))='user_'
                AND LENGTH(username) > 5
                AND SUBSTR(username,6) NOT GLOB '*[^0-9]*'
         )
         SELECT
           (SELECT COALESCE(MAX(id),0)+1 FROM users_db) AS new_id,
           (SELECT COALESCE(MIN(c.n),1) FROM
                (SELECT 1 AS n UNION ALL SELECT n+1 FROM used) c
             WHERE c.n NOT IN (SELECT n FROM used)) AS free_n",
        vec![]).await?;
    let Some(row) = first_row(&res) else { return Ok((1, 1)) };
    Ok((
        row["new_id"].as_i64().unwrap_or(1).max(1),
        row["free_n"].as_i64().unwrap_or(1).max(1),
    ))
}

fn first_row(res: &Value) -> Option<Value> {
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() { return None; }
    Some(row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![])))
}

/// Telegram'dan kelgan `from` obyekti bo'yicha foydalanuvchini
/// topadi yoki yaratadi.
///
/// MAX(id)+1 usuli ikki odam AYNAN bir vaqtda ro'yxatdan o'tsa
/// to'qnashishi mumkin — shu sabab `telegram_id` va `id` UNIQUE
/// qilingan va bu yerda qayta urinish (retry) bor. Ya'ni bir xil
/// ID hech qachon ikki kishiga tegmaydi.
async fn upsert_user(env: &Env, from: &Value) -> Result<Value> {
    let tg_id = from["id"].as_i64().unwrap_or(0);
    if tg_id == 0 { return Err(Error::RustError("telegram_id yo'q".into())); }

    // ── ISM VA USERNAME TELEGRAMDAN OLINMAYDI ─────────────────
    //
    // Foydalanuvchi talabi. Telegramdan FAQAT `telegram_id` olinadi
    // (hisobni tanish uchun). Ism va username ILOVANING O'ZIDA hosil
    // qilinadi va keyingi kirishlarda USTIGA YOZILMAYDI — aks holda
    // foydalanuvchi tanlagan nom har safar Telegramdagisiga qaytib
    // qolardi.
    //
    // Til va "premium" belgisi ilgari saqlanardi, lekin hech qayerda
    // ishlatilmasdi — baza bekorga shishmasligi uchun ustunlar olib
    // tashlandi.
    let now = now_ms();

    // ── MAVJUD HISOB: BITTA SO'ROV ────────────────────────────
    //
    // Ilgari avval `find_user_by_tg` (SELECT), keyin UPDATE
    // qilinardi — ya'ni bazaga IKKI marta borilardi. Bazaga har
    // borish chekkadan ~100 ms olib ketadi va kirish jarayonida
    // bunday ortiqcha borishlar yig'ilib, bot "sekin" bo'lib
    // ko'rinardi. `RETURNING *` ikkovini bitta so'rovga jamlaydi:
    // qator o'zgargan bo'lsa o'zi qaytadi, bo'lmasa bo'sh keladi.
    let res = turso_exec(env,
        "UPDATE users_db SET last_login_at=? WHERE telegram_id=? RETURNING *",
        vec![TursoArg::int(now), TursoArg::int(tg_id)]).await?;
    if let Some(u) = first_row(&res) { return Ok(u); }

    // ── YANGI HISOB: ISM VA USERNAME AVTOMATIK ────────────────
    //
    // TALAB: foydalanuvchidan hech narsa so'ralmasin — ilova o'zi
    // bazada BAND BO'LMAGAN ENG KICHIK raqamni topib, undan
    // `User 1` (ism) va `user_1` (username) yasasin. Keyin
    // foydalanuvchi profil sahifasidagi tahrirlash tugmasi orqali
    // ikkovini ham o'zgartira oladi.
    //
    // `profile_done=1` — ya'ni majburiy "ism/username kiriting"
    // oynasi endi UMUMAN ochilmaydi.
    //
    // Qayta urinish: ayni damda boshqa odam ham ro'yxatdan o'tib,
    // o'sha raqamni olib ulgurishi mumkin. Bunday holda unikal
    // indeks INSERT'ni yiqitadi va biz KEYINGI bo'sh raqamni
    // qidiramiz.
    for _ in 0..5 {
        let (new_id, n) = next_user_slot(env).await?;
        let username = format!("user_{n}");
        let first_name = format!("User {n}");
        let res = turso_exec(env,
            "INSERT INTO users_db (id,telegram_id,username,first_name,last_name,
             is_banned,created_at,last_login_at,profile_done)
             VALUES (?,?,?,?,'',0,?,?,1) RETURNING *",
            vec![
                TursoArg::int(new_id), TursoArg::int(tg_id),
                TursoArg::text(&username), TursoArg::text(&first_name),
                TursoArg::int(now), TursoArg::int(now),
            ]).await;

        match res {
            Ok(r) => { if let Some(u) = first_row(&r) { return Ok(u); } }
            // ID, telegram_id yoki username band bo'lib qoldi —
            // qaytadan urinamiz (bo'sh raqam qaytadan qidiriladi).
            Err(_) => continue,
        }
    }
    Err(Error::RustError("Foydalanuvchi yaratib bo'lmadi".into()))
}

// ── GOOGLE BILAN KIRISH ─────────────────────────────────────────
//
// Ilova Credential Manager orqali Google'dan ID token oladi, worker uni Google'ning `tokeninfo` xizmati bilan tekshiradi (imzoni Google o'zi tekshiradi)
// va `aud` (Web Client ID), `iss`, `exp`, `email_verified` ni solishtiradi. Hisob `google_sub` bo'yicha topiladi yoki yangi yaratiladi
// (ism/username avtomatik, Telegramdagidek; keyin Profilda Telegram ulanadi). Admin huquqi Telegram ID'ga bog'liq — Google hisob hech qachon admin bo'lmaydi.
const GOOGLE_WEB_CLIENT_ID: &str = "818006812529-99ospcjp0u3jqhak0ka5m5mogl3lcl38.apps.googleusercontent.com";

/// ID tokenni tekshiradi; to'g'ri bo'lsa `(sub, email)`. Aks holda tushunarli xato matni.
async fn google_verify(id_token: &str) -> std::result::Result<(String, String), String> {
    google_verify_claims(id_token).await.map(|(sub, email, _)| (sub, email))
}

/// `google_verify`, lekin `nonce` ni ham qaytaradi (brauzer orqali kirishda token shu `nonce` ga bog'lanadi).
async fn google_verify_claims(id_token: &str) -> std::result::Result<(String, String, String), String> {
    let t = id_token.trim();
    if t.len() < 100 || t.len() > 4096 || !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') {
        return Err("Google tokeni noto'g'ri".into());
    }
    let req = Request::new(&format!("https://oauth2.googleapis.com/tokeninfo?id_token={t}"), Method::Get).map_err(|e| e.to_string())?;
    let mut resp = Fetch::Request(req).send().await.map_err(|_| "Google bilan bog'lanib bo'lmadi".to_string())?;
    if resp.status_code() != 200 {
        return Err("Google tokeni yaroqsiz yoki muddati tugagan".into());
    }
    let c: Value = resp.json().await.map_err(|_| "Google javobi tushunarsiz".to_string())?;
    let nonce = c["nonce"].as_str().unwrap_or("").to_string();
    google_claims_ok(&c, now_ms() / 1000).map(|(sub, email)| (sub, email, nonce))
}

/// `tokeninfo` javobini tekshiradi (sof mantiq, test qilinadi).
fn google_claims_ok(c: &Value, now_s: i64) -> std::result::Result<(String, String), String> {
    if c["aud"].as_str() != Some(GOOGLE_WEB_CLIENT_ID) {
        return Err("Token bu ilova uchun berilmagan".into());
    }
    if !matches!(c["iss"].as_str(), Some("accounts.google.com") | Some("https://accounts.google.com")) {
        return Err("Token Google'dan emas".into());
    }
    let exp: i64 = c["exp"].as_str().and_then(|x| x.parse().ok()).or_else(|| c["exp"].as_i64()).unwrap_or(0);
    if exp <= now_s {
        return Err("Token muddati tugagan".into());
    }
    if !(c["email_verified"].as_str() == Some("true") || c["email_verified"].as_bool() == Some(true)) {
        return Err("Google email tasdiqlanmagan".into());
    }
    let sub = c["sub"].as_str().unwrap_or("").to_string();
    if sub.is_empty() {
        return Err("Google ID yo'q".into());
    }
    Ok((sub, c["email"].as_str().unwrap_or("").to_lowercase()))
}

/// `google_sub` bo'yicha hisobni topadi (so'nggi kirish vaqtini yangilaydi) yoki yangisini yaratadi (ism/username avtomatik, Telegramdagidek).
async fn google_user(env: &Env, sub: &str, email: &str) -> Result<Value> {
    let now = now_ms();
    let res = turso_exec(env, "UPDATE users_db SET last_login_at=? WHERE google_sub=? RETURNING *",
        vec![TursoArg::int(now), TursoArg::text(sub)]).await?;
    if let Some(u) = first_row(&res) { return Ok(u); }
    for _ in 0..5 {
        let (new_id, n) = next_user_slot(env).await?;
        let res = turso_exec(env,
            "INSERT INTO users_db (id,telegram_id,username,first_name,last_name,is_banned,created_at,last_login_at,profile_done,google_sub,email)
             VALUES (?,NULL,?,?,'',0,?,?,1,?,?) RETURNING *",
            vec![TursoArg::int(new_id), TursoArg::text(&format!("user_{n}")), TursoArg::text(&format!("User {n}")),
                 TursoArg::int(now), TursoArg::int(now), TursoArg::text(sub), TursoArg::text(email)]).await;
        if let Ok(r) = res { if let Some(u) = first_row(&r) { return Ok(u); } }
    }
    Err(Error::RustError("Foydalanuvchi yaratib bo'lmadi".into()))
}

/// Ilovaga BERILADIGAN foydalanuvchi ko'rinishi.
///
/// AVATAR IKKI MANBADAN KELADI:
///
///   * foydalanuvchi profilda O'ZI rasm tanlagan bo'lsa —
///     `avatar_file` (B2'dagi fayl nomi) va rasm odatdagi
///     `/api/image/...` yo'li bilan beriladi. Fayl nomi har
///     yuklashda yangi (ichida vaqt belgisi bor), shu sabab
///     eski rasm keshda qolib ketmaydi;
///   * aks holda Telegram avatari — `/api/avatar/:id`. Telegram
///     fayl manzilida bot tokeni bo'lgani uchun u tashqariga
///     hech qachon chiqarilmaydi, worker o'zi uzatib beradi.
fn user_public(origin: &str, u: &Value) -> Value {
    let id = u["id"].as_i64().unwrap_or(0);
    let avatar = u["avatar_file"].as_str().unwrap_or("");
    let photo_url = if avatar.is_empty() {
        String::new() /* ARUMEDIATV: Telegram avatari worker orqali uzatilmaydi */
    } else {
        format!("{origin}/api/image/{avatar}")
    };
    json!({
        "id": id,
        "telegram_id": u["telegram_id"].as_i64().unwrap_or(0),
        "username": u["username"].as_str().unwrap_or(""),
        "first_name": u["first_name"].as_str().unwrap_or(""),
        "last_name": u["last_name"].as_str().unwrap_or(""),
        "photo_url": photo_url,
        "balance": u["balance"].as_i64().unwrap_or(0),
        // Admin panelini KIM ko'rishi shu bilan hal bo'ladi.
        // Ilgari tugma HAMMAGA ko'rinardi. Ilovadagi tekshiruv
        // shunchaki ekranni yashiradi — haqiqiy to'siq har bir
        // so'rovda serverda (`is_admin`).
        "is_admin": is_admin(u),
        // "Accountlarim" ro'yxati uchun: Telegram username va Google email (faqat egasining o'ziga).
        "tg_username": u["tg_username"].as_str().unwrap_or(""),
        "email": u["email"].as_str().unwrap_or(""),
        // Ism/username to'ldirilganmi. Yangi hisobga nom
        // AVTOMATIK berilgani uchun bu endi doim 1 — maydon
        // eski ilova versiyalari bilan moslik uchun qoldirilgan.
        "profile_done": u["profile_done"].as_i64().unwrap_or(0) == 1,
        // ── MAXFIYLIK ────────────────────────────────────────
        //
        // Qaysi statistika YASHIRILGAN. Bo'sh ro'yxat — hammasi
        // ochiq (odatiy holat, foydalanuvchi talabi). Sozlamalar
        // oynasi shu ro'yxat bo'yicha tugmalarni chizadi.
        "hidden_stats": hidden_stats_of(u),
        // Kanallarga avtomatik obunaga ruxsat (`channel_gate.dart`).
        // Yangi hisobda — yo'q.
        "chan_consent": u["chan_consent"].as_i64().unwrap_or(0) == 1,
        // Animelarni account holatiga qarab ko'rsatish (Sozlamalar). O'chiq — hamma qism ko'rinadi, obunasizga pullik qism ochilmaydi.
        "acct_filter": u["acct_filter"].as_i64().unwrap_or(0) == 1,
        "created_at": u["created_at"].clone(),
        "last_login_at": u["last_login_at"].clone(),
    })
}

/// Profil rasmi uchun fayl nomi QABUL QILINADIMI.
///
/// NEGA SHART. Ilova rasmni to'g'ridan-to'g'ri B2'ga yuklaydi va
/// keyin workerga faqat FAYL NOMINI aytadi. Agar nom tekshirilmasa,
/// foydalanuvchi o'z profiliga masalan `anime_17.jpg` ni yozib
/// qo'ya olardi — va keyingi safar rasm almashtirganda worker
/// eskisini "o'ziniki" deb bilib, o'sha anime rasmini B2'dan
/// O'CHIRIB yuborardi.
///
/// Shu sabab nom qat'iy qolipda bo'lishi shart:
///   `avatar_<foydalanuvchi id>_<raqam>.jpg`
/// Ya'ni har kim faqat o'z fayllariga tega oladi.
/// USERNAME QOIDALARI (ilova bilan AYNAN bir xil).
///
///   * 3 dan 15 tagacha belgi. Yuqori chegara foydalanuvchi
///     talabi; quyi chegara — bir-ikki harfli nomlar amalda
///     o'qilmaydi va tezda tugab qoladi;
///   * FAQAT harf (a-z, A-Z), raqam va pastki chiziq `_`.
///     Belgi, bo'shliq, emoji — taqiqlanadi.
///
/// Qaytaradi: xato sababi (ilovaga ko'rsatiladi) yoki `None`.
fn username_problem(u: &str) -> Option<&'static str> {
    let n = u.chars().count();
    if n < 3 {
        return Some("Username kamida 3 ta belgidan iborat bo'lsin");
    }
    if n > 15 {
        return Some("Username eng ko'pi 15 ta belgi bo'lishi mumkin");
    }
    if !u.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Some("Faqat harf, raqam va pastki chiziq (_) ishlatiladi");
    }
    None
}

/// Username band emasmi. `me` — o'zining id'si (o'z nomini
/// "band" deb hisoblamaslik uchun).
async fn username_taken(env: &Env, u: &str, me: i64) -> Result<bool> {
    let res = turso_exec(env,
        "SELECT id FROM users_db WHERE LOWER(username)=LOWER(?) AND id<>? LIMIT 1",
        vec![TursoArg::text(u), TursoArg::int(me)]).await?;
    Ok(res["rows"].as_array().map(|r| !r.is_empty()).unwrap_or(false))
}

fn valid_avatar_file(file: &str, user_id: i64) -> bool {
    let prefix = format!("avatar_{user_id}_");
    let Some(rest) = file.strip_prefix(&prefix) else { return false };
    let Some(digits) = rest.strip_suffix(".jpg") else { return false };
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

// ── sessions_db ────────────────────────────────────────────────

/// Yangi sessiya ochadi, 4 ta qurilma chegarasini qo'llaydi VA
/// kirish tokenini "tasdiqlangan" holatiga o'tkazadi.
///
/// Jurnalda saqlanadigan ma'lumot:
///   • kim kirgan — `user_id` (ism va username `users_db` da);
///   • qaysi qurilma bilan — device, platform, app_version;
///   • qachon — created_at, last_seen_at.
///
/// ═══════════════════════════════════════════════════════════════
///  NEGA HAMMASI BITTA SO'ROVDA
/// ═══════════════════════════════════════════════════════════════
///
/// Ilgari bu ish bazaga BESH marta alohida borardi: eski sessiyani
/// o'chirish, keyingi ID'ni so'rash, sessiyani yozish, chegarani
/// qo'llash va kirish tokenini tasdiqlash. Cloudflare chekkasidan
/// Turso'ga har borish ~100 ms, ya'ni faqat shu yerda yarim
/// soniyagacha behuda ketardi va foydalanuvchi "bot sekin" deb
/// sezardi.
///
/// Endi hammasi bitta "pipeline" so'rovi. Turso to'plamdagi
/// BIRINCHI XATODAN keyin qolganini bajarmaydi — bu bizning
/// foydamizga: sessiya yozilmasa, kirish tokeni ham tasdiqlanmaydi,
/// ya'ni "kirdingiz" deb yolg'on aytilmaydi.
///
/// Sessiya ID'si ham SQL ichida hisoblanadi
/// (`SELECT MAX(id)+1`) — shu sabab uni alohida so'rashga hojat
/// qolmadi.
async fn create_session(
    env: &Env,
    user: &Value,
    login: &Value,
    login_token: &str,
) -> Result<String> {
    let user_id = user["id"].as_i64().unwrap_or(0);
    let now = now_ms();

    let device = login["device"].as_str().unwrap_or("").to_string();
    let platform = login["platform"].as_str().unwrap_or("").to_string();
    let app_version = login["app_version"].as_str().unwrap_or("").to_string();

    // Qayta urinish: sessiya ID'si yoki tokeni ayni damda boshqa
    // kirish tomonidan band qilingan bo'lishi mumkin. Har urinishda
    // token YANGIDAN yasaladi — yarim yozilib qolgan qator keyingi
    // urinishga xalaqit qilmasin.
    for _ in 0..3 {
        let token = format!("{}{}", random_hex(32), random_hex(32));
        let mut stmts: Vec<(&str, Vec<TursoArg>)> = Vec::new();

        // ── SHU QURILMANING ESKI SESSIYASI O'CHIRILADI ────────
        //
        // TOPILGAN MUAMMO: foydalanuvchi bir necha marta kirishga
        // urinsa (masalan ilova Telegramga o'tganda yopilib ketgani
        // uchun), HAR BIR urinish yangi sessiya ochardi. Natijada
        // bitta telefondan 4 ta "qurilma" paydo bo'lardi, chegara
        // to'lib qolardi va foydalanuvchining BOSHQA haqiqiy
        // qurilmalari o'rinsiz chiqarib yuborilardi.
        //
        // Endi ayni shu qurilma (nomi + tizimi bir xil) uchun eski
        // yozuv oldindan o'chiriladi: bitta telefon ro'yxatda HAR
        // DOIM bitta qator egallaydi.
        //
        // Qurilma nomi bo'sh bo'lsa hech narsa o'chirilmaydi — aks
        // holda nomi aniqlanmagan turli qurilmalar bir-birini
        // chiqarib yuborardi.
        if !device.is_empty() {
            stmts.push((
                "DELETE FROM sessions_db WHERE user_id=? AND device=? AND platform=?",
                vec![
                    TursoArg::int(user_id),
                    TursoArg::text(&device),
                    TursoArg::text(&platform),
                ],
            ));
        }

        stmts.push((
            "INSERT INTO sessions_db (id,user_id,session_token,
             device,platform,app_version,created_at,last_seen_at)
             VALUES ((SELECT COALESCE(MAX(id),0)+1 FROM sessions_db),
                     ?,?,?,?,?,?,?)",
            vec![
                TursoArg::int(user_id),
                // Bazaga tokenning XESHI yoziladi, o'zi EMAS
                // (`token_hash` izohiga qarang). Ilovaga esa pastda
                // xom token qaytariladi — u faqat shu yerda va
                // `login_tokens` dagi bir martalik qatorda ko'rinadi.
                TursoArg::text(&token_hash(&token)), TursoArg::text(&device),
                TursoArg::text(&platform), TursoArg::text(&app_version),
                TursoArg::int(now), TursoArg::int(now),
            ],
        ));

        // ── 4 TA QURILMA CHEGARASI ────────────────────────────
        // Eng SO'NGGI onlayn bo'lgan 4 tasi qoldiriladi; qolgani —
        // ya'ni eng oldin onlayn bo'lgani — o'chiriladi va o'sha
        // qurilma keyingi so'rovda hisobdan chiqib qoladi.
        stmts.push((
            "DELETE FROM sessions_db WHERE user_id=? AND id NOT IN (
                SELECT id FROM sessions_db WHERE user_id=?
                ORDER BY last_seen_at DESC, id DESC LIMIT ?
             )",
            vec![TursoArg::int(user_id), TursoArg::int(user_id),
                 TursoArg::int(MAX_SESSIONS_PER_USER)],
        ));

        // ── KIRISH TOKENI TASDIQLANADI ────────────────────────
        // Ilova aynan shu belgini kutib turadi: u "approved"
        // bo'lishi bilan hisob ilovada ochiladi.
        stmts.push((
            "UPDATE login_tokens SET status='approved', user_id=?, session_token=?,
             expires_at=? WHERE token=?",
            vec![
                TursoArg::int(user_id),
                TursoArg::text(&token),
                TursoArg::int(now + LOGIN_CLAIM_TTL_MS),
                TursoArg::text(login_token),
            ],
        ));

        if turso_batch(env, &stmts).await.is_ok() {
            return Ok(token);
        }
    }
    Err(Error::RustError("Sessiya ochib bo'lmadi".into()))
}

// ═══════════════════════════════════════════════════════════════
//  SESSIYA TOKENI BAZADA OCHIQ SAQLANMAYDI
// ═══════════════════════════════════════════════════════════════
//
// TOPILGAN XAVF: `sessions_db.session_token` da tokenning O'ZI
// turardi. Baza bir marta oqib ketsa (yoki `TURSO_TOKEN` qo'lga
// tushsa) hujumchi BARCHA faol sessiyalarni o'sha zahoti
// egallardi — hech narsani buzish, parol tiklash kerak emas,
// token tayyor holda yotadi.
//
// ── YECHIM: FAQAT XESH ─────────────────────────────────────
//
// Endi bazada tokenning SHA-256 xeshi saqlanadi. Ilova xom
// tokenni yuboradi, worker uni xeshlab SOLISHTIRADI. Xesh
// o'g'irlansa u bilan hech narsa qilib bo'lmaydi: xeshdan
// tokenni qaytarib hisoblab bo'lmaydi.
//
// Aynan shu mantiq APK imzosi uchun allaqachon ishlatilgan
// (`app_gate` izohi): "xesh — ochiq ma'lumot, u hech narsani
// isbotlamaydi". Sessiya tokeni esa aksincha — u SIR, va sirni
// bazada ochiq saqlash kerak emas.
//
// ── NEGA TUZ (SALT) YO'Q ───────────────────────────────────
//
// Tuz parollar uchun kerak: odam tanlagan parol qisqa va taxmin
// qilinadi, shu sabab lug'at bo'yicha hujumga uchraydi. Bu token
// esa 64 bayt TASODIFIY ma'lumot (`random_hex(32)` ikki marta) —
// uni lug'at bilan ham, kuch bilan ham topib bo'lmaydi. Tuz
// faqat har so'rovga qo'shimcha ish qo'shardi.
//
// ── ESKI SESSIYALAR UZILMAYDI ──────────────────────────────
//
// Bazada allaqachon OCHIQ tokenlar yotadi. Ularni shunchaki
// tashlab yuborish barcha foydalanuvchini ilovadan chiqarib
// yuborardi. Shu sabab `session_user` avval xesh bilan qaraydi,
// topilmasa ESKI (ochiq) ko'rinishda qaraydi va topilgan qatorni
// o'sha zahoti xeshga O'TKAZIB QO'YADI. Ya'ni migratsiya
// foydalanuvchi sezmasdan, o'zi bo'ladi.
//
// Yangi sessiyalar uchun qo'shimcha so'rov YO'Q: xesh birinchi
// urinishda topiladi.
fn token_hash(token: &str) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(token.as_bytes());
    hex_of(&h.finalize())
}

/// Sessiya tokeni bo'yicha foydalanuvchini topadi va "oxirgi
/// ko'rilgan" vaqtini yangilaydi (4 ta qurilma tartibi shunga
/// qarab hisoblanadi).
/// `sessions_db.last_seen_at` shuncha vaqtda bir martadan ko'p
/// yozilmaydi.
const SEEN_EVERY_MS: i64 = 12 * 3_600_000;

// ── SESSIYA XOTIRADA (Turso o'qishlarini kamaytirish) ─────────
//
// TALAB (foydalanuvchi): "Turso'da 5 kunda 500 000 o'qish — juda ko'p".
// Har himoyalangan so'rov sessiyani bazadan (JOIN + UPDATE — 2-3 qator)
// o'qirdi. Endi tasdiqlangan sessiya shu izolyat xotirasida 60 soniya
// turadi — shu vaqt ichidagi keyingi so'rovlar bazaga bormaydi.
const SESSION_MEMO_MS: i64 = 60_000;
/// Qism "ko'rildi" deb sanalishi uchun eng kam tomosha vaqti (ms): 1 daqiqa.
const VIEW_MIN_MS: i64 = 60_000;
thread_local! {
    static SESSION_MEMO: std::cell::RefCell<std::collections::HashMap<String, (Value, i64)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

async fn session_user(env: &Env, token: &str) -> Result<Option<Value>> {
    if token.is_empty() { return Ok(None); }
    let now = now_ms();
    if let Some(u) = SESSION_MEMO.with(|m| {
        m.borrow().get(token).filter(|(_, at)| now - *at < SESSION_MEMO_MS).map(|(u, _)| u.clone())
    }) {
        return Ok(Some(u));
    }
    let r = session_user_db(env, token, now).await?;
    if let Some(u) = &r {
        SESSION_MEMO.with(|m| {
            let mut m = m.borrow_mut();
            if m.len() > 2000 {
                m.retain(|_, (_, at)| now - *at < SESSION_MEMO_MS);
            }
            m.insert(token.to_string(), (u.clone(), now));
        });
    }
    Ok(r)
}

/// Foydalanuvchi qatori o'zgardi (sozlamalar) — shu izolyatdagi
/// eslab qolingan nusxa tashlanadi. Aks holda `/api/auth/me` 60
/// soniyagacha ESKI qiymatni qaytarardi va ilovadagi tugma
/// "o'z-o'zidan" eski holatiga qaytib qolardi.
fn forget_session_memo(token: &str) {
    if token.is_empty() { return; }
    SESSION_MEMO.with(|m| { m.borrow_mut().remove(token); });
}

async fn session_user_db(env: &Env, token: &str, now: i64) -> Result<Option<Value>> {

    // ── IKKI BUYRUQ — BITTA SO'ROV ────────────────────────────
    //
    // Ilgari bu yerda ikkita alohida Turso so'rovi bor edi, ya'ni
    // HAR BIR himoyalangan so'rov ikki marta yo'l yurardi.
    //
    // "Oxirgi ko'rinish" vaqti esa endi FAQAT 12 SOATDA bir
    // marta yoziladi.
    //
    // NEGA 12 SOAT (avval 60 soniya edi): bu bazadagi ENG KO'P
    // takrorlanadigan yozuv edi — 2 soat faol foydalanuvchi
    // kuniga 120 marta yozardi, ya'ni butun xarajatning ~85% i.
    // Kunlik faol foydalanuvchi 24 SOATLIK oyna bilan sanaladi,
    // shu sabab 12 soat aniqlikni buzmaydi: har kuni kiradigan
    // odamning belgisi har doim 24 soatlik oyna ichida qoladi.
    // Sinxronlash paketi ham shu vaqtni yangilaydi (u yerda bu
    // bepul — o'sha quvurning ichida ketadi).
    // Bazada tokenning O'ZI emas, XESHI yotadi (`token_hash` izohi).
    let hashed = token_hash(token);
    let res = turso_many(env, &[
        ("SELECT u.* FROM sessions_db s JOIN users_db u ON u.id = s.user_id
          WHERE s.session_token = ?", vec![TursoArg::text(&hashed)]),
        ("UPDATE sessions_db SET last_seen_at=?
          WHERE session_token=? AND COALESCE(last_seen_at,0) < ?",
         vec![TursoArg::int(now), TursoArg::text(&hashed), TursoArg::int(now - SEEN_EVERY_MS)]),
    ]).await?;
    let u = match res.first().and_then(first_row) {
        Some(u) => u,
        // ── ESKI (XESHLANMAGAN) SESSIYA ───────────────────────
        //
        // Xesh bilan topilmadi — demak bu qator xeshlashdan OLDIN
        // yozilgan bo'lishi mumkin. Ochiq token bilan qaraymiz va
        // topilsa qatorni DARHOL xeshga o'tkazamiz. Shu bilan
        // migratsiya o'z-o'zidan bo'ladi va foydalanuvchi ilovadan
        // chiqib ketmaydi.
        //
        // Bu qo'shimcha so'rov FAQAT eski sessiyalar uchun ketadi;
        // xeshga o'tgach boshqa hech qachon takrorlanmaydi.
        None => {
            let legacy = turso_many(env, &[
                ("SELECT u.* FROM sessions_db s JOIN users_db u ON u.id = s.user_id
                  WHERE s.session_token = ?", vec![TursoArg::text(token)]),
                ("UPDATE sessions_db SET session_token=?, last_seen_at=?
                  WHERE session_token=?",
                 vec![TursoArg::text(&hashed), TursoArg::int(now), TursoArg::text(token)]),
            ]).await?;
            match legacy.first().and_then(first_row) {
                Some(u) => u,
                None => return Ok(None),
            }
        }
    };
    // ── BLOK MUDDATI TUGAGAN BO'LSA O'TKAZAMIZ ────────────
    //
    // `ban_state` muddatli blokning muddati o'tgan bo'lsa
    // "bloklanmagan" deydi, qator esa shu yerda tozalanadi —
    // ya'ni alohida kuzatuvchi vazifa (cron) kerak emas.
    if u["is_banned"].as_i64().unwrap_or(0) == 1 {
        if ban_state(&u, now).is_some() {
            return Ok(None);
        }
        clear_expired_ban(env, u["id"].as_i64().unwrap_or(0)).await;
    }
    Ok(Some(u))
}

// ══════════════════════════════════════════════════════════════
//  BLOKLASH: MUDDATSIZ VA MUDDATLI
// ══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "foydalanuvchini bloklaganda muddatsiz va
// muddatli bloklash tizimini qo'sh va bloklanish sababini ham yozsa
// bo'ladigan qil. Foydalanuvchi accountiga kirmoqchi bo'lganda bot
// account qancha muddatga bloklangani va nima sababdan bloklanganini
// chiqaradi".
//
// ── UCH USTUN ───────────────────────────────────────────────
//
//   `is_banned`  — bloklanganmi (eski ustun, o'z joyida);
//   `ban_until`  — 0 bo'lsa MUDDATSIZ, aks holda shu vaqtgacha;
//   `ban_reason` — sabab (bo'sh bo'lishi mumkin).
//
// ── MUDDAT O'ZI TUGAYDI ─────────────────────────────────────
//
// Muddat tugaganini kuzatib turadigan alohida vazifa (cron) YO'Q:
// u shunchaki kirishda tekshiriladi. Ya'ni muddat tugagan zahoti
// odam kira oladi va uning qatori shu paytda tozalanadi. Bu usul
// soat aniqligida ishlaydi va bazaga ortiqcha yuk bermaydi.

/// Bloklangan holat: `(muddat, sabab)`.
///
/// `None` — bloklanmagan YOKI muddati tugagan.
/// Muddat `0` — muddatsiz.
fn ban_state(u: &Value, now: i64) -> Option<(i64, String)> {
    if u["is_banned"].as_i64().unwrap_or(0) == 0 {
        return None;
    }
    let until = u["ban_until"].as_i64().unwrap_or(0);
    // Muddatli blok va muddati o'tgan — bloklangan hisoblanmaydi.
    if until > 0 && until <= now {
        return None;
    }
    Some((until, u["ban_reason"].as_str().unwrap_or("").to_string()))
}

/// Muddati tugagan blokni bazadan olib tashlaydi.
///
/// Javob KUTILMAYDI natijasi uchun emas: chaqiruvchi allaqachon
/// "bloklanmagan" deb qaror qilgan, bu shunchaki qatorni tartibga
/// soladi.
async fn clear_expired_ban(env: &Env, id: i64) {
    let _ = turso_exec(env,
        "UPDATE users_db SET is_banned=0, ban_until=0, ban_reason=''
          WHERE id=? AND is_banned=1 AND ban_until>0 AND ban_until<=?",
        vec![TursoArg::int(id), TursoArg::int(now_ms())]).await;
}

/// Vaqtni `DD.MM.YYYY HH:MM` ko'rinishida yozadi (Toshkent, UTC+5).
///
/// NEGA QO'LDA: worker'da vaqt kutubxonasi yo'q va faqat shu
/// bitta joy uchun butun kutubxona qo'shishning ma'nosi yo'q.
/// Hisob — Howard Hinnant'ning `civil_from_days` algoritmi.
fn fmt_time_uz(ms: i64) -> String {
    // Toshkent yil bo'yi UTC+5 (yozgi vaqt yo'q).
    let secs = ms / 1000 + 5 * 3600;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (hh, mm) = (rem / 3600, (rem % 3600) / 60);

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };

    format!("{d:02}.{m:02}.{y} {hh:02}:{mm:02}")
}

/// "3 kun 4 soat" ko'rinishidagi qolgan muddat.
fn fmt_left_uz(ms: i64) -> String {
    if ms <= 0 {
        return "tugadi".to_string();
    }
    let mins = ms / 60_000;
    let days = mins / 1440;
    let hours = (mins % 1440) / 60;
    let m = mins % 60;
    if days > 0 {
        return if hours > 0 {
            format!("{days} kun {hours} soat")
        } else {
            format!("{days} kun")
        };
    }
    if hours > 0 {
        return if m > 0 {
            format!("{hours} soat {m} daqiqa")
        } else {
            format!("{hours} soat")
        };
    }
    format!("{} daqiqa", m.max(1))
}

/// Bloklangan odamga ko'rsatiladigan xabar (bot va ilova uchun
/// bir xil matn — odam ikki joyda ikki xil gap eshitmasin).
fn ban_message(until: i64, reason: &str, now: i64) -> String {
    let muddat = if until <= 0 {
        "Muddatsiz".to_string()
    } else {
        format!("{} gacha ({} qoldi)", fmt_time_uz(until), fmt_left_uz(until - now))
    };
    let sabab = if reason.trim().is_empty() {
        "ko'rsatilmagan".to_string()
    } else {
        reason.trim().to_string()
    };
    format!(
        "\u{1F6AB} Hisobingiz bloklangan.\n\n\
         \u{23F3} Muddat: {muddat}\n\
         \u{1F4DD} Sabab: {sabab}"
    )
}

fn bearer(req: &Request) -> String {
    req.headers().get("Authorization").ok().flatten()
        .and_then(|v| v.strip_prefix("Bearer ").map(|s| s.trim().to_string()))
        .unwrap_or_default()
}

/// Kirish javoblari HECH QACHON keshlanmasligi kerak.
fn ok_nostore(v: Value) -> Result<Response> {
    let mut resp = Response::from_json(&v)?;
    set_cors(&mut resp);
    let _ = resp.headers_mut().set("Cache-Control", "no-store");
    Ok(resp)
}

// ── Avatar (Telegram → worker → ilova) ─────────────────────────

#[allow(dead_code)] // ARUMEDIATV: Telegram avatari endi uzatilmaydi.
async fn tg_avatar(env: &Env, user_id: i64) -> Result<Response> {
    let cache = Cache::default();
    let key_url = format!("https://fulutter-chunk-cache.internal/_avatar/{user_id}");
    if let Ok(k) = Request::new(&key_url, Method::Get) {
        if let Ok(Some(hit)) = cache.get(&k, false).await { return Ok(hit); }
    }

    let res = turso_exec(env, "SELECT telegram_id FROM users_db WHERE id=?",
        vec![TursoArg::int(user_id)]).await?;
    let Some(u) = first_row(&res) else { return err404("Foydalanuvchi topilmadi") };
    let tg_id = u["telegram_id"].as_i64().unwrap_or(0);
    if tg_id == 0 { return err404("Avatar yo'q"); }

    let photos = tg_api(env, "getUserProfilePhotos",
        json!({"user_id": tg_id, "limit": 1})).await?;
    // `photos[0]` — bir rasmning turli o'lchamlari; oxirgisi eng kattasi.
    let file_id = photos["photos"][0].as_array()
        .and_then(|sizes| sizes.last())
        .and_then(|f| f["file_id"].as_str())
        .unwrap_or("").to_string();
    if file_id.is_empty() { return err404("Avatar yo'q"); }

    let file = tg_api(env, "getFile", json!({"file_id": file_id})).await?;
    let file_path = file["file_path"].as_str().unwrap_or("").to_string();
    if file_path.is_empty() { return err404("Avatar yo'q"); }

    // DIQQAT: bu manzilda bot tokeni bor — u faqat worker ichida
    // qoladi, javobga esa FAQAT rasm baytlari chiqadi.
    let token = env.secret("TELEGRAM_BOT_TOKEN")?.to_string();
    let req = Request::new(
        &format!("https://api.telegram.org/file/bot{token}/{file_path}"), Method::Get)?;
    let mut r = Fetch::Request(req).send().await?;
    if r.status_code() != 200 { return err404("Avatar olinmadi"); }
    let bytes = r.bytes().await?;

    let build = |b: Vec<u8>| -> Result<Response> {
        let mut resp = Response::from_bytes(b)?;
        set_cors(&mut resp);
        let h = resp.headers_mut();
        h.set("Content-Type", "image/jpeg")?;
        h.set("Cache-Control", &format!("public, max-age={AVATAR_CACHE_SECONDS}"))?;
        Ok(resp)
    };

    if let Ok(k) = Request::new(&key_url, Method::Get) {
        if let Ok(to_cache) = build(bytes.clone()) {
            let _ = cache.put(&k, to_cache).await;
        }
    }
    build(bytes)
}

// ── Webhook ────────────────────────────────────────────────────

/// ═══════════════════════════════════════════════════════════════
///  BOTDAGI YOZUVLAR
/// ═══════════════════════════════════════════════════════════════
///
/// QOIDA: foydalanuvchi botdan texnik atama ko'rmasligi kerak.
/// Har bir xabar ikki narsani aytadi — NIMA bo'ldi va ENDI NIMA
/// QILISH kerak. "Xatolik: Telegram xatosi (sendMessage)" kabi
/// ichki matnlar hech qachon tashqariga chiqmaydi: ular
/// foydalanuvchiga hech narsa tushuntirmaydi, faqat qo'rqitadi.
const MSG_HELP: &str = "\u{1F44B} Salom! Men \u{2014} <b>ARUMEDIATV</b> ilovasining kirish yordamchisiman.\n\n\
     Kirish uchun: ilovani oching \u{2192} pastdagi <b>Profil</b> bo'limi \u{2192} \u{AB}Telegram orqali kirish\u{BB} tugmasi.\n\n\
     O'sha tugma meni o'zi ochadi \u{2014} bu yerda hech narsa yozishingiz shart emas.\n\n\
     \u{1F4FA} Animelarni shu yerning o'zida ko'rish uchun pastdagi tugmani bosing.";

/// Havola yaroqsiz (bazada topilmadi yoki allaqachon ishlatilgan).
const MSG_BAD_LINK: &str = "\u{231B} Bu havola ishlamaydi \u{2014} u eskirgan yoki allaqachon ishlatilgan.\n\n\
     Ilovaga qayting va \u{AB}Telegram orqali kirish\u{BB} tugmasini yana bosing \u{2014} yangi havola hosil bo'ladi.";

/// Havolaning 5 daqiqalik muddati tugagan.
const MSG_EXPIRED: &str = "\u{231B} Havolaning muddati tugadi.\n\n\
     Havola atigi 5 daqiqa amal qiladi. Ilovaga qayting va \u{AB}Telegram orqali kirish\u{BB} tugmasini yana bosing.";

/// Shu havola bilan allaqachon kirilgan.
const MSG_ALREADY: &str = "\u{2705} Siz allaqachon kirgansiz.\n\n\
     Ilovaga qayting \u{2014} hisobingiz o'zi ochiladi.";

/// Serverda vaqtinchalik muammo. Sabab AYTILMAYDI: foydalanuvchi
/// uni baribir tuzata olmaydi, unga faqat "nima qilay" kerak.
const MSG_TRY_LATER: &str = "\u{1F614} Hozir kirishning iloji bo'lmadi.\n\n\
     Bir daqiqadan keyin ilovadagi \u{AB}Telegram orqali kirish\u{BB} tugmasini yana bosing.";

async fn handle_tg_webhook(env: &Env, mut req: Request) -> Result<Response> {
    // Sir mos kelmasa — bu Telegram emas.
    let got = req.headers().get("X-Telegram-Bot-Api-Secret-Token").ok().flatten()
        .unwrap_or_default();
    let want = config_get(env, "tg_webhook_secret").await.unwrap_or_default();
    if want.is_empty() || got != want {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }

    let update: Value = req.json().await.unwrap_or(json!({}));
    // Majburiy obuna kanallari: so'rov yuborildi / a'zo bo'ldi.
    if channels::on_update(env, &update).await {
        return ok(json!({"ok": true}));
    }
    // Eski xabarlardagi tugmalar: majburiy obuna menyusi endi PANEL botda
    // (`channels.rs`), bu yerda faqat javob beriladi.
    let cb = &update["callback_query"];
    if cb.is_object() {
        let _ = tg_api(env, "answerCallbackQuery", json!({"callback_query_id": cb["id"]})).await;
        return ok(json!({"ok": true}));
    }
    // Yopiq video kanalidagi yangi post (`tg_channel_post`).
    for k in ["channel_post", "edited_channel_post"] {
        if update[k].is_object() {
            tg_channel_post(env, &update[k]).await;
            return ok(json!({"ok": true}));
        }
    }
    let msg = update["message"].clone();
    // Sifat-workflow'larning tayyor fayli (`ARUENC|...` izohli hujjat) — yuboruvchi ro'yxatdan o'tgan sessiya
    // (`encupload.rs`): asosiy bot uni yopiq kanalga saqlaydi, bazaga yozadi va chatdan o'chiradi.
    if encupload::on_file(env, &msg).await {
        return ok(json!({"ok": true}));
    }
    // "🔐 Majburiy obunalar" menyusi endi PANEL botda (`channels.rs`):
    // asosiy botda admin ham /start bosganda Mini App tugmasini ko'radi.
    // Foydalanuvchi ilovadan bot chatiga yuborgan fayl (surat, video,
    // ovozli xabar) — bot uni kanalga ko'chiradi (`tg_user_media`).
    if tg_has_media(&msg) {
        tg_user_media(env, &msg).await;
        return ok(json!({"ok": true}));
    }
    let chat_id = msg["chat"]["id"].as_i64().unwrap_or(0);
    let text = msg["text"].as_str().unwrap_or("").trim().to_string();
    if chat_id == 0 {
        return ok(json!({"ok": true}));
    }

    // Telegram takroriy urinmasligi uchun bu yerdan keyin HAR DOIM
    // 200 qaytadi — xatolar foydalanuvchiga xabar sifatida boradi.
    if !text.starts_with("/start") {
        tg_send_help(env, chat_id).await;
        return ok(json!({"ok": true}));
    }

    // Ba'zi mijozlar buyruqni "/start@botnomi token" ko'rinishida
    // yuboradi — bot nomini olib tashlaymiz.
    let mut arg = text.strip_prefix("/start").unwrap_or("").trim().to_string();
    if arg.starts_with('@') {
        arg = arg.split_whitespace().skip(1).collect::<Vec<_>>().join(" ");
    }
    if arg.is_empty() {
        tg_send_help(env, chat_id).await;
        return ok(json!({"ok": true}));
    }

    // E'londagi "Tomosha qilish" (`announce.rs`): /start <anime>_<bo'lim>_<qism> (eski: w<anime>_...) — anime kartasi va Mini App tugmasi.
    if let Some((a, s, e)) = announce::parse_watch(&arg) {
        announce::watch_card(env, chat_id, a, s, e).await;
        return ok(json!({"ok": true}));
    }

    let now = now_ms();
    let res = turso_exec(env, "SELECT * FROM login_tokens WHERE token=?",
        vec![TursoArg::text(&arg)]).await?;
    let Some(login) = first_row(&res) else {
        tg_send(env, chat_id, MSG_BAD_LINK).await;
        return ok(json!({"ok": true}));
    };

    if login["expires_at"].as_i64().unwrap_or(0) < now {
        let _ = turso_exec(env, "DELETE FROM login_tokens WHERE token=?",
            vec![TursoArg::text(&arg)]).await;
        tg_send(env, chat_id, MSG_EXPIRED).await;
        return ok(json!({"ok": true}));
    }

    // Allaqachon tasdiqlangan bo'lsa — takroriy START. Yangi sessiya
    // ochilmaydi, shunchaki eslatib qo'yamiz.
    if login["status"].as_str().unwrap_or("") == "approved" {
        tg_send(env, chat_id, MSG_ALREADY).await;
        return ok(json!({"ok": true}));
    }

    let from = msg["from"].clone();
    let Ok(user) = upsert_user(env, &from).await else {
        tg_send(env, chat_id, MSG_TRY_LATER).await;
        return ok(json!({"ok": true}));
    };
    // Telegram username o'zgargan bo'lsa saqlanadi (ustun bo'lmasa — javobda `null`, tegilmaydi; xato kirishga xalaqit bermaydi).
    let tg_name = from["username"].as_str().unwrap_or("");
    if let Some(old) = user["tg_username"].as_str() {
        if old != tg_name {
            let _ = turso_exec(env, "UPDATE users_db SET tg_username=? WHERE id=?",
                vec![TursoArg::text(tg_name), TursoArg::int(user["id"].as_i64().unwrap_or(0))]).await;
        }
    }

    // ── BLOKLANGAN HISOB ──────────────────────────────────────
    //
    // TALAB (foydalanuvchi): "foydalanuvchi accountiga kirmoqchi
    // bo'lganda bot account qancha muddatga bloklangani va nima
    // sababdan bloklanganini chiqaradi".
    //
    // Tekshiruv AYNAN shu yerda: sessiya ochilishidan OLDIN.
    // Ilgari bloklangan odam bemalol kirardi va faqat keyingi
    // so'rovda "unauthorized" olardi — ya'ni ilova sababsiz
    // "chiqib ketgandek" bo'lardi.
    //
    // Muddati tugagan blok bu yerda ham o'zi tozalanadi.
    if user["is_banned"].as_i64().unwrap_or(0) == 1 {
        let uid = user["id"].as_i64().unwrap_or(0);
        if let Some((until, reason)) = ban_state(&user, now) {
            // Ilova ham bilsin: aks holda u "Hisobingiz
            // tasdiqlanmoqda..." da sababsiz qotib qolardi
            // (`/api/auth/telegram/status` -> `banned`). Sabab va
            // muddat bu yerda saqlanmaydi — status so'ralganda
            // `users_db` dan yangisi o'qiladi.
            let _ = turso_exec(env,
                "UPDATE login_tokens SET status='banned', user_id=? WHERE token=?",
                vec![TursoArg::int(uid), TursoArg::text(&arg)]).await;
            tg_send(env, chat_id, &format!(
                "{}

Savollaringiz bo'lsa adminga yozing.",
                html_escape(&ban_message(until, &reason, now)),
            )).await;
            return ok(json!({"ok": true}));
        }
        clear_expired_ban(env, uid).await;
    }

    // Sessiya ochish VA kirish tokenini tasdiqlash bitta so'rovda
    // ketadi (`create_session` izohiga qarang) — ilova shu daqiqada
    // hisobni ochadi.
    if create_session(env, &user, &login, &arg).await.is_err() {
        tg_send(env, chat_id, MSG_TRY_LATER).await;
        return ok(json!({"ok": true}));
    }

    // ── XUSH KELIBSIZ XABARI ──────────────────────────────────
    //
    // Ism va username endi ilova tomonidan AVTOMATIK beriladi
    // (`upsert_user` izohiga qarang), shu sabab ikkovi ham shu
    // yerda ko'rsatiladi: foydalanuvchi o'zining nomini darhol
    // biladi va uni qayerdan o'zgartirishni ham biladi.
    let raw_name = user["first_name"].as_str().unwrap_or("").trim().to_string();
    let name = html_escape(if raw_name.is_empty() { "do'stim" } else { &raw_name });
    let uname = html_escape(user["username"].as_str().unwrap_or(""));
    tg_send(env, chat_id, &format!(
        "\u{2705} Tayyor, <b>{name}</b>!\n\n\
         Endi <b>ilovaga qayting</b> \u{2014} hisobingiz o'zi ochiladi.\n\n\
         \u{1F194} ID raqamingiz: <b>{}</b>\n\
         \u{1F464} Username: <b>@{uname}</b>\n\n\
         Ism va username'ni ilovaning <b>Profil</b> bo'limidagi tahrirlash \
         tugmasi orqali istagan vaqtda o'zgartira olasiz.",
        user["id"].as_i64().unwrap_or(0)
    )).await;

    ok(json!({"ok": true}))
}

// ═══════════════════════════════════════════════════════════════
//  TOMOSHA TARIXI
// ═══════════════════════════════════════════════════════════════
//
// ── NEGA SO'ROVLAR SHUNCHALIK KAM ─────────────────────────────
//
// Pleyer to'xtagan joyni HAR SONIYA eslab qoladi, lekin bu faqat
// telefon xotirasiga yoziladi. Serverga esa atigi IKKI holatda
// murojaat qilinadi:
//
//   * qism ko'rib bo'lingach yoki pleyerdan chiqilganda —
//     BITTA `POST` (bir marta ko'rish = bitta yozuv);
//   * tarix sahifasi ochilganda — BITTA `GET`.
//
// Ya'ni bir soatlik tomosha ham bazaga bir necha yozuvdan ortiq
// yuk bermaydi.
//
// `GET` javobi ro'yxat uchun kerak bo'lgan HAMMA narsani bir
// yo'la qaytaradi (anime nomi, posteri, bo'lim raqami) — ilova
// qo'shimcha so'rov qilmaydi.
async fn history_route(
    req: Request,
    env: &Env,
    path: &str,
    method: Method,
) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);

    match (method, path) {
        // ── RO'YXAT ────────────────────────────────────────────
        //
        // O'chirilgan yozuvlar (deleted_at <> 0) CHIQMAYDI, lekin
        // bazada qoladi: qism qayta ko'rilsa o'sha qator tiriladi
        // va statistika ham buzilmaydi.
        (Method::Get, "/api/history") => {
            // Ilovadan o'chirilgan qism (anime/bo'lim) tarixda
            // CHIQMAYDI (`e.epizod_id IS NOT NULL`): qatorning o'zi
            // o'chirishda yoki kunlik cron'da (`cleanup_orphan_history`)
            // bazadan ham ketadi.
            //
            // `epizod_number` FAQAT `epizod_db` DAN olinadi —
            // tarix jadvalida bunday ustun yo'q. Admin qism
            // raqamini o'zgartirsa ro'yxatda darhol yangisi
            // ko'rinadi.
            // ── FAQAT O'ZGARGAN QATORLAR (delta) ──────────────────────
            //
            // TALAB (foydalanuvchi): "iloji boricha bitta qator o'qilsin,
            // xarajat kam bo'lsin". Ilova oldingi javobdagi server vaqtini
            // (`since`) yuboradi. O'zgarish belgilari (`MarkHub`) bo'yicha:
            //   * tarix jadvali o'zgarmagan — Turso'ga UMUMAN borilmaydi;
            //   * faqat tarix o'zgargan — shu odamning `srv_at > since`
            //     qatorlari (indeks bo'yicha, odatda 0-2 qator);
            //   * nomlar/qismlar o'zgargan, qator o'chirilgan yoki DO
            //     ishlamayapti — to'liq ro'yxat (avvalgidek).
            let now = now_ms();
            let since: i64 = req.url().ok()
                .and_then(|u| u.query_pairs().find(|(k, _)| k == "since").and_then(|(_, v)| v.parse().ok()))
                .unwrap_or(0);
            if since > 0 && since < now {
                // Tarix belgisi SHU foydalanuvchiniki (`wh_<id>`, sinxronlashda yangilanadi): boshqa odamlarning tarixi o'zgarsa bu odam
                // uchun Turso'ga borilmaydi. Belgi hali yo'q bo'lsa (yangi deploy) umumiy jadval belgisi ishlatiladi.
                let own = format!("wh_{me}");
                let (m, reliable) = marks_each(env, &[own.as_str(), "watch_history_db",
                    "anime_db", "season_db", "epizod_db", "del_watch_history_db"]).await;
                let hist = if m[0] > 0 { m[0] } else { m[1] };
                let m = &m[1..];
                let other = m[1..].iter().copied().max().unwrap_or(0);
                if reliable && other <= since {
                    if hist <= since {
                        saved("tarix", 1);
                        return ok_nostore(json!({"items": [], "delta": true, "now": now}));
                    }
                    let res = turso_exec(env,
                        "SELECT h.anime_id, h.season_id, h.epizod_id,
                                e.epizod_number AS epizod_number,
                                h.video_url, h.last_quality, h.thumb_file, h.thumb_ms, h.thumb_src,
                                h.position_ms, h.duration_ms, h.watched_ms, h.view_count,
                                h.updated_at, h.deleted_at,
                                CASE WHEN e.epizod_id IS NULL THEN 1 ELSE 0 END AS gone,
                                a.name AS anime_name, a.photo_url AS anime_photo,
                                s.bolim_id AS bolim_id, s.nomi AS season_name,
                                s.photo_url AS season_photo
                           FROM watch_history_db h
                           LEFT JOIN anime_db a ON a.id = h.anime_id
                           LEFT JOIN season_db s
                                  ON s.anime_id = h.anime_id AND s.season_id = h.season_id
                           LEFT JOIN epizod_db e
                                  ON e.anime_id = h.anime_id AND e.season_id = h.season_id
                                 AND e.epizod_id = h.epizod_id
                          WHERE h.user_id = ? AND h.srv_at > ?",
                        vec![TursoArg::int(me), TursoArg::int(since)]).await?;
                    let cols = res["cols"].as_array().cloned().unwrap_or_default();
                    let items: Vec<Value> = res["rows"].as_array().cloned().unwrap_or_default()
                        .iter()
                        .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
                        .collect();
                    let items = resolve_list(
                        &origin_of(&req),
                        items,
                        &["anime_photo", "season_photo", "video_url"],
                    );
                    saved("tarix", 1);
                    return ok_nostore(json!({"items": items, "delta": true, "now": now}));
                }
            }
            let res = turso_exec(env,
                "SELECT h.anime_id, h.season_id, h.epizod_id,
                        e.epizod_number AS epizod_number,
                        h.video_url, h.last_quality, h.thumb_file, h.thumb_ms, h.thumb_src,
                        h.position_ms, h.duration_ms, h.watched_ms, h.view_count,
                        h.updated_at,
                        a.name AS anime_name, a.photo_url AS anime_photo,
                        s.bolim_id AS bolim_id, s.nomi AS season_name,
                        s.photo_url AS season_photo
                   FROM watch_history_db h
                   LEFT JOIN anime_db a ON a.id = h.anime_id
                   LEFT JOIN season_db s
                          ON s.anime_id = h.anime_id AND s.season_id = h.season_id
                   LEFT JOIN epizod_db e
                          ON e.anime_id = h.anime_id AND e.season_id = h.season_id
                         AND e.epizod_id = h.epizod_id
                  WHERE h.user_id = ? AND h.deleted_at = 0
                    AND e.epizod_id IS NOT NULL
                  ORDER BY h.updated_at DESC
                  LIMIT 300",
                vec![TursoArg::int(me)]).await?;

            let cols = res["cols"].as_array().cloned().unwrap_or_default();
            let rows = res["rows"].as_array().cloned().unwrap_or_default();
            let items: Vec<Value> = rows
                .iter()
                .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
                .collect();
            // Rasm manzillari ilovaga to'liq ko'rinishda beriladi.
            let items = resolve_list(
                &origin_of(&req),
                items,
                &["anime_photo", "season_photo", "video_url"],
            );
            ok_nostore(json!({"items": items, "delta": false, "now": now}))
        }

        // ── YOZUV ENDI BU YERDA EMAS ──────────────────────────
        //
        // Tomosha tarixini yozish, tarixdan yashirish, baho va
        // sevimlilar — hammasi `POST /api/sync` ga ko'chdi.
        // Sabab va hisob-kitob `sync_route` izohida.

        _ => err404("yo'l topilmadi"),
    }
}

// ═══════════════════════════════════════════════════════════════
//  POST /api/sync — YAGONA YOZUV YO'LI
// ═══════════════════════════════════════════════════════════════
//
// ── NEGA SHUNDAY (foydalanuvchi talabi va hisob-kitob) ────────
//
// TALAB: "barcha yozish va tahrirlash so'rovlari qurilmaning
// o'zida qilinadi va kuniga bir necha marta bitta paket bo'lib
// yuboriladi; bitta foydalanuvchining kunlik yozish so'rovlari
// 50 tadan oshmasin".
//
// Sabab — pul. Turso har bir YOZILGAN QATOR uchun to'lov oladi.
// Eski tartibda bitta qism ko'rilganda 7 ta qator yozilardi
// (tarix + epizod + bo'lim + 4 ta statistika chelagi), ustiga
// `last_seen_at` har 60 soniyada. Bitta faol odam kuniga ~149
// qator, 100 ming odamda oyiga ~420 million — bu $250 dan
// oshadi. Endi hammasi telefonda yig'iladi, siqiladi va bitta
// paket bo'lib keladi: kuniga ~15 qator, ya'ni ~10 barobar kam.
//
// ── PAKET NIMA QILADI ─────────────────────────────────────────
//
// ATIGI IKKI marta bazaga boradi:
//
//   1. BITTA o'qish quvuri — eski holat (tarix, bahoyingiz,
//      sevimlilaringiz, bo'lim hisoblagichlari) va paket raqami;
//   2. BITTA yozuv quvuri — hamma o'zgarish birdan.
//
// Statistika chelaklari PAKETGA bir marta yoziladi (ilgari har
// bir qism uchun alohida), bo'lim hisoblagichlari esa bo'limga
// bir marta — paketda 10 ta qism bo'lsa ham.
//
// ── IKKI MARTA SANALMASLIK ────────────────────────────────────
//
// `batch_id` — paketning bir martalik raqami. Tarmoq uzilib
// ilova o'sha paketni qayta yuborsa, worker uni tanib oladi va
// hech narsa yozmaydi (`duplicate: true`). Bu MUHIM: ko'rishlar
// soni va tomosha vaqti QO'SHILADIGAN raqamlar, ya'ni takror
// yozilsa hisob shishib ketardi.
//
// ── SOXTA RAQAMLARDAN HIMOYA ──────────────────────────────────
//
// Endi ko'rishlar sonini va tomosha vaqtini TELEFON aytadi, ya'ni
// o'zgartirilgan ilova umumiy statistikani shishirib yuborishi
// mumkin. Shu sabab har bir paketda qat'iy chegara bor: tomosha
// vaqti jami 24 soatdan, ko'rishlar 50 tadan, ro'yxatlar esa
// yuqoridagi `MAX_SYNC_*` dan oshmaydi. Telefonning soati ham
// tekshiriladi — kelajakdagi vaqt server vaqtiga tenglashtiriladi.

/// Bitta paketdagi eng ko'p tarix yozuvi.
const MAX_SYNC_HISTORY: usize = 100;

/// Baho va sevimlilar ro'yxatining eng ko'p uzunligi.
const MAX_SYNC_SMALL: usize = 50;

/// Bitta paketda qo'shiladigan eng ko'p tomosha vaqti.
const MAX_SYNC_WATCH_MS: i64 = 24 * 3_600_000;

/// Bitta paketda sanaladigan eng ko'p yangi ko'rish.
const MAX_SYNC_VIEWS: i64 = 50;

/// Bitta paketda qabul qilinadigan eng ko'p trafik (256 GiB).
const MAX_SYNC_TRAFFIC: i64 = 256 * 1024 * 1024 * 1024;

/// `IN (?,?,?)` uchun savol belgilari. Ro'yxat bo'sh bo'lsa hech
/// narsaga to'g'ri kelmaydigan `-1` qaytadi (`IN ()` — sintaksis
/// xatosi).
fn in_marks(n: usize) -> String {
    if n == 0 { return "-1".to_string(); }
    let mut out = String::with_capacity(n * 2);
    for i in 0..n {
        if i > 0 { out.push(','); }
        out.push('?');
    }
    out
}

fn add_unique(out: &mut Vec<i64>, v: i64) {
    if v > 0 && !out.contains(&v) { out.push(v); }
}

/// Bo'lim darajasidagi jamlangan o'zgarishlar.
#[derive(Default, Clone, Copy)]
struct SeasonDelta {
    views: i64,
    watch: i64,
    rating_sum: i64,
    rating_count: i64,
    fav: i64,
}

impl SeasonDelta {
    fn is_zero(&self) -> bool {
        self.views == 0 && self.watch == 0
            && self.rating_sum == 0 && self.rating_count == 0 && self.fav == 0
    }
}

async fn sync_route(mut req: Request, env: &Env) -> Result<Response> {
    let token = bearer(&req);
    let Some(u) = session_user(env, &token).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    if me <= 0 { return json_resp(&json!({"error": "unauthorized"}), 401); }

    let b: Value = req.json().await.unwrap_or(json!({}));
    let batch_id = b["batch_id"].as_str().unwrap_or("").to_string();
    if batch_id.is_empty() || batch_id.len() > 64 {
        return json_resp(&json!({"error": "batch_id noto'g'ri"}), 400);
    }

    let none: Vec<Value> = vec![];
    let history = b["history"].as_array().unwrap_or(&none);
    let ratings = b["ratings"].as_array().unwrap_or(&none);
    let favorites = b["favorites"].as_array().unwrap_or(&none);
    let pack_ops = b["packs"].as_array().unwrap_or(&none);
    let thumbs = b["thumbs"].as_array().unwrap_or(&none);
    if history.len() > MAX_SYNC_HISTORY
        || thumbs.len() > MAX_SYNC_SMALL
        || ratings.len() > MAX_SYNC_SMALL
        || favorites.len() > MAX_SYNC_SMALL
        || pack_ops.len() > MAX_SYNC_SMALL
    {
        return json_resp(&json!({"error": "paket juda katta"}), 413);
    }
    let traffic = b["traffic_bytes"].as_i64().unwrap_or(0).clamp(0, MAX_SYNC_TRAFFIC);

    // ── SOZLAMALAR (Sozlamalar oynasi) ────────────────────────
    //
    // `{"hidden_stats": [...], "chan_consent": true}` — TO'LIQ holat,
    // eskisining o'rnini bosadi. Ilova navbatda bitta qator saqlaydi
    // (`SyncQueue.putSettings`), ya'ni tugmalar necha marta bosilmasin
    // bazaga bitta yozuv ketadi.
    let settings = &b["settings"];
    let hidden_value: Option<String> = settings["hidden_stats"].as_array()
        .map(|l| clean_hidden_stats(l).join(","));
    let consent_value: Option<i64> = settings["chan_consent"].as_bool()
        .map(|v| if v { 1 } else { 0 });
    let acct_value: Option<i64> = settings["acct_filter"].as_bool()
        .map(|v| if v { 1 } else { 0 });

    let now = now_ms();

    // ── TAKROR YOZUVLAR TASHLANADI ────────────────────────────
    //
    // Ilova navbatni allaqachon siqadi, lekin paket buzilgan yoki
    // qasddan yasalgan bo'lishi mumkin: bir xil kalit ikki marta
    // kelsa, ko'rish ikki marta sanalardi.
    let mut hist_in: std::collections::HashMap<(i64, i64, i64), &Value> =
        std::collections::HashMap::new();
    let mut rate_in: std::collections::HashMap<(i64, i64), &Value> =
        std::collections::HashMap::new();
    let mut fav_in: std::collections::HashMap<(i64, i64), &Value> =
        std::collections::HashMap::new();
    let mut anime_ids: Vec<i64> = Vec::new();

    for h in history {
        let (a, s, e) = (
            h["anime_id"].as_i64().unwrap_or(0),
            h["season_id"].as_i64().unwrap_or(0),
            h["epizod_id"].as_i64().unwrap_or(0),
        );
        if a <= 0 || e <= 0 { continue; }
        add_unique(&mut anime_ids, a);
        hist_in.insert((a, s, e), h);
    }
    for r in ratings {
        let (a, s) = (r["anime_id"].as_i64().unwrap_or(0), r["season_id"].as_i64().unwrap_or(0));
        if a <= 0 { continue; }
        add_unique(&mut anime_ids, a);
        rate_in.insert((a, s), r);
    }
    for f in favorites {
        let (a, s) = (f["anime_id"].as_i64().unwrap_or(0), f["season_id"].as_i64().unwrap_or(0));
        if a <= 0 { continue; }
        add_unique(&mut anime_ids, a);
        fav_in.insert((a, s), f);
    }

    // ── 1-QUVUR: ESKI HOLAT BITTA SO'ROVDA ────────────────────
    let marks = in_marks(anime_ids.len());
    let sql_hist = format!(
        "SELECT anime_id,season_id,epizod_id,watched_ms,view_count
           FROM watch_history_db WHERE user_id=? AND anime_id IN ({marks})");
    let sql_rate = format!(
        "SELECT anime_id,season_id,stars
           FROM ratings_db WHERE user_id=? AND anime_id IN ({marks})");
    let sql_fav = format!(
        "SELECT anime_id,season_id
           FROM favorites_db WHERE user_id=? AND anime_id IN ({marks})");
    let sql_season = format!(
        "SELECT anime_id,season_id FROM season_db WHERE anime_id IN ({marks})");

    let mut args_me: Vec<TursoArg> = vec![TursoArg::int(me)];
    for id in &anime_ids { args_me.push(TursoArg::int(*id)); }
    let args_ids: Vec<TursoArg> = anime_ids.iter().map(|i| TursoArg::int(*i)).collect();

    let pre = turso_many(env, &[
        ("SELECT batch_id FROM sync_batches WHERE user_id=?", vec![TursoArg::int(me)]),
        (sql_hist.as_str(), args_me.clone()),
        (sql_rate.as_str(), args_me.clone()),
        (sql_fav.as_str(), args_me),
        (sql_season.as_str(), args_ids),
    ]).await?;

    // O'sha paket allaqachon qabul qilingan — hech narsa yozilmaydi.
    if first_row(&pre[0]).and_then(|r| r["batch_id"].as_str().map(|v| v.to_string()))
        .as_deref() == Some(batch_id.as_str())
    {
        return ok_nostore(json!({"ok": true, "duplicate": true}));
    }

    let rows_of = |res: &Value| -> Vec<Value> {
        let cols = res["cols"].as_array().cloned().unwrap_or_default();
        res["rows"].as_array().cloned().unwrap_or_default().iter()
            .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
            .collect()
    };
    let num = |v: &Value, k: &str| -> i64 { v[k].as_i64().unwrap_or(0) };

    let mut old_hist: std::collections::HashMap<(i64, i64, i64), (i64, i64)> =
        std::collections::HashMap::new();
    for r in rows_of(&pre[1]) {
        old_hist.insert(
            (num(&r, "anime_id"), num(&r, "season_id"), num(&r, "epizod_id")),
            (num(&r, "watched_ms").max(0), num(&r, "view_count").max(0)),
        );
    }
    let mut old_rate: std::collections::HashMap<(i64, i64), i64> =
        std::collections::HashMap::new();
    for r in rows_of(&pre[2]) {
        old_rate.insert((num(&r, "anime_id"), num(&r, "season_id")), num(&r, "stars"));
    }
    let mut old_fav: Vec<(i64, i64)> = Vec::new();
    for r in rows_of(&pre[3]) {
        old_fav.push((num(&r, "anime_id"), num(&r, "season_id")));
    }
    // Faqat MAVJUD bo'limlarning hisoblagichlari yangilanadi.
    let mut real_season: Vec<(i64, i64)> = Vec::new();
    for r in rows_of(&pre[4]) {
        real_season.push((num(&r, "anime_id"), num(&r, "season_id")));
    }

    // ── HISOB-KITOB (bazaga tegmasdan) ────────────────────────
    let mut seasons: std::collections::HashMap<(i64, i64), SeasonDelta> =
        std::collections::HashMap::new();
    let mut eps: std::collections::HashMap<(i64, i64, i64), (i64, i64)> =
        std::collections::HashMap::new();
    let mut watch_left = MAX_SYNC_WATCH_MS;
    let mut views_left = MAX_SYNC_VIEWS;
    let mut total_views = 0i64;
    // ANIME va BO'LIM ko'rishlari (foydalanuvchi talabi: statistikada
    // "anime ko'rishlar", "bo'lim ko'rishlar", "qism ko'rishlar" alohida).
    // Odam boshiga BITTA: shu odam shu anime/bo'limdan BIRINCHI marta qism
    // ko'rganda oshadi (`old_hist` — shu animelarning eski yozuvlari).
    let mut anime_views = 0i64;
    let mut season_views = 0i64;
    let mut seen_anime: Vec<i64> = old_hist.iter()
        .filter(|(_, (_, v))| *v > 0).map(|((a, _, _), _)| *a).collect();
    let mut seen_season: Vec<(i64, i64)> = old_hist.iter()
        .filter(|(_, (_, v))| *v > 0).map(|((a, s, _), _)| (*a, *s)).collect();
    let mut total_watch = 0i64;

    let mut stmts: Vec<(&str, Vec<TursoArg>)> = Vec::new();
    let mut hist_args: Vec<Vec<TursoArg>> = Vec::new();
    let mut hide_args: Vec<Vec<TursoArg>> = Vec::new();
    let mut rate_args: Vec<Vec<TursoArg>> = Vec::new();
    let mut fav_add: Vec<Vec<TursoArg>> = Vec::new();
    let mut fav_del: Vec<Vec<TursoArg>> = Vec::new();

    for ((aid, sid, eid), h) in &hist_in {
        let (aid, sid, eid) = (*aid, *sid, *eid);
        // Ilovadan o'chirilgan anime/bo'lim — eski navbatdan kelgan yozuv
        // tarixni qayta tiriltirmasin.
        if !real_season.contains(&(aid, sid)) { continue; }
        // Telefon soatiga ishonilmaydi.
        let at = h["updated_at"].as_i64().unwrap_or(now).clamp(0, now);

        if h["deleted"].as_bool().unwrap_or(false) {
            hide_args.push(vec![
                TursoArg::int(at), TursoArg::int(me),
                TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid),
            ]);
            continue;
        }

        let duration = h["duration_ms"].as_i64().unwrap_or(0).max(0);
        if duration <= 0 { continue; }
        let position = h["position_ms"].as_i64().unwrap_or(0).max(0);
        let watched = h["watched_ms"].as_i64().unwrap_or(0).max(0);
        let video_url = bare_name(h["video_url"].as_str().unwrap_or(""));
        let quality = h["last_quality"].as_str().unwrap_or("").to_string();

        let known = old_hist.get(&(aid, sid, eid)).copied();
        let (old_w, old_v) = known.unwrap_or((0, 0));

        // Tomosha vaqti hech qachon kamaymaydi va qism uzunligidan
        // oshmaydi (eski ilova eskirgan son yuborsa ham).
        let capped = watched.min(duration).max(old_w);
        let delta = (capped - old_w).max(0).min(watch_left.max(0));
        watch_left -= delta;

        // Ko'rish — ODAM BOSHIGA BITTA: umumiy hisob faqat shu
        // odam shu qismni BIRINCHI marta ko'rganda oshadi.
        let first_time = known.is_none() || old_v == 0;
        // Foydalanuvchi talabi (2026-12): ko'rish (tarjimon/anime sahifasidagi "Ko'rishlar") faqat shu qism kamida 1 DAQIQA ko'rilgach hisoblanadi.
        // Qaror serverda: ilovaning `new_view` belgisiga qaralmaydi (eski ilova 10 soniyada yuborsa ham, 1 daqiqaga yetmaguncha sanalmaydi).
        let view_inc = if first_time && capped >= VIEW_MIN_MS && views_left > 0 { views_left -= 1; 1 } else { 0 };

        hist_args.push(vec![
            TursoArg::int(me), TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid),
            TursoArg::text(&video_url), TursoArg::text(&quality),
            TursoArg::int(position), TursoArg::int(duration),
            TursoArg::int(capped), TursoArg::int(old_v + view_inc),
            TursoArg::int(at),
        ]);

        if view_inc > 0 {
            if !seen_anime.contains(&aid) {
                seen_anime.push(aid);
                anime_views += 1;
            }
            if !seen_season.contains(&(aid, sid)) {
                seen_season.push((aid, sid));
                season_views += 1;
            }
        }
        if view_inc > 0 || delta > 0 {
            total_views += view_inc;
            total_watch += delta;
            let e = eps.entry((aid, sid, eid)).or_insert((0, 0));
            e.0 += view_inc;
            e.1 += delta;
            let s = seasons.entry((aid, sid)).or_default();
            s.views += view_inc;
            s.watch += delta;
        }
    }

    for ((aid, sid), r) in &rate_in {
        let (aid, sid) = (*aid, *sid);
        let stars = r["stars"].as_i64().unwrap_or(0);
        if !(1..=10).contains(&stars) { continue; }
        if !real_season.contains(&(aid, sid)) { continue; }
        let at = r["updated_at"].as_i64().unwrap_or(now).clamp(0, now);
        let old = old_rate.get(&(aid, sid)).copied();
        let s = seasons.entry((aid, sid)).or_default();
        s.rating_sum += stars - old.unwrap_or(0);
        if old.is_none() { s.rating_count += 1; }
        rate_args.push(vec![
            TursoArg::int(me), TursoArg::int(aid), TursoArg::int(sid),
            TursoArg::int(stars), TursoArg::int(at),
        ]);
    }

    for ((aid, sid), f) in &fav_in {
        let (aid, sid) = (*aid, *sid);
        if !real_season.contains(&(aid, sid)) { continue; }
        let on = f["on"].as_bool().unwrap_or(true);
        let existed = old_fav.contains(&(aid, sid));
        if on && !existed {
            seasons.entry((aid, sid)).or_default().fav += 1;
            fav_add.push(vec![
                TursoArg::int(me), TursoArg::int(aid), TursoArg::int(sid),
                TursoArg::int(f["updated_at"].as_i64().unwrap_or(now).clamp(0, now)),
            ]);
        } else if !on && existed {
            seasons.entry((aid, sid)).or_default().fav -= 1;
            fav_del.push(vec![
                TursoArg::int(me), TursoArg::int(aid), TursoArg::int(sid),
            ]);
        }
    }

    // ── TARIX KADRLARI ────────────────────────────────────────
    // Fayl `/api/vd/small` bilan (worker shifrlab) allaqachon yuklangan; bu yerda faqat qism qatoriga ulanadi. Nom faqat O'ZINIKI
    // (`frame_<id>_<vaqt>.jpg`). Qator (tarix) mavjud bo'lmasa UPDATE hech narsaga tegmaydi. Almashtirilgan eski kadr paketdan keyin o'chiriladi.
    let mut thumb_args: Vec<Vec<TursoArg>> = Vec::new();
    let mut thumb_olds: Vec<(i64, i64, i64, String)> = Vec::new();
    for t in thumbs {
        let (aid, sid, eid) = (
            t["anime_id"].as_i64().unwrap_or(0),
            t["season_id"].as_i64().unwrap_or(0),
            t["epizod_id"].as_i64().unwrap_or(0),
        );
        let file = t["thumb_file"].as_str().unwrap_or("");
        if aid <= 0 || eid <= 0 || !tg_safe_name(file) || file.len() > 120
            || !file.starts_with(&format!("frame_{me}_{eid}_")) || !file.ends_with(".jpg") { continue; }
        let ms = t["thumb_ms"].as_i64().unwrap_or(0).max(0);
        let src: String = bare_name(t["thumb_src"].as_str().unwrap_or("")).chars().take(160).collect();
        thumb_olds.push((aid, sid, eid, file.to_string()));
        // Telegram `file_id` (birinchi bo'lak): fayl hali tayyor bo'lmasa bo'sh qoladi.
        let tg_id: String = vd::meta_one(env, file).await
            .and_then(|m| m["chunk_ids"].as_str().and_then(|c| c.split(',').next()).map(String::from))
            .unwrap_or_default();
        thumb_args.push(vec![
            TursoArg::text(file), TursoArg::int(ms), TursoArg::text(&src), TursoArg::text(&tg_id), TursoArg::int(now_ms()),
            TursoArg::int(me), TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid),
        ]);
    }
    // Eski kadr nomlari (almashtirilsa o'chiriladi): paketdan OLDIN o'qiladi.
    let mut thumb_forget: Vec<String> = Vec::new();
    for (aid, sid, eid, newf) in &thumb_olds {
        if let Ok(r) = turso_exec(env,
            "SELECT thumb_file FROM watch_history_db WHERE user_id=? AND anime_id=? AND season_id=? AND epizod_id=?",
            vec![TursoArg::int(me), TursoArg::int(*aid), TursoArg::int(*sid), TursoArg::int(*eid)]).await {
            if let Some(old) = first_row(&r).and_then(|x| x["thumb_file"].as_str().map(String::from)) {
                if !old.is_empty() && old != *newf && old.starts_with(&format!("frame_{me}_")) { thumb_forget.push(old); }
            }
        }
    }

    // ── 2-QUVUR: HAMMA YOZUV BIRDAN ───────────────────────────
    // `srv_at` — server vaqti (delta uchun, `/api/history?since=`).
    let srv_now = now_ms();
    for a in &hist_args {
        let mut a = a.clone();
        a.push(TursoArg::int(srv_now));
        stmts.push((
            "INSERT INTO watch_history_db
                (user_id,anime_id,season_id,epizod_id,video_url,
                 last_quality,position_ms,duration_ms,watched_ms,view_count,
                 deleted_at,updated_at,srv_at)
             VALUES (?,?,?,?,?,?,?,?,?,?,0,?,?)
             ON CONFLICT(user_id,anime_id,season_id,epizod_id) DO UPDATE SET
                video_url=excluded.video_url,
                last_quality=excluded.last_quality,
                position_ms=excluded.position_ms,
                duration_ms=excluded.duration_ms,
                watched_ms=excluded.watched_ms,
                view_count=excluded.view_count,
                deleted_at=0,
                updated_at=excluded.updated_at,
                srv_at=excluded.srv_at",
            a,
        ));
    }
    // Tarixdan yashirish — yozuv O'CHIRILMAYDI (foydalanuvchi
    // talabi), faqat `deleted_at` belgilanadi.
    for a in &hide_args {
        let mut a = a.clone();
        a.push(TursoArg::int(srv_now));
        stmts.push((
            "UPDATE watch_history_db SET deleted_at=?1, srv_at=?6
              WHERE user_id=?2 AND anime_id=?3 AND season_id=?4 AND epizod_id=?5",
            a,
        ));
    }
    for a in &thumb_args {
        stmts.push((
            "UPDATE watch_history_db SET thumb_file=?1, thumb_ms=?2, thumb_src=?3, thumb_tg_id=?4, srv_at=?5
              WHERE user_id=?6 AND anime_id=?7 AND season_id=?8 AND epizod_id=?9",
            a.clone(),
        ));
    }
    for a in &rate_args {
        stmts.push((
            "INSERT INTO ratings_db (user_id,anime_id,season_id,stars,updated_at)
             VALUES (?,?,?,?,?)
             ON CONFLICT(user_id,anime_id,season_id) DO UPDATE SET
                stars=excluded.stars, updated_at=excluded.updated_at",
            a.clone(),
        ));
    }
    for a in &fav_add {
        stmts.push((
            "INSERT OR IGNORE INTO favorites_db (user_id,anime_id,season_id,created_at)
             VALUES (?,?,?,?)",
            a.clone(),
        ));
    }
    for a in &fav_del {
        stmts.push((
            "DELETE FROM favorites_db WHERE user_id=? AND anime_id=? AND season_id=?",
            a.clone(),
        ));
    }
    for ((aid, sid, eid), (v, w)) in &eps {
        stmts.push((
            // UZ: `COALESCE` SHART — eski/yangi qatorlarda bu ustunlar NULL bo'lsa
            // `NULL + 1 = NULL` bo'lib, ko'rish hech qachon oshmasdi.
            "UPDATE epizod_db SET views_total=COALESCE(views_total,0)+?, watch_ms_total=COALESCE(watch_ms_total,0)+?
              WHERE anime_id=? AND season_id=? AND epizod_id=?",
            vec![
                TursoArg::int(*v), TursoArg::int(*w),
                TursoArg::int(*aid), TursoArg::int(*sid), TursoArg::int(*eid),
            ],
        ));
    }
    // Bo'lim qatoriga BITTA yozuv — ko'rish, tomosha vaqti, baho
    // va sevimlilar o'zgarishi birga ketadi.
    //
    // Qiymatlar NISBIY (`+?`) yoziladi: shu vaqt ichida boshqa
    // qurilmadan kelgan o'zgarish ustidan yozib yuborilmaydi.
    for ((aid, sid), d) in &seasons {
        if d.is_zero() || !real_season.contains(&(*aid, *sid)) { continue; }
        stmts.push((
            "UPDATE season_db SET
                views_total = COALESCE(views_total, 0) + ?,
                watch_ms_total = COALESCE(watch_ms_total, 0) + ?,
                rating_sum = MAX(COALESCE(rating_sum, 0) + ?, 0),
                rating_count = MAX(COALESCE(rating_count, 0) + ?, 0),
                fav_count = MAX(COALESCE(fav_count, 0) + ?, 0)
              WHERE anime_id=? AND season_id=?",
            vec![
                TursoArg::int(d.views), TursoArg::int(d.watch),
                TursoArg::int(d.rating_sum), TursoArg::int(d.rating_count),
                TursoArg::int(d.fav), TursoArg::int(*aid), TursoArg::int(*sid),
            ],
        ));

        // ── BO'LIM HISOBI QISMLARDAN QAYTA YIG'ILADI ──────────
        //
        // TOPILGAN XATO (foydalanuvchi: "bitta bo'lim va bitta
        // qism bor edi, bitta qismni ikkita odam ko'rdi, yig'indi
        // esa nimagadir 3 ta bo'lib qoldi").
        //
        // Qoida O'ZI to'g'ri edi va shunday qoladi:
        //   * qism tagida — shu qismni nechta hisob ko'rgani;
        //   * bo'lim (ma'lumotlar oynasi va kartochka) — o'sha
        //     bo'limning HAMMA qismi bo'yicha shu sonlarning
        //     YIG'INDISI.
        //
        // Xato esa hisoblashda emas, YIG'IB BORISHDA edi: ikkala
        // son ham "ustiga qo'shib" boriladi va bir marta chetga
        // chiqsa (eski tozalash faqat bo'limni nollagan, qismni
        // nollamagan; yoki qator tozalanib, odam qismni qayta
        // ko'rgan) farq MANGU qolib ketardi.
        //
        // Endi bo'lim soni qo'shib borilmaydi — har safar
        // qismlardan QAYTA YIG'ILADI. Ya'ni u ta'rifi bo'yicha
        // qismlar yig'indisiga TENG bo'ladi va hech qachon
        // "yo'q joydan" o'sa olmaydi. Buyruq yuqoridagi
        // `epizod_db` yangilanishidan KEYIN ketadi (quvurdagi
        // tartib saqlanadi), shu sabab yangi son ham hisobga
        // kiradi.
        if d.views != 0 {
            stmts.push((
                "UPDATE season_db SET views_total = (
                    SELECT COALESCE(SUM(e.views_total), 0) FROM epizod_db e
                     WHERE e.anime_id = season_db.anime_id
                       AND e.season_id = season_db.season_id)
                  WHERE anime_id=? AND season_id=?",
                vec![TursoArg::int(*aid), TursoArg::int(*sid)],
            ));
        }
    }

    // ── STATISTIKA CHELAKLARI — PAKETGA BIR MARTA ─────────────
    let hour = hour_key(now);
    let day = day_key(now);
    if anime_views > 0 {
        stmts.push((STAT_HOUR_SQL, stat_args(&hour, "anime_views", anime_views)));
        stmts.push((STAT_DAY_SQL, stat_args(&day, "anime_views", anime_views)));
    }
    if season_views > 0 {
        stmts.push((STAT_HOUR_SQL, stat_args(&hour, "season_views", season_views)));
        stmts.push((STAT_DAY_SQL, stat_args(&day, "season_views", season_views)));
    }
    if total_views > 0 {
        stmts.push((STAT_HOUR_SQL, stat_args(&hour, "views", total_views)));
        stmts.push((STAT_DAY_SQL, stat_args(&day, "views", total_views)));
    }
    if total_watch > 0 {
        stmts.push((STAT_HOUR_SQL, stat_args(&hour, "watch_ms", total_watch)));
        stmts.push((STAT_DAY_SQL, stat_args(&day, "watch_ms", total_watch)));
    }
    if traffic > 0 {
        stmts.push((STAT_HOUR_SQL, stat_args(&hour, "traffic", traffic)));
        stmts.push((STAT_DAY_SQL, stat_args(&day, "traffic", traffic)));
        stmts.push((
            "UPDATE users_db SET traffic_bytes=COALESCE(traffic_bytes,0)+? WHERE id=?",
            vec![TursoArg::int(traffic), TursoArg::int(me)],
        ));
    }

    match (&hidden_value, consent_value) {
        (Some(h), Some(c)) => stmts.push((
            "UPDATE users_db SET hidden_stats=?, chan_consent=? WHERE id=?",
            vec![TursoArg::text(h), TursoArg::int(c), TursoArg::int(me)],
        )),
        (Some(h), None) => stmts.push((
            "UPDATE users_db SET hidden_stats=? WHERE id=?",
            vec![TursoArg::text(h), TursoArg::int(me)],
        )),
        (None, Some(c)) => stmts.push((
            "UPDATE users_db SET chan_consent=? WHERE id=?",
            vec![TursoArg::int(c), TursoArg::int(me)],
        )),
        (None, None) => {}
    }
    if let Some(a) = acct_value {
        stmts.push((
            "UPDATE users_db SET acct_filter=? WHERE id=?",
            vec![TursoArg::int(a), TursoArg::int(me)],
        ));
    }

    // Emoji, GIF va stiker to'plamlari (`packs::sync_stmts`): har amal o'zini
    // tekshiradi, yaroqsizi jimgina tashlanadi.
    let (pack_stmts, pack_deleted, pack_removes) = packs::sync_stmts(me, pack_ops, now);
    let pack_count = pack_stmts.len();
    stmts.extend(pack_stmts);

    // Paket belgisi — takrorni tanib olish uchun.
    stmts.push((
        "INSERT INTO sync_batches (user_id,batch_id,at) VALUES (?,?,?)
         ON CONFLICT(user_id) DO UPDATE SET batch_id=excluded.batch_id, at=excluded.at",
        vec![TursoArg::int(me), TursoArg::text(&batch_id), TursoArg::int(now)],
    ));
    // "Oxirgi ko'rinish" — bu yerda bepul (o'sha quvurning ichida).
    if !token.is_empty() {
        stmts.push((
            "UPDATE sessions_db SET last_seen_at=? WHERE session_token=?",
            vec![TursoArg::int(now), TursoArg::text(&token_hash(&token))],
        ));
    }

    turso_batch(env, &stmts).await?;
    // Shu foydalanuvchining tarixi o'zgardi — uning shaxsiy belgisi (`/api/history?since=` Turso'siz javob berishi uchun).
    if !hist_args.is_empty() || !hide_args.is_empty() || !thumb_args.is_empty() {
        marks_bump(env, &[format!("wh_{me}")]).await;
    }
    // Almashtirilgan eski kadrlar kanaldan o'chadi (Cloudflare chegarasi uchun 5 tagacha; qolgani keyingi paketda ham qolmaydi — kam uchraydi).
    for old in thumb_forget.iter().take(5) {
        vd::forget(env, old).await;
    }
    if hidden_value.is_some() || consent_value.is_some() || acct_value.is_some() {
        forget_session_memo(&token);
    }

    if !pack_ops.is_empty() {
        packs::after_sync(env, me, &pack_deleted, pack_removes).await;
    }

    ok_nostore(json!({
        "ok": true,
        "duplicate": false,
        "packs": pack_count,
        // Ilova navbatdan AYNAN shularni o'chiradi.
        "history": hist_args.len() + hide_args.len(),
        "thumbs": thumb_args.len(),
        "ratings": rate_args.len(),
        "favorites": fav_add.len() + fav_del.len(),
        "traffic": traffic,
        "rows": stmts.len(),
    }))
}

// ═══════════════════════════════════════════════════════════════
//  BALANS, OBUNA VA TO'LOVLAR (tezcheck.uz)
// ═══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): profil sahifasida "Obuna olish va Balans
// to'ldirish" tugmasi; uning ichida uchta oyna — Obuna,
// To'ldirish, Tarix.
//
// ── NEGA HAMMASI SERVERDA ─────────────────────────────────────
//
// Pul bilan bog'liq har bir qaror WORKER da qabul qilinadi:
//
//   * tariflar narxi (`PLANS`) shu yerda — ilova aytgan narxga
//     ISHONILMAYDI, aks holda o'zgartirilgan ilova 30 kunlik
//     obunani 1 so'mga sotib olardi;
//   * balansdan pul yechish va obunani uzaytirish BITTA quvurda;
//   * to'lov haqiqatan bo'lganini FAQAT tezcheck.uz tasdiqlaydi.
//
// Kassa kalitlari (`TEZCHECK_TOKEN`, `TEZCHECK_DESK`) worker
// sirlarida turadi va ilovaga hech qachon chiqmaydi.
//
// ── TO'LOV TIZIMI ALMASHTIRILDI ───────────────────────────────
//
// Ilgari `tezchek.uz` (bitta `api_key` so'rov TANASIDA) ishlatilar
// edi. Endi `tezcheck.uz` ning savdogar API si:
//
//   * ikkita kalit va ikkovi ham SARLAVHADA:
//       `Authorization: Bearer aps_...` — hisob tokeni (maxfiy;
//       saytda faqat uning SHA-256 xeshi saqlanadi),
//       `X-Cash-Desk-Code: cdk_...` — kassa kodi;
//   * summa TIYINDA (`amount_minor`), ya'ni so'm × 100;
//   * hisob-faktura `POST /bills` bilan yaratiladi, holati esa
//     `POST /bills/{id}` bilan so'raladi;
//   * qo'shimcha: WEBHOOK — pul tushishi bilan sayt bizga o'zi
//     xabar beradi (`billing_webhook`).
//
// ── PUL IKKI MARTA QO'SHILMASLIGI ─────────────────────────────
//
// "Tekshirish" tugmasini necha marta bossa ham (va webhook necha
// marta takrorlansa ham) balans BIR MARTA oshadi: `payments_db.
// status` `pending` dan `paid` ga faqat SHARTLI o'tadi
// (`WHERE status='pending'`), balans esa o'sha o'tish
// muvaffaqiyatli bo'lgandagina oshiriladi. Ikkinchi urinish
// hech qanday qatorga tegmaydi.

/// Tezcheck savdogar API manzili.
const TEZCHECK_API: &str = "https://api.tezcheck.uz/api/merchant/v1";

/// To'lov havolasi shuncha vaqt faol turadi (foydalanuvchi
/// talabi: "har bitta havola 1 soat faol turadi, undan ko'p
/// emas").
const PAY_LINK_TTL_MS: i64 = 60 * 60 * 1000;

/// Eng kam va eng ko'p to'ldirish miqdori (so'm).
///
/// Pastki chegara tasodifiy emas: tezcheck.uz ning o'zi 1 000
/// so'mdan kam hisob-fakturani qabul qilmaydi.
const PAY_MIN: i64 = 1_000;
const PAY_MAX: i64 = 10_000_000;

/// Qaysi to'lov usullari ko'rsatiladi (bo'sh — HAMMASI).
///
/// ── SAVOL: BANK ILOVASIGA TO'G'RIDAN-TO'G'RI O'TIB BO'LADIMI ──
///
/// Foydalanuvchi so'radi: "avval saytga, saytdan keyin bank
/// ilovaga o'tmasdan to'g'ridan to'g'ri bank ilovasiga o'tsa
/// bo'ladimi".
///
/// Tekshirildi (haqiqiy hisob-faktura yaratib ko'rildi): YO'Q.
/// Tezcheck API si faqat O'Z sahifasining havolasini qaytaradi
/// (`payment_url` -> `tezcheck.uz/pay/plk_...`) va hech qanday
/// maydonda `click://` yoki `payme://` kabi to'g'ridan-to'g'ri
/// havola bermaydi. Bitta usul tanlab qo'yilganda ham o'sha
/// sahifa ochiladi — faqat ro'yxatdan tanlash bosqichi tushib
/// qoladi, telefon raqami baribir o'sha yerda so'raladi.
///
/// Shu sabab bu yerda ro'yxat BO'SH qoldirildi: odam Click va
/// Payme dan xohlaganini tanlaydi. Agar bitta bosqichni kamaytirish
/// muhimroq bo'lsa, `&["click"]` deb yozing — o'shanda ro'yxat
/// ko'rsatilmaydi.
const PAY_PROVIDERS: &[&str] = &[];

/// Obuna tariflari: (kun, narx so'mda).
///
/// Narx FAQAT shu yerda — ilova hech qanday summa yubormaydi,
/// u faqat tarifning kunini aytadi.
///
/// O'ZGARDI (foydalanuvchi talabi): kunlik mayda tariflar
/// (1/5/10/20 kun) OLIB TASHLANDI, o'rniga oylik tariflar.
///
/// ── NARXLAR YANGILANDI (foydalanuvchi talabi) ───────────────
///
/// 1 oylik  — 15 000 (o'zgarmadi)
/// 3 oylik  — 39 000 -> 42 000
/// 6 oylik  — 66 000 -> 80 000
/// 12 oylik — 120 000 -> 150 000
///
/// Chegirma 1 oylik narxga (15 000) nisbatan:
///
///   3 oy:  45 000 o'rniga  42 000  ->  3 000 kam  (~7%)
///   6 oy:  90 000 o'rniga  80 000  -> 10 000 kam  (~11%)
///  12 oy: 180 000 o'rniga 150 000  -> 30 000 kam  (~17%)
///
/// MUHIM: narx SOTIB OLINAYOTGAN paytda shu yerdan o'qiladi
/// (`buy` -> `plan_price`), ilova faqat KUNNI yuboradi. Ya'ni
/// bu ro'yxatni o'zgartirish YETARLI: ilovada ham, bazada ham
/// boshqa hech narsaga tegish kerak emas.
///
/// Allaqachon olingan obunalar TEGILMAYDI — ular to'langan va
/// muddati o'z holicha davom etadi.
const PLANS: [(i64, i64); 4] = [
    (30, 15_000),
    (90, 42_000),
    (180, 80_000),
    (365, 150_000),
];

fn plan_price(days: i64) -> Option<i64> {
    PLANS.iter().find(|(d, _)| *d == days).map(|(_, p)| *p)
}

/// Tarif nomi: "1 oylik obuna", "3 oylik obuna", ...
///
/// Ilovadagi `planLabel()` bilan bir xil qoida — jurnal yozuvlari
/// ekrandagi nom bilan mos tushsin.
fn plan_label(days: i64) -> String {
    if days >= 365 {
        return "12 oylik obuna".to_string();
    }
    if days > 0 && days % 30 == 0 {
        return format!("{} oylik obuna", days / 30);
    }
    format!("{days} kunlik obuna")
}

/// Tezcheck xatosini odam o'qiydigan matnga aylantiradi.
///
/// Sayt xatoni bir necha xil ko'rinishda qaytaradi: ba'zan
/// `{"error":"..."}` satr, ba'zan `{"error":{"message":"..."}}`
/// obyekt, ba'zan esa `{"message":"..."}`. Ilgari faqat bittasi
/// o'qilardi va qolganida ekranda "noma'lum xato" chiqardi.
///
/// Xato KODI (`auth.unauthenticated`, `request.rate_limited`, ...)
/// ham qaraladi: matn topilmasa hech bo'lmasa kod ko'rinadi, aks
/// holda jurnalda "noma'lum xato" dan boshqa hech narsa qolmasdi.
fn tezcheck_why(resp: &Value) -> String {
    // ── KOD HAM KO'RSATILADI ────────────────────────────────
    //
    // TOPILGAN MUAMMO: ekranda faqat sayt yuborgan MATN chiqardi
    // ("Joriy holatda bu amalga ruxsat berilmaydi"). Bunday matn
    // bir necha xil xatoga to'g'ri keladi — kassa to'lov qabul
    // qilmayaptimi, token boshqa kassaga tegishlimi, yoki hisob
    // hali faollashtirilmaganmi — ajratib bo'lmasdi.
    //
    // Kod (`auth.permission_denied`, `resource.state_invalid`,
    // `merchant.suspended`, ...) buni bir zumda ayirib beradi, shu
    // sabab u matn yoniga qo'shiladi.
    let code = [&resp["error"]["code"], &resp["code"]]
        .iter()
        .find_map(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("");
    for v in [
        &resp["error"]["message"], &resp["message"], &resp["error"],
        &resp["reason"], &resp["detail"],
    ] {
        if let Some(s) = v.as_str() {
            if !s.is_empty() {
                return if code.is_empty() {
                    s.to_string()
                } else {
                    format!("{s} [{code}]")
                };
            }
        }
    }
    if !code.is_empty() {
        return code.to_string();
    }
    // 422 da maydonlar bo'yicha xatolar keladi: {"errors":{"amount_minor":["..."]}}
    if let Some(m) = resp["errors"].as_object() {
        if let Some((field, list)) = m.iter().next() {
            if let Some(first) = list.as_array().and_then(|a| a.first()) {
                if let Some(s) = first.as_str() {
                    return format!("{field}: {s}");
                }
            }
        }
    }
    "noma'lum xato".to_string()
}

/// Tezcheck'ga POST so'rovi: `(HTTP holati, javob)`.
///
/// HTTP holati ham qaytariladi, chunki yangi API "bo'ldi/bo'lmadi"
/// ni javob TANASIDAGI bayroq bilan emas, HOLAT KODI bilan
/// bildiradi (muvaffaqiyat — 2xx). Ilgarigi `ok: true` maydoni
/// yo'q.
async fn tezcheck(env: &Env, path: &str, body: Value) -> Result<(u16, Value)> {
    tezcheck_req(env, path, body, true).await
}

/// `tezcheck` ning o'zi, faqat kassa sarlavhasini yubormaslik
/// mumkin: `POST /cash-desks` hujjatga ko'ra AYNAN shusiz
/// chaqiriladi (u kassa kodini bilish uchun mo'ljallangan).
async fn tezcheck_req(env: &Env, path: &str, body: Value, with_desk: bool) -> Result<(u16, Value)> {
    // `wrangler secret put` ba'zan oxiriga qator tashlashni ham
    // qo'shib yuboradi. O'sha ko'rinmas belgi tufayli sayt
    // "Invalid api key" deb javob berardi — shuning uchun
    // kalitlarning chetlarini albatta tozalaymiz.
    let token = env.secret("TEZCHECK_TOKEN")?.to_string().trim().to_string();
    let desk = env.secret("TEZCHECK_DESK")?.to_string().trim().to_string();
    if token.is_empty() || desk.is_empty() {
        return Err(Error::RustError(
            "TEZCHECK_TOKEN yoki TEZCHECK_DESK qo'yilmagan".into(),
        ));
    }

    let h = Headers::new();
    h.set("Content-Type", "application/json")?;
    h.set("Accept", "application/json")?;
    h.set("Authorization", &format!("Bearer {token}"))?;
    if with_desk {
        h.set("X-Cash-Desk-Code", &desk)?;
    }
    let req = Request::new_with_init(
        &format!("{TEZCHECK_API}{path}"),
        RequestInit::new()
            .with_method(Method::Post)
            .with_headers(h)
            .with_body(Some(body.to_string().into())),
    )?;
    let mut r = Fetch::Request(req).send().await?;
    let status = r.status_code();
    Ok((status, r.json().await.unwrap_or(json!({}))))
}

/// Kassa nega to'lov qabul qilmayotganini aniqlaydi.
///
/// ── TOPILGAN MUAMMO: `resource.state_invalid` ────────────────
///
/// `POST /bills` 409 `resource.state_invalid` qaytarsa, ekranda
/// faqat "Joriy holatda bu amalga ruxsat berilmaydi" chiqardi —
/// nima qilish kerakligi noma'lum edi. Hujjatga ko'ra bu hisob
/// yaratishda KASSA holati bilan bog'liq: kassa `draft`,
/// `paused`, `suspended` yoki `archived` bo'lsa (yoki unda
/// birorta to'lov usuli yoqilmagan bo'lsa) `accepts_payments`
/// `false` bo'ladi va hisob yaratilmaydi.
///
/// Shu sabab xatodan keyin `POST /cash-desks` so'raladi va
/// BIZNING kassamiz (`TEZCHECK_DESK`) holati matnga qo'shiladi.
/// Bu kod bilan tuzatib bo'lmaydigan narsa — kassani tezcheck.uz
/// kabinetida faollashtirish kerak — lekin endi ekranning o'zi
/// aynan shuni aytadi.
async fn desk_diagnosis(env: &Env) -> Option<String> {
    let desk = env.secret("TEZCHECK_DESK").ok()?.to_string().trim().to_string();
    let (code, resp) = tezcheck_req(env, "/cash-desks", json!({}), false).await.ok()?;
    if !(200..300).contains(&code) {
        return None;
    }
    let list = resp["data"].as_array()?;
    let Some(d) = list.iter().find(|d| d["code"].as_str() == Some(desk.as_str())) else {
        return Some(format!(
            "TEZCHECK_DESK bu tokenga tegishli kassalar orasida yo'q \
             (tokenga {} ta kassa ko'rinadi) — kassa kodini tekshiring",
            list.len()
        ));
    };
    let state = d["state"].as_str().unwrap_or("?");
    // ── MAYDON YO'Q BO'LSA "?" — "false" EMAS ────────────────
    //
    // TOPILGAN XATO: ekranda `rejim=?` chiqdi, ya'ni sayt javobida
    // `mode` maydoni umuman yo'q. `accepts_payments` ham yo'q
    // bo'lishi mumkin edi, lekin u `false` deb ko'rsatilardi va
    // "usullarni yoqing" degan noto'g'ri maslahat chiqardi.
    let mode = d["mode"].as_str().unwrap_or("?");
    let accepts = d["accepts_payments"].as_bool();
    let accepts_txt = accepts.map(|b| b.to_string()).unwrap_or_else(|| "?".into());

    // ── KASSADA HAQIQATDA QAYSI USULLAR BOR ─────────────────
    //
    // `POST /payment-methods` platforma va kassa qoidalari
    // qo'llangandan KEYINGI ro'yxatni beradi. Kabinetda "yoniq"
    // ko'rinsa-yu, bu yerda bo'sh bo'lsa — muammo tezcheck
    // tomonida (provayder ulanmagan, shartnoma tasdiqlanmagan).
    let methods = match tezcheck(env, "/payment-methods", json!({})).await {
        Ok((c, r)) if (200..300).contains(&c) => match r["data"].as_array() {
            Some(a) if a.is_empty() => "usullar=BO'SH".to_string(),
            Some(a) => format!(
                "usullar={}",
                a.iter()
                    .map(|m| format!(
                        "{}({}-{} so'm)",
                        m["provider_code"].as_str().unwrap_or("?"),
                        m["min_amount_minor"].as_i64().unwrap_or(0) / 100,
                        m["max_amount_minor"].as_i64().unwrap_or(0) / 100,
                    ))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            None => "usullar=?".to_string(),
        },
        Ok((c, r)) => format!("usullar: {c} {}", tezcheck_why(&r)),
        Err(_) => "usullar=?".to_string(),
    };

    let hint = match state {
        "draft" => "kassa hali faollashtirilmagan (draft) — kabinetda sozlashni oxiriga yetkazing",
        "paused" => "kassa to'xtatib qo'yilgan (paused) — kabinetda qayta yoqing",
        "suspended" => "kassa tezcheck tomonidan to'xtatilgan (suspended) — qo'llab-quvvatlashga yozing",
        "archived" => "kassa arxivlangan (archived) — faol kassaning kodini qo'ying",
        _ if methods == "usullar=BO'SH" => "kassada birorta ham ishlaydigan to'lov usuli yo'q — tezcheck qo'llab-quvvatlashiga yozing",
        _ => "sabab tezcheck tomonida — request_id bilan qo'llab-quvvatlashga yozing",
    };
    Some(format!(
        "Kassa: holat={state}, rejim={mode}, to'lov qabul qiladi={accepts_txt}, {methods} — {hint}"
    ))
}

// ═══════════════════════════════════════════════════════════════
//  PULLIK / BEPUL BO'LIMLAR — YARMI/YARMI (+ pullik bo'limning 1-qismi bepul)
// ═══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi, 2026-12-04):
//   1. Bo'limlar oxirgi qism qachon joylangani bo'yicha tartiblanadi
//      (eng yangi qism qo'shilgan bo'lim — tepada).
//   2. Yarmi (eng yangilari, tepadagilar) — PULLIK, qolgani (eski) — BEPUL.
//   3. Yarim YUQORIGA yaxlitlanadi, ya'ni PULLIK ko'proq bo'lishi mumkin:
//        10 ta -> 5 pullik + 5 bepul;  11 ta -> 6 + 5;  3 ta -> 2 + 1;
//        1 ta -> 1 pullik + 0 bepul.
//   4. Pullik bo'limda BIRDAN KO'P qism bo'lsa, uning 1-qismi (eng kichik
//      `epizod_number`) sinov sifatida BEPUL. Bo'limda 1 ta qism bo'lsa —
//      u pullik qoladi.
//   * qismi (ilovada ko'rinadigani) yo'q bo'limlar sanalmaydi.
//
// Hisob: `paid_seasons` — PULLIK `(anime_id, season_id)` to'plami
// (tartib: `MAX(epizod_db.created_at)` o'sish bo'yicha, teng bo'lsa
// (anime_id, season_id); eng eskilarining `len/2` tasi bepul, qolgani pullik).
// To'plamda YO'Q bo'lim (qismi yo'q ham) — bepul deb belgilanadi.
//   * `mark_free`        — bo'lim obyektiga `free` (bepulmi);
//   * `episode_is_free`  — qism darajasi (`GET /api/epizods/:a/:s` da `free`).
// Natija bazadan o'qiladi, yozuv YO'Q; keshlanadi (pastdagi "TEZLIK").
//
// DIQQAT — bu belgi HOZIRCHA FAQAT KO'RSATISH uchun: `/api/tg/deliver`,
// `/api/play/`, `/api/vd/*` obunani tekshirmaydi (KEYINGI_VAZIFA.md).

// ── TEZLIK (foydalanuvchi: "bepul ko'rishda ilova juda sekin") ──
//
// Hisob butun `epizod_db` ni GROUP BY bilan o'qiydi. Ilgari natija
// faqat SHU izolyatda 60 soniya turardi — Cloudflare esa so'rovlarni
// ko'p izolyatga tarqatadi, ya'ni bo'limlar ro'yxati, bo'lim oynasi va
// HAR BIR video nusxasi (`/api/tg/deliver`, obunasiz odamda) ko'pincha
// shu og'ir so'rovni kutardi (va har safar hamma qatorni o'qib, pul
// sarflardi). Endi natija Cloudflare keshida (Cache API, butun data
// markaz uchun bitta) 10 daqiqa, izolyat xotirasida esa 2 daqiqa turadi.

const PAID_SEASONS_TTL_MS: i64 = 120_000;
const PAID_SEASONS_EDGE_SECS: u32 = 600;
const PAID_SEASONS_EDGE_URL: &str = "https://arumediatv-paid-seasons.internal/v2";

thread_local! {
    static PAID_SEASONS_CACHE: std::cell::RefCell<Option<(i64, std::collections::HashSet<(i64, i64)>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Tartiblangan (eskidan yangiga) bo'limlardan PULLIK to'plam: eng eskilarining
/// `len/2` tasi (pastga yaxlitlash) bepul, qolgani — pullik (ya'ni pullik soni
/// yuqoriga yaxlitlanadi: 10 -> 5, 11 -> 6, 3 -> 2).
fn paid_from_oldest_first(ids: &[(i64, i64)]) -> std::collections::HashSet<(i64, i64)> {
    ids.iter().skip(ids.len() / 2).cloned().collect()
}

/// Qism bepulmi. `season_paid` — bo'lim pullikmi, `index` — qismning bo'limdagi
/// tartibi (0 = eng kichik `epizod_number`), `count` — bo'limdagi ko'rinadigan
/// qismlar soni. Pullik bo'limda 1-qism faqat qismlar BIRDAN KO'P bo'lsa bepul.
fn episode_is_free(season_paid: bool, index: usize, count: usize) -> bool {
    !season_paid || (index == 0 && count > 1)
}

fn paid_pairs(v: &Value) -> std::collections::HashSet<(i64, i64)> {
    v.as_array().map(|a| a.iter()
        .filter_map(|p| Some((p.get(0)?.as_i64()?, p.get(1)?.as_i64()?)))
        .collect())
        .unwrap_or_default()
}

async fn paid_seasons_edge_get() -> Option<std::collections::HashSet<(i64, i64)>> {
    let req = Request::new(PAID_SEASONS_EDGE_URL, Method::Get).ok()?;
    let mut hit = Cache::default().get(&req, false).await.ok()??;
    let v: Value = hit.json().await.ok()?;
    Some(paid_pairs(&v))
}

async fn paid_seasons_edge_put(paid: &std::collections::HashSet<(i64, i64)>) {
    let list: Vec<Value> = paid.iter().map(|(a, s)| json!([a, s])).collect();
    let Ok(mut resp) = Response::from_json(&json!(list)) else { return };
    let _ = resp.headers_mut().set("Cache-Control", &format!("public, max-age={PAID_SEASONS_EDGE_SECS}"));
    if let Ok(req) = Request::new(PAID_SEASONS_EDGE_URL, Method::Get) {
        let _ = Cache::default().put(&req, resp).await;
    }
}

/// PULLIK bo'limlar to'plami: `(anime_id, season_id)` (qolgani bepul).
async fn paid_seasons(env: &Env) -> std::collections::HashSet<(i64, i64)> {
    let now = now_ms();
    let hit = PAID_SEASONS_CACHE.with(|c| {
        c.borrow().as_ref().filter(|(at, _)| now - *at < PAID_SEASONS_TTL_MS).map(|(_, v)| v.clone())
    });
    if let Some(v) = hit {
        return v;
    }
    if let Some(v) = paid_seasons_edge_get().await {
        PAID_SEASONS_CACHE.with(|c| *c.borrow_mut() = Some((now, v.clone())));
        return v;
    }
    // FAQAT ILOVADA KO'RINADIGAN qismlar sanaladi (foydalanuvchi talabi:
    // "bo'limga shifrlangan, ya'ni ilovada ko'rinadigan qism joylanishi
    // bilan pullik bo'ladi"): kodlangan sifati bor yoki kalitli (shifrlangan)
    // asl video. Hali kodlanmagan, kalitsiz asl video (kodlash botidan
    // kelgan, navbatda turgan) bo'limni pullik qilmaydi — u ilovada
    // ko'rinmaydi (`episode_ready`, `with_encrypted_origin`).
    let res = turso_exec(env,
        "SELECT anime_id, season_id FROM epizod_db
          WHERE COALESCE(url_360p,'')<>'' OR COALESCE(url_480p,'')<>''
             OR COALESCE(url_720p,'')<>'' OR COALESCE(url_1080p,'')<>''
             OR (COALESCE(origin_video,'')<>'' AND LENGTH(COALESCE(origin_key,'')) IN (32,64))
          GROUP BY anime_id, season_id
          ORDER BY MAX(COALESCE(created_at,0)) ASC, anime_id ASC, season_id ASC",
        vec![]).await;
    let Ok(res) = res else {
        // Baza javob bermadi — keshdagi (eskirgan) nusxa, u ham yo'q bo'lsa hech narsa pullik emas.
        return PAID_SEASONS_CACHE.with(|c| c.borrow().as_ref().map(|(_, v)| v.clone()).unwrap_or_default());
    };
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let ids: Vec<(i64, i64)> = res["rows"].as_array().cloned().unwrap_or_default().iter()
        .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
        .map(|o| (jint(&o, "anime_id"), jint(&o, "season_id")))
        .collect();
    let paid = paid_from_oldest_first(&ids);
    PAID_SEASONS_CACHE.with(|c| *c.borrow_mut() = Some((now, paid.clone())));
    paid_seasons_edge_put(&paid).await;
    paid
}

/// Qism ko'rinadigan bo'ldi (yangi qism, kodlangan sifat, shifrlangan asl
/// video) — pullik/bepul ro'yxati DARHOL qayta hisoblansin: izolyat
/// xotirasi va shu data markazdagi Cloudflare keshi tozalanadi. (Boshqa
/// data markazlarda kesh muddati — 10 daqiqagacha — tugaguncha eski
/// ro'yxat turishi mumkin.)
async fn free_seasons_forget() {
    PAID_SEASONS_CACHE.with(|c| *c.borrow_mut() = None);
    let _ = Cache::default().delete(PAID_SEASONS_EDGE_URL, false).await;
    VISIBLE_EPS_CACHE.with(|c| *c.borrow_mut() = None);
    let _ = Cache::default().delete(VISIBLE_EPS_EDGE_URL, false).await;
}

// ── BO'LIMDA ILOVADA KO'RINADIGAN QISMLAR SONI ─────────────────
//
// TOPILGAN XATO (foydalanuvchi: "kartochkada ilovada mavjud bo'lmagan
// qismlar ham ko'rsatilyapti"): `season_db.epizod_count` bazadagi HAMMA
// qismni sanaydi — hali kodlanmagan / video joylanmaganlarini ham.
// Kartadagi "N ta qism" endi faqat KO'RINADIGAN qismlardan (`paid_seasons`
// dagi shart bilan bir xil). Hisob isolyat xotirasida va Cloudflare
// keshida 10 daqiqa turadi — har so'rovda Turso'ga borilmaydi.
const VISIBLE_EPS_EDGE_URL: &str = "https://arumediatv-visible-eps.internal/v1";

thread_local! {
    static VISIBLE_EPS_CACHE: std::cell::RefCell<Option<(i64, std::collections::HashMap<(i64, i64), i64>)>> =
        const { std::cell::RefCell::new(None) };
}

async fn visible_episode_counts(env: &Env) -> Option<std::collections::HashMap<(i64, i64), i64>> {
    // TOPILGAN XATO (poster ustida o'chirilgan qismlar soni qolib ketardi): bu hisob vaqt bo'yicha (2-10 daqiqa) keshlanardi. Qism o'chirilganda
    // o'zgarish belgisi darhol yangilanadi, ilova ro'yxatni shu zahoti qayta so'raydi va JAVOB TANASI yangi belgi ostida ESKI hisob bilan
    // keshlanib qolardi (o'chirgandan keyingi `free_seasons_forget` esa kechikardi). Endi hisob keshlanmaydi: javob tanasi o'zi belgi
    // bo'yicha keshlanadi (jadval o'zgarmaguncha Turso'ga bormaydi), o'zgarganda esa hisob DOIM yangi o'qiladi.
    // TOPILGAN XATO (One Piece: kartada "70 ta qism", ro'yxatda 34 tasi): qism ro'yxati (`GET /api/epizods/:a/:s`) BIRINCHI tayyor bo'lmagan qismda
    // to'xtaydi, hisob esa tayyor qismlarning hammasini sanardi. Endi hisob ham shu qoida bilan: qism raqami bo'yicha boshidan birinchi tayyor
    // bo'lmagan qismgacha bo'lganlar.
    let res = turso_exec(env,
        "SELECT anime_id, season_id,
                (COALESCE(url_360p,'')<>'' OR COALESCE(url_480p,'')<>'' OR COALESCE(url_720p,'')<>'' OR COALESCE(url_1080p,'')<>''
                 OR (COALESCE(origin_video,'')<>'' AND LENGTH(COALESCE(origin_key,'')) IN (32,64))) AS ready
           FROM epizod_db ORDER BY anime_id, season_id, epizod_number ASC",
        vec![]).await.ok()?;
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let mut counts: std::collections::HashMap<(i64, i64), i64> = std::collections::HashMap::new();
    let mut stopped: std::collections::HashSet<(i64, i64)> = std::collections::HashSet::new();
    for r in res["rows"].as_array().cloned().unwrap_or_default().iter() {
        let o = row_to_obj(&cols, r.as_array().unwrap_or(&vec![]));
        let key = (jint(&o, "anime_id"), jint(&o, "season_id"));
        if stopped.contains(&key) { continue; }
        if jint(&o, "ready") == 1 { *counts.entry(key).or_insert(0) += 1; } else { stopped.insert(key); }
    }
    Some(counts)
}

/// Bo'lim obyektlaridagi `epizod_count` ni ko'rinadigan qismlar soniga almashtiradi.
fn mark_visible_counts(items: &mut [Value], counts: &std::collections::HashMap<(i64, i64), i64>) {
    for o in items.iter_mut() {
        let key = (jint(o, "anime_id"), jint(o, "season_id"));
        o["epizod_count"] = json!(counts.get(&key).copied().unwrap_or(0));
    }
}

/// Bo'lim obyektlariga `free` (bepulmi) maydonini qo'shadi: pullik to'plamda
/// bo'lmagan hamma bo'lim bepul.
fn mark_free(items: &mut [Value], paid: &std::collections::HashSet<(i64, i64)>) {
    for o in items.iter_mut() {
        let key = (jint(o, "anime_id"), jint(o, "season_id"));
        o["free"] = json!(!paid.contains(&key));
    }
}

/// Qism fayli nomidan `(anime_id, season_id)`:
/// `ep_<a>_<s>_...` yoki `orig_<kim>_<a>_<s>_...`.
fn season_of_file(name: &str) -> Option<(i64, i64)> {
    let p: Vec<&str> = name.split('_').collect();
    let (a, s) = match p.first().copied()? {
        "ep" => (p.get(1)?, p.get(2)?),
        "orig" => (p.get(2)?, p.get(3)?),
        _ => return None,
    };
    Some((a.parse().ok()?, s.parse().ok()?))
}

// ── HAQIQIY TO'SIQ: PULLIK QISM FAYLI VA KALITI ─────────────────
//
// TOPILGAN MUAMMO: `free` belgisi faqat ilova interfeysi uchun edi — server
// pullik qismning faylini va ochish kalitini obunasiz foydalanuvchiga ham
// berardi. Fayllar shifrlangan, shu sabab to'siq — KALIT va fayl nusxasini
// BERMASLIK: `/api/tg/deliver` (fayl + `keys`) va `/api/vd/info` (`key`)
// ikkalasi shu funksiyadan o'tadi. (`/api/play/vd~...` faqat shifrlangan
// baytlarni beradi, kalitsiz ular ma'nosiz.)
//
// Qoida: pullik bo'limning (qismlari birdan ko'p) 1-qismi hamma uchun ochiq,
// boshqa qismlari — faqat faol obunali foydalanuvchi va admin uchun.

/// Qism fayli nomi ochiq (bepul) fayl nomlari ro'yxatidagi qismga tegishlimi
/// (asl video bo'laklari `<asl>.p<N>` ham shu qismniki).
fn name_in_free_set(name: &str, free_names: &[String], origin: &str) -> bool {
    free_names.iter().any(|f| f == name)
        || (!origin.is_empty() && origin_part_index(origin, name).is_some())
}

/// Pullik bo'limdagi qism fayllari bo'yicha ruxsat: `denied` — foydalanuvchi OLA OLMAYDIGANLAR
/// (pullik bo'limning bepul bo'lmagan qismlari, obunasiz); `gated` — obunali foydalanuvchi oladigan,
/// lekin KALITI telefonda doimiy saqlanmasligi kerak bo'lgan fayllar (ilova har ochilganda serverdan
/// qayta so'raydi: obuna tugagach kalit ham, qism ham yopiladi). Qism bo'lmagan nomlar (rasm,
/// yozishma) hech qachon rad etilmaydi. `until` — obuna tugashi, ma'lum bo'lsa.
#[derive(Default)]
struct EpisodeAccess {
    denied: std::collections::HashSet<String>,
    gated: std::collections::HashSet<String>,
}

async fn paid_episode_access(env: &Env, user: &Value, names: &[String], until: Option<i64>) -> EpisodeAccess {
    let mut out = EpisodeAccess::default();
    if is_admin(user) {
        return out;
    }
    let mut by_season: std::collections::HashMap<(i64, i64), Vec<&String>> = std::collections::HashMap::new();
    for n in names {
        if let Some(k) = season_of_file(n) {
            by_season.entry(k).or_default().push(n);
        }
    }
    if by_season.is_empty() {
        return out;
    }
    let paid = paid_seasons(env).await;
    if !by_season.keys().any(|k| paid.contains(k)) {
        return out;
    }
    let until = match until {
        Some(u) => u,
        None => sub_until(env, user["id"].as_i64().unwrap_or(0)).await,
    };
    let subscribed = until > now_ms();
    for (key, files) in by_season {
        if !paid.contains(&key) {
            continue;
        }
        // Bo'limning ko'rinadigan qismlari (ro'yxat bilan bir xil qoida: birinchi tayyor
        // bo'lmaganda to'xtaydi). Bazaga javob bermasa — bepul qism yo'q deb olinadi (xavfsiz tomon).
        let res = turso_exec(env,
            "SELECT * FROM epizod_db WHERE anime_id=? AND season_id=? ORDER BY epizod_number ASC",
            vec![TursoArg::int(key.0), TursoArg::int(key.1)]).await;
        let mut free_names: Vec<String> = Vec::new();
        let mut free_origin = String::new();
        if let Ok(res) = res {
            let cols = res["cols"].as_array().cloned().unwrap_or_default();
            let mut ready: Vec<Value> = Vec::new();
            for r in res["rows"].as_array().cloned().unwrap_or_default().iter() {
                let obj = with_encrypted_origin(row_to_obj(&cols, r.as_array().unwrap_or(&vec![])));
                if !episode_ready(&obj) {
                    break;
                }
                ready.push(obj);
            }
            if ready.len() > 1 {
                let first = &ready[0];
                for q in QUALITIES.iter() {
                    let v = bare_name(first[format!("url_{q}").as_str()].as_str().unwrap_or(""));
                    if !v.is_empty() {
                        free_names.push(v);
                    }
                }
                free_origin = bare_name(first["origin_video"].as_str().unwrap_or(""));
                if !free_origin.is_empty() {
                    free_names.push(free_origin.clone());
                }
            }
        }
        for f in files {
            if name_in_free_set(f, &free_names, &free_origin) {
                continue;
            }
            if subscribed {
                out.gated.insert(f.clone());
            } else {
                out.denied.insert(f.clone());
            }
        }
    }
    out
}

/// Obuna tugash vaqti (ms). Obunasi yo'q bo'lsa 0.
async fn sub_until(env: &Env, user: i64) -> i64 {
    let res = turso_exec(env, "SELECT expires_at FROM subs_db WHERE user_id=?",
        vec![TursoArg::int(user)]).await;
    res.ok()
        .and_then(|r| first_row(&r))
        .and_then(|r| r["expires_at"].as_i64())
        .unwrap_or(0)
}

/// So'mni tiyinga: tezcheck.uz barcha summani TIYINDA oladi.
///
/// TOPILGAN XATA XAVFI: bu o'girish unutilsa, 15 000 so'mlik
/// obuna uchun 150 so'm undirilardi (yoki teskarisi — odam 100
/// barobar ko'p to'lardi). Shu sabab o'girish BITTA joyda.
fn to_minor(sum: i64) -> i64 {
    sum * 100
}

/// POST /api/billing/create — to'lov havolasi yaratish.
async fn billing_create(mut req: Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let b: Value = req.json().await.unwrap_or(json!({}));
    let amount = b["amount"].as_i64().unwrap_or(0);
    if !(PAY_MIN..=PAY_MAX).contains(&amount) {
        return json_resp(&json!({
            "error": format!("Summa {PAY_MIN} dan {PAY_MAX} gacha bo'lishi kerak")
        }), 400);
    }

    // Bizning tomondagi raqam: sayt uni `external_reference` da
    // qaytaradi va webhook kelganda YOZUVNI TOPISH uchun ishlaydi.
    let reference = format!("aru-{me}-{}", now_ms());

    let mut body = json!({
        "amount_minor": to_minor(amount),
        "title": format!("ARUMEDIATV — balans to'ldirish ({amount} so'm)"),
        "external_reference": reference,
    });
    // Bitta to'lov usuli tanlab qo'yilgan bo'lsa — foydalanuvchi
    // ro'yxatdan tanlamaydi (`PAY_PROVIDERS` izohiga qarang).
    if !PAY_PROVIDERS.is_empty() {
        body["allowed_provider_codes"] = json!(PAY_PROVIDERS);
    }

    let (code, resp) = tezcheck(env, "/bills", body).await?;
    // Yangi API muvaffaqiyatni HOLAT KODI bilan bildiradi (201).
    if !(200..300).contains(&code) {
        let mut why = tezcheck_why(&resp);
        // Qo'llab-quvvatlash xatoni aynan shu raqam bilan topadi.
        if let Some(rid) = resp["error"]["request_id"].as_str() {
            why = format!("{why} (request_id: {rid})");
        }
        // 409 — kassa hozir to'lov qabul qilmayapti. Sababi
        // kodda emas, tezcheck kabinetida: `desk_diagnosis`
        // aynan nima qilish kerakligini aytadi.
        if code == 409 {
            if let Some(d) = desk_diagnosis(env).await {
                why = format!("{why}. {d}");
            }
        }
        return json_resp(&json!({
            "error": format!("To'lov yaratilmadi: {why}")
        }), 502);
    }
    let order_id = resp["data"]["bill"]["id"].as_str().unwrap_or("").to_string();
    if order_id.is_empty() {
        return json_resp(&json!({"error": "hisob raqami kelmadi"}), 502);
    }
    // ── HAVOLA BIR MARTA BERILADI ───────────────────────────
    //
    // Sayt `payment_url` ni FAQAT yaratilganda qaytaradi (keyin u
    // `null` bo'ladi). Shu sabab uni shu zahoti bazaga yozamiz —
    // aks holda odam oynani yopsa havola butunlay yo'qolardi.
    let pay_url = resp["data"]["payment_url"].as_str().unwrap_or("").to_string();
    if pay_url.is_empty() {
        return json_resp(&json!({"error": "to'lov havolasi kelmadi"}), 502);
    }

    let now = now_ms();
    let expires = now + PAY_LINK_TTL_MS;
    // Eski, muddati o'tgan havolalar shu yerda ham tozalanadi:
    // odam balans oynasini ochmasdan turib yangi havola
    // yaratishi mumkin va o'sha holda tozalash hech qachon
    // ishga tushmasdi.
    let _ = turso_exec(env,
        "DELETE FROM payments_db WHERE status='pending' AND expires_at < ?",
        vec![TursoArg::int(now)]).await;
    turso_exec(env,
        "INSERT INTO payments_db
            (order_id,user_id,amount,status,pay_url,created_at,expires_at)
         VALUES (?,?,?,'pending',?,?,?)
         ON CONFLICT(order_id) DO UPDATE SET
            user_id=excluded.user_id, amount=excluded.amount,
            pay_url=excluded.pay_url, expires_at=excluded.expires_at",
        vec![
            TursoArg::text(&order_id), TursoArg::int(me), TursoArg::int(amount),
            TursoArg::text(&pay_url), TursoArg::int(now), TursoArg::int(expires),
        ]).await?;

    ok_nostore(json!({
        "ok": true,
        "order_id": order_id,
        "pay_url": pay_url,
        "amount": amount,
        "expires_at": expires,
    }))
}

/// To'langan to'lovni HISOBGA OLADI: balansni oshiradi va
/// tarixga yozadi. Ikki joydan chaqiriladi — "Tekshirish" tugmasi
/// (`billing_check`) va webhook (`billing_webhook`).
///
/// ── PUL BIR MARTA QO'SHILADI ──────────────────────────────────
///
/// Holat `pending` dan `paid` ga SHARTLI o'tadi. Ikkinchi chaqiruv
/// (tugma qayta bosildi, webhook takrorlandi, ikkovi bir vaqtda
/// keldi) HECH QANDAY qatorga tegmaydi, ya'ni balans ikkinchi
/// marta oshmaydi. Idempotentlik AYNAN shu yerda — webhook
/// hodisasining raqamiga tayanmaydi.
///
/// `true` — aynan shu chaqiruv pulni qo'shdi.
async fn credit_payment(env: &Env, order_id: &str, user: i64, amount: i64)
    -> Result<bool>
{
    let now = now_ms();
    let upd = turso_exec(env,
        "UPDATE payments_db SET status='paid'
          WHERE order_id=? AND status='pending' RETURNING order_id",
        vec![TursoArg::text(order_id)]).await?;
    if first_row(&upd).is_none() {
        return Ok(false);
    }
    turso_batch(env, &[
        ("UPDATE users_db SET balance=COALESCE(balance,0)+? WHERE id=?",
         vec![TursoArg::int(amount), TursoArg::int(user)]),
        ("INSERT INTO billing_log (id,user_id,kind,amount,days,note,created_at)
          VALUES (?,?,'topup',?,0,?,?)",
         vec![
            TursoArg::text(&format!("t{order_id}")), TursoArg::int(user),
            TursoArg::int(amount),
            TursoArg::text(&format!("Balans to'ldirildi (#{order_id})")),
            TursoArg::int(now),
         ]),
    ]).await?;
    Ok(true)
}

/// POST /api/billing/check — to'lov bo'ldimi?
///
/// Webhook qo'yilgan bo'lsa bu yo'l odatda "allaqachon to'langan"
/// deb qaytadi — pul webhook bilan tushib bo'lgan bo'ladi. Tugma
/// baribir qoldirilgan: webhook kechiksa yoki sayt uni yubora
/// olmasa, odam kutib qolmasligi kerak.
async fn billing_check(mut req: Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let b: Value = req.json().await.unwrap_or(json!({}));
    let order_id = b["order_id"].as_str().unwrap_or("").to_string();
    if order_id.is_empty() {
        return json_resp(&json!({"error": "order_id yo'q"}), 400);
    }

    // Havola AYNAN shu odamniki ekanini tekshiramiz.
    let row = turso_exec(env,
        "SELECT * FROM payments_db WHERE order_id=? AND user_id=?",
        vec![TursoArg::text(&order_id), TursoArg::int(me)]).await?;
    let Some(pay) = first_row(&row) else {
        return json_resp(&json!({"error": "to'lov topilmadi"}), 404);
    };
    let amount = pay["amount"].as_i64().unwrap_or(0);
    if pay["status"].as_str() == Some("paid") {
        return ok_nostore(json!({
            "ok": true, "status": "paid", "already": true,
            "balance": u["balance"].as_i64().unwrap_or(0),
        }));
    }

    let (code, resp) = tezcheck(env, &format!("/bills/{order_id}"), json!({})).await?;
    if !(200..300).contains(&code) {
        return json_resp(&json!({
            "error": format!("Tekshirib bo'lmadi: {}", tezcheck_why(&resp))
        }), 502);
    }
    let bill = &resp["data"]["bill"];
    if bill["paid"] != json!(true) {
        return ok_nostore(json!({
            "ok": true,
            "status": "pending",
            "balance": u["balance"].as_i64().unwrap_or(0),
        }));
    }

    // ── SUMMA MOS KELISHI SHART ─────────────────────────────
    //
    // Sayt qaytargan summa bizdagidan farq qilsa, balansni
    // BIZDAGI yozuvga qarab oshirish xato bo'lardi. Bunday holat
    // amalda bo'lmaydi (summani biz belgilaymiz), lekin pul bilan
    // ishlaganda "bo'lmaydi" degan gap yetarli emas.
    if bill["amount_minor"].as_i64().unwrap_or(0) != to_minor(amount) {
        return json_resp(&json!({
            "error": "To'lov summasi mos kelmadi — qo'llab-quvvatlashga murojaat qiling"
        }), 409);
    }

    let added = credit_payment(env, &order_id, me, amount).await?;
    ok_nostore(json!({
        "ok": true,
        "status": "paid",
        "already": !added,
        "balance": u["balance"].as_i64().unwrap_or(0) + if added { amount } else { 0 },
    }))
}

// ═══════════════════════════════════════════════════════════════
//  WEBHOOK — PUL O'ZI TUSHADI
// ═══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "ilovani ham tekshirishsiz avto pul
// tushadigan qilish kerak".
//
// Pul tushishi bilan tezcheck.uz SHU manzilga xabar yuboradi va
// balans o'sha zahoti oshadi — odam hech narsa bosmaydi. Ilova esa
// balansni o'zi yangilab turadi, ya'ni raqam ko'z oldida o'zgaradi.
//
// ── NEGA IMZO TEKSHIRILADI ────────────────────────────────────
//
// Bu manzil INTERNETDAN OCHIQ: unga istalgan odam so'rov yubora
// oladi. Imzosiz u "balansimni oshir" tugmasiga aylanardi.
//
// Imzo — HMAC-SHA256, kaliti webhook siri (`wbs_...`), matni esa
// `{timestamp}.{delivery_id}.{tana}`. Tana AYNAN kelgan holida
// olinadi: JSON ni o'qib qayta yozish probel va maydonlar
// tartibini o'zgartiradi va imzo boshqa hech qachon to'g'ri
// chiqmasdi.
//
// Uchta to'siq:
//   1. sir qo'yilmagan bo'lsa manzil UMUMAN ishlamaydi (503) —
//      "sir yo'q ekan, o'tkazib yuboraman" degan yo'l yo'q;
//   2. vaqt tamg'asi 5 daqiqadan eski bo'lsa rad etiladi (eski
//      xabarni ushlab olib qayta yuborish ishlamaydi);
//   3. imzo doimiy vaqtda solishtiriladi (`verify_slice`).
//
// Sayt sirni almashtirganda 24 soat davomida IKKALA imzoni ham
// yuboradi (vergul bilan), shu sabab har bir nomzod alohida
// tekshiriladi.

/// Webhook vaqt tamg'asi shuncha soniyadan eski bo'lsa — rad.
const WEBHOOK_SKEW_SECS: i64 = 300;

/// Baytlarni kichik harfli hex ga.
fn hex_of(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Webhook imzosi to'g'rimi (`X-Checkout-Signature`).
///
/// ── NEGA IKKITA KALIT SINALADI ──────────────────────────────
///
/// Hujjatda ikki xil yozilgan: formulada kalit sifatida
/// `SHA256_secret` ko'rsatilgan, ishlaydigan PHP namunasida esa
/// sirning O'ZI berilgan. Ikkalasi ham hisoblanadi va mos kelgani
/// qabul qilinadi — bu xavfsizlikni susaytirmaydi, chunki ikkala
/// holatda ham kalit faqat bizda va tezcheck.uz da bor.
fn webhook_sig_ok(secret: &str, ts: &str, delivery: &str, sig_header: &str, raw: &str) -> bool {
    if ts.is_empty() || delivery.is_empty() || sig_header.is_empty() {
        return false;
    }
    // Eski xabarni ushlab olib qayta yuborib bo'lmasin.
    if (now_ms() / 1000 - ts.parse::<i64>().unwrap_or(0)).abs() > WEBHOOK_SKEW_SECS {
        return false;
    }
    let msg = format!("{ts}.{delivery}.{raw}");
    let sha_key: [u8; 32] = <sha2::Sha256 as sha2::Digest>::digest(secret.as_bytes()).into();
    let mut expected: Vec<String> = Vec::with_capacity(2);
    for key in [secret.as_bytes(), &sha_key[..]] {
        let Ok(mut mac) = <hmac::Hmac<sha2::Sha256> as hmac::KeyInit>::new_from_slice(key) else {
            return false;
        };
        hmac::Mac::update(&mut mac, msg.as_bytes());
        expected.push(format!("v1={}", hex_of(&hmac::Mac::finalize(mac).into_bytes())));
    }
    // Sir almashtirilayotgan 24 soat ichida sayt eski va yangi
    // imzoni vergul bilan birga yuboradi.
    sig_header.split(',').any(|c| {
        let c = c.trim();
        expected.iter().any(|e| c.eq_ignore_ascii_case(e))
    })
}

/// POST /api/billing/webhook — tezcheck.uz dan kelgan hodisa.
///
/// ═══════════════════════════════════════════════════════════
///  XABARGA ISHONILMAYDI — TEZCHECK'DAN QAYTA SO'RALADI
/// ═══════════════════════════════════════════════════════════
///
/// TALAB (foydalanuvchi): "tezchek pul tushgani haqida javob
/// qaytarsa worker tekshirishi kerak, agar haqiqiy bo'lsa keyin
/// javob beradi".
///
/// Aynan shunday ishlaydi, va eng muhimi — bu yerda kelgan
/// xabarning HECH BIR RAQAMIGA ishonilmaydi. Xabar faqat
/// "borib tekshir" degan turtki, xolos:
///
///   1. xabardan FAQAT hisob raqami (`bill_id`) olinadi;
///   2. worker tezcheck.uz ga o'zi murojaat qilib so'raydi:
///      "shu hisob to'landimi va qancha?";
///   3. pul AYNAN tezcheck aytgan summa bo'yicha qo'shiladi —
///      xabarda yozilgani bo'yicha emas.
///
/// Shu sabab soxta xabar hech narsa qila olmaydi: u faqat
/// workerni bitta ortiqcha so'rovga majburlaydi. "Menga 1 000 000
/// so'm tushdi" deb yozilgan xabar tezcheck'da tasdiqlanmasa,
/// balans qimirlamaydi.
///
/// ── IMZO ENDI IXTIYORIY ─────────────────────────────────────
///
/// Ilgari sir (`TEZCHECK_WEBHOOK_SECRET`) qo'yilmagan bo'lsa
/// manzil umuman ishlamasdi (503). Endi kerak emas: ishonch
/// yuqoridagi qayta so'rashga tayanadi. Sir qo'yilgan bo'lsa —
/// arzon birinchi filtr sifatida ishlaydi va soxta xabarlar
/// tezcheck'ga so'rov yubormasdanoq to'xtaydi.
async fn billing_webhook(mut req: Request, env: &Env) -> Result<Response> {
    let secret = match env.secret("TEZCHECK_WEBHOOK_SECRET") {
        Ok(s) => s.to_string().trim().to_string(),
        Err(_) => String::new(),
    };

    // Sarlavhalar AVVAL o'qib olinadi: pastdagi `req.text()` so'rovni
    // O'ZGARUVCHAN qilib oladi va bu yerda hali `req.headers()` dan
    // qarz turgan bo'lsa kod yig'ilmasdi.
    let (ts, delivery, sig_header) = {
        let h = req.headers();
        let get = |n: &str| h.get(n).ok().flatten().unwrap_or_default();
        (
            get("X-Checkout-Timestamp"),
            get("X-Checkout-Delivery"),
            get("X-Checkout-Signature"),
        )
    };
    // Tana AYNAN kelgan holida — imzo shu baytlar ustidan qo'yilgan.
    // JSON ni o'qib qayta yozish probel va maydonlar tartibini
    // o'zgartiradi, ya'ni imzo boshqa hech qachon to'g'ri chiqmasdi.
    let raw = req.text().await.unwrap_or_default();

    if !secret.is_empty() && !webhook_sig_ok(&secret, &ts, &delivery, &sig_header, &raw) {
        return json_resp(&json!({"error": "imzo to'g'ri kelmadi"}), 401);
    }

    // ── XABARDAN FAQAT HISOB RAQAMI OLINADI ─────────────────
    let ev: Value = serde_json::from_str(&raw).unwrap_or(json!({}));
    let bill_id = ev["data"]["bill_id"].as_str().unwrap_or("").to_string();
    if bill_id.is_empty() {
        // Turi boshqa hodisa (processing, failed) yoki tanib
        // bo'lmaydigan xabar. 200 qaytaramiz, aks holda sayt uni
        // 8 marta qayta yuborib turardi.
        return ok_nostore(json!({"ok": true, "ignored": true}));
    }

    // Bizda bunday yozuv bormi (va kimniki).
    let row = turso_exec(env, "SELECT * FROM payments_db WHERE order_id=?",
        vec![TursoArg::text(&bill_id)]).await?;
    let Some(pay) = first_row(&row) else {
        return ok_nostore(json!({"ok": true, "unknown": true}));
    };
    let user = pay["user_id"].as_i64().unwrap_or(0);
    let amount = pay["amount"].as_i64().unwrap_or(0);
    if user <= 0 || amount <= 0 {
        return ok_nostore(json!({"ok": true, "ignored": true}));
    }

    // ── ASOSIY QULF: TEZCHECK'NING O'ZIDAN SO'RAYMIZ ────────
    let (code, resp) = tezcheck(env, &format!("/bills/{bill_id}"), json!({})).await?;
    if !(200..300).contains(&code) {
        // So'rab bo'lmadi — 500 qaytaramiz, sayt keyin qayta
        // yuboradi (uning o'z takroriy yuborish tartibi bor).
        return json_resp(&json!({"error": "tasdiqlab bo'lmadi"}), 500);
    }
    let bill = &resp["data"]["bill"];
    if bill["paid"] != json!(true) {
        // Tezcheck "to'lanmagan" deydi — xabarda nima yozilganidan
        // qat'i nazar, pul qo'shilmaydi.
        return ok_nostore(json!({"ok": true, "paid": false}));
    }
    // Summa ham TEZCHECK aytganicha tekshiriladi.
    if bill["amount_minor"].as_i64().unwrap_or(0) != to_minor(amount) {
        return ok_nostore(json!({"ok": true, "mismatch": true}));
    }

    let added = credit_payment(env, &bill_id, user, amount).await?;
    ok_nostore(json!({"ok": true, "credited": added}))
}

/// POST /api/billing/ad-reward — reklama oxirigacha ko'rilgach obuna muddatiga 1 soat qo'shiladi.
///
/// UZ: muddat BAZADA (`subs_db`) cho'ziladi, shuning uchun bitta qurilmada reklama ko'rilsa, shu hisobning boshqa qurilmasida ham ishlaydi.
/// Faqat obuna/vaqt TUGAGANDAN keyin (faol bo'lsa 409). Suiiste'mol: ketma-ket so'rovlar orasida kamida 25 soniya va sutkada eng ko'pi 24 marta
/// (24 soat). Reklamaning haqiqatan ko'rilganini AdMob server tomondan tasdiqlashi (SSV) keyinroq qo'shiladi.
/// EN: extends the subscription end time in the DB by one hour per rewarded ad (works across devices); rate-limited.
/// RU: prodlevaet srok podpiski v baze na 1 chas za reklamu (rabotaet na vsekh ustroystvakh); est limit chastoty.
async fn billing_ad_reward(req: Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let now = now_ms();
    let day_ago = now - 86_400_000;
    // Obuna (yoki oldingi reklama vaqti) tugaguncha yangi reklama vaqti berilmaydi.
    let cur = sub_until(env, me).await;
    if cur > now {
        return json_resp(&json!({
            "error": "Obuna yoki ko'rish vaqti tugaguncha reklama ko'rib bo'lmaydi.",
            "subscription_until": cur,
        }), 409);
    }
    let recent = turso_exec(env,
        "SELECT COUNT(*) AS n, COALESCE(MAX(created_at),0) AS last FROM billing_log
          WHERE user_id=? AND kind='ad' AND created_at>?",
        vec![TursoArg::int(me), TursoArg::int(day_ago)]).await?;
    let row = first_row(&recent).unwrap_or(json!({}));
    let n = row["n"].as_i64().unwrap_or(0);
    let last = row["last"].as_i64().unwrap_or(0);
    if n >= AD_REWARD_PER_DAY {
        return json_resp(&json!({"error": "Bugungi reklama limiti tugadi. Ertaga qayta urinib ko'ring."}), 429);
    }
    if now - last < AD_REWARD_MIN_GAP_MS {
        return json_resp(&json!({"error": "Juda tez. Reklamani oxirigacha ko'ring."}), 429);
    }
    let up = turso_exec(env,
        "INSERT INTO subs_db (user_id,expires_at) VALUES (?,?)
          ON CONFLICT(user_id) DO UPDATE SET expires_at=MAX(COALESCE(expires_at,0),?)+?
          RETURNING expires_at",
        vec![
            TursoArg::int(me), TursoArg::int(now + AD_REWARD_MS),
            TursoArg::int(now), TursoArg::int(AD_REWARD_MS),
        ]).await?;
    let until = first_row(&up).and_then(|r| r["expires_at"].as_i64()).unwrap_or(now + AD_REWARD_MS);
    let _ = turso_exec(env,
        "INSERT INTO billing_log (id,user_id,kind,amount,days,note,created_at) VALUES (?,?,'ad',0,0,?,?)",
        vec![
            TursoArg::text(&format!("a{me}-{now}")), TursoArg::int(me),
            TursoArg::text("Reklama: +1 soat"), TursoArg::int(now),
        ]).await;
    ok_nostore(json!({"ok": true, "subscription_until": until}))
}

const AD_REWARD_MS: i64 = 3_600_000;
const AD_REWARD_MIN_GAP_MS: i64 = 25_000;
const AD_REWARD_PER_DAY: i64 = 24;

/// POST /api/billing/subscribe — balansdan obuna sotib olish.
async fn billing_subscribe(mut req: Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let b: Value = req.json().await.unwrap_or(json!({}));
    let days = b["days"].as_i64().unwrap_or(0);
    let Some(price) = plan_price(days) else {
        return json_resp(&json!({"error": "Bunday tarif yo'q"}), 400);
    };
    let balance = u["balance"].as_i64().unwrap_or(0);
    if balance < price {
        return json_resp(&json!({
            "error": "Balansda mablag' yetarli emas",
            "need": price - balance,
        }), 402);
    }

    let now = now_ms();

    // ── OBUNASI BOR ODAM YANGISINI OLA OLMAYDI ────────────────
    //
    // Foydalanuvchi talabi: "Obuna sotib olgan odam obunasi
    // tugamaguncha obuna sotib ola olmaydi". Shuning uchun bu
    // yerda obuna faol bo'lsa — pul umuman yechilmaydi.
    let cur = sub_until(env, me).await;
    if cur > now {
        let left = ((cur - now) as f64 / 86_400_000.0).ceil() as i64;
        return json_resp(&json!({
            "error": format!(
                "Sizda faol obuna bor. Yangisini obuna tugagach olasiz \
                 (yana {left} kun qoldi)."),
            "subscription_until": cur,
        }), 409);
    }
    let until = now + days * 86_400_000;

    // ── PUL AVVAL YECHILADI, KEYIN OBUNA BERILADI ─────────────
    //
    // Tartib MUHIM. Ilgari ikkovi bitta quvurda edi: balansdan
    // yechish SHARTLI (`balance>=?`) bo'lgani uchun u ba'zan
    // qatorga TEGMASLIGI mumkin (ayni damda boshqa qurilmadan
    // ham sotib olingan bo'lsa), obuna esa BARIBIR uzayardi —
    // ya'ni odam pulsiz obuna olardi.
    //
    // Endi avval yechiladi va natija TEKSHIRILADI: qator
    // qaytmasa — mablag' yetmagan, obunaga umuman tegilmaydi.
    let paid = turso_exec(env,
        "UPDATE users_db SET balance=COALESCE(balance,0)-?
          WHERE id=? AND COALESCE(balance,0)>=? RETURNING balance",
        vec![TursoArg::int(price), TursoArg::int(me), TursoArg::int(price)],
    ).await?;
    let Some(row) = first_row(&paid) else {
        return json_resp(&json!({
            "error": "Balansda mablag' yetarli emas",
        }), 402);
    };
    let left = row["balance"].as_i64().unwrap_or(balance - price);

    turso_batch(env, &[
        ("INSERT INTO subs_db (user_id,expires_at) VALUES (?,?)
          ON CONFLICT(user_id) DO UPDATE SET expires_at=excluded.expires_at",
         vec![TursoArg::int(me), TursoArg::int(until)]),
        ("INSERT INTO billing_log (id,user_id,kind,amount,days,note,created_at)
          VALUES (?,?,'subscription',?,?,?,?)",
         vec![
            TursoArg::text(&format!("s{me}-{now}")), TursoArg::int(me),
            TursoArg::int(-price), TursoArg::int(days),
            // Yozuv nomi ham oylik ko'rinishda (30 kun = 1 oy).
            TursoArg::text(&plan_label(days)),
            TursoArg::int(now),
         ]),
    ]).await?;

    ok_nostore(json!({
        "ok": true,
        "balance": left,
        "subscription_until": until,
    }))
}


// ═══════════════════════════════════════════════════════════════
//  IZOHLAR
// ═══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "bo'limlar oynasidan keyin izohlar degan
// oyna qo'sh va xuddi YouTube'dek — izoh yozish, izohga javob
// qaytarish, izohga layk bosish; katta platformalardek to'g'ri va
// barqaror ishlasin".
//
// ── "BARQAROR" NIMA DEGANI ──────────────────────────────────
//
// Uchta narsa kafolatlanadi:
//
//   1. LAYK HECH QACHON IKKI MARTA SANALMAYDI. `comment_likes`
//      ning birlamchi kaliti (izoh + odam) buni bazaning O'ZIDA
//      imkonsiz qiladi — tarmoq uzilib so'rov ikki marta kelsa
//      ham hisob qimirlamaydi.
//
//   2. HISOBLAR SURILMAYDI. `likes` va `reply_count` faqat
//      qator HAQIQATAN qo'shilgan/o'chirilganda o'zgaradi
//      (`RETURNING` bilan tekshiriladi), "ehtimol bo'lgandir"
//      degan taxmin bilan emas.
//
//   3. O'CHIRILGAN IZOH JAVOBLARINI YETIM QOLDIRMAYDI. Qator
//      o'chirilmaydi, faqat `deleted=1` qilinadi va matni
//      bo'shatiladi — javoblar joyida turaveradi.
//
// ── SO'ROVLAR SONI ──────────────────────────────────────────
//
// Ro'yxat BITTA so'rovda keladi: izohlar, mualliflari va "men
// layk bosganmi" belgisi — hammasi bitta `JOIN` bilan. Ilgari
// bunday ekranlar har bir izoh uchun alohida so'rov qilardi.

/// Bitta izohning eng uzun uzunligi.
const COMMENT_MAX: usize = 1000;

/// Bir sahifada nechta izoh.
const COMMENT_PAGE: i64 = 30;

/// Izoh qatorini ilova kutgan ko'rinishga aylantiradi.
fn comment_public(origin: &str, r: &Value) -> Value {
    let deleted = r["deleted"].as_i64().unwrap_or(0) != 0;
    let uid = r["user_id"].as_i64().unwrap_or(0);
    let avatar = r["avatar_file"].as_str().unwrap_or("");
    let photo = if avatar.is_empty() {
        String::new() /* ARUMEDIATV: Telegram avatari worker orqali uzatilmaydi */
    } else {
        format!("{origin}/api/image/{avatar}")
    };
    json!({
        "id": r["id"].as_str().unwrap_or(""),
        "parent_id": r["parent_id"].as_str().unwrap_or(""),
        "user_id": uid,
        "first_name": r["first_name"].as_str().unwrap_or(""),
        "username": r["username"].as_str().unwrap_or(""),
        "photo_url": photo,
        // O'chirilgan izohning matni UMUMAN yuborilmaydi.
        "body": if deleted { "" } else { r["body"].as_str().unwrap_or("") },
        "media_file": if deleted { "" } else { r["media_file"].as_str().unwrap_or("") },
        "media_type": if deleted { "" } else { r["media_type"].as_str().unwrap_or("") },
        "likes": r["likes"].as_i64().unwrap_or(0),
        "reply_count": r["reply_count"].as_i64().unwrap_or(0),
        "liked": r["liked"].as_i64().unwrap_or(0) != 0,
        "deleted": deleted,
        "created_at": r["created_at"].as_i64().unwrap_or(0),
    })
}

/// Izohlarni o'qish uchun umumiy so'rov.
///
/// `parent` bo'sh bo'lsa — bosh izohlar, aks holda o'sha izohning
/// javoblari. `me` — "men layk bosganmi" belgisi uchun.
const COMMENT_SELECT: &str =
    "SELECT c.id, c.parent_id, c.user_id, c.body, c.media_file, c.media_type, c.likes,
            c.reply_count, c.deleted, c.created_at,
            u.first_name AS first_name, u.username AS username,
            u.avatar_file AS avatar_file,
            (SELECT COUNT(*) FROM comment_likes l
              WHERE l.comment_id = c.id AND l.user_id = ?) AS liked
       FROM comments_db c
       LEFT JOIN users_db u ON u.id = c.user_id
      WHERE c.anime_id = ? AND c.season_id = ? AND c.parent_id = ?
        -- O'chirilgan izoh bazada UMUMAN qolmaydi
        -- (comments_delete izohiga qarang). Bu shart faqat eski
        -- yozuvlar uchun: bir marta belgilangan-u o'chirilmagan
        -- qatorlar ham endi ko'rinmasin.
        AND c.deleted = 0
      ORDER BY ";

/// ── TARTIB: YANGILAR / LAYKLAR / JAVOBLAR ────────────────────
///
/// TALAB (foydalanuvchi): "o'ng yuqori qismida yangilar, layklar,
/// javoblar degan tugma bo'lsin — yangida barcha izohlar chiqadi
/// va yangilari tepada turadi; layklarda layklar soni bo'yicha,
/// javoblarda javob berishlar soni bo'yicha tepada turadi".
///
/// NEGA SERVERDA: ro'yxat sahifalab keladi (20 tadan). Tartib
/// ilovada berilsa, faqat YUKLANGAN sahifa tartiblanardi — ya'ni
/// eng ko'p layk olgan izoh uchinchi sahifada qolib ketishi
/// mumkin edi. Serverda esa butun ro'yxatdan eng yuqorisi
/// birinchi sahifaga tushadi.
///
/// Ikkinchi shart HAR DOIM `created_at DESC`: layki (yoki javobi)
/// teng izohlar orasida yangisi tepada tursin va tartib
/// sahifadan sahifaga o'zgarmasin.
fn comment_order(sort: &str) -> &'static str {
    match sort {
        "layk" => "c.likes DESC, c.created_at DESC",
        "javob" => "c.reply_count DESC, c.created_at DESC",
        // "yangi" va noma'lum qiymat — odatiy tartib.
        _ => "c.created_at DESC",
    }
}

/// Bitta sahifa uchun to'liq so'rov (tartib qo'yilgan holda).
fn comment_query(sort: &str) -> String {
    format!("{COMMENT_SELECT}{} LIMIT ? OFFSET ?", comment_order(sort))
}

/// GET /api/comments/:anime/:season[/:parent]
async fn comments_list(
    req: &Request, env: &Env, origin: &str,
    aid: i64, sid: i64, parent: &str,
) -> Result<Response> {
    // Izohlarni O'QISH uchun kirish SHART EMAS — ular ochiq.
    // Kirilgan bo'lsa "men layk bosganman" belgisi ham keladi.
    let me = session_user(env, &bearer(req)).await?
        .and_then(|u| u["id"].as_i64())
        .unwrap_or(0);
    let url = req.url()?;
    let page: i64 = url.query_pairs()
        .find(|(k, _)| k == "page")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0)
        .max(0);
    // Tartib FAQAT bosh izohlarga tegishli. Javoblar suhbat
    // tartibida qoladi — ular orasida "eng ko'p layk olgani
    // tepada" degani suhbatni buzib yuborardi.
    let sort = if parent.is_empty() {
        url.query_pairs()
            .find(|(k, _)| k == "sort")
            .map(|(_, v)| v.to_string())
            .unwrap_or_default()
    } else {
        String::new()
    };

    // ── O'ZGARMAGAN BO'LSA TURSO'GA BORILMAYDI ─────────────────
    //
    // (`MarkHub` belgilari, `COMMENT_TABLES`.) Ilova oxirgi ro'yxat bilan kelgan belgini
    // (`mk`) va tekshirish vaqtini (`at`) qaytaradi. Hech bir izoh/layk
    // o'zgarmagan va zaxira muddati o'tmagan bo'lsa — "o'sha-o'sha"
    // deyiladi, ilova diskdagi ro'yxatni ko'rsatadi.
    let qi = |k: &str| -> i64 {
        url.query_pairs()
            .find(|(n, _)| n == k)
            .and_then(|(_, v)| v.parse::<i64>().ok())
            .unwrap_or(-1)
    };
    let (mk_before, at_before) = (qi("mk"), qi("at"));
    let (mk, reliable) = marks_get(env, COMMENT_TABLES).await;
    let now = now_ms();
    // DO ishlasa (belgi hamma joyda bir xil) — zaxira muddati shart emas.
    if page == 0 && mk_before >= 0 && mk == mk_before && at_before > 0
        && at_before <= now
        && (reliable || now - at_before < COMMENTS_FALLBACK_MS)
    {
        saved("izohlar", 1);
        return ok_nostore(json!({"same": true, "mk": mk, "at": at_before}));
    }

    let res = turso_exec(env, &comment_query(&sort), vec![
        TursoArg::int(me), TursoArg::int(aid), TursoArg::int(sid),
        TursoArg::text(parent),
        TursoArg::int(COMMENT_PAGE), TursoArg::int(page * COMMENT_PAGE),
    ]).await?;

    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    let items: Vec<Value> = rows.iter()
        .map(|r| comment_public(origin, &row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))))
        .collect();

    ok_nostore(json!({
        "items": items,
        "page": page,
        // Ro'yxat to'liq kelgan bo'lsa — yana bor bo'lishi mumkin.
        "has_more": items.len() as i64 >= COMMENT_PAGE,
        "mk": mk,
        "at": now,
    }))
}

/// GET /api/comments/wait?mk=.. — izohlar oynasi ochiq turganda yangi
/// izoh/layk paydo bo'lishini kutadi (~20 s). TURSO'GA UMUMAN BORMAYDI:
/// faqat o'zgarish belgisi (`MarkHub` / kesh, `COMMENT_TABLES`) tekshiriladi.
async fn comments_wait(req: &Request, env: &Env) -> Result<Response> {
    let url = req.url()?;
    let mk_before: i64 = url.query_pairs()
        .find(|(k, _)| k == "mk")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(-1);
    let steps = (CHAT_WAIT_TICKS as u64 * CHAT_WAIT_STEP_MS) / CHAT_MARK_STEP_MS;
    // Boshida BIR marta DO (boshqa data markazdagi yozuv ham ko'rinadi),
    // keyin har 2 s da faqat kesh (bepul).
    let (first, _) = marks_get(env, COMMENT_TABLES).await;
    let mut mk = first;
    for i in 0..=steps {
        if i > 0 {
            Delay::from(core::time::Duration::from_millis(CHAT_MARK_STEP_MS)).await;
            mk = first.max(marks_local(COMMENT_TABLES).await);
        }
        if mk != mk_before {
            return ok_nostore(json!({"new": true, "mk": mk}));
        }
    }
    ok_nostore(json!({"new": false, "mk": mk}))
}

/// Jonli yangilanish uchun jadvallar to'plamlari. `content` — hamma uchun (faqat o'zgarish VAQTI qaytadi, ma'lumot emas); `users`/`reports` — faqat admin.
const LIVE_CONTENT: &[&str] = &["anime_db", "season_db", "epizod_db", "translator_db", "async_jobs"];
const LIVE_USERS: &[&str] = &["users_db"];
const LIVE_REPORTS: &[&str] = &["reports_db"];

/// GET /api/live/wait?k=content|users|reports&mk=<belgi> (users/reports — faqat admin) — ~20 s kutadi va tegishli jadvallar o'zgarganda `{new:true, mk}` qaytaradi.
/// TURSO/AMPLE BAZASIGA BORMAYDI: faqat `MarkHub` belgisi (`comments_wait` kabi). Ilova o'zgarishni sezgach ma'lumotni o'zi yangilaydi.
async fn live_wait(req: &Request, env: &Env) -> Result<Response> {
    let url = req.url()?;
    let q = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.to_string()).unwrap_or_default();
    let tables: &[&str] = match q("k").as_str() {
        k @ ("users" | "reports") => {
            let ok = match session_user(env, &bearer(req)).await? { Some(u) => is_admin(&u), None => false };
            if !ok { return json_resp(&json!({"error": "forbidden"}), 403); }
            if k == "users" { LIVE_USERS } else { LIVE_REPORTS }
        }
        _ => LIVE_CONTENT,
    };
    let mk_before: i64 = q("mk").parse().unwrap_or(-1);
    let steps = (CHAT_WAIT_TICKS as u64 * CHAT_WAIT_STEP_MS) / CHAT_MARK_STEP_MS;
    let (first, _) = marks_get(env, tables).await;
    // Birinchi so'rov (mk yo'q): faqat joriy belgini qaytaradi, kutmaydi — ilova shundan boshlab kuzatadi.
    if mk_before < 0 {
        return ok_nostore(json!({"new": false, "mk": first}));
    }
    // Ample markazida BITTA long-poll so'rov (~19 s): o'zgarish bo'lishi bilan qaytadi (eski ko'p murojaatli aylanish o'rniga). Javob bermasa — eski yo'l.
    if first != mk_before {
        return ok_nostore(json!({"new": true, "mk": first}));
    }
    let keys: Vec<String> = tables.iter().map(|t| mark_key(t)).collect();
    if let Some((max, changed)) = hub_wait(env, &keys, mk_before, CHAT_WAIT_TICKS as u64 * CHAT_WAIT_STEP_MS - 1000).await {
        return ok_nostore(json!({"new": changed, "mk": max.max(first)}));
    }
    let mut mk = first;
    for i in 0..=steps {
        if i > 0 {
            Delay::from(core::time::Duration::from_millis(CHAT_MARK_STEP_MS)).await;
            // Har 2-qadamda (~4 s) DO'ga qaraladi: boshqa data markazdagi yozuv ham ~4 s ichida ko'rinadi; oraliqda faqat kesh (bepul).
            mk = if i % 2 == 0 { marks_get(env, tables).await.0.max(first) } else { first.max(marks_local(tables).await) };
        }
        if mk != mk_before {
            return ok_nostore(json!({"new": true, "mk": mk}));
        }
    }
    ok_nostore(json!({"new": false, "mk": mk}))
}

/// Foydalanuvchi yasagan emoji/GIF/stiker yuborish pullik obuna talab qiladi
/// (admin — yo'q). `true` — ruxsat yo'q.
async fn needs_pack_sub(env: &Env, u: &Value, uses_pack: bool) -> bool {
    if !uses_pack || is_admin(u) {
        return false;
    }
    sub_until(env, u["id"].as_i64().unwrap_or(0)).await <= now_ms()
}

/// `tgs.<to'plam_nomi>.<hujjat_id>` — Telegram stikeriga havola (nom: harf/raqam/_, id: raqam).
fn valid_tg_sticker_ref(v: &str) -> bool {
    let Some(rest) = v.strip_prefix("tgs.") else { return false };
    let Some((short, id)) = rest.rsplit_once('.') else { return false };
    !short.is_empty() && short.len() <= 64 && short.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !id.is_empty() && id.len() <= 20 && id.chars().all(|c| c.is_ascii_digit())
}

/// `tgg.<id hex>.<hash hex>.<dc>.<fayl havolasi hex yoki x>` — Telegram GIF'iga havola (ko'ruvchi uni o'z hisobi bilan yuklaydi).
fn valid_tg_gif_ref(v: &str) -> bool {
    let Some(rest) = v.strip_prefix("tgg.") else { return false };
    let p: Vec<&str> = rest.split('.').collect();
    let hex = |s: &str, lo: usize, hi: usize| s.len() >= lo && s.len() <= hi && s.chars().all(|c| c.is_ascii_hexdigit());
    p.len() == 4
        && hex(p[0], 1, 16)
        && hex(p[1], 1, 16)
        && !p[2].is_empty() && p[2].len() <= 2 && p[2].chars().all(|c| c.is_ascii_digit())
        && (p[3] == "x" || hex(p[3], 2, 512))
}

const PACK_SUB_MSG: &str = "Foydalanuvchilar yasagan emoji, GIF va stikerlarni yuborish uchun obuna kerak";

/// POST /api/comments — yangi izoh yoki javob.
async fn comments_add(mut req: Request, env: &Env, origin: &str) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    if u["is_banned"].as_i64().unwrap_or(0) != 0 {
        return json_resp(&json!({"error": "Sizga izoh yozish taqiqlangan"}), 403);
    }

    let b: Value = req.json().await.unwrap_or(json!({}));
    let aid = b["anime_id"].as_i64().unwrap_or(0);
    let sid = b["season_id"].as_i64().unwrap_or(0);
    let body = b["body"].as_str().unwrap_or("").trim().to_string();

    // ── MATN, STIKER YOKI GIF ─────────────────────────────────
    // Izohga fayl biriktirilmaydi; faqat ilovaning O'Z to'plamlaridagi
    // stiker yoki GIF havolasi (`pk_<to'plam>_<element>`, `packs.rs`).
    let want_media = bare_name(b["media_file"].as_str().unwrap_or("")).trim().to_string();
    let want_type = b["media_type"].as_str().unwrap_or("");
    // Telegram stikeri (`tgs.<to'plam_nomi>.<hujjat_id>`): fayl hech qayerga yuklanmaydi — qabul qiluvchi uni
    // o'z Telegram hisobi orqali (ochiq to'plam nomi bo'yicha) oladi. To'plam ham, obuna ham kerak emas.
    let is_tgm = (want_type == "sticker" && valid_tg_sticker_ref(&want_media)) || (want_type == "gif" && valid_tg_gif_ref(&want_media));
    if needs_pack_sub(env, &u,
        (!want_media.is_empty() && !is_tgm && (want_type == "sticker" || want_type == "gif")) || body.contains("[pe:")).await
    {
        return json_resp(&json!({"error": PACK_SUB_MSG}), 402);
    }
    let (media_file, media_type): (String, &str) = if want_media.is_empty() {
        (String::new(), "")
    } else if (want_type == "sticker" || want_type == "gif")
        && (is_tgm || packs::valid_ref(env, &want_media, want_type).await)
    {
        (want_media, if want_type == "gif" { "gif" } else { "sticker" })
    } else {
        return json_resp(&json!({"error": "To'plam elementi topilmadi"}), 400);
    };

    if body.is_empty() && media_file.is_empty() {
        return json_resp(&json!({"error": "Izoh bo'sh"}), 400);
    }
    // Uzunlik BELGI bo'yicha cheklanadi (bayt emas): o'zbekcha
    // harflar ikki bayt egallaydi va bayt bilan cheklansa yozuv
    // o'rtasidan kesilib qolardi.
    let body: String = body.chars().take(COMMENT_MAX).collect();

    // ── JAVOB BOSH IZOHGA BIRIKTIRILADI ───────────────────────
    //
    // Javobga javob yozilsa, u o'sha BOSH izohning javobi bo'ladi
    // (YouTube ham shunday). Shu sabab kelgan `parent_id` ning
    // o'zi javob bo'lsa, uning bosh izohi olinadi.
    let want_parent = b["parent_id"].as_str().unwrap_or("").trim().to_string();
    let mut parent = String::new();
    if !want_parent.is_empty() {
        let p = turso_exec(env,
            "SELECT id, parent_id FROM comments_db
              WHERE id=? AND anime_id=? AND season_id=?",
            vec![TursoArg::text(&want_parent), TursoArg::int(aid), TursoArg::int(sid)],
        ).await?;
        let Some(row) = first_row(&p) else {
            return json_resp(&json!({"error": "Izoh topilmadi"}), 404);
        };
        let pp = row["parent_id"].as_str().unwrap_or("");
        parent = if pp.is_empty() {
            row["id"].as_str().unwrap_or("").to_string()
        } else {
            pp.to_string()
        };
    } else if !season_exists(env, aid, sid).await {
        return json_resp(&json!({"error": "Bo'lim topilmadi"}), 404);
    }

    let id = format!("c{}", random_hex(12));
    let now = now_ms();
    turso_exec(env,
        "INSERT INTO comments_db
            (id,anime_id,season_id,user_id,parent_id,body,media_file,media_type,
             likes,reply_count,deleted,created_at)
         VALUES (?,?,?,?,?,?,?,?,0,0,0,?)",
        vec![
            TursoArg::text(&id), TursoArg::int(aid), TursoArg::int(sid),
            TursoArg::int(me), TursoArg::text(&parent), TursoArg::text(&body),
            TursoArg::text(&media_file), TursoArg::text(media_type),
            TursoArg::int(now),
        ]).await?;

    // Javob bo'lsa — bosh izohning hisobi oshadi.
    if !parent.is_empty() {
        let _ = turso_exec(env,
            "UPDATE comments_db SET reply_count=reply_count+1 WHERE id=?",
            vec![TursoArg::text(&parent)]).await;
    }

    let avatar = u["avatar_file"].as_str().unwrap_or("");
    let photo = if avatar.is_empty() {
        String::new() /* ARUMEDIATV: Telegram avatari worker orqali uzatilmaydi */
    } else {
        format!("{origin}/api/image/{avatar}")
    };
    created(json!({
        "id": id,
        "parent_id": parent,
        "user_id": me,
        "first_name": u["first_name"].as_str().unwrap_or(""),
        "username": u["username"].as_str().unwrap_or(""),
        "photo_url": photo,
        "body": body,
        "media_file": media_file,
        "media_type": media_type,
        "likes": 0,
        "reply_count": 0,
        "liked": false,
        "deleted": false,
        "created_at": now,
    }))
}

/// Bunday bo'lim bormi (o'ylab topilgan izohlar tushmasin).
async fn season_exists(env: &Env, aid: i64, sid: i64) -> bool {
    turso_exec(env,
        "SELECT COUNT(*) FROM season_db WHERE anime_id=? AND season_id=?",
        vec![TursoArg::int(aid), TursoArg::int(sid)]).await
        .map(|r| scalar(&r) > 0)
        .unwrap_or(false)
}

/// POST /api/comments/like — laykni yoqadi/o'chiradi.
///
/// Javob HAR DOIM yakuniy holatni qaytaradi, ya'ni ilova o'zi
/// hisoblab o'tirmaydi va ikkovi hech qachon farq qilmaydi.
async fn comments_like(mut req: Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let b: Value = req.json().await.unwrap_or(json!({}));
    let id = b["id"].as_str().unwrap_or("").trim().to_string();
    if id.is_empty() {
        return json_resp(&json!({"error": "id yo'q"}), 400);
    }

    // ── QO'SHISH SHARTLI ──────────────────────────────────────
    //
    // Birlamchi kalit tufayli takroriy layk qatorga TEGMAYDI va
    // `RETURNING` hech narsa qaytarmaydi — ya'ni hisob ham
    // oshmaydi. So'rov ikki marta kelsa ham natija bir xil.
    let ins = turso_exec(env,
        "INSERT INTO comment_likes (comment_id,user_id)
         VALUES (?,?) ON CONFLICT(comment_id,user_id) DO NOTHING
         RETURNING comment_id",
        vec![TursoArg::text(&id), TursoArg::int(me)],
    ).await?;

    let liked = if first_row(&ins).is_some() {
        let _ = turso_exec(env,
            "UPDATE comments_db SET likes=likes+1 WHERE id=?",
            vec![TursoArg::text(&id)]).await;
        true
    } else {
        // Allaqachon bosilgan — bu ikkinchi bosish, ya'ni bekor
        // qilish. O'chirish ham SHARTLI: qator qaytmasa hisobga
        // tegilmaydi.
        let del = turso_exec(env,
            "DELETE FROM comment_likes WHERE comment_id=? AND user_id=?
             RETURNING comment_id",
            vec![TursoArg::text(&id), TursoArg::int(me)]).await?;
        if first_row(&del).is_some() {
            let _ = turso_exec(env,
                "UPDATE comments_db SET likes=MAX(likes-1,0) WHERE id=?",
                vec![TursoArg::text(&id)]).await;
        }
        false
    };

    let cur = turso_exec(env,
        "SELECT likes FROM comments_db WHERE id=?",
        vec![TursoArg::text(&id)]).await?;
    let likes = first_row(&cur).and_then(|r| r["likes"].as_i64()).unwrap_or(0);
    ok_nostore(json!({"ok": true, "liked": liked, "likes": likes}))
}

/// DELETE /api/comments/:id — FAQAT o'z izohini.
async fn comments_delete(req: &Request, env: &Env, ctx: &Context, id: &str) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);

    // ── IZOH BUTUNLAY O'CHIRILADI ────────────────────────────
    //
    // TOPILGAN XATO (foydalanuvchi: izoh o'chirilgan bo'lsa ham
    // profili va bitta javobi ko'rsatilib turibdi, men esa
    // butunlay o'chirib tashlansin degandim).
    //
    // Ilgari qator o'chirilmasdan BELGILANARDI (deleted=1) va
    // javoblari bo'lsa ro'yxatda muallifning ismi va rasmi bilan
    // turaverardi.
    //
    // Endi qator HAQIQATAN o'chiriladi. Bosh izoh o'chirilsa
    // uning JAVOBLARI ham o'chadi: ular o'chgan izohga tegishli
    // edi, yolg'iz qolsa suhbat ma'nosini yo'qotadi.
    //
    // Layklar ham o'chiriladi — aks holda comment_likes jadvalida
    // hech qachon o'qilmaydigan qatorlar yig'ilib borardi.
    //
    // ── ADMIN HAM O'CHIRA OLADI ──────────────────────────────
    //
    // Shikoyat tizimi shusiz ishlamaydi: admin qoidabuzar izohni
    // ko'radi-yu, unga hech narsa qila olmasdi. Boshqa hamma
    // odam uchun shart o'zgarmaydi — faqat O'Z izohi.
    //
    // Tartib MUHIM: avval EGALIK (yoki adminlik) tekshiriladi,
    // shu o'tgandan keyingina qolgani o'chiriladi.
    let res = if is_admin(&u) {
        turso_exec(env,
            "DELETE FROM comments_db WHERE id=? RETURNING id, parent_id",
            vec![TursoArg::text(id)]).await?
    } else {
        turso_exec(env,
            "DELETE FROM comments_db
              WHERE id=? AND user_id=?
              RETURNING id, parent_id",
            vec![TursoArg::text(id), TursoArg::int(me)]).await?
    };
    let Some(row) = first_row(&res) else {
        return json_resp(&json!({"error": "Izoh topilmadi"}), 404);
    };

    let parent = row["parent_id"].as_str().unwrap_or("").to_string();

    // TARTIB MUHIM: javoblarga tegishli qatorlar (layk, shikoyat)
    // javoblarning O'ZIDAN oldin o'chiriladi — ular javoblarni
    // `parent_id` bo'yicha qidiradi, javoblar ketgandan keyin esa
    // topadigan narsasi qolmasdi.
    let mut cleanup: Vec<(&'static str, Vec<TursoArg>)> = vec![
        // Javoblarning layklari.
        ("DELETE FROM comment_likes
           WHERE comment_id IN (SELECT id FROM comments_db WHERE parent_id=?)",
         vec![TursoArg::text(id)]),
        // Javoblarga kelgan shikoyatlar.
        ("DELETE FROM reports_db
           WHERE kind='comment'
             AND target_id IN (SELECT id FROM comments_db WHERE parent_id=?)",
         vec![TursoArg::text(id)]),
        // Javoblarning o'zi.
        ("DELETE FROM comments_db WHERE parent_id=?", vec![TursoArg::text(id)]),
        // O'chirilgan izohning layklari.
        ("DELETE FROM comment_likes WHERE comment_id=?", vec![TursoArg::text(id)]),
        // Unga kelgan shikoyatlar ham ma'nosini yo'qotdi: izoh
        // endi yo'q, adminning ko'radigan narsasi qolmadi.
        ("DELETE FROM reports_db WHERE kind='comment' AND target_id=?",
         vec![TursoArg::text(id)]),
    ];
    // ── JAVOB O'CHDI — BOSH IZOHNING HISOBI KAMAYADI ─────────
    if !parent.is_empty() {
        cleanup.push((
            "UPDATE comments_db SET reply_count=MAX(reply_count-1,0) WHERE id=?",
            vec![TursoArg::text(&parent)],
        ));
    }
    // Izohning o'zi o'chdi — javob DARHOL qaytadi, qolgan tozalash
    // (javoblar, layklar, shikoyatlar, hisob) FON'da ("o'chirish
    // judayam sekin").
    let env2 = env.clone();
    ctx.wait_until(async move {
        let _ = turso_batch(&env2, &cleanup).await;
    });

    ok_nostore(json!({"ok": true, "parent_id": parent}))
}


// ═══════════════════════════════════════════════════════════════
//  ADMIN BILAN YOZISHMA
// ═══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "profil sahifasiga admin bilan
// bog'lanadigan chat qo'sh; admin paneliga barcha chatlar bo'limi;
// Telegram chatidek ishlasin".
//
// ── KIM ADMIN ─────────────────────────────────────────────────
//
// Admin — TELEGRAM RAQAMI bo'yicha aniqlanadi. Bu raqam ilovada
// emas, SERVERDA turadi: ilovadagi tekshiruv shunchaki ekranni
// yashiradi, haqiqiy to'siq esa har bir so'rovda shu yerda
// qo'yiladi. Ya'ni o'zgartirilgan ilova bilan ham begona odam
// boshqalarning yozishmasini o'qiy olmaydi.
const ADMIN_TELEGRAM_ID: i64 = 6_805_215_964;
/// Kodlash (panel) botiga kirish huquqi: asosiy admin va qo'shimcha adminlar. Bot javobi so'ragan odamning o'z chatiga
/// boradi; fon xabarlari (kodlash tugadi, holat) hozircha asosiy adminga.
/// (Endi ro'yxat bazada — "👥 Adminlar" bo'limi, `admins.rs`.)
async fn is_encbot_admin(env: &Env, id: i64) -> bool {
    admins::is_admin(env, id).await
}

/// Email bo'yicha adminlar — Google orqali kirgan, Telegram'siz akkauntlar uchun
/// (masalan `ogabekraximov650@gmail.com`). Har doim kichik harflarda solishtiriladi.
const ADMIN_EMAILS: [&str; 1] = ["ogabekraximov650@gmail.com"];

fn is_admin(u: &Value) -> bool {
    if u["telegram_id"].as_i64().unwrap_or(0) == ADMIN_TELEGRAM_ID {
        return true;
    }
    let email = u["email"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    !email.is_empty() && ADMIN_EMAILS.contains(&email.as_str())
}

/// Bitta xabarning eng uzun uzunligi.
const CHAT_MAX: usize = 2000;

/// Bir suhbatda ko'rsatiladigan xabarlar soni.
const CHAT_LIMIT: i64 = 200;

/// Xabar qatorini ilova kutgan ko'rinishga aylantiradi.
fn chat_msg_public(origin: &str, r: &Value) -> Value {
    let file = r["media_file"].as_str().unwrap_or("");
    json!({
        "id": r["id"].as_str().unwrap_or(""),
        "from_admin": r["from_admin"].as_i64().unwrap_or(0) != 0,
        "body": r["body"].as_str().unwrap_or(""),
        // Fayl nomi bazada BARE holda turadi — to'liq manzil shu
        // yerda quriladi, ya'ni domen o'zgarsa eski xabarlar ham
        // ishlayveradi.
        "media_url": if file.is_empty() {
            String::new()
        } else {
            format!("{origin}/api/media/{file}")
        },
        "media_type": r["media_type"].as_str().unwrap_or(""),
        "media_ms": r["media_ms"].as_i64().unwrap_or(0),
        // Suhbatdosh o'qiganmi: ilovada bitta yoki ikkita belgi.
        "seen": r["seen"].as_i64().unwrap_or(0) != 0,
        "created_at": r["created_at"].as_i64().unwrap_or(0),
    })
}

/// Bitta odamning suhbatini o'qiydi va O'QILDI deb belgilaydi.
///
/// `as_admin` — kim o'qiyapti. Shunga qarab qaysi hisoblagich
/// nollanishi hal bo'ladi.
/// Suhbatni o'qiydi.
///
/// `since` berilgan bo'lsa FAQAT undan keyingi xabarlar qaytadi.
///
/// NEGA KERAK: yozishma ochiq turganda ilova tez-tez so'raydi.
/// Har safar 200 ta xabarni qaytadan tashish ham tarmoqni, ham
/// bazani behuda ishlatardi. `since` bilan javob odatda bo'sh
/// ro'yxat bo'ladi — bir necha o'nlab bayt.
async fn chat_read(
    env: &Env, origin: &str, user: i64, as_admin: bool, since: i64,
) -> Result<Response> {
    let res = if since > 0 {
        turso_exec(env,
            "SELECT id, from_admin, body, media_file, media_type, media_ms, seen, created_at
               FROM chat_messages
              WHERE user_id = ? AND created_at > ?
              ORDER BY created_at DESC LIMIT ?",
            vec![TursoArg::int(user), TursoArg::int(since),
                 TursoArg::int(CHAT_LIMIT)]).await?
    } else {
        turso_exec(env,
            "SELECT id, from_admin, body, media_file, media_type, media_ms, seen, created_at
               FROM chat_messages
              WHERE user_id = ? ORDER BY created_at DESC LIMIT ?",
            vec![TursoArg::int(user), TursoArg::int(CHAT_LIMIT)]).await?
    };
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    // Eskisidan yangisiga — suhbat tartibida.
    let items: Vec<Value> = rows.iter().rev()
        .map(|r| chat_msg_public(origin, &row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))))
        .collect();

    // O'qildi. Qator yo'q bo'lsa yangilanadigan narsa ham yo'q.
    // ── IKKITA BELGI (✓✓) ────────────────────────────────
    //
    // TALAB (foydalanuvchi): "yuborilgach Telegramdagidek bitta
    // ✓ tursin va admin o'qiganidan keyingina ✓✓ ikkita bo'lsin".
    //
    // Ya'ni "o'qildi" belgisi SUHBATDOSHNING xabarlariga
    // qo'yiladi: admin ochsa — foydalanuvchining xabarlariga,
    // foydalanuvchi ochsa — adminning xabarlariga.
    let other = if as_admin { 0 } else { 1 };
    let _ = turso_batch(env, &[
        (if as_admin {
            // `AND ... <> 0` SHART: o'qilmagan xabar bo'lmasa qator
            // UMUMAN tegilmaydi va versiya OSHMAYDI. Ushbu shartsiz
            // har ochilish versiyani oshirardi, ilova o'zgarish deb
            // bilib qayta yuklardi, bu yana "o'qildi" ni ishga
            // tushirardi — CHEKSIZ AYLANISH. Yon foydasi: bekorga
            // yozish ham ketmaydi.
            "UPDATE chat_threads SET unread_admin=0,
                    chat_ver=COALESCE(chat_ver,0)+1
               WHERE user_id=? AND COALESCE(unread_admin,0)<>0"
         } else {
            "UPDATE chat_threads SET unread_user=0,
                    chat_ver=COALESCE(chat_ver,0)+1
               WHERE user_id=? AND COALESCE(unread_user,0)<>0"
         },
         vec![TursoArg::int(user)]),
        ("UPDATE chat_messages SET seen=1
           WHERE user_id=? AND from_admin=? AND seen=0",
         vec![TursoArg::int(user), TursoArg::int(other)]),
    ]).await;

    // ── ESKI XABARLARNING BELGISI ─────────────────────────
    //
    // TOPILGAN MASALA: `since` bilan faqat YANGI xabarlar
    // qaytadi. Lekin "o'qildi" belgisi ESKI xabarlarga
    // qo'yiladi — ya'ni ✓ hech qachon ✓✓ ga aylanmasdi.
    //
    // Shu sabab javobga o'z xabarlaringizdan O'QILGANLARINING
    // ro'yxati ham qo'shiladi. U atigi raqamlar ro'yxati, ya'ni
    // arzon.
    // ── O'CHIRILGAN XABARLAR ──────────────────────────────
    //
    // TOPILGAN XATO (foydalanuvchi): "admin o'chirgan yozishmalar
    // foydalanuvchi chatidan o'chib ketmayabdi".
    //
    // SABABI: `since` bilan faqat YANGI xabarlar qaytardi. Xabar
    // o'chirilsa esa YANGI narsa paydo bo'lmaydi — ya'ni ilovaga
    // hech qanday xabar bormasdi va o'chirilgan xabar ekranda ham,
    // diskdagi nusxada ham qolib ketardi.
    //
    // YECHIM: javobga suhbatdagi BARCHA xabarlarning raqamlari
    // (`all_ids`) qo'shiladi. Ilova shu ro'yxatda YO'Q xabarlarni
    // o'zidan olib tashlaydi. Bu atigi raqamlar ro'yxati — xabar
    // matni va fayllari qaytadan tashilmaydi.
    //
    // O'qilgan xabarlar ro'yxati (`seen_ids`) ham SHU BITTA
    // so'rovdan chiqadi — ilgari alohida so'rov ketardi, endi
    // bittasi ikkalasiga yetadi.
    let mine = if as_admin { 1 } else { 0 };
    let ids_res = turso_exec(env,
        "SELECT id, from_admin, seen FROM chat_messages
          WHERE user_id=? ORDER BY created_at DESC LIMIT ?",
        vec![TursoArg::int(user), TursoArg::int(CHAT_LIMIT)]).await?;
    let id_cols = ids_res["cols"].as_array().cloned().unwrap_or_default();
    let id_rows = ids_res["rows"].as_array().cloned().unwrap_or_default();
    let mut seen_ids: Vec<String> = Vec::new();
    let mut all_ids: Vec<String> = Vec::new();
    for r in &id_rows {
        let o = row_to_obj(&id_cols, r.as_array().unwrap_or(&vec![]));
        let id = o["id"].as_str().unwrap_or("").to_string();
        if id.is_empty() {
            continue;
        }
        if o["from_admin"].as_i64().unwrap_or(0) == mine
            && o["seen"].as_i64().unwrap_or(0) == 1
        {
            seen_ids.push(id.clone());
        }
        all_ids.push(id);
    }

    ok_nostore(json!({
        "items": items,
        "since": since,
        "seen_ids": seen_ids,
        "all_ids": all_ids,
        "total": all_ids.len(),
    }))
}

/// GET /api/chat — o'z yozishmasi (foydalanuvchi tomoni).
async fn chat_mine(req: &Request, env: &Env, origin: &str) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    chat_read(env, origin, me, false, since_of(req)).await
}

/// So'rovdagi `?since=<ms>` — faqat shundan keyingi xabarlar.
fn since_of(req: &Request) -> i64 {
    req.url()
        .ok()
        .and_then(|u| {
            u.query_pairs()
                .find(|(k, _)| k == "since")
                .and_then(|(_, v)| v.parse::<i64>().ok())
        })
        .unwrap_or(0)
        .max(0)
}

/// GET /api/chat/unread — profil sahifasidagi NUQTA uchun.
///
/// Ataylab juda kichik javob: bu so'rov tez-tez qilinadi, shu
/// sabab u xabarlarning O'ZINI olib kelmaydi — faqat sonini.
async fn chat_unread(req: &Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let admin = is_admin(&u);

    // ── SUHBAT O'ZGARMAGAN BO'LSA TURSO'GA BORILMAYDI ──────────
    //
    // (`CHAT_MARK_URL` izohiga qarang.) Ilova oxirgi javobdagi
    // sonni (`u`), belgini (`mk`) va tekshirish vaqtini (`at`)
    // qaytarib yuboradi. Belgi o'sha-o'sha va zaxira muddati
    // o'tmagan bo'lsa — o'sha son qaytadi, bazaga so'rov yo'q.
    let url = req.url()?;
    let q = |k: &str| -> i64 {
        url.query_pairs()
            .find(|(n, _)| n == k)
            .and_then(|(_, v)| v.parse::<i64>().ok())
            .unwrap_or(-1)
    };
    let (u_before, mk_before, at_before) = (q("u"), q("mk"), q("at"));
    let (mk, reliable) = marks_get(env, CHAT_TABLES).await;
    let now = now_ms();
    if u_before >= 0 && mk == mk_before && at_before > 0 && at_before <= now
        && (reliable || now - at_before < UNREAD_FALLBACK_MS)
    {
        saved("nuqta", 1);
        return ok_nostore(json!({
            "unread": u_before, "admin": admin, "mk": mk, "at": at_before,
        }));
    }

    let res = if admin {
        // Admin uchun — hamma suhbatlardagi o'qilmaganlar yig'indisi.
        turso_exec(env,
            "SELECT COALESCE(SUM(unread_admin),0) FROM chat_threads",
            vec![]).await?
    } else {
        turso_exec(env,
            "SELECT COALESCE(unread_user,0) FROM chat_threads WHERE user_id=?",
            vec![TursoArg::int(me)]).await?
    };
    ok_nostore(json!({"unread": scalar(&res), "admin": admin, "mk": mk, "at": now}))
}

/// Yozishma xabarining raqami (RAQAM bilan: `vaqt_ms * 1000 + 3 xonali tasodifiy`, masalan `1794221272123456`). Ustun matn turida qoladi, lekin
/// qiymat faqat raqam; javob belgisi `[re:<raqam>]` ham shu bilan ishlaydi. Takror bo'lsa (juda kam) PRIMARY KEY rad etadi.
fn new_chat_id() -> String {
    let r = u64::from_str_radix(&random_hex(4), 16).unwrap_or(0) % 1000;
    format!("{}", (now_ms().max(0) as u64) * 1000 + r)
}

/// TIZIM nomidan foydalanuvchining yozishmasiga xabar qo'yadi.
///
/// Bloklash sababi shu yo'l bilan yetkaziladi: botdagi xabar bir
/// marta ko'rinib yo'qoladi, yozishmadagi yozuv esa QOLADI —
/// odam blok tugagach (yoki admin ochgach) nima bo'lganini o'qiy
/// oladi.
///
/// Xabar ADMINDAN kelgan deb belgilanadi va foydalanuvchining
/// o'qilmaganlar sanog'ini oshiradi, ya'ni oddiy xabardan hech
/// qanday farqi yo'q.
async fn chat_admin_note(env: &Env, user_id: i64, body: &str) -> Result<()> {
    let text: String = body.trim().chars().take(CHAT_MAX).collect();
    if text.is_empty() || user_id <= 0 {
        return Ok(());
    }
    let now = now_ms();
    turso_batch(env, &[
        ("INSERT INTO chat_messages
            (id,user_id,from_admin,body,media_file,media_type,media_ms,created_at)
          VALUES (?,?,1,?,'','',0,?)",
         vec![
            TursoArg::text(&new_chat_id()),
            TursoArg::int(user_id), TursoArg::text(&text), TursoArg::int(now),
         ]),
        ("INSERT INTO chat_threads
            (user_id,last_body,last_at,last_from_admin,unread_user,unread_admin,
             chat_ver)
          VALUES (?,?,?,1,1,0,1)
          ON CONFLICT(user_id) DO UPDATE SET
             last_body=excluded.last_body,
             last_at=excluded.last_at,
             last_from_admin=1,
             unread_user=unread_user+1,
             chat_ver=COALESCE(chat_threads.chat_ver,0)+1",
         vec![TursoArg::int(user_id), TursoArg::text(&text), TursoArg::int(now)]),
    ]).await?;
    Ok(())
}

/// POST /api/chat — xabar yuborish.
///
/// Foydalanuvchi yozsa — adminga; admin `user_id` bilan yozsa —
/// o'sha odamga.
async fn chat_send(mut req: Request, env: &Env, origin: &str) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    if u["is_banned"].as_i64().unwrap_or(0) != 0 {
        return json_resp(&json!({"error": "Sizga yozish taqiqlangan"}), 403);
    }

    let b: Value = req.json().await.unwrap_or(json!({}));
    let body = b["body"].as_str().unwrap_or("").trim().to_string();

    // ── RASM/VIDEO ────────────────────────────────────────────
    //
    // TALAB: "muammoning rasmi yoki videosini yuborsa bo'ladigan
    // qil". Fayl B2'ga ILOVADAN to'g'ridan yuklanadi (admin
    // panelidagi video yuklash bilan bir xil yo'l), bu yerga esa
    // faqat NOMI keladi.
    let media_file = bare_name(b["media_file"].as_str().unwrap_or("")).trim().to_string();
    // Faqat O'Z faylini biriktira oladi (admin — istalganini). Aks
    // holda boshqa odamning `chat_` faylini o'z suhbatiga "ilib",
    // `/api/tg/deliver` dagi suhbat tekshiruvidan o'tib olardi.
    let want_type = b["media_type"].as_str().unwrap_or("");
    // Stiker va GIF — ilovaning O'Z to'plamlaridan (`pk_<to'plam>_<element>`,
    // `packs.rs`): fayl yuklanmaydi, faqat mavjud to'plamga havola.
    let is_pack_media = want_type == "sticker" || want_type == "gif";
    // Telegram stikeri (`tgs.<to'plam_nomi>.<hujjat_id>`): fayl hech qayerga yuklanmaydi — qabul qiluvchi uni
    // o'z Telegram hisobi orqali (ochiq to'plam nomi bo'yicha) oladi. To'plam ham, obuna ham kerak emas.
    let is_tgm = (want_type == "sticker" && valid_tg_sticker_ref(&media_file)) || (want_type == "gif" && valid_tg_gif_ref(&media_file));
    if needs_pack_sub(env, &u, (is_pack_media && !is_tgm) || body.contains("[pe:")).await {
        return json_resp(&json!({"error": PACK_SUB_MSG}), 402);
    }
    if is_pack_media && !is_tgm {
        if !packs::valid_ref(env, &media_file, want_type).await {
            return json_resp(&json!({"error": "To'plam elementi topilmadi"}), 400);
        }
    } else if !media_file.is_empty() && !is_admin(&u) && !media_file.starts_with(&format!("chat_{me}_")) {
        return json_resp(&json!({"error": "Fayl sizniki emas"}), 403);
    }
    let media_type = match want_type {
        "sticker" => "sticker",
        "gif" => "gif",
        "image" => "image",
        "video" => "video",
        // TALAB (foydalanuvchi): "chatda ovozli xabar yuborish
        // tizimini ham qo'sh".
        "voice" => "voice",
        // Dumaloq video xabar (Telegram'dagidek).
        "round" => "round",
        // Istalgan fayl (hujjat) — matnda uning nomi.
        "file" => "file",
        _ => "",
    };
    // Ovozli xabarning uzunligi — ilova yozib olganda o'lchaydi.
    // 0 dan kichik yoki bemaza katta qiymat qabul qilinmaydi.
    let media_ms = b["media_ms"].as_i64().unwrap_or(0).clamp(0, 3_600_000);
    // Nomi bor-u turi yo'q (yoki aksincha) — yaroqsiz juftlik.
    let has_media = !media_file.is_empty() && !media_type.is_empty();
    if body.is_empty() && !has_media {
        return json_resp(&json!({"error": "Xabar bo'sh"}), 400);
    }
    // Uzunlik BELGI bo'yicha (bayt emas): o'zbekcha harflar ikki
    // bayt egallaydi va bayt bilan kesilsa yozuv o'rtasidan
    // uzilib qolardi.
    let body: String = body.chars().take(CHAT_MAX).collect();

    // Suhbat KIMNIKI: admin boshqa odamga yozsa — o'shaniki.
    // ── ADMIN O'ZIGA O'ZI HAM YOZA OLADI ─────────────────────
    //
    // TOPILGAN XATO (foydalanuvchi: "admin o'ziga o'zi xabar
    // yuborish ishlamayapti, test qilish qiyin bo'lyapti"):
    // `user_id` berilmasa so'rov XATO bilan qaytarilardi.
    //
    // Aslida javob oddiy: `user_id` berilmagan bo'lsa, gap
    // YOZAYOTGAN odamning o'z suhbati haqida ketyapti — admin
    // uchun ham xuddi shunday. Ya'ni admin profil sahifasidagi
    // "Admin bilan bog'lanish" ni ochsa, u O'Z suhbatini
    // ko'radi va o'ziga yozib, tizimni bemalol sinab ko'ra
    // oladi.
    let admin = is_admin(&u);
    let target = match b["user_id"].as_i64() {
        Some(t) if admin && t > 0 => t,
        _ => me,
    };
    // O'ziga o'zi yozganda xabar "admindan" deb belgilanmaydi:
    // aks holda suhbatda ikkala tomon ham o'ng tarafda turib,
    // sinov ma'nosini yo'qotardi.
    let from_admin = admin && target != me;

    let now = now_ms();
    let id = new_chat_id();

    // Xabar va suhbat qatori BITTA paketda: ikkovi ham yozilsin
    // yoki hech qaysisi yozilmasin.
    //
    // O'QILMAGANLAR: admin yozsa foydalanuvchiniki oshadi, aksincha
    // ham shunday. `ON CONFLICT` — suhbat birinchi marta
    // boshlanayotgan bo'lsa qator o'zi yaratiladi.
    let (inc_user, inc_admin) = if from_admin { (1, 0) } else { (0, 1) };
    // Ro'yxatda matnsiz rasm/video ham ko'rinib tursin.
    // Ovozli xabarning matni — faqat to'lqin shakli (`[wf:...]`,
    // ilova yozish paytida yig'adi, Telegram `waveform` kabi); ro'yxatda
    // u emas, "Ovozli xabar" ko'rinsin.
    let wave_only = media_type == "voice" && body.starts_with("[wf:") && body.ends_with(']');
    // Javob belgisi (`[re:<id>]`, ilova — `tg_reply.dart`) ro'yxatda
    // ko'rinmaydi.
    let shown: &str = if body.starts_with("[re:") {
        body.find(']').map(|i| &body[i + 1..]).unwrap_or(body.as_str())
    } else {
        body.as_str()
    };
    let label = if !shown.is_empty() && !wave_only {
        shown.to_string()
    } else if media_type == "video" {
        "Video".to_string()
    } else if media_type == "voice" {
        "Ovozli xabar".to_string()
    } else if media_type == "sticker" {
        "Stiker".to_string()
    } else if media_type == "gif" {
        "GIF".to_string()
    } else if media_type == "round" {
        "Video xabar".to_string()
    } else if media_type == "file" {
        "Fayl".to_string()
    } else {
        "Rasm".to_string()
    };
    turso_batch(env, &[
        ("INSERT INTO chat_messages
            (id,user_id,from_admin,body,media_file,media_type,media_ms,
             created_at)
          VALUES (?,?,?,?,?,?,?,?)",
         vec![
            TursoArg::text(&id), TursoArg::int(target),
            TursoArg::int(if from_admin { 1 } else { 0 }),
            TursoArg::text(&body),
            TursoArg::text(if has_media { &media_file } else { "" }),
            TursoArg::text(if has_media { media_type } else { "" }),
            TursoArg::int(if has_media { media_ms } else { 0 }),
            TursoArg::int(now),
         ]),
        ("INSERT INTO chat_threads
            (user_id,last_body,last_at,last_from_admin,unread_user,unread_admin,
             chat_ver)
          VALUES (?,?,?,?,?,?,1)
          ON CONFLICT(user_id) DO UPDATE SET
             last_body=excluded.last_body,
             last_at=excluded.last_at,
             last_from_admin=excluded.last_from_admin,
             unread_user=unread_user+excluded.unread_user,
             unread_admin=unread_admin+excluded.unread_admin,
             chat_ver=COALESCE(chat_threads.chat_ver,0)+1",
         vec![
            TursoArg::int(target), TursoArg::text(&label), TursoArg::int(now),
            TursoArg::int(if from_admin { 1 } else { 0 }),
            TursoArg::int(inc_user), TursoArg::int(inc_admin),
         ]),
    ]).await?;

    created(json!({
        "id": id,
        "from_admin": from_admin,
        "body": body,
        "media_url": if has_media {
            format!("{origin}/api/media/{media_file}")
        } else {
            String::new()
        },
        "media_type": if has_media { media_type } else { "" },
        "media_ms": if has_media { media_ms } else { 0 },
        "seen": false,
        "created_at": now,
    }))
}

// ═══════════════════════════════════════════════════════════════
//  UZOQ KUTISH (LONG POLLING) — XABAR DARHOL YETIB BORSIN
// ═══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "supportga yuborilgan xabar tez
// kelmayapti; Telegram kodini topib, uning xabar jo'natish
// tizimi qanday ishlashini aniqla va huddi Telegramdek tez
// ishlaydigan qilib ber".
//
// ── TELEGRAM QANDAY QILADI ─────────────────────────────────────
//
// Telegram mijozlari (MTProto) serverga DOIMIY ulanib turadi va
// server yangi xabarni O'ZI itaradi — mijoz so'ramaydi.
//
// Telegramning O'Z Bot API'si esa xuddi shu tezlikni oddiy HTTP
// ustida beradi: `getUpdates` so'rovi `timeout` bilan yuboriladi
// va SERVER javobni darhol bermaydi — yangi xabar paydo
// bo'lgunicha so'rovni OCHIQ ushlab turadi. Xabar kelishi bilan
// javob qaytadi; hech narsa bo'lmasa muddat tugagach bo'sh javob
// beradi va mijoz qaytadan so'raydi.
//
// Bu yerda aynan o'sha usul.
//
// ── NEGA WEBSOCKET EMAS ────────────────────────────────────────
//
// Cloudflare Worker'da haqiqiy "server itarishi" uchun Durable
// Objects kerak — alohida xizmat va butun tizimni qayta qurish.
// Uzoq kutish esa oddiy HTTP so'rovi: hozirgi tizimga hech narsa
// qo'shmaydi, natijasi foydalanuvchi uchun bir xil.
//
// ── ARZONLIGI ──────────────────────────────────────────────────
//
// Kutish paytida bazadan FAQAT BITTA SON so'raladi
// (`MAX(created_at)`), xabarlarning o'zi emas. Yangi narsa
// topilsagina ilova ro'yxatni so'raydi — uni ham `since` bilan,
// ya'ni faqat yangilarini.
//
// So'rovlar soni ham KAMAYADI: ilgari har 10 soniyada bitta
// so'rov ketardi (daqiqasiga 6 ta), endi har ~19 soniyada bitta
// (daqiqasiga 3 ta) — lekin xabar 10 soniya emas, ~1 soniyada
// yetib boradi.

/// Bir so'rovda eng ko'pi shuncha kutamiz.
///
/// Worker'da bitta so'rovdan chiqadigan ichki so'rovlar soni
/// chegaralangan, shu sabab tekshiruvlar soni ham chegarali:
/// 16 ta tekshiruv x 1.2 soniya = ~19 soniya.
// Turso o'qishlarini kamaytirish: ~19 s kutishda 16 emas, 4 marta
// tekshiriladi (har 5 s) — o'qishlar 4 barobar kam, yangi xabar eng
// ko'pi 5 s kechikadi.
const CHAT_WAIT_TICKS: u32 = 4;
const CHAT_WAIT_STEP_MS: u64 = 5000;
/// Kesh belgisi shunchalik tez-tez tekshiriladi (bepul).
const CHAT_MARK_STEP_MS: u64 = 2000;

/// GET /api/chat/wait?since=<ms>[&user_id=N][&all=1]
async fn chat_wait(req: &Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let admin = is_admin(&u);

    let url = req.url()?;
    let q = |k: &str| -> String {
        url.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.to_string())
            .unwrap_or_default()
    };
    let since: i64 = q("since").parse().unwrap_or(0);
    // Admin butun ro'yxatni kuzatishi mumkin (yangi suhbat ham
    // paydo bo'lishi mumkin), oddiy foydalanuvchi esa faqat
    // O'Z suhbatini. Bu tekshiruv SERVERDA — o'zgartirilgan ilova
    // bilan begona odam boshqalarning suhbatini kuzata olmaydi.
    let watch_all = admin && q("all") == "1";
    let target = match q("user_id").parse::<i64>() {
        Ok(t) if admin && t > 0 => t,
        _ => me,
    };

    // ── NIMA KUZATILADI ──────────────────────────────────
    //
    // Ikkita son: eng oxirgi xabar vaqti VA o'qilgan xabarlar
    // soni. Ikkinchisi kerak, chunki suhbatdosh eski xabarni
    // o'qiganda yangi xabar paydo bo'lmaydi — faqat belgi
    // o'zgaradi (✓ -> ✓✓), va usiz ilova buni sezmasdi.
    //
    // UCHINCHI son: suhbatdagi xabarlar SONI. U o'chirish uchun
    // kerak — admin xabarni o'chirsa eng oxirgi vaqt ORTMAYDI
    // (aksincha kamayadi), shu sabab usiz ilova o'chirishni
    // umuman sezmasdi va xabar ekranda qolib ketardi.
    let seen_before: i64 = q("seen").parse().unwrap_or(-1);
    let count_before: i64 = q("count").parse().unwrap_or(-1);
    let oldest_before: i64 = q("oldest").parse().unwrap_or(-1);

    // ══════════════════════════════════════════════════════════
    //  VERSIYA BO'YICHA KUTISH — 200 QATOR EMAS, 1 QATOR
    // ══════════════════════════════════════════════════════════
    //
    // TALAB (foydalanuvchi): "harajat qancha kam bo'lsa shunchalik
    // yaxshi".
    //
    // ── ILGARIGI NARX ─────────────────────────────────────────
    //
    // Har tekshiruvda suhbatning OXIRGI 200 XABARI o'qilardi
    // (`LIMIT ?` = CHAT_LIMIT), undan esa atigi 4 ta son
    // hisoblanardi. Bitta kutish so'rovi = 16 tekshiruv, ya'ni
    // ~3 200 qator. Chat ekrani ochiq bitta odam sekundiga ~168
    // qator o'qirdi — HECH NARSA bo'lmasa ham. Bu yuklama BEKOR
    // turgan foydalanuvchilar soniga to'g'ri proportsional o'sardi
    // va Turso kvotasining asosiy yeyuvchisi edi.
    //
    // ── ENDI ──────────────────────────────────────────────────
    //
    // `chat_threads.chat_ver` — suhbatda BIROR NARSA o'zgarganda
    // (xabar qo'shildi / o'qildi / o'chirildi) bittaga oshadigan
    // son. Tekshiruv uni ASOSIY KALIT bo'yicha bitta qatordan
    // o'qiydi: 200 qator -> 1 qator, ya'ni ~200 barobar arzon.
    //
    // ── BU ANIQROQ HAM ────────────────────────────────────────
    //
    // Eski usul o'zgarishni 4 ta sonning TAXMINI bilan sezardi va
    // chetki hollarda yanglishardi (masalan o'rtadagi xabar
    // o'chirilsa son o'zgarmasligi mumkin — shu sabab `oldest` ham
    // qo'shilgan edi). Versiya esa o'zgarishni O'TKAZIB YUBORMAYDI:
    // u o'zgarish TURINI emas, o'zgarish BO'LGANINI sanaydi.
    //
    // ── ESKI ILOVALAR UZILMAYDI ───────────────────────────────
    //
    // Eski APK `ver` yubormaydi — unga eski (200 qatorli) yo'l
    // o'sha holicha ishlaydi. Yangi APK `ver` yuboradi va arzon
    // yo'ldan o'tadi.
    let ver_before: i64 = q("ver").parse().unwrap_or(-1);
    if ver_before >= 0 {
        let (vsql, vargs): (&str, Vec<TursoArg>) = if watch_all {
            // Admin butun ro'yxatni kuzatadi. `COUNT(*)` qo'shilgani
            // MUHIM: yangi suhbat paydo bo'lganda yig'indi o'zgarmay
            // qolishi mumkin, qatorlar soni esa albatta o'zgaradi.
            ("SELECT COALESCE(SUM(chat_ver),0) + COUNT(*) FROM chat_threads",
             vec![])
        } else {
            // Bitta qator, asosiy kalit bo'yicha — eng arzon o'qish.
            ("SELECT COALESCE((SELECT chat_ver FROM chat_threads
                                WHERE user_id=?),0)",
             vec![TursoArg::int(target)])
        };
        // ── TURSO FAQAT BELGI O'ZGARGANDA ─────────────────────
        //
        // (`CHAT_MARK_URL` izohiga qarang.) Ilgari har 5 soniyada
        // Turso o'qilardi — chat ochiq turgan bitta odam daqiqasiga
        // 12 ta o'qish. Endi har 2 soniyada BEPUL kesh belgisi
        // tekshiriladi (xabar hatto tezroq keladi), Turso esa faqat
        // belgi o'zgarganda yoki `CHAT_FALLBACK_MS` da bir marta.
        //
        // Ilova oxirgi ko'rgan belgini (`mk`) va Turso oxirgi
        // tekshirilgan vaqtni (`at`) qaytarib yuboradi — hech narsa
        // o'zgarmagan bo'lsa yangi kutish Turso'ga umuman bormaydi.
        // Eski ilova (`mk` yo'q) har kutishda bir marta o'qiydi.
        let mk_before: i64 = q("mk").parse().unwrap_or(-1);
        let at_before: i64 = q("at").parse().unwrap_or(0);
        // Boshida BIR marta DO (hamma data markaz uchun to'g'ri belgi);
        // kutish ichida har 2 s da faqat kesh (bepul). DO ishlasa zaxira
        // 10 daqiqalik Turso tekshiruvi kerak emas.
        let (first, reliable) = marks_get(env, CHAT_TABLES).await;
        let mut mk = first;
        let mut at = at_before;
        let mut ver = ver_before;
        let stale = |at: i64| !reliable && now_ms() - at >= CHAT_FALLBACK_MS;
        let mut need = mk != mk_before || stale(at_before) || at_before > now_ms();
        let steps = (CHAT_WAIT_TICKS as u64 * CHAT_WAIT_STEP_MS) / CHAT_MARK_STEP_MS;
        // Tejash hisobi: eski usul shu vaqt ichida har 5 s da o'qirdi.
        let started = now_ms();
        let mut reads: i64 = 0;
        let note = |reads: i64| {
            let old = (now_ms() - started) / CHAT_WAIT_STEP_MS as i64 + 1;
            saved("chat", old.min(CHAT_WAIT_TICKS as i64) - reads);
        };
        for i in 0..=steps {
            if i > 0 {
                Delay::from(core::time::Duration::from_millis(CHAT_MARK_STEP_MS)).await;
                let m = first.max(marks_local(CHAT_TABLES).await);
                if m != mk || stale(at) {
                    need = true;
                }
                mk = m;
            }
            if need {
                need = false;
                reads += 1;
                let res = turso_exec(env, vsql, vargs.clone()).await?;
                at = now_ms();
                ver = scalar(&res);
                if ver != ver_before {
                    note(reads);
                    return ok_nostore(json!({"new": true, "ver": ver, "mk": mk, "at": at}));
                }
            }
        }
        note(reads);
        return ok_nostore(json!({"new": false, "ver": ver, "mk": mk, "at": at}));
    }

    let (sql, args): (&str, Vec<TursoArg>) = if watch_all {
        ("SELECT COALESCE(MAX(last_at),0), 0, COUNT(*), 0 FROM chat_threads", vec![])
    } else {
        // Ilova ekranda eng ko'pi CHAT_LIMIT ta xabar saqlaydi, shu
        // sabab bu yerda ham AYNAN o'sha oyna sanaladi. Aks holda
        // uzun yozishmada sonlar hech qachon teng chiqmasdi va
        // kutish so'rovi darhol qaytaverardi (bo'sh aylanish).
        ("SELECT COALESCE(MAX(created_at),0),
                 COUNT(CASE WHEN seen=1 THEN 1 END),
                 COUNT(*),
                 COALESCE(MIN(created_at),0)
            FROM (SELECT created_at, seen FROM chat_messages
                   WHERE user_id=? ORDER BY created_at DESC LIMIT ?)",
         vec![TursoArg::int(target), TursoArg::int(CHAT_LIMIT)])
    };

    let cell = |res: &Value, i: usize| -> i64 {
        let c = &res["rows"][0][i];
        match c["value"].as_str() {
            Some(v) => v.parse::<i64>().unwrap_or(0),
            None => c.as_i64().unwrap_or(0),
        }
    };

    for i in 0..CHAT_WAIT_TICKS {
        // Birinchi tekshiruv KUTMASDAN: xabar allaqachon kelgan
        // bo'lsa javob darhol qaytadi.
        if i > 0 {
            Delay::from(core::time::Duration::from_millis(CHAT_WAIT_STEP_MS)).await;
        }
        let res = turso_exec(env, sql, args.clone()).await?;
        let last = cell(&res, 0);
        let seen = cell(&res, 1);
        let count = cell(&res, 2);
        let oldest = cell(&res, 3);
        if last > since
            || (seen_before >= 0 && seen != seen_before)
            || (count_before >= 0 && count != count_before)
            // Oynadagi ENG ESKI xabar vaqti. Uzun yozishmada
            // o'rtadagi xabar o'chirilsa son o'zgarmaydi (o'rniga
            // bittasi pastdan ko'tariladi) — lekin bu vaqt
            // o'zgaradi.
            || (oldest_before >= 0 && oldest != oldest_before)
        {
            return ok_nostore(json!({
                "new": true, "last": last, "seen": seen,
                "count": count, "oldest": oldest,
            }));
        }
    }
    ok_nostore(json!({
        "new": false,
        "last": since,
        "seen": seen_before.max(0),
        "count": count_before.max(0),
        "oldest": oldest_before.max(0),
    }))
}

/// GET /api/chat/threads — ADMIN uchun barcha suhbatlar.
///
/// Yangi xabar YUQORIDA (`last_at DESC`) va har bir qatorda odamning
/// ismi va rasmi — foydalanuvchi talabi: "huddi Telegram chatidek".
async fn chat_threads(req: &Request, env: &Env, origin: &str) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    if !is_admin(&u) {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }

    let res = turso_exec(env,
        "SELECT t.user_id, t.last_body, t.last_at, t.last_from_admin,
                t.unread_admin,
                u.first_name AS first_name, u.username AS username,
                u.avatar_file AS avatar_file
           FROM chat_threads t
           LEFT JOIN users_db u ON u.id = t.user_id
          ORDER BY t.last_at DESC
          LIMIT 200",
        vec![]).await?;
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    let items: Vec<Value> = rows.iter().map(|r| {
        let o = row_to_obj(&cols, r.as_array().unwrap_or(&vec![]));
        let uid = o["user_id"].as_i64().unwrap_or(0);
        let avatar = o["avatar_file"].as_str().unwrap_or("");
        let photo = if avatar.is_empty() {
            String::new() /* ARUMEDIATV: Telegram avatari worker orqali uzatilmaydi */
        } else {
            format!("{origin}/api/image/{avatar}")
        };
        json!({
            "user_id": uid,
            "first_name": o["first_name"].as_str().unwrap_or(""),
            "username": o["username"].as_str().unwrap_or(""),
            "photo_url": photo,
            "last_body": o["last_body"].as_str().unwrap_or(""),
            "last_at": o["last_at"].as_i64().unwrap_or(0),
            "last_from_admin": o["last_from_admin"].as_i64().unwrap_or(0) != 0,
            "unread": o["unread_admin"].as_i64().unwrap_or(0),
        })
    }).collect();

    ok_nostore(json!({"items": items}))
}

/// GET /api/chat/thread/:user_id — ADMIN bitta odamning suhbatini
/// o'qiydi.
async fn chat_one(
    req: &Request, env: &Env, origin: &str, user: i64, since: i64,
) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    if !is_admin(&u) {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }
    chat_read(env, origin, user, true, since).await
}

// ── ADMIN O'CHIRA OLADI ───────────────────────────────────────
//
// TALAB (foydalanuvchi): "admin panelda kelgan xabarni va chatni
// butunlay o'chirib tashlashi mumkin bo'lsin".
//
// Bu yerda "belgilash" emas, HAQIQIY o'chirish: yozishma izohdan
// farqli o'laroq hech narsani ushlab turmaydi va admin uni
// butunlay yo'q qilishni so'ragan.

/// DELETE /api/chat/message/:id — bitta xabar.
async fn chat_del_message(req: &Request, env: &Env, ctx: &Context, id: &str) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    if !is_admin(&u) {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }
    // ── B2'DAGI FAYL HAM O'CHADI ─────────────────────────
    //
    // TOPILGAN XATO (foydalanuvchi savoli: "yuborilgan video,
    // rasm yoki ovozli xabarni o'chirganda B2'dan ham o'chadimi").
    //
    // O'CHMASDI: faqat bazadagi qator o'chirilardi. Fayl esa
    // B2'da qolib ketardi va uni endi HECH KIM o'chira olmasdi —
    // unga ishora qilgan yagona qator ham yo'q bo'lgan bo'lardi.
    // Ya'ni fayl abadiy yotib, ombor uchun pul yeb turardi.
    let row = turso_exec(env,
        "DELETE FROM chat_messages WHERE id=? RETURNING user_id, media_file",
        vec![TursoArg::text(id)]).await?;
    let Some(r) = first_row(&row) else {
        return json_resp(&json!({"error": "Xabar topilmadi"}), 404);
    };
    let owner = r["user_id"].as_i64().unwrap_or(0);
    let file = r["media_file"].as_str().unwrap_or("").to_string();
    // TOPILGAN XATO ("xabarni o'chirish judayam sekin"): javob B2 va
    // Telegram'dagi faylni o'chirish (har biri bir necha so'rov) va
    // suhbat qatorini qayta hisoblash tugaguncha kutardi. Endi xabar
    // bazadan o'chishi bilan javob qaytadi, qolgani FON'da.
    let env2 = env.clone();
    ctx.wait_until(async move {
        if !file.is_empty() {
            b2_delete(&env2, &file).await;
        }
        // Suhbat qatoridagi "oxirgi xabar" endi boshqa bo'lishi
        // mumkin — u qayta hisoblanadi. Hech narsa qolmasa suhbatning
        // o'zi ham olib tashlanadi.
        refresh_thread(&env2, owner).await;
    });
    ok_nostore(json!({"ok": true}))
}

/// POST /api/chat/messages/delete — BIR NECHTA xabarni birdaniga.
///
/// TALAB (foydalanuvchi): "xabarni bittalab emas, ustiga bosib
/// turadi — xabar tanlandi, keyin qolganlarini qo'lda tanlab
/// o'chirsa bo'ladigan qil; va hammasini bittada tanlab
/// o'chiradigan tugma qo'sh".
///
/// NEGA ALOHIDA YO'L: 200 ta xabar tanlansa, har biri uchun
/// alohida so'rov yuborish 200 ta so'rov degani — bu sekin va
/// yarmida uzilib qolsa yozishma yarim o'chgan holatda qolardi.
/// Bu yerda esa hammasi BITTA so'rovda va BITTA paketda
/// o'chiriladi.
///
/// FAQAT ADMIN — foydalanuvchi o'z xabarini ham o'chira olmaydi
/// (foydalanuvchi talabi).
async fn chat_del_many(mut req: Request, env: &Env, ctx: &Context) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    if !is_admin(&u) {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }
    let b: Value = req.json().await.unwrap_or(json!({}));
    let ids: Vec<String> = b["ids"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(CHAT_LIMIT as usize)
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        return json_resp(&json!({"error": "Hech narsa tanlanmadi"}), 400);
    }

    // `IN (?,?,...)` — o'rin egalari soni ro'yxat uzunligicha.
    let holes = vec!["?"; ids.len()].join(",");
    let args: Vec<TursoArg> = ids.iter().map(|i| TursoArg::text(i)).collect();

    // BITTA so'rov: o'chiradi va qaysi suhbat/fayllarga tegganini
    // qaytaradi (ilgari uchta alohida so'rov edi).
    let res = turso_exec(env,
        &format!("DELETE FROM chat_messages WHERE id IN ({holes})
                  RETURNING user_id, media_file"),
        args).await?;
    let mut owners: Vec<i64> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for r in res["rows"].as_array().cloned().unwrap_or_default() {
        let Some(r) = r.as_array() else { continue };
        let val = |i: usize| r.get(i).and_then(|c| c["value"].as_str()).unwrap_or("").to_string();
        if let Ok(o) = val(0).parse::<i64>() {
            if !owners.contains(&o) {
                owners.push(o);
            }
        }
        let f = val(1);
        if !f.is_empty() {
            files.push(f);
        }
    }

    // B2/Telegram fayllari va suhbat qatorlari — FON'da (javob
    // kutmaydi; `chat_del_message` izohiga qarang).
    let env2 = env.clone();
    ctx.wait_until(async move {
        for f in files {
            b2_delete(&env2, &f).await;
        }
        for o in owners {
            refresh_thread(&env2, o).await;
        }
    });
    ok_nostore(json!({"ok": true, "count": ids.len()}))
}

/// DELETE /api/chat/thread/:user_id — butun yozishma.
async fn chat_del_thread(req: &Request, env: &Env, user: i64) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    if !is_admin(&u) {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }
    // B2'dagi fayllar ham o'chiriladi (`chat_del_message`
    // izohiga qarang).
    let files_res = turso_exec(env,
        "SELECT media_file FROM chat_messages
          WHERE user_id=?",
        vec![TursoArg::int(user)]).await?;
    let files: Vec<String> = files_res["rows"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|r| r.as_array())
                .flat_map(|r| r.iter())
                .filter_map(|c| c["value"].as_str())
                .filter(|v| !v.is_empty())
                .map(|v| v.to_string())
                .collect()
        })
        .unwrap_or_default();

    turso_batch(env, &[
        ("DELETE FROM chat_messages WHERE user_id=?", vec![TursoArg::int(user)]),
        ("DELETE FROM chat_threads WHERE user_id=?", vec![TursoArg::int(user)]),
    ]).await?;

    for f in files {
        b2_delete(env, &f).await;
    }
    ok_nostore(json!({"ok": true}))
}

/// Suhbat qatorini xabarlarga qarab qayta hisoblaydi.
async fn refresh_thread(env: &Env, user: i64) {
    let last = turso_exec(env,
        "SELECT body, media_type, created_at, from_admin FROM chat_messages
          WHERE user_id=? ORDER BY created_at DESC LIMIT 1",
        vec![TursoArg::int(user)]).await;
    let row = last.ok().and_then(|r| first_row(&r));
    let Some(r) = row else {
        // Bitta ham xabar qolmadi — suhbat ro'yxatdan chiqadi.
        let _ = turso_exec(env, "DELETE FROM chat_threads WHERE user_id=?",
            vec![TursoArg::int(user)]).await;
        return;
    };
    let body = r["body"].as_str().unwrap_or("");
    let mtype = r["media_type"].as_str().unwrap_or("");
    // Matnsiz rasm/video uchun ro'yxatda yozuv ko'rinib tursin.
    let label = if !body.is_empty() {
        body.to_string()
    } else if mtype == "video" {
        "Video".to_string()
    } else if mtype == "image" {
        "Rasm".to_string()
    } else if mtype == "voice" {
        "Ovozli xabar".to_string()
    } else {
        String::new()
    };
    // O'QILMAGANLAR SONI ham qayta hisoblanadi.
    //
    // TOPILGAN XATO: o'qilmagan xabar o'chirilsa, profildagi
    // NUQTA yonib turaverardi — hisoblagich eski qiymatda
    // qolgani uchun. Endi u har safar haqiqiy xabarlarga qarab
    // sanaladi, ya'ni o'chirilgan xabar hisobdan ham chiqadi.
    let _ = turso_exec(env,
        "UPDATE chat_threads SET last_body=?, last_at=?, last_from_admin=?,
                unread_user = (SELECT COUNT(*) FROM chat_messages
                                WHERE user_id=? AND from_admin=1 AND seen=0),
                unread_admin = (SELECT COUNT(*) FROM chat_messages
                                 WHERE user_id=? AND from_admin=0 AND seen=0),
                chat_ver = COALESCE(chat_ver,0)+1
          WHERE user_id=?",
        vec![
            TursoArg::text(&label),
            TursoArg::int(r["created_at"].as_i64().unwrap_or(0)),
            TursoArg::int(r["from_admin"].as_i64().unwrap_or(0)),
            TursoArg::int(user),
            TursoArg::int(user),
            TursoArg::int(user),
        ]).await;
}

// ══════════════════════════════════════════════════════════════
//  SHIKOYATLAR
// ══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "izohning o'ng chetiga 3ta nuqta qo'y,
// bosganda shikoyat qilish chiqsin; pastdan shikoyat yozish
// oynasi ochilsin. Admin panelida shikoyatlar bo'limida shikoyat
// qayerdan kelgani, shikoyat qilingan izoh va shikoyat
// qiluvchining xabari tursin; tagida Tekshirish, Xabar yuborish
// va Tozalash tugmalari bo'lsin".
//
// ── QANDAY QURILGAN ─────────────────────────────────────────
//
// Shikoyat — O'ZGARMAS yozuv: kelgan paytdagi izoh matni va
// muallifi bilan birga saqlanadi. Shu sabab izoh keyin
// o'chirilsa ham admin nimadan shikoyat qilinganini ko'radi.
//
// Ikki qoida suiiste'molni to'xtatadi:
//   * BIR ODAM — BIR MARTA (bazadagi birlamchi indeks);
//   * soatiga eng ko'pi REPORT_HOURLY ta shikoyat.
// Ikkovi ham SERVERDA: o'zgartirilgan ilova ham aylanib o'ta
// olmaydi.

/// Shikoyat matnining eng ko'p uzunligi (BELGI, bayt emas).
const REPORT_MAX: usize = 2000;

/// Eng kam uzunlik. Foydalanuvchidan "batafsil ma'lumot"
/// so'ralyapti — bitta harf yoki nuqta shikoyatni tekshirishga
/// yaramaydi.
const REPORT_MIN: usize = 10;

/// Bir odam bir soatda nechta shikoyat yubora oladi.
const REPORT_HOURLY: i64 = 10;

/// Bir sahifada nechta shikoyat (admin ro'yxati).
const REPORT_PAGE: i64 = 30;

/// POST /api/reports — shikoyat yuborish.
///
/// Tanasi: `{"kind":"comment","target_id":"c...","reason":"..."}`.
async fn report_add(mut req: Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    if u["is_banned"].as_i64().unwrap_or(0) != 0 {
        return json_resp(&json!({"error": "Sizga yozish taqiqlangan"}), 403);
    }

    let b: Value = req.json().await.unwrap_or(json!({}));
    let target = b["target_id"].as_str().unwrap_or("").trim().to_string();
    if target.is_empty() {
        return json_resp(&json!({"error": "Nimaga shikoyat qilinayotgani noma'lum"}), 400);
    }
    let reason = b["reason"].as_str().unwrap_or("").trim().to_string();
    if reason.chars().count() < REPORT_MIN {
        return json_resp(&json!({
            "error": "Iltimos, shikoyat sababini batafsilroq yozing"
        }), 400);
    }
    // Uzunlik BELGI bo'yicha kesiladi (bayt emas): o'zbekcha
    // harflar ikki bayt egallaydi va bayt bilan kesilsa yozuv
    // o'rtasidan uzilib qolardi.
    let reason: String = reason.chars().take(REPORT_MAX).collect();

    // ── SOATLIK CHEGARA ──────────────────────────────────────
    let hour_ago = now_ms() - 3_600_000;
    let recent = turso_exec(env,
        "SELECT COUNT(*) FROM reports_db WHERE reporter_id=? AND created_at>?",
        vec![TursoArg::int(me), TursoArg::int(hour_ago)]).await?;
    if scalar(&recent) >= REPORT_HOURLY {
        return json_resp(&json!({
            "error": "Juda ko'p shikoyat yubordingiz. Birozdan keyin urinib ko'ring"
        }), 429);
    }

    // ── NIMAGA SHIKOYAT: NUSXASINI OLAMIZ ────────────────────
    //
    // Matn va muallif SHIKOYAT KELGAN PAYTDAGI holatda saqlanadi
    // — keyin o'chirilsa ham admin nimadan shikoyat qilinganini
    // ko'radi.
    let c = turso_exec(env,
        "SELECT id, user_id, body, anime_id, season_id
           FROM comments_db WHERE id=?",
        vec![TursoArg::text(&target)]).await?;
    let Some(row) = first_row(&c) else {
        return json_resp(&json!({"error": "Izoh topilmadi"}), 404);
    };
    let author = row["user_id"].as_i64().unwrap_or(0);
    if author == me {
        return json_resp(&json!({
            "error": "O'z izohingizga shikoyat qila olmaysiz"
        }), 400);
    }

    // ── BIR ODAM — BIR MARTA ─────────────────────────────────
    //
    // Bazada birlamchi indeks ham bor, lekin bu yerdagi tekshiruv
    // foydalanuvchiga TUSHUNARLI javob beradi (baza xatosi emas).
    let dup = turso_exec(env,
        "SELECT COUNT(*) FROM reports_db
          WHERE kind=? AND target_id=? AND reporter_id=?",
        vec![TursoArg::text("comment"), TursoArg::text(&target), TursoArg::int(me)]).await?;
    if scalar(&dup) > 0 {
        return json_resp(&json!({
            "error": "Siz bu izohga allaqachon shikoyat qilgansiz"
        }), 409);
    }

    turso_exec(env,
        "INSERT INTO reports_db
            (id,kind,target_id,target_body,target_user_id,
             anime_id,season_id,reporter_id,reason,created_at)
         VALUES (?,?,?,?,?,?,?,?,?,?)",
        vec![
            TursoArg::text(&format!("r{}", random_hex(12))),
            TursoArg::text("comment"),
            TursoArg::text(&target),
            TursoArg::text(row["body"].as_str().unwrap_or("")),
            TursoArg::int(author),
            TursoArg::int(row["anime_id"].as_i64().unwrap_or(0)),
            TursoArg::int(row["season_id"].as_i64().unwrap_or(0)),
            TursoArg::int(me),
            TursoArg::text(&reason),
            TursoArg::int(now_ms()),
        ]).await?;

    ok_nostore(json!({"ok": true}))
}

/// Shikoyat qatorini ilova kutgan ko'rinishga aylantiradi.
fn report_public(origin: &str, r: &Value) -> Value {
    let photo = |_uid: i64, file: &str| -> String {
        if file.is_empty() {
            String::new() /* ARUMEDIATV: Telegram avatari worker orqali uzatilmaydi */
        } else {
            format!("{origin}/api/image/{file}")
        }
    };
    let rep_id = r["reporter_id"].as_i64().unwrap_or(0);
    let tgt_id = r["target_user_id"].as_i64().unwrap_or(0);
    json!({
        "id": r["id"].as_str().unwrap_or(""),
        "kind": r["kind"].as_str().unwrap_or("comment"),
        "target_id": r["target_id"].as_str().unwrap_or(""),
        "target_body": r["target_body"].as_str().unwrap_or(""),
        "anime_id": r["anime_id"].as_i64().unwrap_or(0),
        "season_id": r["season_id"].as_i64().unwrap_or(0),
        "reason": r["reason"].as_str().unwrap_or(""),
        "created_at": r["created_at"].as_i64().unwrap_or(0),
        // Shikoyat qilingan izohning muallifi.
        "target_user": {
            "id": tgt_id,
            "first_name": r["t_first"].as_str().unwrap_or(""),
            "username": r["t_username"].as_str().unwrap_or(""),
            "photo_url": photo(tgt_id, r["t_avatar"].as_str().unwrap_or("")),
        },
        // Shikoyat qiluvchi — "Xabar yuborish" tugmasi shu odamga
        // yozadi.
        "reporter": {
            "id": rep_id,
            "first_name": r["r_first"].as_str().unwrap_or(""),
            "username": r["r_username"].as_str().unwrap_or(""),
            "photo_url": photo(rep_id, r["r_avatar"].as_str().unwrap_or("")),
        },
        // Izoh HALI HAM turibdimi. `false` bo'lsa admin ro'yxatda
        // "izoh o'chirilgan" deb ko'radi va bekorga qidirmaydi.
        "target_alive": r["alive"].as_i64().unwrap_or(0) != 0,
    })
}

/// GET /api/admin/reports?page=N — ADMIN uchun ro'yxat.
///
/// Yangi shikoyat tepada. Bitta so'rovda hammasi keladi: shikoyat,
/// shikoyat qiluvchi va izoh muallifi — ilgari bunday ekranlar har
/// bir qator uchun alohida so'rov qilardi.
async fn admin_reports(req: &Request, env: &Env, origin: &str) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    if !is_admin(&u) {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }
    let url = req.url()?;
    let page: i64 = url.query_pairs()
        .find(|(k, _)| k == "page")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0)
        .max(0);

    let res = turso_exec(env,
        "SELECT p.id, p.kind, p.target_id, p.target_body, p.target_user_id,
                p.anime_id, p.season_id, p.reporter_id, p.reason, p.created_at,
                t.first_name AS t_first, t.username AS t_username,
                t.avatar_file AS t_avatar,
                r.first_name AS r_first, r.username AS r_username,
                r.avatar_file AS r_avatar,
                (SELECT COUNT(*) FROM comments_db c WHERE c.id = p.target_id)
                  AS alive
           FROM reports_db p
           LEFT JOIN users_db t ON t.id = p.target_user_id
           LEFT JOIN users_db r ON r.id = p.reporter_id
          ORDER BY p.created_at DESC
          LIMIT ? OFFSET ?",
        vec![TursoArg::int(REPORT_PAGE), TursoArg::int(page * REPORT_PAGE)]).await?;

    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    let items: Vec<Value> = rows.iter()
        .map(|r| report_public(origin, &row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))))
        .collect();

    // Tugmadagi son uchun — umumiy hisob.
    let total = turso_exec(env, "SELECT COUNT(*) FROM reports_db", vec![]).await?;

    ok_nostore(json!({
        "items": items,
        "page": page,
        "total": scalar(&total),
        "has_more": items.len() as i64 >= REPORT_PAGE,
    }))
}

/// GET/POST /api/admin/app — ILOVA VERSIYASI VA IMZOSI.
///
/// TALAB (foydalanuvchi): "admin panelga versiya raqam yozadigan
/// bo'lim qo'sh, ya'ni versiya raqamini yozaman 0.0.9+9 yoki
/// 0.0.9 qilib yozaman. Worker esa shu va shundan katta
/// versiyalarda ishlaydi, agar versiya past bo'lsa ishlamaydi" va
/// "worker ilovaning haqiqiyligini tekshirishi kerak".
///
/// GET — hozirgi holat. POST — yangi qiymat.
///
/// ── IMZO ODDIY QO'YILADI ────────────────────────────────────
///
/// Admin panelni O'Z ilovasidan ochadi, ya'ni uning so'rovi
/// AYNAN o'sha ilovaning imzosi bilan keladi. Shu sabab
/// `{"trust_me": true}` yuborilsa — server so'rov sarlavhasidagi
/// hash'ni kutilganlar ro'yxatiga qo'shadi. Hech narsa
/// ko'chirib yozish shart emas.
async fn admin_app_config(mut req: Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    if !is_admin(&u) {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }

    // So'rov KIMDAN kelgani — POST'dan oldin o'qiladi
    // (`req.json()` tanani yeb qo'yadi).
    let my_sig = req.headers().get("X-App-Sig").ok().flatten().unwrap_or_default();

    if req.method() == Method::Post {
        let b: Value = req.json().await.unwrap_or(json!({}));

        // Versiya. Bo'sh satr — tekshiruvni o'chirish.
        if let Some(v) = b["min_version"].as_str() {
            let v = v.trim();
            if !v.is_empty() && version_rank(v) <= 0 {
                return json_resp(&json!({
                    "error": "Versiya noto'g'ri. Masalan: 0.0.9 yoki 0.0.9+9"
                }), 400);
            }
            config_put(env, "app_min_version", v).await;
            // Shu izolyatdagi nusxa ham darhol yangilansin.
            MIN_VERSION_CACHE.with(|c| *c.borrow_mut() = None);
        }

        // ── SHU ILOVAGA ISHONISH ─────────────────────────────
        //
        // Admin o'z ilovasidan bosadi va uning imzosi
        // ro'yxatga qo'shiladi. Eskilari JOYIDA QOLADI: aks
        // holda yangi imzoli APK tarqatilguncha hamma uzilib
        // qolardi.
        if b["trust_me"].as_bool() == Some(true) {
            if my_sig.is_empty() {
                return json_resp(&json!({
                    "error": "Ilova imzosi kelmadi. Eski APK bo'lishi mumkin."
                }), 400);
            }
            let cur = config_get(env, "app_sig").await.unwrap_or_default();
            let mut list: Vec<String> = cur
                .split(',')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect();
            if !list.iter().any(|x| x == &my_sig) {
                list.push(my_sig.clone());
            }
            config_put(env, "app_sig", &list.join(",")).await;
        }

        // Faqat SHU imzoni qoldirish (eskilarini bekor qilish).
        if b["only_me"].as_bool() == Some(true) {
            if my_sig.is_empty() {
                return json_resp(&json!({
                    "error": "Ilova imzosi kelmadi"
                }), 400);
            }
            config_put(env, "app_sig", &my_sig).await;
        }

        // Tekshiruvni butunlay o'chirish.
        if b["clear"].as_bool() == Some(true) {
            config_put(env, "app_sig", "").await;
        }
    }

    let min = config_get(env, "app_min_version").await.unwrap_or_default();
    let sigs = config_get(env, "app_sig").await.unwrap_or_default();
    let list: Vec<String> = sigs
        .split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect();

    ok_nostore(json!({
        "min_version": min,
        // Nechta imzo qabul qilinadi.
        "sig_count": list.len(),
        // Shu so'rov yuborgan ilova ro'yxatdami.
        "my_sig": my_sig,
        "my_sig_trusted": !my_sig.is_empty() && list.iter().any(|x| x == &my_sig),
        // ── HIMOYA HOLATI ENDI IMZO SIRIGA QARAB ─────────────
        //
        // TOPILGAN XATO: bu yerda `app_sig` ro'yxati bo'sh bo'lsa
        // "himoya o'chiq" deb ko'rsatilardi. Endi esa himoya
        // butunlay boshqa narsaga tayanadi — har so'rovdagi HMAC
        // imzosiga. Natijada admin oynasida "o'chiq" yozilib
        // turardi, aslida esa eshik QAT'IY yopiq edi.
        "gate_on": !env.secret("APP_SIGN_SECRET")
            .map(|s| s.to_string().trim().to_string())
            .unwrap_or_default()
            .is_empty()
            || !list.is_empty(),
    }))
}

/// GET /api/admin/badges?since_reports=..&since_users=.. — YANGILIKLAR.
///
/// TALAB (foydalanuvchi): "admin paneliga yangilik kelsa, ya'ni
/// shikoyat, support, yangi foydalanuvchi va boshqa narsalar
/// kelganda admin paneli tugmasida qizil nuqta yonib tursin va
/// o'sha yangi narsa ustida ham yonib tursin".
///
/// ── NEGA "SINCE" ILOVADAN KELADI ────────────────────────────
///
/// "Yangi" degani — ADMIN OXIRGI MARTA KO'RGANIDAN keyingisi.
/// Bu vaqtni bazada saqlash mumkin edi, lekin u holda har
/// bo'lim ochilganda yana bitta yozish so'rovi ketardi. Ilova
/// esa uni o'zida (diskda) saqlaydi va so'rovga qo'shib
/// yuboradi — bazaga hech narsa yozilmaydi.
///
/// Yozishmalar bundan farq qiladi: u yerda "o'qilmagan" tushunchasi
/// allaqachon bazada bor (`chat_threads.unread_admin`), shu sabab
/// vaqt kerak emas.
async fn admin_badges(req: &Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    if !is_admin(&u) {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }
    let url = req.url()?;
    let q = |k: &str| -> i64 {
        url.query_pairs()
            .find(|(n, _)| n == k)
            .and_then(|(_, v)| v.parse::<i64>().ok())
            .unwrap_or(0)
            .max(0)
    };
    let since_reports = q("since_reports");
    let since_users = q("since_users");

    // Uchtasi BITTA paketda: uchta alohida so'rov chekkadan
    // uch marta yo'l yurardi.
    let res = turso_many(env, &[
        ("SELECT COUNT(*) FROM reports_db WHERE created_at > ?",
         vec![TursoArg::int(since_reports)]),
        ("SELECT COALESCE(SUM(unread_admin),0) FROM chat_threads", vec![]),
        ("SELECT COUNT(*) FROM users_db WHERE created_at > ?",
         vec![TursoArg::int(since_users)]),
    ]).await?;

    let n = |i: usize| -> i64 { res.get(i).map(scalar).unwrap_or(0) };
    ok_nostore(json!({
        "reports": n(0),
        "chat": n(1),
        "users": n(2),
        // Ilova shu vaqtni "ko'rildi" deb saqlaydi — o'z soatiga
        // emas, SERVERNIKIGA qaraydi. Telefon soati noto'g'ri
        // bo'lsa ham hisob buzilmaydi.
        "now": now_ms(),
    }))
}

/// DELETE /api/admin/report/:id — "Tozalash" tugmasi.
///
/// Shikoyat bazadan BUTUNLAY o'chadi (foydalanuvchi talabi:
/// "tozalash orqali kelgan shikoyatni bazadan tozalaydi").
async fn admin_report_delete(req: &Request, env: &Env, id: &str) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    if !is_admin(&u) {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }
    turso_exec(env, "DELETE FROM reports_db WHERE id=?",
        vec![TursoArg::text(id)]).await?;
    ok_nostore(json!({"ok": true}))
}

/// POST /api/me/privacy — maxfiylik sozlamalari.
///
/// TALAB (foydalanuvchi): "sozlamalardan avvalgi yashirish
/// tugmasini olib tashla va o'rniga har bitta statistika uchun
/// alohida yashirish tugmalarini qo'yib chiq ... qaysi statistika
/// yashirilgani bazada ham saqlanishi kerak".
///
/// Tanasi: `{"hidden_stats": ["episodes", "comments"]}`.
///
/// Ro'yxat TO'LIQ keladi va eskisining O'RNINI BOSADI: "qaysi
/// biri yoqildi/o'chirildi" deb yuborish ikki qurilmada bir vaqtda
/// o'zgartirilganda chalkashardi.
async fn me_privacy(mut req: Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let b: Value = req.json().await.unwrap_or(json!({}));
    // Maydon kelmagan bo'lsa HECH NARSA o'zgartirilmaydi: yarim
    // to'ldirilgan so'rov sozlamani nolga tushirib yubormasin.
    let Some(list) = b["hidden_stats"].as_array() else {
        return json_resp(&json!({"error": "hidden_stats kelmadi"}), 400);
    };
    let keep = clean_hidden_stats(list);
    let value = keep.join(",");
    turso_exec(env, "UPDATE users_db SET hidden_stats=? WHERE id=?",
        vec![TursoArg::text(&value), TursoArg::int(me)]).await?;
    forget_session_memo(&bearer(&req));
    ok_nostore(json!({"ok": true, "hidden_stats": keep}))
}

/// Faqat TANISH nomlar saqlanadi (`STAT_KEYS`) va har biri bir
/// marta — aks holda ustunga cheksiz axlat yozish mumkin edi.
fn clean_hidden_stats(list: &[Value]) -> Vec<&'static str> {
    let mut keep: Vec<&'static str> = Vec::new();
    for v in list {
        if let Some(k) = v.as_str() {
            if let Some(known) = STAT_KEYS.iter().find(|s| **s == k) {
                if !keep.contains(known) { keep.push(known); }
            }
        }
    }
    keep
}

/// GET /api/user/:id — OMMAVIY profil.
///
/// TALAB (foydalanuvchi): "biron bir foydalanuvchi boshqa
/// foydalanuvchini profiliga kirganda: chap tarafda rasm, obunasi
/// bor bo'lsa premium belgisi, o'ng tarafda ism, username va
/// nusxalasa bo'ladigan ID raqam. Pastida yashirilmagan
/// statistikalar ko'rinib tursin va boshqa foydalanuvchi ko'ringan
/// statistikani bemalol account egasidek ochib ko'rishi mumkin
/// bo'lsin — bu majburiy".
///
/// Ya'ni endi statistika ODATDA OCHIQ. Egasi sozlamalardan qaysi
/// birini yashirgan bo'lsa (`hidden_stats`), AYNAN o'sha javobga
/// umuman qo'shilmaydi — ilovani o'zgartirish bilan ham ko'rib
/// bo'lmaydi.
///
/// Telegram raqami, balans va obuna esa HECH QACHON yuborilmaydi
/// (admin ko'rinishidan tashqari).
async fn public_profile(
    req: &Request, env: &Env, origin: &str, id: i64,
) -> Result<Response> {
    // ── ADMIN KO'PROQ KO'RADI ─────────────────────────────────
    //
    // Bu faqat qo'llab-quvvatlash ishi uchun (kim yozayotganini,
    // obunasi bor-yo'qligini bilish).
    let viewer = session_user(env, &bearer(req)).await?;
    let as_admin = viewer.as_ref().map(is_admin).unwrap_or(false);
    let me = viewer.as_ref().and_then(|v| v["id"].as_i64()).unwrap_or(0);

    let res = turso_exec(env,
        "SELECT id, username, first_name, last_name, avatar_file,
                telegram_id, balance, traffic_bytes, hidden_stats,
                created_at, last_login_at
           FROM users_db WHERE id=?",
        vec![TursoArg::int(id)]).await?;
    let Some(u) = first_row(&res) else {
        return json_resp(&json!({"error": "Foydalanuvchi topilmadi"}), 404);
    };
    let avatar = u["avatar_file"].as_str().unwrap_or("");
    let photo = if avatar.is_empty() {
        String::new() /* ARUMEDIATV: Telegram avatari worker orqali uzatilmaydi */
    } else {
        format!("{origin}/api/image/{avatar}")
    };

    // Raqamlar — shaxsiy statistikadagi bilan BIR XIL hisob
    // (`me_stats_route`), ya'ni odam o'z profilida ko'rgan son
    // boshqalarda ham aynan shunday chiqadi.
    let st = turso_many(env, &[
        ("SELECT COUNT(DISTINCT anime_id) AS a, COUNT(*) AS e,
                 COALESCE(SUM(watched_ms),0) AS w,
                 COUNT(DISTINCT anime_id || '/' || season_id) AS s
            FROM watch_history_db WHERE user_id=?", vec![TursoArg::int(id)]),
        ("SELECT COUNT(*) FROM favorites_db WHERE user_id=?", vec![TursoArg::int(id)]),
        ("SELECT COUNT(*) FROM ratings_db WHERE user_id=?", vec![TursoArg::int(id)]),
        ("SELECT COUNT(*) FROM comments_db WHERE user_id=? AND deleted=0",
         vec![TursoArg::int(id)]),
    ]).await?;
    let r = first_row(&st[0]).unwrap_or(json!({}));

    // Obuna — faqat "bormi yoki yo'q". Muddat sanasi boshqa
    // odamga kerak emas.
    let premium = sub_until(env, id).await > now_ms();

    // Egasi va admin hammasini ko'radi.
    let hidden = hidden_stats_of(&u);
    let full = me == id || as_admin;
    let visible = |key: &str| full || !hidden.iter().any(|h| h == key);

    let mut out = json!({
        // ID endi HAR DOIM ko'rinadi: foydalanuvchi talabi
        // ("nusxalasa bo'ladigan id raqam bo'lsin").
        "id": id,
        "username": u["username"].as_str().unwrap_or(""),
        "first_name": u["first_name"].as_str().unwrap_or(""),
        "last_name": u["last_name"].as_str().unwrap_or(""),
        "photo_url": photo,
        "premium": premium,
        "admin_view": as_admin,
        // Ilova qaysi katakni umuman chizmasligini bilsin.
        "hidden": hidden,
    });
    if let Some(m) = out.as_object_mut() {
        if visible("anime") { m.insert("animes".into(), json!(r["a"].as_i64().unwrap_or(0))); }
        if visible("episodes") { m.insert("episodes".into(), json!(r["e"].as_i64().unwrap_or(0))); }
        if visible("seasons") { m.insert("seasons".into(), json!(r["s"].as_i64().unwrap_or(0))); }
        if visible("watch") { m.insert("watch_ms".into(), json!(r["w"].as_i64().unwrap_or(0))); }
        if visible("favorites") { m.insert("favorites".into(), json!(scalar(&st[1]))); }
        if visible("rated") { m.insert("rated".into(), json!(scalar(&st[2]))); }
        if visible("comments") { m.insert("comments".into(), json!(scalar(&st[3]))); }
    }

    if as_admin {
        let until = sub_until(env, id).await;
        if let Some(m) = out.as_object_mut() {
            m.insert("telegram_id".into(),
                json!(u["telegram_id"].as_i64().unwrap_or(0)));
            m.insert("balance".into(),
                json!(u["balance"].as_i64().unwrap_or(0)));
            m.insert("traffic".into(),
                json!(u["traffic_bytes"].as_i64().unwrap_or(0)));
            m.insert("created_at".into(),
                json!(u["created_at"].as_i64().unwrap_or(0)));
            m.insert("last_login_at".into(),
                json!(u["last_login_at"].as_i64().unwrap_or(0)));
            m.insert("subscription_until".into(), json!(until));
        }
    }
    ok_nostore(out)
}

// ═══════════════════════════════════════════════════════════════
//  STATISTIKA OYNALARI — RO'YXATNING O'ZI
// ═══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "qismlar, sevimlilar, bo'limlar,
// baholangan, kommentariya statistikalari ustiga bossa o'sha
// statistikaga tegishli oyna ochilishi va barchasini ko'ra olishi
// kerak ... boshqa foydalanuvchi ko'ringan statistikani bemalol
// account egasidek ochib ko'rishi mumkin bo'lsin".
//
// Shu sabab BITTA yo'l hammasiga xizmat qiladi:
//
//   GET /api/user/:id/stats/:kind?page=0
//
// `kind`:
//   episodes  — ko'rilgan HAR BIR qism (tomosha tarixidagidek,
//               tarixdan tozalangani ham: u bazada `deleted_at`
//               bilan turadi va foydalanuvchi talabiga ko'ra shu
//               oynada KO'RINADI);
//   seasons   — ko'rilgan bo'limlar (bosh sahifadagidek kartochka);
//   favorites — sevimlilar;
//   rated     — baholanganlar (kartochkada berilgan baho ham);
//   comments  — yozilgan izohlar (bo'lim posteri bilan).
//
// Yashirilgan statistika 403 bilan qaytadi va ro'yxat javobga
// UMUMAN qo'shilmaydi.

/// Bitta sahifada nechta yozuv.
const STATS_PAGE: i64 = 40;

async fn user_stats_list(
    req: &Request, env: &Env, origin: &str, id: i64, kind: &str,
) -> Result<Response> {
    let viewer = session_user(env, &bearer(req)).await?;
    let as_admin = viewer.as_ref().map(is_admin).unwrap_or(false);
    let me = viewer.as_ref().and_then(|v| v["id"].as_i64()).unwrap_or(0);

    let res = turso_exec(env, "SELECT hidden_stats FROM users_db WHERE id=?",
        vec![TursoArg::int(id)]).await?;
    let Some(u) = first_row(&res) else {
        return json_resp(&json!({"error": "Foydalanuvchi topilmadi"}), 404);
    };
    if me != id && !as_admin && hidden_stats_of(&u).iter().any(|h| h == kind) {
        return json_resp(&json!({"error": "Bu statistika yashirilgan"}), 403);
    }

    let url = req.url()?;
    let page: i64 = url.query_pairs()
        .find(|(k, _)| k == "page")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0)
        .max(0);
    let off = page * STATS_PAGE;

    // Har bir ro'yxat ILOVAGA TAYYOR holda keladi: bo'lim qatori
    // (poster, nom, yil) allaqachon ichida. Aks holda ilova har
    // bir qator uchun alohida so'rov yuborardi.
    let (sql, args, keys): (&str, Vec<TursoArg>, &[&str]) = match kind {
        // Maydonlar `/api/history` BILAN BIR XIL: tomosha tarixi
        // kartochkasi shu ro'yxatni ham hech o'zgarishsiz chiza
        // oladi (foydalanuvchi talabi: "huddi tomosha tarixidagi
        // bilan bir xil ko'rinishda").
        //
        // FARQ BITTA: `deleted_at = 0` sharti YO'Q — tarixdan
        // tozalangan qismlar ham chiqadi (ular bazada shunchaki
        // belgilangan, o'chirilmagan).
        "episodes" => (
            "SELECT h.anime_id, h.season_id, h.epizod_id,
                    e.epizod_number AS epizod_number,
                    h.video_url, h.last_quality, h.thumb_file, h.thumb_ms, h.thumb_src,
                    h.position_ms, h.duration_ms, h.watched_ms, h.view_count,
                    h.updated_at, h.deleted_at,
                    a.name AS anime_name, a.photo_url AS anime_photo,
                    s.bolim_id AS bolim_id, s.nomi AS season_name,
                    s.photo_url AS season_photo
               FROM watch_history_db h
               LEFT JOIN anime_db a ON a.id = h.anime_id
               LEFT JOIN season_db s
                      ON s.anime_id = h.anime_id AND s.season_id = h.season_id
               LEFT JOIN epizod_db e
                      ON e.anime_id = h.anime_id AND e.season_id = h.season_id
                     AND e.epizod_id = h.epizod_id
              WHERE h.user_id = ? AND e.epizod_id IS NOT NULL
              ORDER BY h.updated_at DESC
              LIMIT ? OFFSET ?",
            vec![TursoArg::int(id), TursoArg::int(STATS_PAGE), TursoArg::int(off)],
            &["anime_photo", "season_photo", "video_url"],
        ),
        "seasons" => (
            "SELECT s.*, MAX(h.updated_at) AS seen_at
               FROM watch_history_db h
               JOIN season_db s
                 ON s.anime_id = h.anime_id AND s.season_id = h.season_id
              WHERE h.user_id = ?
              GROUP BY s.anime_id, s.season_id
              ORDER BY seen_at DESC
              LIMIT ? OFFSET ?",
            vec![TursoArg::int(id), TursoArg::int(STATS_PAGE), TursoArg::int(off)],
            SEASON_URL_KEYS,
        ),
        "favorites" => (
            "SELECT s.*, f.created_at AS fav_at
               FROM favorites_db f
               JOIN season_db s
                 ON s.anime_id = f.anime_id AND s.season_id = f.season_id
              WHERE f.user_id = ?
              ORDER BY f.created_at DESC
              LIMIT ? OFFSET ?",
            vec![TursoArg::int(id), TursoArg::int(STATS_PAGE), TursoArg::int(off)],
            SEASON_URL_KEYS,
        ),
        "rated" => (
            "SELECT s.*, r.stars AS my_stars, r.updated_at AS rated_at
               FROM ratings_db r
               JOIN season_db s
                 ON s.anime_id = r.anime_id AND s.season_id = r.season_id
              WHERE r.user_id = ?
              ORDER BY r.updated_at DESC
              LIMIT ? OFFSET ?",
            vec![TursoArg::int(id), TursoArg::int(STATS_PAGE), TursoArg::int(off)],
            SEASON_URL_KEYS,
        ),
        "comments" => (
            "SELECT c.id, c.parent_id, c.anime_id, c.season_id, c.body,
                    c.media_type, c.media_file,
                    c.likes, c.reply_count, c.created_at,
                    s.nomi AS season_name, s.photo_url AS photo_url,
                    a.name AS anime_name
               FROM comments_db c
               LEFT JOIN season_db s
                      ON s.anime_id = c.anime_id AND s.season_id = c.season_id
               LEFT JOIN anime_db a ON a.id = c.anime_id
              WHERE c.user_id = ? AND c.deleted = 0
              ORDER BY c.created_at DESC
              LIMIT ? OFFSET ?",
            vec![TursoArg::int(id), TursoArg::int(STATS_PAGE), TursoArg::int(off)],
            &["photo_url"],
        ),
        _ => return json_resp(&json!({"error": "Noma'lum statistika"}), 400),
    };

    let res = turso_exec(env, sql, args).await?;
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    let items: Vec<Value> = rows.iter()
        .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
        .collect();
    let n = items.len() as i64;
    ok_nostore(json!({
        "items": resolve_list(origin, items, keys),
        "page": page,
        "has_more": n >= STATS_PAGE,
    }))
}

// ═══════════════════════════════════════════════════════════════
//  FOYDALANUVCHILARNI BOSHQARISH (ADMIN)
// ═══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "admin paneliga foydalanuvchilarni
// boshqaradigan bo'lim qo'sh: oxirgi ro'yxatdan o'tgan va oxirgi
// onlayn bo'lgan vaqti bo'yicha ikkita ro'yxat, yuqorida ID yoki
// username bilan izlash, balansni qo'lda to'ldirish, bloklash va
// yana kerakli narsalar".
//
// ── HAR BIR AMAL SERVERDA TEKSHIRILADI ──────────────────────
//
// Ilovadagi "admin paneli" tugmasi shunchaki ekranni ko'rsatadi.
// Haqiqiy to'siq esa SHU YERDA: har bir so'rovda `is_admin`
// qayta tekshiriladi. Ya'ni o'zgartirilgan ilova bilan begona
// odam birovning balansini o'zgartira olmaydi.

/// Bir sahifada nechta foydalanuvchi.
const ADMIN_PAGE: i64 = 40;

/// Faqat admin o'tadigan tekshiruv.
///
/// Muvaffaqiyatli bo'lsa `None`, aks holda tayyor rad javobi.
async fn admin_only(req: &Request, env: &Env) -> Result<Option<Response>> {
    let Some(u) = session_user(env, &bearer(req)).await? else {
        return Ok(Some(json_resp(&json!({"error": "unauthorized"}), 401)?));
    };
    if !is_admin(&u) {
        return Ok(Some(json_resp(&json!({"error": "forbidden"}), 403)?));
    }
    Ok(None)
}

/// GET /api/admin/users?sort=new|online&q=...&page=N
async fn admin_users(req: &Request, env: &Env, origin: &str) -> Result<Response> {
    if let Some(deny) = admin_only(req, env).await? {
        return Ok(deny);
    }
    let url = req.url()?;
    let q = |k: &str| -> String {
        url.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.to_string())
            .unwrap_or_default()
    };

    // ── IKKI RO'YXAT ──────────────────────────────────────────
    //
    // `new`    — oxirgi ro'yxatdan o'tganlar (`created_at`);
    // `online` — oxirgi onlayn bo'lganlar (`last_login_at`).
    //
    // Ustun nomi FOYDALANUVCHIDAN kelmaydi — bu yerda ikkita
    // aniq qiymatdan biriga aylantiriladi. Aks holda so'rovga
    // begona matn qo'shib yuborish mumkin bo'lardi.
    let order = if q("sort") == "new" { "created_at" } else { "last_login_at" };

    let search = q("q").trim().to_string();
    let page: i64 = q("page").parse().unwrap_or(0).max(0);

    // ── IZLASH: ID YOKI USERNAME ──────────────────────────────
    //
    // Raqam yozilsa — ID bo'yicha aniq moslik; matn yozilsa —
    // username ichidan qidiriladi. Ikkovi ham bitta maydondan
    // ishlaydi, foydalanuvchi qaysi turini yozganini o'ylab
    // o'tirmaydi.
    let by_id: i64 = search.parse().unwrap_or(0);
    let like = format!("%{}%", search.to_lowercase());

    let (sql, args): (String, Vec<TursoArg>) = if search.is_empty() {
        (
            format!(
                "SELECT u.id AS id, u.username AS username,
                        u.first_name AS first_name, u.last_name AS last_name,
                        u.avatar_file AS avatar_file,
                        u.telegram_id AS telegram_id, u.balance AS balance,
                        u.is_banned AS is_banned, u.ban_until AS ban_until,
                        u.ban_reason AS ban_reason,
                        u.created_at AS created_at,
                        u.last_login_at AS last_login_at,
                        COALESCE(s.expires_at,0) AS sub_until
                   FROM users_db u
                   LEFT JOIN subs_db s ON s.user_id = u.id
                  ORDER BY u.{order} DESC LIMIT ? OFFSET ?"
            ),
            vec![TursoArg::int(ADMIN_PAGE), TursoArg::int(page * ADMIN_PAGE)],
        )
    } else {
        (
            format!(
                "SELECT u.id AS id, u.username AS username,
                        u.first_name AS first_name, u.last_name AS last_name,
                        u.avatar_file AS avatar_file,
                        u.telegram_id AS telegram_id, u.balance AS balance,
                        u.is_banned AS is_banned, u.ban_until AS ban_until,
                        u.ban_reason AS ban_reason,
                        u.created_at AS created_at,
                        u.last_login_at AS last_login_at,
                        COALESCE(s.expires_at,0) AS sub_until
                   FROM users_db u
                   LEFT JOIN subs_db s ON s.user_id = u.id
                  WHERE u.id = ? OR LOWER(COALESCE(u.username,'')) LIKE ?
                     OR LOWER(COALESCE(u.first_name,'')) LIKE ?
                  ORDER BY u.{order} DESC LIMIT ? OFFSET ?"
            ),
            vec![
                TursoArg::int(by_id), TursoArg::text(&like), TursoArg::text(&like),
                TursoArg::int(ADMIN_PAGE), TursoArg::int(page * ADMIN_PAGE),
            ],
        )
    };

    let res = turso_exec(env, &sql, args).await?;
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    let items: Vec<Value> = rows.iter().map(|r| {
        let o = row_to_obj(&cols, r.as_array().unwrap_or(&vec![]));
        let uid = o["id"].as_i64().unwrap_or(0);
        let avatar = o["avatar_file"].as_str().unwrap_or("");
        let photo = if avatar.is_empty() {
            String::new() /* ARUMEDIATV: Telegram avatari worker orqali uzatilmaydi */
        } else {
            format!("{origin}/api/image/{avatar}")
        };
        json!({
            "id": uid,
            "username": o["username"].as_str().unwrap_or(""),
            "first_name": o["first_name"].as_str().unwrap_or(""),
            "last_name": o["last_name"].as_str().unwrap_or(""),
            "photo_url": photo,
            "telegram_id": o["telegram_id"].as_i64().unwrap_or(0),
            "balance": o["balance"].as_i64().unwrap_or(0),
            "banned": o["is_banned"].as_i64().unwrap_or(0) != 0,
            // 0 — muddatsiz (yoki bloklanmagan).
            "ban_until": o["ban_until"].as_i64().unwrap_or(0),
            "ban_reason": o["ban_reason"].as_str().unwrap_or(""),
            "created_at": o["created_at"].as_i64().unwrap_or(0),
            "last_login_at": o["last_login_at"].as_i64().unwrap_or(0),
            // Obuna qachon tugaydi (0 — obuna yo'q). Admin
            // oynasida "hozir necha kun qolgan" shu yerdan.
            "sub_until": o["sub_until"].as_i64().unwrap_or(0),
        })
    }).collect();

    // Umumiy son — ro'yxat tepasida ko'rsatish uchun (izlashsiz).
    let total = if search.is_empty() {
        turso_exec(env, "SELECT COUNT(*) FROM users_db", vec![]).await
            .map(|r| scalar(&r)).unwrap_or(0)
    } else {
        items.len() as i64
    };

    ok_nostore(json!({
        "items": items,
        "page": page,
        "total": total,
        "has_more": items.len() as i64 >= ADMIN_PAGE,
    }))
}

/// POST /api/admin/user/:id — bitta foydalanuvchi ustida amal.
///
/// Tanadagi `action`:
///   * `balance`  — balansga `amount` qo'shadi (manfiy ham bo'ladi);
///   * `set_balance` — balansni AYNAN `amount` ga tenglaydi;
///   * `ban` / `unban` — bloklash va ochish;
///   * `sub`      — obunaga `days` kun qo'shadi (manfiy bo'lsa ayiradi);
///   * `sub_clear` — obunani butunlay bekor qiladi.
///
/// Har bir amal `billing_log` ga yoziladi: keyin "bu pul qayerdan
/// keldi" degan savol tug'ilmasin.
async fn admin_user_action(
    mut req: Request, env: &Env, id: i64,
) -> Result<Response> {
    if let Some(deny) = admin_only(&req, env).await? {
        return Ok(deny);
    }
    let b: Value = req.json().await.unwrap_or(json!({}));
    let action = b["action"].as_str().unwrap_or("");
    let now = now_ms();

    match action {
        "balance" | "set_balance" => {
            let amount = b["amount"].as_i64().unwrap_or(0);
            let row = if action == "balance" {
                if amount == 0 {
                    return json_resp(&json!({"error": "Summa yo'q"}), 400);
                }
                turso_exec(env,
                    "UPDATE users_db SET balance=MAX(COALESCE(balance,0)+?,0)
                      WHERE id=? RETURNING balance",
                    vec![TursoArg::int(amount), TursoArg::int(id)]).await?
            } else {
                if amount < 0 {
                    return json_resp(&json!({"error": "Manfiy bo'lmasin"}), 400);
                }
                turso_exec(env,
                    "UPDATE users_db SET balance=? WHERE id=? RETURNING balance",
                    vec![TursoArg::int(amount), TursoArg::int(id)]).await?
            };
            let Some(r) = first_row(&row) else {
                return json_resp(&json!({"error": "Foydalanuvchi topilmadi"}), 404);
            };
            let left = r["balance"].as_i64().unwrap_or(0);
            // Jurnalga yoziladi — foydalanuvchi ham Tarix oynasida
            // ko'radi va "pul qayerdan keldi" degan savol qolmaydi.
            let _ = turso_exec(env,
                "INSERT INTO billing_log (id,user_id,kind,amount,days,note,created_at)
                 VALUES (?,?,'topup',?,0,?,?)",
                vec![
                    TursoArg::text(&format!("a{}", random_hex(10))),
                    TursoArg::int(id),
                    TursoArg::int(if action == "balance" { amount } else { left }),
                    TursoArg::text(if action == "set_balance" {
                        "Admin balansni tenglashtirdi"
                    } else if amount > 0 {
                        "Admin qo'shdi"
                    } else {
                        "Admin yechdi"
                    }),
                    TursoArg::int(now),
                ]).await;
            ok_nostore(json!({"ok": true, "balance": left}))
        }

        // ── BLOKLASH: MUDDATSIZ VA MUDDATLI ──────────────────
        //
        // TALAB (foydalanuvchi): "foydalanuvchini bloklaganda
        // muddatsiz va muddatli bloklash tizimini qo'sh va
        // bloklanish sababini ham yozsa bo'ladigan qil".
        //
        // Tanadagi maydonlar:
        //   `days`   — 0 yoki yo'q bo'lsa MUDDATSIZ, aks holda
        //              shuncha kunga;
        //   `reason` — sabab (ixtiyoriy, 300 belgigacha).
        //
        // Ochishda ikkovi ham tozalanadi: eski sabab qolib
        // ketsa, keyingi blokda noto'g'ri matn chiqardi.
        "ban" | "unban" => {
            if action == "unban" {
                let row = turso_exec(env,
                    "UPDATE users_db SET is_banned=0, ban_until=0, ban_reason=''
                      WHERE id=? RETURNING is_banned",
                    vec![TursoArg::int(id)]).await?;
                if first_row(&row).is_none() {
                    return json_resp(&json!({"error": "Foydalanuvchi topilmadi"}), 404);
                }
                return ok_nostore(json!({"ok": true, "banned": false}));
            }

            let days = b["days"].as_i64().unwrap_or(0).max(0);
            // Uzunlik BELGI bo'yicha kesiladi (bayt emas):
            // o'zbekcha harflar ikki bayt egallaydi.
            let reason: String = b["reason"].as_str().unwrap_or("")
                .trim().chars().take(300).collect();
            let until = if days > 0 { now + days * 86_400_000 } else { 0 };

            let row = turso_exec(env,
                "UPDATE users_db SET is_banned=1, ban_until=?, ban_reason=?
                  WHERE id=? RETURNING is_banned",
                vec![
                    TursoArg::int(until), TursoArg::text(&reason),
                    TursoArg::int(id),
                ]).await?;
            if first_row(&row).is_none() {
                return json_resp(&json!({"error": "Foydalanuvchi topilmadi"}), 404);
            }
            // Bloklangan odamning sessiyalari DARHOL yopiladi —
            // aks holda u chiqmaguncha ilovadan foydalanaverardi.
            let _ = turso_exec(env, "DELETE FROM sessions_db WHERE user_id=?",
                vec![TursoArg::int(id)]).await;

            // ── SABAB YOZISHMAGA HAM TUSHADI ─────────────────
            //
            // Odam ilovaga kira olmaydi, lekin blok tugagach
            // (yoki admin ochgach) yozishmani ochib nima
            // bo'lganini o'qiy oladi. Botdagi xabar bir marta
            // ko'rinadi va yo'qoladi — bu esa QOLADI.
            let text = ban_message(until, &reason, now);
            let _ = chat_admin_note(env, id, &text).await;

            ok_nostore(json!({
                "ok": true,
                "banned": true,
                "ban_until": until,
                "ban_reason": reason,
            }))
        }

        // ── OBUNA: KUN QO'SHISH VA AYIRISH ───────────────────
        //
        // TALAB (foydalanuvchi): "obuna ham shunaqa bo'lsin —
        // qo'lda necha kunligini yozadi va xohlasa kun qo'shadi,
        // xohlasa olib tashlaydi".
        //
        // `days` musbat bo'lsa qo'shiladi, manfiy bo'lsa ayiriladi.
        // Ayirilganda muddat hozirgi vaqtdan oldinga tushsa —
        // obuna butunlay olib tashlanadi (yarim o'chgan holat
        // qolmasin).
        "sub" => {
            let days = b["days"].as_i64().unwrap_or(0);
            if days == 0 {
                return json_resp(&json!({"error": "Kun soni yo'q"}), 400);
            }
            // Muddati o'tgan obuna 0 dan boshlab qo'shiladi.
            let base = sub_until(env, id).await.max(now);
            let until = base + days * 86_400_000;

            if until <= now {
                let _ = turso_batch(env, &[
                    ("DELETE FROM subs_db WHERE user_id=?",
                     vec![TursoArg::int(id)]),
                    ("INSERT INTO billing_log (id,user_id,kind,amount,days,note,created_at)
                      VALUES (?,?,'subscription',0,?,?,?)",
                     vec![
                        TursoArg::text(&format!("a{}", random_hex(10))),
                        TursoArg::int(id), TursoArg::int(days),
                        TursoArg::text("Obuna tugatildi (admin)"),
                        TursoArg::int(now),
                     ]),
                ]).await;
                return ok_nostore(json!({"ok": true, "subscription_until": 0}));
            }

            let note = if days > 0 {
                format!("{days} kun obuna qo'shildi (admin)")
            } else {
                format!("{} kun obuna olindi (admin)", -days)
            };
            let _ = turso_batch(env, &[
                ("INSERT INTO subs_db (user_id,expires_at) VALUES (?,?)
                  ON CONFLICT(user_id) DO UPDATE SET expires_at=excluded.expires_at",
                 vec![TursoArg::int(id), TursoArg::int(until)]),
                ("INSERT INTO billing_log (id,user_id,kind,amount,days,note,created_at)
                  VALUES (?,?,'subscription',0,?,?,?)",
                 vec![
                    TursoArg::text(&format!("a{}", random_hex(10))),
                    TursoArg::int(id), TursoArg::int(days),
                    TursoArg::text(&note),
                    TursoArg::int(now),
                 ]),
            ]).await;
            ok_nostore(json!({"ok": true, "subscription_until": until}))
        }

        // Obunani BUTUNLAY olib tashlash.
        "sub_clear" => {
            let _ = turso_batch(env, &[
                ("DELETE FROM subs_db WHERE user_id=?", vec![TursoArg::int(id)]),
                ("INSERT INTO billing_log (id,user_id,kind,amount,days,note,created_at)
                  VALUES (?,?,'subscription',0,0,?,?)",
                 vec![
                    TursoArg::text(&format!("a{}", random_hex(10))),
                    TursoArg::int(id),
                    TursoArg::text("Obuna bekor qilindi (admin)"),
                    TursoArg::int(now),
                 ]),
            ]).await;
            ok_nostore(json!({"ok": true, "subscription_until": 0}))
        }

        _ => json_resp(&json!({"error": "Noma'lum amal"}), 400),
    }
}

/// GET /api/billing — balans, obuna, faol havolalar va tarix.
async fn billing_state(req: Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let now = now_ms();

    let res = turso_many(env, &[
        ("SELECT expires_at FROM subs_db WHERE user_id=?",
         vec![TursoArg::int(me)]),
        // Faol havolalar: to'lanmagan va muddati o'tmagan.
        ("SELECT order_id,amount,pay_url,expires_at FROM payments_db
           WHERE user_id=? AND status='pending' AND expires_at > ?
           ORDER BY created_at DESC LIMIT 20",
         vec![TursoArg::int(me), TursoArg::int(now)]),
        // To'ldirish/obuna (oxirgi 100 ta) va reklama vaqti (oxirgi 100 ta) ALOHIDA olinadi: ko'p reklama pulli yozuvlarni siqib chiqarmasin.
        ("SELECT kind,amount,days,note,created_at FROM (
            SELECT kind,amount,days,note,created_at FROM billing_log
             WHERE user_id=? AND kind<>'ad' ORDER BY created_at DESC LIMIT 100)
          UNION ALL
          SELECT kind,amount,days,note,created_at FROM (
            SELECT kind,amount,days,note,created_at FROM billing_log
             WHERE user_id=? AND kind='ad' ORDER BY created_at DESC LIMIT 100)",
         vec![TursoArg::int(me), TursoArg::int(me)]),
        // ── MUDDATI O'TGAN HAVOLA BAZADAN O'CHADI ────────
        //
        // TALAB (foydalanuvchi): "balans to'ldirish havolasi
        // yaratilgach bir soatdan o'tgach bazadan o'chirib
        // tashlanishi kerak".
        //
        // `expires_at` = yaratilgan vaqt + 1 soat, ya'ni shart
        // AYNAN shuni bildiradi. Ilgari qator yana bir kun
        // yotardi.
        //
        // To'langan qatorga TEGILMAYDI (`status='pending'`) —
        // u pul yozuvi va tarixda turishi kerak.
        ("DELETE FROM payments_db
           WHERE status='pending' AND expires_at < ?",
         vec![TursoArg::int(now)]),
    ]).await?;

    let rows_of = |r: &Value| -> Vec<Value> {
        let cols = r["cols"].as_array().cloned().unwrap_or_default();
        r["rows"].as_array().cloned().unwrap_or_default().iter()
            .map(|x| row_to_obj(&cols, x.as_array().unwrap_or(&vec![])))
            .collect()
    };

    let until = res.first().and_then(first_row)
        .and_then(|r| r["expires_at"].as_i64()).unwrap_or(0);

    ok_nostore(json!({
        "balance": u["balance"].as_i64().unwrap_or(0),
        "subscription_until": until,
        "active": until > now,
        "plans": PLANS.iter().map(|(d, p)| json!({"days": d, "price": p}))
                      .collect::<Vec<_>>(),
        "links": rows_of(res.get(1).unwrap_or(&json!({}))),
        "history": rows_of(res.get(2).unwrap_or(&json!({}))),
        "link_ttl_ms": PAY_LINK_TTL_MS,
        "now": now,
    }))
}

// ═══════════════════════════════════════════════════════════════
//  STATISTIKA CHELAKLARI
// ═══════════════════════════════════════════════════════════════

const STAT_HOUR_SQL: &str =
    "INSERT INTO stats_hourly (hour,metric,value) VALUES (?,?,?)
     ON CONFLICT(hour,metric) DO UPDATE SET value=value+excluded.value";
const STAT_DAY_SQL: &str =
    "INSERT INTO stats_daily (day,metric,value) VALUES (?,?,?)
     ON CONFLICT(day,metric) DO UPDATE SET value=value+excluded.value";

fn stat_args(bucket: &str, metric: &str, value: i64) -> Vec<TursoArg> {
    vec![TursoArg::text(bucket), TursoArg::text(metric), TursoArg::int(value)]
}

// ═══════════════════════════════════════════════════════════════
//  TRAFIKNI ENDI ILOVA SANAYDI (worker emas)
// ═══════════════════════════════════════════════════════════════
//
// ── NEGA O'ZGARTIRILDI (foydalanuvchi topgan xato) ────────────
//
// Ilgari worker javob tanasini `TransformStream` orqali o'tkazib,
// yuborilgan baytlarni o'zi sanardi. Ikki muammo chiqdi:
//
//   1) HISOB NOTO'G'RI edi. Pleyer `Range: bytes=0-` deb butun
//      qolgan faylni so'raydi, bir necha megabayt bufer yig'ib
//      ulanishni uzadi va keyingi joydan qayta so'raydi — shu
//      sabab 166 MB lik video "1,14 GB" bo'lib ko'rinardi.
//   2) IJRO BUZILDI. O'ralgan oqim ba'zan uzilib qolar va
//      pleyerda "yuklanmadi" xatosi chiqardi.
//
// Ijro yo'li — loyihaning eng nozik joyi, shu sabab u endi
// BUTUNLAY tegilmagan holda qoldirildi: worker javobni qanday
// olsa shundayligicha uzatadi.
//
// Hisobni ILOVANING O'ZI yuritadi (`lib/services/traffic_service.dart`):
// u qurilma darajasida HAQIQATAN qabul qilingan baytlarni sanaydi
// va SUTKADA BIR MARTA `POST /api/traffic` bilan bitta son
// yuboradi. Worker esa o'sha sonni umumiy va shaxsiy hisobga
// qo'shadi. Trafik raqami real vaqtda kerak emas, shu sabab bu
// yo'l ham arzon (kuniga bitta so'rov), ham aniq.


/// Trafikni umumiy chelaklarga VA shaxsiy hisobga qo'shadi.
///
/// ── QAYSI RAQAM QAYERDAN ──────────────────────────────────────
///
/// TALAB (foydalanuvchi): "bosh sahifadagi trafik statistikasi
/// yana ilovadagi shaxsiy trafik statistikasidan olinsin".
///
/// Ya'ni yagona manba — ILOVA. U qurilma darajasida HAQIQATAN
/// qabul qilingan baytni sanaydi (`traffic_service.dart`), keyin
/// sinxronlash paketi bilan bir marta yuboradi. Worker o'sha
/// sonni ikki joyga qo'shadi:
///
///   * UMUMIY — `stats_hourly` / `stats_daily` chelaklari
///     (bosh sahifadagi banner, `/api/stats`);
///   * SHAXSIY — `users_db.traffic_bytes` (profil sahifasi,
///     `/api/me/stats`; buni faqat egasi ko'radi).
///
/// ── NEGA CLOUDFLARE ANALYTICS EMAS ────────────────────────────
///
/// Bir muddat umumiy raqam Cloudflare'ning
/// `workersInvocationsAdaptive.sum.responseBodySize` maydonidan
/// olindi. Texnik jihatdan ishladi, LEKIN raqam telefon
/// qabul qilganidan ~10 barobar katta chiqdi: pleyer
/// `Range: bytes=0-` bilan so'rab, bir necha megabaytdan keyin
/// ulanishni uzadi — Cloudflare esa yo'lga chiqqan baytni
/// sanaydi. Foydalanuvchiga ko'rsatiladigan raqam sifatida bu
/// noto'g'ri (foydalanuvchi talabi: "bu soxta"), shu sabab
/// Cloudflare manbasi BUTUNLAY olib tashlandi.
async fn note_traffic(env: &Env, bytes: i64, user: i64) {
    if bytes <= 0 { return; }
    ensure_db(env).await;
    let now = now_ms();
    let mut stmts: Vec<(&str, Vec<TursoArg>)> = vec![
        (STAT_HOUR_SQL, stat_args(&hour_key(now), "traffic", bytes)),
        (STAT_DAY_SQL, stat_args(&day_key(now), "traffic", bytes)),
    ];
    if user > 0 {
        stmts.push((
            "UPDATE users_db SET traffic_bytes=COALESCE(traffic_bytes,0)+? WHERE id=?",
            vec![TursoArg::int(bytes), TursoArg::int(user)],
        ));
    }
    let _ = turso_batch(env, &stmts).await;
}

// ═══════════════════════════════════════════════════════════════
//  GET /api/stats — SHAFFOF STATISTIKA
// ═══════════════════════════════════════════════════════════════
//
// Hammasi BITTA so'rovda (5 ta buyruq bitta quvurda) va chekkada
// 5 daqiqa keshlanadi — minglab foydalanuvchi bazani urmaydi.
//
// Kunlik ko'rsatkich — "oxirgi 24 soat" (soatlik chelaklardan),
// qolganlari esa kunlik chelaklardan yig'iladi.
async fn stats_route(env: &Env) -> Result<Response> {
    let now = now_ms();
    let day_ms = 86_400_000i64;
    let h24 = hour_key(now - 23 * 3_600_000);
    let d7 = day_key(now - 6 * day_ms);
    let d30 = day_key(now - 29 * day_ms);

    // ── ANIME / BO'LIM KO'RISHLARI: O'TMISH BIR MARTA ─────────
    // Bu ikki ko'rsatkich 2026-10 da qo'shildi (`sync_route`). Ungacha
    // ko'rilganlar tomosha tarixidan BIR MARTA sanaladi va "0000-00-00"
    // kunli chelak bo'lib yoziladi: "umumiy" ga kiradi, kunlik/haftalik/
    // oylikka va grafikka kirmaydi.
    if config_get(env, "mig_view_seed").await.is_none() {
        let seed = turso_many(env, &[
            ("SELECT COUNT(*) FROM (SELECT DISTINCT user_id, anime_id FROM watch_history_db WHERE view_count > 0)", vec![]),
            ("SELECT COUNT(*) FROM (SELECT DISTINCT user_id, anime_id, season_id FROM watch_history_db WHERE view_count > 0)", vec![]),
        ]).await;
        if let Ok(seed) = seed {
            let (a, b) = (scalar(&seed[0]), scalar(&seed[1]));
            let _ = turso_batch(env, &[
                (STAT_DAY_SQL, stat_args("0000-00-00", "anime_views", a)),
                (STAT_DAY_SQL, stat_args("0000-00-00", "season_views", b)),
            ]).await;
            config_put(env, "mig_view_seed", "1").await;
        }
    }

    let res = turso_many(env, &[
        // Foydalanuvchilar: jami + davr bo'yicha yangi hisoblar.
        //
        // YILLIK ko'rsatkich ATAYLAB YO'Q (foydalanuvchi talabi):
        // kunlik, haftalik, oylik va umumiy yetarli.
        ("SELECT COUNT(*),
                 SUM(CASE WHEN created_at >= ? THEN 1 ELSE 0 END),
                 SUM(CASE WHEN created_at >= ? THEN 1 ELSE 0 END)
            FROM users_db",
         vec![
            TursoArg::int(now - 7 * day_ms),
            TursoArg::int(now - 30 * day_ms),
         ]),
        // Kunlik: oxirgi 24 soatda onlayn bo'lganlar.
        ("SELECT COUNT(DISTINCT user_id) FROM sessions_db WHERE last_seen_at >= ?",
         vec![TursoArg::int(now - day_ms)]),
        // Oxirgi 24 soat — soatlik chelaklar.
        ("SELECT metric, SUM(value) FROM stats_hourly WHERE hour >= ? GROUP BY metric",
         vec![TursoArg::text(&h24)]),
        // Hafta / oy / jami — kunlik chelaklar.
        ("SELECT metric,
                 SUM(CASE WHEN day >= ? THEN value ELSE 0 END),
                 SUM(CASE WHEN day >= ? THEN value ELSE 0 END),
                 SUM(value)
            FROM stats_daily GROUP BY metric",
         vec![TursoArg::text(&d7), TursoArg::text(&d30)]),
        // Eski soatlik chelaklar kerak emas (3 kundan oshgani).
        ("DELETE FROM stats_hourly WHERE hour < ?",
         vec![TursoArg::text(&day_key(now - 3 * day_ms))]),
        // KONTENT (foydalanuvchi talabi: "ilovaga qo'shilgan jami anime,
        // bo'lim va qismlarni ham ko'rsat"): jami anime, bo'lim va qism;
        // qismlar davrlar bo'yicha (`epizod_db.created_at`).
        ("SELECT (SELECT COUNT(*) FROM anime_db),
                 (SELECT COUNT(*) FROM season_db),
                 COUNT(*),
                 SUM(CASE WHEN created_at >= ? THEN 1 ELSE 0 END),
                 SUM(CASE WHEN created_at >= ? THEN 1 ELSE 0 END),
                 SUM(CASE WHEN created_at >= ? THEN 1 ELSE 0 END)
            FROM epizod_db",
         vec![
            TursoArg::int(now - day_ms),
            TursoArg::int(now - 7 * day_ms),
            TursoArg::int(now - 30 * day_ms),
         ]),
    ]).await?;

    let urow = &res[0]["rows"][0];
    let cell = |row: &Value, i: usize| -> i64 {
        row[i]["value"].as_str().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0)
    };

    let mut out = serde_json::Map::new();
    out.insert("users".into(), json!({
        "daily": scalar(&res[1]),
        "weekly": cell(urow, 1),
        "monthly": cell(urow, 2),
        "total": cell(urow, 0),
    }));

    // Soatlik chelaklardan kunlik qiymat.
    let mut daily: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    if let Some(rows) = res[2]["rows"].as_array() {
        for r in rows {
            let m = r[0]["value"].as_str().unwrap_or("").to_string();
            daily.insert(m, cell(r, 1));
        }
    }
    let mut periods: std::collections::HashMap<String, (i64, i64, i64)> =
        std::collections::HashMap::new();
    if let Some(rows) = res[3]["rows"].as_array() {
        for r in rows {
            let m = r[0]["value"].as_str().unwrap_or("").to_string();
            periods.insert(m, (cell(r, 1), cell(r, 2), cell(r, 3)));
        }
    }
    for (metric, key) in [("views", "views"), ("anime_views", "anime_views"),
                          ("season_views", "season_views"), ("traffic", "traffic"),
                          ("watch_ms", "watch")] {
        let (w, m, t) = periods.get(metric).copied().unwrap_or((0, 0, 0));
        out.insert(key.into(), json!({
            "daily": daily.get(metric).copied().unwrap_or(0),
            "weekly": w, "monthly": m, "total": t,
        }));
    }
    let crow = &res[5]["rows"][0];
    out.insert("content".into(), json!({
        "anime": cell(crow, 0),
        "seasons": cell(crow, 1),
        "episodes": cell(crow, 2),
        "episodes_daily": cell(crow, 3),
        "episodes_weekly": cell(crow, 4),
        "episodes_monthly": cell(crow, 5),
    }));
    out.insert("tz".into(), json!("UTC+5"));
    ok(Value::Object(out))
}

// ═══════════════════════════════════════════════════════════════
//  GRAFIK: VAQT QATORI (treyding chizig'idek)
// ═══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "statistika tizimini qo'sh, huddi treyding
// chizig'idek" — ilova ham, majburiy kanallar ham.
//
// `GET /api/stats/series?metric=<m>&range=24h|7d|30d|all`
//   * `views`, `traffic`, `watch_ms` — mavjud chelaklar (`stats_hourly`
//     24 soat uchun, `stats_daily` qolgani uchun). Bazaga YANGI yozuv yo'q;
//   * `users` — yangi hisoblar, `users_db.created_at` dan;
//   * `chan` (hamma kanal) yoki `chan:<id>` — majburiy kanalga qo'shilgan /
//     so'rov yuborganlar (`channels.rs` hodisalarida yoziladi). FAQAT admin.
//
// Javob: `{"points":[{"t":"2026-10-04T13","v":12},...],"total":N,"bucket":"hour|day"}`.
// Bo'sh oraliqlar 0 bilan to'ldiriladi (chiziq uzilmasin). Natija
// Cloudflare keshida 5 daqiqa (bazaga o'qish kamaysin).
async fn stats_series(req: &Request, env: &Env) -> Result<Response> {
    let url = req.url()?;
    let q = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.to_string()).unwrap_or_default();
    let metric = q("metric");
    let range = q("range");
    let chan = metric == "chan" || metric.starts_with("chan:");
    if !matches!(metric.as_str(), "views" | "anime_views" | "season_views" | "traffic" | "watch_ms" | "users") && !chan {
        return json_resp(&json!({"error": "metric"}), 400);
    }
    if chan {
        let Some(u) = session_user(env, &bearer(req)).await? else {
            return json_resp(&json!({"error": "unauthorized"}), 401);
        };
        if !is_admin(&u) {
            return json_resp(&json!({"error": "forbidden"}), 403);
        }
    }
    // Kesh (kanal grafigi ham — so'rov admin tekshiruvidan KEYIN).
    let key = format!("https://arumediatv-series.internal/v1?m={metric}&r={range}");
    if let Ok(k) = Request::new(&key, Method::Get) {
        if let Ok(Some(mut hit)) = Cache::default().get(&k, false).await {
            if let Ok(v) = hit.json::<Value>().await {
                return ok_nostore(v);
            }
        }
    }
    let now = now_ms();
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 86_400_000;
    let hourly = range == "24h";
    let days: i64 = match range.as_str() { "7d" => 7, "30d" => 30, _ => 0 };

    // (chelak kaliti -> qiymat)
    let mut vals: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    let since_hour = hour_key(now - 23 * HOUR);
    let since_day = if days > 0 { day_key(now - (days - 1) * DAY) } else { String::new() };
    let rows = if metric == "users" {
        let fmt = if hourly { "%Y-%m-%dT%H" } else { "%Y-%m-%d" };
        let since = if hourly { now - 24 * HOUR } else if days > 0 { now - days * DAY } else { 0 };
        turso_exec(env, &format!(
            "SELECT strftime('{fmt}', (created_at + {UTC5_OFFSET_MS}) / 1000, 'unixepoch') AS b,
                    COUNT(*) AS v
               FROM users_db WHERE created_at >= ? GROUP BY b"),
            vec![TursoArg::int(since)]).await?
    } else {
        let (table, col) = if hourly { ("stats_hourly", "hour") } else { ("stats_daily", "day") };
        let since = if hourly { since_hour.clone() } else { since_day.clone() };
        let (cond, arg) = if metric == "chan" {
            ("metric LIKE 'chan:%'".to_string(), None)
        } else {
            ("metric = ?".to_string(), Some(metric.clone()))
        };
        let mut args = vec![TursoArg::text(&since)];
        if let Some(a) = arg { args.push(TursoArg::text(&a)); }
        turso_exec(env, &format!(
            "SELECT {col} AS b, SUM(value) AS v FROM {table}
              WHERE {col} >= ? AND {cond} GROUP BY {col}"), args).await?
    };
    for r in rows_of(&rows) {
        let b = r["b"].as_str().unwrap_or("").to_string();
        // "0000-00-00" — o'tmish yig'indisi (`stats_route`), grafikka kirmaydi.
        if !b.is_empty() && !b.starts_with("0000") {
            *vals.entry(b).or_insert(0) += jint(&r, "v");
        }
    }
    // Chelaklar ketma-ketligi (bo'shlari 0).
    let mut keys: Vec<String> = Vec::new();
    if hourly {
        for i in (0..24).rev() {
            keys.push(hour_key(now - i * HOUR));
        }
    } else {
        let n = if days > 0 {
            days
        } else {
            // "Hammasi": birinchi ma'lum kundan bugungacha (ko'pi 3 yil).
            let first = vals.keys().next().cloned().unwrap_or_else(|| day_key(now));
            let mut n = 1;
            while n < 1100 && day_key(now - n * DAY) >= first {
                n += 1;
            }
            n
        };
        for i in (0..n).rev() {
            keys.push(day_key(now - i * DAY));
        }
    }
    let mut total = 0i64;
    let points: Vec<Value> = keys.iter().map(|k| {
        let v = vals.get(k).copied().unwrap_or(0);
        total += v;
        json!({"t": k, "v": v})
    }).collect();
    let out = json!({"points": points, "total": total, "bucket": if hourly { "hour" } else { "day" }});
    if let Ok(mut resp) = Response::from_json(&out) {
        let _ = resp.headers_mut().set("Cache-Control", "public, max-age=300");
        if let Ok(k) = Request::new(&key, Method::Get) {
            let _ = Cache::default().put(&k, resp).await;
        }
    }
    ok_nostore(out)
}

// ═══════════════════════════════════════════════════════════════
//  BO'LIM SAHIFASI: MA'LUMOT, BAHO, SEVIMLILAR
// ═══════════════════════════════════════════════════════════════

/// Reyting — ODDIY O'RTACHA, ikki kasr xonagacha.
///
/// TALAB (foydalanuvchi): "birinchi odam 10 baho bersa reyting ham
/// 10 bo'lishi kerak, iloji boricha ANIQ bo'lsin".
///
/// Shu sabab IMDb uslubidagi vaznli (bayes) o'rtacha OLIB
/// TASHLANDI: u bitta baho bo'lganda 10 ni 8.5 ga tushirardi.
fn average_rating(sum: i64, count: i64) -> f64 {
    if count <= 0 { return 0.0; }
    ((sum as f64 / count as f64) * 100.0).round() / 100.0
}

/// Bo'lim obyektlariga tarjimon ma'lumotini qo'shadi (`tr_name`, `tr_photo`, `tr_bio`): anime -> `anime_db.translator_id` -> `translator_db`.
async fn attach_translators(env: &Env, items: &mut [Value]) {
    let Ok(res) = turso_exec(env,
        "SELECT a.id AS aid, t.id AS tid, t.name, t.photo_url, t.bio FROM anime_db a JOIN translator_db t ON t.id = a.translator_id WHERE a.translator_id > 0",
        vec![]).await else { return };
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let map: std::collections::HashMap<i64, Value> = res["rows"].as_array().cloned().unwrap_or_default().iter()
        .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
        .map(|o| (jint(&o, "aid"), o))
        .collect();
    for it in items.iter_mut() {
        if let Some(t) = map.get(&jint(it, "anime_id")) {
            it["tr_id"] = json!(jint(t, "tid"));
            it["tr_name"] = t["name"].clone();
            it["tr_photo"] = t["photo_url"].clone();
            it["tr_bio"] = t["bio"].clone();
        }
    }
}

/// Anime -> tarjimon (`id`, nomi, rasm manzili): `anime_db.translator_id` -> `translator_db`.
/// Ovozlar ro'yxatida "qaysi ovoz kimniki" shu yerdan olinadi.
async fn translator_by_anime(env: &Env) -> std::collections::HashMap<i64, (i64, String, String)> {
    let mut out = std::collections::HashMap::new();
    let Ok(res) = turso_exec(env,
        "SELECT a.id AS aid, t.id AS tid, t.name, t.photo_url FROM anime_db a JOIN translator_db t ON t.id = a.translator_id WHERE a.translator_id > 0",
        vec![]).await else { return out };
    for o in rows_of(&res) {
        out.insert(
            jint(&o, "aid"),
            (jint(&o, "tid"), o["name"].as_str().unwrap_or("").to_string(), o["photo_url"].as_str().unwrap_or("").to_string()),
        );
    }
    out
}

/// Bo'limning guruhi (`season_voice`): bir xil animening TURLI TARJIMONDAGI bo'limlari.
/// Guruh bo'lmasa yoki guruhda bitta a'zo bo'lsa — faqat o'zi qaytadi.
async fn season_group(env: &Env, anime_id: i64, season_id: i64) -> Vec<(i64, i64)> {
    let own = vec![(anime_id, season_id)];
    let Ok(r) = turso_exec(env,
        "SELECT gid FROM season_voice WHERE anime_id=? AND season_id=? LIMIT 1",
        vec![TursoArg::int(anime_id), TursoArg::int(season_id)]).await else { return own };
    let gid = match first_row(&r) { Some(o) => jint(&o, "gid"), None => 0 };
    if gid <= 0 { return own; }
    let Ok(r) = turso_exec(env,
        "SELECT anime_id, season_id FROM season_voice WHERE gid=? ORDER BY anime_id, season_id",
        vec![TursoArg::int(gid)]).await else { return own };
    let list: Vec<(i64, i64)> = rows_of(&r).iter().map(|o| (jint(o, "anime_id"), jint(o, "season_id"))).collect();
    if list.len() < 2 { own } else { list }
}

/// Qismlar ro'yxatiga BOSHQA TARJIMADAGI bir xil qismlarni `voices` sifatida qo'shadi.
///
/// Bog'lanish — QISM RAQAMI (`epizod_number`) bo'yicha: ikkala tarjimada ham `5-qism`
/// bo'lsa, ular bitta qism, faqat ovozi boshqa. Har ovoz O'Z `epizod_id`, O'Z sifatlari
/// va O'Z introlari bilan qoladi (hech narsa ko'chirilmaydi yoki takrorlanmaydi).
///
/// Guruh bo'lmasa — qo'shimcha so'rov ham qilmaydi.
async fn attach_voices(env: &Env, origin: &str, anime_id: i64, season_id: i64, items: &mut [Value]) {
    let members = season_group(env, anime_id, season_id).await;
    if members.len() < 2 || items.is_empty() { return; }
    let tr = translator_by_anime(env).await;
    let paid = paid_seasons(env).await;
    for (a, s) in members {
        if a == anime_id && s == season_id { continue; }
        let Ok(res) = turso_exec(env,
            "SELECT * FROM epizod_db WHERE anime_id=? AND season_id=? ORDER BY epizod_number ASC, epizod_id ASC",
            vec![TursoArg::int(a), TursoArg::int(s)]).await else { continue };
        let cols = res["cols"].as_array().cloned().unwrap_or_default();
        let rows = res["rows"].as_array().cloned().unwrap_or_default();
        let (tr_id, tr_name, tr_photo) = tr.get(&a).cloned().unwrap_or((0, String::new(), String::new()));
        // Bir raqam bir necha marta bo'lsa (qayta yuklangan qism) — OXIRGISI, ya'ni eng yangi `epizod_id`.
        let mut uniq: Vec<(i64, Value)> = Vec::new();
        for r in rows.iter() {
            let o = row_to_obj(&cols, r.as_array().unwrap_or(&vec![]));
            if !episode_ready(&o) { continue; }
            let no = jint(&o, "epizod_number");
            if let Some(last) = uniq.last_mut() {
                if last.0 == no { last.1 = o; continue; }
            }
            uniq.push((no, o));
        }
        let count = uniq.len();
        if count == 0 { continue; }
        let is_paid = paid.contains(&(a, s));
        for (i, (no, o)) in uniq.iter().enumerate() {
            let Some(item) = items.iter_mut().find(|it| jint(it, "epizod_number") == *no) else { continue };
            let mut v = hide_keys(resolve_fields(origin, o.clone(), EPIZOD_URL_KEYS));
            v["tr_id"] = json!(tr_id);
            v["tr_name"] = json!(tr_name);
            if !tr_photo.is_empty() { v["tr_photo"] = json!(resolve_url(origin, &tr_photo)); }
            v["free"] = json!(episode_is_free(is_paid, i, count));
            match item["voices"].as_array_mut() {
                Some(arr) => arr.push(v),
                None => item["voices"] = json!([v]),
            }
        }
    }
}

/// /api/translators: tarjimonlar ro'yxati (hamma ko'radi), qo'shish/tahrirlash/o'chirish — faqat admin.
async fn translators_route(mut req: Request, env: &Env, origin: &str, path: &str, method: Method) -> Result<Response> {
    let id_part = path.strip_prefix("/api/translators").unwrap_or("").trim_start_matches('/');
    if id_part.is_empty() {
        if method == Method::Get {
            let res = turso_exec(env,
                "SELECT t.*, (SELECT COUNT(*) FROM anime_db a WHERE a.translator_id = t.id) AS anime_count FROM translator_db t ORDER BY t.id", vec![]).await?;
            let cols = res["cols"].as_array().cloned().unwrap_or_default();
            let mut items: Vec<Value> = res["rows"].as_array().cloned().unwrap_or_default().iter().map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))).collect();
            // Tarjimonsiz animelar bo'lsa — "Tarjimonsiz" qatori (id 0): admin ularni ko'rib, tarjimonga biriktiradi.
            let un = turso_exec(env,
                "SELECT COUNT(*) AS n FROM anime_db WHERE COALESCE(translator_id,0) = 0 OR translator_id NOT IN (SELECT id FROM translator_db)", vec![]).await?;
            let n = first_row(&un).map(|r| jint(&r, "n")).unwrap_or(0);
            let mut out = resolve_list(origin, std::mem::take(&mut items), TRANSLATOR_URL_KEYS);
            if n > 0 {
                out.push(json!({"id": 0, "name": "Tarjimonsiz", "photo_url": "", "bio": "", "anime_count": n}));
            }
            return ok(json!(out));
        }
        if method == Method::Post {
            if let Some(deny) = admin_only(&req, env).await? { return Ok(deny); }
            let b: Value = req.json().await?;
            let name = b["name"].as_str().unwrap_or("").trim().to_string();
            if name.is_empty() { return json_resp(&json!({"error": "Tarjimon nomini kiriting"}), 400); }
            let r = turso_exec(env, "SELECT COALESCE(MAX(id), 0) + 1 AS n FROM translator_db", vec![]).await?;
            let new_id = first_row(&r).map(|r| jint(&r, "n")).unwrap_or(1).max(1);
            let res = turso_exec(env,
                "INSERT INTO translator_db (id,name,photo_url,bio,created_at) VALUES (?,?,?,?,?) RETURNING *",
                vec![TursoArg::int(new_id), TursoArg::text(&name), TursoArg::text(b["photo_url"].as_str().unwrap_or("")),
                     TursoArg::text(b["bio"].as_str().unwrap_or("")), TursoArg::int(now_ms())]).await?;
            let Some(row) = first_row(&res) else { return err500("Qo'shib bo'lmadi") };
            return created(resolve_fields(origin, row, TRANSLATOR_URL_KEYS));
        }
        return json_resp(&json!({"error": "method"}), 405);
    }
    // Tarjimon sahifasi: tarjimon + statistika (4 raqam) + animelari — bitta so'rovda (ilova "Tarjimonlar" bo'limi).
    if let Some(idstr) = id_part.strip_suffix("/page") {
        if method != Method::Get { return json_resp(&json!({"error": "method"}), 405); }
        let Ok(id) = idstr.parse::<i64>() else { return err404("Topilmadi") };
        return translator_page(env, origin, id).await;
    }
    let Ok(id) = id_part.parse::<i64>() else { return err404("Topilmadi") };
    if method == Method::Get {
        let res = turso_exec(env, "SELECT * FROM translator_db WHERE id=?", vec![TursoArg::int(id)]).await?;
        let Some(row) = first_row(&res) else { return err404("Tarjimon topilmadi") };
        return ok(resolve_fields(origin, row, TRANSLATOR_URL_KEYS));
    }
    if let Some(deny) = admin_only(&req, env).await? { return Ok(deny); }
    if method == Method::Put {
        let b: Value = req.json().await?;
        let name = b["name"].as_str().unwrap_or("").trim().to_string();
        if name.is_empty() { return json_resp(&json!({"error": "Tarjimon nomini kiriting"}), 400); }
        let pu = b["photo_url"].as_str().unwrap_or("").to_string();
        let old = turso_exec(env, "SELECT photo_url FROM translator_db WHERE id=?", vec![TursoArg::int(id)]).await?;
        let Some(o) = first_row(&old) else { return err404("Tarjimon topilmadi") };
        let op = o["photo_url"].as_str().unwrap_or("").to_string();
        if !op.is_empty() && op != pu { b2_delete(env, &op).await; }
        let res = turso_exec(env, "UPDATE translator_db SET name=?,photo_url=?,bio=? WHERE id=? RETURNING *",
            vec![TursoArg::text(&name), TursoArg::text(&pu), TursoArg::text(b["bio"].as_str().unwrap_or("")), TursoArg::int(id)]).await?;
        let Some(row) = first_row(&res) else { return err500("Yangilashda xato") };
        return ok(resolve_fields(origin, row, TRANSLATOR_URL_KEYS));
    }
    if method == Method::Delete {
        let old = turso_exec(env, "SELECT photo_url FROM translator_db WHERE id=?", vec![TursoArg::int(id)]).await?;
        let Some(o) = first_row(&old) else { return err404("Tarjimon topilmadi") };
        let op = o["photo_url"].as_str().unwrap_or("").to_string();
        // Animelar o'chmaydi: tarjimonsiz bo'lib qoladi.
        let _ = turso_batch(env, &[
            ("UPDATE anime_db SET translator_id=0 WHERE translator_id=?", vec![TursoArg::int(id)]),
            ("DELETE FROM translator_db WHERE id=?", vec![TursoArg::int(id)]),
        ]).await;
        if !op.is_empty() { b2_delete(env, &op).await; }
        return ok(json!({"success": true}));
    }
    json_resp(&json!({"error": "method"}), 405)
}

/// GET /api/translators/<id>/page: `{translator, stats:{anime, episodes, views, rating}, seasons:[...]}`.
/// `anime` — shu tarjimonning animelari soni (anime id bo'yicha), `episodes` — ko'rinadigan qismlar, `views` — barcha ko'rishlar,
/// `rating` — UMUMIY o'rtacha: barcha animelarga berilgan barcha baholar yig'indisi / baholar soni (anime bahosi kabi; ko'p baholangan anime ko'proq ta'sir qiladi; baholanmagan bo'lsa 0). Hammasi BITTA bazaga murojaatda.
async fn translator_page(env: &Env, origin: &str, id: i64) -> Result<Response> {
    let own = "(SELECT id FROM anime_db WHERE translator_id=?)";
    let a = || vec![TursoArg::int(id)];
    let res = turso_many(env, &[
        ("SELECT * FROM translator_db WHERE id=?", a()),
        ("SELECT COUNT(*) AS n FROM anime_db WHERE translator_id=?", a()),
        (&format!("SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id IN {own} AND (COALESCE(url_360p,'')<>'' OR COALESCE(url_480p,'')<>''
                   OR COALESCE(url_720p,'')<>'' OR COALESCE(url_1080p,'')<>'' OR (COALESCE(origin_video,'')<>'' AND LENGTH(COALESCE(origin_key,'')) IN (32,64)))"), a()),
        (&format!("SELECT COALESCE(SUM(views_total),0) AS n FROM season_db WHERE anime_id IN {own}"), a()),
        (&format!("SELECT CASE WHEN SUM(rating_count)>0 THEN CAST(SUM(rating_sum) AS REAL)/SUM(rating_count) END AS n FROM season_db WHERE anime_id IN {own}"), a()),
        (&format!("SELECT * FROM season_db WHERE anime_id IN {own} ORDER BY MAX(COALESCE(last_ep_at,0), COALESCE(created_at,0)) DESC, anime_id DESC, season_id ASC LIMIT 200"), a()),
    ]).await?;
    let Some(tr) = first_row(&res[0]) else { return err404("Tarjimon topilmadi") };
    let n = |i: usize| first_row(&res[i]).map(|r| jint(&r, "n")).unwrap_or(0);
    let rating = first_row(&res[4]).and_then(|r| r["n"].as_f64().or_else(|| r["n"].as_str().and_then(|x| x.parse().ok()))).unwrap_or(0.0);
    let cols = res[5]["cols"].as_array().cloned().unwrap_or_default();
    let mut items: Vec<Value> = res[5]["rows"].as_array().cloned().unwrap_or_default().iter().map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))).collect();
    mark_free(&mut items, &paid_seasons(env).await);
    if let Some(counts) = visible_episode_counts(env).await {
        mark_visible_counts(&mut items, &counts);
    }
    attach_translators(env, &mut items).await;
    ok(json!({
        "translator": resolve_fields(origin, tr, TRANSLATOR_URL_KEYS),
        "stats": {"anime": n(1), "episodes": n(2), "views": n(3), "rating": (rating * 100.0).round() / 100.0},
        "seasons": resolve_list(origin, items, SEASON_URL_KEYS),
    }))
}

async fn season_detail(env: &Env, origin: &str, req: &Request, aid: i64, sid: i64) -> Result<Response> {
    let me = match session_user(env, &bearer(req)).await? {
        Some(u) => u["id"].as_i64().unwrap_or(0),
        None => 0,
    };
    let res = turso_many(env, &[
        ("SELECT * FROM season_db WHERE anime_id=? AND season_id=?",
         vec![TursoArg::int(aid), TursoArg::int(sid)]),
        ("SELECT stars FROM ratings_db WHERE user_id=? AND anime_id=? AND season_id=?",
         vec![TursoArg::int(me), TursoArg::int(aid), TursoArg::int(sid)]),
        ("SELECT 1 FROM favorites_db WHERE user_id=? AND anime_id=? AND season_id=?",
         vec![TursoArg::int(me), TursoArg::int(aid), TursoArg::int(sid)]),
    ]).await?;

    let Some(row) = first_row(&res[0]) else { return err404("Bo'lim topilmadi") };
    let my_stars = first_row(&res[1]).and_then(|r| r["stars"].as_i64()).unwrap_or(0);
    let is_fav = res[2]["rows"].as_array().map(|r| !r.is_empty()).unwrap_or(false);

    let rating = average_rating(
        row["rating_sum"].as_i64().unwrap_or(0),
        row["rating_count"].as_i64().unwrap_or(0),
    );

    let mut row = row;
    row["free"] = json!(!paid_seasons(env).await.contains(&(aid, sid)));
    let mut one = [row];
    attach_translators(env, &mut one).await;
    let [row] = one;
    ok_nostore(json!({
        "season": resolve_fields(origin, row, SEASON_URL_KEYS),
        "rating": rating,
        "my_stars": my_stars,
        "is_fav": is_fav,
    }))
}

/// GET /api/me/stats — PROFIL SAHIFASIDAGI SHAXSIY STATISTIKA.
///
/// To'rtta raqam, BITTA so'rovda:
///
///   * nechta ANIME ko'rgan (bo'lim emas — `anime_id` bo'yicha
///     noyob);
///   * nechta qism ko'rgan;
///   * necha soat ko'rgan (1x tezlikdagi haqiqiy vaqt);
///   * qancha trafik sarflagan.
///
/// Tarixdan yashirilgan (`deleted_at`) yozuvlar ham hisobga
/// kiradi: ular O'CHIRILMAGAN, faqat ro'yxatda ko'rinmaydi.
async fn me_stats_route(req: Request, env: &Env) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let res = turso_many(env, &[
        ("SELECT COUNT(DISTINCT anime_id) AS a, COUNT(*) AS e,
                 COALESCE(SUM(watched_ms),0) AS w,
                 COUNT(DISTINCT anime_id || '/' || season_id) AS s
            FROM watch_history_db WHERE user_id=?",
         vec![TursoArg::int(me)]),
        ("SELECT COUNT(*) FROM favorites_db WHERE user_id=?",
         vec![TursoArg::int(me)]),
        ("SELECT COUNT(*) FROM ratings_db WHERE user_id=?",
         vec![TursoArg::int(me)]),
        ("SELECT COUNT(*) FROM comments_db WHERE user_id=? AND deleted=0",
         vec![TursoArg::int(me)]),
    ]).await?;
    let r = first_row(&res[0]).unwrap_or(json!({}));
    ok_nostore(json!({
        "animes": r["a"].as_i64().unwrap_or(0),
        "episodes": r["e"].as_i64().unwrap_or(0),
        "watch_ms": r["w"].as_i64().unwrap_or(0),
        "seasons": r["s"].as_i64().unwrap_or(0),
        "favorites": scalar(&res[1]),
        "rated": scalar(&res[2]),
        "comments": scalar(&res[3]),
        "traffic": u["traffic_bytes"].as_i64().unwrap_or(0),
    }))
}

// ══════════════════════════════════════════════════════════════
//  QAYSI STATISTIKA YASHIRILGAN
// ══════════════════════════════════════════════════════════════
//
// Ro'yxat `users_db.hidden_stats` da oddiy satr bo'lib yotadi:
// "episodes,comments". Bo'sh satr — hammasi ochiq (odatiy holat,
// foydalanuvchi talabi).
//
// `anime` ATAYLAB yo'q: "Anime statistikasini hech kim ko'ra
// olmaydi" — unga alohida oyna yo'q, lekin RAQAMI profilda
// ko'rinadi va uni ham yashirish mumkin.

/// Ilova va server BITTA ro'yxatni biladi. Boshqa nom kelsa
/// e'tiborsiz qoldiriladi — eski ilova yangi serverga kelib
/// sozlamani buzib ketmasin.
const STAT_KEYS: &[&str] = &[
    "anime", "episodes", "seasons", "favorites", "rated", "comments", "watch",
];

/// Foydalanuvchi qatoridan yashirilganlar ro'yxati.
fn hidden_stats_of(u: &Value) -> Vec<String> {
    u["hidden_stats"].as_str().unwrap_or("")
        .split(',')
        .map(|v| v.trim())
        .filter(|v| STAT_KEYS.contains(v))
        .map(|v| v.to_string())
        .collect()
}

/// GET /api/favorites — foydalanuvchining sevimli BO'LIMLARI.
///
/// Javob bo'lim qatorlarining O'ZI bo'ladi, ya'ni Kutubxonadagi
/// "Sevimlilar" oynasi kartochkani darhol chiza oladi va pleyer
/// ham shu ma'lumot bilan ochiladi — qo'shimcha so'rov yo'q.
async fn favorites_route(req: Request, env: &Env, origin: &str) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let res = turso_exec(env,
        "SELECT s.*, f.created_at AS fav_at
           FROM favorites_db f
           JOIN season_db s
             ON s.anime_id = f.anime_id AND s.season_id = f.season_id
          WHERE f.user_id = ?
          ORDER BY f.created_at DESC
          LIMIT 300",
        vec![TursoArg::int(me)]).await?;
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    let items: Vec<Value> = rows
        .iter()
        .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
        .collect();
    ok_nostore(json!({"items": resolve_list(origin, items, SEASON_URL_KEYS)}))
}

/// POST /api/rating — bitta bo'limga bitta baho (1..10).

/// POST /api/favorite — bo'limni sevimlilarga qo'shish/olib tashlash.

/// So'rov kelgan domen — rasm manzillarini to'liq qilish uchun.
fn origin_of(req: &Request) -> String {
    match req.url() {
        Ok(u) => format!("{}://{}", u.scheme(), u.host_str().unwrap_or("")),
        Err(_) => String::new(),
    }
}

/// `/api/auth/...` va `/api/telegram/...` yo'llari.
///
/// MUHIM: bu javoblar HECH QACHON keshlanmaydi va yozish
/// amallaridan keyin ro'yxat keshi ham tozalanmaydi (main() ichida
/// alohida ajratilgan) — aks holda har bir kirish anime/bo'limlar
/// keshini behuda kuydirib yuborardi.
async fn auth_route(req: Request, env: &Env, origin: &str, path: &str, method: Method)
    -> Result<Response>
{
    match (method.clone(), path) {

        // ── 1-QADAM: ilova bir martalik token so'raydi ──────────
        (Method::Post, "/api/auth/telegram/start") => {
            // Webhook birinchi so'rovda o'zi ro'yxatdan o'tadi —
            // qo'lda hech narsa qilish shart emas.
            ensure_webhook(env, origin).await;

            let mut req = req;
            let b: Value = req.json().await.unwrap_or(json!({}));
            let now = now_ms();

            // Eskirgan tokenlarni yo'l-yo'lakay tozalaymiz.
            let _ = turso_exec(env, "DELETE FROM login_tokens WHERE expires_at < ?",
                vec![TursoArg::int(now)]).await;

            let token = random_hex(16);
            turso_exec(env,
                "INSERT INTO login_tokens (token,status,user_id,session_token,
                 device,platform,app_version,created_at,expires_at)
                 VALUES (?,'pending',0,'',?,?,?,?,?)",
                vec![
                    TursoArg::text(&token),
                    TursoArg::text(b["device"].as_str().unwrap_or("")),
                    TursoArg::text(b["platform"].as_str().unwrap_or("")),
                    TursoArg::text(b["app_version"].as_str().unwrap_or("")),
                    TursoArg::int(now),
                    TursoArg::int(now + LOGIN_TOKEN_TTL_MS),
                ]).await?;

            let bot = bot_username(env).await;
            ok_nostore(json!({
                "token": token,
                "bot": bot,
                "deep_link": format!("https://t.me/{bot}?start={token}"),
                "expires_in": LOGIN_TOKEN_TTL_MS / 1000,
            }))
        }

        // ── 3-QADAM: ilova natijani so'rab turadi ───────────────
        (Method::Get, "/api/auth/telegram/status") => {
            let url = req.url()?;
            let token = url.query_pairs().find(|(k, _)| k == "token")
                .map(|(_, v)| v.to_string()).unwrap_or_default();
            if token.is_empty() {
                return json_resp(&json!({"error": "token ko'rsatilmagan"}), 400);
            }

            let res = turso_exec(env, "SELECT * FROM login_tokens WHERE token=?",
                vec![TursoArg::text(&token)]).await?;
            let Some(row) = first_row(&res) else {
                return ok_nostore(json!({"status": "expired"}));
            };
            if row["expires_at"].as_i64().unwrap_or(0) < now_ms() {
                let _ = turso_exec(env, "DELETE FROM login_tokens WHERE token=?",
                    vec![TursoArg::text(&token)]).await;
                return ok_nostore(json!({"status": "expired"}));
            }
            // ── BLOKLANGAN HISOB ──────────────────────────────
            // Bot kirishni rad etgan (`handle_tg_webhook`). Ilova
            // sababni ko'rsatib, raqam oynasiga qaytadi. Token bir
            // martalik — o'chiriladi.
            if row["status"].as_str().unwrap_or("") == "banned" {
                let _ = turso_exec(env, "DELETE FROM login_tokens WHERE token=?",
                    vec![TursoArg::text(&token)]).await;
                let ures = turso_exec(env, "SELECT * FROM users_db WHERE id=?",
                    vec![TursoArg::int(row["user_id"].as_i64().unwrap_or(0))]).await?;
                let now = now_ms();
                let msg = first_row(&ures)
                    .and_then(|u| ban_state(&u, now))
                    .map(|(until, reason)| ban_message(until, &reason, now));
                return ok_nostore(match msg {
                    Some(m) => json!({"status": "banned", "message": m}),
                    // Shu orada blok olingan/muddati tugagan —
                    // qayta urinish kifoya.
                    None => json!({"status": "expired"}),
                });
            }
            if row["status"].as_str().unwrap_or("") != "approved" {
                return ok_nostore(json!({"status": "pending"}));
            }

            let ures = turso_exec(env, "SELECT * FROM users_db WHERE id=?",
                vec![TursoArg::int(row["user_id"].as_i64().unwrap_or(0))]).await?;
            let Some(u) = first_row(&ures) else {
                return ok_nostore(json!({"status": "expired"}));
            };
            ok_nostore(json!({
                "status": "ok",
                "session": row["session_token"].as_str().unwrap_or(""),
                "user": user_public(origin, &u),
            }))
        }

        // ── GOOGLE BRAUZER ORQALI (Gradle'siz ilova uchun): token olinadi, brauzerda Google ochiladi, ilova holatni so'rab turadi ──
        (Method::Post, "/api/auth/google/start") => {
            let mut req = req;
            let b: Value = req.json().await.unwrap_or(json!({}));
            let now = now_ms();
            let _ = turso_exec(env, "DELETE FROM login_tokens WHERE expires_at < ?", vec![TursoArg::int(now)]).await;
            let token = random_hex(32);
            turso_exec(env,
                "INSERT INTO login_tokens (token,status,user_id,session_token,device,platform,app_version,created_at,expires_at)
                 VALUES (?,'pending',0,'',?,?,?,?,?)",
                vec![
                    TursoArg::text(&token),
                    TursoArg::text(b["device"].as_str().unwrap_or("")),
                    TursoArg::text(b["platform"].as_str().unwrap_or("")),
                    TursoArg::text(b["app_version"].as_str().unwrap_or("")),
                    TursoArg::int(now),
                    TursoArg::int(now + LOGIN_TOKEN_TTL_MS),
                ]).await?;
            let redirect = format!("{origin}/api/auth/google/cb");
            let url = format!(
                "https://accounts.google.com/o/oauth2/v2/auth?client_id={GOOGLE_WEB_CLIENT_ID}&redirect_uri={}&response_type=id_token&scope=openid%20email&nonce={token}&state={token}&prompt=select_account",
                url_encode_simple(&redirect));
            ok_nostore(json!({"token": token, "url": url, "redirect_uri": redirect, "expires_in": LOGIN_TOKEN_TTL_MS / 1000}))
        }

        // Google shu manzilga qaytaradi: ID token URL'ning `#` qismida — sahifadagi skript uni `complete` ga yuboradi.
        (Method::Get, "/api/auth/google/cb") => {
            let page = r#"<!doctype html><html lang="uz"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>ARUMEDIATV</title>
<style>body{margin:0;background:#0a0a0c;color:#f2f2f3;font-family:system-ui,sans-serif;display:flex;min-height:100vh;align-items:center;justify-content:center;text-align:center;padding:24px}
.b{max-width:340px}.t{font-size:22px;font-weight:700;margin-bottom:10px}.m{color:#9a9aa0;font-size:15px;line-height:1.5}.e{color:#f87171}</style></head>
<body><div class="b"><div class="t">ARU<span style="color:#e2620f">MEDIATV</span></div><div class="m" id="m">Tekshirilmoqda...</div></div>
<script>(function(){var h=new URLSearchParams((location.hash||'').replace(/^#/,''));var t=h.get('id_token'),s=h.get('state'),m=document.getElementById('m');
if(!t||!s){m.className='m e';m.textContent='Kirish bekor qilindi yoki Google javob bermadi. Ilovaga qaytib, qayta urinib ko\'ring.';return;}
history.replaceState(null,'',location.pathname);
fetch('/api/auth/google/complete',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({id_token:t,state:s})})
.then(function(r){return r.json().then(function(j){return[r.ok,j]})}).then(function(a){if(a[0]&&a[1].ok){m.textContent='Tayyor! ARUMEDIATV ilovasiga qaytishingiz mumkin.';}else{m.className='m e';m.textContent=(a[1]&&a[1].error)||'Kirib bo\'lmadi';}})
.catch(function(){m.className='m e';m.textContent='Tarmoq xatosi — qayta urinib ko\'ring.';});})();</script></body></html>"#;
            let mut r = Response::from_html(page)?;
            r.headers_mut().set("Cache-Control", "no-store")?;
            r.headers_mut().set("Referrer-Policy", "no-referrer")?;
            Ok(r)
        }

        // Brauzer ID tokenni yuboradi: Google tekshiradi, `nonce` va `state` mos bo'lsa kirish tokeni tasdiqlanadi (ilova sessiyani status orqali oladi).
        (Method::Post, "/api/auth/google/complete") => {
            let mut req = req;
            let b: Value = req.json().await.unwrap_or(json!({}));
            let state = b["state"].as_str().unwrap_or("").trim().to_string();
            if state.len() != 32 || !state.chars().all(|c| c.is_ascii_hexdigit()) {
                return json_resp(&json!({"error": "Kirish so'rovi noto'g'ri"}), 400);
            }
            let res = turso_exec(env, "SELECT * FROM login_tokens WHERE token=?", vec![TursoArg::text(&state)]).await?;
            let Some(row) = first_row(&res) else {
                return json_resp(&json!({"error": "Kirish so'rovi topilmadi yoki muddati tugagan"}), 410);
            };
            if row["expires_at"].as_i64().unwrap_or(0) < now_ms() || row["status"].as_str() != Some("pending") {
                return json_resp(&json!({"error": "Kirish so'rovi muddati tugagan — ilovada qayta urinib ko'ring"}), 410);
            }
            let (sub, email, nonce) = match google_verify_claims(b["id_token"].as_str().unwrap_or("")).await {
                Ok(v) => v,
                Err(e) => return json_resp(&json!({"error": e}), 401),
            };
            if !nonce.is_empty() && nonce != state {
                return json_resp(&json!({"error": "Token bu kirish so'roviga tegishli emas"}), 401);
            }
            let user = google_user(env, &sub, &email).await?;
            let now = now_ms();
            if let Some((_, _)) = ban_state(&user, now) {
                let _ = turso_exec(env, "UPDATE login_tokens SET status='banned', user_id=? WHERE token=?",
                    vec![TursoArg::int(user["id"].as_i64().unwrap_or(0)), TursoArg::text(&state)]).await;
                return ok_nostore(json!({"ok": true}));
            }
            let login = json!({"device": row["device"], "platform": row["platform"], "app_version": row["app_version"]});
            create_session(env, &user, &login, &state).await?;
            ok_nostore(json!({"ok": true}))
        }

        // ── GOOGLE BILAN KIRISH: `{id_token, device, platform, app_version}` -> `{status, session, user}` ──
        (Method::Post, "/api/auth/google") => {
            let mut req = req;
            let b: Value = req.json().await.unwrap_or(json!({}));
            let (sub, email) = match google_verify(b["id_token"].as_str().unwrap_or("")).await {
                Ok(v) => v,
                Err(e) => return json_resp(&json!({"error": e}), 401),
            };
            let user = google_user(env, &sub, &email).await?;
            let now = now_ms();
            if let Some((until, reason)) = ban_state(&user, now) {
                return ok_nostore(json!({"status": "banned", "message": ban_message(until, &reason, now)}));
            }
            let session = create_session(env, &user, &b, "").await?;
            ok_nostore(json!({"status": "ok", "session": session, "user": user_public(origin, &user)}))
        }

        // ── 2-QADAM: Telegram START tugmasi bosildi ─────────────
        (Method::Post, "/api/telegram/webhook") => handle_tg_webhook(env, req).await,

        // ── Sozlash TO'G'RI ekanini tekshirish ──────────────────
        //
        // Kirish ishlamay qolsa BIRINCHI shu manzil ochiladi. U
        // ikkita savolga javob beradi:
        //   1. Bot tokeni Cloudflare'ga yuklanganmi va ISHLAYDIMI
        //      (Telegram'ning `getMe` javobi bilan tasdiqlanadi);
        //   2. Webhook ro'yxatdan o'tganmi.
        //
        // Sir ma'lumot chiqmaydi: bot tokeni ham, webhook siri ham
        // javobda YO'Q — faqat "bor/yo'q" belgisi va botning ochiq
        // nomi.
        (Method::Get, "/api/auth/telegram/health") => {
            ensure_webhook(env, origin).await;

            let token_ok = env.secret("TELEGRAM_BOT_TOKEN")
                .map(|t| !t.to_string().is_empty()).unwrap_or(false);

            let (bot_ok, bot_username) = match tg_api(env, "getMe", json!({})).await {
                Ok(me) => (true, me["username"].as_str().unwrap_or("").to_string()),
                Err(_) => (false, String::new()),
            };

            // ── WEBHOOK HOLATI TELEGRAMNING O'ZIDAN ──────────
            //
            // Ilgari bu yerda workerning O'Z yozuvi ko'rsatilardi
            // ("men qachondir qo'ygandim"). Bot almashganda o'sha
            // yozuv joyida turaverdi va tekshiruv
            // `webhook_registered: true` deb YOLG'ON aytdi —
            // holbuki yangi botda webhook umuman yo'q edi va bot
            // jim turardi.
            //
            // Endi HAQIQIY manba so'raladi: `getWebhookInfo`
            // Telegramning o'zida nima turganini aytadi.
            let (hook_url, hook_err, hook_pending) =
                match tg_api(env, "getWebhookInfo", json!({})).await {
                    Ok(w) => (
                        w["url"].as_str().unwrap_or("").to_string(),
                        w["last_error_message"].as_str().unwrap_or("").to_string(),
                        w["pending_update_count"].as_i64().unwrap_or(0),
                    ),
                    Err(_) => (String::new(), "getWebhookInfo xatosi".into(), 0),
                };

            let want_hook = format!("{origin}/api/telegram/webhook");
            let hook_ok = hook_url == want_hook;

            ok_nostore(json!({
                "bot_token_configured": token_ok,
                "bot_reachable": bot_ok,
                "bot_username": bot_username,
                "expected_bot": bot_username.clone(),
                // Telegram AYTGAN manzil (workerning taxmini emas).
                "webhook_registered": hook_ok,
                "webhook_url": hook_url,
                "webhook_expected": want_hook,
                "webhook_last_error": hook_err,
                "webhook_pending": hook_pending,
                "max_devices": MAX_SESSIONS_PER_USER,
                // Katta-kichik harf E'TIBORGA OLINMAYDI: Telegram
                // username'ni shunday tushunadi, ya'ni yozuvdagi
                // farq xato EMAS. Ilgari bu qat'iy `==` edi va
                // sog'liq tekshiruvi bekordan-bekorga "ishlamayapti"
                // deb turardi.
                // Webhook ham shartga KIRDI: usiz bot jim turadi,
                // lekin tekshiruv "hammasi joyida" derdi.
                "ok": token_ok && bot_ok && hook_ok
                    && !bot_username.is_empty(),
            }))
        }

        // ── Ilova ochilganda: sessiya hali kuchdami? ────────────
        (Method::Get, "/api/auth/me") => {
            match session_user(env, &bearer(&req)).await? {
                Some(u) => ok_nostore(json!({"user": user_public(origin, &u)})),
                // Sessiya o'chirilgan (masalan 5-qurilma kirgani uchun)
                // — ilova buni ko'rib foydalanuvchini chiqaradi.
                None => json_resp(&json!({"error": "unauthorized"}), 401),
            }
        }

        // ── USERNAME BAND EMASMI (yozayotganda tekshiriladi) ───
        //
        // Ilova har bir belgi qo'shilganda/olinganda shu manzilga
        // murojaat qiladi, shu sabab javob YENGIL: bitta indeksli
        // SELECT. Keshlanmaydi (`ok_nostore`) — aks holda band
        // bo'lib qolgan nom "bo'sh" bo'lib ko'rinib turardi.
        (Method::Get, "/api/auth/username-check") => {
            let Some(u) = session_user(env, &bearer(&req)).await? else {
                return json_resp(&json!({"error": "unauthorized"}), 401);
            };
            let url = req.url()?;
            let name = url.query_pairs().find(|(k, _)| k == "u")
                .map(|(_, v)| v.to_string()).unwrap_or_default();

            if let Some(why) = username_problem(&name) {
                return ok_nostore(json!({"valid": false, "available": false, "reason": why}));
            }
            let me = u["id"].as_i64().unwrap_or(0);
            let taken = username_taken(env, &name, me).await?;
            ok_nostore(json!({
                "valid": true,
                "available": !taken,
                "reason": if taken { "Bu username band" } else { "" },
            }))
        }

        // ── ISM VA USERNAME'NI SAQLASH ─────────────────────────
        //
        // Yangi hisob birinchi marta shu yerda to'ldiriladi.
        // Tekshiruv SERVERDA ham qaytariladi: ilovadagi tekshiruv
        // faqat qulaylik uchun, ishonch esa shu yerda.
        (Method::Post, "/api/auth/profile") => {
            let Some(u) = session_user(env, &bearer(&req)).await? else {
                return json_resp(&json!({"error": "unauthorized"}), 401);
            };
            let me = u["id"].as_i64().unwrap_or(0);
            let mut req = req;
            let b: Value = req.json().await.unwrap_or(json!({}));

            let first_name = b["first_name"].as_str().unwrap_or("").trim().to_string();
            let username = b["username"].as_str().unwrap_or("").trim().to_string();

            if first_name.is_empty() {
                return json_resp(&json!({"error": "Ism kiritilmadi"}), 400);
            }
            // ── ISM: 20 TA BELGI, ICHIDA ISTALGAN NARSA ───────
            //
            // TALAB: ismga emoji ham, istalgan belgi ham qo'yish
            // mumkin; uzunligi esa eng ko'pi 20 ta belgi.
            //
            // 20 TA BELGINI ILOVA SANAYDI, server emas. Sabab:
            // "belgi" degani ko'zga BITTA ko'ringan narsa, lekin
            // bitta emoji ichida bir nechta Unicode kodi bo'lishi
            // mumkin (masalan oila emojisi \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} — beshta).
            // Rustning `chars()` aynan Unicode kodlarini sanaydi,
            // ya'ni u yerda 20 deb chegaralasak, foydalanuvchi
            // ilovada 4 ta emoji yozganda ham "uzun" degan xato
            // chiqib qolardi.
            //
            // Shu sabab bu yerdagi chegara — faqat SUIISTE'MOLGA
            // qarshi keng chegara (bir necha kilobaytlik ism
            // bazaga tushmasin), haqiqiy 20 ta belgi qoidasi esa
            // ilovada (`AuthService.nameProblem`) qo'llanadi.
            if first_name.chars().count() > 160 {
                return json_resp(&json!({"error": "Ism juda uzun"}), 400);
            }
            if let Some(why) = username_problem(&username) {
                return json_resp(&json!({"error": why}), 400);
            }
            if username_taken(env, &username, me).await? {
                return json_resp(&json!({"error": "Bu username band"}), 409);
            }

            let res = turso_exec(env,
                "UPDATE users_db SET first_name=?,username=?,profile_done=1
                 WHERE id=? RETURNING *",
                vec![TursoArg::text(&first_name), TursoArg::text(&username),
                     TursoArg::int(me)]).await;

            let Ok(res) = res else {
                // Yagona indeks to'qnashuvi — ayni damda boshqa
                // kishi shu nomni olib ulgurgan.
                return json_resp(&json!({"error": "Bu username band"}), 409);
            };
            let Some(nu) = first_row(&res) else {
                return err500("Saqlab bo'lmadi");
            };

            ok_nostore(json!({"user": user_public(origin, &nu)}))
        }

        // ── HISOBNI BUTUNLAY O'CHIRISH ─────────────────────────
        //
        // Ilovada IKKI MARTA so'ralgandan keyin chaqiriladi.
        //
        // TARTIB: 1) B2'dagi profil rasmi, 2) sessiyalar,
        // 3) bir martalik tokenlar, 4) hisobning o'zi.
        //
        // NEGA AYNAN SHU TARTIBDA: bazadagi yozuv B2'dagi faylga
        // yagona havoladir. Avval hisobni o'chirsak va keyin fayl
        // o'chmay qolsa, uni endi HECH KIM topa olmaydi — fayl
        // omborda abadiy yotib, pul yeb turadi.
        //
        // Shu sabab rasm o'chishi TEKSHIRILADI: o'chmasa hisobga
        // umuman tegilmaydi va foydalanuvchi qaytadan urinishi
        // mumkin. (Fayl allaqachon yo'q bo'lsa — bu xato emas.)
        (Method::Post, "/api/auth/delete-account") => {
            let Some(u) = session_user(env, &bearer(&req)).await? else {
                return json_resp(&json!({"error": "unauthorized"}), 401);
            };
            let me = u["id"].as_i64().unwrap_or(0);
            if me == 0 {
                return err500("Hisob aniqlanmadi");
            }

            // ── PROFIL RASMI: URINAMIZ, LEKIN BLOKLAMAYMIZ ────
            //
            // TOPILGAN XATO (foydalanuvchi: "accountni umuman
            // o'chirib bo'lmayapti").
            //
            // Ilgari rasm o'chmasa BUTUN amal to'xtardi va 502
            // qaytardi. B2 bir zumga javob bermasa yoki kalit
            // muddati o'tsa, foydalanuvchi hisobini UMUMAN
            // o'chira olmasdi — bu esa eng yomon holat.
            //
            // Endi rasm o'chmasa ham hisob o'chadi, fayl nomi esa
            // `orphan_files` ga yoziladi. Ya'ni fayl "yo'qolib"
            // ketmaydi: uni keyin topib o'chirish mumkin.
            // Tarix kadrlari (`frame_<id>_*.jpg`): kanaldan o'chiriladi (Cloudflare chegarasi uchun eng yangi 5 tasi; qolganlari yetim qolishi mumkin).
            if let Ok(r) = turso_exec(env,
                "SELECT thumb_file FROM watch_history_db WHERE user_id=? AND thumb_file<>'' ORDER BY updated_at DESC LIMIT 5",
                vec![TursoArg::int(me)]).await {
                for row in rows_of(&r) {
                    if let Some(f) = row["thumb_file"].as_str().filter(|f| f.starts_with(&format!("frame_{me}_"))) {
                        vd::forget(env, f).await;
                    }
                }
            }
            let avatar = u["avatar_file"].as_str().unwrap_or("").to_string();
            let avatar_gone = avatar.is_empty()
                || b2_delete_checked(env, &avatar).await;

            // ── NIMA O'CHADI, NIMA QOLADI ─────────────────────
            //
            // TALAB (foydalanuvchi): "hisob o'chirilganda unga
            // tegishli va Turso'dagi statistikaga ta'sir
            // qilmaydigan ma'lumotlar tozalab tashlansin".
            //
            // O'CHADI — odamning O'ZIGA tegishli hamma narsa:
            // hisob, sessiyalar, kirish kodlari, tomosha tarixi,
            // sevimlilar va BAHOLAR.
            //
            // QOLADI — TARIXIY jamlanmalar: statistika chelaklari
            // (`stats_hourly` / `stats_daily`) hamda qism va
            // bo'limning `views_total` / `watch_ms_total`
            // hisoblagichlari. Ular "o'tgan kuni shuncha bo'lgan"
            // degan yozuv, ya'ni bir odam ketgani bilan o'tmish
            // o'zgarmasligi kerak.
            //
            // TUZATILADI — HOZIRGI holatni sanaydigan raqamlar:
            // `season_db.fav_count` (nechta odamning sevimlisida
            // turibdi) va reyting (`rating_sum` / `rating_count`).
            //
            // NEGA BAHO HAM O'CHADI: bir odam hisobini 3-4 marta
            // o'chirib, har safar yangi hisobdan baho bersa
            // reyting soxtalashadi (foydalanuvchi topgan xato).
            let mine = turso_many(env, &[
                ("SELECT anime_id,season_id,stars FROM ratings_db WHERE user_id=?",
                 vec![TursoArg::int(me)]),
                ("SELECT anime_id,season_id FROM favorites_db WHERE user_id=?",
                 vec![TursoArg::int(me)]),
            ]).await?;

            let rows_of = |res: &Value| -> Vec<Value> {
                let cols = res["cols"].as_array().cloned().unwrap_or_default();
                res["rows"].as_array().cloned().unwrap_or_default().iter()
                    .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
                    .collect()
            };

            // Bo'lim bo'yicha jamlanadi: bitta odam bitta bo'limga
            // bitta baho va bitta sevimli qo'ya oladi, lekin
            // yozuvlar bo'lim bo'yicha guruhlansa yozuv soni ham
            // kamayadi.
            let mut fix: std::collections::HashMap<(i64, i64), (i64, i64, i64)> =
                std::collections::HashMap::new();
            let empty = json!({});
            for r in rows_of(mine.first().unwrap_or(&empty)) {
                let k = (r["anime_id"].as_i64().unwrap_or(0), r["season_id"].as_i64().unwrap_or(0));
                let e = fix.entry(k).or_insert((0, 0, 0));
                e.0 -= r["stars"].as_i64().unwrap_or(0);
                e.1 -= 1;
            }
            for r in rows_of(mine.get(1).unwrap_or(&empty)) {
                let k = (r["anime_id"].as_i64().unwrap_or(0), r["season_id"].as_i64().unwrap_or(0));
                fix.entry(k).or_insert((0, 0, 0)).2 -= 1;
            }

            let mut stmts: Vec<(&str, Vec<TursoArg>)> = Vec::new();
            for ((aid, sid), (rsum, rcount, fav)) in &fix {
                stmts.push((
                    "UPDATE season_db SET
                        rating_sum = MAX(rating_sum + ?, 0),
                        rating_count = MAX(rating_count + ?, 0),
                        fav_count = MAX(fav_count + ?, 0)
                      WHERE anime_id=? AND season_id=?",
                    vec![
                        TursoArg::int(*rsum), TursoArg::int(*rcount), TursoArg::int(*fav),
                        TursoArg::int(*aid), TursoArg::int(*sid),
                    ],
                ));
            }
            for sql in [
                "DELETE FROM ratings_db WHERE user_id=?",
                "DELETE FROM favorites_db WHERE user_id=?",
                "DELETE FROM watch_history_db WHERE user_id=?",
                "DELETE FROM sync_batches WHERE user_id=?",
                "DELETE FROM payments_db WHERE user_id=?",
                "DELETE FROM subs_db WHERE user_id=?",
                "DELETE FROM billing_log WHERE user_id=?",
                "DELETE FROM pack_subs WHERE user_id=?",
            ] {
                stmts.push((sql, vec![TursoArg::int(me)]));
            }
            // Emoji/GIF/stiker to'plamlari hisob o'chirilganda QOLADI
            // (foydalanuvchi talabi): boshqalar ularni ishlatib turadi.
            // Faqat shu odamning obunalari o'chadi (yuqorida).
            // ── IKKI BOSQICH: BIRINCHISI YIQILSA HAM HISOB O'CHADI ──
            //
            // Turso quvurida bitta buyruq yiqilsa BUTUN quvur
            // to'xtaydi. Agar hisoblagichlarni tuzatish yiqilsa
            // (masalan bo'lim allaqachon o'chirilgan bo'lsa),
            // hisobning O'ZI ham o'chmay qolardi — foydalanuvchi
            // esa hisobidan abadiy qutula olmasdi.
            //
            // Shu sabab: 1) tuzatish va shaxsiy yozuvlar —
            // XOHISHGA KO'RA (xatosi yutiladi); 2) hisobning
            // o'zi — MAJBURIY.
            let _ = turso_batch(env, &stmts).await;

            let must: Vec<(&str, Vec<TursoArg>)> = [
                "DELETE FROM sessions_db WHERE user_id=?",
                "DELETE FROM login_tokens WHERE user_id=?",
                "DELETE FROM users_db WHERE id=?",
            ].iter().map(|sql| (*sql, vec![TursoArg::int(me)])).collect();
            if let Err(e) = turso_batch(env, &must).await {
                return json_resp(&json!({
                    "error": format!("Hisobni o'chirib bo'lmadi: {e}")
                }), 500);
            }

            ok_nostore(json!({"success": true, "orphan_avatar": !avatar_gone}))
        }

        // ── PROFIL RASMINI ALMASHTIRISH ────────────────────────
        //
        // Ilova rasmni B2'ga O'ZI yuklaydi (`/api/upload-token`
        // bilan, anime rasmlari qanday yuklansa shunday), keyin
        // shu yerga faqat FAYL NOMINI yuboradi.
        //
        // Bu yerda ikki ish bo'ladi:
        //   1. eski rasm B2'dan BUTUNLAY o'chiriladi — foydalanuvchi
        //      rasmni necha marta almashtirsa ham ombor to'lib
        //      ketmaydi;
        //   2. yangi nom `users_db.avatar_file` ga yoziladi.
        //
        // Nom qolipi `valid_avatar_file` bilan tekshiriladi, ya'ni
        // hech kim boshqa birovning (yoki anime) faylini o'z
        // profiliga bog'lab, keyin uni o'chirtira olmaydi.
        (Method::Post, "/api/auth/avatar") => {
            let Some(u) = session_user(env, &bearer(&req)).await? else {
                return json_resp(&json!({"error": "unauthorized"}), 401);
            };
            let uid = u["id"].as_i64().unwrap_or(0);
            let mut req = req;
            let b: Value = req.json().await.unwrap_or(json!({}));
            let file = b["file"].as_str().unwrap_or("").to_string();
            if !valid_avatar_file(&file, uid) {
                return json_resp(&json!({"error": "fayl nomi noto'g'ri"}), 400);
            }

            // Eskisi — YANGISINI yozishdan oldin olinadi.
            let old_file = u["avatar_file"].as_str().unwrap_or("").to_string();

            let res = turso_exec(env,
                "UPDATE users_db SET avatar_file=? WHERE id=? RETURNING *",
                vec![TursoArg::text(&file), TursoArg::int(uid)]).await?;
            let Some(nu) = first_row(&res) else {
                return err500("Rasmni saqlab bo'lmadi");
            };

            // Eski fayl faqat YANGISI saqlangandan keyin o'chiriladi:
            // saqlash yiqilsa foydalanuvchi rasmsiz qolib ketmaydi.
            if !old_file.is_empty() && old_file != file {
                b2_delete(env, &old_file).await;
            }

            ok_nostore(json!({"user": user_public(origin, &nu)}))
        }

        (Method::Post, "/api/auth/logout") => {
            let t = bearer(&req);
            SESSION_MEMO.with(|m| { m.borrow_mut().remove(&t); });
            if !t.is_empty() {
                // Xesh VA eski ochiq ko'rinish — ikkovi ham o'chiriladi:
                // hali xeshga o'tmagan qator ham chiqib ketsin.
                let _ = turso_exec(env,
                    "DELETE FROM sessions_db WHERE session_token IN (?, ?)",
                    vec![TursoArg::text(&token_hash(&t)), TursoArg::text(&t)]).await;
            }
            ok_nostore(json!({"success": true}))
        }

        // ── Sessiyalar jurnali: qaysi qurilma, qaysi API ────────
        (Method::Get, "/api/auth/sessions") => {
            let t = bearer(&req);
            let Some(u) = session_user(env, &t).await? else {
                return json_resp(&json!({"error": "unauthorized"}), 401);
            };
            let res = turso_exec(env,
                "SELECT * FROM sessions_db WHERE user_id=? ORDER BY last_seen_at DESC",
                vec![TursoArg::int(u["id"].as_i64().unwrap_or(0))]).await?;
            let cols = res["cols"].as_array().cloned().unwrap_or_default();
            let rows = res["rows"].as_array().cloned().unwrap_or_default();
            let items: Vec<Value> = rows.iter().map(|r| {
                let mut o = row_to_obj(&cols, r.as_array().unwrap_or(&vec![]));
                if let Some(m) = o.as_object_mut() {
                    // Sessiya tokeni javobga CHIQMAYDI — faqat "shu
                    // qurilmami?" belgisiga aylantiriladi.
                    // Bazadagi qiymat — XESH, shu sabab solishtirishdan
                    // oldin bearer ham xeshlanadi. Eski (xeshlanmagan)
                    // qator uchun xom token bilan ham solishtiriladi.
                    let th = token_hash(&t);
                    let is_current = m.get("session_token")
                        .and_then(|v| v.as_str())
                        .map(|s| s == th || s == t)
                        .unwrap_or(false);
                    m.remove("session_token");
                    m.insert("current".into(), json!(is_current));
                }
                o
            }).collect();
            ok_nostore(json!({"sessions": items, "max_devices": MAX_SESSIONS_PER_USER}))
        }

        _ => {
            // DELETE /api/auth/sessions/:id — o'z qurilmasini chiqarish
            if method == Method::Delete {
                if let Some(ids) = path.strip_prefix("/api/auth/sessions/") {
                    if let Ok(sid) = ids.parse::<i64>() {
                        let Some(u) = session_user(env, &bearer(&req)).await? else {
                            return json_resp(&json!({"error": "unauthorized"}), 401);
                        };
                        let _ = turso_exec(env,
                            "DELETE FROM sessions_db WHERE id=? AND user_id=?",
                            vec![TursoArg::int(sid),
                                 TursoArg::int(u["id"].as_i64().unwrap_or(0))]).await;
                        return ok_nostore(json!({"success": true}));
                    }
                }
            }
            err404("Not found")
        }
    }
}

// ══════════════════════════════════════════════════════════════
//  FAQAT ILOVAGA JAVOB BERAMIZ
// ══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi):
//   * "Workerni faqat ilovaga javob beradigan qil, tashqi
//      so'rovlar rad etilsin va hujumlarga chidamli qil";
//   * "admin panelga versiya raqam yozadigan bo'lim qo'sh ...
//      Worker shu va shundan katta versiyalarda ishlaydi";
//   * "APP_KEY nimaga kerak? ... busiz ishlaydigan qilish kerak,
//      ya'ni worker ilovaning haqiqiyligini tekshirishi kerak".
//
// ── NEGA KALIT EMAS, IMZO ───────────────────────────────────
//
// Foydalanuvchi haq edi. APK'ga qo'yilgan sir — shunchaki APK
// ichidagi matn: uni ochib o'qish mumkin va u hech narsani
// ISBOTLAMAYDI.
//
// Imzo sertifikati esa boshqacha: uni ilova o'zi tanlamaydi,
// TIZIM beradi. Kimdir ilovani o'zgartirib qayta yig'sa, uni
// O'Z kaliti bilan imzolashga majbur — bizning kalitimiz unda
// yo'q. Natijada hash boshqacha chiqadi va bu yerda rad
// etiladi. Ustiga GitHub Secrets ham, APK'ni qayta yig'ish ham
// kerak emas: hash admin panelidan bir bosishda qo'yiladi.
//
// ── IKKI SARLAVHA ───────────────────────────────────────────
//
//   `X-App-Sig`     — APK imzosining SHA-256 hash'i (base64).
//   `X-App-Version` — ilova versiyasi (`0.0.9+230`).
//
// ── ROSTINI AYTISH KERAK ────────────────────────────────────
//
// Hash'ning O'ZINI APK'dan o'qib, so'rovni qo'lda yasash
// mumkin. Ya'ni bu:
//   * O'ZGARTIRILGAN ILOVANI to'xtatadi — asosiy maqsad shu;
//   * brauzer, qidiruv botlari va oddiy skriptlarni to'xtatadi
//     (so'rovlarning aksariyati);
//   * maqsadli hujumchini to'xtatmaydi.
// Mutlaq yechim (Play Integrity) Play Store'ni talab qiladi,
// bu ilova esa APK bo'lib tarqatiladi. Haqiqiy himoya baribir
// sessiya tekshiruvi, admin huquqlari va so'rov chegarasida.
//
// ── XAVFSIZ ODATIY HOLAT ────────────────────────────────────
//
// Kutilgan hash SOZLANMAGAN bo'lsa tekshiruv umuman ishlamaydi.
// Aks holda uni qo'yishni unutish butun ilovani o'chirib
// qo'yardi — tuzatib bo'lmaydigan holat, chunki eski ilovalar
// ham kira olmay qolardi.

/// Bu yo'lga ilova tekshiruvi shartmi.
fn needs_app_check(path: &str) -> bool {
    // Telegram webhook — Telegram serveridan keladi, unda bizning
    // kalitimiz yo'q. U o'z siri bilan himoyalangan.
    if path.starts_with("/api/telegram/") {
        return false;
    }
    // Google brauzer kirishi: sahifani va natijani BRAUZER yuboradi (ilova imzosi yo'q). Himoya: bir martalik token (`state`) + Google ID token
    // (imzoni Google tekshiradi, `aud`/`nonce` solishtiriladi).
    if path == "/api/auth/google/cb" || path == "/api/auth/google/complete" {
        return false;
    }
    // ── TO'LOV WEBHOOK'I ─────────────────────────────────────
    //
    // TOPILGAN XATO: ilova imzosi tekshiruvi yoqilganda bu yo'l
    // 403 qaytarardi va webhook HECH QACHON ishlamasdi.
    //
    // Sabab: uni tezcheck.uz SERVERI chaqiradi, ilova emas. Unda
    // APK imzosi yo'q va hech qachon bo'lmaydi — xuddi Telegram
    // webhook'idagi kabi.
    //
    // Himoyasiz qolmaydi: haqiqiyligini HMAC-SHA256 IMZOSI
    // tasdiqlaydi (`billing_webhook` izohiga qarang), va u APK
    // imzosidan kuchliroq — APK imzosining hash'ini ilovani
    // ochgan har kim topa oladi, webhook sirini esa faqat biz va
    // tezcheck.uz bilamiz.
    if path == "/api/billing/webhook" {
        return false;
    }
    // Ommaviy Android APK (`appapk.rs`): ilovasi yo'q foydalanuvchi yuklab oladi (imzo yo'q); `register` — ENCODE_TOKEN bilan.
    if path.starts_with("/api/app/apk") {
        return false;
    }
    // Mini App kirishi: imzoni Telegram `initData` o'zi isbotlaydi
    // (`tma.rs`). Keyingi so'rovlar `X-Tma` tokeni bilan keladi.
    if path == "/api/tma/auth" {
        return false;
    }
    // ── AVTO-KODLASH (GitHub Actions) ────────────────────────
    //
    // Ularni ilova emas, GitHub Actions chaqiradi — APK imzosi yo'q.
    // O'z maxfiy kaliti (`ENCODE_TOKEN`, `encode_token_ok`) bilan
    // himoyalangan. Ilova chaqiradiganlari (`queue`, `status`) esa
    // tekshiruvdan o'tadi.
    if matches!(path, "/api/encode/peek" | "/api/encode/claim" | "/api/encode/heartbeat" | "/api/encode/release"
        | "/api/encode/quality" | "/api/encode/finish" | "/api/encode/push" | "/api/encode/meta" | "/api/encode/ulock" | "/api/encode/committed" | "/api/encode/origin" | "/api/encode/refresh" | "/api/encode/collage" | "/api/encode/uptest" | "/api/encode/repost" | "/api/encode/prioritize"
        | "/api/frames/claim" | "/api/frames/fail" | "/api/pdel/state" | "/api/pdel/report"
        | "/api/tgdl/claim" | "/api/tgdl/report" | "/api/tgdl/deliver" | "/api/tgdl/accounts" | "/api/tgdl/progress"
        | "/api/post/claim" | "/api/post/check" | "/api/post/finish" | "/api/post/progress"
        | "/api/tr/claim" | "/api/tr/peek" | "/api/tr/check" | "/api/tr/finish" | "/api/tr/progress"
        | "/api/cmp/claim" | "/api/cmp/peek" | "/api/cmp/check" | "/api/cmp/finish" | "/api/cmp/progress"
        | "/api/drive/claim" | "/api/drive/peek" | "/api/drive/check" | "/api/drive/finish" | "/api/drive/progress"
        | "/api/drive/oauth" | "/api/drive/diag" | "/api/drive/linked"
        | "/api/dub/claim" | "/api/dub/peek" | "/api/dub/check" | "/api/dub/finish" | "/api/dub/progress" | "/api/dub/state" | "/api/dub/stage"
        | "/api/anibla/claim" | "/api/anibla/diag" | "/api/anibla/probe" | "/api/anibla/progress" | "/api/anibla/done" | "/api/anibla/kick" | "/api/anibla/lease"
        | "/api/session/poll" | "/api/session/report"
        | "/api/encode/r2put" | "/api/encode/r2ready" | "/api/encode/qdiag" | "/api/encode/cancel" | "/api/encode/queue" | "/api/encode/translate" | "/api/vd/mig/enqueue" | "/api/vd/mig/claim" | "/api/vd/mig/fail" | "/api/vd/init" | "/api/vd/put" | "/api/vd/finish" | "/api/vd/peek" | "/api/vd/verify" | "/api/vd/wipe" | "/api/vd/move_channel" | "/api/vd/jobstep" | "/api/vd/channel" | "/api/vd/forget" | "/api/vd/selftest" | "/api/vd/dl" | "/api/vd/claim" | "/api/vd/read" | "/api/vd/chunkdone" | "/api/vd/done" | "/api/vd/fail" | "/api/r2/claim" | "/api/r2/beat" | "/api/r2/fail" | "/api/r2/done" | "/api/r2/diag" | "/api/r2/dmsg" | "/api/r2/peek" | "/api/r2/put" | "/api/r2/ready" | "/api/r2/part" | "/api/r2/get" | "/api/r2/cool")
    {
        return false;
    }
    // To'plamlar navbati ham xuddi shu Actions run'ida ishlaydi va shu kalit
    // bilan himoyalangan (`packs::route`, `encode_token_ok`).
    if path.starts_with("/api/packs/job/") || path.starts_with("/api/emojifont/job/") || path == "/api/video/assets" {
        return false;
    }
    // Agent boshqaruv nuqtasi (`bridge.rs`): o'z maxfiy kaliti (`X-Encode-Token`) bilan himoyalangan,
    // APK imzosi yo'q — shu sabab imzo darvozasidan ozod.
    if path == "/api/bridge" {
        return false;
    }
    if path == "/api/vd/prefetch" {
        return false;
    }
    // ── VIDEO VA RASM YO'LLARI ENDI OCHIQ EMAS ───────────────
    //
    // TALAB (foydalanuvchi): "worker faqat yangi xavfsiz ilovaga
    // javob bersin va tashqaridan hech kim hech narsa so'ray
    // olmasin".
    //
    // Ilgari bu yo'llar (`/api/image/`, `/api/avatar/`,
    // `/api/media/`, `/api/play`, `/api/warm`) ro'yxatdan OZOD
    // edi. Sabab texnik edi: bu so'rovlarni Flutter emas, Rust
    // yadrosi yuboradi va u imzo yasay olmasdi. Oqibati: eski
    // (imzosiz) ilovada ham video bemalol ochilaverardi.
    //
    // Endi yadro ham imzolaydi (`rust/src/video_cache.rs` dagi
    // `signed()` va `crate::sign_v2`), shu sabab ozodlik kerak
    // emas va u OLIB TASHLANDI.
    //
    // DIQQAT: yadro va ilova AYNAN bir xil kalit bilan
    // yig'ilishi shart. Aks holda video ham, posterlar ham
    // ochilmay qoladi. Zudlik bilan qaytarish yo'li:
    // `wrangler secret delete APP_SIGN_SECRET` — o'shanda
    // tekshiruv butunlay o'chadi.
    // Qolgan HAMMA `/api/` so'rovi ilovadan kelishi kerak.
    path.starts_with("/api/")
}

/// `0.0.9+230` yoki `0.0.9` ni solishtirsa bo'ladigan songa
/// aylantiradi.
///
/// TALAB (foydalanuvchi): "versiya raqamini yozaman 0.0.9+9 yoki
/// 0.0.9 qilib yozaman".
///
/// Ikkala ko'rinish ham qabul qilinadi. Hisob:
///   `major*1_000_000_000 + minor*1_000_000 + patch*1000 + build`
/// Bo'lak yo'q bo'lsa 0 deb olinadi, ya'ni `0.0.9` = `0.0.9+0`
/// va u `0.0.9+9` dan KICHIK — eng past chegara `0.0.9` deb
/// qo'yilsa, `0.0.9+9` ham o'tadi.
fn version_rank(v: &str) -> i64 {
    let v = v.trim();
    if v.is_empty() {
        return -1;
    }
    let (ver, build) = match v.split_once('+') {
        Some((a, b)) => (a, b.trim().parse::<i64>().unwrap_or(0)),
        None => (v, 0),
    };
    let mut parts = ver.split('.');
    let num = |p: Option<&str>| -> i64 {
        p.and_then(|x| x.trim().parse::<i64>().ok()).unwrap_or(0)
    };
    let major = num(parts.next());
    let minor = num(parts.next());
    let patch = num(parts.next());
    major * 1_000_000_000 + minor * 1_000_000 + patch * 1000 + build.clamp(0, 999)
}

// ── ENG PAST VERSIYA IZOLYAT XOTIRASIDA ─────────────────────
//
// TOPILGAN XATO (foydalanuvchi: "pleyer va yozishmadagi video
// judayam sekin ochilyapti").
//
// Ilovadan kelgan HAR BIR so'rov (jumladan yadroning videoni
// isitish, kadr va yuklab olish uchun yuboradigan o'nlab oraliq
// so'rovlari) `app_min_version` ni Turso bazasidan o'qirdi — ya'ni
// har bir so'rovga yana bitta tarmoq borib-kelishi qo'shilardi.
//
// Qiymat juda kam o'zgaradi (admin qo'lda qo'yadi), shu sabab u
// izolyat xotirasida 60 soniya saqlanadi. Admin o'zgartirsa shu
// izolyatdagi nusxa darhol tozalanadi, boshqalarida esa ko'pi
// bilan bir daqiqada yangilanadi.
const MIN_VERSION_TTL_MS: i64 = 60_000;

thread_local! {
    static MIN_VERSION_CACHE: std::cell::RefCell<Option<(i64, Option<String>)>> =
        const { std::cell::RefCell::new(None) };
}

async fn min_version_cached(env: &Env) -> Option<String> {
    let now = now_ms();
    let hit = MIN_VERSION_CACHE.with(|c| {
        c.borrow()
            .as_ref()
            .filter(|(at, _)| now - *at < MIN_VERSION_TTL_MS)
            .map(|(_, v)| v.clone())
    });
    if let Some(v) = hit {
        return v;
    }
    let v = config_get(env, "app_min_version").await;
    MIN_VERSION_CACHE.with(|c| *c.borrow_mut() = Some((now, v.clone())));
    v
}

/// Imzo shuncha soniyadan eski bo'lsa qabul qilinmaydi.
///
/// 120 soniya — telefon soati bir oz og'ishiga va sekin tarmoqqa
/// yetadigan, lekin nusxa ko'chirilgan sarlavhani uzoq ishlatishga
/// imkon bermaydigan oraliq.
const APP_SIG_SKEW_SECS: i64 = 120;

/// `X-App-Sig: v2.<vaqt>.<hex>` ni tekshiradi.
///
/// Imzolanadigan matn: `"<vaqt>.<METOD>.<yo'l>"`.
fn verify_app_sig(secret: &str, got: &str, method: &str, path: &str) -> bool {
    let mut parts = got.split('.');
    if parts.next() != Some("v2") {
        return false;
    }
    let (Some(ts), Some(mac)) = (parts.next(), parts.next()) else {
        return false;
    };
    // Ortiqcha bo'lak bo'lsa — yaroqsiz.
    if parts.next().is_some() {
        return false;
    }
    let Ok(ts_num) = ts.parse::<i64>() else {
        return false;
    };
    if (now_ms() / 1000 - ts_num).abs() > APP_SIG_SKEW_SECS {
        return false;
    }

    let Ok(mut h) = <hmac::Hmac<sha2::Sha256> as hmac::KeyInit>::new_from_slice(secret.as_bytes())
    else {
        return false;
    };
    hmac::Mac::update(&mut h, format!("{ts}.{}.{path}", method.to_uppercase()).as_bytes());
    let want = hex_of(&hmac::Mac::finalize(h).into_bytes());
    // Uzunligi bir xil bo'lsa — belgi-belgi solishtirish.
    want.len() == mac.len() && want.eq_ignore_ascii_case(mac)
}

/// `/api/play/...` va `/api/media/...` uchun manzildagi tokenni
/// tekshiradi.
///
/// ── NEGA PLEYER UCHUN ALOHIDA YO'L ──────────────────────────
///
/// TOPILGAN XATO: bu manzilni bizning kodimiz emas, ExoPlayer'ning
/// o'zi ochadi (`VideoPlayerController.networkUrl`). Unga sarlavha
/// qo'shib bo'lmaydi — ya'ni yo'l yopilgach video butunlay
/// ishlamay qoldi.
///
/// Sarlavha o'rniga manzilning o'zida token keladi:
///
///     /api/play/<fayl>?t=<muddat>.<hex HMAC>
///     imzolanadigan matn: "play.<yo'l>.<muddat>"
///
/// Oddiy imzo bu yerda yaramaydi: u 2 daqiqada o'ladi, ijro esa
/// soatlab davom etadi va ExoPlayer butun davomida oraliq
/// so'rovlar yuboradi.
///
/// Token AYNAN SHU faylga bog'langan va muddati bor. Uni yasash
/// uchun kalit kerak — begona dastur o'zi yasay olmaydi.
fn verify_play_token(secret: &str, token: &str, path: &str) -> bool {
    let Some((exp, mac)) = token.split_once('.') else {
        return false;
    };
    let Ok(exp_num) = exp.parse::<i64>() else {
        return false;
    };
    if now_ms() / 1000 > exp_num {
        return false;
    }
    let Ok(mut h) = <hmac::Hmac<sha2::Sha256> as hmac::KeyInit>::new_from_slice(secret.as_bytes())
    else {
        return false;
    };
    hmac::Mac::update(&mut h, format!("play.{path}.{exp}").as_bytes());
    let want = hex_of(&hmac::Mac::finalize(h).into_bytes());
    want.len() == mac.len() && want.eq_ignore_ascii_case(mac)
}

// ── SESSIYALI SO'ROVLARDA `X-App-Sig` KERAK EMAS (2026-12-04) ──
//
// TOPILGAN ZAIFLIK: `APP_SIGN_SECRET` APK ichidagi `.so` ga qo'yiladi va faqat XOR
// niqob bilan yashirilgan; niqob formulasi ochiq kodda — bir necha qatorlik
// skript bilan `.so` dan sir to'liq tiklandi (amalda sinalgan). Ya'ni `X-App-Sig`
// "so'rov HAQIQIY ILOVADAN" deb ISBOTLAMAYDI: APK'ni olgan har kim shu imzoni
// yasay oladi. Sirni sessiya tokeni bilan birga imzolash ham foyda bermaydi: sir
// ochiq bo'lgach "sir + boshqa narsa" faqat sirning o'zicha kuchli.
//
// QAROR: kirgan foydalanuvchi uchun `Authorization: Bearer <sessiya>` allaqachon
// yetarli (256 bit tasodifiy, TLS orqali, bazada faqat xeshi, istalgan payt
// bekor qilinadi) — handlerlar uni `session_user` bilan tekshiradi. Shu yo'llarda
// `X-App-Sig` endi talab qilinmaydi. Versiya tekshiruvi (`X-App-Version`) qoladi.
//
// `X-App-Sig` faqat SESSIYASIZ bo'lishi mumkin yo'llar (ro'yxat, rasm, kirish...)
// uchun qoladi — bu KUCHLI himoya EMAS (sir chiqarib olinadi); ularning haqiqiy
// himoyasi Cloudflare tomonida: Bot Fight Mode va Rate Limiting (KEYINGI_VAZIFA.md).
// Ro'yxat xato bo'lsa ham xavfsiz: sessiyasiz yo'l ro'yxatda bo'lmasa, soxta
// Bearer bilan faqat shu zaif imzo tekshiruvi aylanib o'tiladi.
// DIQQAT: bu ro'yxat ilovadagi `AnonPaths` (`Http.kt`) bilan BIR XIL bo'lishi shart.
const ANON_CAPABLE_PREFIXES: &[&str] = &[
    "/api/auth/", "/api/tg/config", "/api/anime", "/api/seasons", "/api/epizods/",
    "/api/translators", "/api/image/", "/api/avatar/", "/api/media/", "/api/play/",
    "/api/warm/", "/api/vd/img", "/api/channels", "/api/stats", "/api/comments",
    "/api/live/", "/api/packs/", "/api/emojifont",
];

/// Sessiyasiz ham ochiladigan yo'lmi (bunda `Authorization` `X-App-Sig` o'rnini bosmaydi).
fn anon_capable_path(path: &str) -> bool {
    ANON_CAPABLE_PREFIXES.iter().any(|p| path.starts_with(p))
}

/// So'rovni o'tkazamizmi. `None` — o'tadi, `Some(resp)` — rad.
async fn app_gate(req: &Request, env: &Env, path: &str) -> Option<Response> {
    if !needs_app_check(path) {
        return None;
    }
    // Telegram Mini App (`tma.rs`): Telegram imzosi bilan berilgan token.
    // Versiya tekshiruvi unga tegishli emas (sahifa doim eng yangisi).
    if tma::request_ok(req, env) {
        return None;
    }
    let head = |k: &str| -> String {
        req.headers().get(k).ok().flatten().unwrap_or_default()
    };

    // ── 1. SO'ROV IMZOSI ─────────────────────────────────────
    //
    // ── NEGA ESKI USUL YETARLI EMAS EDI ────────────────────
    //
    // Ilgari `X-App-Sig` da APK sertifikatining hash'i turardi va
    // u O'ZGARMAS satr edi. Ikkita jiddiy kamchilik:
    //
    //   1. U SIR EMAS. Hash — ochiq ma'lumot: APK'ni ochgan har
    //      kim uni hisoblab oladi, admin oynasida ham ko'rinadi.
    //   2. U O'ZGARMAYDI. Bir marta nusxa ko'chirilgach abadiy
    //      ishlaydi — istalgan skriptga qo'yib yuborish kifoya.
    //
    // (Bu nazariy gap emas: tirik serverda sinab ko'rilganda
    // skrinshotdan ko'chirilgan hash bemalol o'tdi.)
    //
    // ── YANGI USUL ──────────────────────────────────────────
    //
    //   X-App-Sig: v2.<vaqt>.<hex HMAC-SHA256>
    //   imzolanadigan matn: "<vaqt>.<METOD>.<yo'l>"
    //   kalit: `APP_SIGN_SECRET` — ilova va server IKKALASI
    //          biladigan sir.
    //
    // Nima o'zgaradi:
    //   * nusxa ko'chirilgan sarlavha 2 DAQIQADAN keyin o'lik
    //     (vaqt tamg'asi tekshiriladi);
    //   * bitta yo'l uchun olingan imzo BOSHQA yo'lga yaramaydi
    //     (metod va yo'l imzo ichida);
    //   * sir ilovada Rust yadrosida (native `.so`) turadi —
    //     uni chiqarib olish Dart satridan ko'chirishdan ancha
    //     qiyin.
    //
    // ── SIR QO'YILMAGAN BO'LSA ──────────────────────────────
    //
    // Eski qoida (`app_config` dagi hash) ishlaydi. Bu ATAYLAB:
    // sir qo'yilishidan OLDIN deploy qilinsa, ilova uzilib
    // qolmasligi kerak. Sir qo'yilgan zahoti tekshiruv QAT'IY
    // bo'ladi va eski imzo umuman qabul qilinmaydi.
    // ── FAQAT YANGI USUL ─────────────────────────────────────
    //
    // TALAB (foydalanuvchi): "faqat yangi APK'lar ishlaydigan qil".
    //
    // O'tish davri tugadi. Sir qo'yilgan bo'lsa — SO'ROV FAQAT
    // `v2.<vaqt>.<HMAC>` imzosi bilan o'tadi. Eski o'zgarmas hash
    // endi umuman qabul qilinmaydi.
    //
    // MUHIM OQIBAT: admin oynasidagi "Shu ilovaga ishonish"
    // tugmasi endi bu eshikka TA'SIR QILMAYDI. Ilgari u imzolar
    // ro'yxatini to'ldirib, eski APK'larni qayta o'tkazardi.
    // Endi ro'yxat to'ldirilgani bilan eski APK baribir 403
    // oladi — chunki uning imzosi `v2` emas.
    //
    // ── SIR QO'YILMAGAN BO'LSA ──────────────────────────────
    //
    // Eski qoida ishlaydi. Bu ataylab: sir tasodifan o'chib
    // ketsa yoki hali qo'yilmagan bo'lsa, ilova butunlay
    // ishlamay qolgandan ko'ra eski yo'l bilan ishlagani
    // yaxshiroq.
    let secret = env
        .secret("APP_SIGN_SECRET")
        .map(|s| s.to_string().trim().to_string())
        .unwrap_or_default();
    let got = head("X-App-Sig");

    // ── MANZILDAGI TOKEN ────────────────────────────────────
    //
    // Ba'zi manzillarni ilova emas, ANDROID'NING O'ZI ochadi va
    // ularga sarlavha qo'shib bo'lmaydi:
    //
    //   `/api/play/`   — ExoPlayer (video oqimi);
    //   `/api/media/`  — yozishmadagi video;
    //   `/api/image/`  — admin oynasidagi `Image.network` ko'rinishi;
    //   `/api/avatar/` — xuddi shunday.
    //
    // Ular uchun ruxsat manzilning o'zida keladi
    // (`verify_play_token` izohiga qarang).
    //
    // MUHIM: token bo'lmasa DARHOL rad etilmaydi — pastdagi
    // odatdagi sarlavha tekshiruviga o'tiladi. Chunki aynan shu
    // yo'llarni Rust yadrosi ham so'raydi va u SARLAVHA bilan
    // keladi. Ikkala yo'l ham ochiq bo'lishi shart.
    if !secret.is_empty()
        && (path.starts_with("/api/play/")
            || path.starts_with("/api/media/")
            || path.starts_with("/api/image/")
            || path.starts_with("/api/avatar/"))
    {
        let token = req
            .url()
            .ok()
            .and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "t")
                    .map(|(_, v)| v.to_string())
            })
            .unwrap_or_default();
        if !token.is_empty() && verify_play_token(&secret, &token, path) {
            return None;
        }
    }

    // Sessiyali yo'l: `Authorization` bor — imzo talab qilinmaydi (handler `session_user` bilan tekshiradi).
    let session_path = !anon_capable_path(path) && !bearer(req).is_empty();
    if session_path {
        // imzo tekshirilmaydi; pastda faqat versiya
    } else if !secret.is_empty() {
        if !verify_app_sig(&secret, &got, req.method().to_string().as_str(), path) {
            return Some(
                json_resp(&json!({"error": "forbidden"}), 403)
                    .unwrap_or_else(|_| Response::empty().unwrap()),
            );
        }
    } else if let Some(want) = config_get(env, "app_sig").await {
        let ok = !got.is_empty() && want.split(',').any(|w| w.trim() == got);
        if !ok {
            return Some(
                json_resp(&json!({"error": "forbidden"}), 403)
                    .unwrap_or_else(|_| Response::empty().unwrap()),
            );
        }
    }

    // ── 2. VERSIYA ───────────────────────────────────────────
    //
    // Eng past ruxsat etilgan versiya admin panelidan
    // o'rnatiladi. Qo'yilmagan bo'lsa tekshiruv yo'q.
    let Some(min) = min_version_cached(env).await else {
        return None;
    };
    let min_rank = version_rank(&min);
    if min_rank <= 0 {
        return None;
    }
    let got = head("X-App-Version");
    // Versiyasini aytmagan ilova — eski ilova. O'tkazilmaydi.
    let rank = version_rank(&got);
    if rank < min_rank {
        return Some(
            json_resp(&json!({
                "error": "Ilovaning yangi versiyasini o'rnating",
                "min_version": min,
                "upgrade": true,
            }), 426)
            .unwrap_or_else(|_| Response::empty().unwrap()),
        );
    }
    None
}

// ═══════════════════════════════════════════════════════════════
//  TELEGRAM ORQALI VIDEO
// ═══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): xarajatni kamaytirish uchun videolar
// Telegram serveri orqali uzatilsin.
//
// ── TIZIM ───────────────────────────────────────────────────────
//
// 1. Admin videoni YOPIQ kanalga yuklaydi (Telegram ilovasidan,
//    2 GB gacha). Kanalda faqat admin va bot. Izoh (caption) —
//    B2 dagi fayl nomi (izoh bo'lmasa faylning o'z nomi olinadi).
//    Bot postni ko'rib `tg_files` ga yozadi va adminga xabar beradi.
// 2. Ilova `/api/tg/deliver` ni chaqiradi. Obuna tekshiriladi va
//    bot videoni kanaldan foydalanuvchining bot bilan chatiga
//    `copyMessage` qiladi (`protect_content` — Telegram ichida
//    forward/saqlash yopiq; faqat ADMIN hisobi uchun yopiq emas). Foydalanuvchi kanalga A'ZO EMAS.
// 3. Ilova foydalanuvchining O'Z Telegram hisobi bilan faylni shu
//    chatdan oladi (`rust/src/telegram.rs`). Trafik Telegram'dan
//    ketadi — B2 ham, worker ham ishtirok etmaydi.
//
// ── SIRLAR ──────────────────────────────────────────────────────
//
//   TG_API_ID, TG_API_HASH — my.telegram.org dan (ilova Telegram'ga
//                            shu bilan ulanadi);
//   TG_CHANNEL_ID          — yopiq kanal (-100...). FAQAT shu
//                            kanal postlari qabul qilinadi: aks
//                            holda botni o'z kanaliga qo'shgan
//                            begona odam fayl nomlarini
//                            almashtirib qo'yishi mumkin edi.

fn tg_secret(env: &Env, name: &str) -> String {
    env.secret(name)
        .map(|s| s.to_string().trim().to_string())
        .or_else(|_| env.var(name).map(|s| s.to_string().trim().to_string()))
        .unwrap_or_default()
}

/// `TG_API_ID` / `TG_API_HASH` — secret'ga ortiqcha matn bilan
/// qo'yilgan bo'lsa ham (masalan `TG_API_ID 34000035` yoki qator
/// oralig'i bilan) to'g'ri o'qiladi: raqamlar va 32 belgili hex.
fn tg_api_creds(env: &Env) -> (i64, String) {
    let id: String = tg_secret(env, "TG_API_ID").chars().filter(|c| c.is_ascii_digit()).collect();
    let raw = tg_secret(env, "TG_API_HASH");
    let hash = raw
        .split(|c: char| !c.is_ascii_hexdigit())
        .find(|p| p.len() == 32)
        .unwrap_or("")
        .to_ascii_lowercase();
    (id.parse().unwrap_or(0), hash)
}

fn tg_channel_id(env: &Env) -> i64 {
    normalize_channel_id(&tg_secret(env, "TG_CHANNEL_ID"))
}

/// Kanal ID sini Bot API ko'rinishiga (`-100...`) keltiradi.
///
/// TOPILGAN XATO (foydalanuvchi): ID secret'ga `-` belgisisiz
/// yozilgan edi va ilova "Kanal topilmadi" dedi. Endi uchala
/// yozuv ham to'g'ri tushuniladi:
///   `-1001234567890` — tayyor;
///   `1001234567890`  — faqat minus yetishmaydi;
///   `1234567890`     — kanalning "yalang" raqami.
fn normalize_channel_id(raw: &str) -> i64 {
    let t = raw.trim();
    let Ok(n) = t.parse::<i64>() else { return 0 };
    if n <= 0 {
        return n;
    }
    if t.starts_with("100") && t.len() >= 13 {
        -n
    } else {
        -(1_000_000_000_000 + n)
    }
}

/// Fayl nomi xavfsizmi: faqat harf, raqam, `.`, `_`, `-`.
fn tg_safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name != "."
        && name != ".."
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

// ── FOYDALANUVCHI FAYLI: BOT CHATI -> KANAL ──────────────────
//
// TALAB (foydalanuvchi): "worker orqali umuman fayl o'tmasin —
// Telegram'ga yuklanadigan barcha narsalar ilovaning o'zidan
// o'tkazilsin" va "kanalga admin bo'lmagan odam ham fayl yubora
// olsin".
//
// Ilova faylni foydalanuvchining O'Z Telegram hisobi bilan BOT
// CHATIGA yuboradi (izoh = fayl nomi). Bot xabarni ko'rib uni yopiq
// kanalga NUSXALAYDI (`copyMessage` — fayl qayta yuklanmaydi, hajm
// chegarasi yo'q) va `tg_files` ga yozadi. Fayl baytlari worker'dan
// bir marta ham o'tmaydi.
//
// ── KIM QAYSI NOMNI YOZA OLADI ─────────────────────────────────
//
// Aks holda istalgan odam botga "ep_1_1_720p_...mp4" izohli fayl
// yuborib, boshqalarga o'z videosini ko'rsatib qo'yardi:
//   * admin — istalgan nom;
//   * boshqalar — faqat O'Z nomlari: `avatar_<id>_...`,
//     `chat_<id>_...` (id — ilovadagi hisob raqami);
//   * bor nom QAYTA yozilmaydi (admin'dan boshqasi uchun).

fn tg_has_media(msg: &Value) -> bool {
    ["photo", "video", "document", "voice", "audio", "animation", "video_note"]
        .iter()
        .any(|k| !msg[*k].is_null())
}

/// Post izohidagi ochish kaliti: `key:<32 hex>` qatori (ilova uni
/// yuklashda qo'yadi — `rust/src/telegram.rs`). Yo'q bo'lsa bo'sh.
fn caption_key(msg: &Value) -> String {
    msg["caption"].as_str().unwrap_or("").lines()
        .filter_map(|l| l.trim().strip_prefix("key:"))
        .map(|k| k.trim().to_ascii_lowercase())
        .find(|k| valid_file_key(k))
        .unwrap_or_default()
}

async fn tg_user_media(env: &Env, msg: &Value) {
    let from = msg["from"]["id"].as_i64().unwrap_or(0);
    let chat = msg["chat"]["id"].as_i64().unwrap_or(0);
    let msg_id = msg["message_id"].as_i64().unwrap_or(0);
    let channel = tg_channel_id(env);
    let name = msg["caption"].as_str().unwrap_or("").lines().next().unwrap_or("").trim().to_string();
    if from == 0 || chat == 0 || msg_id == 0 || channel == 0 || !tg_safe_name(&name) {
        return;
    }
    let admin = from == ADMIN_TELEGRAM_ID;
    if !admin {
        let res = turso_exec(env, "SELECT id FROM users_db WHERE telegram_id=?",
            vec![TursoArg::int(from)]).await;
        let Some(uid) = res.ok().and_then(|r| first_row(&r)).and_then(|r| r["id"].as_i64()) else {
            return;
        };
        let own = name.starts_with(&format!("avatar_{uid}_"))
            || name.starts_with(&format!("chat_{uid}_"))
            // Avto-kodlash uchun asl video (kelajakda boshqalar ham
            // yuklaydi) — faqat O'Z nomi bilan.
            || name.starts_with(&format!("orig_{uid}_"))
            // To'plamga qo'shiladigan element (admin ko'rib chiqquncha
            // kanalda vaqtincha turadi) — `packs.rs`.
            || name.starts_with(&format!("pki_{uid}_"));
        if !own {
            return;
        }
    }
    let copied = tg_api(env, "copyMessage", json!({
        "chat_id": channel,
        "from_chat_id": chat,
        "message_id": msg_id,
        "disable_notification": true,
    })).await;
    let Ok(c) = copied else { return };
    let ch_msg = c["message_id"].as_i64().unwrap_or(0);
    if ch_msg <= 0 {
        return;
    }
    let sql = if admin {
        "INSERT INTO tg_files (file_name, msg_id, file_key) VALUES (?, ?, ?)
         ON CONFLICT(file_name) DO UPDATE SET msg_id=excluded.msg_id,
            file_key=CASE WHEN excluded.file_key<>'' THEN excluded.file_key ELSE file_key END"
    } else {
        "INSERT INTO tg_files (file_name, msg_id, file_key) VALUES (?, ?, ?)
         ON CONFLICT(file_name) DO NOTHING"
    };
    let _ = turso_exec(env, sql, vec![
        TursoArg::text(&name), TursoArg::int(ch_msg), TursoArg::text(&caption_key(msg)),
    ]).await;
}

/// Qism (yoki uning bitta sifati) o'chirildi — kanal posti ham,
/// yozuvlar ham o'chadi. Foydalanuvchilarning bot chatidagi
/// nusxalariga tegilmaydi: ular endi hech qayerdan ochilmaydi.
async fn tg_forget_file(env: &Env, value: &str) {
    let name = match value.find("/api/image/") {
        Some(p) => &value[p + 11..],
        None => value,
    };
    if !tg_safe_name(name) {
        return;
    }
    // Yangi tizimdagi (18 MiB bo'lakli) nusxa ham ketadi.
    vd::forget(env, name).await;
    // 2 GB dan katta asl video qismlarga bo'lingan bo'lsa (`<nom>.p0`, `.p1`, ...) — hamma qism kanaldan o'chadi.
    let mut bot_ids: Vec<i64> = Vec::new();
    for (pname, pmsg) in origin_part_rows(env, name).await {
        // Bot API qismi: ALOHIDA kanalda (`ANIBLA_PARTS_CH`); xabarlar pastda ommaviy o'chiriladi, asosiy kanalga tegilmaydi.
        if pmsg >= BOT_OFFSET {
            bot_ids.push(pmsg - BOT_OFFSET);
            continue;
        }
        let channel = tg_channel_id(env);
        // Shu kanal xabariga boshqa asl video ham qarasa (takroriy qism) — xabar O'CHIRILMAYDI, faqat shu nomning qatori ketadi.
        let shared = turso_exec(env, "SELECT 1 AS x FROM tg_files WHERE msg_id=? AND instr(file_name, ?) <> 1 LIMIT 1",
            vec![TursoArg::int(pmsg), TursoArg::text(name)]).await.ok().and_then(|r| first_row(&r)).is_some();
        if channel != 0 && !shared {
            let body = json!({"chat_id": channel, "message_id": pmsg});
            if tg_api(env, "deleteMessage", body.clone()).await.is_err() && !encbot_token(env).is_empty() {
                let _ = encbot_api(env, "deleteMessage", body).await;
            }
        }
        let _ = turso_exec(env, "DELETE FROM tg_files WHERE file_name=?", vec![TursoArg::text(&pname)]).await;
    }
    if !bot_ids.is_empty() {
        anibla_parts_delete(env, &bot_ids).await;
        // Bot API 48 soatdan eski xabarni o'chirmaydi (va buni aytmaydi): qolganini asosiy hisob bilan ALOHIDA workflow tozalaydi.
        partdel::mark_due(env).await;
        let esc: String = name.chars().flat_map(|c| if matches!(c, '%' | '_' | '\\') { vec!['\\', c] } else { vec![c] }).collect();
        let pat = format!("{esc}.p%");
        // UZ: `origin_src` SAQLANADI — asl video o'chgan bo'lsa kodek saytdan qayta yuklay oladi.
        // Avval bu yozuv ham o'chirilardi va har qayta kodlash "file_id yaroqsiz" bilan yiqilardi.
        let _ = turso_batch(env, &[
            ("DELETE FROM bot_parts WHERE file_name LIKE ? ESCAPE '\\'", vec![TursoArg::text(&pat)]),
            ("DELETE FROM tg_files WHERE file_name LIKE ? ESCAPE '\\'", vec![TursoArg::text(&pat)]),
        ]).await;
    }
    let res = turso_exec(env, "SELECT msg_id FROM tg_files WHERE file_name=?",
        vec![TursoArg::text(name)]).await;
    let Some(msg_id) = res.ok().and_then(|r| first_row(&r)).and_then(|r| r["msg_id"].as_i64()) else {
        return;
    };
    // Bot API kanalidagi asl video: xabarlar yuqorida o'chirildi; bu yozuv faqat 0-qismga ishora qiladi.
    let msg_id = if msg_id >= BOT_OFFSET { 0 } else { msg_id };
    let channel = tg_channel_id(env);
    let shared = turso_exec(env, "SELECT 1 AS x FROM tg_files WHERE msg_id=? AND instr(file_name, ?) <> 1 LIMIT 1",
        vec![TursoArg::int(msg_id), TursoArg::text(name)]).await.ok().and_then(|r| first_row(&r)).is_some();
    if channel != 0 && !shared && msg_id > 0 {
        let body = json!({"chat_id": channel, "message_id": msg_id});
        // Asosiy botda o'chirish huquqi bo'lmasa — kodlash botining o'zi o'chiradi.
        if tg_api(env, "deleteMessage", body.clone()).await.is_err() && !encbot_token(env).is_empty() {
            let _ = encbot_api(env, "deleteMessage", body).await;
        }
    }
    let _ = turso_exec(env, "DELETE FROM tg_files WHERE file_name=?", vec![TursoArg::text(name)]).await;
}

/// Kanal posti: videoni fayl nomiga bog'laydi.
async fn tg_channel_post(env: &Env, post: &Value) {
    let channel = tg_channel_id(env);
    if channel == 0 || post["chat"]["id"].as_i64() != Some(channel) {
        return;
    }
    let Some(msg_id) = post["message_id"].as_i64() else { return };
    let media = if post["video"].is_object() { &post["video"] } else { &post["document"] };
    if !media.is_object() {
        return;
    }
    let caption = post["caption"].as_str().unwrap_or("").lines().next().unwrap_or("").trim();
    let name = if caption.is_empty() { media["file_name"].as_str().unwrap_or("").trim() } else { caption };
    if !tg_safe_name(name) {
        tg_send(env, ADMIN_TELEGRAM_ID, &format!(
            "\u{26A0}\u{FE0F} Kanal posti #{msg_id} qabul qilinmadi: izohga B2 dagi fayl nomini yozing \
             (faqat harf, raqam, <code>. _ -</code>). Hozirgi: <code>{}</code>",
            html_escape(name)
        )).await;
        return;
    }
    let res = turso_batch(env, &[
        // Ochish kaliti izohning o'zida (`key:<hex>`).
        ("INSERT INTO tg_files (file_name, msg_id, file_key) VALUES (?, ?, ?)
          ON CONFLICT(file_name) DO UPDATE SET msg_id=excluded.msg_id,
             file_key=CASE WHEN excluded.file_key<>'' THEN excluded.file_key ELSE file_key END",
         vec![TursoArg::text(name), TursoArg::int(msg_id), TursoArg::text(&caption_key(post))]),
        // Kanal xabari almashdi — eski nusxalar endi boshqa faylni
        // ko'rsatishi mumkin, qayta yuboriladi.
    ]).await;
    // Asl videolarni kodlash boti o'zi kanalga qo'yadi va o'zi xabar
    // beradi (`encbot_video`) — ikkinchi xabar ortiqcha.
    if res.is_ok() && name.starts_with("orig_") {
        return;
    }
    let text = if res.is_ok() {
        format!("\u{2705} {} saqlandi \u{b7} kanal posti #{msg_id}", html_escape(&vd::label(name)))
    } else {
        format!("\u{274C} {} saqlanmadi (baza xatosi)", html_escape(&vd::label(name)))
    };
    tg_send(env, ADMIN_TELEGRAM_ID, &text).await;
}

// ══════════════════════════════════════════════════════════════
//  AVTO-KODLASH (GitHub Actions, H.265)
// ══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "epizod yuklash oynasiga 'Original video
// yuklash' tugmasi; video yuklangach GitHub Actions uni sifatlarga
// bo'lib (H.265) kodlasin, Telegram'ga yuklasin va jurnalga yozsin".
//
// OQIM:
//   1. Ilova asl videoni BOT CHATIGA yuklaydi (`orig_<id>_...`), bot
//      uni yopiq kanalga ko'chiradi va `tg_files` ga yozadi
//      (`tg_user_media`). Keyin `POST /api/encode/queue` — qism
//      yozuviga `origin_video`, navbatga (`encode_jobs`) yozuv.
//   2. Admin Actions'da `encode.yml` ni QO'LDA ishga tushiradi
//      (foydalanuvchi talabi: avtomatik ishga tushmasin).
//   3. Actions (`tool/encode/run.py`) `claim` bilan navbatdagi ENG
//      ESKI ishni oladi, har sifatni kodlab kanalga yuklaydi va
//      `quality` bilan jurnalga yozadi, oxirida `finish`.
//
// XAVFSIZLIK (foydalanuvchi talabi):
//   * KETMA-KET: navbat `queued_at` bo'yicha; bir vaqtda faqat BITTA
//     ish "running" (boshqa run `busy` oladi). Workflow'da ham
//     `concurrency` guruhi bor.
//   * TAYYOR SIFAT QAYTA KODLANMAYDI: `done` ro'yxati; yuklangan-u,
//     jurnalga yozilmay qolgan sifat (`tg_files` da bor) ham `claim`
//     javobida qaytadi va faqat jurnalga yoziladi.
//   * IJARA (lease): run o'lib qolsa, ish 30 daqiqada bo'shaydi va
//     keyingi run QOLGAN sifatlardan davom etadi. `heartbeat` ijarani
//     uzaytiradi. Ish boshqaga o'tgan bo'lsa eski run'ning yozuvlari
//     rad etiladi (`runner` + `queued_at` tekshiruvi).
//   * 3 marta yiqilgan ish "error" bo'ladi va navbatni to'sib
//     qo'ymaydi; adminga xabar boradi.
//   * Actions faqat maxfiy kalit (`ENCODE_TOKEN`) bilan kiradi.

/// Ijara: heartbeat har 10 daqiqada yangilaydi (foydalanuvchi talabi:
/// worker'ga 10 daqiqada bir). Bekor qilingan run ishni o'zi qaytaradi
/// (`cancelled`), qo'lda qayta boshlash esa `/api/encode/release` bilan —
/// ijaraning uzunligi faqat kutilmagan o'lim uchun.
const ENCODE_LEASE_MS: i64 = 25 * 60 * 1000;
/// Yangi runner (`no_heartbeat`) heartbeat yubormaydi — ijara butun run'ga
/// (Actions 5 soatda to'xtaydi). O'lgan run'ni `encode_kick` GitHub'dan
/// tekshirib bo'shatadi, ya'ni bazaga davriy yozuv kerak emas.
const ENCODE_RUN_LEASE_MS: i64 = 320 * 60 * 1000;
const ENCODE_MAX_ATTEMPTS: i64 = 5;
/// Bot asl videoni kanalga ko'chirib ulgurmagan bo'lsa shuncha kutiladi.
const ENCODE_ORIGIN_WAIT_MS: i64 = 2 * 60 * 60 * 1000;
const MIN_VALID_UNIX_MS: i64 = 946684800000;
const ENCODE_MAX_PARALLEL: usize = 2;

fn encode_slot_available(started: usize, running: usize) -> bool {
    started + running < ENCODE_MAX_PARALLEL
}

fn origin_wait_expired(now: i64, queued_at: i64, episode_created_at: i64) -> bool {
    let valid = |t: i64| t >= MIN_VALID_UNIX_MS && t <= now;
    let started = if valid(queued_at) {
        queued_at
    } else if valid(episode_created_at) {
        episode_created_at
    } else {
        return false;
    };
    now - started > ENCODE_ORIGIN_WAIT_MS
}

/// Actions yuborgan jarayon matnini odam o'qiydigan ko'rinishga aylantiradi:
/// `enc|1080p|37|1|4` -> "1080p (1/4): 37%".
fn encode_progress_text(p: &str) -> String {
    let v: Vec<&str> = p.split('|').collect();
    match v.as_slice() {
        ["download"] => "\u{2B07}\u{FE0F} asl video yuklab olinmoqda".into(),
        ["enc", q, pct, i, n] => format!("\u{2699}\u{FE0F} {q} ({i}/{n}): {pct}% kodlandi"),
        // To'liq statistika (Actions log'idagi eng yangi qator bilan bir xil).
        ["enc", q, pct, i, n, speed, fps, br, mb, est, el, eta] => {
            let hms = |s: &str| -> String {
                match s.parse::<i64>() {
                    Ok(v) if v >= 0 => {
                        let (h, m, sec) = (v / 3600, v % 3600 / 60, v % 60);
                        if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m:02}:{sec:02}") }
                    }
                    _ => "--:--".to_string(),
                }
            };
            let est = if *est == "-" { String::new() } else { format!(" (~{est} MB bo'ladi)") };
            format!("\u{2699}\u{FE0F} {q} ({i}/{n}): <b>{pct}%</b> kodlandi\n    \
                tezlik {speed} \u{00B7} {fps} kadr/s \u{00B7} bitreyt {br} kb/s\n    \
                hajm {mb} MB{est}\n    o'tdi {} \u{00B7} qoldi ~{}", hms(el), hms(eta))
        }
        ["upload", q, i, n] => format!("\u{2B06}\u{FE0F} {q} ({i}/{n}) Telegram'ga yuklanmoqda"),
        _ => "\u{2699}\u{FE0F} boshlanmoqda".into(),
    }
}

fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn encode_token_ok(req: &Request, env: &Env) -> bool {
    let want = tg_secret(env, "ENCODE_TOKEN");
    if want.len() < 16 {
        return false;
    }
    let got = req.headers().get("X-Encode-Token").ok().flatten().unwrap_or_default();
    ct_eq(got.trim(), &want)
}

fn jint(b: &Value, k: &str) -> i64 {
    b[k].as_i64()
        .or_else(|| b[k].as_str().and_then(|s| s.trim().parse().ok()))
        .unwrap_or(0)
}

fn done_list(done: &str) -> Vec<String> {
    done.split(',').filter(|q| QUALITIES.contains(q)).map(String::from).collect()
}

/// Kodlangan sifat fayli nomi — ish va sifatga bog'liq, o'zgarmas.
fn encode_file_name(a: i64, s: i64, e: i64, q: &str, queued_at: i64) -> String {
    format!("ep_{a}_{s}_{e}_{q}_{queued_at}.mp4")
}

async fn encode_notify(env: &Env, text: &str) {
    tg_send(env, ADMIN_TELEGRAM_ID, text).await;
}

fn encode_pk(b: &Value) -> (i64, i64, i64) {
    (jint(b, "anime_id"), jint(b, "season_id"), jint(b, "epizod_id"))
}

/// Sifat-workflow'lar (har biri O'Z sifatini tayyorlaydi, hammasi bir vaqtda ishlaydi).
const ENCODE_WORKFLOWS: [(&str, &str); 4] = [
    ("360p", "encode_360.yml"), ("480p", "encode_480.yml"),
    ("720p", "encode_720.yml"), ("1080p", "encode_1080.yml"),
];

/// UZ: Kodlashni TO'XTATISH: `ci/ENCODE_PAUSE` faylida `1` bo'lsa deploy worker'ga `ENCODE_PAUSE=1` sirini qo'yadi. Shunda cron yangi run ochmaydi,
///     `claim`/`peek` ish bermaydi va ishlayotgan run'lar bekor qilinadi. Davom ettirish: fayl ichini `0` qilib push.
/// EN: Encode PAUSE switch (`ci/ENCODE_PAUSE` = `1`): no new runs, no jobs handed out, running runs get cancelled. Resume: set the file to `0`.
/// RU: Пауза кодирования (`ci/ENCODE_PAUSE` = `1`): новые запуски не создаются, задачи не выдаются, текущие запуски отменяются. Возобновить: `0`.
fn encode_paused(env: &Env) -> bool {
    tg_secret(env, "ENCODE_PAUSE").trim() == "1"
}

/// Pauza paytida kodlash repo'sidagi ishlayotgan va navbatdagi run'larni bekor qiladi (qaytadigan son — bekor qilinganlar).
/// Workflow'ning `max_age_ms` dan eski, tugamagan (`queued`/`in_progress`) run'larini bekor qiladi. Soni qaytadi.
pub(crate) async fn encode_cancel_stale(env: &Env, repo: &str, wf: &str, max_age_ms: i64) -> usize {
    let now = now_ms();
    let mut n = 0usize;
    let Ok((200, v)) = gh_api(env, Method::Get, &format!("/repos/{repo}/actions/workflows/{wf}/runs?per_page=10"), None).await else { return 0 };
    for r in v["workflow_runs"].as_array().cloned().unwrap_or_default() {
        if r["status"].as_str().map(|s| s == "completed").unwrap_or(true) {
            continue;
        }
        let started = js_sys::Date::parse(r["run_started_at"].as_str().or(r["created_at"].as_str()).unwrap_or("")) as i64;
        if started > 0 && now - started > max_age_ms {
            if let Some(id) = r["id"].as_i64() {
                if let Ok((202, _)) = gh_api(env, Method::Post, &format!("/repos/{repo}/actions/runs/{id}/cancel"), None).await {
                    n += 1;
                } else if let Ok((202, _)) = gh_api(env, Method::Post, &format!("/repos/{repo}/actions/runs/{id}/force-cancel"), None).await {
                    // UZ: oddiy bekor qilish ish bermasa (run javob bermay qotgan) — majburiy bekor qilinadi, aks holda qotgan run yangi run'ga abadiy yo'l bermaydi.
                    // EN: plain cancel failed (hung run) — force-cancel, otherwise a hung run blocks new dispatches forever.
                    n += 1;
                }
            }
        }
    }
    n
}

async fn encode_cancel_runs(env: &Env, repo: &str) -> usize {
    let mut n = 0usize;
    for (_, wf) in ENCODE_WORKFLOWS.iter() {
        for st in ["in_progress", "queued"] {
            let Ok((200, v)) = gh_api(env, Method::Get,
                &format!("/repos/{repo}/actions/workflows/{wf}/runs?status={st}&per_page=20"), None).await else { continue };
            for r in v["workflow_runs"].as_array().cloned().unwrap_or_default() {
                if let Some(id) = r["id"].as_i64() {
                    if let Ok((202, _)) = gh_api(env, Method::Post, &format!("/repos/{repo}/actions/runs/{id}/cancel"), None).await {
                        n += 1;
                    }
                }
            }
        }
    }
    n
}

/// Asl video balandligi `h` bo'lganda shu sifat tayyorlanadimi (`tool/encode/run.py` `plan()`
/// bilan bir xil: upscale YO'Q, chegara — qo'shni sifatlarning teng yarmi). 360p har doim.
fn encode_planned(q: &str, h: i64) -> bool {
    match q {
        "360p" => true,
        "480p" => h >= 420,
        "720p" => h >= 600,
        "1080p" => h >= 900,
        _ => false,
    }
}

/// So'rovdagi `wq` — run qaysi sifat-workflow'niki (`QUALITIES` dan biri).
fn encode_wq(b: &Value) -> Option<&'static str> {
    let q = b["wq"].as_str()?;
    QUALITIES.iter().copied().find(|x| *x == q)
}

/// Ish shu sifat-run'niki va hali "running" — aks holda `None`. Natija: qism yozuvi (`encode_jobs`).
async fn encode_q_own(env: &Env, b: &Value, wq: &str) -> Option<Value> {
    let (a, s, e) = encode_pk(b);
    let runner = b["runner"].as_str().unwrap_or("");
    if runner.is_empty() {
        return None;
    }
    let q = jint(b, "queued_at");
    let res = turso_exec(env,
        "SELECT j.* FROM encode_jobs j
           JOIN encode_q w ON w.anime_id=j.anime_id AND w.season_id=j.season_id
                          AND w.epizod_id=j.epizod_id AND w.queued_at=j.queued_at
          WHERE j.anime_id=? AND j.season_id=? AND j.epizod_id=? AND j.queued_at=?
            AND w.quality=? AND w.runner=? AND w.state='running'",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(q),
             TursoArg::text(wq), TursoArg::text(runner)]).await.ok()?;
    first_row(&res)
}

const ENCODE_SKIP_SQL: &str = "INSERT INTO encode_q (anime_id,season_id,epizod_id,quality,queued_at,state)
     VALUES (?,?,?,?,?,'skip')
     ON CONFLICT(anime_id,season_id,epizod_id,quality) DO UPDATE SET
        queued_at=excluded.queued_at, state='skip', runner='', lease_until=0, progress=''
      WHERE encode_q.queued_at<>excluded.queued_at
         OR encode_q.state IN ('queued','error')
         OR (encode_q.state='running' AND encode_q.lease_until<=?)";
const ENCODE_UNSKIP_SQL: &str = "DELETE FROM encode_q WHERE anime_id=? AND season_id=? AND epizod_id=? AND quality=?
       AND queued_at=? AND state='skip'";

/// Asl video balandligi `h` ma'lum bo'lsa kerakli yozuvlar (`encode_q`): to'g'ri kelmaydigan sifatlar "skip",
/// kerak bo'lganlarning eski "skip"i olinadi. BITTA so'rovda (Cloudflare subrequest chegarasi).
fn encode_plan_stmts(a: i64, s: i64, e: i64, queued_at: i64, h: i64, now: i64) -> Vec<(&'static str, Vec<TursoArg>)> {
    let mut out: Vec<(&'static str, Vec<TursoArg>)> = Vec::new();
    if h <= 0 {
        return out;
    }
    for q in QUALITIES {
        let mut pk = vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(q), TursoArg::int(queued_at)];
        if encode_planned(q, h) {
            out.push((ENCODE_UNSKIP_SQL, pk));
        } else {
            pk.push(TursoArg::int(now));
            out.push((ENCODE_SKIP_SQL, pk));
        }
    }
    out
}

/// UZ: sifat "skip" SABABI jurnalga yoziladi (keyin o'qib tahlil qilinadi: nega qaysi
/// sifatlar o'tkazib yuborilgani — balandlik mos emasmi, adminmi, run xatosimi).
async fn skip_log_write(env: &Env, a: i64, s: i64, e: i64, q: &str, src_h: i64, reason: &str) {
    let r: String = reason.chars().take(400).collect();
    let _ = turso_exec(env,
        "INSERT INTO encode_skip_log (anime_id, season_id, epizod_id, quality, src_h, reason, created_at)
         VALUES (?,?,?,?,?,?,?)",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(q),
             TursoArg::int(src_h), TursoArg::text(&r), TursoArg::int(now_ms())]).await;
}

/// Balandlik `h` ga mos kelmaydigan sifatlar — skip SABABI bilan birga jurnalga.
async fn encode_plan_log(env: &Env, a: i64, s: i64, e: i64, h: i64) {
    for q in QUALITIES {
        if !encode_planned(q, h) {
            skip_log_write(env, a, s, e, q, h, &format!("asl video {h}p — {q} sifatga to'g'ri kelmaydi (upscale yo'q)")).await;
        }
    }
}

/// Asl video balandligi ma'lum bo'lsa — to'g'ri kelmaydigan sifatlar darhol "skip" bo'ladi
/// (asl video bekorga yuklanmaydi). Ilgari "skip" qilingan, endi kerak bo'lsa — qayta ochiladi.
async fn encode_apply_plan(env: &Env, a: i64, s: i64, e: i64, queued_at: i64, h: i64) {
    let stmts = encode_plan_stmts(a, s, e, queued_at, h, now_ms());
    if !stmts.is_empty() {
        let _ = turso_batch(env, &stmts).await;
        encode_plan_log(env, a, s, e, h).await;
    }
}

/// Yangi ish navbatga qo'yildi: eski sifat yozuvlari tozalanadi, balandlik (`h` > 0) yoziladi va to'g'ri kelmaydigan
/// sifatlar "skip" bo'ladi — hammasi BITTA so'rovda.
async fn encode_reset_plan(env: &Env, a: i64, s: i64, e: i64, queued_at: i64, h: i64) {
    let mut stmts: Vec<(&'static str, Vec<TursoArg>)> = vec![
        ("DELETE FROM encode_q WHERE anime_id=? AND season_id=? AND epizod_id=?",
         vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]),
    ];
    if h > 0 {
        stmts.push(("UPDATE encode_jobs SET src_h=? WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?",
            vec![TursoArg::int(h), TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(queued_at)]));
        stmts.extend(encode_plan_stmts(a, s, e, queued_at, h, now_ms()));
    }
    let _ = turso_batch(env, &stmts).await;
    if h > 0 {
        encode_plan_log(env, a, s, e, h).await;
    }
}

/// Qism "hal bo'ldi" deb hisoblanadi: 4 ta sifatning hammasi tayyor yoki to'g'ri kelmagan (yoki xato).
/// Hammasi tayyor — asl video va unga tegishli HAMMA narsa o'chadi; xato bor — qism "error".
/// Bir necha run bir vaqtda chaqirsa ham bir marta bajariladi (`DELETE ... RETURNING`).
async fn encode_settle(env: &Env, a: i64, s: i64, e: i64, queued_at: i64) {
    let pk = || vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(queued_at)];
    let Ok(jr) = turso_exec(env,
        "SELECT * FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?", pk()).await
    else { return };
    let Some(job) = first_row(&jr) else { return };
    // R2'da Telegram'ga yetib bormagan fayl bor — qism hali tugamagan (oxirgi fayl yozilganda qayta chaqiriladi).
    if r2::pending_for(env, a, s, e, queued_at).await {
        return;
    }
    let done = done_list(job["done"].as_str().unwrap_or(""));
    let Ok(res) = turso_exec(env,
        "SELECT quality, state, error, attempts FROM encode_q
          WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?", pk()).await else { return };
    let rows = rows_of(&res);
    // Sifat "hal": jurnalda tayyor (eski usulda ham) yoki tayyor/skip/xato deb belgilangan.
    let settled = QUALITIES.iter().filter(|q| {
        done.iter().any(|d| d == *q)
            || rows.iter().any(|r| r["quality"].as_str() == Some(q)
                && matches!(r["state"].as_str().unwrap_or(""), "done" | "skip" | "error"))
    }).count();
    if settled < QUALITIES.len() {
        return;
    }
    // Kollajli e'lon chiqmagan bo'lsa (masalan 1080p sifat yo'q/xato) — afisha bilan e'lon qilinadi (bir marta; `announced`).
    if !done.is_empty() {
        announce::episode_ready(env, a, s, e).await;
    }
    let errs: Vec<String> = rows.iter()
        .filter(|r| r["state"].as_str() == Some("error")
            && !done.iter().any(|d| Some(d.as_str()) == r["quality"].as_str()))
        .map(|r| format!("{}: {}", r["quality"].as_str().unwrap_or("?"), r["error"].as_str().unwrap_or("")))
        .collect();
    let num = turso_exec(env,
        "SELECT epizod_number FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await.ok()
        .and_then(|r| first_row(&r)).and_then(|r| r["epizod_number"].as_i64()).unwrap_or(0);
    let (an, sn) = encbot_titles(env, a, s).await
        .unwrap_or_else(|| (format!("anime #{a}"), format!("bo'lim #{s}")));
    if !errs.is_empty() {
        let why: String = errs.join("; ").chars().take(300).collect();
        let n = turso_exec(env,
            "UPDATE encode_jobs SET state='error', runner='', lease_until=0, error=?
              WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=? AND state='queued' RETURNING epizod_id",
            { let mut v = vec![TursoArg::text(&why)]; v.extend(pk()); v }).await
            .map(|r| rows_of(&r).len()).unwrap_or(0);
        // Faqat OXIRGI urinishdan keyin xabar beriladi: oraliq xatolarda qism o'zi qayta navbatga qo'yiladi
        // (har 10 daqiqada bir xil xabar kelmasin).
        let tries = rows.iter()
            .filter(|r| r["state"].as_str() == Some("error"))
            .map(|r| jint(r, "attempts"))
            .max().unwrap_or(0)
            .max(job["attempts"].as_i64().unwrap_or(0));
        if n > 0 && tries >= ENCODE_MAX_ATTEMPTS {
            encode_notify(env, &format!(
                "\u{274C} Kodlash to'xtadi: <b>{}</b>, {}, {num}-qism — {} ({tries} marta urinildi)", html_escape(&an), html_escape(&sn), html_escape(&why))).await;
        }
        return;
    }
    if done.is_empty() {
        return;
    }
    let origin = job["origin"].as_str().unwrap_or("").to_string();
    let _ = turso_exec(env,
        "UPDATE epizod_db SET origin_video='', origin_key='', origin_size=0, origin_height=0
          WHERE anime_id=? AND season_id=? AND epizod_id=? AND origin_video=?",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(&origin)]).await;
    let gone = turso_exec(env,
        "DELETE FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=? RETURNING epizod_id",
        pk()).await.map(|r| rows_of(&r).len()).unwrap_or(0);
    if gone == 0 {
        return;
    }
    let _ = turso_exec(env, "DELETE FROM encode_q WHERE anime_id=? AND season_id=? AND epizod_id=?",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await;
    if origin.starts_with("orig_") {
        tg_forget_file(env, &origin).await;
    }
    encode_notify(env, &format!(
        "\u{2705} Kodlash tugadi: <b>{}</b>, {}, {num}-qism.\nTayyor sifatlar: {}\nAsl video o'chirildi.",
        html_escape(&an), html_escape(&sn), done.join(", "))).await;
    // Qism to'liq tayyor, asl video o'chdi — endi eng yuqori sifatdan kadrlar olinadi (alohida workflow).
    let _ = frames::kick(env).await;
}

/// Shu sifat-workflow uchun Telegram sessiyasi ulanganmi (`sess_ok_<q>`, "🔑 Yangi sessiya" tugagach yoziladi).
/// (2026-10, foydalanuvchi talabi: "barchasi bitta sessiyada ishlasin") — hamma workflow BITTA umumiy sessiya
/// (`tool/encode/session.enc`) bilan ishlaydi, shu sabab sifat bo'yicha sessiya tekshiruvi YO'Q: har doim `true`.
pub(crate) async fn encode_sess_ok(_env: &Env, _q: &str) -> bool {
    true
}

thread_local! {
    static ENCBOT_NAME: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Kodlash botining username'i (`getMe`, izolyat xotirasida saqlanadi). Run fayllarni shu botga yuboradi.
pub(crate) async fn encbot_username(env: &Env) -> String {
    let c = ENCBOT_NAME.with(|n| n.borrow().clone());
    if !c.is_empty() {
        return c;
    }
    let name = encbot_api(env, "getMe", json!({})).await.ok()
        .and_then(|v| v["username"].as_str().map(String::from)).unwrap_or_default();
    ENCBOT_NAME.with(|n| *n.borrow_mut() = name.clone());
    name
}

/// Sifat-workflow `wq` uchun navbatdagi qismni beradi. Har workflow asl videoni O'ZI yuklab tekshiradi:
/// to'g'ri kelmasa `finish` (`skip`) bilan xabar beradi — worker buni bazaga yozib, keyingisini beradi.
async fn encode_claim_q(env: &Env, b: &Value, wq: &'static str, now: i64) -> Result<Response> {
    let runner = b["runner"].as_str().unwrap_or("").trim().to_string();
    // Eski (butun qismni kodlovchi) run ishlayotgan bo'lsa — to'qnashmaslik uchun kutiladi.
    let legacy = turso_exec(env,
        "SELECT runner FROM encode_jobs WHERE state='running' AND lease_until>? LIMIT 1",
        vec![TursoArg::int(now)]).await?;
    if first_row(&legacy).is_some() {
        return ok(json!({"busy": true}));
    }
    let marker = format!(",{wq},");
    let mut waiting = false;
    for _ in 0..4 {
        let res = turso_exec(env,
            "SELECT j.*, COALESCE(q.attempts,0) AS qatt FROM encode_jobs j
               LEFT JOIN encode_q q ON q.anime_id=j.anime_id AND q.season_id=j.season_id
                                   AND q.epizod_id=j.epizod_id AND q.quality=? AND q.queued_at=j.queued_at
              WHERE j.state='queued' AND instr(j.done, ?)=0
                AND (q.state IS NULL OR q.state='queued' OR (q.state='running' AND q.lease_until<=?))
              ORDER BY j.queued_at ASC LIMIT 20",
            vec![TursoArg::text(wq), TursoArg::text(&marker), TursoArg::int(now)]).await?;
        let cands = rows_of(&res);
        if cands.is_empty() {
            break;
        }
        let mut progressed = false;
        for job in cands {
            let (a, s, e) = encode_pk(&job);
            let queued_at = jint(&job, "queued_at");
            let origin = job["origin"].as_str().unwrap_or("").to_string();
            let pkq = vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(wq), TursoArg::int(queued_at)];
            let fail_job = |why: String| {
                let mut args = vec![TursoArg::text(&why)];
                args.extend([TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(queued_at)]);
                args
            };
            let ep = turso_exec(env,
                "SELECT epizod_number, origin_height, created_at FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
                vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await?;
            let Some(ep) = first_row(&ep) else {
                let _ = turso_exec(env,
                    "UPDATE encode_jobs SET state='error', runner='', lease_until=0, error=?
                      WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?",
                    fail_job("Qism o'chirilgan".to_string())).await;
                progressed = true;
                continue;
            };
            // Asl video balandligi ma'lum bo'lsa — kerak bo'lmagan sifat yuklab olinmasdan o'tkaziladi.
            let h = match jint(&job, "src_h") { 0 => jint(&ep, "origin_height"), v => v };
            if h > 0 && !encode_planned(wq, h) {
                encode_apply_plan(env, a, s, e, queued_at, h).await;
                encode_settle(env, a, s, e, queued_at).await;
                progressed = true;
                continue;
            }
            if jint(&job, "qatt") >= ENCODE_MAX_ATTEMPTS {
                let why = format!("{ENCODE_MAX_ATTEMPTS} marta urinildi");
                let mut args = vec![TursoArg::text(&why)]; args.extend(pkq.clone());
                let _ = turso_exec(env,
                    "UPDATE encode_q SET state='error', runner='', lease_until=0, error=?
                      WHERE anime_id=? AND season_id=? AND epizod_id=? AND quality=? AND queued_at=?", args).await;
                encode_notify(env, &format!("\u{274C} Kodlash ({wq}) to'xtadi: {a}/{s}/{e} — {why}")).await;
                encode_settle(env, a, s, e, queued_at).await;
                progressed = true;
                continue;
            }
            // "Anibla orqali": asl video Telegram'da emas — run uni saytdan yuklaydi.
            let anibla_raw = origin.strip_prefix("anibla:").map(|u| u.to_string());
            let src = if anibla_raw.is_some() {
                Some(json!({"msg_id": 0, "file_key": ""}))
            } else {
                let r = turso_exec(env, "SELECT msg_id, file_key FROM tg_files WHERE file_name=?",
                    vec![TursoArg::text(&origin)]).await?;
                match first_row(&r) {
                    Some(r) => Some(r),
                    // Yangi tizim (vd): ilova asl videoni Actions orqali yuklagan — tayyor bo'lsa shu.
                    None => vd::origin_src(env, &origin).await,
                }
            };
            let Some(src) = src else {
                if origin_wait_expired(now, queued_at, jint(&ep, "created_at")) {
                    let _ = turso_exec(env,
                        "UPDATE encode_jobs SET state='error', runner='', lease_until=0, error=?
                          WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?",
                        fail_job("Asl video Telegram'da topilmadi".to_string())).await;
                    encode_notify(env, &format!("\u{274C} Kodlash: {a}/{s}/{e} — asl video Telegram'da topilmadi")).await;
                    progressed = true;
                } else {
                    // Bot hali ko'chirmagan — boshqa qism olinadi, bu keyinroq.
                    waiting = true;
                }
                continue;
            };
            // Asl video Bot API qismlari hali yaroqlimi? Qismlar kanaldan o'chirilgan bo'lsa kodlovchi
            // 5 marta "wrong file_id" bilan urinib to'xtaydi — oldindan aniqlanadi va ish QAYTA YUKLASHGA qaytadi.
            let fids = origin_fids(env, &origin).await;
            if !fids.is_empty() {
                let last = fids[fids.len() - 1].clone();
                let (mut why, mut lost) = (String::new(), false);
                for fid in [&fids[0], &last] {
                    match bot_fid_check(env, fid).await {
                        FidCheck::Ok => {}
                        FidCheck::Transient(r) => { if why.is_empty() { why = r; } },
                        FidCheck::Lost(r) => { lost = true; why = r; break; }
                    }
                }
                if lost {
                    // "Yo'qoldi"mi yoki vaqtinchalik xatomi? Birinchi belgi ishni navbatda
                    // qoldiradi; 30 daqiqadan keyin ham takrorlansa — qayta yuklashga tashlanadi.
                    // SABAB jurnalga yoziladi (keyin o'qib tahlil qilinadi).
                    let confirmed = origin_fail_confirmed(env, a, s, e).await;
                    origin_fail_log_write(env, a, s, e, &origin, &why, confirmed).await;
                    if confirmed {
                        if encode_origin_lost(env, a, s, e, queued_at, &origin).await {
                            progressed = true;
                        }
                    } else {
                        waiting = true;
                    }
                    continue;
                }
                if !why.is_empty() {
                    // Vaqtinchalik xato ham jurnalga (fayl yaroqli, qayta yuklash YO'Q).
                    origin_fail_log_write(env, a, s, e, &origin, &why, false).await;
                }
                origin_fail_clear(env, a, s, e).await;
            }
            let lease = if b["no_heartbeat"].as_bool() == Some(true) { ENCODE_RUN_LEASE_MS } else { ENCODE_LEASE_MS };
            let got = turso_exec(env,
                "INSERT INTO encode_q (anime_id,season_id,epizod_id,quality,queued_at,state,runner,lease_until,attempts,error,progress)
                 SELECT ?,?,?,?,?,'running',?,?,1,'','' FROM encode_jobs
                  WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=? AND state='queued'
                 ON CONFLICT(anime_id,season_id,epizod_id,quality) DO UPDATE SET
                    queued_at=excluded.queued_at, state='running', runner=excluded.runner,
                    lease_until=excluded.lease_until, error='', progress='',
                    attempts=CASE WHEN encode_q.queued_at=excluded.queued_at THEN encode_q.attempts+1 ELSE 1 END
                  WHERE encode_q.queued_at<>excluded.queued_at OR encode_q.state='queued'
                     OR (encode_q.state='running' AND encode_q.lease_until<=?)
                 RETURNING attempts",
                {
                    // Tartib: VALUES (a,s,e,q,queued_at,runner,lease) + SELECT shartlari (a,s,e,queued_at) + WHERE `now`.
                    let mut v = vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(wq),
                                     TursoArg::int(queued_at), TursoArg::text(&runner), TursoArg::int(now + lease)];
                    v.extend([TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(queued_at)]);
                    v.push(TursoArg::int(now));
                    v
                }).await?;
            let Some(got) = first_row(&got) else { continue };
            let attempt = got["attempts"].clone();
            let done = done_list(job["done"].as_str().unwrap_or(""));
            // Oldingi run yuklagan-u, jurnalga yozib ulgurmagan shu sifat.
            let mut uploaded = Vec::new();
            let name = encode_file_name(a, s, e, wq, queued_at);
            let r = turso_exec(env, "SELECT msg_id, file_key FROM tg_files WHERE file_name=?",
                vec![TursoArg::text(&name)]).await?;
            if let Some(r) = first_row(&r) {
                let key = r["file_key"].as_str().unwrap_or("").to_string();
                if valid_file_key(&key) {
                    uploaded.push(json!({"quality": wq, "file": name, "msg_id": r["msg_id"], "key": key}));
                }
            }
            let (anibla_url, anibla_label) = match &anibla_raw {
                Some(raw) => { let (u, l) = anibla::resolve_origin(env, raw).await; (Some(u), l) }
                None => (None, String::new()),
            };
            // Umumiy "Ilova uchun" holat xabari: hech narsa kuzatilmayotgan bo'lsa, ish boshlanganda ochiladi.
            livewatch::app_autostart(env).await;
            // Run o'z log xabarida anime/bo'lim nomini ko'rsatadi.
            let (an, sn) = encbot_titles(env, a, s).await
                .unwrap_or_else(|| (format!("anime #{a}"), format!("bo'lim #{s}")));
            return ok(json!({
                "job": {
                    "anime_title": an, "season_title": sn,
                    "anime_id": a, "season_id": s, "epizod_id": e,
                    "queued_at": queued_at, "origin": origin,
                    "epizod_number": ep["epizod_number"],
                    "attempt": attempt,
                    "done": done,
                    "uploaded": uploaded,
                    "wq": wq,
                    "src_h": h,
                    "origin_msg": src["msg_id"],
                    "origin_parts": origin_parts(env, &origin).await,
                    "origin_fids": fids,
                    "origin_vd": src["vd"].as_bool().unwrap_or(false),
                    "origin_url": anibla_url.unwrap_or_default(),
                    "origin_label": anibla_label,
                    "origin_key": match src["file_key"].as_str().unwrap_or("") {
                        k if valid_file_key(k) => k.to_string(),
                        _ => job["origin_key"].as_str().unwrap_or("").to_string(),
                    },
                },
                "channel": tg_channel_id(env),
                "bot": bot_username(env).await,
                "r2": r2::ready(env),
                "status_bots": encode_status_bots(env).await,
            }));
        }
        // Bu aylanishda hech narsa o'zgarmagan (faqat kutayotganlar) — qayta so'ramaymiz.
        if !progressed {
            break;
        }
    }
    if waiting {
        return ok(json!({"wait": true}));
    }
    ok(json!({"none": true}))
}

/// Ish shu run'niki va hali "running" — aks holda `None`.
async fn encode_own_job(env: &Env, b: &Value) -> Option<Value> {
    let (a, s, e) = encode_pk(b);
    let runner = b["runner"].as_str().unwrap_or("");
    if runner.is_empty() {
        return None;
    }
    let res = turso_exec(env,
        "SELECT * FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=?
           AND queued_at=? AND runner=? AND state='running'",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e),
             TursoArg::int(jint(b, "queued_at")), TursoArg::text(runner)]).await.ok()?;
    first_row(&res)
}

/// Shu sifat bo'yicha hali tayyorlanmagan (kutayotgan yoki ijarasi tugagan) qismlar soni.
pub(crate) async fn encode_pending_q(env: &Env, wq: &str) -> i64 {
    turso_exec(env,
        "SELECT COUNT(*) AS n FROM encode_jobs j
           LEFT JOIN encode_q q ON q.anime_id=j.anime_id AND q.season_id=j.season_id
                               AND q.epizod_id=j.epizod_id AND q.quality=? AND q.queued_at=j.queued_at
          WHERE j.state='queued' AND instr(j.done, ?)=0
            AND (q.state IS NULL OR q.state='queued' OR (q.state='running' AND q.lease_until<=?))",
        vec![TursoArg::text(wq), TursoArg::text(&format!(",{wq},")), TursoArg::int(now_ms())]).await.ok()
        .and_then(|r| first_row(&r)).map(|r| jint(&r, "n")).unwrap_or(0)
}

/// Tayyor sifat faylini bazaga yozadi: `tg_files`, qism yozuvi (`url_<q>`, `key_<q>`), `done` ro'yxati, e'lon va eski
/// fayl tozalash. Ikki yo'ldan chaqiriladi: run'ning `/api/encode/quality` so'rovi va kodlash botiga yuborilgan fayl
/// (`encupload.rs`). `atomic` — sifat-workflow'larda `done` bir vaqtda yozilgani uchun atomik qo'shiladi.
pub(crate) async fn encode_commit_quality(env: &Env, (a, s, e): (i64, i64, i64), queued_at: i64, q: &str, file: &str,
        key: &str, size: i64, msg_id: i64, atomic: bool, job_done: &str) -> Result<Vec<String>> {
    let now = now_ms();
    let pk = || vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(queued_at)];
    let key = key.to_string();
        let old = turso_exec(env,
            &format!("SELECT url_{q} AS u FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?"),
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await?;
        let old = first_row(&old).and_then(|r| r["u"].as_str().map(String::from)).unwrap_or_default();
        // Qismda hali birorta sifat yo'q edimi — e'lon (`announce.rs`) FAQAT birinchi sifat joylanganda.
        let had_any = turso_exec(env,
            "SELECT 1 AS x FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?
               AND (COALESCE(url_360p,'')<>'' OR COALESCE(url_480p,'')<>'' OR COALESCE(url_720p,'')<>'' OR COALESCE(url_1080p,'')<>'')",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await
            .ok().and_then(|r| first_row(&r)).is_some();
        let mut done = done_list(job_done);
        if !done.iter().any(|d| d == q) {
            done.push(q.to_string());
        }
        // Sifat-workflow'larda `done` bir vaqtda 4 ta run tomonidan yoziladi — o'qib-yozish emas, ATOMIK qo'shish.
        let (job_sql, jargs): (&str, Vec<TursoArg>) = if atomic {
            let mut v = vec![TursoArg::text(&format!(",{q},")), TursoArg::text(&format!(",{q},")), TursoArg::text(&format!("{q},"))];
            v.extend(pk());
            ("UPDATE encode_jobs SET done=CASE WHEN instr(done, ?)>0 THEN done WHEN done='' THEN ? ELSE done||? END
               WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?", v)
        } else {
            let mut v = vec![TursoArg::text(&format!(",{},", done.join(","))), TursoArg::int(now + ENCODE_LEASE_MS)];
            v.extend(pk());
            ("UPDATE encode_jobs SET done=?, lease_until=MAX(lease_until, ?)
               WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?", v)
        };
        // Kalit kanal postida YO'Q (xavfsizlik) — shu yerda yoziladi.
        if msg_id > 0 {
            let _ = turso_exec(env,
                "INSERT INTO tg_files (file_name, msg_id, file_key) VALUES (?, ?, ?)
                 ON CONFLICT(file_name) DO UPDATE SET msg_id=excluded.msg_id, file_key=excluded.file_key",
                vec![TursoArg::text(file), TursoArg::int(msg_id), TursoArg::text(&key)]).await;
        }
        let upd_sql = format!("UPDATE epizod_db SET url_{q}=?, size_{q}=?, key_{q}=?
                        WHERE anime_id=? AND season_id=? AND epizod_id=?");
        let mut stmts: Vec<(&str, Vec<TursoArg>)> = vec![
            (upd_sql.as_str(),
             vec![TursoArg::text(file), TursoArg::int(size), TursoArg::text(&key),
                  TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]),
            (job_sql, jargs),
        ];
        // Birinchi sifat joylandi — anime ro'yxatda eng tepaga chiqadi.
        if !had_any {
            stmts.push(("UPDATE season_db SET last_ep_at=? WHERE anime_id=? AND season_id=?",
                vec![TursoArg::int(now_ms()), TursoArg::int(a), TursoArg::int(s)]));
            stmts.push(("UPDATE epizod_db SET ready_at=? WHERE anime_id=? AND season_id=? AND epizod_id=?",
                vec![TursoArg::int(now_ms()), TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]));
        }
        turso_batch(env, &stmts).await?;
        // Birinchi kodlangan sifat — qism endi ilovada ko'rinadi.
        free_seasons_forget().await;
        // E'lon (kanal posti) endi birinchi sifatda EMAS: 1080p (eng yuqori sifat) kodlash tugagach kadrlar kollaji bilan chiqadi (`/api/encode/collage`),
        // kollaj chiqmasa — qism hamma sifat bo'yicha hal bo'lganda afisha bilan (`encode_settle`).
        // Eski (almashtirilgan) Telegram fayli kanaldan o'chadi.
        let old = bare_name(&old);
        if !old.is_empty() && old != file {
            tg_forget_file(env, &old).await;
        }
    Ok(done)
}

/// Sifat-workflow `wq` ishini tugatdi: `ok` — tayyor, `skip` — bu sifat qismga to'g'ri kelmaydi (run asl videoni
/// yuklab o'lchadi), `cancelled` — run bekor qilindi, aks holda xato (urinishlar sanaladi).
async fn encode_finish_q(env: &Env, b: &Value, job: &Value, wq: &str) -> Result<Response> {
    let (a, s, e) = encode_pk(job);
    let queued_at = jint(job, "queued_at");
    let pkq = |extra: Vec<TursoArg>| {
        let mut v = extra;
        v.extend([TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(wq), TursoArg::int(queued_at)]);
        v
    };
    const WHERE: &str = "WHERE anime_id=? AND season_id=? AND epizod_id=? AND quality=? AND queued_at=?";
    if b["ok"].as_bool() == Some(true) || b["skip"].as_bool() == Some(true) {
        let state = if b["skip"].as_bool() == Some(true) { "skip" } else { "done" };
        if b["skip"].as_bool() == Some(true) {
            // Run tomonidan skip: SABABI jurnalga (run "skip_reason" yuboradi; bo'lmasa — umumiy matn).
            let r = b["skip_reason"].as_str().unwrap_or("sifat-workflow o'tkazib yubordi (sabab yuborilmagan)");
            let h = turso_exec(env,
                "SELECT COALESCE(origin_height,0) AS h FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
                vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await.ok()
                .and_then(|x| first_row(&x)).map(|x| jint(&x, "h")).unwrap_or(0);
            skip_log_write(env, a, s, e, wq, h, r).await;
        }
        let done = done_list(job["done"].as_str().unwrap_or(""));
        // R2'da navbatda turgan fayl ham "yozilgan" hisoblanadi (Telegram'ga yuklovchi workflow keyin yetkazadi).
        let in_r2 = r2::pending_for(env, a, s, e, queued_at).await;
        if state == "done" && !done.iter().any(|d| d == wq) && !in_r2 {
            // Sifat jurnalga yozilmagan bo'lsa "tayyor" deb bo'lmaydi.
            return json_resp(&json!({"error": "sifat_yozilmagan"}), 409);
        }
        turso_exec(env,
            &format!("UPDATE encode_q SET state=?, runner='', lease_until=0, progress='', error='' {WHERE}"),
            pkq(vec![TursoArg::text(state)])).await?;
        encode_settle(env, a, s, e, queued_at).await;
        return ok(json!({"ok": true}));
    }
    // Run BEKOR QILINDI: urinish sanalmasdan navbatga qaytadi.
    if b["cancelled"].as_bool() == Some(true) {
        turso_exec(env,
            &format!("UPDATE encode_q SET state='queued', runner='', lease_until=0, progress='',
                            attempts=MAX(attempts-1,0) {WHERE}"),
            pkq(vec![])).await?;
        return ok(json!({"ok": true, "retry": true}));
    }
    let why: String = b["error"].as_str().unwrap_or("noma'lum xato").chars().take(300).collect();
    // Asl video qismlari kanaldan o'chgan ("wrong file_id / temporarily unavailable"): urinishlarni
    // sanab o'tirmasdan ish QAYTA YUKLASHGA qaytariladi (`encode_origin_lost`) — lekin avval
    // 30 daqiqalik TASDIQ: vaqtinchalik xatolar (429/5xx/"temporarily unavailable") bekorga
    // qayta yuklatmasin; tasdiqlanmaganda oddiy xato sifatida NAVBATGA qaytadi (fatal emas).
    let lost_flag = b["origin_lost"].as_bool() == Some(true)
        || why.contains("wrong file_id") || why.contains("wrong file id")
        || why.contains("temporarily unavailable");
    let lost_confirmed = lost_flag && origin_fail_confirmed(env, a, s, e).await;
    if lost_flag {
        // SABAB jurnalga: kodlovchining asl xato matni (keyin o'qib tahlil qilinadi).
        origin_fail_log_write(env, a, s, e, "", &why, lost_confirmed).await;
    }
    if lost_confirmed {
        let or = turso_exec(env,
            "SELECT origin FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=?",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await.ok()
            .and_then(|r| first_row(&r)).and_then(|r| r["origin"].as_str().map(String::from));
        if let Some(o) = or {
            encode_origin_lost(env, a, s, e, queued_at, &o).await;
            return ok(json!({"ok": true, "retry": false}));
        }
    }
    let att = turso_exec(env, &format!("SELECT attempts FROM encode_q {WHERE}"), pkq(vec![])).await.ok()
        .and_then(|r| first_row(&r)).map(|r| jint(&r, "attempts")).unwrap_or(0);
    let fatal = b["fatal"].as_bool() == Some(true) && !lost_flag;
    let give_up = fatal || att >= ENCODE_MAX_ATTEMPTS;
    if fatal {
        // Asl video buzuq — hamma sifat uchun foydasiz: qism "xato".
        turso_exec(env,
            "UPDATE encode_jobs SET state='error', runner='', lease_until=0, error=?
              WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?",
            vec![TursoArg::text(&why), TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(queued_at)]).await?;
    }
    turso_exec(env,
        &format!("UPDATE encode_q SET state=?, runner='', lease_until=0, progress='', error=? {WHERE}"),
        pkq(vec![TursoArg::text(if give_up { "error" } else { "queued" }), TursoArg::text(&why)])).await?;
    if give_up {
        let num = turso_exec(env,
            "SELECT epizod_number FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await.ok()
            .and_then(|r| first_row(&r)).and_then(|r| r["epizod_number"].as_i64()).unwrap_or(0);
        encode_notify(env, &format!(
            "\u{274C} Kodlash ({wq}) to'xtadi: anime #{a}, bo'lim #{s}, {num}-qism — {}", html_escape(&why))).await;
        encode_settle(env, a, s, e, queued_at).await;
    }
    ok(json!({"ok": true, "retry": !give_up}))
}

/// Qismni kodlash navbatidan olib tashlaydi (asl videoga TEGMAYDI).
/// `skip` (masalan "1080p") berilsa — qism o'chirilmaydi: shu sifat "o'tkazib yuborildi" deb belgilanadi
/// va tayyor sifatlar bilan odatdagidek yakunlanadi (asl video o'chadi, "Kodlash tugadi" xabari ketadi).
/// Qism `epizod_id` yoki `epizod_number` bilan topiladi.
async fn encode_cancel(env: &Env, b: &Value) -> Result<Response> {
    let (a, s, mut e) = encode_pk(b);
    if e == 0 {
        let n = jint(b, "epizod_number");
        let r = turso_exec(env,
            "SELECT epizod_id FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_number=?",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(n)]).await?;
        let ids: Vec<i64> = rows_of(&r).iter().map(|x| jint(x, "epizod_id")).collect();
        if ids.len() != 1 {
            return json_resp(&json!({"error": format!("{n}-qism topilmadi yoki bir nechta ({})", ids.len())}), 404);
        }
        e = ids[0];
    }
    let jr = turso_exec(env,
        "SELECT * FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=?",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await?;
    let Some(job) = first_row(&jr) else {
        return json_resp(&json!({"error": "navbatda yo'q"}), 404);
    };
    let queued_at = jint(&job, "queued_at");
    let skip = b["skip"].as_str().unwrap_or("");
    if !skip.is_empty() {
        if !QUALITIES.contains(&skip) {
            return json_resp(&json!({"error": "sifat"}), 400);
        }
        if done_list(job["done"].as_str().unwrap_or("")).is_empty() {
            return json_resp(&json!({"error": "tayyor sifat yo'q — avval navbatdan olib tashlang"}), 409);
        }
        skip_log_write(env, a, s, e, skip, 0, "admin (ilova) tomonidan o'tkazib yuborildi").await;
        turso_batch(env, &[
            ("INSERT INTO encode_q (anime_id, season_id, epizod_id, quality, queued_at, state)
              VALUES (?, ?, ?, ?, ?, 'skip')
              ON CONFLICT(anime_id, season_id, epizod_id, quality)
              DO UPDATE SET queued_at=excluded.queued_at, state='skip', runner='', lease_until=0, progress='', error=''",
             vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(skip), TursoArg::int(queued_at)]),
            ("UPDATE encode_jobs SET state='queued', runner='', lease_until=0, error=''
               WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?",
             vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(queued_at)]),
        ]).await?;
        encode_settle(env, a, s, e, queued_at).await;
        return ok(json!({"ok": true, "skipped": skip, "epizod_id": e}));
    }
    turso_batch(env, &[
        ("DELETE FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=?",
         vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]),
        ("DELETE FROM encode_q WHERE anime_id=? AND season_id=? AND epizod_id=?",
         vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]),
    ]).await?;
    ok(json!({"ok": true, "removed": true, "epizod_id": e}))
}

/// Matnlar ro'yxatini Workers AI binding orqali LLM bilan tarjima qiladi (manga tarjimasi: OCR Actions'da, tarjima shu yerda).
/// Kirish: {"texts": [...], "source": "korean", "target": "uzbek", "model": "...", "glossary": {"asl": "tarjima"}}.
/// Chiqish: {"results": [...], "model": "..."}. Model javobi tushunarsiz bo'lsa — 502 va javobning boshi (`raw`).
async fn translate_batch(env: &Env, b: &Value) -> Result<Response> {
    let texts: Vec<String> = b["texts"].as_array().map(|a| a.iter().map(|x| x.as_str().unwrap_or("").trim().chars().take(600).collect()).collect()).unwrap_or_default();
    if texts.is_empty() || texts.len() > 100 {
        return json_resp(&json!({"error": "texts: 1..100 ta matn kerak"}), 400);
    }
    let model = b["model"].as_str().map(|m| m.trim().to_string()).filter(|m| !m.is_empty() && m.len() < 80
        && m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '/' | '-' | '_' | '.' | ':')))
        .unwrap_or_else(|| "@cf/openai/gpt-oss-120b".to_string());
    let src = b["source"].as_str().unwrap_or("").chars().filter(|c| c.is_ascii_alphabetic()).take(20).collect::<String>();
    let dst = b["target"].as_str().unwrap_or("uzbek").chars().filter(|c| c.is_ascii_alphabetic()).take(20).collect::<String>();
    let ai = match env.ai("AI") {
        Ok(a) => a,
        Err(e) => return json_resp(&json!({"error": format!("AI bog'lanishi yo'q: {e}")}), 503),
    };
    let mut sys = format!(
        "Sen manga va manhwa tarjimonisan. Foydalanuvchi JSON ro'yxat beradi: har element pufakchadagi matn{}. \
         Har birini {dst} tiliga (o'zbekcha bo'lsa — lotin yozuvida) tabiiy, ma'noli va tushunarli qilib tarjima qil. \
         Matn OCR orqali o'qilgan: harflar buzilgan bo'lishi mumkin (masalan HLNTER/KLNTER = HUNTER, 4 = A, 1 = I) — ma'noga qarab o'zing to'g'rila va tarjima qil; \
         ismlarni (Sung Jin-Woo kabi) tarjima qilma. Gaplar ketma-ket dialog ekanini hisobga ol. Tovush yasovchi so'zlar va undovlarni ham mos ravishda o'gir. \
         FAQAT shu uzunlikdagi JSON ro'yxat qaytar (boshqa matnsiz): tarjimalar asl tartibda.",
        if src.is_empty() { String::new() } else { format!(" ({src} tilida)") });
    if let Some(g) = b["glossary"].as_object().filter(|g| !g.is_empty()) {
        sys.push_str(" Lug'at (aynan shunday tarjima qil): ");
        sys.push_str(&Value::Object(g.clone()).to_string());
    }
    let user = serde_json::to_string(&texts).unwrap_or_default();
    // Anthropic formatida `system` alohida maydon (xabarlar ichida emas); `@cf/...` modellari esa `system` rolini kutadi.
    // DIQQAT: `serde_json::Value` JS'ga `Map` bo'lib ketadi (AI "User Input Error" beradi) — shuning uchun struct.
    #[derive(serde::Serialize)]
    struct AiMsg { role: &'static str, content: String }
    #[derive(serde::Serialize)]
    struct AiIn {
        #[serde(skip_serializing_if = "Option::is_none")]
        system: Option<String>,
        messages: Vec<AiMsg>,
        max_tokens: u32,
    }
    let input = if model.starts_with("anthropic/") {
        AiIn { system: Some(sys), messages: vec![AiMsg { role: "user", content: user }], max_tokens: 4096 }
    } else {
        AiIn { system: None, messages: vec![AiMsg { role: "system", content: sys }, AiMsg { role: "user", content: user }], max_tokens: 4096 }
    };
    let out: Value = match ai.run(&model, input).await {
        Ok(v) => v,
        Err(e) => return json_resp(&json!({"error": e.to_string().chars().take(300).collect::<String>(), "model": model}), 502),
    };
    // Turli modellar javob shakli: `response`, OpenAI (`choices`), Anthropic (`content`).
    let text = out["response"].as_str().map(|x| x.to_string())
        .or_else(|| out["result"]["response"].as_str().map(|x| x.to_string()))
        .or_else(|| out["choices"][0]["message"]["content"].as_str().map(|x| x.to_string()))
        .or_else(|| out["content"][0]["text"].as_str().map(|x| x.to_string()))
        .unwrap_or_default();
    let parsed = text.find('[').zip(text.rfind(']'))
        .and_then(|(i, j)| if j > i { serde_json::from_str::<Vec<Value>>(&text[i..=j]).ok() } else { None });
    match parsed {
        Some(v) if v.len() == texts.len() => {
            let results: Vec<String> = v.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect();
            ok(json!({"results": results, "model": model}))
        }
        _ => json_resp(&json!({"error": "model javobi tushunarsiz yoki uzunligi mos emas", "model": model,
            "raw": out.to_string().chars().take(600).collect::<String>()}), 502),
    }
}

async fn encode_route(mut req: Request, env: &Env, path: &str, method: Method) -> Result<Response> {
    // ── ILOVA (admin) ────────────────────────────────────────
    if path == "/api/encode/queue" && method == Method::Post {
        // UZ: `X-Encode-Token` (ishonchli master kalit — agent/worker) YOKI admin sessiyasi.
        // Kerak bo'ldi: kanalda ALLAQACHON turgan asl videoni qayta yuklamasdan kodlash
        // navbatiga qo'yish (One Piece 1-qism: 27 bo'lak kanalda bor, encode ishi yo'q edi).
        if !encode_token_ok(&req, env) {
            let Some(u) = session_user(env, &bearer(&req)).await? else {
                return json_resp(&json!({"error": "unauthorized"}), 401);
            };
            // Hozircha faqat admin; keyin qism egasi ham (`orig_<id>_`).
            if !is_admin(&u) {
                return json_resp(&json!({"error": "forbidden"}), 403);
            }
        }
        let b: Value = req.json().await.unwrap_or(json!({}));
        let (a, s, e) = encode_pk(&b);
        let origin = b["origin"].as_str().unwrap_or("").trim().to_string();
        if !tg_safe_name(&origin) || !origin.starts_with("orig_") {
            return json_resp(&json!({"error": "Asl video nomi noto'g'ri"}), 400);
        }
        let okey = b["key"].as_str().unwrap_or("").trim().to_ascii_lowercase();
        let okey = if valid_file_key(&okey) { okey } else { String::new() };
        let ep = turso_exec(env,
            "SELECT epizod_id FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await?;
        if first_row(&ep).is_none() {
            return err404("Qism topilmadi");
        }
        let old = turso_exec(env,
            "SELECT origin, state FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=?",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await?;
        let old = first_row(&old);
        let same = old.as_ref().map(|o| o["origin"].as_str() == Some(origin.as_str())).unwrap_or(false);
        let state = old.as_ref().and_then(|o| o["state"].as_str().map(String::from)).unwrap_or_default();
        if same && state != "error" {
            // Xuddi shu video allaqachon navbatda/tayyor — qayta
            // boshlanmaydi (ikki marta "Saqlash" bosilsa ham).
            return ok(json!({"ok": true, "state": state}));
        }
        let now = now_ms();
        let job_sql = if same {
            // Xato bilan to'xtagan — tayyor sifatlari saqlanib, qayta
            // navbatga (o'sha tartib raqami bilan).
            "UPDATE encode_jobs SET state='queued', runner='', lease_until=0, attempts=0, error=''
              WHERE anime_id=? AND season_id=? AND epizod_id=? AND origin=?"
        } else {
            "INSERT INTO encode_jobs (anime_id,season_id,epizod_id,origin,queued_at,state,done,runner,lease_until,attempts,error)
             VALUES (?,?,?,?,?,'queued','','',0,0,'')
             ON CONFLICT(anime_id,season_id,epizod_id) DO UPDATE SET origin=excluded.origin,
                queued_at=excluded.queued_at, state='queued', done='', runner='', lease_until=0,
                attempts=0, error=''"
        };
        let job_args = if same {
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(&origin)]
        } else {
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(&origin), TursoArg::int(now)]
        };
        turso_batch(env, &[
            ("UPDATE epizod_db SET origin_video=?, origin_key=CASE WHEN ?<>'' THEN ? ELSE origin_key END,
                  origin_size=?, origin_height=?
               WHERE anime_id=? AND season_id=? AND epizod_id=?",
             vec![TursoArg::text(&origin), TursoArg::text(&okey), TursoArg::text(&okey),
                  TursoArg::int(jint(&b, "size").max(0)), TursoArg::int(jint(&b, "height").max(0)),
                  TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]),
            (job_sql, job_args),
            ("UPDATE encode_jobs SET origin_key=CASE WHEN ?<>'' THEN ? ELSE origin_key END
               WHERE anime_id=? AND season_id=? AND epizod_id=? AND origin=?",
             vec![TursoArg::text(&okey), TursoArg::text(&okey),
                  TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(&origin)]),
        ]).await?;
        // Sifat-workflow'lar: yangi ish — eski sifat yozuvlari tozalanadi, asl video balandligi ma'lum
        // bo'lsa to'g'ri kelmaydigan sifatlar darhol "skip"; xato bilan to'xtagan ish — xato sifatlar qayta ochiladi.
        if same {
            let _ = turso_exec(env,
                "UPDATE encode_q SET state='queued', runner='', lease_until=0, attempts=0, error='', progress=''
                  WHERE anime_id=? AND season_id=? AND epizod_id=? AND state='error'",
                vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await;
        } else {
            encode_reset_plan(env, a, s, e, now, jint(&b, "height").max(0)).await;
        }
        // Kalitli asl video — qism ilovada darhol ko'rinadi.
        if !okey.is_empty() {
            free_seasons_forget().await;
        }
        let n = turso_exec(env,
            "SELECT COUNT(*) AS n FROM encode_jobs WHERE state IN ('queued','running')", vec![]).await?;
        let n = first_row(&n).and_then(|r| r["n"].as_i64()).unwrap_or(1);
        // Actions'ni kutmasdan ishga tushirish (cron ham har 10 daqiqada).
        encode_kick(env).await;
        return ok(json!({"ok": true, "state": "queued", "in_queue": n}));
    }

    // Asl videoni o'chirish (ilovadagi "o'chirish" tugmasi): qism
    // yozuvidan, navbatdan va kanaldan. Ishlayotgan run'ning keyingi
    // yozuvlari 409 bilan rad etiladi (ish yo'qoldi) — u to'xtaydi.
    // Tayyor bo'lgan sifatlarga tegilmaydi.
    // Admin sessiyasi yoki `ENCODE_TOKEN` (`X-Encode-Token`) bilan.
    if path == "/api/encode/cancel" && method == Method::Post {
        if !encode_token_ok(&req, env) {
            let Some(u) = session_user(env, &bearer(&req)).await? else {
                return json_resp(&json!({"error": "unauthorized"}), 401);
            };
            if !is_admin(&u) {
                return json_resp(&json!({"error": "forbidden"}), 403);
            }
        }
        let b: Value = req.json().await.unwrap_or(json!({}));
        return encode_cancel(env, &b).await;
    }

    if path == "/api/encode/delete" && method == Method::Post {
        let Some(u) = session_user(env, &bearer(&req)).await? else {
            return json_resp(&json!({"error": "unauthorized"}), 401);
        };
        if !is_admin(&u) {
            return json_resp(&json!({"error": "forbidden"}), 403);
        }
        let b: Value = req.json().await.unwrap_or(json!({}));
        let (a, s, e) = encode_pk(&b);
        let origin = b["origin"].as_str().unwrap_or("").trim().to_string();
        if !tg_safe_name(&origin) || !origin.starts_with("orig_") {
            return json_resp(&json!({"error": "Asl video nomi noto'g'ri"}), 400);
        }
        turso_batch(env, &[
            ("UPDATE epizod_db SET origin_video='', origin_key='' WHERE anime_id=? AND season_id=? AND epizod_id=? AND origin_video=?",
             vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(&origin)]),
            ("DELETE FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=? AND origin=?",
             vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(&origin)]),
            ("DELETE FROM encode_q WHERE anime_id=? AND season_id=? AND epizod_id=?",
             vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]),
        ]).await?;
        tg_forget_file(env, &origin).await;
        return ok(json!({"ok": true}));
    }

    if path == "/api/encode/status" && method == Method::Get {
        let Some(u) = session_user(env, &bearer(&req)).await? else {
            return json_resp(&json!({"error": "unauthorized"}), 401);
        };
        if !is_admin(&u) {
            return json_resp(&json!({"error": "forbidden"}), 403);
        }
        let url = req.url()?;
        let q = |k: &str| url.query_pairs().find(|(n, _)| n == k)
            .and_then(|(_, v)| v.parse::<i64>().ok()).unwrap_or(0);
        let res = turso_exec(env,
            "SELECT epizod_id, state, done, error, queued_at FROM encode_jobs
              WHERE anime_id=? AND season_id=?",
            vec![TursoArg::int(q("anime_id")), TursoArg::int(q("season_id"))]).await?;
        let cols = res["cols"].as_array().cloned().unwrap_or_default();
        let rows = res["rows"].as_array().cloned().unwrap_or_default();
        let items: Vec<Value> = rows.iter()
            .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))).collect();
        return ok(json!({"items": items}));
    }

    // ── ADMIN PANELI: NAVBAT VA JONLI HOLAT ──────────────────
    //
    // TALAB (foydalanuvchi): admin panelida kodlanayotgan va navbatdagi
    // qismlar; "yangilash tugmasini bosganda worker oxirgi logni so'rab
    // olsin". Ikkalasi ham faqat O'QIYDI: navbat — bazadan (bitta so'rov),
    // jonli holat — Telegram'dagi qadalgan xabar va GitHub'dan.
    if (path == "/api/encode/admin" || path == "/api/encode/live") && method == Method::Get {
        let Some(u) = session_user(env, &bearer(&req)).await? else {
            return json_resp(&json!({"error": "unauthorized"}), 401);
        };
        if !is_admin(&u) {
            return json_resp(&json!({"error": "forbidden"}), 403);
        }
        if path == "/api/encode/live" {
            let mut v = encode_live(env).await;
            // TALAB (foydalanuvchi): "ilova GitHub tokenni olib to'g'ridan-
            // to'g'ri GitHub'dan statistikani olsin" — XAVFSIZ YO'L: alohida,
            // FAQAT O'QISH huquqli token (`GH_READ_TOKEN`, fine-grained,
            // "Actions: Read-only", faqat kodlash repo'si). U faqat adminga
            // beriladi va keshga tushmaydi. Asosiy (yozish huquqli)
            // `GH_ACTIONS_TOKEN` hech qachon ilovaga chiqmaydi.
            let read = tg_secret(env, "GH_READ_TOKEN");
            let repo = tg_secret(env, "GH_REPO");
            if !read.is_empty() && repo.contains('/') {
                let wfs: Vec<&str> = ENCODE_WORKFLOWS.iter().map(|(_, f)| *f).collect();
                v["gh"] = json!({"token": read, "repo": repo, "workflow": GH_WORKFLOW, "workflows": wfs});
            }
            return ok_nostore(v);
        }
        let origin = origin_of(&req);
        let res = turso_exec(env,
            "SELECT j.anime_id AS anime_id, j.season_id AS season_id, j.epizod_id AS epizod_id,
                    j.state AS state, j.queued_at AS queued_at, j.error AS error,
                    j.attempts AS attempts, j.done AS done, j.lease_until AS lease_until,
                    a.name AS anime_name, s.nomi AS nomi, s.bolim_id AS bolim_id,
                    s.photo_url AS photo_url, e.epizod_number AS epizod_number,
                    (SELECT COUNT(*) FROM encode_q w WHERE w.anime_id=j.anime_id AND w.season_id=j.season_id
                        AND w.epizod_id=j.epizod_id AND w.queued_at=j.queued_at
                        AND w.state='running' AND w.lease_until>?) AS qrun,
                    (SELECT GROUP_CONCAT(w2.quality) FROM encode_q w2 WHERE w2.anime_id=j.anime_id
                        AND w2.season_id=j.season_id AND w2.epizod_id=j.epizod_id AND w2.queued_at=j.queued_at
                        AND w2.state='running' AND w2.lease_until>?) AS running_q
               FROM encode_jobs j
               LEFT JOIN anime_db a ON a.id=j.anime_id
               LEFT JOIN season_db s ON s.anime_id=j.anime_id AND s.season_id=j.season_id
               LEFT JOIN epizod_db e ON e.anime_id=j.anime_id AND e.season_id=j.season_id
                                    AND e.epizod_id=j.epizod_id
              ORDER BY j.queued_at ASC LIMIT 300",
            vec![TursoArg::int(now_ms()), TursoArg::int(now_ms())]).await?;
        let now = now_ms();
        let (mut running, mut queue, mut errors) = (Vec::new(), Vec::new(), Vec::new());
        for r in rows_of(&res) {
            let item = resolve_fields(&origin, json!({
                "anime_id": jint(&r, "anime_id"),
                "season_id": jint(&r, "season_id"),
                "epizod_id": jint(&r, "epizod_id"),
                "anime_name": r["anime_name"].as_str().unwrap_or(""),
                "nomi": r["nomi"].as_str().unwrap_or(""),
                "bolim_id": jint(&r, "bolim_id"),
                "epizod_number": jint(&r, "epizod_number"),
                "photo_url": r["photo_url"].as_str().unwrap_or(""),
                "queued_at": jint(&r, "queued_at"),
                "attempts": jint(&r, "attempts"),
                "done": done_list(r["done"].as_str().unwrap_or("")),
                "error": r["error"].as_str().unwrap_or(""),
                // Sifat-workflow'larda hozir shu qismni tayyorlayotgan sifatlar.
                "running_q": r["running_q"].as_str().unwrap_or("").split(',').filter(|x| !x.is_empty()).collect::<Vec<_>>(),
            }), SEASON_URL_KEYS);
            match r["state"].as_str().unwrap_or("") {
                "running" if jint(&r, "lease_until") > now => running.push(item),
                "queued" if jint(&r, "qrun") > 0 => running.push(item),
                "error" => errors.push(item),
                _ => queue.push(item),
            }
        }
        return ok_nostore(json!({"running": running, "queue": queue, "errors": errors}));
    }

    // ── ACTIONS (maxfiy kalit bilan) ─────────────────────────
    if !encode_token_ok(&req, env) {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    }
    let now = now_ms();

    // Bazaga TO'G'RIDAN-TO'G'RI (CI skriptlari: video/statistika tozalash) yozilgach worker keshlari eskirib qoladi (ro'yxatlar o'zgarish belgisi bo'yicha keshlanadi,
    // belgi esa faqat worker orqali yozilganda yangilanardi). Shu yo'l hamma tegishli jadval belgilarini yangilaydi va hisoblagich keshlarini tashlaydi.
    // 1080p (eng yuqori sifat) workflow'i videoning 20%..80% oralig'idan olgan 10 ta kadr (to'liq o'lchamli JPEG, bitta SHIFRLANGAN oqim: AES-128-CTR, kalit `X-Collage-Key` sarlavhasida; tana — xom bayt, har kadr oldidan 4 bayt uzunlik): afisha o'rniga asosiy post, ALBOM (`announce::collage_post`).
    if path == "/api/encode/collage" && method == Method::Post {
        let qurl = req.url().ok();
        let q = |k: &str| qurl.as_ref().and_then(|u| u.query_pairs().find(|(x, _)| x == k).map(|(_, v)| v.to_string())).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let (a, s, e) = (q("a"), q("s"), q("e"));
        let mut req = req;
        if a == 0 || s == 0 || e == 0 {
            return json_resp(&json!({"error": "a, s, e kerak"}), 400);
        }
        let key_hex = req.headers().get("X-Collage-Key").ok().flatten().unwrap_or_default();
        let bytes = req.bytes().await?;
        return match announce::collage_post(env, a, s, e, &bytes, &key_hex).await {
            Ok(posted) => ok(json!({"ok": true, "posted": posted})),
            Err(why) => json_resp(&json!({"error": why}), 502),
        };
    }

    // Qismni kanalga QAYTA joylash (saqlangan kadrlar bilan) va natijani (yoki xato matnini) qaytarish — CI orqali (`ci/REPOST`). Admin tugmasi bilan bir xil `announce::repost`.
    // QISMMI NAVBAT BOShIGA (X-Encode-Token bilan): `encode_jobs.queued_at` boshqa kutayotgan
    // ishlarning eng kichigidan ham kichik qilinadi — kodlash run'lari FIFO bo'yicha olgani
    // uchun shu qism birinchi olinadi. `encode_q` yozuvlari (agar bo'lsa) shu kalit bilan sinxron.
    if path == "/api/encode/prioritize" && method == Method::Post {
        let b: Value = req.json().await.unwrap_or(json!({}));
        let (a, s, e) = (jint(&b, "a"), jint(&b, "s"), jint(&b, "e"));
        if a <= 0 || s <= 0 || e <= 0 {
            return json_resp(&json!({"error": "a, s, e kerak"}), 400);
        }
        let old = turso_exec(env,
            "SELECT queued_at FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=? AND state='queued'",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await?;
        let Some(old) = first_row(&old).map(|r| jint(&r, "queued_at")) else {
            return json_resp(&json!({"error": "qism kutayotgan ish topilmadi"}), 404);
        };
        let mn = first_row(&turso_exec(env,
            "SELECT MIN(queued_at) AS m FROM encode_jobs WHERE state='queued' AND NOT (anime_id=? AND season_id=? AND epizod_id=?)",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await?)
            .map(|r| jint(&r, "m")).unwrap_or(0);
        let target = if mn > 0 { mn - (now_ms() % 899) - 1 } else { 1 };
        turso_batch(env, &[
            ("UPDATE encode_jobs SET queued_at=? WHERE anime_id=? AND season_id=? AND epizod_id=? AND state='queued'",
             vec![TursoArg::int(target), TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]),
            ("UPDATE encode_q SET queued_at=? WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?",
             vec![TursoArg::int(target), TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(old)]),
        ]).await?;
        encode_kick(env).await;
        return ok_nostore(json!({"ok": true, "queued_at": target, "old": old}));
    }

    if path == "/api/encode/repost" && method == Method::Post {
        let qurl = req.url().ok();
        let q = |k: &str| qurl.as_ref().and_then(|u| u.query_pairs().find(|(x, _)| x == k).map(|(_, v)| v.to_string())).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        let (a, s, e) = (q("a"), q("s"), q("e"));
        if a == 0 || s == 0 || e == 0 {
            return json_resp(&json!({"error": "a, s, e kerak"}), 400);
        }
        return match announce::repost(env, a, s, e).await {
            Ok(()) => ok_nostore(json!({"ok": true})),
            Err(why) => json_resp(&json!({"error": why}), 502),
        };
    }

    // SINOV: telefon -> worker -> Telegram yuklash tezligi (R2'siz). Tana — xom bayt (18 MiB gacha); `?tg=1` bo'lsa Telegram'ga ham yuboriladi (va o'chiriladi).
    // Javob: qabul qilish vaqti (worker ichida) va Telegram'ga yuborish vaqti, millisekund.
    if path == "/api/encode/uptest" && method == Method::Post {
        let tg = req.url().ok().and_then(|u| u.query_pairs().find(|(k, _)| k == "tg").map(|(_, v)| v.to_string())).as_deref() == Some("1");
        let mut req = req;
        let t0 = now_ms();
        let bytes = req.bytes().await?;
        let recv_ms = now_ms() - t0;
        if bytes.len() > 20 * 1024 * 1024 {
            return json_resp(&json!({"error": "20 MiB dan katta"}), 413);
        }
        let tg_ms = if tg {
            match announce::upload_speed_probe(env, &bytes).await {
                Ok(ms) => ms,
                Err(why) => return json_resp(&json!({"error": why, "bytes": bytes.len()}), 502),
            }
        } else { 0 };
        return ok_nostore(json!({"ok": true, "bytes": bytes.len(), "recv_ms": recv_ms, "tg_ms": tg_ms}));
    }

    if path == "/api/encode/refresh" && method == Method::Post {
        let mut tables: Vec<String> = Vec::new();
        for t in ["anime_db", "season_db", "epizod_db", "watch_history_db", "users_db", "stats_hourly", "stats_daily", "encode_jobs", "encode_q", "tg_files", "ratings_db", "favorites_db"] {
            tables.push(t.to_string());
            tables.push(format!("del_{t}"));
        }
        marks_bump(env, &tables).await;
        free_seasons_forget().await;
        return ok(json!({"ok": true, "bumped": tables.len()}));
    }

    // Runner har daqiqada to'liq holat va log'ni yuboradi (`StatusPin`
    // matni) — `EncodeLive` xotirasiga yoziladi, Turso'ga EMAS.
    if path == "/api/encode/push" && method == Method::Post {
        let text = req.text().await.unwrap_or_default();
        if !text.starts_with("#arustatus") || text.len() > 16_000 {
            return json_resp(&json!({"error": "matn"}), 400);
        }
        let wq = req.headers().get("X-Encode-Quality").ok().flatten().unwrap_or_default();
        // Sifatlar (360p..1080p) yoki R2 yuklovchi (`upload`) — hammasi bitta umumiy "Holat" xabarida ko'rinadi.
        let wq = QUALITIES.iter().copied().chain(["upload"]).find(|x| *x == wq.trim());
        // Sifat-workflow: bitta DO so'rovi (holat + darvoza); eskisi: faqat oxirgi matn.
        let (ok_put, gate) = match wq {
            Some(q) => { let g = encode_live_put(env, q, &text, 2_000).await; (g.is_some(), g.unwrap_or(true)) }
            None => (encode_live_store(env, Some(text.clone())).await.is_some(), false),
        };
        // Sifat-workflow (`X-Encode-Quality`): holat sifat bo'yicha ham saqlanadi. Botdagi "Ilova uchun" xabari
        // faqat ASOSIY sifat-run'ning holati bilan yangilanadi (4 ta run bir xabarni almashtirib tursa
        // miltillaydi va Telegram cheklaydi).
        let mut bot = String::new();
        match wq {
            // Har sifat-workflow'ning o'z xabari (bosh menyudagi "Holat"): faqat shu sifatniki yangilanadi.
            Some(_) => {
                bot = livewatch::app_push_all(env, gate).await;
            }
            // Botda "Ilova uchun" holati kuzatilayotgan bo'lsa (eski usul) — o'sha xabar yangilanadi.
            None => livewatch::app_push(env, &text).await,
        }
        return ok_nostore(json!({"ok": ok_put, "bot": bot}));
    }

    // Fayl bot orqali yopiq kanalga saqlanib bazaga yozildimi (`encupload.rs`) — run tasdiqni shu bilan kutadi.
    if path == "/api/encode/committed" && method == Method::Get {
        let file = req.url().ok().and_then(|u| u.query_pairs().find(|(k, _)| k == "file").map(|(_, v)| v.to_string())).unwrap_or_default();
        return ok(json!({"ok": encupload::committed(env, &file).await}));
    }

    if path == "/api/encode/peek" && method == Method::Get {
        if encode_paused(env) {
            return ok(json!({"pending": 0, "paused": true}));
        }
        // Sifat-workflow: faqat o'z sifati bo'yicha kutayotgan qismlar (`?quality=360p`).
        let wq = req.url().ok().and_then(|u| u.query_pairs().find(|(k, _)| k == "quality").map(|(_, v)| v.to_string()))
            .and_then(|q| QUALITIES.iter().copied().find(|x| *x == q));
        if let Some(wq) = wq {
            let legacy = turso_exec(env,
                "SELECT 1 AS x FROM encode_jobs WHERE state='running' AND lease_until>? LIMIT 1",
                vec![TursoArg::int(now)]).await?;
            // Sessiyasiz workflow hech narsa o'rnatmasdan o'chadi.
            let n = if encode_sess_ok(env, wq).await && !r2::blocked(env).await { encode_pending_q(env, wq).await } else { 0 };
            return ok(json!({"pending": if first_row(&legacy).is_some() { 0 } else { n }}));
        }
        let res = turso_exec(env,
            "SELECT COUNT(*) AS n FROM encode_jobs
              WHERE state='queued' OR (state='running' AND lease_until<=?)",
            vec![TursoArg::int(now)]).await?;
        let n = first_row(&res).and_then(|r| r["n"].as_i64()).unwrap_or(0);
        return ok(json!({"pending": n}));
    }

    if method != Method::Post {
        return err404("topilmadi");
    }
    let b: Value = req.json().await.unwrap_or(json!({}));

    // Tarjima (Actions matnni yuboradi, Workers AI orqali LLM o'giradi).
    if path == "/api/encode/translate" {
        return translate_batch(env, &b).await;
    }

    // Navbat tashxisi (faqat o'qish): nega "navbatda" soni kamaymaydi.
    if path == "/api/encode/qdiag" {
        let rows = |r: Result<Value>| r.map(|v| rows_of(&v)).unwrap_or_default();
        let jobs = rows(turso_exec(env, "SELECT state, COUNT(*) AS n FROM encode_jobs GROUP BY state", vec![]).await);
        let by_done = rows(turso_exec(env,
            "SELECT (instr(done,',360p,')>0)+(instr(done,',480p,')>0)+(instr(done,',720p,')>0)+(instr(done,',1080p,')>0) AS k, COUNT(*) AS n
               FROM encode_jobs WHERE state='queued' GROUP BY k", vec![]).await);
        let qs = rows(turso_exec(env,
            "SELECT q.quality AS quality, q.state AS state, COUNT(*) AS n FROM encode_q q
               JOIN encode_jobs j ON q.anime_id=j.anime_id AND q.season_id=j.season_id AND q.epizod_id=j.epizod_id AND q.queued_at=j.queued_at
              WHERE j.state='queued' GROUP BY q.quality, q.state", vec![]).await);
        let sample = rows(turso_exec(env,
            "SELECT j.anime_id AS a, j.season_id AS s, j.epizod_id AS e, j.done AS done, j.queued_at AS qa,
                    (SELECT group_concat(q.quality||':'||q.state||':'||substr(COALESCE(q.error,''),1,40), ' | ') FROM encode_q q
                      WHERE q.anime_id=j.anime_id AND q.season_id=j.season_id AND q.epizod_id=j.epizod_id AND q.queued_at=j.queued_at) AS qs
               FROM encode_jobs j WHERE j.state='queued'
                AND (instr(j.done,',360p,')>0)+(instr(j.done,',480p,')>0)+(instr(j.done,',720p,')>0)+(instr(j.done,',1080p,')>0) >= 3
              ORDER BY j.queued_at ASC LIMIT 10", vec![]).await);
        let r2s = rows(turso_exec(env, "SELECT state, COUNT(*) AS n FROM r2_files GROUP BY state", vec![]).await);
        let mut pend = serde_json::Map::new();
        for q in QUALITIES.iter() {
            pend.insert((*q).into(), json!(encode_pending_q(env, q).await));
        }
        let live = encode_live_all(env).await;
        let up = live.get("upload").cloned().unwrap_or(Value::Null);
        let holat = livewatch::app_all_html(env).await;
        let keys: Vec<String> = live.keys().cloned().collect();
        // Har sifat holati: necha soniya oldin yangilangan va matn boshi (tashxis: holat xabari nega almashib turadi).
        let live_info: serde_json::Map<String, Value> = live.iter().map(|(k, v)| (k.clone(), json!({
            "age_s": (now - jint(v, "at")) / 1000,
            "head": v["t"].as_str().unwrap_or("").chars().take(500).collect::<String>(),
        }))).collect();
        return ok_nostore(json!({"live_info": live_info, "jobs": jobs, "queued_by_done_count": by_done, "q_states": qs, "pending": pend,
            "almost_done_sample": sample, "r2": r2s, "live_keys": keys, "live_upload": up, "now": now,
            "holat_len": holat.chars().count(), "holat": holat}));
    }

    // Qo'lda qayta boshlash: ishlayotgan hamma ish ijarasiz navbatga qaytadi
    // (`restart-autoencode.yml` run'larni bekor qilgach chaqiradi).
    if path == "/api/encode/release" {
        turso_exec(env,
            "UPDATE encode_jobs SET state='queued', runner='', lease_until=0, progress='',
                    attempts=MAX(attempts-1,0)
              WHERE state='running'", vec![]).await?;
        turso_exec(env,
            "UPDATE encode_q SET state='queued', runner='', lease_until=0, progress='',
                    attempts=MAX(attempts-1,0)
              WHERE state='running'", vec![]).await?;
        return ok(json!({"ok": true}));
    }

    // Telegram'ga yuklash navbati: bir vaqtda faqat bitta sifat-run yuklaydi (`op`: acquire | release).
    if path == "/api/encode/ulock" {
        let owner = format!("{}-{}", b["runner"].as_str().unwrap_or(""), b["wq"].as_str().unwrap_or(""));
        if owner.len() < 3 || owner.len() > 96 {
            return json_resp(&json!({"error": "owner"}), 400);
        }
        let op = if b["op"].as_str() == Some("release") { "release" } else { "acquire" };
        let ttl = (jint(&b, "ttl_s").clamp(30, 3600)) * 1000;
        let (got, info) = encode_ulock(env, op, &owner, ttl).await;
        return ok(json!({"ok": got, "info": info}));
    }

    // Run asl videoni yuklab, haqiqiy balandligini o'lchadi: bazaga yoziladi, to'g'ri kelmaydigan
    // sifatlar "skip" bo'ladi (o'lchov oldingisidan farq qilsa — qayta hisoblanadi).
    if path == "/api/encode/meta" {
        let (a, s, e) = encode_pk(&b);
        let queued_at = jint(&b, "queued_at");
        let h = jint(&b, "h");
        if h <= 0 || h > 20000 {
            return json_resp(&json!({"error": "h"}), 400);
        }
        let upd = turso_exec(env,
            "UPDATE encode_jobs SET src_h=? WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?
               AND COALESCE(src_h,0)<>? RETURNING epizod_id",
            vec![TursoArg::int(h), TursoArg::int(a), TursoArg::int(s), TursoArg::int(e),
                 TursoArg::int(queued_at), TursoArg::int(h)]).await?;
        if !rows_of(&upd).is_empty() {
            let _ = turso_exec(env,
                "UPDATE epizod_db SET origin_height=? WHERE anime_id=? AND season_id=? AND epizod_id=?
                   AND COALESCE(origin_height,0)=0",
                vec![TursoArg::int(h), TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await;
            encode_apply_plan(env, a, s, e, queued_at, h).await;
        }
        return ok(json!({"ok": true}));
    }

    if path == "/api/encode/claim" {
        let runner = b["runner"].as_str().unwrap_or("").trim().to_string();
        if runner.is_empty() || runner.len() > 64 {
            return json_resp(&json!({"error": "runner"}), 400);
        }
        if encode_paused(env) {
            return ok(json!({"none": true, "paused": true}));
        }
        // Jonli holat qaysi kanalda (`StatusPin`) — o'zgargandagina yoziladi.
        if let Some(lc) = b["log_chat"].as_i64().filter(|v| *v < 0) {
            if config_get(env, "encode_log_chat").await.as_deref() != Some(lc.to_string().as_str()) {
                config_put(env, "encode_log_chat", &lc.to_string()).await;
            }
        }
        // Sifat-workflow (`wq`): har biri o'z sifatini mustaqil, bir vaqtda tayyorlaydi.
        if let Some(wq) = encode_wq(&b) {
            // Shu sifat uchun Telegram sessiyasi ulanmagan bo'lsa — ish berilmaydi ("🔑 Yangi sessiya" bo'limi).
            // Umumiy sessiya akkaunti ID'si (bot undan fayl qabul qiladi — faqat R2 bo'lmagan zaxira yo'lida kerak).
            if let Some(uid) = b["uid"].as_i64().filter(|u| *u > 0) {
                let k = format!("sess_uid_{wq}");
                if config_get(env, &k).await.as_deref() != Some(uid.to_string().as_str()) {
                    config_put(env, &k, &uid.to_string()).await;
                }
            }
            // R2 to'lgan: kamida 1 GB joy ochilguncha yangi ish berilmaydi.
            if r2::blocked(env).await {
                return ok(json!({"none": true}));
            }
            return encode_claim_q(env, &b, wq, now).await;
        }
        // Boshqa run ishlayapti — KETMA-KET: kutiladi (sifat-workflow'lar ishlayotgan bo'lsa ham).
        let busy = turso_exec(env,
            "SELECT runner FROM encode_jobs WHERE state='running' AND lease_until>? AND runner<>? LIMIT 1",
            vec![TursoArg::int(now), TursoArg::text(&runner)]).await?;
        if first_row(&busy).is_some() {
            return ok(json!({"busy": true}));
        }
        let busy_q = turso_exec(env,
            "SELECT runner FROM encode_q WHERE state='running' AND lease_until>? LIMIT 1",
            vec![TursoArg::int(now)]).await?;
        if first_row(&busy_q).is_some() {
            return ok(json!({"busy": true}));
        }
        for _ in 0..8 {
            let res = turso_exec(env,
                "SELECT * FROM encode_jobs WHERE state='queued' OR (state='running' AND lease_until<=?)
                  ORDER BY queued_at ASC LIMIT 1",
                vec![TursoArg::int(now)]).await?;
            let Some(job) = first_row(&res) else {
                return ok(json!({"none": true}));
            };
            let (a, s, e) = encode_pk(&job);
            let queued_at = jint(&job, "queued_at");
            let origin = job["origin"].as_str().unwrap_or("").to_string();
            let pk = vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(queued_at)];
            let fail = |why: String| {
                let mut args = vec![TursoArg::text(&why)];
                args.extend(pk.clone());
                (why, args)
            };
            let fail_sql = "UPDATE encode_jobs SET state='error', runner='', lease_until=0, error=?
                             WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?";
            if jint(&job, "attempts") >= ENCODE_MAX_ATTEMPTS {
                let (why, args) = fail(format!("{ENCODE_MAX_ATTEMPTS} marta urinildi"));
                let _ = turso_exec(env, fail_sql, args).await;
                encode_notify(env, &format!("\u{274C} Kodlash to'xtadi: {a}/{s}/{e} — {}", html_escape(&why))).await;
                continue;
            }
            let ep = turso_exec(env,
                "SELECT epizod_number, created_at FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
                vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await?;
            let Some(ep) = first_row(&ep) else {
                let (_, args) = fail("Qism o'chirilgan".to_string());
                let _ = turso_exec(env, fail_sql, args).await;
                continue;
            };
            // "Anibla orqali": asl video Telegram'da emas — run uni saytdan yuklaydi.
            let anibla_raw = origin.strip_prefix("anibla:").map(|u| u.to_string());
            let anibla_url = anibla_raw.is_some().then(String::new);
            let src = if anibla_url.is_some() {
                Some(json!({"msg_id": 0, "file_key": ""}))
            } else {
                let r = turso_exec(env, "SELECT msg_id, file_key FROM tg_files WHERE file_name=?",
                    vec![TursoArg::text(&origin)]).await?;
                match first_row(&r) {
                    Some(r) => Some(r),
                    // Yangi tizim (vd): ilova asl videoni Actions orqali yuklagan — tayyor bo'lsa shu.
                    None => vd::origin_src(env, &origin).await,
                }
            };
            let Some(src) = src else {
                if origin_wait_expired(now, queued_at, jint(&ep, "created_at")) {
                    let (why, args) = fail("Asl video Telegram'da topilmadi".to_string());
                    let _ = turso_exec(env, fail_sql, args).await;
                    encode_notify(env, &format!("\u{274C} Kodlash: {a}/{s}/{e} — {why}")).await;
                    continue;
                }
                // Bot hali ko'chirmagan — tartib buzilmasin, kutiladi.
                return ok(json!({"wait": true}));
            };
            // Asl video Bot API qismlari yaroqligini tekshirish: qismlar kanaldan o'chirilgan bo'lsa
            // ish 5 marta "wrong file_id" bilan to'xtaydi — oldindan aniqlanadi va qayta yuklashga qaytadi.
            let fids = origin_fids(env, &origin).await;
            if !fids.is_empty() {
                let last = fids[fids.len() - 1].clone();
                let (mut why, mut lost) = (String::new(), false);
                for fid in [&fids[0], &last] {
                    match bot_fid_check(env, fid).await {
                        FidCheck::Ok => {}
                        FidCheck::Transient(r) => { if why.is_empty() { why = r; } },
                        FidCheck::Lost(r) => { lost = true; why = r; break; }
                    }
                }
                if lost {
                    // 30 daqiqalik tasdiq + SABAB jurnali (encode_claim_q dagi kabi).
                    let confirmed = origin_fail_confirmed(env, a, s, e).await;
                    origin_fail_log_write(env, a, s, e, &origin, &why, confirmed).await;
                    if confirmed {
                        encode_origin_lost(env, a, s, e, queued_at, &origin).await;
                    }
                    continue;
                }
                origin_fail_clear(env, a, s, e).await;
            }
            // Egallash: faqat hali hech kim olmagan bo'lsa.
            let lease = if b["no_heartbeat"].as_bool() == Some(true) {
                ENCODE_RUN_LEASE_MS
            } else {
                ENCODE_LEASE_MS
            };
            // anibla: manzil har safar yangidan (eskirmasin), nomi log uchun.
            let (anibla_url, anibla_label) = match &anibla_raw {
                Some(raw) => {
                    let (u, l) = anibla::resolve_origin(env, raw).await;
                    (Some(u), l)
                }
                None => (anibla_url, String::new()),
            };
            let mut args = vec![TursoArg::text(&runner), TursoArg::int(now + lease)];
            args.extend(pk.clone());
            args.push(TursoArg::int(now));
            let got = turso_exec(env,
                "UPDATE encode_jobs SET state='running', runner=?, lease_until=?, attempts=attempts+1
                  WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?
                    AND (state='queued' OR (state='running' AND lease_until<=?))
                  RETURNING done, attempts",
                args).await?;
            let Some(got) = first_row(&got) else {
                return ok(json!({"busy": true}));
            };
            let done = done_list(got["done"].as_str().unwrap_or(""));
            // Oldingi run yuklagan-u, jurnalga yozib ulgurmagan sifatlar.
            let mut uploaded = Vec::new();
            for q in QUALITIES {
                if done.iter().any(|d| d == q) {
                    continue;
                }
                let name = encode_file_name(a, s, e, q, queued_at);
                let r = turso_exec(env, "SELECT msg_id, file_key FROM tg_files WHERE file_name=?",
                    vec![TursoArg::text(&name)]).await?;
                if let Some(r) = first_row(&r) {
                    let key = r["file_key"].as_str().unwrap_or("").to_string();
                    if valid_file_key(&key) {
                        uploaded.push(json!({"quality": q, "file": name, "msg_id": r["msg_id"], "key": key}));
                    }
                }
            }
            // "Ilova uchun" avtomatik kuzatiladi (`livewatch::claim`): agar hech
            // narsa kuzatilmayotgan, shu bo'lim allaqachon kuzatilayotgan yoki
            // tanlov 30 daqiqadan eski bo'lsa. Avval Post/Anibla buni
            // qilardi, "Ilova uchun" qilmasdi — shu sabab uning holati
            // "o'zi yangilanmasdi": hech kim uni kuzatuvga qo'ymasdi.
            let (an, sn) = encbot_titles(env, a, s).await
                .unwrap_or_else(|| (format!("anime #{a}"), format!("bo'lim #{s}")));
            let watch_msg = encbot_api(env, "sendMessage", json!({
                "chat_id": ADMIN_TELEGRAM_ID, "parse_mode": "HTML",
                "text": format!("\u{1F4F1} <b>Ilova uchun: {}</b>\n{}, {}-qism\n\n\u{23F3} boshlanmoqda...",
                    html_escape(&an), html_escape(&sn), jint(&ep, "epizod_number")),
            })).await.ok().and_then(|v| v["message_id"].as_i64()).unwrap_or(0);
            livewatch::claim(env, livewatch::APP, ADMIN_TELEGRAM_ID, watch_msg).await;
            return ok(json!({
                "job": {
                    "anime_id": a, "season_id": s, "epizod_id": e,
                    "queued_at": queued_at, "origin": origin,
                    "epizod_number": ep["epizod_number"],
                    "attempt": got["attempts"],
                    "done": done,
                    "uploaded": uploaded,
                    "origin_msg": src["msg_id"],
                    "origin_parts": origin_parts(env, &origin).await,
                    "origin_fids": fids,
                    "origin_vd": src["vd"].as_bool().unwrap_or(false),
                    "origin_url": anibla_url.unwrap_or_default(),
                    "origin_label": anibla_label,
                    // Kanal postidagi kalit; bo'lmasa bazadagisi.
                    "origin_key": match src["file_key"].as_str().unwrap_or("") {
                        k if valid_file_key(k) => k.to_string(),
                        _ => job["origin_key"].as_str().unwrap_or("").to_string(),
                    },
                },
                "channel": tg_channel_id(env),
                // Log kanalida admin bo'lishi kerak bo'lgan botlar
                // (qadalgan holat xabarini o'qish uchun).
                "status_bots": encode_status_bots(env).await,
            }));
        }
        return ok(json!({"none": true}));
    }

    let wq = encode_wq(&b);
    let own = match wq {
        Some(q) => encode_q_own(env, &b, q).await,
        None => encode_own_job(env, &b).await,
    };
    let Some(job) = own else {
        // Ish boshqa run'ga o'tgan yoki qayta navbatga qo'yilgan.
        return json_resp(&json!({"error": "job_lost"}), 409);
    };
    let (a, s, e) = encode_pk(&job);
    let queued_at = jint(&job, "queued_at");
    let pk = || vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::int(queued_at)];

    // R2 oraliq ombori (`r2.rs`): kodlovchi tayyor faylni R2'ga to'g'ridan-to'g'ri yozadi (worker imzolangan havola beradi).
    if path == "/api/encode/r2put" || path == "/api/encode/r2ready" {
        let Some(q) = wq else { return json_resp(&json!({"error": "sifat"}), 400) };
        let kind = b["kind"].as_str().unwrap_or("");
        let file = b["file"].as_str().unwrap_or("");
        let key = b["key"].as_str().unwrap_or("").to_ascii_lowercase();
        let size = jint(&b, "size");
        let name_ok = match kind {
            "mp4" => file == encode_file_name(a, s, e, q, queued_at),
            _ => false,
        };
        if !name_ok || size <= 0 || (path == "/api/encode/r2put" && !valid_file_key(&key)) {
            return json_resp(&json!({"error": "fayl"}), 400);
        }
        if path == "/api/encode/r2put" {
            return match r2::register(env, (a, s, e), queued_at, q, kind, file, &key, size).await {
                // `url` (to'g'ridan-to'g'ri PUT) yoki `upload_id` + `part_size` (worker orqali multipart).
                Ok(mut v) => { v["ok"] = json!(true); ok(v) }
                // R2'da joy yo'q: kodlovchi bo'shaguncha kutadi (yuklovchi workflow fayllarni olib borib o'chiradi).
                Err("full") => ok(json!({"ok": false, "wait": true})),
                Err(_) => json_resp(&json!({"error": "r2"}), 503),
            };
        }
        return match r2::mark_ready(env, file, size, &b["parts"]).await {
            Ok(()) => ok(json!({"ok": true})),
            Err(e) => json_resp(&json!({"error": e}), 409),
        };
    }

    // Asl videoni run'ga BOT orqali beradi (xavfsizlik): bot yopiq kanaldagi videoni shu sifatning sessiya akkaunti
    // chatiga `copyMessage` qiladi (izoh `ARUORIG|<nom>`); run uni shu chatdan yuklab oladi va o'chiradi.
    if path == "/api/encode/origin" {
        let Some(q) = wq else { return json_resp(&json!({"error": "sifat"}), 400) };
        let mut uid: i64 = config_get(env, &format!("sess_uid_{q}")).await.and_then(|v| v.parse().ok()).unwrap_or(0);
        // Yuklovchi akkaunt (botdagi "🗂 Yuklovchi sessiyalar"): asl video ASOSIY akkauntga emas, shu akkaunt chatiga nusxalanadi. Faqat ro'yxatdagi uid qabul qilinadi.
        if let Some(want) = b["uid"].as_i64().filter(|u| *u > 0) {
            let pool = config_get(env, "sess_pool").await.unwrap_or_default();
            let all = config_get(env, "sess_uid_upload_all").await.unwrap_or_default();
            let ok_pool = serde_json::from_str::<Vec<Value>>(&pool).unwrap_or_default().iter().any(|x| x["uid"].as_i64() == Some(want))
                || all.split(',').any(|x| x.trim().parse::<i64>().ok() == Some(want));
            if ok_pool {
                uid = want;
            }
        }
        let origin = job["origin"].as_str().unwrap_or("").to_string();
        let msg = turso_exec(env, "SELECT msg_id FROM tg_files WHERE file_name=?", vec![TursoArg::text(&origin)]).await.ok()
            .and_then(|r| first_row(&r)).map(|r| jint(&r, "msg_id")).unwrap_or(0);
        let channel = tg_channel_id(env);
        if uid <= 0 || msg <= 0 || channel == 0 {
            return json_resp(&json!({"error": "origin"}), 400);
        }
        let tag = format!("ARUORIG|{origin}");
        return match tg_api(env, "copyMessage", json!({
            "chat_id": uid, "from_chat_id": channel, "message_id": msg,
            "caption": tag, "disable_notification": true,
        })).await {
            Ok(_) => ok(json!({"ok": true, "tag": tag})),
            Err(e) => json_resp(&json!({"error": e.to_string().chars().take(200).collect::<String>()}), 502),
        };
    }

    if path == "/api/encode/heartbeat" {
        // Jarayon matni (`enc|1080p|37|1|4`, `download`, `upload|720p|2|4`) —
        // faqat xavfsiz belgilar, qisqa.
        let prog: String = b["progress"].as_str().unwrap_or("").chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '|' | '_' | '-' | '.'))
            .take(120).collect();
        let mut args = vec![TursoArg::int(now + ENCODE_LEASE_MS), TursoArg::text(&prog)];
        if let Some(q) = wq {
            args.extend(pk());
            args.push(TursoArg::text(q));
            turso_exec(env,
                "UPDATE encode_q SET lease_until=?, progress=? WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=? AND quality=?",
                args).await?;
            return ok(json!({"ok": true}));
        }
        args.extend(pk());
        turso_exec(env,
            "UPDATE encode_jobs SET lease_until=?, progress=? WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?",
            args).await?;
        return ok(json!({"ok": true}));
    }

    if path == "/api/encode/quality" {
        let q = b["quality"].as_str().unwrap_or("");
        if !QUALITIES.contains(&q) || wq.map(|w| w != q).unwrap_or(false) {
            return json_resp(&json!({"error": "sifat"}), 400);
        }
        let file = b["file"].as_str().unwrap_or("");
        let key = b["key"].as_str().unwrap_or("").to_ascii_lowercase();
        let size = jint(&b, "size");
        if file != encode_file_name(a, s, e, q, queued_at) || !valid_file_key(&key) || size <= 0 {
            return json_resp(&json!({"error": "fayl"}), 400);
        }
        let done = encode_commit_quality(env, (a, s, e), queued_at, q, file, &key, size, jint(&b, "msg_id"),
            wq.is_some(), job["done"].as_str().unwrap_or("")).await?;
        return ok(json!({"ok": true, "done": done}));
    }

    if path == "/api/encode/finish" {
        if let Some(q) = wq {
            return encode_finish_q(env, &b, &job, q).await;
        }
        let done = done_list(job["done"].as_str().unwrap_or(""));
        let num = turso_exec(env,
            "SELECT epizod_number FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await.ok()
            .and_then(|r| first_row(&r)).and_then(|r| r["epizod_number"].as_i64()).unwrap_or(0);
        if b["ok"].as_bool() == Some(true) && !done.is_empty() {
            // Hamma sifat tayyor — asl video va unga tegishli HAMMA narsa
            // o'chadi (foydalanuvchi talabi): qism yozuvidagi asl video
            // ustunlari, navbatdagi ish yozuvi, `tg_files` qatori va
            // yopiq kanaldagi post.
            let origin = job["origin"].as_str().unwrap_or("").to_string();
            turso_batch(env, &[
                ("UPDATE epizod_db SET origin_video='', origin_key='', origin_size=0, origin_height=0
                   WHERE anime_id=? AND season_id=? AND epizod_id=? AND origin_video=?",
                 vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(&origin)]),
                ("DELETE FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?", pk()),
                ("DELETE FROM encode_q WHERE anime_id=? AND season_id=? AND epizod_id=?",
                 vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]),
            ]).await?;
            if origin.starts_with("orig_") {
                tg_forget_file(env, &origin).await;
            }
            let (an, sn) = encbot_titles(env, a, s).await
                .unwrap_or_else(|| (format!("anime #{a}"), format!("bo'lim #{s}")));
            encode_notify(env, &format!(
                "\u{2705} Kodlash tugadi: <b>{}</b>, {}, {num}-qism.\nTayyor sifatlar: {}\nAsl video o'chirildi.",
                html_escape(&an), html_escape(&sn), done.join(", "))).await;
            return ok(json!({"ok": true}));
        }
        // Run BEKOR QILINDI (qo'lda yoki tizim): ish urinish sanalmasdan,
        // xatosiz navbatga qaytadi va keyingi run darhol olishi mumkin.
        if b["cancelled"].as_bool() == Some(true) {
            turso_exec(env,
                "UPDATE encode_jobs SET state='queued', runner='', lease_until=0, progress='',
                        attempts=MAX(attempts-1,0)
                  WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?", pk()).await?;
            return ok(json!({"ok": true, "retry": true}));
        }
        let why: String = b["error"].as_str().unwrap_or("noma'lum xato").chars().take(300).collect();
        // Asl video qismlari kanaldan o'chgan: ish QAYTA YUKLASHGA qaytariladi (`encode_origin_lost`)
        // — 30 daqiqalik TASDIQdan keyin (vaqtinchalik xatolar bekorga qayta yuklatmasin;
        // tasdiqlanmaganda oddiy xato sifatida navbatga qaytadi).
        let lost_flag2 = b["origin_lost"].as_bool() == Some(true)
            || why.contains("wrong file_id") || why.contains("wrong file id")
            || why.contains("temporarily unavailable");
        let lost_confirmed2 = lost_flag2 && origin_fail_confirmed(env, a, s, e).await;
        if lost_flag2 {
            origin_fail_log_write(env, a, s, e, job["origin"].as_str().unwrap_or(""), &why, lost_confirmed2).await;
        }
        if lost_confirmed2 {
            let o = job["origin"].as_str().unwrap_or("").to_string();
            if encode_origin_lost(env, a, s, e, queued_at, &o).await {
                return ok(json!({"ok": true, "retry": false}));
            }
        }
        let give_up = (b["fatal"].as_bool() == Some(true) && !lost_flag2) || jint(&job, "attempts") >= ENCODE_MAX_ATTEMPTS;
        let mut args = vec![TursoArg::text(if give_up { "error" } else { "queued" }), TursoArg::text(&why)];
        args.extend(pk());
        turso_exec(env,
            "UPDATE encode_jobs SET state=?, runner='', lease_until=0, error=?
              WHERE anime_id=? AND season_id=? AND epizod_id=? AND queued_at=?", args).await?;
        if give_up {
            encode_notify(env, &format!(
                "\u{274C} Kodlash to'xtadi: anime #{a}, bo'lim #{s}, {num}-qism — {}", html_escape(&why))).await;
        }
        return ok(json!({"ok": true, "retry": !give_up}));
    }

    err404("topilmadi")
}

// ══════════════════════════════════════════════════════════════
//  KODLASH BOTI (ikkinchi Telegram bot) VA AVTO-ISHGA TUSHIRISH
// ══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): "workerga yana bitta telegram bot ulash
// kerak — bu botda faqat anime va bo'limi qo'shilgan animelarga
// avto-kodlash uchun qism qo'shsa bo'ladigan qil"; "qism raqamini
// so'rasin"; "qism bor bo'lsa qayta kodlansin, qismlarni almashtirsa
// bo'ladigan qil"; "sifatlar tayyor bo'lmaguncha original fayldan
// ko'rsatilib tursin"; "cron har 10 daqiqada navbatni va Actions
// ishlayotganini tekshirsin".
//
// BOT (`ENCODE_BOT_TOKEN`, webhook `/api/telegram/encode-bot`):
//   * faqat admin (`ADMIN_TELEGRAM_ID`) — boshqalarga javob yo'q;
//   * yangi anime yoki bo'lim YARATMAYDI: ro'yxatda faqat kamida
//     bitta bo'limi bor animelar;
//   * /start -> anime -> bo'lim. Tanlangan bo'lim `app_config.encbot_target`
//     da turadi; keyin yuborilgan/forward qilingan HAR BIR video
//     navbatdagi qism bo'ladi (raqam avtomatik, reply shart emas);
//   * video kanalga `copyMessage` bilan ko'chadi (fayl worker'dan
//     o'tmaydi, hajm chegarasi yo'q). Bot kanalda ADMIN bo'lishi shart;
//   * qism bor bo'lsa — ALMASHTIRILADI: eski sifatlar o'chadi, yangi
//     asl video navbatga qo'yiladi. Kodlanguncha ilovada asl video
//     ko'rsatiladi (`with_origin`).
//
// YANGILANISH (foydalanuvchi talabi): qism raqami SO'RALMAYDI va
// javob (reply) shart emas — bo'lim tanlangach har bir yuborilgan yoki
// forward qilingan video navbatdagi qism bo'ladi; raqamni kerak bo'lsa
// ilovadan o'zgartiradi.
//
// Asl video botga oddiy Telegram fayli bo'lib keladi — ilova
// yuklaydiganidek shifrlanmaydi (bot faylni o'qimaydi, faqat
// ko'chiradi). U faqat kodlanguncha turadi va `finish` da o'chadi.
//
// CRON (har 10 daqiqa, `encode_kick`): navbatda ish bor-u, hech bir
// run uni ushlab turmagan bo'lsa (ijara yo'q yoki eskirgan) va
// GitHub'da `encode.yml` ishlamayotgan/kutmayotgan bo'lsa — uni
// `workflow_dispatch` bilan ishga tushiradi. Kerak: `GH_ACTIONS_TOKEN`
// (token, "Actions: Read and write") va `GH_REPO` (`owner/repo`).
// Run 4 soatdan keyin yangi ish olmaydi (START_BUDGET_MIN), 5 soatda
// majburan to'xtaydi (timeout-minutes) — keyingi cron uni yangidan
// ishga tushiradi.

const ENCBOT_PATH: &str = "/api/telegram/encode-bot";
/// Anime ro'yxatining bir sahifasi.
const ENCBOT_PAGE: i64 = 10;
const GH_WORKFLOW: &str = "encode.yml";

fn encbot_token(env: &Env) -> String {
    tg_secret(env, "ENCODE_BOT_TOKEN")
}

async fn encbot_api(env: &Env, method: &str, body: Value) -> Result<Value> {
    let token = encbot_token(env);
    if token.is_empty() {
        return Err(Error::RustError("ENCODE_BOT_TOKEN yo'q".into()));
    }
    tg_api_tok(&token, method, body).await
}

async fn encbot_send(env: &Env, chat: i64, text: &str, markup: Option<Value>) {
    let mut body = json!({
        "chat_id": chat, "text": text, "parse_mode": "HTML",
        "disable_web_page_preview": true,
    });
    if let Some(m) = markup {
        body["reply_markup"] = m;
    }
    let _ = encbot_api(env, "sendMessage", body).await;
}


fn rows_of(res: &Value) -> Vec<Value> {
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    res["rows"].as_array().cloned().unwrap_or_default().iter()
        .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
        .collect()
}

/// Qism raqamlari qisqa ko'rinishda: `1–12, 14, 20–21`.
fn number_ranges(nums: &[i64]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < nums.len() {
        let start = nums[i];
        let mut end = start;
        while i + 1 < nums.len() && nums[i + 1] == end + 1 {
            i += 1;
            end = nums[i];
        }
        out.push(if start == end { start.to_string() } else { format!("{start}\u{2013}{end}") });
        i += 1;
    }
    if out.is_empty() { "yo'q".to_string() } else { out.join(", ") }
}

async fn encbot_titles(env: &Env, a: i64, s: i64) -> Option<(String, String)> {
    let res = turso_many(env, &[
        ("SELECT name FROM anime_db WHERE id=?", vec![TursoArg::int(a)]),
        ("SELECT nomi, bolim_id FROM season_db WHERE anime_id=? AND season_id=?",
         vec![TursoArg::int(a), TursoArg::int(s)]),
    ]).await.ok()?;
    let anime = first_row(res.first()?)?;
    let season = first_row(res.get(1)?)?;
    let an = anime["name"].as_str().unwrap_or("").trim().to_string();
    let sn = season["nomi"].as_str().unwrap_or("").trim().to_string();
    let bid = jint(&season, "bolim_id");
    let sn = if sn.is_empty() { format!("{bid}-bo'lim") } else { format!("{bid}-bo'lim: {sn}") };
    Some((if an.is_empty() { format!("#{a}") } else { an }, sn))
}

/// Pastdan chiqadigan tugmalar (reply keyboard) — inline tugmalarda
/// uzun nomlar kesilib qolardi (foydalanuvchi talabi). Tugma bosilganda
/// uning MATNI keladi; kerakli raqam matn oxiridagi `#...` da turadi.
fn encbot_keyboard(rows: Vec<Vec<String>>) -> Value {
    let kb: Vec<Value> = rows.into_iter()
        .map(|r| json!(r.into_iter().map(|t| json!({"text": t})).collect::<Vec<_>>()))
        .collect();
    // `is_persistent` YO'Q: aks holda Telegram yozish joyidagi tugmalarni
    // yashirish/ko'rsatish belgisini chiqarmaydi (foydalanuvchi talabi).
    json!({"keyboard": kb, "resize_keyboard": true})
}

const ENCBOT_BTN_ANIMES: &str = "\u{2B05}\u{FE0F} Animelar";
const ENCBOT_BTN_TRANSLATORS: &str = "\u{2B05}\u{FE0F} Tarjimonlar";

/// 0-qadam: tarjimonlar ro'yxati (Tarjimon -> Anime -> Bo'lim -> Qism). Tanlangan tarjimon `app_config.encbot_tr` da turadi ("0" — tarjimonsiz).
async fn encbot_translator_page(env: &Env) -> (String, Value) {
    let res = turso_exec(env,
        "SELECT t.id, t.name, (SELECT COUNT(*) FROM anime_db a WHERE a.translator_id=t.id AND EXISTS (SELECT 1 FROM season_db s WHERE s.anime_id=a.id)) AS n
           FROM translator_db t ORDER BY t.id", vec![]).await;
    let mut rows = res.map(|r| rows_of(&r)).unwrap_or_default();
    // Tarjimonsiz (bo'limi bor) animelar bo'lsa — alohida qator.
    let un = turso_exec(env,
        "SELECT COUNT(*) AS n FROM anime_db a WHERE (COALESCE(a.translator_id,0)=0 OR a.translator_id NOT IN (SELECT id FROM translator_db))
           AND EXISTS (SELECT 1 FROM season_db s WHERE s.anime_id=a.id)", vec![]).await
        .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "n")).unwrap_or(0);
    if un > 0 {
        rows.push(json!({"id": 0, "name": "Tarjimonsiz", "n": un}));
    }
    let mut kb: Vec<Vec<String>> = vec![vec![ENCBOT_BTN_STATUS.to_string(), postbot::BTN_HOME.to_string()]];
    if rows.is_empty() {
        return ("Hali tarjimon qo'shilmagan.\nAvval ilovada Admin \u{2192} Animelarni boshqarish orqali tarjimon, anime va bo'lim qo'shing, keyin shu yerga qayting.".into(), encbot_keyboard(kb));
    }
    for r in &rows {
        let id = jint(r, "id");
        let name = r["name"].as_str().unwrap_or("").trim().to_string();
        let twin = rows.iter().filter(|x| x["name"].as_str().unwrap_or("").trim() == name).count() > 1;
        let label = if name.is_empty() || twin { format!("\u{1F464} {name} (#{id}) \u{2014} {} ta anime", jint(r, "n")) } else { format!("\u{1F464} {name} \u{2014} {} ta anime", jint(r, "n")) };
        kb.push(vec![label]);
    }
    ("\u{1F464} Qaysi tarjimonning animesiga qism qo'shmoqchisiz?\n\nPastdagi tugmalardan birini bosing.".into(), encbot_keyboard(kb))
}
const ENCBOT_BTN_STATUS: &str = "\u{1F4CB} Holat";

/// 1-qadam: bo'limi bor animelar ro'yxati.
async fn encbot_anime_page(env: &Env, page: i64) -> (String, Value) {
    let page = page.max(0);
    // Tarjimon tanlanmagan bo'lsa — avval tarjimonlar ro'yxati.
    let Some(tr) = config_get(env, "encbot_tr").await.and_then(|v| v.trim().parse::<i64>().ok()) else {
        return encbot_translator_page(env).await;
    };
    let res = turso_exec(env,
        "SELECT a.id, a.name FROM anime_db a
          WHERE EXISTS (SELECT 1 FROM season_db s WHERE s.anime_id=a.id)
            AND (CASE WHEN ?3 = 0 THEN (COALESCE(a.translator_id,0)=0 OR a.translator_id NOT IN (SELECT id FROM translator_db)) ELSE a.translator_id = ?3 END)
          ORDER BY MAX(COALESCE(a.created_at,0), COALESCE((SELECT MAX(MAX(COALESCE(s.last_ep_at,0), COALESCE(s.created_at,0))) FROM season_db s WHERE s.anime_id=a.id),0)) DESC, a.id DESC
          LIMIT ?1 OFFSET ?2",
        vec![TursoArg::int(ENCBOT_PAGE + 1), TursoArg::int(page * ENCBOT_PAGE), TursoArg::int(tr)]).await;
    let rows = res.map(|r| rows_of(&r)).unwrap_or_default();
    if rows.is_empty() && page == 0 {
        return ("Bu tarjimonda hali bo'limi bor anime yo'q.\nAvval ilovada shu tarjimonga anime va uning bo'limini qo'shing, \
                 keyin shu yerga qayting.".into(),
            encbot_keyboard(vec![vec![ENCBOT_BTN_TRANSLATORS.to_string()], vec![ENCBOT_BTN_STATUS.to_string(), postbot::BTN_HOME.to_string()]]));
    }
    let shown: Vec<&Value> = rows.iter().take(ENCBOT_PAGE as usize).collect();
    // "Holat" — eng tepada (foydalanuvchi talabi).
    let mut kb: Vec<Vec<String>> = vec![vec![ENCBOT_BTN_STATUS.to_string(), postbot::BTN_HOME.to_string()], vec![ENCBOT_BTN_TRANSLATORS.to_string()]];
    kb.extend(shown.iter().map(|r| {
        let id = jint(r, "id");
        let name = r["name"].as_str().unwrap_or("").trim().to_string();
        // Nom takrorlansa (yoki bo'sh bo'lsa) — ajratish uchun raqami ham.
        let twin = shown.iter().filter(|x| x["name"].as_str().unwrap_or("").trim() == name).count() > 1;
        if name.is_empty() || twin {
            vec![format!("\u{1F3AC} {name} (#{id})")]
        } else {
            vec![format!("\u{1F3AC} {name}")]
        }
    }));
    let mut nav = Vec::new();
    if page > 0 {
        nav.push(format!("\u{25C0}\u{FE0F} Oldingi: {}-sahifa", page));
    }
    if rows.len() as i64 > ENCBOT_PAGE {
        nav.push(format!("Keyingi: {}-sahifa \u{25B6}\u{FE0F}", page + 2));
    }
    if !nav.is_empty() {
        kb.push(nav);
    }
    ("\u{1F3AC} Qaysi animega yangi qism qo'shmoqchisiz?\n\n\
      Pastdagi tugmalardan birini bosing. Tugmalar ko'rinmasa — yozish joyining \
      o'ng tomonidagi to'rt kvadratli belgini bosing.".into(), encbot_keyboard(kb))
}

/// 2-qadam: animening bo'limlari.
async fn encbot_seasons(env: &Env, a: i64) -> (String, Value) {
    let res = turso_many(env, &[
        ("SELECT name FROM anime_db WHERE id=?", vec![TursoArg::int(a)]),
        ("SELECT season_id, bolim_id, nomi, epizod_count FROM season_db WHERE anime_id=? ORDER BY COALESCE(NULLIF(bolim_id,0), season_id) DESC, season_id DESC",
         vec![TursoArg::int(a)]),
    ]).await;
    let back = vec![ENCBOT_BTN_ANIMES.to_string()];
    let Ok(res) = res else {
        return ("\u{274C} Ma'lumotni olib bo'lmadi. Birozdan keyin qayta urinib ko'ring.".into(), encbot_keyboard(vec![back]));
    };
    let name = res.first().and_then(first_row)
        .and_then(|r| r["name"].as_str().map(String::from)).unwrap_or_default();
    let seasons = res.get(1).map(rows_of).unwrap_or_default();
    if seasons.is_empty() {
        return ("Bu animeda hali bo'lim yo'q. Avval ilovada bo'lim qo'shing.".into(), encbot_keyboard(vec![back]));
    }
    let mut kb: Vec<Vec<String>> = seasons.iter().map(|r| {
        let nomi = r["nomi"].as_str().unwrap_or("").trim().to_string();
        vec![format!("\u{1F4C2} {}-bo'lim{} \u{2014} {} ta qism", jint(r, "bolim_id"),
            if nomi.is_empty() { String::new() } else { format!(": {nomi}") }, jint(r, "epizod_count"))]
    }).collect();
    kb.push(back);
    (format!("\u{1F3AC} <b>{}</b>\n\nQaysi bo'limga qism qo'shamiz?", html_escape(&name)), encbot_keyboard(kb))
}

/// Bo'limdagi qism raqamlari (o'sish tartibida).
async fn encbot_numbers(env: &Env, a: i64, s: i64) -> Vec<i64> {
    turso_exec(env,
        "SELECT epizod_number FROM epizod_db WHERE anime_id=? AND season_id=? ORDER BY epizod_number ASC",
        vec![TursoArg::int(a), TursoArg::int(s)]).await
        .map(|r| rows_of(&r).iter().map(|x| jint(x, "epizod_number")).collect())
        .unwrap_or_default()
}

const ENCBOT_BTN_ADD: &str = "\u{2795} Yangi qism qo'shish";
/// "Yangi qism qo'shish" / qism almashtirishda: videoni anibla.uz dan olish (`anibla.rs`).
pub(crate) const ENCBOT_BTN_ANIBLA: &str = "\u{1F39E} Anibla orqali";

/// 3-qadam: bo'lim tanlandi — pastda: tepada "Yangi qism qo'shish", ostida
/// qismlar (eng yangisi tepada, 1-qism eng pastda). Qism tugmasi — o'sha
/// qismni yangi video bilan ALMASHTIRISH. Bo'lim `app_config.encbot_season`
/// da, rejim `encbot_target` da (`a/s` — qo'shish, `a/s/n` — almashtirish,
/// bo'sh — hali tanlanmagan).
async fn encbot_select(env: &Env, chat: i64, a: i64, s: i64) {
    let Some((an, sn)) = encbot_titles(env, a, s).await else {
        encbot_send(env, chat, "\u{274C} Anime yoki bo'lim topilmadi.", None).await;
        return;
    };
    config_put(env, "encbot_season", &format!("{a}/{s}")).await;
    config_put(env, "encbot_target", "").await;
    let nums = encbot_numbers(env, a, s).await;
    let mut kb: Vec<Vec<String>> = vec![vec![ENCBOT_BTN_ADD.to_string()]];
    let mut desc: Vec<i64> = nums.clone();
    desc.sort_unstable_by(|x, y| y.cmp(x));
    desc.dedup();
    for chunk in desc.chunks(3) {
        kb.push(chunk.iter().map(|n| format!("\u{1F39E} {n}-qism")).collect());
    }
    encbot_send(env, chat, &format!(
        "\u{1F4C2} <b>{}</b>, {}\n\u{1F4DA} Hozir bor qismlar: {}\n\n\
         \u{2795} Yangi qism qo'shish uchun pastdagi \u{00AB}Yangi qism qo'shish\u{00BB} tugmasini bosing.\n\
         \u{1F501} Qismning videosini almashtirish uchun pastdan o'sha qism tugmasini bosing.\n\
         \u{21A9}\u{FE0F} Boshqa anime tanlash: /start",
        html_escape(&an), html_escape(&sn), number_ranges(&nums)), Some(encbot_keyboard(kb))).await;
}

/// Tanlangan bo'lim (`encbot_season`).
async fn encbot_season(env: &Env) -> Option<(i64, i64)> {
    let v: Vec<i64> = config_get(env, "encbot_season").await.unwrap_or_default()
        .split('/').filter_map(|p| p.parse().ok()).collect();
    match v.as_slice() {
        [a, s] => Some((*a, *s)),
        _ => None,
    }
}

/// "Yangi qism qo'shish" bosildi.
async fn encbot_mode_add(env: &Env, chat: i64) {
    let Some((a, s)) = encbot_season(env).await else {
        encbot_send(env, chat, "Avval anime va bo'limni tanlang: /start", None).await;
        return;
    };
    config_put(env, "encbot_target", &format!("{a}/{s}")).await;
    let next = encbot_numbers(env, a, s).await.iter().max().copied().unwrap_or(0) + 1;
    encbot_send(env, chat, &format!(
        "\u{1F4E4} Endi videolarni shu yerga yuboring yoki boshqa kanaldan uzating (forward).\n\
         Har bir video navbatdagi qism bo'lib qo'shiladi: {next}-qism, {}-qism va hokazo.\n\n\
         \u{1F39E} Yoki pastdagi \u{00AB}Anibla orqali\u{00BB} tugmasi: anibla.uz dan anime va qismni \
         tanlaysiz, eng yuqori sifati yuklanib, shu bo'limga qo'shiladi va kodlanadi.\n\n\
         \u{270F}\u{FE0F} Qism raqamini keyin ilovadan o'zgartirish mumkin.", next + 1),
        Some(encbot_keyboard(vec![vec![ENCBOT_BTN_ANIBLA.to_string()], vec![postbot::BTN_HOME.to_string()]]))).await;
}

/// Qism tugmasi bosildi — keyingi video shu qismni almashtiradi.
async fn encbot_mode_replace(env: &Env, chat: i64, n: i64) {
    let Some((a, s)) = encbot_season(env).await else {
        encbot_send(env, chat, "Avval anime va bo'limni tanlang: /start", None).await;
        return;
    };
    config_put(env, "encbot_target", &format!("{a}/{s}/{n}")).await;
    encbot_send(env, chat, &format!(
        "\u{1F501} <b>{n}-qism</b> uchun yangi videoni yuboring yoki uzating.\n\
         Eski video va uning sifatlari o'chiriladi, yangisi qayta kodlanadi.\n\n\
         \u{1F39E} Yoki \u{00AB}Anibla orqali\u{00BB} \u{2014} videoni anibla.uz dan olish."),
        Some(encbot_keyboard(vec![vec![ENCBOT_BTN_ANIBLA.to_string()], vec![postbot::BTN_HOME.to_string()]]))).await;
}

/// 5-qadam: video keldi — kanalga, qism yozuviga va navbatga.
async fn encbot_video(env: &Env, msg: &Value, a: i64, s: i64, n: i64) {
    let chat = msg["chat"]["id"].as_i64().unwrap_or(0);
    let msg_id = msg["message_id"].as_i64().unwrap_or(0);
    let (media, is_video) = if msg["video"].is_object() {
        (&msg["video"], true)
    } else {
        (&msg["document"], false)
    };
    let mime = media["mime_type"].as_str().unwrap_or("").to_ascii_lowercase();
    let fname = media["file_name"].as_str().unwrap_or("").to_ascii_lowercase();
    let ext = fname.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_default();
    let video_ext = ["mp4", "mkv", "mov", "avi", "webm", "m4v", "ts"];
    if !is_video && !mime.starts_with("video/") && !video_ext.contains(&ext.as_str()) {
        encbot_send(env, chat, "\u{274C} Bu video emas. Iltimos, video faylni yuboring yoki uzating.", None).await;
        return;
    }
    let ext = if video_ext.contains(&ext.as_str()) { ext } else { "mp4".to_string() };
    let size = media["file_size"].as_i64().unwrap_or(0).max(0);
    let height = media["height"].as_i64().unwrap_or(0).max(0);
    let channel = tg_channel_id(env);
    if channel == 0 {
        encbot_send(env, chat, "\u{274C} TG_CHANNEL_ID sozlanmagan.", None).await;
        return;
    }
    if encbot_titles(env, a, s).await.is_none() {
        encbot_send(env, chat, "\u{274C} Anime yoki bo'lim topilmadi (o'chirilgan bo'lishi mumkin).", None).await;
        return;
    }
    let now = now_ms();
    let origin = format!("orig_bot_{a}_{s}_{n}_{now}.{ext}");
    // Kanalga NUSXA (fayl qayta yuklanmaydi). Izoh = fayl nomi.
    let copied = encbot_api(env, "copyMessage", json!({
        "chat_id": channel, "from_chat_id": chat, "message_id": msg_id,
        "caption": origin, "disable_notification": true,
    })).await;
    let ch_msg = match copied {
        Ok(c) => c["message_id"].as_i64().unwrap_or(0),
        Err(e) => {
            encbot_send(env, chat, &format!(
                "\u{274C} Videoni yopiq kanalga ko'chirib bo'lmadi.\nBot kanalda admin ekanini tekshiring.\n\nXato: <code>{}</code>",
                html_escape(&e.to_string())), None).await;
            return;
        }
    };
    if ch_msg <= 0 {
        encbot_send(env, chat, "\u{274C} Kanalga ko'chirib bo'lmadi.", None).await;
        return;
    }
    let line = encbot_register(env, a, s, n, &origin, ch_msg, size, height).await;
    encbot_send(env, chat, &line, None).await;
}

/// Yopiq kanaldagi video (`ch_msg`) qismning asl videosi bo'ladi: `tg_files`,
/// qism yozuvi (yangi yoki almashtirilgan) va kodlash navbati. Natija — bot
/// xabari matni. `encbot_video` (botga yuborilgan video) va `anibla.rs`
/// ("Anibla orqali") shu bilan.
///
/// `ch_msg == 0` — asl video Telegram'da YO'Q: `origin` = `anibla:<HLS manzil>`,
/// kodlash run'i uni saytdan o'zi yuklab, darhol kodlaydi (2 GB chegarasi yo'q).
/// Bunda qismda asl video ko'rsatilmaydi (`origin_video` bo'sh).
pub(crate) async fn encbot_register(env: &Env, a: i64, s: i64, n: i64, origin: &str, ch_msg: i64, size: i64, height: i64) -> String {
    let now = now_ms();
    // Qayta yuklangan shu qismmi (`encode_origin_lost` belgilagan)? Tayyor sifatlari saqlanib qolsin —
    // faqat yetishmagan sifatlar kodlanadi va tayyor sifat fayllari O'CHIRILMAYDI.
    let redo = turso_exec(env,
        "DELETE FROM encode_redo WHERE anime_id=? AND season_id=? AND ep_number=? RETURNING done",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(n)]).await
        .ok().and_then(|r| first_row(&r)).map(|r| r["done"].as_str().unwrap_or("").to_string());
    if ch_msg > 0 {
        let _ = turso_exec(env,
            "INSERT INTO tg_files (file_name, msg_id, file_key) VALUES (?, ?, '')
             ON CONFLICT(file_name) DO UPDATE SET msg_id=excluded.msg_id",
            vec![TursoArg::text(origin), TursoArg::int(ch_msg)]).await;
    }
    let ov_name = if ch_msg > 0 { origin } else { "" };

    // Qism bormi (raqami bo'yicha).
    let find = || async {
        turso_exec(env,
            "SELECT * FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_number=? LIMIT 1",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(n)]).await
            .ok().and_then(|r| first_row(&r))
    };
    let mut old = find().await;
    // UZ: Yangi qism ATOMIK qo'shiladi: ID (`eng kattasi + 1`) va "shu raqam yo'q" sharti BITTA so'rovda — tugmalar tez-tez bosilsa ham
    //     ikki qism bir ID ni olmaydi (avval "baza xatosi" chiqardi) va bir raqam ikki marta qo'shilmaydi.
    // EN: new episodes are inserted atomically (ID and the "number not present" check in ONE statement), so rapid taps neither collide on the ID nor duplicate a number.
    // RU: novyj epizod dobavlyaetsya atomarno (ID i proverka nomera v odnom zaprose).
    let mut fresh_id: Option<i64> = None;
    if old.is_none() {
        let ins = turso_exec(env,
            "INSERT INTO epizod_db (anime_id,season_id,epizod_id,epizod_number,epizod_name,
                url_360p,size_360p,key_360p,url_480p,size_480p,key_480p,
                url_720p,size_720p,key_720p,url_1080p,size_1080p,key_1080p,
                intro_1,intro_2,intro_3,intro_4,intro_5,intro_6,intro_7,intro_8,intro_9,intro_10,
                created_at,origin_video,origin_key,origin_size,origin_height)
              SELECT ?,?,(SELECT COALESCE(MAX(epizod_id),0)+1 FROM epizod_db),?,'','',0,'','',0,'','',0,'','',0,'','','','','','','','','','','',?,?,'',?,?
              WHERE NOT EXISTS (SELECT 1 FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_number=?)
              RETURNING epizod_id",
            vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(n),
                 TursoArg::int(now), TursoArg::text(ov_name), TursoArg::int(size), TursoArg::int(height),
                 TursoArg::int(a), TursoArg::int(s), TursoArg::int(n)]).await;
        match ins {
            Err(_) => return "\u{274C} Qism qo'shib bo'lmadi (baza xatosi).".into(),
            Ok(r) => fresh_id = first_row(&r).map(|x| jint(&x, "epizod_id")).filter(|e| *e > 0),
        }
        if fresh_id.is_some() {
            let _ = turso_exec(env,
                "UPDATE season_db SET epizod_count=(SELECT COUNT(*) FROM epizod_db WHERE anime_id=? AND season_id=?)
                   WHERE anime_id=? AND season_id=?",
                vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(a), TursoArg::int(s)]).await;
        } else {
            // Shu raqamni boshqa so'rov hozirgina qo'shib qo'ygan — endi u "bor qism" (almashtirish yo'li).
            old = find().await;
        }
    }
    let replaced = old.is_some();
    let e = match &old {
        Some(ep) => {
            let e = jint(ep, "epizod_id");
            let r = if redo.is_some() {
                // Qayta yuklangan SHU video (`encode_origin_lost` belgilagan): tayyor sifatlar (url_*)
                // saqlanadi — faqat asl video yangilanadi, sifat fayllari o'chmaydi.
                turso_exec(env,
                    "UPDATE epizod_db SET origin_video=?, origin_key='', origin_size=?, origin_height=?,
                        collage_file_id=''
                      WHERE anime_id=? AND season_id=? AND epizod_id=?",
                    vec![TursoArg::text(ov_name), TursoArg::int(size), TursoArg::int(height),
                         TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await
            } else {
                turso_exec(env,
                    "UPDATE epizod_db SET url_360p='',size_360p=0,key_360p='',url_480p='',size_480p=0,key_480p='',
                        url_720p='',size_720p=0,key_720p='',url_1080p='',size_1080p=0,key_1080p='',
                        origin_video=?, origin_key='', origin_size=?, origin_height=?,
                        collage_file_id=''
                      WHERE anime_id=? AND season_id=? AND epizod_id=?",
                    vec![TursoArg::text(ov_name), TursoArg::int(size), TursoArg::int(height),
                         TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await
            };
            if r.is_err() {
                return "\u{274C} Qismni yangilab bo'lmadi (baza xatosi).".into();
            }
            // Video almashdi — eski videoning kadrlari eskirdi: `collage_file_id` bo'shaydi (kadrlar workflow'i yangidan oladi; eski kadrlar xabari
            // `collage_msg` saqlanadi va yangisi saqlanganda o'chadi) va kadrlar navbati qatori tozalanadi.
            let _ = turso_exec(env, "DELETE FROM frames_q WHERE anime_id=? AND season_id=? AND epizod_id=?",
                vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await;
            // Almashtirilgan sifatlar va eski asl video kanaldan o'chadi (qayta yuklanganida O'CHMAYDI — tayyor sifatlar saqlanadi).
            if redo.is_none() {
                for q in QUALITIES {
                    let u = ep[format!("url_{q}").as_str()].as_str().unwrap_or("");
                    if !u.is_empty() {
                        b2_delete(env, u).await;
                    }
                }
            }
            let ov = ep["origin_video"].as_str().unwrap_or("");
            if ov.starts_with("orig_") && ov != origin {
                tg_forget_file(env, ov).await;
            }
            e
        }
        None => match fresh_id {
            Some(e) => e,
            None => return "\u{274C} Baza xatosi.".into(),
        },
    };
    // Qayta yuklangan shu videoning oldin tayyor bo'lgan sifatlari (jurnalda hali borlari) —
    // kodlash faqat YETISHMAGAN sifatlar uchun davom etadi.
    let done_keep: String = match (&old, &redo) {
        (Some(ep), Some(rd)) => {
            let rd = done_list(rd);
            let keep: Vec<&str> = QUALITIES.iter()
                .filter(|q| rd.iter().any(|d| d == *q))
                .filter(|q| !ep[format!("url_{q}")].as_str().unwrap_or("").is_empty())
                .copied().collect();
            if keep.is_empty() { String::new() } else { format!(",{},", keep.join(",")) }
        }
        _ => String::new(),
    };
    // Navbat: bor ish (ishlayotgan bo'lsa ham) yangisiga almashadi —
    // eski run'ning keyingi yozuvlari 409 bilan rad etiladi.
    let q = turso_exec(env,
        "INSERT INTO encode_jobs (anime_id,season_id,epizod_id,origin,queued_at,state,done,runner,lease_until,attempts,error,origin_key)
         VALUES (?,?,?,?,?,'queued',?,'',0,0,'','')
         ON CONFLICT(anime_id,season_id,epizod_id) DO UPDATE SET origin=excluded.origin,
            queued_at=excluded.queued_at, state='queued', done=excluded.done, runner='', lease_until=0,
            attempts=0, error='', origin_key=''",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(origin), TursoArg::int(now),
             TursoArg::text(&done_keep)]).await;
    if q.is_err() {
        return "\u{274C} Navbatga qo'yib bo'lmadi (baza xatosi). Videoni qayta yuboring.".into();
    }
    // Sifat-workflow'lar uchun: eski sifat yozuvlari tozalanadi, balandlik ma'lum bo'lsa
    // to'g'ri kelmaydigan sifatlar darhol "skip" bo'ladi.
    encode_reset_plan(env, a, s, e, now, height.max(0)).await;
    let inq = turso_exec(env,
        "SELECT COUNT(*) AS n FROM encode_jobs WHERE state IN ('queued','running')", vec![]).await
        .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "n")).unwrap_or(1);
    let kick = encode_kick(env).await;
    format!(
        "\u{2705} {n}-qism {} va kodlashga navbatga qo'yildi.\n\
         \u{1F4CB} Navbatda jami: {inq} ta video.\n\
         \u{1F4FA} Qism ilovada birinchi sifat kodlangach ko'rinadi.\n\n{kick}",
        if replaced { "almashtirildi" } else { "qo'shildi" })
}

/// "📱 Ilova uchun" bo'limidagi "📋 Holat": navbat soni (bir martalik xabar).
/// Jonli holat esa alohida xabarda (`livewatch::app_status`) yangilanib turadi.
async fn encbot_queue_summary(env: &Env, chat: i64) {
    let res = turso_exec(env,
        "SELECT state, COUNT(*) AS n FROM encode_jobs GROUP BY state", vec![]).await;
    let lines: Vec<String> = res.map(|r| rows_of(&r)).unwrap_or_default().iter()
        .map(|r| {
            let label = match r["state"].as_str().unwrap_or("") {
                "queued" => "\u{23F3} Navbatda kutmoqda",
                "running" => "\u{2699}\u{FE0F} Hozir kodlanmoqda",
                "error" => "\u{274C} Xato bilan to'xtagan",
                "done" => "\u{2705} Tayyor",
                _ => "\u{2753} Boshqa",
            };
            format!("{label}: {} ta", jint(r, "n"))
        }).collect();
    // Sifat-workflow'lar: hozir qaysi sifatda nechta qism kodlanmoqda.
    let mut lines = lines;
    if let Ok(r) = turso_exec(env,
        "SELECT quality, COUNT(*) AS n FROM encode_q WHERE state='running' AND lease_until>? GROUP BY quality",
        vec![TursoArg::int(now_ms())]).await {
        for row in rows_of(&r) {
            lines.push(format!("\u{2699}\u{FE0F} Hozir kodlanmoqda {}: {} ta", row["quality"].as_str().unwrap_or("?"), jint(&row, "n")));
        }
    }
    let kick = encode_kick(env).await;
    encbot_send(env, chat, &format!("\u{1F4CB} <b>Ilova uchun kodlash navbati</b>\n\n{}\n\n{kick}",
        if lines.is_empty() { "Navbatda hech narsa yo'q.".to_string() } else { lines.join("\n") }), None).await;
}

async fn encbot_webhook(env: &Env, mut req: Request) -> Result<Response> {
    let got = req.headers().get("X-Telegram-Bot-Api-Secret-Token").ok().flatten().unwrap_or_default();
    let want = config_get(env, "encbot_secret").await.unwrap_or_default();
    if want.is_empty() || !ct_eq(&got, &want) {
        return json_resp(&json!({"error": "forbidden"}), 403);
    }
    let update: Value = req.json().await.unwrap_or(json!({}));

    // Tugma bosildi.
    let cb = &update["callback_query"];
    if cb.is_object() {
        let _ = encbot_api(env, "answerCallbackQuery", json!({"callback_query_id": cb["id"]})).await;
        if !is_encbot_admin(env, cb["from"]["id"].as_i64().unwrap_or(0)).await {
            return ok(json!({"ok": true}));
        }
        let chat = cb["message"]["chat"]["id"].as_i64().unwrap_or(0);
        let data = cb["data"].as_str().unwrap_or("");
        // Majburiy obunalar menyusi (`channels.rs`).
        if channels::on_callback(env, chat, cb["message"]["message_id"].as_i64().unwrap_or(0), data).await {
            return ok(json!({"ok": true}));
        }
        // anibla.uz qidiruvi, qism va sifat tugmalari (`anibla.rs`).
        if anibla::on_callback(env, chat, cb["message"]["message_id"].as_i64().unwrap_or(0), data).await {
            return ok(json!({"ok": true}));
        }
        // TG Download navbati sahifalari/o'chirish tugmalari (`tgdl.rs`).
        if tgdl::on_callback(env, chat, cb["message"]["message_id"].as_i64().unwrap_or(0), data).await {
            return ok(json!({"ok": true}));
        }
        // "Post kodlash" postining tahrirlash/o'chirish tugmalari (`postbot.rs`).
        if postbot::on_callback(env, chat, data).await {
            return ok(json!({"ok": true}));
        }
        // "Siqish" (`cmpbot.rs`) va "Manga tarjima" (`trbot.rs`) navbati tugmalari.
        if cmpbot::on_callback(env, chat, data).await {
            return ok(json!({"ok": true}));
        }
        // "☁️ Drive Uploader" navbati tugmalari (`drivebot.rs`).
        if drivebot::on_callback(env, chat, data).await {
            return ok(json!({"ok": true}));
        }
        if dubbot::on_callback(env, chat, data).await {
            return ok(json!({"ok": true}));
        }
        if trbot::on_callback(env, chat, data).await {
            return ok(json!({"ok": true}));
        }
        let parts: Vec<i64> = data.split(':').skip(1).filter_map(|p| p.parse().ok()).collect();
        match (data.split(':').next().unwrap_or(""), parts.as_slice()) {
            // Eski inline tugmalar (avvalgi xabarlarda) ham ishlaydi.
            ("p", [page]) => {
                let (t, kb) = encbot_anime_page(env, *page).await;
                encbot_send(env, chat, &t, Some(kb)).await;
            }
            ("a", [a]) => {
                let (t, kb) = encbot_seasons(env, *a).await;
                encbot_send(env, chat, &t, Some(kb)).await;
            }
            ("s", [a, s]) => encbot_select(env, chat, *a, *s).await,
            _ => {}
        }
        return ok(json!({"ok": true}));
    }

    let msg = &update["message"];
    let chat = msg["chat"]["id"].as_i64().unwrap_or(0);
    // Faqat admin va faqat shaxsiy chat — boshqalarga javob yo'q.
    if chat == 0 || !is_encbot_admin(env, chat).await || msg["from"]["id"].as_i64() != Some(chat) {
        return ok(json!({"ok": true}));
    }
    let has_video = msg["video"].is_object() || msg["document"].is_object();
    let text = msg["text"].as_str().unwrap_or("").trim().to_string();

    // ── Bosh menyu: "Ilova uchun" va "Post kodlash" (`postbot.rs`) ──
    if text.starts_with("/start") || text == postbot::BTN_HOME {
        config_put(env, "encbot_mode", "").await;
        postbot::main_menu(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == postbot::BTN_APP {
        config_put(env, "encbot_mode", "").await;
        config_put(env, "post_edit", "").await;
        config_put(env, "encbot_tr", "").await; // avval tarjimon tanlanadi
        let (t, kb) = encbot_anime_page(env, 0).await;
        encbot_send(env, chat, &t, Some(kb)).await;
        return ok(json!({"ok": true}));
    }
    if text == postbot::BTN_POST {
        postbot::post_menu(env, chat).await;
        return ok(json!({"ok": true}));
    }
    // "📣 Post joylash": ilovadagi mavjud qismning slaydshou postini asosiy kanalga joylash (`pubbot.rs`).
    if text == pubbot::BTN {
        pubbot::start(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == trbot::BTN {
        trbot::menu(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == cmpbot::BTN {
        cmpbot::menu(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == drivebot::BTN {
        drivebot::menu(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == tgdl::BTN {
        tgdl::menu(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == dubbot::BTN {
        dubbot::menu(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == postbot::BTN_ANIBLA {
        anibla::menu_for_post(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == anibla::BTN {
        anibla::menu(env, chat).await;
        return ok(json!({"ok": true}));
    }
    // "⚡ Anibla highdown": qism tanlanganda sifat so'ralmaydi — eng baland sifat avtomatik olinadi.
    if text == anibla::BTN_HI {
        anibla::menu_hi(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == anipeak::BTN {
        anipeak::menu(env, chat).await;
        return ok(json!({"ok": true}));
    }
    // Vaqtinchalik sinov (faqat admin): Rich Message (bir nechta rasm + tugma bitta xabarda) ishlaydimi — `richtest.rs`.
    if text == "/richtest" {
        richtest::run(env, chat).await;
        return ok(json!({"ok": true}));
    }
    // "👥 Adminlar" (`admins.rs`) — faqat asosiy admin.
    if text == admins::BTN {
        admins::start(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if config_get(env, "encbot_mode").await.as_deref() == Some("adm") && admins::on_message(env, msg, chat).await {
        return ok(json!({"ok": true}));
    }
    // "🔑 Yangi sessiya" (`sessionbot.rs`): raqam -> kod -> yangi Telegram sessiyasi.
    if text == sessionbot::BTN {
        sessionbot::start(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == sessionbot::BTN_POOL {
        sessionbot::start_pool(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if text == sessionbot::BTN_ANIBLA_ACC {
        sessionbot::start_anibla(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if config_get(env, "encbot_mode").await.as_deref() == Some("sess")
        && sessionbot::on_message(env, msg, chat).await
    {
        return ok(json!({"ok": true}));
    }
    // Majburiy obunalar (`channels.rs`) — kanal qo'shish, limit, o'chirish.
    if text == channels::BTN_CHANNELS || text == "/kanallar" {
        config_put(env, "encbot_mode", "chan").await;
        channels::menu(env, chat).await;
        return ok(json!({"ok": true}));
    }
    if config_get(env, "encbot_mode").await.as_deref() == Some("chan")
        && channels::on_message(env, msg).await
    {
        return ok(json!({"ok": true}));
    }
    if let Some(id) = postbot::button_id(&text) {
        config_put(env, "encbot_mode", "post").await;
        postbot::show(env, chat, id).await;
        return ok(json!({"ok": true}));
    }
    let is_status = text.starts_with("/holat") || text == ENCBOT_BTN_STATUS;
    // "📋 Holat" — qaysi bo'limda bosilsa, AYNAN o'sha bo'limning jonli
    // holati (`livewatch.rs`): yangi xabar, faqat shu xabar yangilanadi.
    if is_status {
        match config_get(env, "encbot_mode").await.as_deref() {
            Some("anibla") | Some("anipeak") => anibla::status(env, chat).await,
            Some("post") => postbot::status(env, chat).await,
            Some("tr") => trbot::status(env, chat).await,
            Some("cmp") => cmpbot::status(env, chat).await,
            Some("tgdl") => tgdl::status(env, chat).await,
            Some("dub") => dubbot::status(env, chat).await,
            Some("drive") => drivebot::status(env, chat).await,
            _ => {
                encbot_queue_summary(env, chat).await;
                livewatch::app_status(env, chat).await;
            }
        }
        return ok(json!({"ok": true}));
    }
    // "Ilova uchun" tugmalari (Anibla orqali / Yangi qism / Animelar / "🎞 5-qism" /
    // "📂 2-bo'lim: ...") — rejim `anibla` bo'lib qolgan bo'lsa ham o'z ishini qiladi
    // (aks holda matn Anibla'da qidiruv so'zi bo'lib ketardi: "«🎞 Anibla orqali» bo'yicha
    // hech narsa topilmadi").
    let ilova_btn = text == ENCBOT_BTN_ANIBLA || text == ENCBOT_BTN_ADD || text == ENCBOT_BTN_ANIMES
        || text.strip_prefix("\u{1F39E}")
            .map(|r| r.trim().trim_end_matches("-qism").trim().parse::<i64>().is_ok()).unwrap_or(false)
        || text.strip_prefix("\u{1F4C2}").map(|r| r.contains("-bo'lim")).unwrap_or(false);
    if ilova_btn && matches!(config_get(env, "encbot_mode").await.as_deref(), Some("anibla") | Some("anipeak")) {
        config_put(env, "encbot_mode", "").await;
    }
    if !is_status && config_get(env, "encbot_mode").await.as_deref() == Some("anibla") {
        anibla::on_message(env, msg, chat).await;
        return ok(json!({"ok": true}));
    }
    if !is_status && config_get(env, "encbot_mode").await.as_deref() == Some("anipeak") {
        anipeak::on_message(env, msg, chat).await;
        return ok(json!({"ok": true}));
    }
    if !is_status && config_get(env, "encbot_mode").await.as_deref() == Some("tr") {
        trbot::on_message(env, msg, chat).await;
        return ok(json!({"ok": true}));
    }
    if !is_status && config_get(env, "encbot_mode").await.as_deref() == Some("drive")
        && drivebot::on_message(env, msg, chat).await
    {
        return ok(json!({"ok": true}));
    }
    if !is_status && config_get(env, "encbot_mode").await.as_deref() == Some("cmp") {
        cmpbot::on_message(env, msg, chat).await;
        return ok(json!({"ok": true}));
    }
    if !is_status && config_get(env, "encbot_mode").await.as_deref() == Some("tgdl") {
        // Yuklangan medianing `file_id` si eslab qolinadi — yetkazishda nusxa o'rniga qayta yuboriladi.
        tgdl::remember_media(env, msg, chat).await;
        tgdl::on_message(env, msg, chat).await;
        return ok(json!({"ok": true}));
    }
    if !is_status && config_get(env, "encbot_mode").await.as_deref() == Some("dub") {
        dubbot::on_message(env, msg, chat).await;
        return ok(json!({"ok": true}));
    }
    if !is_status && config_get(env, "encbot_mode").await.as_deref() == Some("post") {
        postbot::on_message(env, msg, chat).await;
        return ok(json!({"ok": true}));
    }
    // "📣 Post joylash" rejimi: tugmalar "Ilova uchun" bilan bir xil, qism tugmasi esa kanalga post joylaydi.
    if !is_status && !has_video && config_get(env, "encbot_mode").await.as_deref() == Some("pub")
        && pubbot::on_message(env, chat, &text).await
    {
        return ok(json!({"ok": true}));
    }

    if has_video {
        let target: Vec<i64> = config_get(env, "encbot_target").await.unwrap_or_default()
            .split('/').filter_map(|p| p.parse().ok()).collect();
        match target.as_slice() {
            // Almashtirish — faqat BITTA video; keyin rejim o'chadi.
            [a, s, n] => {
                config_put(env, "encbot_target", "").await;
                encbot_video(env, msg, *a, *s, *n).await;
                encbot_select(env, chat, *a, *s).await;
            }
            [a, s] => {
                // Keyingi raqam — bo'limdagi eng kattasidan keyin. Webhook'lar
                // ketma-ket keladi (`max_connections: 1`), ya'ni bir nechta
                // forward qilingan video raqamlari to'qnashmaydi.
                let n = encbot_numbers(env, *a, *s).await.iter().max().copied().unwrap_or(0) + 1;
                encbot_video(env, msg, *a, *s, n).await;
            }
            _ => encbot_send(env, chat,
                "Avval anime va bo'limni tanlang, keyin \u{00AB}Yangi qism qo'shish\u{00BB} yoki qism tugmasini bosing: /start",
                None).await,
        }
        return ok(json!({"ok": true}));
    }
    if text == ENCBOT_BTN_ANIBLA {
        let target = config_get(env, "encbot_target").await.unwrap_or_default();
        let v: Vec<i64> = target.split('/').filter_map(|p| p.parse().ok()).collect();
        let Some((an, sn)) = (match v.as_slice() {
            [a, s] | [a, s, _] => encbot_titles(env, *a, *s).await,
            _ => None,
        }) else {
            encbot_send(env, chat, "Avval anime va bo'limni tanlang, keyin \u{00AB}Yangi qism qo'shish\u{00BB}: /start", None).await;
            return ok(json!({"ok": true}));
        };
        let what = match v.as_slice() {
            [_, _, n] => format!("{n}-qism almashtiriladi"),
            _ => "yangi qism bo'lib qo'shiladi".to_string(),
        };
        anibla::menu_for_app(env, chat, &target, &format!("{an}, {sn} \u{2014} {what}")).await;
        return ok(json!({"ok": true}));
    }
    if text == ENCBOT_BTN_ADD {
        encbot_mode_add(env, chat).await;
        return ok(json!({"ok": true}));
    }
    // Qism tugmasi: "🎞 5-qism".
    if let Some(rest) = text.strip_prefix("\u{1F39E}") {
        if let Ok(n) = rest.trim().trim_end_matches("-qism").trim().parse::<i64>() {
            encbot_mode_replace(env, chat, n).await;
            return ok(json!({"ok": true}));
        }
    }
    // Bo'lim tugmasi: "📂 2-bo'lim: nomi — 6 ta qism" (anime — oxirgi tanlangan).
    if let Some(rest) = text.strip_prefix("\u{1F4C2}") {
        let bolim: i64 = rest.trim().split("-bo'lim").next().unwrap_or("").trim().parse().unwrap_or(-1);
        let a: i64 = config_get(env, "encbot_anime").await.and_then(|v| v.parse().ok()).unwrap_or(0);
        let sid = turso_exec(env,
            "SELECT season_id FROM season_db WHERE anime_id=? AND bolim_id=? ORDER BY season_id ASC LIMIT 1",
            vec![TursoArg::int(a), TursoArg::int(bolim)]).await
            .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "season_id"));
        match sid {
            Some(s) => encbot_select(env, chat, a, s).await,
            None => {
                let (t, kb) = encbot_anime_page(env, 0).await;
                encbot_send(env, chat, &format!("Bo'lim topilmadi, qaytadan tanlang.\n\n{t}"), Some(kb)).await;
            }
        }
        return ok(json!({"ok": true}));
    }
    // "⬅️ Tarjimonlar" — tarjimon tanlashga qaytish.
    if text == ENCBOT_BTN_TRANSLATORS {
        config_put(env, "encbot_tr", "").await;
        let (t, kb) = encbot_translator_page(env).await;
        encbot_send(env, chat, &t, Some(kb)).await;
        return ok(json!({"ok": true}));
    }
    // Tarjimon tugmasi: "👤 Nom — 3 ta anime" yoki "👤 Nom (#2) — 3 ta anime".
    if let Some(rest) = text.strip_prefix("\u{1F464}") {
        let head = rest.rsplit_once(" \u{2014} ").map(|(h, _)| h).unwrap_or(rest).trim();
        let by_id = head.rsplit_once("(#")
            .and_then(|(_, t)| t.strip_suffix(')'))
            .and_then(|t| t.trim().parse::<i64>().ok());
        let tr = match by_id {
            Some(id) => Some(id),
            None if head == "Tarjimonsiz" => Some(0),
            None => turso_exec(env, "SELECT id FROM translator_db WHERE TRIM(name)=? ORDER BY id LIMIT 1", vec![TursoArg::text(head)]).await
                .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "id")),
        };
        if let Some(tr) = tr {
            config_put(env, "encbot_tr", &tr.to_string()).await;
            let (t, kb) = encbot_anime_page(env, 0).await;
            encbot_send(env, chat, &t, Some(kb)).await;
            return ok(json!({"ok": true}));
        }
    }
    // Anime tugmasi: "🎬 nomi" yoki "🎬 nomi (#12)".
    if let Some(rest) = text.strip_prefix("\u{1F3AC}") {
        let rest = rest.trim();
        let by_id = rest.rsplit_once("(#")
            .and_then(|(_, t)| t.strip_suffix(')'))
            .and_then(|t| t.trim().parse::<i64>().ok());
        let a = match by_id {
            Some(id) => Some(id),
            None => turso_exec(env,
                "SELECT a.id FROM anime_db a WHERE TRIM(a.name)=?
                   AND EXISTS (SELECT 1 FROM season_db s WHERE s.anime_id=a.id)
                 ORDER BY a.id DESC LIMIT 1",
                vec![TursoArg::text(rest)]).await
                .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "id")),
        };
        if let Some(a) = a {
            config_put(env, "encbot_anime", &a.to_string()).await;
            let (t, kb) = encbot_seasons(env, a).await;
            encbot_send(env, chat, &t, Some(kb)).await;
            return ok(json!({"ok": true}));
        }
    }
    // Sahifa tugmalari: "◀️ Oldingi: 1-sahifa" / "Keyingi: 3-sahifa ▶️".
    let page = text.split_whitespace()
        .find_map(|w| w.strip_suffix("-sahifa"))
        .and_then(|n| n.parse::<i64>().ok())
        .map(|n| n - 1)
        .unwrap_or(0);
    // /start, "Animelar" va boshqa har qanday matn — anime ro'yxati.
    let (t, kb) = encbot_anime_page(env, page).await;
    encbot_send(env, chat, &t, Some(kb)).await;
    ok(json!({"ok": true}))
}

static ENCBOT_READY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Kodlash botining webhook'ini BIR MARTA o'rnatadi (asosiy botdagidek:
/// belgi = bot ID + manzil; bot almashsa qayta o'rnatiladi).
async fn ensure_encbot_webhook(env: &Env, origin: &str) {
    use core::sync::atomic::Ordering;
    if ENCBOT_READY.load(Ordering::Relaxed) || origin.is_empty() {
        return;
    }
    let token = encbot_token(env);
    let bot_id = token.split(':').next().unwrap_or("").to_string();
    if bot_id.is_empty() {
        return;
    }
    let url = format!("{origin}{ENCBOT_PATH}");
    let want = format!("{bot_id}|{url}|v5");
    if config_get(env, "encbot_webhook_for").await.as_deref() == Some(want.as_str()) {
        ENCBOT_READY.store(true, Ordering::Relaxed);
        return;
    }
    let secret = match config_get(env, "encbot_secret").await {
        Some(s) if !s.is_empty() => s,
        _ => {
            let fresh = random_hex(48);
            let _ = turso_exec(env,
                "INSERT OR IGNORE INTO app_config (cfg_key,cfg_value) VALUES (?,?)",
                vec![TursoArg::text("encbot_secret"), TursoArg::text(&fresh)]).await;
            config_get(env, "encbot_secret").await.unwrap_or(fresh)
        }
    };
    let res = tg_api_tok(&token, "setWebhook", json!({
        "url": url,
        "secret_token": secret,
        "allowed_updates": ["message", "callback_query"],
        // Yangilanishlar KETMA-KET: bir nechta forward qilingan video
        // bir vaqtda kelsa qism raqamlari to'qnashmasin.
        "max_connections": 1,
        "drop_pending_updates": true,
    })).await;
    if res.is_ok() {
        let _ = tg_api_tok(&token, "setMyCommands", json!({"commands": [
            {"command": "start", "description": "Bosh menyu (Ilova uchun / Post kodlash)"},
            {"command": "holat", "description": "Kodlash navbati holati"},
        ]})).await;
        config_put(env, "encbot_webhook_for", &want).await;
        ENCBOT_READY.store(true, Ordering::Relaxed);
    }
}

/// Worker manzili cron uchun (unda so'rov yo'q): asosiy bot webhook'i
/// o'rnatilganda saqlangan manzildan.
///
/// Sozlama (`tg_webhook_url`) o'chib ketgan bo'lsa (masalan baza noldan boshlanganda) cron webhook'larni QAYTA o'rnata olmay qolardi va
/// botlar jim bo'lib qolardi: shu sabab `WORKER_ORIGIN` o'zgaruvchisi, u ham bo'lmasa ommaviy manzil ishlatiladi.
async fn worker_origin(env: &Env) -> String {
    if let Some(o) = config_get(env, "tg_webhook_url").await.and_then(|u| u.strip_suffix("/api/telegram/webhook").map(String::from)) {
        return o;
    }
    let v = tg_secret(env, "WORKER_ORIGIN");
    if v.starts_with("https://") { v.trim_end_matches('/').to_string() } else { "https://arumediatv.uzcom.workers.dev".to_string() }
}

async fn gh_api(env: &Env, method: Method, path: &str, body: Option<Value>) -> Result<(u16, Value)> {
    let token = tg_secret(env, "GH_ACTIONS_TOKEN");
    if token.is_empty() {
        return Err(Error::RustError("GH_ACTIONS_TOKEN yo'q".into()));
    }
    let h = Headers::new();
    h.set("Authorization", &format!("Bearer {token}"))?;
    h.set("Accept", "application/vnd.github+json")?;
    h.set("X-GitHub-Api-Version", "2022-11-28")?;
    h.set("User-Agent", "arumediatv-worker")?;
    let mut init = RequestInit::new();
    init.with_method(method).with_headers(h);
    if let Some(b) = body {
        init.with_body(Some(b.to_string().into()));
    }
    let req = Request::new_with_init(&format!("https://api.github.com{path}"), &init)?;
    let mut r = Fetch::Request(req).send().await?;
    let status = r.status_code();
    let v: Value = r.json().await.unwrap_or(json!({}));
    Ok((status, v))
}

// ── JONLI HOLAT — FAQAT SO'RALGANDA ───────────────────────────
//
// TALAB (foydalanuvchi): "yangilash tugmasini bosganda worker o'zi token
// yordamida oxirgi logni so'rab olsin ... panel botni ham shunaqa qil,
// ya'ni faqat so'ragan vaqtda logni beradi ... shunda har 10 daqiqada
// bazaga log ma'lumotini yozish shart bo'lmasdi".
//
// Runner'ga (GitHub Actions) tashqaridan murojaat qilib bo'lmaydi. Shu
// sabab runner holatni log kanalidagi bitta QADALGAN xabarda (`#arustatus`,
// `tool/encode/run.py` -> `StatusPin`) ~15 soniyada yangilab turadi —
// bepul, bazaga yozuvsiz. Worker uni FAQAT so'ralganda o'qiydi:
//   * Telegram: `getChat(log kanali)` -> `pinned_message` (kodlash boti,
//     bo'lmasa asosiy bot; runner ularni kanalga o'zi admin qiladi);
//   * GitHub: ishlayotgan run va uning qadamlari (`GH_ACTIONS_TOKEN`).

/// Log kanalida admin qilinadigan botlar (kodlash va asosiy).
async fn encode_status_bots(env: &Env) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(me) = encbot_api(env, "getMe", json!({})).await {
        if let Some(n) = me["username"].as_str().filter(|n| !n.is_empty()) {
            out.push(n.to_string());
        }
    }
    let main = bot_username(env).await;
    if !main.is_empty() && !out.contains(&main) {
        out.push(main);
    }
    out
}

/// Qadalgan `#arustatus` xabaridan: `kalit: qiymat` sarlavha va log qatorlari.
fn parse_status_pin(text: &str) -> Option<Value> {
    let mut it = text.lines();
    if it.next()?.trim() != "#arustatus" {
        return None;
    }
    let mut head = serde_json::Map::new();
    let mut lines = Vec::new();
    let mut body = false;
    // Faqat TANISH kalitlar sarlavha; qolgani log qatori (ajratgich `---`
    // buzilgan eski xabarda ham log yo'qolmasin).
    const KEYS: [&str; 6] = ["run", "job", "num", "progress", "updated", "data"];
    for l in it {
        if body {
            lines.push(json!(l));
        } else if l.trim() == "---" {
            body = true;
        } else if let Some((k, v)) = l.split_once(':').filter(|(k, _)| KEYS.contains(&k.trim())) {
            head.insert(k.trim().to_string(), json!(v.trim()));
        } else if !l.trim().is_empty() {
            lines.push(json!(l));
        }
    }
    let job = head.get("job").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let p: Vec<i64> = job.split('/').filter_map(|x| x.parse().ok()).collect();
    let progress = head.get("progress").and_then(|v| v.as_str()).unwrap_or("").to_string();
    Some(json!({
        "run": head.get("run").cloned().unwrap_or(json!("")),
        "anime_id": p.first().copied().unwrap_or(0),
        "season_id": p.get(1).copied().unwrap_or(0),
        "epizod_id": p.get(2).copied().unwrap_or(0),
        "epizod_number": head.get("num").and_then(|v| v.as_str())
            .and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
        "progress": progress,
        "progress_text": encode_progress_text(&progress),
        "updated_at": head.get("updated").and_then(|v| v.as_str())
            .and_then(|v| v.parse::<i64>().ok()).unwrap_or(0) * 1000,
        "lines": lines,
        // Batafsil statistika (runner `StatusPin.data`): joriy ffmpeg
        // holati, sifatlar zinasi, manba, yuklash/yuklab olish, CPU/RAM.
        "data": head.get("data").and_then(|v| v.as_str())
            .and_then(|v| serde_json::from_str::<Value>(v).ok()).unwrap_or(json!({})),
    }))
}

/// Jonli holat: qadalgan xabar + GitHub run. Bazaga hech narsa yozmaydi.
/// Log kanali: sir yoki `app_config` (izolyatda eslab qolinadi — har
/// so'rovda Turso o'qilmasin).
async fn encode_log_chat(env: &Env) -> String {
    thread_local! {
        static CHAT: core::cell::RefCell<String> = const { core::cell::RefCell::new(String::new()) };
    }
    let s = tg_secret(env, "ENCODE_LOG_CHANNEL");
    if !s.is_empty() {
        return s;
    }
    let cached = CHAT.with(|c| c.borrow().clone());
    if !cached.is_empty() {
        return cached;
    }
    let v = config_get(env, "encode_log_chat").await.unwrap_or_default();
    if !v.is_empty() {
        CHAT.with(|c| *c.borrow_mut() = v.clone());
    }
    v
}

// ── JONLI HOLAT KESHI ─────────────────────────────────────────
//
// TALAB (foydalanuvchi): "worker statistikani keshga saqlasin va ilovaga
// kesh orqali bersin — Turso xarajati kamaysin". Natija Cloudflare
// keshida 30 soniya turadi: shu orada kelgan so'rovlar (bir nechta admin,
// bot "Holat" tugmasi, ilovaning zaxira yo'li) Telegram'ga ham, GitHub'ga
// ham, bazaga ham bormaydi.
const ENCODE_LIVE_CACHE_URL: &str = "https://arumediatv-encode-live.internal/v1";
// Runner endi holatni har ~5 soniyada yuboradi — kesh qisqa bo'lmasa ilova
// eski holatni ko'rib turardi (foydalanuvchi: "log yangilanmayapti").
const ENCODE_LIVE_CACHE_SECS: u32 = 4;

async fn encode_live(env: &Env) -> Value {
    if let Ok(req) = Request::new(ENCODE_LIVE_CACHE_URL, Method::Get) {
        if let Ok(Some(mut hit)) = Cache::default().get(&req, false).await {
            if let Ok(v) = hit.json::<Value>().await {
                return v;
            }
        }
    }
    let v = encode_live_fresh(env).await;
    if let Ok(mut resp) = Response::from_json(&v) {
        let _ = resp.headers_mut().set("Cache-Control", &format!("public, max-age={ENCODE_LIVE_CACHE_SECS}"));
        if let Ok(req) = Request::new(ENCODE_LIVE_CACHE_URL, Method::Get) {
            let _ = Cache::default().put(&req, resp).await;
        }
    }
    v
}

// ── JONLI HOLAT XOTIRASI (Durable Object) ─────────────────────
//
// TALAB (foydalanuvchi): "har daqiqada Cloudflare keshga oxirgi to'liq log
// yozilsin va to'g'ridan-to'g'ri kesh orqali ko'rsatilsin".
//
// NEGA ODDIY KESH EMAS: Cloudflare keshi (Cache API) har data markazda
// ALOHIDA. Runner (GitHub, AQSh) yozgan nusxani O'zbekistondagi admin
// so'rovi boshqa data markazga tushib, ko'rmasdi. `EncodeLive` — butun
// dunyo uchun BITTA nusxa: oxirgi holat xotirada (va o'z kichik omborida,
// qayta ishga tushsa yo'qolmasin) turadi. Turso ishlatilmaydi.
//
// `GET` — oxirgi matn (yo'q bo'lsa 404), `POST` — yangi matn.

#[durable_object(fetch)]
pub struct EncodeLive {
    state: State,
    last: std::cell::RefCell<Option<String>>,
    /// Sifatlarning oxirgi holati — XOTIRADA (Durable Object'ning kunlik yozuv/so'rov chegarasi tez tugamasin).
    map: std::cell::RefCell<Option<serde_json::Map<String, Value>>>,
    gate_at: std::cell::Cell<i64>,
    persisted_at: std::cell::Cell<i64>,
}

/// Omborga (storage) yozish oralig'i: har push'da emas, ~60 s da bir marta.
const LIVE_PERSIST_MS: i64 = 60_000;

impl EncodeLive {
    async fn load_map(&self) {
        if self.map.borrow().is_some() {
            return;
        }
        let m = self.state.storage().get::<String>("m").await.ok().flatten()
            .and_then(|m| serde_json::from_str::<serde_json::Map<String, Value>>(&m).ok()).unwrap_or_default();
        *self.map.borrow_mut() = Some(m);
    }
}

impl DurableObject for EncodeLive {
    fn new(state: State, _env: Env) -> Self {
        Self {
            state,
            last: std::cell::RefCell::new(None),
            map: std::cell::RefCell::new(None),
            gate_at: std::cell::Cell::new(0),
            persisted_at: std::cell::Cell::new(0),
        }
    }

    async fn fetch(&self, mut req: Request) -> Result<Response> {
        let url = req.url()?;
        let q = url.query_pairs().find(|(k, _)| k == "q").map(|(_, v)| v.to_string()).unwrap_or_default();
        let want_all = url.query_pairs().any(|(k, _)| k == "all");
        let gate_ms = url.query_pairs().find(|(k, _)| k == "gate").and_then(|(_, v)| v.parse::<i64>().ok());
        // Telegram'ga yuklash NAVBATI (`?lock=acquire|release&owner=..&ttl=<ms>`): bir vaqtda faqat bitta sifat-run
        // yuklaydi, qolganlari kutadi. Bitta DO — ketma-ket, ya'ni ikki run bir vaqtda ololmaydi. Ijara `ttl` dan
        // keyin o'zi bo'shaydi (run o'lib qolsa navbat qotib qolmasin).
        if let Some(op) = url.query_pairs().find(|(k, _)| k == "lock").map(|(_, v)| v.to_string()) {
            let owner = url.query_pairs().find(|(k, _)| k == "owner").map(|(_, v)| v.to_string()).unwrap_or_default();
            let ttl = url.query_pairs().find(|(k, _)| k == "ttl").and_then(|(_, v)| v.parse::<i64>().ok()).unwrap_or(900_000);
            let now = now_ms();
            let cur = self.state.storage().get::<String>("lk").await.ok().flatten().unwrap_or_default();
            let (cur_owner, until) = cur.split_once('|')
                .map(|(o, u)| (o.to_string(), u.parse::<i64>().unwrap_or(0))).unwrap_or_default();
            return match op.as_str() {
                "acquire" => {
                    if cur_owner.is_empty() || until <= now || cur_owner == owner {
                        self.state.storage().put("lk", format!("{owner}|{}", now + ttl)).await?;
                        Response::ok("1")
                    } else {
                        Response::ok(format!("0|{cur_owner}|{}", (until - now) / 1000))
                    }
                }
                "release" => {
                    if cur_owner == owner {
                        self.state.storage().delete("lk").await?;
                    }
                    Response::ok("1")
                }
                _ => Response::error("lock", 400),
            };
        }
        // Darvoza: oxirgi ruxsatdan beri `ms` o'tgan bo'lsagina "1" (vaqt xotirada yangilanadi — omborga yozilmaydi).
        let gate = |ms: i64| -> bool {
            let now = now_ms();
            if now - self.gate_at.get() >= ms {
                self.gate_at.set(now);
                true
            } else {
                false
            }
        };
        if req.method() == Method::Post {
            let text = req.text().await?;
            let now = now_ms();
            *self.last.borrow_mut() = Some(text.clone());
            // Sifat-workflow'lar: har sifatning oxirgi holati alohida (`?q=360p`).
            let mut dirty = false;
            if !q.is_empty() {
                self.load_map().await;
                if let Some(m) = self.map.borrow_mut().as_mut() {
                    m.insert(q, json!({"t": text, "at": now}));
                }
                dirty = true;
            }
            if now - self.persisted_at.get() >= LIVE_PERSIST_MS {
                self.persisted_at.set(now);
                self.state.storage().put("s", text.clone()).await?;
                if dirty {
                    let snap = self.map.borrow().as_ref().map(|m| Value::Object(m.clone()).to_string());
                    if let Some(snap) = snap {
                        self.state.storage().put("m", snap).await?;
                    }
                }
            }
            // Bitta so'rovda push + darvoza (`?q=..&gate=6000`): worker DO'ga bir marta murojaat qilsin.
            return match gate_ms {
                Some(ms) => Response::ok(if gate(ms) { "1" } else { "0" }),
                None => Response::ok("ok"),
            };
        }
        if let Some(ms) = gate_ms {
            return Response::ok(if gate(ms) { "1" } else { "0" });
        }
        if want_all {
            self.load_map().await;
            let m = self.map.borrow().as_ref().map(|m| Value::Object(m.clone()).to_string()).unwrap_or_else(|| "{}".to_string());
            return Response::ok(m);
        }
        let mem = self.last.borrow().clone();
        let text = match mem {
            Some(t) => Some(t),
            None => self.state.storage().get::<String>("s").await.ok().flatten(),
        };
        match text {
            Some(t) => {
                *self.last.borrow_mut() = Some(t.clone());
                Response::ok(t)
            }
            None => Response::error("bo'sh", 404),
        }
    }
}

/// `Some(text)` — yozadi, `None` — o'qiydi. Natija: o'qilgan/yozilgan matn.
async fn encode_live_store(env: &Env, text: Option<String>) -> Option<String> {
    let ns = env.durable_object("ENCODE_LIVE").ok()?;
    let stub = ns.get_by_name("encode").ok()?;
    let mut init = RequestInit::new();
    match &text {
        Some(t) => {
            init.with_method(Method::Post).with_body(Some(t.clone().into()));
        }
        None => {
            init.with_method(Method::Get);
        }
    }
    let req = Request::new_with_init("https://encode-live.internal/", &init).ok()?;
    let mut resp = stub.fetch_with_request(req).await.ok()?;
    if resp.status_code() != 200 {
        return None;
    }
    match text {
        Some(t) => Some(t),
        None => resp.text().await.ok(),
    }
}

/// Sifat-workflow'ning holatini yozadi va umumiy xabarni tahrirlash darvozasini so'raydi — BITTA DO so'rovida
/// (`?q=360p&gate=6000`). `None` — DO javob bermadi; `Some(true)` — xabarni tahrirlash mumkin.
async fn encode_live_put(env: &Env, q: &str, text: &str, gate_ms: i64) -> Option<bool> {
    let ns = env.durable_object("ENCODE_LIVE").ok()?;
    let stub = ns.get_by_name("encode").ok()?;
    let mut init = RequestInit::new();
    init.with_method(Method::Post).with_body(Some(text.to_string().into()));
    let req = Request::new_with_init(&format!("https://encode-live.internal/?q={q}&gate={gate_ms}"), &init).ok()?;
    let mut resp = stub.fetch_with_request(req).await.ok()?;
    if resp.status_code() != 200 { return None; }
    Some(resp.text().await.ok()?.trim() == "1")
}

/// Telegram'ga yuklash navbati (`encode_live` DO ichida). `Ok(true)` — navbat sizniki.
async fn encode_ulock(env: &Env, op: &str, owner: &str, ttl_ms: i64) -> (bool, String) {
    let go = async {
        let ns = env.durable_object("ENCODE_LIVE").ok()?;
        let stub = ns.get_by_name("encode").ok()?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post).with_body(Some(String::new().into()));
        let url = format!("https://encode-live.internal/?lock={op}&owner={}&ttl={ttl_ms}", url_encode_simple(owner));
        let req = Request::new_with_init(&url, &init).ok()?;
        let mut resp = stub.fetch_with_request(req).await.ok()?;
        resp.text().await.ok()
    };
    match go.await {
        Some(t) => (t.trim().starts_with('1'), t.trim().to_string()),
        // DO javob bermasa — yuklash to'xtab qolmasin.
        None => (true, "do_xato".to_string()),
    }
}

fn url_encode_simple(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Umumiy holat xabarini tahrirlash huquqi (`ms` ichida ikki marta emas). Aniqlab bo'lmasa — ruxsat (yo'qolmasin).
async fn encode_live_gate(env: &Env, ms: i64) -> bool {
    let go = async {
        let ns = env.durable_object("ENCODE_LIVE").ok()?;
        let stub = ns.get_by_name("encode").ok()?;
        let mut init = RequestInit::new();
        init.with_method(Method::Post).with_body(Some(String::new().into()));
        let req = Request::new_with_init(&format!("https://encode-live.internal/?gate={ms}"), &init).ok()?;
        let mut resp = stub.fetch_with_request(req).await.ok()?;
        Some(resp.text().await.ok()?.trim() == "1")
    };
    go.await.unwrap_or(true)
}

/// Hamma sifat-workflow'larning oxirgi holati: `{ "360p": {"t": matn, "at": ms}, ... }`.
async fn encode_live_all(env: &Env) -> serde_json::Map<String, Value> {
    let go = async {
        let ns = env.durable_object("ENCODE_LIVE").ok()?;
        let stub = ns.get_by_name("encode").ok()?;
        let mut init = RequestInit::new();
        init.with_method(Method::Get);
        let req = Request::new_with_init("https://encode-live.internal/?all=1", &init).ok()?;
        let mut resp = stub.fetch_with_request(req).await.ok()?;
        if resp.status_code() != 200 { return None; }
        serde_json::from_str::<serde_json::Map<String, Value>>(&resp.text().await.ok()?).ok()
    };
    go.await.unwrap_or_default()
}

/// Asosiy (ko'rsatiladigan) holat: yangi (5 daqiqadan eski emas) sifat-run'lar orasida
/// ishlayotgan (idle emas), eng past sifatlisi; hammasi bekor bo'lsa — eng past yangisi.
async fn encode_live_primary(env: &Env) -> Option<(String, String)> {
    let all = encode_live_all(env).await;
    let now = now_ms();
    let mut idle: Option<(String, String)> = None;
    for q in QUALITIES {
        let Some(e) = all.get(q) else { continue };
        if now - jint(e, "at") > 5 * 60 * 1000 { continue; }
        let text = e["t"].as_str().unwrap_or("").to_string();
        let busy = parse_status_pin(&text).map(|st| st["progress"].as_str().unwrap_or("idle") != "idle").unwrap_or(false);
        if busy { return Some((q.to_string(), text)); }
        if idle.is_none() { idle = Some((q.to_string(), text)); }
    }
    idle
}

/// Ko'rsatiladigan joriy holat matni: asosiy sifat-run, bo'lmasa oxirgi yuborilgan (eski usul).
async fn encode_live_current(env: &Env) -> Option<String> {
    match encode_live_primary(env).await {
        Some((_, t)) => Some(t),
        None => encode_live_store(env, None).await,
    }
}

async fn encode_live_fresh(env: &Env) -> Value {
    let mut out = json!({"status": null, "github": null});
    // ── RUNNER YUBORGAN (har daqiqada) ──
    // 5 daqiqadan eski bo'lsa (run tugagan / to'xtagan) — Telegram'dagi
    // qadalgan xabar (zaxira).
    let pushed = encode_live_current(env).await
        .and_then(|t| parse_status_pin(&t))
        .filter(|st| now_ms() - jint(st, "updated_at") < 5 * 60 * 1000);
    let chat = encode_log_chat(env).await;
    out["log_chat"] = json!(chat);
    // Hamma sifat-workflow'lar holati (`runs`): har birida o'z qismi va jarayoni.
    {
        let now = now_ms();
        let runs: Vec<Value> = encode_live_all(env).await.iter()
            .filter(|(_, e)| now - jint(e, "at") < 5 * 60 * 1000)
            .filter_map(|(q, e)| parse_status_pin(e["t"].as_str().unwrap_or("")).map(|st| json!({"quality": q, "status": st})))
            .collect();
        if !runs.is_empty() { out["runs"] = json!(runs); }
    }
    if let Some(st) = pushed {
        out["status"] = st;
        out["source"] = json!("cache");
        return encode_live_github(env, out).await;
    }
    // ── TELEGRAM ──
    if chat.is_empty() {
        out["status_error"] = json!("Log kanali hali ma'lum emas (kodlash bir marta ishga tushishi kerak)");
    } else {
        let body = json!({"chat_id": chat});
        let mut got = encbot_api(env, "getChat", body.clone()).await.ok();
        if got.as_ref().map(|c| c["pinned_message"].is_null()).unwrap_or(true) {
            if let Ok(c) = tg_api(env, "getChat", body).await {
                got = Some(c);
            }
        }
        match got.as_ref().and_then(|c| c["pinned_message"]["text"].as_str()).and_then(parse_status_pin) {
            Some(st) => out["status"] = st,
            None => out["status_error"] = json!(
                "Holat xabari o'qilmadi: bot log kanalida admin emas yoki runner hali yozmagan"),
        }
    }
    encode_live_github(env, out).await
}

async fn encode_live_github(env: &Env, mut out: Value) -> Value {
    // ── GITHUB ──
    // Faqat o'qish huquqli token (`GH_READ_TOKEN`) bo'lsa — ilova GitHub'dan
    // O'ZI so'raydi (worker so'rovi kamayadi); bu yerda so'ralmaydi. Token
    // faqat admin so'rovida beriladi (`/api/encode/live`, `gh`).
    let repo = tg_secret(env, "GH_REPO");
    if repo.contains('/') && tg_secret(env, "GH_READ_TOKEN").is_empty() {
        let mut wfs: Vec<&str> = ENCODE_WORKFLOWS.iter().map(|(_, f)| *f).collect();
        wfs.push(GH_WORKFLOW);
        'found: for (st, wf) in ["in_progress", "queued"].iter().flat_map(|st| wfs.iter().map(move |wf| (*st, *wf))) {
            let Ok((200, v)) = gh_api(env, Method::Get,
                &format!("/repos/{repo}/actions/workflows/{wf}/runs?status={st}&per_page=1"), None).await
            else { continue };
            let Some(run) = v["workflow_runs"].as_array().and_then(|a| a.first()).cloned() else { continue };
            let id = run["id"].as_i64().unwrap_or(0);
            let mut steps = Vec::new();
            if let Ok((200, j)) = gh_api(env, Method::Get,
                &format!("/repos/{repo}/actions/runs/{id}/jobs?per_page=1"), None).await
            {
                if let Some(job) = j["jobs"].as_array().and_then(|a| a.first()) {
                    for s in job["steps"].as_array().cloned().unwrap_or_default() {
                        steps.push(json!({
                            "name": s["name"], "status": s["status"],
                            "conclusion": s["conclusion"],
                            "started_at": s["started_at"], "completed_at": s["completed_at"],
                        }));
                    }
                }
            }
            out["github"] = json!({
                "id": id, "status": run["status"], "url": run["html_url"],
                "started_at": run["run_started_at"], "steps": steps, "workflow": wf,
            });
            break 'found;
        }
    }
    out
}

/// Bot "Holat" xabari uchun jonli holat matni (bo'sh — ma'lumot yo'q).
/// Endi "Holat" `livewatch::app_status` dan foydalanadi; bu zaxira uchun qoldi.
#[allow(dead_code)]
async fn encode_live_text(env: &Env) -> String {
    let live = encode_live(env).await;
    let mut parts = Vec::new();
    if let Some(st) = live["status"].as_object() {
        let (a, s) = (jint(&live["status"], "anime_id"), jint(&live["status"], "season_id"));
        if a > 0 {
            let (an, sn) = encbot_titles(env, a, s).await
                .unwrap_or_else(|| (format!("anime #{a}"), format!("bo'lim #{s}")));
            parts.push(format!("\u{1F3AC} <b>{}</b> \u{2014} {}, {}-qism\n    {}",
                html_escape(&an), html_escape(&sn), jint(&live["status"], "epizod_number"),
                st.get("progress_text").and_then(|v| v.as_str()).unwrap_or("")));
        } else {
            parts.push("\u{1F4A4} Runner hozir qism kodlamayapti.".to_string());
        }
        let upd = jint(&live["status"], "updated_at");
        if upd > 0 {
            parts.push(format!("\u{1F552} {} soniya oldin yangilangan", ((now_ms() - upd) / 1000).max(0)));
        }
        let lines: Vec<String> = live["status"]["lines"].as_array().cloned().unwrap_or_default().iter()
            .rev().take(6).rev().filter_map(|l| l.as_str().map(html_escape)).collect();
        if !lines.is_empty() {
            parts.push(format!("<pre>{}</pre>", lines.join("\n")));
        }
    } else if let Some(e) = live["status_error"].as_str() {
        parts.push(format!("\u{26A0}\u{FE0F} {}", html_escape(e)));
    }
    if let Some(g) = live["github"].as_object() {
        let cur = g.get("steps").and_then(|v| v.as_array()).and_then(|a| a.iter()
            .find(|s| s["status"].as_str() == Some("in_progress")).cloned());
        parts.push(format!("\u{1F419} GitHub: {}{}",
            html_escape(g.get("status").and_then(|v| v.as_str()).unwrap_or("")),
            cur.and_then(|s| s["name"].as_str().map(|n| format!(" \u{2014} {}", html_escape(n))))
                .unwrap_or_default()));
    }
    parts.join("\n")
}

/// `encode.yml` ning tugamagan (kutayotgan yoki ishlayotgan) run'i bormi.
/// `?status=` filtri ISHLATILMAYDI (u ishlayotgan run'ni ko'rsatmay qolishi
/// mumkin, `encode_kick` dagi izohga qarang) — oxirgi run'lar ro'yxati
/// olinib, holati shu yerda tekshiriladi. Xato bo'lsa — bot uchun matn.
async fn encode_gh_busy(env: &Env, repo: &str) -> std::result::Result<bool, String> {
    gh_workflow_busy(env, repo, GH_WORKFLOW).await
}

/// Workflow'ning tugamagan run'i bormi (`encode_gh_busy` izohiga qarang).
async fn gh_workflow_busy(env: &Env, repo: &str, workflow: &str) -> std::result::Result<bool, String> {
    match gh_api(env, Method::Get,
        &format!("/repos/{repo}/actions/workflows/{workflow}/runs?per_page=10"), None).await {
        Ok((200, v)) => {
            // ZOMBI QO'RIQCHI: GitHub ba'zan runni 'queued' holatida ABADIY qoldiradi —
            // uni bekor qilish ham (409), o'chirish ham (403, tugallanmagan) ishlamaydi.
            // Bunday run yangi dispatch'ga abadiy yo'l bermasin: 8 soatdan eski
            // 'tugamagan' runlar hisobga olinmaydi (legit run maksimal ~5,7 soat: 340 min).
            // TG Download run'i 3 soatlik chegaraga ega — undan eski "tugamagan" run zombie:
            // yangi dispatch'ni bloklamasin.
            let max_age_ms: i64 = if workflow == "tgdl.yml" {
                3 * 60 * 60 * 1000
            } else {
                8 * 60 * 60 * 1000
            };
            let now = js_sys::Date::now() as i64;
            Ok(v["workflow_runs"].as_array().map(|a| a.iter().any(|r| {
                let st = r["status"].as_str().unwrap_or("completed");
                if st == "completed" { return false; }
                let started = js_sys::Date::parse(r["run_started_at"].as_str()
                    .or(r["created_at"].as_str()).unwrap_or("")) as i64;
                started <= 0 || now - started < max_age_ms
            })).unwrap_or(false))
        }
        Ok((code, v)) => Err(format!("\u{26A0}\u{FE0F} GitHub javobi {code}: {}",
            html_escape(v["message"].as_str().unwrap_or("")))),
        Err(e) => Err(format!("\u{26A0}\u{FE0F} Actions avtomatik ishga tushmadi: {}",
            html_escape(&e.to_string()))),
    }
}

/// Ishni olgan run hali ishlayaptimi: `runner` = `<run_id>-<attempt>`
/// (`run.py`). `Some(false)` — run tugagan yoki yo'q (ish bo'shatiladi),
/// `Some(true)` — ishlayapti, `None` — aniqlab bo'lmadi (tegilmaydi).
async fn encode_run_alive(env: &Env, repo: &str, runner: &str) -> Option<bool> {
    let id = runner.split('-').next().and_then(|x| x.parse::<i64>().ok()).filter(|x| *x > 0);
    let Some(id) = id else {
        // Run raqamisiz (qo'lda, `local`) — workflow'ning biror run'i ishlayaptimi.
        return encode_gh_busy(env, repo).await.ok();
    };
    match gh_api(env, Method::Get, &format!("/repos/{repo}/actions/runs/{id}"), None).await {
        Ok((200, v)) => Some(v["status"].as_str().map(|s| s != "completed").unwrap_or(true)),
        Ok((404, _)) => Some(false),
        _ => None,
    }
}

/// Navbatda ish bo'lsa-yu, uni hech kim bajarmayotgan bo'lsa —
/// `encode.yml` ni ishga tushiradi. Natija matni (bot xabari uchun).
///
/// Bazaga faqat O'QISH (bitta so'rov); Actions ishlayotgan bo'lsa
/// GitHub'ga umuman borilmaydi.
async fn encode_kick_legacy(env: &Env) -> String {
    let now = now_ms();
    let res = turso_exec(env,
        "SELECT
           (SELECT COUNT(*) FROM encode_jobs WHERE state='queued' OR (state='running' AND lease_until<=?)) AS pending,
           (SELECT COUNT(*) FROM encode_jobs WHERE state='running' AND lease_until<=?) AS stale,
           (SELECT COUNT(*) FROM encode_jobs WHERE state='running' AND lease_until>?) AS active,
           (SELECT COALESCE(MAX(lease_until),0) FROM encode_jobs WHERE state='running') AS lease_max",
        vec![TursoArg::int(now), TursoArg::int(now), TursoArg::int(now)]).await;
    let Some(r) = res.ok().and_then(|r| first_row(&r)) else {
        return "\u{26A0}\u{FE0F} Navbatni o'qib bo'lmadi.".into();
    };
    let (mut pending, mut active) = (jint(&r, "pending"), jint(&r, "active"));
    // ESKIRGAN "ISHLAYAPTI": run qo'lda bekor qilingan/o'lgan bo'lsa ish bazada
    // ijarasi bilan "ishlayapti" bo'lib turaveradi. Oxirgi heartbeat 4 daqiqadan
    // oldin bo'lsa (yangi runner heartbeat yubormaydi — har safar) ishni olgan
    // run GitHub'dan tekshiriladi va u TUGAGAN bo'lsagina ish bo'shatiladi.
    //
    // TOPILGAN XATO (2026-10): avval `runs?status=in_progress` ro'yxati
    // so'ralardi. GitHub bu filtrni qidiruv indeksidan beradi va ishlayotgan
    // run unda ko'pincha ko'rinmaydi — worker har 10 daqiqada ishlayotgan
    // ishni "o'lgan" deb navbatga qaytarar, yangi run ochar (botga "Actions
    // ishga tushirildi"), eski run esa natijani yozolmay (409) qismni boshidan
    // kodlardi: navbat soatlab qimirlamasdi. Endi ishni olgan run (`runner` =
    // `<run_id>-<attempt>`) TO'G'RIDAN-TO'G'RI `/actions/runs/<id>` bilan
    // tekshiriladi. Bo'shatishda urinish qaytarilmaydi: run haqiqatan o'lgan
    // bo'lsa (masalan xotira yetmay), shu qism 3 martadan keyin "xato" bo'ladi
    // va navbatni cheksiz to'sib turmaydi.
    let long_lease = jint(&r, "lease_max") - now > ENCODE_LEASE_MS;
    if active > 0 && (long_lease || now - (jint(&r, "lease_max") - ENCODE_LEASE_MS) > 4 * 60 * 1000) {
        let repo = tg_secret(env, "GH_REPO");
        let runners = turso_exec(env,
            "SELECT DISTINCT runner FROM encode_jobs WHERE state='running' AND lease_until>?",
            vec![TursoArg::int(now)]).await;
        if let (true, Ok(runners)) = (repo.contains('/'), runners) {
            let mut dead = Vec::new();
            for row in rows_of(&runners) {
                let runner = row["runner"].as_str().unwrap_or("").to_string();
                match encode_run_alive(env, &repo, &runner).await {
                    Some(false) => dead.push(runner),
                    _ => {}
                }
            }
            for runner in &dead {
                let n = turso_exec(env,
                    "UPDATE encode_jobs SET state='queued', runner='', lease_until=0, progress=''
                      WHERE state='running' AND runner=? RETURNING epizod_id",
                    vec![TursoArg::text(runner)]).await
                    .map(|v| rows_of(&v).len() as i64).unwrap_or(0);
                pending += n;
                active -= n;
            }
        }
    }
    if active > 0 {
        return "\u{2699}\u{FE0F} Kodlash hozir ishlayapti — navbatdagilar ketma-ket kodlanadi.".into();
    }
    if pending == 0 {
        return "\u{2705} Kodlanadigan video qolmadi.".into();
    }
    // Kodlash repo'si (`owner/repo`) — faqat `GH_REPO` secret'idan; yo'q
    // bo'lsa Actions ishga tushirilmaydi (eski repoga adashib ketmasin).
    let repo = tg_secret(env, "GH_REPO");
    if !repo.contains('/') {
        return "\u{26A0}\u{FE0F} GH_REPO o'rnatilmagan — Actions ishga tushirilmadi.".into();
    }
    // Run allaqachon kutayotgan yoki ishga tushayotgan bo'lsa — ikkinchisi kerak emas.
    match encode_gh_busy(env, &repo).await {
        Ok(true) => return "\u{23F3} Kodlash dasturi (GitHub Actions) ishga tushmoqda — biroz kuting.".into(),
        Ok(false) => {}
        Err(e) => return e,
    }
    // PANDANI YO'Q QILISH: bir vaqtda ikki joydan (cron, bot tugmasi, qism
    // qo'shish) kelgan ikkita so'rov GitHub ro'yxatida hali ko'rinmagan
    // run'ni ko'rmay, ikkovi ham yangi run ochib yuborardi. Shu sabab
    // ishga tushirish huquqi bazada ATOMIK olinadi: oxirgi ishga tushirishdan
    // 6 daqiqa o'tmagan bo'lsa (yoki boshqa so'rov hozirgina olgan bo'lsa) —
    // ikkinchisi tegmaydi.
    let claim = turso_exec(env,
        "INSERT INTO app_config (cfg_key,cfg_value) VALUES ('encode_kicked_at', ?)
         ON CONFLICT(cfg_key) DO UPDATE SET cfg_value=excluded.cfg_value
           WHERE CAST(app_config.cfg_value AS INTEGER) < ?
         RETURNING cfg_key",
        vec![TursoArg::text(&now.to_string()), TursoArg::int(now - 6 * 60 * 1000)]).await;
    if !claim.ok().and_then(|r| first_row(&r)).is_some() {
        return "\u{23F3} Kodlash dasturi hozirgina ishga tushirilgan — biroz kuting.".into();
    }
    match gh_api(env, Method::Post,
        &format!("/repos/{repo}/actions/workflows/{GH_WORKFLOW}/dispatches"),
        Some(json!({"ref": "main"}))).await {
        Ok((204, _)) => "\u{25B6}\u{FE0F} Kodlash boshlandi (GitHub Actions ishga tushirildi).".into(),
        Ok((code, v)) => format!("\u{26A0}\u{FE0F} Actions ishga tushmadi (GitHub {code}): {}",
            html_escape(v["message"].as_str().unwrap_or(""))),
        Err(e) => format!("\u{26A0}\u{FE0F} Actions ishga tushmadi: {}", html_escape(&e.to_string())),
    }
}

/// Sifat-workflow'larni (360p/480p/720p/1080p) KUTAYOTGAN ISH BO'LGANDA ishga tushiradi — har biri o'z
/// sifati uchun alohida va bir vaqtda. Navbatga qism qo'yilganda, o'lchov yozilganda va cron'da (har 10 daqiqa)
/// chaqiriladi. Natija matni (bot xabari uchun). Repoda yangi workflow fayllari hali yo'q bo'lsa —
/// eski `encode.yml` (hamma sifat ketma-ket) ishga tushadi.
/// Yengil variant (bot/ilova so'rovi ichida: Cloudflare subrequest chegarasi) — faqat sanash va ishga tushirish.
async fn encode_kick(env: &Env) -> String {
    encode_kick_full(env, false).await
}

/// `full` — cron: hal bo'lib qolgan qismlarni yakunlash va eskirgan "ishlayapti"ni GitHub'dan tekshirib bo'shatish ham.
/// Qolib ketgan sifatlarni qayta navbatga qo'yadi (urinishlar `ENCODE_MAX_ATTEMPTS` dan kam bo'lsa):
///   * `error` holatidagi sifat/qism (fatal bo'lmagan yoki urinishi tugamagan);
///   * `done` deb belgilangan, lekin jurnalda (`done` ro'yxati) yo'q va R2'da ham kutmayotgan sifat (yuklanmay yo'qolgan).
async fn encode_requeue_stuck(env: &Env) {
    let m = TursoArg::int(ENCODE_MAX_ATTEMPTS);
    let _ = turso_exec(env,
        "UPDATE encode_jobs SET state='queued', runner='', lease_until=0, error=''
          WHERE state='error' AND attempts<? AND EXISTS (SELECT 1 FROM encode_q w WHERE w.anime_id=encode_jobs.anime_id
                AND w.season_id=encode_jobs.season_id AND w.epizod_id=encode_jobs.epizod_id
                AND w.queued_at=encode_jobs.queued_at AND w.state IN ('error','done') AND w.attempts<?)",
        vec![m.clone(), m.clone()]).await;
    let _ = turso_exec(env,
        "UPDATE encode_q SET state='queued', runner='', lease_until=0, progress='', error=''
          WHERE attempts<? AND state IN ('error','done')
            AND EXISTS (SELECT 1 FROM encode_jobs j WHERE j.anime_id=encode_q.anime_id AND j.season_id=encode_q.season_id
                  AND j.epizod_id=encode_q.epizod_id AND j.queued_at=encode_q.queued_at
                  AND instr(j.done, ',' || encode_q.quality || ',')=0)
            AND NOT EXISTS (SELECT 1 FROM r2_files r WHERE r.anime_id=encode_q.anime_id AND r.season_id=encode_q.season_id
                  AND r.epizod_id=encode_q.epizod_id AND r.queued_at=encode_q.queued_at AND r.quality=encode_q.quality
                  AND r.kind='mp4')",
        vec![m]).await;
}

async fn encode_kick_full(env: &Env, full: bool) -> String {
    let now = now_ms();
    let repo = tg_secret(env, "GH_REPO");
    if encode_paused(env) {
        let n = if full && repo.contains('/') { encode_cancel_runs(env, &repo).await } else { 0 };
        return format!("\u{23F8}\u{FE0F} Kodlash TO'XTATILGAN (ENCODE_PAUSE=1){}",
            if n > 0 { format!(", {n} ta run bekor qilindi") } else { String::new() });
    }
    if !repo.contains('/') {
        return "\u{26A0}\u{FE0F} GH_REPO o'rnatilmagan — Actions ishga tushirilmadi.".into();
    }
    // 0. Navbatda qolib ketgan, Telegram'ga yetib bormagan sifatlar — urinishlar tugamagan bo'lsa qayta kodlanadi.
    if full {
        encode_requeue_stuck(env).await;
    }
    // 1. Hal bo'lib qolgan, lekin yakunlanmagan qismlar (zaxira: yakunlash yozuvi yo'qolgan bo'lsa).
    if full {
        let per_q: Vec<String> = QUALITIES.iter().map(|q| format!(
            "(CASE WHEN instr(j.done, ',{q},')>0 OR EXISTS (SELECT 1 FROM encode_q w WHERE w.anime_id=j.anime_id
                  AND w.season_id=j.season_id AND w.epizod_id=j.epizod_id AND w.queued_at=j.queued_at
                  AND w.quality='{q}' AND w.state IN ('done','skip','error')) THEN 1 ELSE 0 END)")).collect();
        let sql = format!(
            "SELECT j.anime_id AS anime_id, j.season_id AS season_id, j.epizod_id AS epizod_id, j.queued_at AS queued_at
               FROM encode_jobs j WHERE j.state='queued' AND ({})>={} LIMIT 5", per_q.join("+"), QUALITIES.len());
        if let Ok(r) = turso_exec(env, &sql, vec![]).await {
            for j in rows_of(&r) {
                encode_settle(env, jint(&j, "anime_id"), jint(&j, "season_id"), jint(&j, "epizod_id"), jint(&j, "queued_at")).await;
            }
        }
    }
    // 2. Eskirgan "ishlayapti": run o'lgan/bekor qilingan bo'lsa ish ijarasi bilan osilib qolmasin.
    // Run (`runner` = `<run_id>-<attempt>`) GitHub'dan TO'G'RIDAN-TO'G'RI tekshiriladi; faqat TUGAGAN
    // bo'lsagina bo'shatiladi (aniqlab bo'lmasa tegilmaydi).
    for (table, extra) in [("encode_q", "progress=''"), ("encode_jobs", "progress=''")] {
        if !full { break; }
        if let Ok(runners) = turso_exec(env,
            &format!("SELECT DISTINCT runner FROM {table} WHERE state='running' AND lease_until>?"),
            vec![TursoArg::int(now)]).await {
            for row in rows_of(&runners) {
                let runner = row["runner"].as_str().unwrap_or("").to_string();
                if runner.is_empty() || encode_run_alive(env, &repo, &runner).await != Some(false) {
                    continue;
                }
                let _ = turso_exec(env,
                    &format!("UPDATE {table} SET state='queued', runner='', lease_until=0, {extra}
                               WHERE state='running' AND runner=?"),
                    vec![TursoArg::text(&runner)]).await;
            }
        }
    }
    // 3. Har sifat bo'yicha kutayotganlar (bitta so'rov).
    let mut sel = String::from("SELECT ");
    let mut joins = String::new();
    let mut args: Vec<TursoArg> = Vec::new();
    for (i, q) in QUALITIES.iter().enumerate() {
        if i > 0 { sel.push_str(", "); }
        sel.push_str(&format!(
            "COALESCE(SUM(CASE WHEN instr(j.done, ',{q},')=0
                  AND (w{i}.state IS NULL OR w{i}.state='queued' OR (w{i}.state='running' AND w{i}.lease_until<=?))
                 THEN 1 ELSE 0 END),0) AS n{i}"));
        joins.push_str(&format!(
            " LEFT JOIN encode_q w{i} ON w{i}.anime_id=j.anime_id AND w{i}.season_id=j.season_id
                  AND w{i}.epizod_id=j.epizod_id AND w{i}.quality='{q}' AND w{i}.queued_at=j.queued_at"));
        args.push(TursoArg::int(now));
    }
    // Shu sifat-workflow hozir ish bajarayotgan bo'lsa (faol ijara) — GitHub'dan so'ralmaydi (subrequest tejaladi).
    let mut act = String::new();
    for (i, q) in QUALITIES.iter().enumerate() {
        act.push_str(&format!(", (SELECT COUNT(*) FROM encode_q r WHERE r.quality='{q}' AND r.state='running' AND r.lease_until>?) AS r{i}"));
        args.push(TursoArg::int(now));
    }
    let sql = format!("{sel}{act}, (SELECT COUNT(*) FROM encode_jobs WHERE state='running' AND lease_until>?) AS legacy
                       FROM encode_jobs j{joins} WHERE j.state='queued'");
    args.push(TursoArg::int(now));
    let Some(r) = turso_exec(env, &sql, args).await.ok().and_then(|r| first_row(&r)) else {
        return "\u{26A0}\u{FE0F} Navbatni o'qib bo'lmadi.".into();
    };
    if jint(&r, "legacy") > 0 {
        return "\u{2699}\u{FE0F} Kodlash hozir ishlayapti (eski usul) — navbatdagilar ketma-ket kodlanadi.".into();
    }
    let counts: Vec<i64> = (0..QUALITIES.len()).map(|i| jint(&r, &format!("n{i}"))).collect();
    if counts.iter().all(|n| *n <= 0) {
        // Yangi workflow'larda ish yo'q; eski usulda kutayotgani bo'lishi mumkin emas (bir xil navbat).
        return "\u{2705} Kodlanadigan video qolmadi.".into();
    }
    let (mut started, mut running, mut missing, mut asked) = (Vec::new(), Vec::new(), 0usize, 0usize);
    let mut notes: Vec<String> = Vec::new();
    // Telegram sessiyasi ulangan sifatlar (`sess_ok_<q>`): sessiyasiz workflow ishga tushirilmaydi.
    let sess_ok: Vec<String> = turso_exec(env,
        "SELECT cfg_key FROM app_config WHERE cfg_key LIKE 'sess_ok_%' AND cfg_value='1'", vec![]).await.ok()
        .map(|r| rows_of(&r).iter().filter_map(|x| x["cfg_key"].as_str().map(String::from)).collect()).unwrap_or_default();
    let mut nosess: Vec<&str> = Vec::new();
    let mut occupied = (0..QUALITIES.len()).map(|i| jint(&r, &format!("r{i}"))).sum::<i64>().max(0) as usize;
    let mut busy_map = std::collections::HashMap::new();
    for (i, (q, wf)) in ENCODE_WORKFLOWS.iter().enumerate() {
        if jint(&r, &format!("r{i}")) > 0 {
            continue;
        }
        if let Ok(busy) = gh_workflow_busy(env, &repo, wf).await {
            busy_map.insert(*q, busy);
            if busy {
                occupied += 1;
            }
        }
    }
    for (i, (q, wf)) in ENCODE_WORKFLOWS.iter().enumerate() {
        if counts[i] <= 0 {
            continue;
        }
        if false && !sess_ok.iter().any(|k| *k == format!("sess_ok_{q}")) {
            nosess.push(*q);
            continue;
        }
        asked += 1;
        if jint(&r, &format!("r{i}")) > 0 {
            running.push(*q);
            continue;
        }
        let mapped_busy = busy_map.get(q).copied();
        let busy = match mapped_busy {
            Some(value) => value,
            None => match gh_workflow_busy(env, &repo, wf).await {
                Ok(value) => value,
                Err(e) => {
                    if e.contains("404") { missing += 1; notes.push(format!("{q}: {wf} topilmadi (404)")); } else { notes.push(e); }
                    continue;
                }
            },
        };
        if busy {
            if mapped_busy.is_none() {
                occupied += 1;
            }
            // QO'RIQCHI: bu sifat uchun ish kutyapti, faol ijara yo'q, lekin run "tugamagan" — osilib qolgan (navbatda yoki
            // ishga tushmagan) run yangi run'ga yo'l bermaydi. 25 daqiqadan eski bunday run bekor qilinadi (keyingi cron qayta ishga tushiradi).
            if full {
                let n = encode_cancel_stale(env, &repo, wf, 25 * 60 * 1000).await;
                if n > 0 {
                    notes.push(format!("\u{1F9F9} {q}: osilib qolgan {n} ta run bekor qilindi (qayta ishga tushiriladi)"));
                }
            }
            running.push(*q);
            continue;
        }
        if !encode_slot_available(started.len(), occupied) {
            continue;
        }
        // PANDANI YO'Q QILISH: bir vaqtda ikki joydan (cron, bot, o'lchov) kelgan so'rovlar bitta workflow'ni
        // ikki marta ishga tushirmasin — huquq bazada ATOMIK olinadi (90 soniya).
        let claim = turso_exec(env,
            &format!("INSERT INTO app_config (cfg_key,cfg_value) VALUES ('encode_kicked_{q}', ?)
                      ON CONFLICT(cfg_key) DO UPDATE SET cfg_value=excluded.cfg_value
                        WHERE CAST(app_config.cfg_value AS INTEGER) < ?
                      RETURNING cfg_key"),
            vec![TursoArg::text(&now.to_string()), TursoArg::int(now - 90 * 1000)]).await;
        if !claim.ok().and_then(|r| first_row(&r)).is_some() {
            occupied += 1;
            running.push(*q);
            continue;
        }
        match gh_api(env, Method::Post, &format!("/repos/{repo}/actions/workflows/{wf}/dispatches"),
            Some(json!({"ref": "main"}))).await {
            Ok((204, _)) => started.push(*q),
            Ok((404, _)) => { missing += 1; notes.push(format!("{q}: {wf} topilmadi yoki o'chirilgan (404)")); }
            Ok((code, v)) => notes.push(format!("{q}: GitHub {code} {}", html_escape(v["message"].as_str().unwrap_or("")))),
            Err(e) => notes.push(format!("{q}: {}", html_escape(&e.to_string()))),
        }
    }
    if !nosess.is_empty() {
        notes.push(format!("\u{1F511} {}: Telegram sessiyasi ulanmagan (Bosh menyu \u{2192} \u{00AB}\u{1F511} Yangi sessiya\u{00BB})", nosess.join(", ")));
        if started.is_empty() && running.is_empty() && asked == 0 {
            return format!("\u{26A0}\u{FE0F} Kodlash boshlanmadi: {}", notes.join("; "));
        }
    }
    // Yangi workflow fayllari repoda hali yo'q (`setup-autoencode` ishlamagan) — eski usulga qaytiladi.
    if asked > 0 && missing == asked && started.is_empty() && running.is_empty()
        && encode_slot_available(started.len(), occupied) {
        return encode_kick_legacy(env).await;
    }
    if !started.is_empty() {
        return format!("\u{25B6}\u{FE0F} Kodlash boshlandi: {} (GitHub Actions ishga tushirildi).{}{}",
            started.join(", "),
            if running.is_empty() { String::new() } else { format!("\n\u{2699}\u{FE0F} Allaqachon ishlayapti: {}.", running.join(", ")) },
            if notes.is_empty() { String::new() } else { format!("\n{}", notes.join("\n")) });
    }
    if !notes.is_empty() {
        return format!("\u{26A0}\u{FE0F} Actions ishga tushmadi: {}", notes.join("; "));
    }
    format!("\u{2699}\u{FE0F} Kodlash hozir ishlayapti ({}) — navbatdagilar sifat bo'yicha parallel kodlanadi.", running.join(", "))
}

/// CRON (har 10 daqiqa, `wrangler.toml`): navbat va Actions tekshiruvi.
/// Ilovadan o'chirilgan qismlarning tomosha tarixi (hamma foydalanuvchida).
///
/// O'chirish endi tarixni ham darhol tozalaydi; bu esa ESKI (o'zgarishdan
/// oldin o'chirilgan) va eski navbatdan qayta kelgan qatorlar uchun.
/// Kuniga bir marta, 03:20 UTC (08:20 Toshkent) — cron har 10 daqiqada,
/// ya'ni 10 daqiqalik oynaga bir marta tushadi. `NOT IN (SELECT ...)`
/// ichki so'rovni bir marta yig'adi: o'qish = tarix + qismlar soni (har
/// qator uchun qayta skan emas). `epizod_db` bo'sh bo'lsa hech narsa
/// o'chirilmaydi (ehtiyot).
async fn cleanup_orphan_history(env: &Env) {
    let in_day = (now_ms() / 60_000) % (24 * 60);
    if !(200..210).contains(&in_day) { return; }
    let _ = turso_exec(env,
        "DELETE FROM watch_history_db
          WHERE (anime_id, season_id, epizod_id) NOT IN
                (SELECT anime_id, season_id, epizod_id FROM epizod_db)
            AND EXISTS (SELECT 1 FROM epizod_db)",
        vec![]).await;
}

#[event(scheduled)]
async fn scheduled(ev: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    // UZ: cron har daqiqada: Ample 60 soniya bo'sh tursa uxlab qoladi, shuning uchun har daqiqada yengil so'rov (uyg'otish). Og'ir ishlar avvalgidek har 10 daqiqada.
    // EN: cron runs every minute: a light ping keeps Ample awake; the heavy jobs below still run every 10 minutes.
    {
        // Fondagi ishlar (o'chirishdan keyingi tozalash): tugamagan bo'lsa Ample ish yurituvchisi qayta uyg'otiladi.
        jobs_cron(&env).await;
        anibla::cron(&env).await;
        if ((ev.schedule() / 60_000.0) as i64) % 10 != 0 { return; }
        // "TG Download" navbati — CRON: har 10 daqiqada (foydalanuvchi talabi). Har run bitta
        // ish qiladi; navbatda ish bo'lsa va run ishlamayotgan bo'lsa yangi run ochiladi.
        // Ish tugagach esa keyingi run DARHOL ochiladi (`/api/tgdl/report` -> `kick_force`).
        let tq: Vec<Value> = config_get(&env, "tgdl_q").await
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        if !tq.is_empty() {
            let _ = tgdl::kick(&env).await;
        }
    }
    // Kodlash navbati BIRINCHI: Cloudflare bitta chaqiruvda ~50 ta ichki so'rovga ruxsat beradi (subrequest). Quyidagi bot/navbatlar ularni
    // ishlatib bo'lgach 720p/1080p workflow'lari ishga tushmay qolardi (har 10 daqiqada bitta-ikkita sifat, "oxirgi sifat kech boshlanadi").
    let msg = encode_kick_full(&env, true).await;
    // "wrong file_id" bilan to'xtagan eski ishlarni qayta yuklashga ko'chirish (Bleach 348 kabi);
    // shu yerda yeyiladi — navbatga qaytarilsa pastdagi `anibla::kick` o'sha tickda yo'lga tushiradi.
    origin_lost_sweep(&env).await;
    // "Anibla yuklash" navbati — ALOHIDA workflow (`anibla::kick`). Kodlashdan
    // keyin DARHOL: subrequest budjeti tugab qolsa ham yuklovchi to'xtab qolmasin.
    let _ = anibla::kick(&env).await;
    // Asosiy bot webhook'i: bot almashsa (token yangilansa) unga hech kim so'rov
    // yubormaguncha webhook qo'yilmasdi va bot /start'ga jim turardi. Cron uni
    // 10 daqiqa ichida o'zi qo'yadi (manzil — oldingi webhook'dan saqlangan).
    {
        let origin = worker_origin(&env).await;
        if !origin.is_empty() { ensure_webhook(&env, &origin).await; }
    }
    if !encbot_token(&env).is_empty() {
        let origin = worker_origin(&env).await;
        ensure_encbot_webhook(&env, &origin).await;
    }
    // To'plamlar (emoji/GIF/stiker) — ALOHIDA workflow (`packs::kick`); kodlashga tegmaydi.
    let _ = packs::kick(&env).await;
    packs::cleanup_rejected(&env).await;
    cleanup_orphan_history(&env).await;
    // "Post kodlash" — ALOHIDA workflow (`postbot::kick`).
    let _ = postbot::kick(&env).await;
    // Qism kadrlari — ALOHIDA workflow (`frames::kick`).
    let _ = frames::kick(&env).await;
    // Kanaldagi eski asl video bo'laklarini asosiy hisob bilan tozalash — ALOHIDA workflow (`partdel::tick`).
    let _ = partdel::tick(&env).await;
    // Bir martalik qismlar oralig'ini tozalash (`app_config.ep_purge` bo'lsagina).
    purge::tick(&env).await;
    // "Manga tarjima" navbati — ALOHIDA workflow (`trbot::kick`).
    let _ = trbot::kick(&env).await;
    // "Siqish" navbati — ALOHIDA workflow (`cmpbot::kick`).
    let _ = cmpbot::kick(&env).await;
    // "Dublyaj" navbati — ALOHIDA workflow (`dubbot::kick`).
    let _ = dubbot::kick(&env).await;
    // Video ombori (`vd`): saqlash / migratsiya navbati bo'lsa ALOHIDA workflow'lar uyg'otiladi.
    vd::cron(&env).await;
    // R2 oraliq ombori: Telegram'ga yuklanmagan fayllar bo'lsa yuklovchi workflow ishga tushadi; eskirganlar tozalanadi.
    let _ = r2::kick(&env).await;
    r2::cleanup(&env).await;
    // Faqat ishga tushirilganda yoki xato bo'lsa adminga xabar. Xato
    // (masalan token yo'q) har 10 daqiqada takrorlanmasin — soatiga bir.
    let hourly = (now_ms() / 600_000) % 6 == 0;
    if msg.starts_with('\u{25B6}') || (hourly && msg.starts_with('\u{26A0}')) {
        let token = encbot_token(&env);
        let body = json!({"chat_id": ADMIN_TELEGRAM_ID, "text": format!("Cron: {msg}"), "parse_mode": "HTML"});
        if token.is_empty() {
            let _ = tg_api(&env, "sendMessage", body).await;
        } else {
            let _ = tg_api_tok(&token, "sendMessage", body).await;
        }
    }
}

/// Video ombori (`vd`) foydalanuvchi yo'llari (sessiya bilan): `info`, kichik fayl (`small`), katta fayl yuklashi (`up/init`, `up/complete`).
/// DIQQAT: bular `/api/vd/` ostida — `tg_route` (`/api/tg/`) ga TUSHMAYDI, shu sabab alohida yo'naltiriladi.
async fn vd_user_route(mut req: Request, env: &Env, path: &str, method: Method, ctx: &Context) -> Result<Response> {
    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);
    let admin = is_admin(&u);
    match (method, path) {
        (Method::Post, "/api/vd/info") => {
            let body: Value = req.json().await.unwrap_or(json!({}));
            vd::info_for(env, &u, me, admin, &body, ctx).await
        }
        // Kichik fayl (<= 18 MiB): worker o'zi shifrlab Telegram'ga saqlaydi (R2/Actions kerak emas).
        (Method::Put, "/api/vd/small") => {
            let name = req.url()?.query_pairs().find(|(k, _)| k == "name").map(|(_, v)| v.to_string()).unwrap_or_default();
            vd::small(env, me, admin, &name, req).await
        }
        // Katta fayl: 18 MiB bo'laklar worker orqali Telegram'ga (R2 va Actions kerak emas).
        (Method::Post, "/api/vd/cup/init") => {
            let body: Value = req.json().await.unwrap_or(json!({}));
            vd::cup_init(env, me, admin, &body).await
        }
        (Method::Put, "/api/vd/cup/chunk") => {
            let u = req.url()?;
            let q = |k: &str| u.query_pairs().find(|(a, _)| a == k).map(|(_, v)| v.to_string()).unwrap_or_default();
            let (name, i) = (q("name"), q("i").parse::<u64>().unwrap_or(u64::MAX));
            vd::cup_chunk(env, me, admin, &name, i, req).await
        }
        (Method::Post, "/api/vd/cup/complete") => {
            let body: Value = req.json().await.unwrap_or(json!({}));
            vd::cup_complete(env, me, admin, &body).await
        }
        (Method::Post, "/api/vd/up/init") => {
            let body: Value = req.json().await.unwrap_or(json!({}));
            vd::up_init(env, me, admin, &body).await
        }
        (Method::Post, "/api/vd/up/complete") => {
            let body: Value = req.json().await.unwrap_or(json!({}));
            vd::up_complete(env, me, admin, &body).await
        }
        _ => err404("topilmadi"),
    }
}

async fn tg_route(mut req: Request, env: &Env, path: &str, method: Method) -> Result<Response> {
    // Ilova Telegram'ga ulanishi uchun kerakli qiymatlar.
    //
    // SESSIYASIZ beriladi: ilovaga telefon raqami bilan KIRISHning
    // o'zi shu qiymatlar bilan bo'ladi (kirishdan oldin sessiya yo'q).
    // Himoya — `app_gate`: so'rov imzosiz (ilovadan emas) bo'lsa bu
    // yerga yetib kelmaydi. Qiymatlar baribir APK ichidagi ilovaga
    // beriladi, ya'ni ular parol emas (`telegram.rs` ularni
    // telefonda shifrlab saqlaydi).
    if method == Method::Get && path == "/api/tg/config" {
        let (api_id, api_hash) = tg_api_creds(env);
        if api_id <= 0 || api_hash.is_empty() {
            return ok_nostore(json!({"enabled": false}));
        }
        return ok_nostore(json!({
            "enabled": true,
            // Kanal hali sozlanmagan bo'lsa ham telefon orqali
            // kirish ishlaydi — faqat videolar B2'dan.
            "video": tg_channel_id(env) != 0,
            // Admin ilovadan videoni shu kanalga yuklaydi.
            "channel": tg_channel_id(env),
            "api_id": api_id,
            "api_hash": api_hash,
            "bot": bot_username(env).await,
        }));
    }

    let Some(u) = session_user(env, &bearer(&req)).await? else {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    };
    let me = u["id"].as_i64().unwrap_or(0);

    match (method, path) {

        // Videoni foydalanuvchining bot chatiga yuboradi.
        // Javob: {"msg_id": N} — ilova faylni shu xabardan oladi.
        // Videoni foydalanuvchining bot chatiga yuboradi.
        //
        // KAMROQ SO'ROV: bazaga BITTA so'rov (obuna + fayl, pipeline)
        // va bazaga hech narsa YOZILMAYDI. Nusxani ilova o'zi
        // foydalanuvchi hisobi bilan o'chiradi (`rust_tg_clear_bot_chat`),
        // ya'ni worker nusxalarni kuzatmaydi va cron ham kerak emas.
        // Fayllarni foydalanuvchining bot chatiga yuboradi (bittasi
        // `file` yoki ko'pi `files` — masalan ekrandagi hamma
        // posterlar BITTA so'rovda, 100 tagacha).
        //
        // KAMROQ SO'ROV: bazaga BITTA so'rov (pipeline), bazaga hech
        // narsa YOZILMAYDI, Telegram'ga bitta `copyMessages`. Nusxani
        // ilova o'zi o'chiradi (`rust_tg_clear_bot_chat`).
        (Method::Post, "/api/tg/deliver") => {
            let body: Value = req.json().await.unwrap_or(json!({}));
            let mut names: Vec<String> = match body["files"].as_array() {
                Some(a) => a.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).collect(),
                None => vec![body["file"].as_str().unwrap_or("").trim().to_string()],
            };
            names.retain(|n| tg_safe_name(n));
            names.sort();
            names.dedup();
            names.truncate(100);
            if names.is_empty() {
                return json_resp(&json!({"error": "bad_file"}), 400);
            }
            let tg_user = u["telegram_id"].as_i64().unwrap_or(0);
            let channel = tg_channel_id(env);
            if tg_user == 0 || channel == 0 {
                return json_resp(&json!({"error": "disabled"}), 503);
            }
            // ── YOZISHMA FAYLLARI FAQAT SUHBAT ISHTIROKCHILARIGA ──
            //
            // TOPILGAN XATO: ilgari istalgan hisob `chat_<id>_...`
            // nomini bilsa (yoki taxmin qilsa) boshqa odamning
            // support'ga yuborgan rasmi/videosi/ovozini olardi.
            //
            // Endi `chat_` fayl beriladi, agar:
            //   * so'rovchi admin bo'lsa (u hamma suhbatni ko'radi);
            //   * fayl so'rovchining O'ZINIKI bo'lsa (`chat_<men>_`);
            //   * fayl so'rovchining suhbatidagi xabarda bo'lsa (admin
            //     unga yuborgan fayl) — `chat_messages` da tekshiriladi.
            // Oxirgisi bitta so'rov bilan va faqat shunday nomlar
            // bo'lsa (odatda ekranda bir nechta rasm).
            let admin = is_admin(&u);
            let own = format!("chat_{me}_");
            // To'plamga qo'shilishi kutilayotgan element (`pki_`) — faqat
            // egasiga va adminga (ko'rib chiqish uchun); to'plam fayllari
            // (`pk_`) esa hammaga ochiladi.
            let own_pki = format!("pki_{me}_");
            names.retain(|n| admin || !n.starts_with("pki_") || n.starts_with(&own_pki));
            if names.is_empty() {
                return json_resp(&json!({"error": "bad_file"}), 400);
            }
            let foreign: Vec<String> = if admin {
                Vec::new()
            } else {
                names.iter().filter(|n| n.starts_with("chat_") && !n.starts_with(&own)).cloned().collect()
            };
            let mut queries: Vec<(String, Vec<TursoArg>)> = Vec::new();
            let marks = vec!["?"; names.len()].join(",");
            queries.push((
                format!("SELECT file_name, msg_id, file_key FROM tg_files WHERE file_name IN ({marks})"),
                names.iter().map(|n| TursoArg::text(n)).collect(),
            ));
            queries.push(("SELECT expires_at FROM subs_db WHERE user_id=?".to_string(), vec![TursoArg::int(me)]));
            if !foreign.is_empty() {
                let marks = vec!["?"; foreign.len()].join(",");
                let mut args = vec![TursoArg::int(me)];
                args.extend(foreign.iter().map(|n| TursoArg::text(n)));
                queries.push((
                    format!("SELECT DISTINCT media_file FROM chat_messages WHERE user_id=? AND media_file IN ({marks})"),
                    args,
                ));
            }
            let refs: Vec<(&str, Vec<TursoArg>)> = queries.iter().map(|(q, a)| (q.as_str(), a.clone())).collect();
            let res = turso_many(env, &refs).await?;
            let allowed: std::collections::HashSet<String> = res.get(2)
                .map(|r| {
                    let c = r["cols"].as_array().cloned().unwrap_or_default();
                    r["rows"].as_array().cloned().unwrap_or_default().iter()
                        .filter_map(|row| row_to_obj(&c, row.as_array().unwrap_or(&vec![]))["media_file"]
                            .as_str().map(|v| v.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            // HAQIQIY TO'SIQ: pullik bo'limning bepul bo'lmagan qismlari obunasiz BERILMAYDI
            // (fayl ham, kalit ham) — `paid_episode_access` izohiga qarang.
            let until0 = res.get(1).and_then(first_row)
                .and_then(|r| r["expires_at"].as_i64()).unwrap_or(0);
            let access = paid_episode_access(env, &u, &names, Some(until0)).await;
            let denied = access.denied;
            let gated = access.gated;
            let found = res.first().cloned().unwrap_or(json!({}));
            let cols = found["cols"].as_array().cloned().unwrap_or_default();
            let mut keys = serde_json::Map::new();
            let mut pairs: Vec<(String, i64)> = found["rows"].as_array().cloned().unwrap_or_default()
                .iter()
                .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
                .filter_map(|o| {
                    let name = o["file_name"].as_str()?.to_string();
                    if foreign.contains(&name) && !allowed.contains(&name) {
                        return None;
                    }
                    if denied.contains(&name) {
                        return None;
                    }
                    let key = o["file_key"].as_str().unwrap_or("");
                    // Shifrlanmagan ASL video (kodlash botidan) — faqat
                    // adminga: u bot chatida Telegram'da ochiq ko'rinardi.
                    if !admin && name.starts_with("orig_") && key.is_empty() {
                        return None;
                    }
                    if !key.is_empty() {
                        keys.insert(name.clone(), json!(key));
                    }
                    Some((name, o["msg_id"].as_i64()?))
                })
                .collect();
            if pairs.is_empty() {
                if !denied.is_empty() {
                    return json_resp(&json!({"error": "subscription_required", "files": denied}), 402);
                }
                return json_resp(&json!({"error": "not_on_telegram"}), 404);
            }
            // Obuna faqat QISMLAR (ep_ va kodlanguncha ko'rsatiladigan
            // asl video orig_) uchun, SERVERDA tekshiriladi —
            // rasmlar va yozishma fayllari obunasiz ham ko'rinadi.
            let until = res.get(1).and_then(first_row)
                .and_then(|r| r["expires_at"].as_i64()).unwrap_or(0);
            // Pullik bo'limlar qismlari yuqorida (`paid_episode_access`) tekshirildi;
            // emoji/GIF/stiker uchun obuna alohida (`needs_pack_sub`).
            let _ = until;
            // `keys_only`: faqat ochish kalitlari (fayl botga NUSXALANMAYDI). Web keshdagi
            // fayllarni ochish uchun kalitni har safar ONLAYN oladi (diskda saqlanmaydi).
            if body["keys_only"].as_bool() == Some(true) {
                return ok_nostore(json!({"sent": 0, "files": [], "keys": keys}));
            }
            // `copyMessages` raqamlar O'SIB boradigan tartibda bo'lishini talab qiladi.
            pairs.sort_by_key(|(_, id)| *id);
            pairs.dedup_by_key(|(_, id)| *id);
            // ASL videolar (`orig_`) ilovada POST IZOHI bo'yicha topiladi
            // (kodlash boti qo'yganlarida fayl nomi Telegram'niki, masalan
            // `video.mp4`); kodlangan va boshqa fayllar — FAYL NOMI bo'yicha
            // (foydalanuvchi talabi). Shu sabab asl videolar izohi bilan,
            // qolganlari izohsiz nusxalanadi.
            let (with_cap, no_cap): (Vec<i64>, Vec<i64>) = {
                let (a, b): (Vec<&(String, i64)>, Vec<&(String, i64)>) =
                    pairs.iter().partition(|(n, _)| n.starts_with("orig_"));
                (a.iter().map(|(_, id)| *id).collect(), b.iter().map(|(_, id)| *id).collect())
            };
            let mut copied: Result<Value> = Ok(json!([]));
            let mut sent = 0usize;
            for (ids, remove) in [(no_cap, true), (with_cap, false)] {
                if ids.is_empty() || copied.is_err() {
                    continue;
                }
                copied = tg_api(env, "copyMessages", json!({
                    "chat_id": tg_user,
                    "from_chat_id": channel,
                    "message_ids": ids,
                    // Izohda ochish kaliti turadi — foydalanuvchiga nusxa
                    // IZOHSIZ boradi (ilova faylni nomi bo'yicha topadi,
                    // kalitni `keys` dan oladi).
                    "remove_caption": remove,
                    // Nusxa himoyasi (skrinshot/saqlash/forward taqiqi) hamma uchun,
                    // FAQAT admin hisobi (`ADMIN_TELEGRAM_ID`) bundan ozod.
                    "protect_content": tg_user != ADMIN_TELEGRAM_ID,
                    "disable_notification": true,
                })).await;
                if let Ok(v) = &copied {
                    sent += v.as_array().map(|a| a.len()).unwrap_or(0);
                }
            }
            let sent = match copied {
                Ok(_) => sent,
                Err(e) => {
                    let e = e.to_string();
                    // Foydalanuvchi botni to'xtatgan (blocked) — qayta
                    // ishga tushirmaguncha yuborib bo'lmaydi.
                    let code = if e.contains("blocked") || e.contains("initiate") {
                        "bot_blocked"
                    } else {
                        "send_failed"
                    };
                    return json_resp(&json!({"error": code, "detail": e}), 409);
                }
            };
            let delivered: Vec<&String> = pairs.iter().map(|(n, _)| n).collect();
            ok_nostore(json!({
                // Eski ilova bitta fayl uchun shu maydonni kutadi.
                "msg_id": if sent > 0 { 1 } else { 0 },
                "sent": sent,
                "files": delivered,
                // Shifrlangan fayllarning ochish kalitlari (AES-128-CTR).
                "keys": keys,
                // Kaliti doimiy saqlanmasligi kerak bo'lgan (pullik bo'lim, obunali) fayllar.
                "gated": gated,
            }))
        }

        // Fayl kanalga joylanganmi (bot chatidan ko'chirildimi) —
        // ilova yuklashdan keyin shuni kutadi.
        (Method::Get, "/api/tg/claim") => {
            let url = req.url()?;
            let name = url.query_pairs().find(|(k, _)| k == "file")
                .map(|(_, v)| v.to_string()).unwrap_or_default();
            if !tg_safe_name(&name) {
                return json_resp(&json!({"error": "bad_file"}), 400);
            }
            let key = url.query_pairs().find(|(k, _)| k == "key")
                .map(|(_, v)| v.to_ascii_lowercase()).unwrap_or_default();
            let res = turso_exec(env, "SELECT file_key FROM tg_files WHERE file_name=?",
                vec![TursoArg::text(&name)]).await?;
            let Some(row) = first_row(&res) else {
                return ok_nostore(json!({"ready": false}));
            };
            // Ochish kaliti — faqat O'Z faylingizga va faqat bir marta
            // (bo'sh bo'lsa). Admin — istalganiga.
            let own = name.starts_with(&format!("avatar_{me}_"))
                || name.starts_with(&format!("chat_{me}_"))
                || name.starts_with(&format!("pki_{me}_"));
            let have = row["file_key"].as_str().unwrap_or("");
            if valid_file_key(&key) && (own || is_admin(&u)) && have.is_empty() {
                turso_exec(env, "UPDATE tg_files SET file_key=? WHERE file_name=? AND file_key=''",
                    vec![TursoArg::text(&key), TursoArg::text(&name)]).await?;
            }
            // Shu nomdagi ESKI yozuv (fayl qayta yuklanmoqda): bot yangi
            // nusxani kanalga ko'chirgach kalit ham almashadi — ungacha
            // "tayyor emas" (aks holda ilova bot chatini erta tozalab,
            // yangi fayl kanalga yetib bormasdi).
            let ready = !valid_file_key(&key) || have.is_empty() || have == key;
            ok_nostore(json!({"ready": ready}))
        }

        _ => json_resp(&json!({"error": "not_found"}), 404),
    }
}

// ── Router ─────────────────────────────────────────────────────

#[event(fetch)]
async fn main(req: Request, env: Env, ctx: Context) -> Result<Response> {
    let url = req.url()?;
    let path = url.path().to_string();
    let method = req.method();

    // ── FAQAT ILOVADAN (foydalanuvchi talabi) ────────────────
    //
    // Tekshiruv keshdan ham OLDIN: aks holda tashqi so'rov
    // keshdagi javobni olib ketardi.
    //
    // `OPTIONS` (CORS oldindan so'rovi) o'tkaziladi — brauzer uni
    // sarlavhalarsiz yuboradi va rad etilsa haqiqiy so'rov ham
    // ketmasdi.
    if method != Method::Options {
        if let Some(deny) = app_gate(&req, &env, &path).await {
            let mut deny = deny;
            set_cors(&mut deny);
            return Ok(deny);
        }
    }

    // ── "O'ZGARISH BORMI?" (ETag) ──────────────────────────────
    //
    // TALAB (foydalanuvchi): "kesh faqat o'zgarish bor-yo'qligini aytsin;
    // bor bo'lsagina worker Turso'ga so'rov yuborsin". Ro'yxatdagi GET
    // so'rovlarida javob versiyasi = o'qiladigan jadvallar belgisi
    // (`MarkHub`) + so'rovchi (token xeshi). Ilova oldingi versiyani
    // `If-None-Match` da yuborsa va u o'zgarmagan bo'lsa — 304, bo'sh
    // javob, Turso'ga BORILMAYDI; ilova diskdagi nusxani ko'rsatadi.
    // DO ishlamasa (zaxira) versiyaga 10 daqiqalik bo'lak qo'shiladi —
    // ya'ni eng kamida 10 daqiqada bir yangilanadi.
    if method == Method::Get {
        if let Some(tables) = etag_tables(&path) {
            let (mark, reliable) = marks_get(&env, tables).await;
            let who = token_hash(&bearer(&req));
            let who: String = who.chars().take(12).collect();
            // FAQAT DO javob bermasa 10 daqiqalik bo'lak qo'shiladi
            // (foydalanuvchi talabi). DO'ga yetib bormagan belgilar keyingi
            // murojaatda qayta yuboriladi (`MARK_PENDING`).
            let bucket = if reliable { String::new() } else { format!("-b{}", now_ms() / 600_000) };
            // `LIST_V` — ro'yxat mantiqi o'zgarganda oshiriladi: eski (xato) keshlangan javoblar va ilovadagi ETag'lar bir zumda yaroqsiz bo'ladi.
            const LIST_V: &str = "v2";
            let etag = format!("W/\"{mark}-{who}{bucket}-{LIST_V}\"");
            let sent = req.headers().get("If-None-Match").ok().flatten().unwrap_or_default();
            if !sent.is_empty() && sent.split(',').any(|t| t.trim() == etag) {
                saved("etag", 1);
                let mut r = Response::empty()?.with_status(304);
                let _ = r.headers_mut().set("ETag", &etag);
                let _ = r.headers_mut().set("Cache-Control", "no-cache");
                set_cors(&mut r);
                return Ok(r);
            }
            // ── JAVOB TANASI KESHI (Cloudflare, `etag_tables` dagi hamma GET yo'li) ──
            // Kalit = yo'l + so'rov satri + jadvallar belgisi (versiya) + so'rovchi: foydalanuvchiga bog'liq bo'lmagan ro'yxatlar (`/api/seasons`,
            // `/api/anime`...) uchun UMUMIY ("pub"), qolganlari uchun faqat shu sessiya (token xeshi) — boshqa odamga ko'rinmaydi. Jadval
            // o'zgarsa belgi butun dunyoda yangilanadi (`MarkHub`) va eski nusxa o'zi e'tiborsiz qoladi; keyingi so'rov (istalgan mintaqadan)
            // Turso'dan BIR marta o'qib keshga yozadi. Shaxsiy javob keshdan faqat YAROQLI sessiya bilan beriladi (chiqqan/bloklangan token olmaydi).
            let shared = path == "/api/seasons" || path == "/api/translators" || path.starts_with("/api/seasons/anime/") || path == "/api/anime" || path.starts_with("/api/anime/janr/");
            let tok = bearer(&req);
            let cacheable = shared || (!tok.is_empty() && session_user(&env, &tok).await?.is_some());
            let (host, query) = req.url().ok()
                .map(|u| (u.host_str().map(String::from).unwrap_or_default(), u.query().map(String::from).unwrap_or_default()))
                .unwrap_or_default();
            let wkey = if shared { "pub".to_string() } else { who.clone() };
            let ckey = format!("https://fulutter-chunk-cache.internal/list/{host}{path}?q={query}&w={wkey}&m={mark}{bucket}&v={LIST_V}");
            if cacheable {
                if let Ok(creq) = Request::new(&ckey, Method::Get) {
                    if let Ok(Some(mut hit)) = Cache::default().get(&creq, false).await {
                        if let Ok(body) = hit.text().await {
                            saved("listcache", 1);
                            let mut r = Response::ok(body)?;
                            let _ = r.headers_mut().set("Content-Type", "application/json");
                            let _ = r.headers_mut().set("ETag", &etag);
                            let _ = r.headers_mut().set("Cache-Control", "no-cache");
                            set_cors(&mut r);
                            return Ok(r);
                        }
                    }
                }
            }
            let mut resp = route(req, env, ctx).await?;
            if resp.status_code() == 200 {
                let _ = resp.headers_mut().set("ETag", &etag);
                if cacheable {
                    // Tana o'qiladi, keshga yoziladi va xuddi shunday qayta yig'iladi.
                    if let Ok(body) = resp.text().await {
                        if let (Ok(creq), Ok(mut centry)) = (Request::new(&ckey, Method::Get), Response::ok(body.clone())) {
                            let _ = centry.headers_mut().set("Cache-Control", "public, max-age=86400");
                            let _ = Cache::default().put(&creq, centry).await;
                        }
                        let mut r = Response::ok(body)?;
                        let _ = r.headers_mut().set("Content-Type", "application/json");
                        let _ = r.headers_mut().set("ETag", &etag);
                        let _ = r.headers_mut().set("Cache-Control", "no-cache");
                        set_cors(&mut r);
                        return Ok(r);
                    }
                }
            }
            return Ok(resp);
        }
    }

    route(req, env, ctx).await
}

/// "O'zgarish bormi?" tizimidagi GET yo'llari va ular o'qiydigan
/// jadvallar. Ro'yxat HANDLER'dagi SQL bilan mos bo'lishi SHART: bu yerda
/// yo'q jadval o'zgarsa, ilova eski javobni ko'rib qoladi. Pul va kirish
/// (balans, obuna, sessiya) ATAYLAB yo'q.
fn etag_tables(path: &str) -> Option<&'static [&'static str]> {
    const SEASONS: &[&str] = &["season_db", "epizod_db", "anime_db", "translator_db"];
    const SEASON_ONE: &[&str] = &["season_db", "epizod_db", "ratings_db", "favorites_db", "anime_db", "translator_db"];
    const FAVS: &[&str] = &["favorites_db", "season_db"];
    const ME_STATS: &[&str] = &["watch_history_db", "favorites_db", "ratings_db", "comments_db"];
    const USER_STATS: &[&str] = &[
        "watch_history_db", "favorites_db", "ratings_db", "comments_db",
        "users_db", "anime_db", "season_db", "epizod_db",
    ];
    const ANIMES: &[&str] = &["anime_db", "season_db"];
    const TRANSLATORS: &[&str] = &["translator_db", "anime_db"];
    const ANIME_JANR: &[&str] = &["anime_db"];
    match path {
        "/api/anime" => return Some(ANIMES),
        "/api/translators" => return Some(TRANSLATORS),
        "/api/seasons" => return Some(SEASONS),
        "/api/favorites" => return Some(FAVS),
        "/api/me/stats" => return Some(ME_STATS),
        _ => {}
    }
    if let Some(rest) = path.strip_prefix("/api/seasons/anime/") {
        if rest.parse::<i64>().is_ok() {
            return Some(SEASONS);
        }
    }
    if path.strip_prefix("/api/anime/janr/").is_some_and(|j| !j.is_empty() && !j.contains('/')) {
        return Some(ANIME_JANR);
    }
    if let Some(rest) = path.strip_prefix("/api/season/") {
        let p: Vec<&str> = rest.split('/').collect();
        if p.len() == 2 && p.iter().all(|x| x.parse::<i64>().is_ok()) {
            return Some(SEASON_ONE);
        }
    }
    if let Some(rest) = path.strip_prefix("/api/user/") {
        let p: Vec<&str> = rest.split('/').collect();
        if p.len() == 3 && p[1] == "stats" && p[0].parse::<i64>().is_ok() {
            return Some(USER_STATS);
        }
    }
    None
}

async fn route(mut req: Request, env: Env, ctx: Context) -> Result<Response> {
    let url = req.url()?;
    let path = url.path();
    let method = req.method();
    // Range headerini erta olib qo'yamiz (req move bo'lishidan oldin)
    let range_header = req.headers().get("Range").ok().flatten();
    // Joriy so'rov domeni — Turso'da saqlangan bare fayl nomlaridan
    // to'liq URL qurish uchun (domen o'zgarsa ham ishlayveradi).
    let origin = format!("{}://{}", url.scheme(), url.host_str().unwrap_or(""));

    if method == Method::Options {
        let mut r = Response::empty()?;
        set_cors(&mut r);
        return Ok(r);
    }
    if method == Method::Post && path == "/api/tma/auth" {
        return tma::auth(req, &env).await;
    }
    // Ommaviy Android APK (`appapk.rs`): yuklab olish va ma'lumot ochiq; ro'yxatdan o'tkazish — Actions (ENCODE_TOKEN).
    if method == Method::Get && path == "/api/app/apk" {
        return appapk::download(&env).await;
    }
    if method == Method::Get && path == "/api/app/apk/info" {
        return appapk::info(&env).await;
    }
    if method == Method::Post && path == "/api/app/apk/register" {
        if !encode_token_ok(&req, &env) {
            return json_resp(&json!({"error": "forbidden"}), 403);
        }
        let body: Value = req.json().await.unwrap_or(json!({}));
        return appapk::register(&env, &body).await;
    }
    if method == Method::Post && path == "/api/vd/prefetch" {
        if !encode_token_ok(&req, &env) {
            return json_resp(&json!({"error": "forbidden"}), 403);
        }
        return prefetch::route(req, &env, &ctx).await;
    }
    if path.starts_with("/api/r2/") {
        let p = path.to_string();
        return r2::route(req, &env, &p).await;
    }
    // Video ombori (18 MiB shifrlangan bo'laklar): Actions yo'llari ENCODE_TOKEN bilan (`vd::route`).
    if vd::is_actions_path(path) {
        let p = path.to_string();
        return vd::route(req, &env, &p).await;
    }

    // Video ombori rasmlari: kalit va hajm (faqat ilova imzosi, sessiyasiz; POST — GET blokidan TASHQARIDA).
    if method == Method::Post && path == "/api/vd/imginfo" {
        let body: Value = req.json().await.unwrap_or(json!({}));
        return vd::img_info(&env, &body).await;
    }

    // B2 proxy — Range header bilan uzatiladi (video seek)
    if method == Method::Get {
        if let Some(fname) = path.strip_prefix("/api/image/") {
            // Javob HECH O'ZGARTIRILMASDAN uzatiladi — trafikni
            // endi ilovaning o'zi sanaydi (`note_traffic` izohi).
            return b2_proxy(&env, &ctx, fname, range_header).await;
        }
        // Yozishmadagi rasm/video — oraliq qisqartirilmaydi
        // (`b2_media` izohiga qarang).
        if let Some(fname) = path.strip_prefix("/api/media/") {
            return b2_media(&env, fname, range_header).await;
        }
        // Pleyer SHU manzildan oqim oladi (b2_play izohiga qarang).
        // Farqi: javob hech qachon sun'iy kesilmaydi va bo'laklab
        // keshlash mantiqi umuman ishlatilmaydi — ya'ni pleyer
        // faqat o'zi so'ragan baytni oladi.
        // Video ombori rasmlari (poster, profil rasmi): faqat ilova imzosi, sessiyasiz (`vd::img`, `vd::img_info`).
        if let Some(n) = path.strip_prefix("/api/vd/img/") {
            return vd::img(&env, n).await;
        }
        if let Some(fname) = path.strip_prefix("/api/play/") {
            if fname.starts_with("vd~") {
                return vcache::b2_play(&env, &ctx, fname, range_header).await;
            }
            return b2_play(&env, &ctx, fname, range_header).await;
        }
        // Oynani keshga isitish — ilova video ochilganda BIR MARTA
        // chaqiradi va so'rov tugaguncha ulanib turadi (b2_warm
        // izohiga qarang).
        if let Some(fname) = path.strip_prefix("/api/warm/") {
            let widx = url
                .query_pairs()
                .find(|(k, _)| k == "w")
                .and_then(|(_, v)| v.parse::<u64>().ok())
                .unwrap_or(0);
            let force = url
                .query_pairs()
                .any(|(k, v)| k == "force" && (v == "1" || v == "true"));
            if let Some(v) = fname.strip_prefix("vd~") {
                return vd::warm(&env, v, widx, force).await;
            }
            return b2_warm(&env, fname, widx, force).await;
        }
    }

    ensure_db(&env).await;

    // ── TELEGRAM ORQALI KIRISH ────────────────────────────────
    if path.starts_with("/api/history") {
        return history_route(req, &env, path, method.clone()).await;
    }

    // Kodlash boti (ikkinchi bot) — o'z siri bilan (`encbot_webhook`).
    if path == ENCBOT_PATH && method == Method::Post {
        return encbot_webhook(&env, req).await;
    }
    // Tekshiruv: bot tokeni ishlaydimi va webhook qo'yilganmi (sirsiz).
    if path == ENCBOT_PATH && method == Method::Get {
        ENCBOT_READY.store(false, core::sync::atomic::Ordering::Relaxed);
        let _ = config_put(&env, "encbot_webhook_for", "").await;
        ensure_encbot_webhook(&env, &origin).await;
        let me = encbot_api(&env, "getMe", json!({})).await;
        let hook = encbot_api(&env, "getWebhookInfo", json!({})).await.unwrap_or(json!({}));
        return ok_nostore(json!({
            "token_set": !encbot_token(&env).is_empty(),
            "bot": me.as_ref().ok().and_then(|m| m["username"].as_str().map(String::from)),
            "bot_error": me.err().map(|e| e.to_string()),
            "webhook_url": hook["url"],
            "webhook_expected": format!("{origin}{ENCBOT_PATH}"),
            "last_error": hook["last_error_message"],
            "pending": hook["pending_update_count"],
            "gh_token_set": !tg_secret(&env, "GH_ACTIONS_TOKEN").is_empty(),
        }));
    }
    if path.starts_with("/api/auth/") || path.starts_with("/api/telegram/") {
        // Kodlash botining webhook'i ham birinchi kirish so'rovida o'rnatiladi.
        if !encbot_token(&env).is_empty() {
            ensure_encbot_webhook(&env, &origin).await;
        }
        return auth_route(req, &env, &origin, path, method.clone()).await;
    }

    if path.starts_with("/api/vd/") {
        return vd_user_route(req, &env, path, method.clone(), &ctx).await;
    }

    if path.starts_with("/api/tg/") {
        return tg_route(req, &env, path, method.clone()).await;
    }

    if path.starts_with("/api/encode/") {
        return encode_route(req, &env, path, method.clone()).await;
    }

    if path.starts_with("/api/frames/") {
        return frames::route(req, &env, path, method.clone()).await;
    }

    if path.starts_with("/api/pdel/") {
        return partdel::route(req, &env, path, method.clone()).await;
    }

    // "⬇️ TG Download" workflow'i bilan aloqa (havola navbati, natija hisoboti).
    if path.starts_with("/api/tgdl/") {
        return tgdl::route(req, &env, path, method.clone()).await;
    }

    // Agent boshqaruv nuqtasi (panel bot amallari, `X-Encode-Token` bilan): `bridge.rs`.
    if path == "/api/bridge" {
        return bridge::route(req, &env).await;
    }

    if path.starts_with("/api/post/") {
        return postbot::route(req, &env, path, method.clone()).await;
    }

    if path.starts_with("/api/tr/") {
        return trbot::route(req, &env, path, method.clone()).await;
    }

    if path.starts_with("/api/cmp/") {
        return cmpbot::route(req, &env, path, method.clone()).await;
    }

    if path.starts_with("/api/drive/") {
        return drivebot::route(req, &env, path, method.clone()).await;
    }

    if path.starts_with("/api/dub/") {
        return dubbot::route(req, &env, path, method.clone()).await;
    }

    if path.starts_with("/api/anibla/") {
        return anibla::route(req, &env, path, method.clone()).await;
    }

    if path.starts_with("/api/session/") {
        return sessionbot::route(req, &env, path, method.clone()).await;
    }

    if path.starts_with("/api/packs/") {
        return packs::route(req, &env, &path, method.clone()).await;
    }

    // "Ilova haqida video" uchun namunaviy poster va qism (faqat Actions, `ENCODE_TOKEN`): `videoassets.rs`.
    if path == "/api/video/assets" {
        return videoassets::route(req, &env, &path, method.clone()).await;
    }

    // Emoji shrifti (kanalda): `emojifont.rs`.
    if path == "/api/emojifont" || path.starts_with("/api/emojifont/") {
        return emojifont::route(req, &env, &path, method.clone()).await;
    }

    // ── MAJBURIY OBUNA KANALLARI (`channels.rs`) ──────────────
    if path == "/api/channels" || path == "/api/admin/channels" {
        return channels::route(req, &env, path, method.clone()).await;
    }

    // ── SHAFFOF STATISTIKA ────────────────────────────────────
    if path == "/api/stats" && method == Method::Get {
        return stats_route(&env).await;
    }
    // Treyding chizig'idek grafik uchun vaqt qatori (`stats_series`).
    if path == "/api/stats/series" && method == Method::Get {
        return stats_series(&req, &env).await;
    }

    // ── YAGONA YOZUV YO'LI ────────────────────────────────────
    //
    // Tomosha tarixi, baho, sevimlilar va trafik — hammasi BITTA
    // paketda keladi (`sync_route` izohiga qarang).
    if path == "/api/sync" && method == Method::Post {
        return sync_route(req, &env).await;
    }

    // ── BALANS, OBUNA VA TO'LOVLAR ────────────────────────────
    if path == "/api/billing" && method == Method::Get {
        return billing_state(req, &env).await;
    }
    if path == "/api/billing/create" && method == Method::Post {
        return billing_create(req, &env).await;
    }
    if path == "/api/billing/check" && method == Method::Post {
        return billing_check(req, &env).await;
    }
    if path == "/api/billing/subscribe" && method == Method::Post {
        return billing_subscribe(req, &env).await;
    }
    if path == "/api/billing/ad-reward" && method == Method::Post {
        return billing_ad_reward(req, &env).await;
    }
    // Webhook — tezcheck.uz chaqiradi, foydalanuvchi emas. Shu
    // sabab bu yerda sessiya tekshirilmaydi: haqiqiyligini IMZO
    // tasdiqlaydi (`billing_webhook` izohiga qarang).
    if path == "/api/billing/webhook" && method == Method::Post {
        return billing_webhook(req, &env).await;
    }
    // ── MANZIL TEKSHIRUVI UCHUN 200 ─────────────────────────────
    //
    // TOPILGAN MUAMMO: tezcheck kabinetida bu manzilni qo'shib
    // bo'lmasdi. GET/HEAD ga 404 qaytardik, ya'ni tashqaridan
    // manzil "yo'q" bo'lib ko'rinardi. Endi oddiy 200: bu yo'l
    // hech narsa o'qimaydi va yozmaydi.
    if path == "/api/billing/webhook" && (method == Method::Get || method == Method::Head) {
        return ok_nostore(json!({"ok": true}));
    }
    // ── ILDIZ MANZIL HAM WEBHOOK ─────────────────────────────────
    //
    // TALAB (foydalanuvchi): tezcheck kabinetida faqat
    // `https://arumediatv.uzcom.workers.dev` manzili qo'shildi.
    // Ildizda boshqa hech narsa yo'q (ilgari 404 edi), shu sabab
    // bu yerga kelgan POST aynan o'sha `billing_webhook` ga
    // uzatiladi — imzo va tezcheck API orqali qayta tekshirish
    // xuddi o'sha.
    if path == "/" {
        if method == Method::Post {
            return billing_webhook(req, &env).await;
        }
        if method == Method::Get || method == Method::Head {
            return ok_nostore(json!({"ok": true}));
        }
    }

    // ── ADMIN BILAN YOZISHMA ──────────────────────────────────
    if path == "/api/chat" {
        if method == Method::Get {
            return chat_mine(&req, &env, &origin).await;
        }
        if method == Method::Post {
            return chat_send(req, &env, &origin).await;
        }
    }
    if path == "/api/chat/unread" && method == Method::Get {
        return chat_unread(&req, &env).await;
    }
    // Uzoq kutish — xabar kelishi bilan javob qaytadi
    // (`chat_wait` izohiga qarang).
    if path == "/api/chat/wait" && method == Method::Get {
        return chat_wait(&req, &env).await;
    }
    if path == "/api/chat/threads" && method == Method::Get {
        return chat_threads(&req, &env, &origin).await;
    }
    if path == "/api/chat/messages/delete" && method == Method::Post {
        return chat_del_many(req, &env, &ctx).await;
    }
    if let Some(idv) = path.strip_prefix("/api/chat/thread/") {
        if let Ok(uid) = idv.parse::<i64>() {
            if method == Method::Get {
                return chat_one(&req, &env, &origin, uid, since_of(&req)).await;
            }
            if method == Method::Delete {
                return chat_del_thread(&req, &env, uid).await;
            }
        }
    }
    if method == Method::Delete {
        if let Some(mid) = path.strip_prefix("/api/chat/message/") {
            return chat_del_message(&req, &env, &ctx, mid).await;
        }
    }

    // ── ADMIN: FOYDALANUVCHILARNI BOSHQARISH ──────────────────
    if path == "/api/admin/users" && method == Method::Get {
        return admin_users(&req, &env, &origin).await;
    }
    // Ma'lumotlar bazasini FAQAT O'QISH (jurnallar, ustunlar, yozuvlar) — faqat admin (`dbview.rs`).
    if path.starts_with("/api/admin/db/") && method == Method::Get {
        return dbview::route(&req, &env, &path).await;
    }
    if method == Method::Post {
        if let Some(idv) = path.strip_prefix("/api/admin/user/") {
            if let Ok(uid) = idv.parse::<i64>() {
                return admin_user_action(req, &env, uid).await;
            }
        }
    }

    // ── MAXFIYLIK SOZLAMASI ───────────────────────────────────
    if path == "/api/me/privacy" && method == Method::Post {
        return me_privacy(req, &env).await;
    }

    // ── SHIKOYATLAR ───────────────────────────────────────────
    if path == "/api/reports" && method == Method::Post {
        return report_add(req, &env).await;
    }
    if path == "/api/admin/reports" && method == Method::Get {
        return admin_reports(&req, &env, &origin).await;
    }
    if path == "/api/admin/badges" && method == Method::Get {
        return admin_badges(&req, &env).await;
    }
    if path == "/api/admin/app"
        && (method == Method::Get || method == Method::Post)
    {
        return admin_app_config(req, &env).await;
    }
    if method == Method::Delete {
        if let Some(rid) = path.strip_prefix("/api/admin/report/") {
            return admin_report_delete(&req, &env, rid).await;
        }
    }

    // ── OMMAVIY PROFIL VA UNING STATISTIKA OYNALARI ───────────
    if method == Method::Get {
        if let Some(rest) = path.strip_prefix("/api/user/") {
            let parts: Vec<&str> = rest.split('/').collect();
            // /api/user/:id
            if parts.len() == 1 {
                if let Ok(uid) = parts[0].parse::<i64>() {
                    return public_profile(&req, &env, &origin, uid).await;
                }
            }
            // /api/user/:id/stats/:kind
            if parts.len() == 3 && parts[1] == "stats" {
                if let Ok(uid) = parts[0].parse::<i64>() {
                    return user_stats_list(&req, &env, &origin, uid, parts[2]).await;
                }
            }
        }
    }

    // ── IZOHLAR ───────────────────────────────────────────────
    //
    // O'qish OCHIQ (kirmagan odam ham ko'radi), yozish esa faqat
    // kirgan odamga.
    if path == "/api/comments" && method == Method::Post {
        return comments_add(req, &env, &origin).await;
    }
    if path == "/api/comments/like" && method == Method::Post {
        return comments_like(req, &env).await;
    }
    if path == "/api/live/wait" && method == Method::Get {
        return live_wait(&req, &env).await;
    }
    if path == "/api/comments/wait" && method == Method::Get {
        return comments_wait(&req, &env).await;
    }
    if let Some(rest) = path.strip_prefix("/api/comments/") {
        let parts: Vec<&str> = rest.split('/').collect();
        // /api/comments/:anime/:season[/:parent]
        if (parts.len() == 2 || parts.len() == 3) && method == Method::Get {
            if let (Ok(a), Ok(sd)) =
                (parts[0].parse::<i64>(), parts[1].parse::<i64>())
            {
                let parent = if parts.len() == 3 { parts[2] } else { "" };
                return comments_list(&req, &env, &origin, a, sd, parent).await;
            }
        }
        // /api/comments/:id — o'z izohini o'chirish
        if parts.len() == 1 && method == Method::Delete {
            return comments_delete(&req, &env, &ctx, parts[0]).await;
        }
    }

    if path == "/api/translators" || path.starts_with("/api/translators/") {
        return translators_route(req, &env, &origin, path, method.clone()).await;
    }

    // ── SHAXSIY STATISTIKA VA SEVIMLILAR RO'YXATI ─────────────
    if path == "/api/me/stats" && method == Method::Get {
        return me_stats_route(req, &env).await;
    }
    if path == "/api/favorites" && method == Method::Get {
        return favorites_route(req, &env, &origin).await;
    }

    // ── BITTA BO'LIM: MA'LUMOT OYNASI UCHUN ───────────────────
    //
    // Pleyer ochilganda BITTA so'rov: bo'lim ma'lumoti, ko'rishlar,
    // tomosha vaqti, sevimlilar soni, reyting va shu odamning O'Z
    // bahosi/sevimlisi — hammasi bir yo'la.
    if method == Method::Get {
        if let Some(rest) = path.strip_prefix("/api/season/") {
            let parts: Vec<&str> = rest.split('/').collect();
            if parts.len() == 2 {
                if let (Ok(aid), Ok(sid)) = (parts[0].parse::<i64>(), parts[1].parse::<i64>()) {
                    return season_detail(&env, &origin, &req, aid, sid).await;
                }
            }
        }
    }
    // Avatar: Telegram'dan olinadi, WORKER orqali uzatiladi va
    // chekkada 1 kun keshlanadi. Telegram fayl manzilida bot
    // tokeni bo'lgani uchun u manzil ilovaga chiqarilmaydi.
    if method == Method::Get {
        // ARUMEDIATV: fayl worker orqali o'tmaydi (foydalanuvchi talabi) —
        // Telegram profil rasmi endi uzatilmaydi; ilova rasm o'rnida
        // ismning bosh harfini ko'rsatadi.
        if path.starts_with("/api/avatar/") {
            return json_resp(&json!({"error": "not_found"}), 404);
        }
    }

    match (method.clone(), path) {

        // ── anime_db ──────────────────────────────────────────
        (Method::Get, "/api/anime") => {
            let res = turso_exec(&env, "SELECT * FROM anime_db a ORDER BY MAX(COALESCE(a.created_at,0), COALESCE((SELECT MAX(MAX(COALESCE(s.last_ep_at,0), COALESCE(s.created_at,0))) FROM season_db s WHERE s.anime_id=a.id),0)) DESC, a.id DESC LIMIT 100", vec![]).await?;
            let cols = res["cols"].as_array().cloned().unwrap_or_default();
            let rows = res["rows"].as_array().cloned().unwrap_or_default();
            let items = rows.iter().map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))).collect::<Vec<_>>();
            ok(json!(resolve_list(&origin, items, ANIME_URL_KEYS)))
        }

        (Method::Post, "/api/anime") => {
            let mut req = req;
            let b: Value = req.json().await?;
            let new_id = next_anime_id(&env).await?;
            let res = turso_exec(&env,
                "INSERT INTO anime_db (id,photo_url,name,davlat,studiya,janri,tavsif,created_at,translator_id)
                 VALUES (?,?,?,?,?,?,?,?,?) RETURNING *",
                vec![
                    TursoArg::int(new_id),
                    TursoArg::text(b["photo_url"].as_str().unwrap_or("")),
                    TursoArg::text(b["name"].as_str().unwrap_or("")),
                    TursoArg::text(b["davlat"].as_str().unwrap_or("")),
                    TursoArg::text(b["studiya"].as_str().unwrap_or("")),
                    TursoArg::text(b["janri"].as_str().unwrap_or("")),
                    TursoArg::text(b["tavsif"].as_str().unwrap_or("")),
                    TursoArg::int(now_ms()),
                    TursoArg::int(b["translator_id"].as_i64().unwrap_or(0)),
                ],
            ).await?;
            let cols = res["cols"].as_array().cloned().unwrap_or_default();
            let rows = res["rows"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() { return err500("Qo'shib bo'lmadi"); }
            created(resolve_fields(&origin, row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![])), ANIME_URL_KEYS))
        }

        (Method::Post, "/api/upload-token") => {
            // ARUMEDIATV: kanal sozlangan bo'lsa fayllar (rasmlar va h.k.)
            // B2 o'rniga Telegram kanaliga joylanadi. Javob B2 niki
            // bilan BIR XIL shaklda — ilovadagi yuklovchilar o'zgarmaydi.
            // ARUMEDIATV: kanal sozlangan bo'lsa fayllar FAQAT ilova orqali
            // Telegram'ga yuklanadi (foydalanuvchi talabi: "worker
            // orqali umuman fayl o'tmasin").
            if tg_channel_id(&env) != 0 {
                return json_resp(&json!({"error": "use_telegram"}), 409);
            }
            match b2_get_upload_url(&env).await {
                Ok(d) => ok(d),
                Err(e) => err500(&format!("B2 xatosi: {e}")),
            }
        }

        // ── season_db ──────────────────────────────────────────
        (Method::Get, "/api/seasons") => {
            let res = turso_exec(&env, "SELECT * FROM season_db ORDER BY MAX(COALESCE(last_ep_at,0), COALESCE(created_at,0)) DESC, anime_id DESC, season_id ASC LIMIT 200", vec![]).await?;
            let cols = res["cols"].as_array().cloned().unwrap_or_default();
            let rows = res["rows"].as_array().cloned().unwrap_or_default();
            let mut items = rows.iter().map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))).collect::<Vec<_>>();
            mark_free(&mut items, &paid_seasons(&env).await);
            if let Some(counts) = visible_episode_counts(&env).await {
                mark_visible_counts(&mut items, &counts);
            }
            attach_translators(&env, &mut items).await;
            ok(json!(resolve_list(&origin, items, SEASON_URL_KEYS)))
        }

        // ── BO'LIM QO'SHISH ───────────────────────────────────
        //
        // TOPILGAN XATO (foydalanuvchi ko'rgan "500 INTERNAL SERVER
        // ERROR"): `season_id` birlamchi kalitning bir qismi va u
        // QO'LDA kiritilardi. Band raqam kiritilsa SQLite
        // "UNIQUE constraint failed" beradi va so'rov 500 bo'lib
        // yiqilardi — foydalanuvchiga esa sababi ko'rinmasdi.
        //
        // Endi `season_id` ni SERVER beradi (shu anime uchun
        // MAX+1), foydalanuvchi esa faqat "N-bo'lim" raqamini
        // kiritadi. Band bo'lim raqami ham tushunarli xabar bilan
        // qaytariladi.
        (Method::Post, "/api/seasons") => {
            let mut req = req;
            let b: Value = req.json().await?;
            let (bid, _, pu, nomi, studio, tarjimon, yili, janri, turi, holati, tavsif, animeidval) = season_fields(&b);
            let anime_id: i64 = animeidval.trim().parse().unwrap_or(0);
            if anime_id <= 0 { return json_resp(&json!({"error": "anime tanlanmagan"}), 400); }
            if bid <= 0 { return json_resp(&json!({"error": "Bo'lim raqamini kiriting"}), 400); }

            let pre = turso_many(&env, &[
                ("SELECT COALESCE(MAX(season_id),0)+1 FROM season_db WHERE anime_id=?",
                 vec![TursoArg::int(anime_id)]),
                ("SELECT COUNT(*) FROM season_db WHERE anime_id=? AND bolim_id=?",
                 vec![TursoArg::int(anime_id), TursoArg::int(bid)]),
            ]).await?;
            if scalar(&pre[1]) > 0 {
                return json_resp(&json!({"error": format!("{bid}-bo'lim allaqachon mavjud")}), 409);
            }
            let sid = scalar(&pre[0]).max(1);
            let janrs = janr_list(&b, &janri);
            let janri_text = janrs.join(", ");

            let res = turso_exec(&env,
                "INSERT INTO season_db (anime_id,season_id,bolim_id,photo_url,nomi,studio,tarjimon,yili,janri,turi,holati,tavsif,yosh,created_at,davlat,rejissyor)
                 VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) RETURNING *",
                vec![
                    TursoArg::int(anime_id), TursoArg::int(sid), TursoArg::int(bid),
                    TursoArg::text(&pu), TursoArg::text(&nomi), TursoArg::text(&studio),
                    TursoArg::text(&tarjimon), TursoArg::text(&yili), TursoArg::text(&janri_text),
                    TursoArg::text(&turi), TursoArg::text(&holati), TursoArg::text(&tavsif),
                    // Yosh chegarasi BO'LIMning o'ziga yoziladi
                    // (foydalanuvchi talabi: "yosh chegarasi bitta
                    // bo'lim uchun amal qiladi").
                    TursoArg::int(yosh_of(&b["yosh"])),
                    TursoArg::int(now_ms()),
                    // Davlat va rejissyor — bo'limga (admin "Bo'lim qo'shish" oynasida yozadi).
                    TursoArg::text(b["davlat"].as_str().unwrap_or("").trim()),
                    TursoArg::text(b["rejissyor"].as_str().unwrap_or("").trim()),
                ],
            ).await?;
            let cols = res["cols"].as_array().cloned().unwrap_or_default();
            let rows = res["rows"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() { return err500("Bo'lim qo'shib bo'lmadi"); }
            save_janrs(&env, anime_id, sid, &janrs).await;
            created(resolve_fields(&origin, row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![])), SEASON_URL_KEYS))
        }

        // ── epizod_db ──────────────────────────────────────────
        (Method::Post, "/api/epizods") => {
            let mut req = req;
            let b: Value = req.json().await?;
            let anime_id = b["anime_id"].as_str().map(|s| s.to_string())
                .or_else(|| b["anime_id"].as_i64().map(|n| n.to_string())).unwrap_or_default();
            let season_id = b["season_id"].as_str().map(|s| s.to_string())
                .or_else(|| b["season_id"].as_i64().map(|n| n.to_string())).unwrap_or_default();
            let ef = epizod_fields(&b);
            let new_id = next_epizod_id(&env).await?;
            let mut args = vec![
                TursoArg::text(&anime_id), TursoArg::text(&season_id), TursoArg::int(new_id),
                TursoArg::int(ef.number), TursoArg::text(&ef.name),
            ];
            for (url, size, key) in &ef.media {
                args.push(TursoArg::text(url));
                args.push(TursoArg::int(*size));
                args.push(TursoArg::text(key));
            }
            for v in &ef.intros { args.push(TursoArg::text(v)); }
            args.push(TursoArg::int(now_ms()));
            // Sifat bilan qo'shilsa — shu payt "joylangan sana" ham belgilanadi.
            args.push(TursoArg::int(if ef.media.iter().any(|(u, _, _)| !u.trim().is_empty()) { now_ms() } else { 0 }));
            let res = turso_exec(&env,
                "INSERT INTO epizod_db (anime_id,season_id,epizod_id,epizod_number,epizod_name,
                    url_360p,size_360p,key_360p,url_480p,size_480p,key_480p,
                    url_720p,size_720p,key_720p,url_1080p,size_1080p,key_1080p,
                    intro_1,intro_2,intro_3,intro_4,intro_5,intro_6,intro_7,intro_8,intro_9,intro_10,created_at,ready_at)
                 VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) RETURNING *",
                args,
            ).await?;
            free_seasons_forget().await;
            let cols = res["cols"].as_array().cloned().unwrap_or_default();
            let rows = res["rows"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() { return err500("Epizod qo'shib bo'lmadi"); }
            // Qism darhol fayl bilan qo'shilgan bo'lsa — kanalga e'lon (`announce.rs`).
            {
                let row = row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![]));
                if episode_ready(&row) {
                    if let (Some(a), Some(s), Some(e)) = (
                        row["anime_id"].as_i64().or_else(|| row["anime_id"].as_str().and_then(|v| v.parse().ok())),
                        row["season_id"].as_i64().or_else(|| row["season_id"].as_str().and_then(|v| v.parse().ok())),
                        row["epizod_id"].as_i64(),
                    ) {
                        announce::episode_ready(&env, a, s, e).await;
                    }
                }
            }
            // Bo'limdagi qismlar soni — Ma'lumot oynasidagi
            // "N-bo'lim M-qism" shundan olinadi.
            let _ = turso_exec(&env,
                "UPDATE season_db SET epizod_count=(SELECT COUNT(*) FROM epizod_db WHERE anime_id=? AND season_id=?),
                 last_ep_at=CASE WHEN ? THEN ? ELSE last_ep_at END
                 WHERE anime_id=? AND season_id=?",
                vec![
                    TursoArg::text(&anime_id), TursoArg::text(&season_id),
                    TursoArg::int(ef.media.iter().any(|(u, _, _)| !u.trim().is_empty()) as i64), TursoArg::int(now_ms()),
                    TursoArg::text(&anime_id), TursoArg::text(&season_id),
                ]).await;
            created(hide_keys(resolve_fields(&origin, row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![])), EPIZOD_URL_KEYS)))
        }

        _ => {
            if method == Method::Get {
                if let Some(janr) = path.strip_prefix("/api/anime/janr/") {
                    let res = turso_exec(&env, "SELECT * FROM anime_db WHERE janri = ? ORDER BY id DESC",
                        vec![TursoArg::text(janr)]).await?;
                    let cols = res["cols"].as_array().cloned().unwrap_or_default();
                    let rows = res["rows"].as_array().cloned().unwrap_or_default();
                    let items = rows.iter().map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))).collect::<Vec<_>>();
                    return ok(json!(resolve_list(&origin, items, ANIME_URL_KEYS)));
                }
            }

            if method == Method::Get {
                if let Some(aid) = path.strip_prefix("/api/seasons/anime/") {
                    let res = turso_exec(&env, "SELECT * FROM season_db WHERE anime_id = ? ORDER BY season_id ASC",
                        vec![TursoArg::text(aid)]).await?;
                    let cols = res["cols"].as_array().cloned().unwrap_or_default();
                    let rows = res["rows"].as_array().cloned().unwrap_or_default();
                    let mut items = rows.iter().map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))).collect::<Vec<_>>();
                    mark_free(&mut items, &paid_seasons(&env).await);
                    if let Some(counts) = visible_episode_counts(&env).await {
                        mark_visible_counts(&mut items, &counts);
                    }
                    attach_translators(&env, &mut items).await;
                    return ok(json!(resolve_list(&origin, items, SEASON_URL_KEYS)));
                }
            }

            // ── /api/epizods/... ──────────────────────────────
            if let Some(rest) = path.strip_prefix("/api/epizods/") {
                let parts: Vec<&str> = rest.split('/').collect();

                // Admin tugmasi: qismni kanalga qo'lda joylash.
                if parts.len() == 4 && parts[3] == "announce" && method == Method::Post {
                    let admin = session_user(&env, &bearer(&req)).await?.map(|u| is_admin(&u)).unwrap_or(false);
                    if !admin { return json_resp(&json!({"error": "Ruxsat yo'q"}), 403); }
                    let ids: Vec<i64> = parts[..3].iter().filter_map(|p| p.parse().ok()).collect();
                    if ids.len() != 3 { return json_resp(&json!({"error": "Noto'g'ri manzil"}), 400); }
                    return match announce::repost(&env, ids[0], ids[1], ids[2]).await {
                        Ok(()) => ok(json!({"success": true})),
                        Err(why) => json_resp(&json!({"error": why}), 502),
                    };
                }

                // Qism kadrlari (Telegram slaydshou posti uchun olingan 2..10 ta kadr): ochilgan holda, `[u32 uzunlik][JPEG]...` oqimi.
                if parts.len() == 4 && parts[3] == "frames" && method == Method::Get {
                    let ids: Vec<i64> = parts[..3].iter().filter_map(|p| p.parse().ok()).collect();
                    if ids.len() != 3 { return json_resp(&json!({"error": "Noto'g'ri manzil"}), 400); }
                    return announce::frames_stream(&env, ids[0], ids[1], ids[2]).await;
                }

                if parts.len() == 2 && method == Method::Get {
                    let res = turso_exec(&env,
                        "SELECT * FROM epizod_db WHERE anime_id = ? AND season_id = ? ORDER BY epizod_number ASC",
                        vec![TursoArg::text(parts[0]), TursoArg::text(parts[1])]).await?;
                    let cols = res["cols"].as_array().cloned().unwrap_or_default();
                    let rows = res["rows"].as_array().cloned().unwrap_or_default();
                    // Admin (tahrirlash ekranlari) — hamma qism, o'z holicha.
                    let want_all = url.query_pairs().any(|(k, v)| k == "all" && v == "1");
                    let admin = want_all
                        && session_user(&env, &bearer(&req)).await?.map(|u| is_admin(&u)).unwrap_or(false);
                    let mut items = Vec::new();
                    for r in &rows {
                        let obj = row_to_obj(&cols, r.as_array().unwrap_or(&vec![]));
                        if admin {
                            items.push(hide_keys(obj));
                            continue;
                        }
                        let obj = hide_keys(with_encrypted_origin(obj));
                        // Birinchi tayyor bo'lmagan qismda to'xtaladi.
                        if !episode_ready(&obj) {
                            break;
                        }
                        items.push(obj);
                    }
                    // Qism darajasidagi `free`: bepul bo'limda hammasi bepul; pullik
                    // bo'limda — faqat 1-qism (qismlar birdan ko'p bo'lsa).
                    let season_paid = match (parts[0].parse::<i64>(), parts[1].parse::<i64>()) {
                        (Ok(a), Ok(s)) => paid_seasons(&env).await.contains(&(a, s)),
                        _ => false,
                    };
                    let count = items.len();
                    if !admin {
                        for (i, o) in items.iter_mut().enumerate() {
                            o["free"] = json!(episode_is_free(season_paid, i, count));
                        }
                    }
                    let mut items = resolve_list(&origin, items, EPIZOD_URL_KEYS);
                    // Ovozlar (boshqa tarjimadagi bir xil qismlar) — faqat oddiy ko'rishda;
                    // admin tahrirlash oynasi xom qatorlarni oladi.
                    if !admin {
                        if let (Ok(a), Ok(s)) = (parts[0].parse::<i64>(), parts[1].parse::<i64>()) {
                            attach_voices(&env, &origin, a, s, &mut items).await;
                        }
                    }
                    return ok(json!(items));
                }

                if parts.len() == 3 {
                    if let (Ok(aid), Ok(sid), Ok(eid)) = (
                        parts[0].parse::<i64>(), parts[1].parse::<i64>(), parts[2].parse::<i64>()
                    ) {
                        if method == Method::Put {
                            let mut req = req;
                            let b: Value = req.json().await?;
                            let ef = epizod_fields(&b);
                            let mut args = vec![
                                TursoArg::int(ef.number), TursoArg::text(&ef.name),
                            ];
                            // Kalit: yangi fayl bilan kelgan bo'lsa — o'sha;
                            // aks holda fayl o'zgarmagan bo'lsa bazadagisi
                            // qoladi (tahrirlash oynasi kalitni bilmaydi,
                            // u ro'yxatda berilmaydi), fayl almashgan
                            // bo'lsa — bo'sh. SQLite'da o'ng tomondagi
                            // ustun ESKI qiymatni beradi.
                            let mut sets = String::new();
                            for (q, (url, size, key)) in QUALITIES.iter().zip(&ef.media) {
                                // Ro'yxatda asl video sifat o'rnida berilgan
                                // bo'lsa (`with_origin`), tahrirlash oynasi
                                // uni qaytarib yuboradi — u sifat EMAS, shu
                                // sabab o'rin o'zgarmay qoladi.
                                let keep = "?<>'' AND ?=COALESCE(origin_video,'')";
                                sets.push_str(&format!(
                                    "url_{q}=CASE WHEN {keep} THEN url_{q} ELSE ? END,\
                                     size_{q}=CASE WHEN {keep} THEN size_{q} ELSE ? END,\
                                     key_{q}=CASE WHEN {keep} THEN key_{q} WHEN ?<>'' THEN ? WHEN url_{q}=? THEN key_{q} ELSE '' END,"
                                ));
                                args.push(TursoArg::text(url));
                                args.push(TursoArg::text(url));
                                args.push(TursoArg::text(url));
                                args.push(TursoArg::text(url));
                                args.push(TursoArg::text(url));
                                args.push(TursoArg::int(*size));
                                args.push(TursoArg::text(url));
                                args.push(TursoArg::text(url));
                                args.push(TursoArg::text(key));
                                args.push(TursoArg::text(key));
                                args.push(TursoArg::text(url));
                            }
                            for v in &ef.intros { args.push(TursoArg::text(v)); }
                            args.push(TursoArg::int(aid));
                            args.push(TursoArg::int(sid));
                            args.push(TursoArg::int(eid));
                            let res = turso_exec(&env,
                                &format!("UPDATE epizod_db SET epizod_number=?,epizod_name=?,{sets}
                                        intro_1=?,intro_2=?,intro_3=?,intro_4=?,intro_5=?,intro_6=?,intro_7=?,intro_8=?,intro_9=?,intro_10=?
                                 WHERE anime_id=? AND season_id=? AND epizod_id=? RETURNING *"),
                                args,
                            ).await?;
                            // Qismga endi birinchi sifat qo'shilgan bo'lsa — "joylangan sana" shu payt.
                            let _ = turso_exec(&env,
                                "UPDATE epizod_db SET ready_at=? WHERE anime_id=? AND season_id=? AND epizod_id=?
                                    AND COALESCE(ready_at,0)=0
                                    AND (COALESCE(url_360p,'')<>'' OR COALESCE(url_480p,'')<>''
                                      OR COALESCE(url_720p,'')<>'' OR COALESCE(url_1080p,'')<>'')",
                                vec![TursoArg::int(now_ms()), TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid)]).await;
                            free_seasons_forget().await;
                            let cols = res["cols"].as_array().cloned().unwrap_or_default();
                            let rows = res["rows"].as_array().cloned().unwrap_or_default();
                            if rows.is_empty() { return err500("Yangilashda xato"); }
                            return ok(resolve_fields(&origin, hide_keys(row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![]))), EPIZOD_URL_KEYS));
                        }

                        if method == Method::Delete {
                            let old = turso_exec(&env,
                                "SELECT url_360p,url_480p,url_720p,url_1080p,origin_video, anime_id, season_id, epizod_id, collage_msg, q360_vd_msgs,q480_vd_msgs,q720_vd_msgs,q1080_vd_msgs FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
                                vec![TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid)]).await?;
                            let ec = old["cols"].as_array().cloned().unwrap_or_default();
                            let er = old["rows"].as_array().cloned().unwrap_or_default();
                            // AVVAL bazadan (qism darhol yo'qoladi), KEYIN fayllar. Ilgari fayllar avval bittalab o'chirilardi va katta qismda so'rov chegarasi
                            // (50) oshib to'xtardi — qism bazada qolib ketardi ("barchasini o'chirdim, faqat 3 tasi o'chdi").
                            let db = turso_batch(&env, &[
                                ("DELETE FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid)]),
                                ("DELETE FROM encode_jobs WHERE anime_id=? AND season_id=? AND epizod_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid)]),
                                ("DELETE FROM encode_q WHERE anime_id=? AND season_id=? AND epizod_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid)]),
                                // Hamma foydalanuvchining tomosha tarixidan ham.
                                ("DELETE FROM watch_history_db WHERE anime_id=? AND season_id=? AND epizod_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid)]),
                                ("UPDATE season_db SET epizod_count=(SELECT COUNT(*) FROM epizod_db WHERE anime_id=? AND season_id=?)
                                  WHERE anime_id=? AND season_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(aid), TursoArg::int(sid)]),
                            ]).await;
                            if let Err(e) = db {
                                return err500(&format!("O'chirilmadi: {e}"));
                            }
                            // Bo'lim kartasidagi "N ta qism" hisobi 10 daqiqa keshda turardi: o'chirilgan qismlar poster ustida qolib ketardi.
                            free_seasons_forget().await;
                            if !er.is_empty() {
                                // Fayllarni tozalash Ample ish yurituvchisiga topshiriladi (qism bazadan allaqachon o'chdi).
                                let row = row_to_obj(&ec, er[0].as_array().unwrap_or(&vec![]));
                                let mut items = cleanup_items(&[row.clone()], &[("url_360p", "q360_vd_msgs"), ("url_480p", "q480_vd_msgs"), ("url_720p", "q720_vd_msgs"), ("url_1080p", "q1080_vd_msgs")]);
                                // Kodlanishi kutilayotgan asl video ham kanaldan o'chadi.
                                let ov = row["origin_video"].as_str().unwrap_or("");
                                if ov.starts_with("orig_") {
                                    items.push(json!({"n": ov, "m": ""}));
                                }
                                items.extend(collage_items(&[row.clone()]));
                                job_enqueue_cleanup(&env, items).await;
                            }
                            return ok(json!({"success": true, "cleanup": "queued"}));
                        }
                    }
                }

                // DELETE bitta sifat: /api/epizods/:a/:s/:e/:quality
                if parts.len() == 4 && method == Method::Delete {
                    if let (Ok(aid), Ok(sid), Ok(eid)) = (
                        parts[0].parse::<i64>(), parts[1].parse::<i64>(), parts[2].parse::<i64>()
                    ) {
                        let (uc, sc, kc) = match parts[3] {
                            "360p" => ("url_360p", "size_360p", "key_360p"),
                            "480p" => ("url_480p", "size_480p", "key_480p"),
                            "720p" => ("url_720p", "size_720p", "key_720p"),
                            "1080p" => ("url_1080p", "size_1080p", "key_1080p"),
                            _ => return err404("Noto'g'ri sifat"),
                        };
                        let old = turso_exec(&env,
                            &format!("SELECT {uc} FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_id=?"),
                            vec![TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid)]).await?;
                        let ec = old["cols"].as_array().cloned().unwrap_or_default();
                        let er = old["rows"].as_array().cloned().unwrap_or_default();
                        if !er.is_empty() {
                            let fu = row_to_obj(&ec, er[0].as_array().unwrap_or(&vec![]))[uc].as_str().unwrap_or("").to_string();
                            if !fu.is_empty() { b2_delete(&env, &fu).await; }
                        }
                        turso_exec(&env,
                            &format!("UPDATE epizod_db SET {uc}='',{sc}=0,{kc}='' WHERE anime_id=? AND season_id=? AND epizod_id=?"),
                            vec![TursoArg::int(aid), TursoArg::int(sid), TursoArg::int(eid)]).await?;
                        return ok(json!({"success": true}));
                    }
                }
            }

            // ── /api/seasons/:a/:s ──────────────────────────────
            if let Some(rest) = path.strip_prefix("/api/seasons/") {
                let parts: Vec<&str> = rest.split('/').collect();
                if parts.len() == 2 {
                    if let (Ok(aid), Ok(sid)) = (parts[0].parse::<i64>(), parts[1].parse::<i64>()) {

                        if method == Method::Put {
                            let mut req = req;
                            let b: Value = req.json().await?;
                            let (bid, _, pu, nomi, studio, tarjimon, yili, janri, turi, holati, tavsif, _) = season_fields(&b);
                            let old = turso_exec(&env, "SELECT photo_url FROM season_db WHERE anime_id=? AND season_id=?",
                                vec![TursoArg::int(aid), TursoArg::int(sid)]).await?;
                            let or_ = old["rows"].as_array().cloned().unwrap_or_default();
                            if or_.is_empty() { return err404("Bo'lim topilmadi"); }
                            let oc = old["cols"].as_array().cloned().unwrap_or_default();
                            let op = row_to_obj(&oc, or_[0].as_array().unwrap_or(&vec![]))["photo_url"].as_str().unwrap_or("").to_string();
                            if !op.is_empty() && op != pu { b2_delete(&env, &op).await; }
                            let janrs = janr_list(&b, &janri);
                            let janri = janrs.join(", ");
                            save_janrs(&env, aid, sid, &janrs).await;
                            let res = turso_exec(&env,
                                "UPDATE season_db SET bolim_id=?,photo_url=?,nomi=?,studio=?,tarjimon=?,yili=?,janri=?,turi=?,holati=?,tavsif=?,yosh=?,davlat=?,rejissyor=?
                                 WHERE anime_id=? AND season_id=? RETURNING *",
                                vec![
                                    TursoArg::int(bid), TursoArg::text(&pu), TursoArg::text(&nomi),
                                    TursoArg::text(&studio), TursoArg::text(&tarjimon), TursoArg::text(&yili),
                                    TursoArg::text(&janri), TursoArg::text(&turi), TursoArg::text(&holati),
                                    TursoArg::text(&tavsif), TursoArg::int(yosh_of(&b["yosh"])),
                                    TursoArg::text(b["davlat"].as_str().unwrap_or("").trim()),
                                    TursoArg::text(b["rejissyor"].as_str().unwrap_or("").trim()),
                                    TursoArg::int(aid), TursoArg::int(sid),
                                ],
                            ).await?;
                            let cols = res["cols"].as_array().cloned().unwrap_or_default();
                            let rows = res["rows"].as_array().cloned().unwrap_or_default();
                            if rows.is_empty() { return err500("Yangilashda xato"); }
                            return ok(resolve_fields(&origin, row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![])), SEASON_URL_KEYS));
                        }

                        if method == Method::Delete {
                            // 1. Epizod videolarini B2dan o'chirish
                            let eps = turso_exec(&env,
                                "SELECT url_360p,url_480p,url_720p,url_1080p,origin_video, anime_id, season_id, epizod_id, collage_msg, q360_vd_msgs,q480_vd_msgs,q720_vd_msgs,q1080_vd_msgs FROM epizod_db WHERE anime_id=? AND season_id=?",
                                vec![TursoArg::int(aid), TursoArg::int(sid)]).await?;
                            let ec = eps["cols"].as_array().cloned().unwrap_or_default();
                            let er = eps["rows"].as_array().cloned().unwrap_or_default();
                            // 3. Bo'lim rasmi
                            let old = turso_exec(&env, "SELECT photo_url, photo_vd_msgs FROM season_db WHERE anime_id=? AND season_id=?",
                                vec![TursoArg::int(aid), TursoArg::int(sid)]).await?;
                            let or_ = old["rows"].as_array().cloned().unwrap_or_default();
                            if or_.is_empty() { return err404("Bo'lim topilmadi"); }
                            let oc = old["cols"].as_array().cloned().unwrap_or_default();
                            let photo_row = row_to_obj(&oc, or_[0].as_array().unwrap_or(&vec![]));
                            // AVVAL bazadan (bo'lim darhol yo'qoladi), KEYIN fayllar: fayllar bittalab o'chirilganda so'rov chegarasi (50) oshib to'xtasa ham
                            // bo'lim bazada qolib ketmaydi. Fayllar tozalash cheklangan (qolganlari ombor/kanalda yetim qolishi mumkin).
                            // epizod_db dan o'chirish
                            turso_exec(&env, "DELETE FROM epizod_db WHERE anime_id=? AND season_id=?",
                                vec![TursoArg::int(aid), TursoArg::int(sid)]).await?;
                            free_seasons_forget().await;
                            // season_db va unga bog'liq yozuvlar
                            let _ = turso_batch(&env, &[
                                ("DELETE FROM season_janr WHERE anime_id=? AND season_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid)]),
                                ("DELETE FROM ratings_db WHERE anime_id=? AND season_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid)]),
                                ("DELETE FROM favorites_db WHERE anime_id=? AND season_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid)]),
                                // Hamma foydalanuvchining tomosha tarixidan ham.
                                ("DELETE FROM watch_history_db WHERE anime_id=? AND season_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid)]),
                                // Shu bo'limga yozilgan hamma izoh (javoblar bilan), layk va shikoyatlari.
                                ("DELETE FROM comment_likes WHERE comment_id IN
                                   (SELECT id FROM comments_db WHERE anime_id=? AND season_id=?)",
                                 vec![TursoArg::int(aid), TursoArg::int(sid)]),
                                ("DELETE FROM reports_db WHERE kind='comment' AND target_id IN
                                   (SELECT id FROM comments_db WHERE anime_id=? AND season_id=?)",
                                 vec![TursoArg::int(aid), TursoArg::int(sid)]),
                                ("DELETE FROM comments_db WHERE anime_id=? AND season_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid)]),
                                ("DELETE FROM season_db WHERE anime_id=? AND season_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid)]),
                                // Ovoz guruhi: bo'lim o'chdi — uning a'zoligi ham ketadi (o'lik havola qolmasin).
                                ("DELETE FROM season_voice WHERE anime_id=? AND season_id=?",
                                 vec![TursoArg::int(aid), TursoArg::int(sid)]),
                            ]).await;
                            // Hamma qism fayllari + bo'lim rasmi: Ample ish yurituvchisi to'liq tozalaydi (ilgari faqat dastlabki 6 qism, qolgani yetim qolardi).
                            let ep_rows: Vec<Value> = er.iter().map(|r| row_to_obj(&ec, r.as_array().unwrap_or(&vec![]))).collect();
                            let mut items = cleanup_items(&ep_rows, &[("url_360p", "q360_vd_msgs"), ("url_480p", "q480_vd_msgs"), ("url_720p", "q720_vd_msgs"), ("url_1080p", "q1080_vd_msgs")]);
                            items.extend(ep_rows.iter().filter_map(|r| r["origin_video"].as_str().filter(|o| o.starts_with("orig_")).map(|o| json!({"n": o, "m": ""}))));
                            items.extend(collage_items(&ep_rows));
                            items.extend(cleanup_items(&[photo_row], &[("photo_url", "photo_vd_msgs")]));
                            job_enqueue_cleanup(&env, items).await;
                            return ok(json!({"success": true, "cleanup": "queued"}));
                        }
                    }
                }
            }

            // ── /api/anime/:id ──────────────────────────────────
            if let Some(ids) = path.strip_prefix("/api/anime/") {
                if let Ok(id) = ids.parse::<i64>() {

                    if method == Method::Get {
                        let res = turso_exec(&env, "SELECT * FROM anime_db WHERE id=?", vec![TursoArg::int(id)]).await?;
                        let cols = res["cols"].as_array().cloned().unwrap_or_default();
                        let rows = res["rows"].as_array().cloned().unwrap_or_default();
                        if rows.is_empty() { return err404("Anime topilmadi"); }
                        return ok(resolve_fields(&origin, row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![])), ANIME_URL_KEYS));
                    }

                    if method == Method::Put {
                        let mut req = req;
                        let b: Value = req.json().await?;
                        let (pu, na, da, st, ja, ta) = (
                            b["photo_url"].as_str().unwrap_or("").to_string(),
                            b["name"].as_str().unwrap_or("").to_string(),
                            b["davlat"].as_str().unwrap_or("").to_string(),
                            b["studiya"].as_str().unwrap_or("").to_string(),
                            b["janri"].as_str().unwrap_or("").to_string(),
                            b["tavsif"].as_str().unwrap_or("").to_string(),
                        );
                        let old = turso_exec(&env, "SELECT photo_url, translator_id FROM anime_db WHERE id=?", vec![TursoArg::int(id)]).await?;
                        let or_ = old["rows"].as_array().cloned().unwrap_or_default();
                        if or_.is_empty() { return err404("Anime topilmadi"); }
                        let oc = old["cols"].as_array().cloned().unwrap_or_default();
                        let old_row = row_to_obj(&oc, or_[0].as_array().unwrap_or(&vec![]));
                        let op = old_row["photo_url"].as_str().unwrap_or("").to_string();
                        let old_tr = jint(&old_row, "translator_id");
                        if !op.is_empty() && op != pu { b2_delete(&env, &op).await; }
                        let res = turso_exec(&env,
                            "UPDATE anime_db SET photo_url=?,name=?,davlat=?,studiya=?,janri=?,tavsif=?,translator_id=? WHERE id=? RETURNING *",
                            vec![TursoArg::text(&pu), TursoArg::text(&na), TursoArg::text(&da),
                                 TursoArg::text(&st), TursoArg::text(&ja), TursoArg::text(&ta),
                                 TursoArg::int(b["translator_id"].as_i64().unwrap_or(old_tr)), TursoArg::int(id)],
                        ).await?;
                        let cols = res["cols"].as_array().cloned().unwrap_or_default();
                        let rows = res["rows"].as_array().cloned().unwrap_or_default();
                        if rows.is_empty() { return err500("Yangilashda xato"); }
                        return ok(resolve_fields(&origin, row_to_obj(&cols, rows[0].as_array().unwrap_or(&vec![])), ANIME_URL_KEYS));
                    }

                    if method == Method::Delete {
                        // CASCADE: anime + barcha bo'limlar + barcha epizodlar. AVVAL bazadan (hammasi darhol yo'qoladi), fayllar/kanal tozalash esa Ample ish yurituvchisida.
                        // Fayl nomlari va kanal xabar raqamlari qatorlar o'chirilishidan OLDIN yig'iladi.
                        let eps = turso_exec(&env,
                            "SELECT url_360p,url_480p,url_720p,url_1080p,origin_video, anime_id, season_id, epizod_id, collage_msg, q360_vd_msgs,q480_vd_msgs,q720_vd_msgs,q1080_vd_msgs FROM epizod_db WHERE anime_id=?",
                            vec![TursoArg::int(id)]).await?;
                        let ec = eps["cols"].as_array().cloned().unwrap_or_default();
                        let ep_rows: Vec<Value> = eps["rows"].as_array().cloned().unwrap_or_default().iter().map(|r| row_to_obj(&ec, r.as_array().unwrap_or(&vec![]))).collect();
                        let mut items = cleanup_items(&ep_rows, &[("url_360p", "q360_vd_msgs"), ("url_480p", "q480_vd_msgs"), ("url_720p", "q720_vd_msgs"), ("url_1080p", "q1080_vd_msgs")]);
                        items.extend(ep_rows.iter().filter_map(|r| r["origin_video"].as_str().filter(|o| o.starts_with("orig_")).map(|o| json!({"n": o, "m": ""}))));
                        items.extend(collage_items(&ep_rows));
                        let ss = turso_exec(&env, "SELECT photo_url, photo_vd_msgs FROM season_db WHERE anime_id=?", vec![TursoArg::int(id)]).await?;
                        let sc = ss["cols"].as_array().cloned().unwrap_or_default();
                        let sr: Vec<Value> = ss["rows"].as_array().cloned().unwrap_or_default().iter().map(|r| row_to_obj(&sc, r.as_array().unwrap_or(&vec![]))).collect();
                        items.extend(cleanup_items(&sr, &[("photo_url", "photo_vd_msgs")]));
                        let old = turso_exec(&env, "SELECT photo_url, photo_vd_msgs FROM anime_db WHERE id=?", vec![TursoArg::int(id)]).await?;
                        let or_ = old["rows"].as_array().cloned().unwrap_or_default();
                        if or_.is_empty() { return err404("Anime topilmadi"); }
                        let oc = old["cols"].as_array().cloned().unwrap_or_default();
                        items.extend(cleanup_items(&[row_to_obj(&oc, or_[0].as_array().unwrap_or(&vec![]))], &[("photo_url", "photo_vd_msgs")]));
                        turso_exec(&env, "DELETE FROM epizod_db WHERE anime_id=?", vec![TursoArg::int(id)]).await?;
                        free_seasons_forget().await;
                        turso_exec(&env, "DELETE FROM season_db WHERE anime_id=?", vec![TursoArg::int(id)]).await?;
                        // Ovoz guruhi: anime o'chdi — uning hamma bo'lim a'zoliklari ham.
                        let _ = turso_exec(&env, "DELETE FROM season_voice WHERE anime_id=?", vec![TursoArg::int(id)]).await;
                        turso_exec(&env, "DELETE FROM anime_db WHERE id=?", vec![TursoArg::int(id)]).await?;
                        job_enqueue_cleanup(&env, items).await;
                        // 4. Hamma foydalanuvchining tomosha tarixidan ham.
                        let _ = turso_exec(&env, "DELETE FROM watch_history_db WHERE anime_id=?",
                            vec![TursoArg::int(id)]).await;
                        // 5. Shu animega yozilgan HAMMA izohlar (javoblar bilan), ularning layklari va shikoyatlari.
                        let _ = turso_batch(&env, &[
                            ("DELETE FROM comment_likes WHERE comment_id IN (SELECT id FROM comments_db WHERE anime_id=?)",
                             vec![TursoArg::int(id)]),
                            ("DELETE FROM reports_db WHERE kind='comment'
                               AND target_id IN (SELECT id FROM comments_db WHERE anime_id=?)",
                             vec![TursoArg::int(id)]),
                            ("DELETE FROM comments_db WHERE anime_id=?", vec![TursoArg::int(id)]),
                        ]).await;
                        return ok(json!({"success": true}));
                    }
                }
            }

            err404("Not found")
        }
    }
}


#[cfg(test)]
mod origin_parts_tests {
    use super::*;

    #[test]
    fn part_names_roundtrip() {
        let o = "orig_bot_1_2_3_1700000000.mp4";
        assert_eq!(origin_part_name(o, 0), "orig_bot_1_2_3_1700000000.mp4.p0");
        assert_eq!(origin_part_index(o, &origin_part_name(o, 12)), Some(12));
        assert_eq!(origin_part_index(o, o), None);
        assert_eq!(origin_part_index(o, "orig_bot_1_2_3_1700000000.mp4.px"), None);
        assert_eq!(origin_part_index(o, "orig_bot_1_2_3_1700000000.mp4.p"), None);
        assert_eq!(origin_part_index(o, "boshqa.mp4.p1"), None);
    }
}

#[cfg(test)]
mod encode_origin_wait_tests {
    use super::*;

    const NOW: i64 = 1798000000000;

    #[test]
    fn valid_queue_timestamp_uses_origin_wait_deadline() {
        assert!(!origin_wait_expired(NOW, NOW - ENCODE_ORIGIN_WAIT_MS, NOW));
        assert!(origin_wait_expired(NOW, NOW - ENCODE_ORIGIN_WAIT_MS - 1, NOW));
    }

    #[test]
    fn episode_number_queue_timestamp_falls_back_to_episode_creation() {
        assert!(!origin_wait_expired(NOW, 335, NOW - 1000));
        assert!(origin_wait_expired(NOW, 335, NOW - ENCODE_ORIGIN_WAIT_MS - 1));
    }

    #[test]
    fn missing_valid_timestamps_do_not_fail_immediately() {
        assert!(!origin_wait_expired(NOW, 335, 0));
        assert!(!origin_wait_expired(NOW, -10, 0));
        assert!(!origin_wait_expired(NOW, NOW + 1000, 0));
    }

    #[test]
    fn parallel_capacity_reserves_actions_slots() {
        assert!(encode_slot_available(0, 0));
        assert!(encode_slot_available(1, 0));
        assert!(encode_slot_available(0, 1));
        assert!(!encode_slot_available(1, 1));
        assert!(!encode_slot_available(2, 0));
    }
}

#[cfg(test)]
mod tg_tests {
    use super::normalize_channel_id;

    #[test]
    fn kanal_id_har_qanday_yozuvda_tushuniladi() {
        assert_eq!(normalize_channel_id("-1001234567890"), -1001234567890);
        assert_eq!(normalize_channel_id("1001234567890"), -1001234567890);
        assert_eq!(normalize_channel_id("1234567890"), -1001234567890);
        assert_eq!(normalize_channel_id(" 1001234567890 "), -1001234567890);
        assert_eq!(normalize_channel_id(""), 0);
        assert_eq!(normalize_channel_id("abc"), 0);
    }
}

#[cfg(test)]
mod google_tests {
    use super::*;

    fn claims(aud: &str, iss: &str, exp: i64, verified: &str) -> Value {
        json!({"aud": aud, "iss": iss, "exp": exp.to_string(), "email_verified": verified, "sub": "123456", "email": "Ali@Gmail.com"})
    }

    #[test]
    fn tokeninfo_checks() {
        assert_eq!(google_claims_ok(&claims(GOOGLE_WEB_CLIENT_ID, "https://accounts.google.com", 2000, "true"), 1000).unwrap(), ("123456".to_string(), "ali@gmail.com".to_string()));
        assert!(google_claims_ok(&claims("boshqa", "accounts.google.com", 2000, "true"), 1000).is_err(), "aud noto'g'ri");
        assert!(google_claims_ok(&claims(GOOGLE_WEB_CLIENT_ID, "evil.com", 2000, "true"), 1000).is_err(), "iss noto'g'ri");
        assert!(google_claims_ok(&claims(GOOGLE_WEB_CLIENT_ID, "accounts.google.com", 900, "true"), 1000).is_err(), "muddati o'tgan");
        assert!(google_claims_ok(&claims(GOOGLE_WEB_CLIENT_ID, "accounts.google.com", 2000, "false"), 1000).is_err(), "email tasdiqlanmagan");
    }
}

#[cfg(test)]
mod rowobj_tests {
    use super::*;

    #[test]
    fn float_and_integer_cells() {
        let cols = vec![json!({"name": "n"}), json!({"name": "i"}), json!({"name": "s"}), json!({"name": "z"})];
        let row = vec![
            json!({"type": "float", "value": 9.25}),
            json!({"type": "integer", "value": "42"}),
            json!({"type": "text", "value": "salom"}),
            json!({"type": "null"}),
        ];
        let o = row_to_obj(&cols, &row);
        assert_eq!(o["n"].as_f64(), Some(9.25));
        assert_eq!(o["i"].as_i64(), Some(42));
        assert_eq!(o["s"].as_str(), Some("salom"));
        assert!(o["z"].is_null());
        // Kasr son matn ko'rinishida kelsa ham o'qiladi.
        let o2 = row_to_obj(&cols[..1], &[json!({"type": "float", "value": "10.5"})]);
        assert_eq!(o2["n"].as_f64(), Some(10.5));
    }
}

#[cfg(test)]
mod brotli_tests {
    use super::brotli6;
    use std::io::Read;

    #[test]
    fn brotli6_round_trip_and_smaller() {
        let data = br#"{"type":"execute","stmt":{"sql":"INSERT INTO epizod_db (anime_id,season_id) VALUES (?,?)","args":[{"type":"integer","value":"1"}]}},"#.repeat(60);
        let z = brotli6(&data);
        assert!(z.len() < data.len() / 4, "siqilmadi: {} -> {}", data.len(), z.len());
        let mut back = Vec::new();
        brotli::Decompressor::new(&z[..], 4096).read_to_end(&mut back).unwrap();
        assert_eq!(back, data);
    }
}

#[cfg(test)]
mod paid_free_tests {
    use super::*;

    /// n ta bo'lim (eskidan yangiga) -> (pullik soni, bepul soni).
    fn split(n: i64) -> (usize, usize, Vec<(i64, i64)>) {
        let ids: Vec<(i64, i64)> = (1..=n).map(|i| (i, 1)).collect();
        let paid = paid_from_oldest_first(&ids);
        (paid.len(), ids.len() - paid.len(), ids)
    }

    #[test]
    fn half_rounds_up_for_paid() {
        assert_eq!(split(10).0, 5);
        assert_eq!(split(10).1, 5);
        assert_eq!(split(11).0, 6);
        assert_eq!(split(11).1, 5);
        assert_eq!(split(3).0, 2);
        assert_eq!(split(3).1, 1);
        assert_eq!((split(1).0, split(1).1), (1, 0));
        assert_eq!((split(0).0, split(0).1), (0, 0));
    }

    #[test]
    fn newest_are_paid_oldest_free() {
        let (_, _, ids) = split(3);
        let paid = paid_from_oldest_first(&ids);
        assert!(!paid.contains(&(1, 1)), "eng eski bepul");
        assert!(paid.contains(&(2, 1)) && paid.contains(&(3, 1)));
    }

    #[test]
    fn mark_free_uses_real_set() {
        let paid: std::collections::HashSet<(i64, i64)> = [(2, 1)].into_iter().collect();
        let mut items = vec![
            json!({"anime_id": 1, "season_id": 1}),
            json!({"anime_id": 2, "season_id": 1}),
            json!({"anime_id": 9, "season_id": 9}), // qismi yo'q -> bepul
        ];
        mark_free(&mut items, &paid);
        assert_eq!(items[0]["free"], json!(true));
        assert_eq!(items[1]["free"], json!(false));
        assert_eq!(items[2]["free"], json!(true));
    }

    #[test]
    fn paid_season_first_episode_free_only_if_many() {
        // pullik, 3 qism: faqat 1-qism bepul
        assert!(episode_is_free(true, 0, 3));
        assert!(!episode_is_free(true, 1, 3));
        assert!(!episode_is_free(true, 2, 3));
        // pullik, 1 qism: pullik qoladi
        assert!(!episode_is_free(true, 0, 1));
        // bepul bo'lim: hamma qism bepul
        assert!(episode_is_free(false, 0, 1));
        assert!(episode_is_free(false, 2, 3));
    }
}

#[cfg(test)]
mod paid_gate_tests {
    use super::*;

    #[test]
    fn free_set_matches_files_and_origin_parts() {
        let free = vec!["ep_1_2_10_720p.mp4".to_string(), "orig_bot_1_2_10_5.mp4".to_string()];
        let origin = "orig_bot_1_2_10_5.mp4";
        assert!(name_in_free_set("ep_1_2_10_720p.mp4", &free, origin));
        assert!(name_in_free_set("orig_bot_1_2_10_5.mp4.p3", &free, origin));
        assert!(!name_in_free_set("ep_1_2_11_720p.mp4", &free, origin));
        assert!(!name_in_free_set("orig_bot_1_2_11_6.mp4.p0", &free, origin));
        assert!(!name_in_free_set("ep_1_2_11_720p.mp4", &[], ""));
    }

    #[test]
    fn season_of_file_only_for_episode_files() {
        assert_eq!(season_of_file("ep_7_2_15_720p.mp4"), Some((7, 2)));
        assert_eq!(season_of_file("orig_bot_7_2_15_1.mp4"), Some((7, 2)));
        assert_eq!(season_of_file("avatar_5_abc.jpg"), None);
        assert_eq!(season_of_file("chat_5_abc.mp4"), None);
    }
}

#[cfg(test)]
mod app_gate_tests {
    use super::*;

    #[test]
    fn anon_vs_session_paths() {
        for p in ["/api/seasons", "/api/seasons/anime/3", "/api/anime", "/api/epizods/1/2", "/api/auth/phone/start",
                  "/api/tg/config", "/api/image/x.jpg", "/api/play/vd~a", "/api/warm/vd~a", "/api/vd/imginfo", "/api/vd/img/x"] {
            assert!(anon_capable_path(p), "{p} sessiyasiz bo'lishi kerak");
        }
        for p in ["/api/sync", "/api/tg/deliver", "/api/vd/info", "/api/billing/create", "/api/chat", "/api/me/stats",
                  "/api/favorites", "/api/admin/users", "/api/history/x"] {
            assert!(!anon_capable_path(p), "{p} sessiyali bo'lishi kerak");
        }
    }
}

#[cfg(test)]
mod legacy_warm_tests {
    use super::*;

    #[test]
    fn valid_cache_miss_selects_requested_window() {
        assert_eq!(legacy_warm_window(None, "no-window"), Some(0));
        assert_eq!(legacy_warm_window(Some("bytes=0-"), "no-window"), Some(0));
        assert_eq!(
            legacy_warm_window(Some(&format!("bytes={}-", WARM_WINDOW + 15)), "slice-miss"),
            Some(1)
        );
    }

    #[test]
    fn invalid_range_and_non_miss_never_warm() {
        assert_eq!(legacy_warm_window(Some("bytes=-20"), "bad-range"), None);
        assert_eq!(legacy_warm_window(Some("bytes=0-bad"), "no-window"), None);
        assert_eq!(legacy_warm_window(Some("bytes=0-"), "start-past-end"), None);
        assert_eq!(legacy_warm_window(Some("bytes=10-5"), "bad-end"), None);
        assert_eq!(legacy_warm_window(None, "bad-range"), None);
    }

    #[test]
    fn only_confirmed_warm_status_is_success() {
        assert!(warm_status_ok("cached"));
        assert!(warm_status_ok("warmed"));
        assert!(!warm_status_ok("error kesh tasdiqlanmadi"));
        assert!(!warm_status_ok(""));
    }
}
