// ════════════════════════════════════════════════════════════════════
//  BRIDGE — AGENT BOSHQARUV NUQTASI (2026-12, foydalanuvchi roziligi bilan)
// ════════════════════════════════════════════════════════════════════
//
// UZ: Panel bot tugmalari faqat egasining Telegram akkauntidan keladigan xabarlar bilan
//     ishlaydi. Kod yordamchisi (agent) esa Telegram xabar yubora olmaydi — shu sabab
//     shu yerda panel bot qiladigan amallarning BITTA xavfsiz nuqtasi beriladi: agent
//     worker'ga to'g'ridan-to'g'ri HTTPS so'rov yuboradi va worker XUDDI SHU funksiyalarni
//     bajaradi (navbatga qo'yish, anime/bo'lim qo'shish, holat).
//
//     Himoya: faqat `X-Encode-Token` sarlavhasi (shu kalit Actions workflow'larida ham
//     ishlatiladi, worker secret'ida). Kalitsiz har qanday so'rov 401 oladi.
//
// POST /api/bridge   { "act": "anime" | "season" | "queue" | "status" }
//   "anime"  — yangi anime:  {name, photo_url, davlat, studiya, janri, tavsif}
//   "season" — yangi bo'lim: {anime_id, bolim_id, nomi, photo_url, studio, tarjimon,
//                             yili, janri | janrlar[], turi, holati, tavsif, yosh,
//                             davlat, rejissyor}   (panel botdagi "Bo'lim qo'shish" bilan bir xil)
//   "queue"  — qismni yuklash navbatiga tushirish (yuklovchi Actions):
//                {target: "anime_id/season_id/epizod_raqami", anipeak: {uuid, group, h}}
//                — AniPeak: worker o'zi YANGI to'g'ridan-to'g'ri manzilni oladi;
//                yoki {target: "...", url: "https://..."} — tayyor manzil (Anibla va b.).
//   "status" — navbat holati: yuklash navbati (`anibla_jobs`) va kodlash navbati (`encode_jobs`).
//   "token"  — AniPeak tokenini ulash: {token: "eyJ..."} (panel botdagi "Token ulash" bilan bir xil).
//   "peak_search"   — AniPeak qidiruvi: {q, page}
//   "peak_seasons"  — AniPeak fasllari: {uuid}
//   "peak_episodes" — AniPeak qismlari: {uuid}
//   "anime_list"    — ilovadagi animelar: {q?} (nom bo'yicha qidiruv)
//   "empty"         — bo'sh qismlar: {anime_id} — qaysi bo'limda qaysi qismlar hali tayyor emas
//
// EN: a single authenticated control endpoint so the coding agent can perform the same
//     actions as the panel bot (add anime/season, queue an episode, read queue status).
//     Protected by the shared `X-Encode-Token` secret; everything else is rejected.

use super::*;

pub(crate) async fn route(mut req: Request, env: &Env) -> Result<Response> {
    if !encode_token_ok(&req, env) {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    }
    let b: Value = req.json().await.unwrap_or(json!({}));
    match b["act"].as_str().unwrap_or("") {
        "anime" => add_anime(env, &b).await,
        "season" => add_season(env, &b).await,
        "queue" => queue(env, &b).await,
        "slidepost" => slidepost(env, &b).await,
        "frames" => {
            let (a, s, e) = (jint(&b, "anime_id"), jint(&b, "season_id"), jint(&b, "epizod_id"));
            match announce::frames_packed(env, a, s, e).await {
                Some(bytes) => ok(json!({"ok": true, "b64": b64_bytes(&bytes), "size": bytes.len()})),
                None => ok(json!({"ok": false, "error": "kadrlar yo'q"})),
            }
        }
        "status" => status(env).await,
        "token" => set_token(env, &b).await,
        "peak_search" => peak_search(env, &b).await,
        "peak_seasons" => peak_seasons(env, &b).await,
        "peak_episodes" => peak_episodes(env, &b).await,
        "peak_video" => peak_video(env, &b).await,
        "peak_ep" => peak_ep(env, &b).await,
        "peak_series" => peak_series(env, &b).await,
        "anime_list" => anime_list(env, &b).await,
        "empty" => empty(env, &b).await,
        "epstat" => epstat(env, &b).await,
        "unqueue" => unqueue(env, &b).await,
        "jobs" => jobs_q(env, &b).await,
        "purge_run" => purge_run(env, &b).await,
        "wipe" => wipe(env, &b).await,
        "mapwipe" => mapwipe(env, &b).await,
        "tgfiles" => tgfiles(env, &b).await,
        "anime_upd" => anime_upd(env, &b).await,
        "season_upd" => season_upd(env, &b).await,
        "delanime" => delanime(env, &b).await,
        "delseason" => delseason(env, &b).await,
        "epdel" => epdel(env, &b).await,
        "epadd" => epadd(env, &b).await,
        "sqlq" => sqlq(env, &b).await,
        "orireg" => orireg(env, &b).await,
        "encq" => encq(env, &b).await,
        "link" => link(env, &b).await,
        "unlink" => unlink(env, &b).await,
        "voices" => voices_probe(env, &b).await,
        "vdsmall" => vdsmall(env, &b).await,
        "vdinfo" => {
            let names = b["names"].clone();
            vd::img_info(env, &json!({"names": names})).await
        }
        "vdbin" => {
            let name = b["name"].as_str().unwrap_or("").to_string();
            vd::img(env, &name).await
        }
        _ => err404("act: anime|season|queue|status|token|peak_search|peak_seasons|peak_episodes|anime_list|empty|unqueue"),
    }
}

// ── RASM YUKLASH (vd ombori — Telegram kanal, shifrlangan) ──────────
//
// Agent poster/bo'lim rasmini ilova omboriga yuklaydi: baza (boshqa
// barcha rasmlar qatorida) YANGI kanalga shifrlangan hujjat sifatida
// tushadi (`vd::small_admin` → `store_small`). Himoya: xuddi shu
// `X-Encode-Token`; faqat ommaviy rasm nomlari qabul qilinadi.

fn b64_bytes(input: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | input[i + 2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(T[(n >> 6) as usize & 63] as char);
        out.push(T[n as usize & 63] as char);
        i += 3;
    }
    let rem = input.len() - i;
    if rem == 1 {
        let n = (input[i] as u32) << 16;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push_str("==");
    } else if rem == 2 {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(T[(n >> 6) as usize & 63] as char);
        out.push('=');
    }
    out
}

fn b64_decode(s: &str) -> Vec<u8> {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let val = |c: u8| -> u32 {
        match T.iter().position(|&t| t == c) {
            Some(i) => i as u32,
            None => match c {
                b'-' => 62,
                b'_' => 63,
                _ => 0,
            },
        }
    };
    let bytes: Vec<u8> = s.bytes().filter(|&c| c != b'=' && c != b'\n' && c != b'\r' && c != b' ').collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for ch in bytes.chunks(4) {
        // UZ: oxirgi guruh to'liq bo'lmasligi mumkin (base64'da `=` to'ldirish
        // olib tashlangan): 2 yoki 3 belgidan yig'ilgan bitlar TO'LIQ guruh
        // joyiga suriladi, aks holda oxirgi 1-2 bayt nol bo'lib qolardi
        // (rasmning oxiri buzilib, JPEG o'chmay qolardi).
        let n = ch.iter().fold(0u32, |acc, &c| (acc << 6) | val(c)) << (6 * (4 - ch.len()));
        out.push(((n >> 16) & 0xFF) as u8);
        if ch.len() > 2 { out.push(((n >> 8) & 0xFF) as u8); }
        if ch.len() > 3 { out.push((n & 0xFF) as u8); }
    }
    out
}

#[cfg(test)]
mod b64_tests {
    use super::b64_decode;

    #[test]
    fn qoldiqsiz_va_qoldiqli_guruhlar() {
        // 3 ga bo'linadigan hajm: to'ldirish yo'q.
        assert_eq!(b64_decode("QUJD"), b"ABC");
        // 2 bayt (bitta `=`): oxirgi guruh 3 belgi.
        assert_eq!(b64_decode("QUJDRA=="), b"ABCD");
        assert_eq!(b64_decode("QUJDRA"), b"ABCD");
        // 1 bayt (ikkita `=`): oxirgi guruh 2 belgi.
        assert_eq!(b64_decode("QUJDREU="), b"ABCDE");
        assert_eq!(b64_decode("QUJDREU"), b"ABCDE");
    }
}

/// `vdsmall` — {name, b64}: rasm baytlari (base64) yangi vd omboriga
/// (Telegram kanal) shifrlangan holda yuklanadi. Qaytadi: {ok, key, size}.
async fn vdsmall(env: &Env, b: &Value) -> Result<Response> {
    let name = b["name"].as_str().unwrap_or("").trim().to_string();
    let data = b64_decode(b["b64"].as_str().unwrap_or(""));
    vd::small_admin(env, &name, data).await
}

/// Token ulash. `site` berilsa — shu saytga; berilmasa JWT payload'dan ANIQLANADI:
/// `user_id` maydoni bor — AniPeak, yo'q — Anibla (panel botdagi "Token ulash" bilan bir xil).
async fn set_token(env: &Env, b: &Value) -> Result<Response> {
    let tok = b["token"].as_str().unwrap_or("").trim();
    if tok.is_empty() {
        return json_resp(&json!({"error": "token kerak"}), 400);
    }
    let site = b["site"].as_str().unwrap_or("").trim().to_lowercase();
    let site = if !site.is_empty() {
        site
    } else {
        // JWT payload'sidagi maydonlarga qarab saytni topamiz.
        let is_peak = tok.split('.').nth(1)
            .and_then(|p| base64_url_decode(p))
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .map(|v| v.get("user_id").is_some())
            .unwrap_or(false);
        if is_peak { "anipeak".into() } else { "anibla".into() }
    };
    match site.as_str() {
        "anipeak" => match anipeak::connect_token(env, tok).await {
            Ok(name) => ok(json!({"ok": true, "site": "anipeak", "account": name})),
            Err(e) => json_resp(&json!({"error": e}), 400),
        },
        _ => match anibla::connect_token(env, tok).await {
            Ok(exp) => ok(json!({"ok": true, "site": "anibla", "exp": exp})),
            Err(e) => json_resp(&json!({"error": e}), 400),
        },
    }
}

/// JWT payload (base64url) -> matn. Tashqi crate'ga bog'lanmaydi.
fn base64_url_decode(s: &str) -> Option<String> {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let s = s.trim_end_matches('=');
    let vals: Vec<u8> = s.bytes()
        .map(|c| match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let mut out = Vec::with_capacity(vals.len() * 3 / 4 + 3);
    for ch in vals.chunks(4) {
        let b0 = ch[0] as u32;
        let b1 = *ch.get(1).unwrap_or(&0) as u32;
        let b2 = *ch.get(2).unwrap_or(&0) as u32;
        let b3 = *ch.get(3).unwrap_or(&0) as u32;
        let n = (b0 << 18) | (b1 << 12) | (b2 << 6) | b3;
        out.push((n >> 16) as u8);
        if ch.len() > 1 { out.push((n >> 8) as u8); }
        if ch.len() > 2 { out.push(n as u8); }
    }
    String::from_utf8(out).ok()
}

async fn peak_search(env: &Env, b: &Value) -> Result<Response> {
    match anipeak::search_items(env, b["q"].as_str().unwrap_or(""), jint(b, "page")).await {
        Ok(items) => ok(json!({"items": items})),
        Err(e) => json_resp(&json!({"error": e}), 502),
    }
}

async fn peak_seasons(env: &Env, b: &Value) -> Result<Response> {
    let uuid = b["uuid"].as_str().unwrap_or("");
    if uuid.is_empty() { return json_resp(&json!({"error": "uuid kerak"}), 400); }
    match anipeak::seasons_pub(env, uuid).await {
        Ok(items) => ok(json!({"seasons": items})),
        Err(e) => json_resp(&json!({"error": e}), 502),
    }
}

async fn peak_episodes(env: &Env, b: &Value) -> Result<Response> {
    let uuid = b["uuid"].as_str().unwrap_or("");
    if uuid.is_empty() { return json_resp(&json!({"error": "uuid kerak"}), 400); }
    match anipeak::episodes_pub(env, uuid).await {
        Ok(items) => ok(json!({"episodes": items})),
        Err(e) => json_resp(&json!({"error": e}), 502),
    }
}

/// Ilova katalogidan qidiruv (`anime_db`).
async fn anime_list(env: &Env, b: &Value) -> Result<Response> {
    let q = b["q"].as_str().unwrap_or("").trim();
    let res = if q.is_empty() {
        turso_exec(env, "SELECT id, name, photo_url FROM anime_db ORDER BY id DESC LIMIT 50", vec![]).await?
    } else {
        let like = format!("%{q}%");
        turso_exec(env, "SELECT id, name, photo_url FROM anime_db WHERE name LIKE ? ORDER BY id DESC LIMIT 50",
            vec![TursoArg::text(&like)]).await?
    };
    // `rows_of` allaqachon obyektlar qaytaradi (qayta row_to_obj qilsa panic bo'lardi).
    ok(json!({"items": rows_of(&res)}))
}

/// Bo'sh qismlar: {anime_id} — har bo'lim uchun qismlar soni, tayyorlari va HALI TAYYOR EMASLARI.
/// Qism "bo'sh" deb hisoblanadi: 4 sifatning HECH BIRI yo'q (url_360p/480p/720p/1080p hammasi bo'sh).
async fn empty(env: &Env, b: &Value) -> Result<Response> {
    let aid = jint(b, "anime_id");
    if aid <= 0 { return json_resp(&json!({"error": "anime_id kerak"}), 400); }
    let ss = turso_exec(env,
        "SELECT season_id, bolim_id, nomi FROM season_db WHERE anime_id=? ORDER BY season_id",
        vec![TursoArg::int(aid)]).await?;
    let mut out: Vec<Value> = Vec::new();
    for s in rows_of(&ss) {
        let sid = jint(&s, "season_id");
        let eps = turso_exec(env,
            "SELECT epizod_id, epizod_number, epizod_name,
                    (COALESCE(url_360p,'')<>'' OR COALESCE(url_480p,'')<>''
                     OR COALESCE(url_720p,'')<>'' OR COALESCE(url_1080p,'')<>'') AS ready
               FROM epizod_db WHERE anime_id=? AND season_id=? ORDER BY epizod_number",
            vec![TursoArg::int(aid), TursoArg::int(sid)]).await?;
        let rows = rows_of(&eps);
        let empty_nums: Vec<i64> = rows.iter()
            .filter(|r| jint(r, "ready") == 0)
            .map(|r| jint(r, "epizod_number")).collect();
        out.push(json!({
            "season_id": sid,
            "bolim_id": jint(&s, "bolim_id"),
            "nomi": s["nomi"].as_str().unwrap_or(""),
            "qismlar": rows.len(),
            "tayyor": rows.len() - empty_nums.len(),
            "bush": empty_nums,
        }));
    }
    ok(json!({"anime_id": aid, "bolimlar": out}))
}

/// Yangi anime (`anime_db`). Panel botdagi "Anime qo'shish" bilan bir xil ustunlar.
async fn add_anime(env: &Env, b: &Value) -> Result<Response> {
    let name = b["name"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() {
        return json_resp(&json!({"error": "name kerak"}), 400);
    }
    let id = next_anime_id(env).await?;
    turso_exec(env,
        "INSERT INTO anime_db (id,photo_url,name,davlat,studiya,janri,tavsif,created_at,translator_id)
         VALUES (?,?,?,?,?,?,?,?,?)",
        vec![
            TursoArg::int(id),
            TursoArg::text(b["photo_url"].as_str().unwrap_or("")),
            TursoArg::text(&name),
            TursoArg::text(b["davlat"].as_str().unwrap_or("")),
            TursoArg::text(b["studiya"].as_str().unwrap_or("")),
            TursoArg::text(b["janri"].as_str().unwrap_or("")),
            TursoArg::text(b["tavsif"].as_str().unwrap_or("")),
            TursoArg::int(now_ms()),
            TursoArg::int(b["translator_id"].as_i64().unwrap_or(0)),
        ]).await?;
    ok(json!({"ok": true, "anime_id": id, "name": name}))
}

/// Yangi bo'lim (`season_db`) — POST /api/seasons bilan bir xil mantiq:
/// `season_id` server tomonidan (MAX+1), band "N-bo'lim" raqami 409 bilan qaytadi.
async fn add_season(env: &Env, b: &Value) -> Result<Response> {
    let (bid, _, pu, nomi, studio, tarjimon, yili, janri, turi, holati, tavsif, animeidval) = season_fields(b);
    let anime_id: i64 = animeidval.trim().parse().unwrap_or(0);
    if anime_id <= 0 {
        return json_resp(&json!({"error": "anime_id kerak"}), 400);
    }
    if bid <= 0 {
        return json_resp(&json!({"error": "bolim_id kerak (N-bo'lim raqami)"}), 400);
    }
    let pre = turso_many(env, &[
        ("SELECT COALESCE(MAX(season_id),0)+1 FROM season_db WHERE anime_id=?",
         vec![TursoArg::int(anime_id)]),
        ("SELECT COUNT(*) FROM season_db WHERE anime_id=? AND bolim_id=?",
         vec![TursoArg::int(anime_id), TursoArg::int(bid)]),
    ]).await?;
    if scalar(&pre[1]) > 0 {
        return json_resp(&json!({"error": format!("{bid}-bo'lim allaqachon mavjud")}), 409);
    }
    let sid = scalar(&pre[0]).max(1);
    let janrs = janr_list(b, &janri);
    let janri_text = janrs.join(", ");
    let _res = turso_exec(env,
        "INSERT INTO season_db (anime_id,season_id,bolim_id,photo_url,nomi,studio,tarjimon,yili,janri,turi,holati,tavsif,yosh,created_at,davlat,rejissyor)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) RETURNING season_id",
        vec![
            TursoArg::int(anime_id), TursoArg::int(sid), TursoArg::int(bid),
            TursoArg::text(&pu), TursoArg::text(&nomi), TursoArg::text(&studio),
            TursoArg::text(&tarjimon), TursoArg::text(&yili), TursoArg::text(&janri_text),
            TursoArg::text(&turi), TursoArg::text(&holati), TursoArg::text(&tavsif),
            TursoArg::int(yosh_of(&b["yosh"])),
            TursoArg::int(now_ms()),
            TursoArg::text(b["davlat"].as_str().unwrap_or("").trim()),
            TursoArg::text(b["rejissyor"].as_str().unwrap_or("").trim()),
        ]).await?;
    save_janrs(env, anime_id, sid, &janrs).await;
    free_seasons_forget().await;
    ok(json!({"ok": true, "anime_id": anime_id, "season_id": sid, "bolim_id": bid, "janrlar": janrs}))
}

/// Qismni yuklash navbatiga (`anibla_jobs`) tushiradi. Manba:
///   * `anipeak: {uuid, group, h}` — worker o'zi API'dan YANGI to'g'ridan-to'g'ri manzilni oladi
///     (manzillar vaqtinchalik — navbatga tushishdan oldin olingani muhim);
///   * yoki `url` — tayyor manzil.
/// `target`: "anime_id/season_id" yoki "anime_id/season_id/epizod_raqami".
/// Kanalga slaydshou post: `target` = "anime/bo'lim/qism" (qism — epizod raqami).
///
/// UZ: `announced` jadvali qaysi qism allaqachon joylanganini biladi — takror
/// joylanmaydi (`already: true`). Kadrlar tayyor bo'lishi kerak (`announce::repost`).
async fn slidepost(env: &Env, b: &Value) -> Result<Response> {
    let target = b["target"].as_str().unwrap_or("").trim().to_string();
    let t: Vec<i64> = target.split('/').filter_map(|p| p.parse().ok()).collect();
    if t.len() < 3 {
        return json_resp(&json!({"error": "target 'anime/bo'lim/qism' ko'rinishida kerak"}), 400);
    }
    let (a, s, n) = (t[0], t[1], t[2]);
    let e = turso_exec(env,
        "SELECT epizod_id FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_number=? ORDER BY epizod_id DESC LIMIT 1",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(n)]).await
        .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "epizod_id"));
    let Some(e) = e else {
        return json_resp(&json!({"error": format!("{n}-qism bazada topilmadi")}), 404);
    };
    let force = b["force"].as_bool().unwrap_or(false);
    let done = turso_exec(env,
        "SELECT epizod_id FROM announced WHERE anime_id=? AND season_id=? AND epizod_id=? LIMIT 1",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]).await
        .ok().and_then(|r| first_row(&r)).is_some();
    if done && !force {
        return ok(json!({"ok": true, "already": true, "epizod": e, "number": n}));
    }
    match announce::repost(env, a, s, e).await {
        Ok(()) => ok(json!({"ok": true, "posted": true, "epizod": e, "number": n})),
        Err(why) => ok(json!({"ok": false, "error": why, "epizod": e, "number": n})),
    }
}


async fn queue(env: &Env, b: &Value) -> Result<Response> {
    let target = b["target"].as_str().unwrap_or("").trim().to_string();
    let t: Vec<i64> = target.split('/').filter_map(|p| p.parse().ok()).collect();
    if t.len() < 2 {
        return json_resp(&json!({"error": "target 'anime_id/season_id[/epizod]' ko'rinishida kerak"}), 400);
    }
    let (a, s) = (t[0], t[1]);
    if encbot_titles(env, a, s).await.is_none() {
        return json_resp(&json!({"error": "anime yoki bo'lim topilmadi"}), 404);
    }
    let n = match t.get(2) {
        Some(n) => *n,
        None => encbot_numbers(env, a, s).await.iter().max().copied().unwrap_or(0) + 1,
    };
    // Manzil: AniPeak (SENTINEL — claim paytida YANGI olinadi) yoki tayyor `url`.
    // AniPeak havolalari VAQTINCHALIK: navbatda 2-3 soat turib qolsa o'lib qoladi
    // (48-qism shu sabab 0.0 MB/s da qotgan edi). Shu sabab bu yerda havola
    // olinmaydi — `anibla::claim` uni ishga olish paytida o'zi yangilaydi.
    let (url, qlabel) = if let Some(ap) = b.get("anipeak") {
        let uuid = ap["uuid"].as_str().unwrap_or("").trim();
        if uuid.is_empty() {
            return json_resp(&json!({"error": "anipeak.uuid kerak"}), 400);
        }
        (format!("anipeak://{uuid}|{}|{}", ap["group"].as_str().unwrap_or("").trim(), jint(ap, "h")), String::new())
    } else {
        let u = b["url"].as_str().unwrap_or("").trim().to_string();
        if !u.starts_with("http") {
            return json_resp(&json!({"error": "url yoki anipeak kerak"}), 400);
        }
        (u, String::new())
    };
    // Bir xil TARGET ikki marta navbatga tushmasin (tugma ikki bosilsa / agent qayta yuborsa).
    // URL bo'yicha emas — target bo'yicha: bir xil manzil turli qism raqamlariga
    // to'g'ri kelishi mumkin (AniBla fillerlarida bitta klip ko'p qismga bog'langan),
    // URL-dup tekshiruv bunday qismlarni jim o'tkazib yuborardi.
    let tstr = target.clone();
    let dup = turso_exec(env, "SELECT id FROM anibla_jobs WHERE target=? AND state IN ('queued','running') LIMIT 1",
        vec![TursoArg::text(&tstr)]).await.ok().and_then(|r| first_row(&r));
    if let Some(d) = dup {
        return ok(json!({"ok": true, "dup": true, "id": jint(&d, "id"), "episode": n}));
    }
    let (an, sn) = encbot_titles(env, a, s).await
        .unwrap_or_else(|| (format!("anime #{a}"), format!("bo'lim #{s}")));
    let mut caption = b["caption"].as_str().unwrap_or("").trim().to_string();
    if caption.is_empty() {
        caption = if qlabel.is_empty() {
            format!("{an}\n{sn} · {n}-qism")
        } else {
            format!("{an}\n{sn} · {n}-qism · {qlabel}")
        };
    }
    let ins = turso_exec(env,
        "INSERT INTO anibla_jobs (url, caption, file_name, chat, status_msg, queued_at, target) VALUES (?,?,?,?,?,?,?) RETURNING id",
        vec![TursoArg::text(&url), TursoArg::text(&caption), TursoArg::text(""),
             TursoArg::int(ADMIN_TELEGRAM_ID), TursoArg::int(0), TursoArg::int(now_ms()),
             TursoArg::text(&target)]).await;
    let Some(id) = ins.ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "id")) else {
        return err500("Navbatga qo'yib bo'lmadi (baza xatosi)");
    };
    // Yuklovchini kutmasdan uyg'otish (cron ham har 10 daqiqada chaqiradi).
    let kick = anibla::kick(env).await;
    ok(json!({"ok": true, "id": id, "episode": n, "quality": qlabel, "target": target, "kick": kick}))
}

/// Anime yozuvini tahrirlash (agent): {anime_id, name?, photo_url?, davlat?, studiya?, janri?, tavsif?}.
/// Faqat berilgan maydonlar yangilanadi (bo'sh satr "" — tozalash).
/// Bo'lim (season_db) maydonlarini yangilash: {anime_id, season_id, yili?, nomi?, tavsif?, janri?,
/// studio?, rejissyor?, holati?, yosh?, davlat?, turi?} — faqat berilgan maydonlar yoziladi.
async fn season_upd(env: &Env, b: &Value) -> Result<Response> {
    let (aid, sid) = (jint(b, "anime_id"), jint(b, "season_id"));
    if aid <= 0 || sid <= 0 {
        return json_resp(&json!({"error": "anime_id va season_id kerak"}), 400);
    }
    let mut sets: Vec<String> = vec![];
    let mut args: Vec<TursoArg> = vec![];
    for (k, col) in [("nomi", "nomi"), ("yili", "yili"), ("tavsif", "tavsif"), ("janri", "janri"),
                     ("studiya", "studiya"), ("rejissyor", "rejissyor"), ("holati", "holati"),
                     ("davlat", "davlat"), ("turi", "turi")] {
        if let Some(v) = b[k].as_str() {
            sets.push(format!("{col}=?"));
            args.push(TursoArg::text(v));
        }
    }
    if let Some(v) = b["yosh"].as_i64() {
        sets.push("yosh=?".into());
        args.push(TursoArg::int(v));
    }
    if sets.is_empty() {
        return json_resp(&json!({"error": "kamida bitta maydon kerak"}), 400);
    }
    args.push(TursoArg::int(aid));
    args.push(TursoArg::int(sid));
    turso_exec(env, &format!("UPDATE season_db SET {} WHERE anime_id=? AND season_id=?", sets.join(", ")), args).await?;
    ok(json!({"ok": true, "anime_id": aid, "season_id": sid, "updated": sets.len()}))
}

async fn anime_upd(env: &Env, b: &Value) -> Result<Response> {
    let aid = jint(b, "anime_id");
    if aid <= 0 { return json_resp(&json!({"error": "anime_id kerak"}), 400); }
    let mut sets: Vec<String> = vec![];
    let mut args: Vec<TursoArg> = vec![];
    for (k, col) in [("name", "name"), ("photo_url", "photo_url"), ("davlat", "davlat"),
                     ("studiya", "studiya"), ("janri", "janri"), ("tavsif", "tavsif")] {
        if let Some(v) = b[k].as_str() {
            sets.push(format!("{col}=?"));
            args.push(TursoArg::text(v));
        }
    }
    if sets.is_empty() {
        return json_resp(&json!({"error": "kamida bitta maydon kerak"}), 400);
    }
    args.push(TursoArg::int(aid));
    turso_exec(env, &format!("UPDATE anime_db SET {} WHERE id=?", sets.join(", ")), args).await?;
    ok(json!({"ok": true, "anime_id": aid, "updated": sets.len()}))
}

/// Anime yozuvini bazadan o'chirish (dublikatlarni tozalash uchun): {anime_id}.
/// Bo'lim, qismlar va foydalanuvchi yozuvlari ham shu anime bo'yicha o'chiriladi.
async fn delanime(env: &Env, b: &Value) -> Result<Response> {
    let aid = jint(b, "anime_id");
    if aid <= 0 { return json_resp(&json!({"error": "anime_id kerak"}), 400); }
    for t in ["epizod_db", "season_db", "watch_history_db", "favorites_db", "ratings_db", "comments_db", "reports_db",
              "encode_jobs", "encode_q", "frames_q", "season_janr", "season_voice", "encode_redo"] {
        let _ = turso_exec(env, &format!("DELETE FROM {t} WHERE anime_id=?"), vec![TursoArg::int(aid)]).await;
    }
    let _ = turso_exec(env, "DELETE FROM anibla_jobs WHERE (target LIKE ?1 OR caption LIKE ?1)", vec![TursoArg::text(&format!("{aid}/%"))]).await;
    for t in ["comment_likes"] {
        let _ = turso_exec(env, &format!("DELETE FROM {t} WHERE anime_id=?"), vec![TursoArg::int(aid)]).await;
    }
    turso_exec(env, "DELETE FROM anime_db WHERE id=?", vec![TursoArg::int(aid)]).await?;
    ok(json!({"ok": true, "anime_id": aid}))
}

/// Agent SQL (diagnoz/tahrir): {q}. Faqat SELECT va UPDATE; boshqa hamma narsa rad.
/// Bo'limni FAQAT BAZADAN o'chirish: `{act:"delseason", anime_id, season_id}`.
///
/// Qismlar, bo'lim, janrlar va ovoz guruhi a'zoligi o'chadi. Anime yozuvi QOLADI.
/// Video fayllar Telegram'da qoladi va tozalash navbatiga QO'YILMAYDI (egasi o'zi
/// tozalaydi) — shu bilan `purge_run` dan farq qiladi.
/// Qism qatorini yozish — QAYTA KODLASHSIZ import (AniPeak kabi tayyor fayllar):
/// `{act:"epadd", anime_id, season_id, epizod_number, epizod_name?, quality, url, size, key, intro_N?}`.
///
/// Qator bo'lmasa yaratiladi (`epizod_id` = qism raqami), bo'lsa faqat shu SIFAT ustunlari
/// yangilanadi (boshqa sifatlar tegilmaydi). `url` — vd omboridagi fayl nomi; bo'lak
/// ma'lumotlari (`q<q>_vd_*`) keyin, `vd` saqlovchisi tayyor bo'lganda yoziladi.
async fn epadd(env: &Env, b: &Value) -> Result<Response> {
    let (a, s) = (jint(b, "anime_id"), jint(b, "season_id"));
    let no = jint(b, "epizod_number");
    let q = b["quality"].as_str().unwrap_or("").trim().to_lowercase();
    if a <= 0 || s <= 0 || no <= 0 {
        return json_resp(&json!({"error": "anime_id, season_id, epizod_number kerak"}), 400);
    }
    if !QUALITIES.contains(&q.as_str()) {
        return json_resp(&json!({"error": "quality: 360p|480p|720p|1080p"}), 400);
    }
    let url = b["url"].as_str().unwrap_or("").trim().to_string();
    let key = b["key"].as_str().unwrap_or("").trim().to_string();
    let size = jint(b, "size");
    if url.is_empty() || key.is_empty() || size <= 0 {
        return json_resp(&json!({"error": "url, key, size kerak"}), 400);
    }
    let name = b["epizod_name"].as_str().unwrap_or("").to_string();
    let ex = turso_exec(env,
        "SELECT epizod_id FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_number=? ORDER BY epizod_id DESC LIMIT 1",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(no)]).await?;
    if let Some(row) = first_row(&ex) {
        let eid = jint(&row, "epizod_id");
        let n = q.trim_end_matches('p');
        let sql = format!("UPDATE epizod_db SET url_{q}=?, size_{q}=?, key_{q}=?, q{n}_vd_chunks=0, q{n}_vd_ids='', q{n}_vd_msgs='' WHERE anime_id=? AND season_id=? AND epizod_id=?");
        turso_exec(env, &sql, vec![TursoArg::text(&url), TursoArg::int(size), TursoArg::text(&key),
            TursoArg::int(a), TursoArg::int(s), TursoArg::int(eid)]).await?;
        return ok(json!({"ok": true, "epizod_id": eid, "updated": true, "quality": q, "size": size}));
    }
    let eid = no;
    let mut cols: Vec<String> = vec!["anime_id".into(), "season_id".into(), "epizod_id".into(),
        "epizod_number".into(), "epizod_name".into(), format!("url_{q}"), format!("size_{q}"),
        format!("key_{q}"), "created_at".into()];
    let mut args = vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(eid), TursoArg::int(no),
        TursoArg::text(&name), TursoArg::text(&url), TursoArg::int(size), TursoArg::text(&key),
        TursoArg::int(now_ms())];
    for i in 1..=INTRO_SLOTS {
        let v = b.get(format!("intro_{i}")).and_then(|x| x.as_str()).unwrap_or("").to_string();
        cols.push(format!("intro_{i}"));
        args.push(TursoArg::text(&v));
    }
    let ph = vec!["?"; cols.len()].join(",");
    let sql = format!("INSERT INTO epizod_db ({}) VALUES ({})", cols.join(","), ph);
    turso_exec(env, &sql, args).await?;
    ok(json!({"ok": true, "epizod_id": eid, "created": true, "quality": q, "size": size}))
}

/// Qism yozuvlarini BAZADAN o'chirish: `{act:"epdel", anime_id, season_id}`.
///
/// `epizod_db` qatorlari va ularning `vd` saqlovchi (`vd_queue`) yozuvlari o'chadi.
/// Anime va bo'lim kartasi (poster, janr, tarjimon) QOLADI — qismlarni qaytadan
/// yuklash (kodlash) uchun ishlatiladi. `delseason` dan farqi: bo'lim saqlanadi.
async fn epdel(env: &Env, b: &Value) -> Result<Response> {
    let (a, s) = (jint(b, "anime_id"), jint(b, "season_id"));
    if a <= 0 || s <= 0 {
        return json_resp(&json!({"error": "anime_id, season_id kerak"}), 400);
    }
    let ex = turso_exec(env,
        "SELECT url_360p, url_480p, url_720p, url_1080p FROM epizod_db WHERE anime_id=? AND season_id=? LIMIT 500",
        vec![TursoArg::int(a), TursoArg::int(s)]).await?;
    let cols = ex["cols"].as_array().cloned().unwrap_or_default();
    let rows = ex["rows"].as_array().cloned().unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    for r in &rows {
        let row = r.as_array().cloned().unwrap_or_default();
        let o = row_to_obj(&cols, &row);
        for k in ["url_360p", "url_480p", "url_720p", "url_1080p"] {
            let v = o[k].as_str().unwrap_or("").trim().to_string();
            if !v.is_empty() {
                names.push(v);
            }
        }
    }
    if !names.is_empty() {
        let marks = vec!["?"; names.len()].join(",");
        let sql = format!("DELETE FROM vd_queue WHERE name IN ({marks})");
        turso_exec(env, &sql, names.iter().map(|x| TursoArg::text(x)).collect()).await?;
    }
    turso_exec(env, "DELETE FROM epizod_db WHERE anime_id=? AND season_id=?",
        vec![TursoArg::int(a), TursoArg::int(s)]).await?;
    ok(json!({"ok": true, "anime_id": a, "season_id": s,
              "episodes": rows.len(), "vd_files": names.len()}))
}

async fn delseason(env: &Env, b: &Value) -> Result<Response> {
    let (a, s) = (jint(b, "anime_id"), jint(b, "season_id"));
    if a <= 0 || s <= 0 {
        return json_resp(&json!({"error": "anime_id, season_id kerak"}), 400);
    }
    let eps = turso_exec(env, "SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id=? AND season_id=? LIMIT 1",
        vec![TursoArg::int(a), TursoArg::int(s)]).await.ok()
        .and_then(|r| first_row(&r)).map(|o| jint(&o, "n")).unwrap_or(-1);
    let args = || vec![TursoArg::int(a), TursoArg::int(s)];
    let _ = turso_batch(env, &[
        ("DELETE FROM epizod_db WHERE anime_id=? AND season_id=?", args()),
        ("DELETE FROM season_janr WHERE anime_id=? AND season_id=?", args()),
        ("DELETE FROM season_voice WHERE anime_id=? AND season_id=?", args()),
        ("DELETE FROM watch_history_db WHERE anime_id=? AND season_id=?", args()),
        ("DELETE FROM favorites_db WHERE anime_id=? AND season_id=?", args()),
        ("DELETE FROM ratings_db WHERE anime_id=? AND season_id=?", args()),
        ("DELETE FROM season_db WHERE anime_id=? AND season_id=?", args()),
    ]).await;
    ok(json!({"ok": true, "anime_id": a, "season_id": s, "episodes": eps}))
}

/// UZ: ENCODE NAVBATIGA QO'YISH (agent): {act:"encq", targets:["5/1/11", ...]}.
/// Mavjud qismlar uchun encode_jobs yozuvi: queued_at navbat BOSHIGA
/// (MIN(queued_at) dan kichik, +1000ms ketma-ket) — FIFO tartib saqlanadi.
async fn encq(env: &Env, b: &Value) -> Result<Response> {
    // Cloudflare subrequest limiti (~50/invocation): har target uchun 2 so'rov
    // emas — guruhlab: 1 SELECT (epizod_id lar) + 1 turso_batch (hamma INSERT).
    let targets: Vec<String> = b["targets"].as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    if targets.is_empty() { return json_resp(&json!({"error": "targets kerak"}), 400); }
    let mut groups: std::collections::BTreeMap<(i64, i64), Vec<i64>> = std::collections::BTreeMap::new();
    for t in &targets {
        let p: Vec<i64> = t.split('/').filter_map(|x| x.parse::<i64>().ok()).collect();
        if p.len() >= 3 { groups.entry((p[0], p[1])).or_default().push(p[2]); }
    }
    if groups.is_empty() { return json_resp(&json!({"error": "targets 'a/s/n' ko'rinishida kerak"}), 400); }
    let dm = match turso_exec(env, "SELECT COALESCE(MIN(queued_at),0) AS m FROM encode_jobs WHERE state IN ('queued','running') LIMIT 1", vec![]).await {
        Ok(r) => r,
        Err(e) => return json_resp(&json!({"error": e.to_string()}), 500),
    };
    let minq = rows_of(&dm).first().and_then(|r| r.get("m").and_then(|v| v.as_i64())).unwrap_or(0);
    let total: i64 = groups.values().map(|v| v.len() as i64).sum();
    let mut q = if minq > 0 { minq - 1000 * total - (now_ms() % 899) - 1 } else { now_ms() };
    let mut queued: Vec<String> = Vec::new();
    for ((a, s), nums) in &groups {
        let mut nums = nums.clone();
        nums.sort();
        nums.dedup();
        let inlist = nums.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",");
        let sel = format!("SELECT epizod_id, epizod_number, COALESCE(origin_video,'') AS ov, \
                           (COALESCE(url_360p,'')<>'') AS q360, (COALESCE(url_480p,'')<>'') AS q480, \
                           (COALESCE(url_720p,'')<>'') AS q720, (COALESCE(url_1080p,'')<>'') AS q1080 \
                           FROM epizod_db WHERE anime_id={a} AND season_id={s} AND epizod_number IN ({inlist}) LIMIT 500");
        let r = match turso_exec(env, &sel, vec![]).await {
            Ok(r) => r,
            Err(e) => return json_resp(&json!({"error": e.to_string()}), 500),
        };
        // UZ: faqat ASL VIDEOSI BOR qismlar navbatga qo'yiladi (origin yo'q — kodlash iloji
        // yo'q, bo'sh originli qator "asl video topilmadi" xatosida aylanardi).
        let mut ids: Vec<(i64, i64, String, String)> = Vec::new();
        for row in rows_of(&r) {
            let (n, id) = (jint(&row, "epizod_number"), jint(&row, "epizod_id"));
            let ov = row["ov"].as_str().unwrap_or("").to_string();
            if id <= 0 || ov.is_empty() { continue; }
            let mut done: Vec<&str> = Vec::new();
            for (flag, name) in [("q360", "360p"), ("q480", "480p"), ("q720", "720p"), ("q1080", "1080p")] {
                if row[flag].as_i64() == Some(1) { done.push(name); }
            }
            let done = if done.is_empty() { String::new() } else { format!(",{},", done.join(",")) };
            ids.push((n, id, ov, done));
        }
        ids.sort_by(|x, y| x.0.cmp(&y.0));
        let stmts: Vec<(&str, Vec<TursoArg>)> = ids.iter().map(|(_, id, ov, done)| {
            let sql = "INSERT INTO encode_jobs (anime_id,season_id,epizod_id,origin,queued_at,state,done,runner,lease_until,attempts,error,origin_key)\
                       VALUES (?,?,?,?,?,'queued',?,'',0,0,'','')\
                       ON CONFLICT(anime_id,season_id,epizod_id) DO UPDATE SET queued_at=excluded.queued_at, state='queued', attempts=0, error=''";
            let args = vec![TursoArg::int(*a), TursoArg::int(*s), TursoArg::int(*id), TursoArg::text(ov), TursoArg::int(q), TursoArg::text(done)];
            q += 1000;
            (sql, args)
        }).collect();
        for (n, _, _, _) in &ids { queued.push(format!("{a}/{s}/{n}")); }
        if let Err(e) = turso_batch(env, &stmts).await {
            return json_resp(&json!({"error": e.to_string()}), 500);
        }
    }
    let skipped: Vec<String> = targets.iter().filter(|t| !queued.contains(t)).cloned().collect();
    ok(json!({"ok": true, "queued": queued.len(), "skipped": skipped}))
}

/// Fayllar kanaliga qo'yilgan videoni qismning ASL VIDEOSI sifatida ro'yxatga olib,
/// kodlash navbati BOSHIGA qo'yadi (masalan, foydalanuvchi asosiy akkaunti bilan
/// to'g'ri videoni kanalga qo'ygan bo'lsa). {target: "a/s/n", msg_id, height?, name?}.
async fn orireg(env: &Env, b: &Value) -> Result<Response> {
    let target = b["target"].as_str().unwrap_or("").trim().to_string();
    let p: Vec<i64> = target.split('/').filter_map(|x| x.parse().ok()).collect();
    if p.len() < 3 {
        return json_resp(&json!({"error": "target 'a/s/n' kerak"}), 400);
    }
    let (a, s, n) = (p[0], p[1], p[2]);
    let msg = jint(b, "msg_id");
    if msg <= 0 {
        return json_resp(&json!({"error": "msg_id kerak"}), 400);
    }
    let height = jint(b, "height").max(0);
    let er = turso_exec(env,
        "SELECT epizod_id FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_number=? LIMIT 1",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(n)]).await?;
    let Some(e) = first_row(&er) else { return err404("qism topilmadi") };
    let e = jint(&e, "epizod_id");
    let name = b["name"].as_str().unwrap_or("").trim().to_string();
    let name = if name.is_empty() { format!("orig_user_{a}_{s}_{n}_{}.mp4", now_ms()) } else { name.to_string() };
    let mut stmts: Vec<(&str, Vec<TursoArg>)> = vec![
        ("INSERT INTO tg_files (file_name, msg_id, file_key) VALUES (?, ?, '')\
          ON CONFLICT(file_name) DO UPDATE SET msg_id=excluded.msg_id",
         vec![TursoArg::text(&name), TursoArg::int(msg)]),
        ("UPDATE epizod_db SET origin_video=?, origin_key='', origin_size=0, origin_height=?,\
          collage_file_id='', collage_msg=0, collage_key='' WHERE anime_id=? AND season_id=? AND epizod_id=?",
         vec![TursoArg::text(&name), TursoArg::int(height), TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]),
        ("DELETE FROM encode_q WHERE anime_id=? AND season_id=? AND epizod_id=?",
         vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e)]),
    ];
    let dm = turso_exec(env, "SELECT COALESCE(MIN(queued_at),0) AS m FROM encode_jobs WHERE state IN ('queued','running') LIMIT 1", vec![]).await?;
    let minq = rows_of(&dm).first().and_then(|r| r.get("m").and_then(|v| v.as_i64())).unwrap_or(0);
    let q = if minq > 0 { minq - 1000 - (now_ms() % 899) - 1 } else { now_ms() };
    stmts.push(("INSERT INTO encode_jobs (anime_id,season_id,epizod_id,origin,queued_at,state,done,runner,lease_until,attempts,error,origin_key)\
                 VALUES (?,?,?,?,?,'queued','','',0,0,'','')\
                 ON CONFLICT(anime_id,season_id,epizod_id) DO UPDATE SET origin=excluded.origin, queued_at=excluded.queued_at,\
                   state='queued', done='', runner='', lease_until=0, attempts=0, error=''",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(e), TursoArg::text(&name), TursoArg::int(q)]));
    if let Err(e2) = turso_batch(env, &stmts).await {
        return json_resp(&json!({"error": e2.to_string()}), 500);
    }
    let _ = crate::encode_kick(env).await;
    ok(json!({"ok": true, "target": target, "origin": name, "msg_id": msg, "height": height}))
}

async fn sqlq(env: &Env, b: &Value) -> Result<Response> {
    let q = b["q"].as_str().unwrap_or("").trim().to_string();
    let ql = q.to_ascii_lowercase();
    if !(ql.starts_with("select") || ql.starts_with("update")) {
        return json_resp(&json!({"error": "faqat SELECT yoki UPDATE"}), 400);
    }
    if [";", "--", "/*"].iter().any(|s| q.contains(s)) {
        return json_resp(&json!({"error": "ko'p bayonotlar taqiqlangan"}), 400);
    }
    if ql.starts_with("select") && !ql.contains("limit") {
        return json_resp(&json!({"error": "SELECT LIMIT bilan kerak"}), 400);
    }
    // UZ: xato xabari javob bo'lishi kerak — aks holda 500 "Internal Server Error"
    //     plain body bilan keladi va asl sabab (SQLERRM) yashirinib qoladi.
    let r = match turso_exec(env, &q, vec![]).await {
        Ok(r) => r,
        Err(e) => return json_resp(&json!({"ok": false, "error": e.to_string()}), 500),
    };
    if ql.starts_with("select") {
        ok(json!({"ok": true, "rows": rows_of(&r)}))
    } else {
        ok(json!({"ok": true}))
    }
}

/// Diapazonni tozalash (agent): {anime, season, from, to, limit?} — purge::run_range.
/// Bazadan o'chiradi va kanal fayllarini tozalash navbatiga beradi.
/// Bo'limning ovoz guruhi (`season_voice`) — yo'q bo'lsa 0.
async fn gid_of(env: &Env, aid: i64, sid: i64) -> i64 {
    turso_exec(env, "SELECT gid FROM season_voice WHERE anime_id=? AND season_id=? LIMIT 1",
        vec![TursoArg::int(aid), TursoArg::int(sid)]).await.ok()
        .and_then(|r| first_row(&r))
        .map(|o| jint(&o, "gid"))
        .unwrap_or(0)
}

/// Ovoz guruhi: ikkita BO'LIMNI bog'lash.
///
/// `{act:"link", anime_id, season_id, twin_anime_id, twin_season_id}`
///
/// Guruh bo'lmasa yangi `gid` ochiladi; ikkalasi turli guruhda bo'lsa — guruhlar
/// birlashadi. Ikkala bo'lim `season_db` da mavjud bo'lishi shart (xato ID bilan
/// o'lik havola qolmasin). QISMLAR bog'lanmaydi: ular `epizod_number` bo'yicha
/// o'zi moslashadi.
async fn link(env: &Env, b: &Value) -> Result<Response> {
    let (a, s) = (jint(b, "anime_id"), jint(b, "season_id"));
    let (ta, ts) = (jint(b, "twin_anime_id"), jint(b, "twin_season_id"));
    if a <= 0 || s <= 0 || ta <= 0 || ts <= 0 {
        return json_resp(&json!({"error": "anime_id, season_id, twin_anime_id, twin_season_id kerak"}), 400);
    }
    if a == ta && s == ts { return json_resp(&json!({"error": "bir xil bo'lim"}), 400); }
    let ex = turso_exec(env,
        "SELECT anime_id, season_id FROM season_db WHERE (anime_id=? AND season_id=?) OR (anime_id=? AND season_id=?) LIMIT 2",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(ta), TursoArg::int(ts)]).await?;
    if rows_of(&ex).len() < 2 { return err404("Bo'lim topilmadi"); }
    let (g1, g2) = (gid_of(env, a, s).await, gid_of(env, ta, ts).await);
    let gid = if g1 > 0 && g2 > 0 && g1 != g2 {
        // Ikki guruh birlashadi: ikkinchisining a'zolari birinchisiga ko'chadi.
        let _ = turso_exec(env, "UPDATE season_voice SET gid=? WHERE gid=?",
            vec![TursoArg::int(g1), TursoArg::int(g2)]).await;
        g1
    } else if g1 > 0 {
        g1
    } else if g2 > 0 {
        g2
    } else {
        turso_exec(env, "SELECT COALESCE(MAX(gid),0)+1 AS g FROM season_voice LIMIT 1", vec![]).await.ok()
            .and_then(|r| first_row(&r))
            .map(|o| jint(&o, "g"))
            .unwrap_or(1)
    };
    let _ = turso_batch(env, &[
        ("INSERT OR REPLACE INTO season_voice (gid, anime_id, season_id) VALUES (?,?,?)",
         vec![TursoArg::int(gid), TursoArg::int(a), TursoArg::int(s)]),
        ("INSERT OR REPLACE INTO season_voice (gid, anime_id, season_id) VALUES (?,?,?)",
         vec![TursoArg::int(gid), TursoArg::int(ta), TursoArg::int(ts)]),
    ]).await;
    ok(json!({"ok": true, "gid": gid}))
}

/// Ovoz guruhidan bo'limni chiqarish: `{act:"unlink", twin_anime_id, twin_season_id}`.
/// Guruhda bitta a'zo qolsa — guruh ham o'chadi (yolg'iz guruh ma'nosiz).
async fn unlink(env: &Env, b: &Value) -> Result<Response> {
    let (ta, ts) = (jint(b, "twin_anime_id"), jint(b, "twin_season_id"));
    if ta <= 0 || ts <= 0 {
        return json_resp(&json!({"error": "twin_anime_id, twin_season_id kerak"}), 400);
    }
    let _ = turso_exec(env, "DELETE FROM season_voice WHERE anime_id=? AND season_id=?",
        vec![TursoArg::int(ta), TursoArg::int(ts)]).await;
    let _ = turso_exec(env,
        "DELETE FROM season_voice WHERE gid IN (SELECT gid FROM season_voice GROUP BY gid HAVING COUNT(*) < 2)",
        vec![]).await;
    ok(json!({"ok": true}))
}

/// Diagnostika: bo'limning ovoz guruhi va qismlarga qo'shilgan `voices` — ilova oladigan
/// ko'rinishning AYNAN o'zi. `{act:"voices", anime_id, season_id}`
async fn voices_probe(env: &Env, b: &Value) -> Result<Response> {
    let (a, s) = (jint(b, "anime_id"), jint(b, "season_id"));
    if a <= 0 || s <= 0 {
        return json_resp(&json!({"error": "anime_id, season_id kerak"}), 400);
    }
    let group = season_group(env, a, s).await;
    let res = turso_exec(env, "SELECT * FROM epizod_db WHERE anime_id=? AND season_id=? ORDER BY epizod_number ASC",
        vec![TursoArg::int(a), TursoArg::int(s)]).await?;
    let cols = res["cols"].as_array().cloned().unwrap_or_default();
    let rows = res["rows"].as_array().cloned().unwrap_or_default();
    let mut items: Vec<Value> = rows.iter()
        .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![])))
        .filter(episode_ready)
        .map(hide_keys)
        .collect();
    attach_voices(env, "", a, s, &mut items).await;
    ok(json!({"group": group, "episodes": items}))
}

async fn purge_run(env: &Env, b: &Value) -> Result<Response> {    let (a, s, lo, hi) = (jint(b, "anime"), jint(b, "season"), jint(b, "from"), jint(b, "to"));
    if a <= 0 || s <= 0 || lo <= 0 || hi < lo {
        return json_resp(&json!({"error": "anime/season/from/to kerak (to>=from)"}), 400);
    }
    let limit = jint(b, "limit").clamp(1, 20);
    let n = purge::run_range(env, a, s, lo, hi, limit).await;
    ok(json!({"ok": true, "deleted": n}))
}

/// `tg_files` yozuvlari (agent, faqat o'qish): {like: "%Naruto%", limit?} —
/// kanal xabar raqamlari sessiya bilan tozalash uchun.
async fn tgfiles(env: &Env, b: &Value) -> Result<Response> {
    let like = b["like"].as_str().unwrap_or("").trim().to_string();
    if like.is_empty() { return json_resp(&json!({"error": "like kerak"}), 400); }
    let lim = jint(b, "limit").clamp(1, 1000);
    let r = turso_exec(env,
        "SELECT file_name, msg_id FROM tg_files WHERE file_name LIKE ?1 LIMIT ?2",
        vec![TursoArg::text(&like), TursoArg::int(lim)]).await?;
    let rows: Vec<Value> = rows_of(&r).iter().map(|x| json!({
        "file_name": x["file_name"].as_str().unwrap_or(""),
        "msg_id": jint(x, "msg_id"),
    })).collect();
    ok(json!({"ok": true, "channel": tg_channel_id(env), "rows": rows}))
}

/// Navbat yozuvlarini ko'rish (agent, faqat o'qish): {like: "9/5/%" | "%Naruto%", limit?}.
async fn jobs_q(env: &Env, b: &Value) -> Result<Response> {
    let like = b["like"].as_str().unwrap_or("").trim().to_string();
    if like.is_empty() { return json_resp(&json!({"error": "like kerak"}), 400); }
    let lim = jint(b, "limit").clamp(1, 200);
    let r = turso_exec(env,
        "SELECT id, target, state, caption, url FROM anibla_jobs WHERE target LIKE ?1 OR caption LIKE ?1 ORDER BY id DESC LIMIT ?2",
        vec![TursoArg::text(&like), TursoArg::int(lim)]).await?;
    let rows: Vec<Value> = rows_of(&r).iter().map(|x| json!({
        "id": jint(x, "id"),
        "target": x["target"].as_str().unwrap_or(""),
        "state": x["state"].as_str().unwrap_or(""),
        "caption": x["caption"].as_str().unwrap_or("").chars().take(60).collect::<String>(),
        "url": x["url"].as_str().unwrap_or("").chars().take(70).collect::<String>(),
    })).collect();
    ok(json!({"ok": true, "rows": rows}))
}

/// Navbatdan olib tashlash (agent): {targets: ["a/s/n", ...]} yoki {like: "9/5/%"} yoki {ids: [..]}.
/// Faqat 'queued' yozuvlar o'chiriladi; 'running'lar tegmaydi (hisobotda ko'rsatiladi).
async fn unqueue(env: &Env, b: &Value) -> Result<Response> {
    let mut deleted: Vec<String> = vec![];
    let mut running: Vec<String> = vec![];
    let targets: Vec<String> = b["targets"].as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
             .filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let like = b["like"].as_str().unwrap_or("").trim().to_string();
    if !like.is_empty() {
        if let Ok(r) = turso_exec(env,
            "DELETE FROM anibla_jobs WHERE (target LIKE ?1 OR caption LIKE ?1) AND state='queued' RETURNING target",
            vec![TursoArg::text(&like)]).await {
            for x in rows_of(&r) {
                deleted.push(x["target"].as_str().unwrap_or("").to_string());
            }
        }
        if let Ok(r) = turso_exec(env,
            "SELECT target FROM anibla_jobs WHERE (target LIKE ?1 OR caption LIKE ?1) AND state='running' LIMIT 50",
            vec![TursoArg::text(&like)]).await {
            for x in rows_of(&r) {
                running.push(x["target"].as_str().unwrap_or("").to_string());
            }
        }
        return ok(json!({"ok": true, "deleted_targets": deleted, "running_left": running}));
    }
    let ids: Vec<i64> = b["ids"].as_array()
        .map(|a| a.iter().filter_map(|v| v.as_i64()).collect())
        .unwrap_or_default();
    for id in &ids {
        if let Ok(r) = turso_exec(env,
            "DELETE FROM anibla_jobs WHERE id=? AND state='queued' RETURNING target",
            vec![TursoArg::int(*id)]).await {
            if let Some(x) = first_row(&r) {
                deleted.push(x["target"].as_str().unwrap_or("").to_string());
            }
        }
    }
    for t in &targets {
        if let Ok(r) = turso_exec(env,
            "DELETE FROM anibla_jobs WHERE target=? AND state='queued' RETURNING id",
            vec![TursoArg::text(t)]).await {
            let n = r["rows"].as_array().map(|x| x.len()).unwrap_or(0);
            if n > 0 { deleted.push(t.clone()); }
        }
        if let Ok(r) = turso_exec(env,
            "SELECT id FROM anibla_jobs WHERE target=? AND state='running' LIMIT 1",
            vec![TursoArg::text(t)]).await {
            if first_row(&r).is_some() { running.push(t.clone()); }
        }
    }
    ok(json!({"ok": true, "deleted_targets": deleted, "running_left": running}))
}

/// Navbat holati: yuklash (`anibla_jobs`) va kodlash (`encode_jobs`) — agent kuzatuvi uchun.
async fn status(env: &Env) -> Result<Response> {
    let anib = turso_exec(env,
        "SELECT id, caption, state, error, attempts, queued_at FROM anibla_jobs ORDER BY queued_at DESC LIMIT 25",
        vec![]).await.unwrap_or_default();
    let enc = turso_exec(env,
        "SELECT anime_id, season_id, epizod_id, state, done, error, attempts, queued_at FROM encode_jobs ORDER BY queued_at DESC LIMIT 25",
        vec![]).await.unwrap_or_default();
    let obj = |res: &Value| {
        let cols = res["cols"].as_array().cloned().unwrap_or_default();
        res["rows"].as_array().cloned().unwrap_or_default().iter()
            .map(|r| row_to_obj(&cols, r.as_array().unwrap_or(&vec![]))).collect::<Vec<_>>()
    };
    ok(json!({"anibla": obj(&anib), "encode": obj(&enc)}))
}

/// FAQAT O'QIYDIGAN diagnostika: anime bo'yicha qismlar holati —
/// qaysi sifatlar bor (360/480/720/1080), kadrlar (collage) bor-yo'qligi,
/// va kadrlar navbatidagi xatolar. Hech narsani o'zgartirmaydi.
async fn epstat(env: &Env, b: &Value) -> Result<Response> {
    let aid = jint(b, "anime_id");
    if aid <= 0 { return json_resp(&json!({"error": "anime_id kerak"}), 400); }
    let eps = turso_exec(env,
        "SELECT epizod_id, epizod_number, season_id,
                (COALESCE(url_360p,'')<>'') AS q360,
                (COALESCE(url_480p,'')<>'') AS q480,
                (COALESCE(url_720p,'')<>'') AS q720,
                (COALESCE(url_1080p,'')<>'') AS q1080,
                (COALESCE(collage_file_id,'')<>'') AS kadr
           FROM epizod_db WHERE anime_id=? ORDER BY epizod_number",
        vec![TursoArg::int(aid)]).await?;
    let rows: Vec<Value> = rows_of(&eps).iter().map(|r| json!({
        "n": jint(r, "epizod_number"),
        "id": jint(r, "epizod_id"),
        "s": jint(r, "season_id"),
        "q": [jint(r, "q360"), jint(r, "q480"), jint(r, "q720"), jint(r, "q1080")],
        "kadr": jint(r, "kadr"),
    })).collect();
    // Kadrlar navbatidagi yozuvlar (xatolar bilan).
    let fq = turso_exec(env,
        "SELECT f.epizod_id, f.attempts, f.error, f.lease_until
           FROM frames_q f JOIN epizod_db e ON e.anime_id=? AND e.epizod_id=f.epizod_id
          ORDER BY f.epizod_id LIMIT 400",
        vec![TursoArg::int(aid)]).await?;
    let frames: Vec<Value> = rows_of(&fq).iter().map(|r| json!({
        "epizod_id": jint(r, "epizod_id"),
        "attempts": jint(r, "attempts"),
        "error": r["error"].as_str().unwrap_or(""),
        "lease_until": jint(r, "lease_until"),
    })).collect();
    ok(json!({"anime_id": aid, "qismlar": rows, "frames_q": frames}))
}

/// Qism videosining XOM ro'yxati (faqat o'qiydi): `quality`, `url`, `group`,
/// `size` va boshqa maydonlar — masalan obunadagi `fast` belgisi bor-yo'qligi.
/// AniPeak qismining XOM ma'lumoti: `{act:"peak_ep", uuid}` — intro vaqtlari shu yerda.
/// Serialning to'liq ma'lumoti: `{act:"peak_series", uuid}` (janrlar, studiya, turi, synopsis).
async fn peak_series(env: &Env, b: &Value) -> Result<Response> {
    let uuid = b["uuid"].as_str().unwrap_or("").trim().to_string();
    if uuid.is_empty() { return json_resp(&json!({"error": "uuid kerak"}), 400); }
    match anipeak::series_raw(env, &uuid).await {
        Ok(d) => ok(json!({"ok": true, "data": d})),
        Err(e) => json_resp(&json!({"error": e}), 502),
    }
}

async fn peak_ep(env: &Env, b: &Value) -> Result<Response> {
    let uuid = b["uuid"].as_str().unwrap_or("").trim().to_string();
    if uuid.is_empty() { return json_resp(&json!({"error": "uuid kerak"}), 400); }
    match anipeak::episode_raw(env, &uuid).await {
        Ok(v) => ok(json!({"data": v})),
        Err(e) => json_resp(&json!({"error": e}), 502),
    }
}

async fn peak_video(env: &Env, b: &Value) -> Result<Response> {
    let uuid = b["uuid"].as_str().unwrap_or("").trim();
    if uuid.is_empty() { return json_resp(&json!({"error": "uuid kerak"}), 400); }
    match anipeak::videos_raw(env, uuid).await {
        Ok(v) => ok(json!({"videos": v})),
        Err(e) => json_resp(&json!({"error": e}), 502),
    }
}

// ── BO'LIM VA QISMLARNI TOZALASH (agent, bir martalik) ──
//
// UZ: {"act":"wipe","confirm":"WIPE","r2limit"?} — ANIMELAR (nom, poster) TEGILMAYDI.
//     O'chadiganlar: barcha bo'limlar, qismlar, sifat fayllari, asl videolar, kollajlar,
//     kadrlar, kodlash navbatlari, tomosha tarixi, sevimlilar, reytinglar, izohlar va
//     shularning kanal fayllari. Hisoblar, sozlamalar, support chat, to'plamlar SAQLANADI.
//     Kanal xabar ro'yxati javobda qaytadi — asosiy Telegram hisobi (sessiya workflow'i,
//     `tool/partdel/wipe.py`) ularni o'chiradi (Bot API eski xabarni o'chira olmaydi).
//     Reja `app_config.wipe_plan` da ham saqlanadi: baza o'chgach ham qayta so'ralsa
//     xuddi shu ro'yxat qaytadi (workflow o'chirishni davom ettiradi), "clear":"plan"
//     bilan o'chiriladi. R2 bosqichi bir necha chaqiruvda ketma-ket tozalanadi
//     ("phase":"r2", "left">0 bo'lsa qayta chaqirish kerak).
// EN: one-shot agent wipe of seasons/episodes and every related file (anime entries and
//     their posters untouched); returns the channel-message delete plan for the session workflow.

/// `mapwipe` — faqat FAYL XARITALARINI tozalash (kanal fayllari egasida qoladi):
/// asl video manbalari, bo'laklar, R2 ro'yxati, VD navbati. Anime/chat/avatar tegilmaydi.
async fn mapwipe(env: &Env, b: &Value) -> Result<Response> {
    if b["confirm"].as_str() != Some("WIPE") {
        return json_resp(&json!({"error": "tasdiqlash kerak: {\"confirm\":\"WIPE\"}"}), 400);
    }
    let mut failed: Vec<String> = Vec::new();
    for (t, sql) in [
        ("origin_src", "DELETE FROM origin_src"),
        ("bot_parts", "DELETE FROM bot_parts"),
        ("tg_files", "DELETE FROM tg_files"),
        ("r2_files", "DELETE FROM r2_files"),
        ("vd_queue", "DELETE FROM vd_queue"),
        ("vd_mig", "DELETE FROM vd_mig"),
    ] {
        if let Err(e) = turso_exec(env, sql, vec![]).await {
            failed.push(format!("{t}: {e}"));
        }
    }
    let rem = turso_exec(env,
        "SELECT (SELECT COUNT(*) FROM origin_src) AS a, (SELECT COUNT(*) FROM bot_parts) AS b, \
                (SELECT COUNT(*) FROM tg_files) AS c, (SELECT COUNT(*) FROM r2_files) AS d, \
                (SELECT COUNT(*) FROM vd_queue) AS e", vec![]).await
        .ok().and_then(|r| first_row(&r)).unwrap_or(json!({}));
    ok(json!({"ok": true, "failed": failed, "remaining": rem}))
}

async fn wipe(env: &Env, b: &Value) -> Result<Response> {
    if b["confirm"].as_str() != Some("WIPE") {
        return json_resp(&json!({"error": "tasdiqlash kerak: {\"confirm\":\"WIPE\"}"}), 400);
    }
    let WC: &str = vd::WIPE_CONTENT_SQL;
    let dbonly = b["dbonly"].as_bool() == Some(true);
    // Reja bo'shatish (workflow o'chirishni tugatgach chaqiradi). dbonly bilan: avval
    // qolgan SQL o'chirishlari qayta uriniladi (to'liq byudjet), keyin reja bo'shatiladi.
    if b["clear"].as_str() == Some("plan") && !dbonly {
        config_put(env, "wipe_plan", "").await;
        return ok(json!({"ok": true, "cleared": true}));
    }
    // FILES rejimi: kanalda fayli bor HAMMA narsa bazadan tozalanadi — support chat
    // (xabarlar), profil rasmlari (avatarlar), anime va tarjimon rasmlari, to'plamlar
    // (emoji/stiker), emoji shrifti. Kanal fayllari egasi tomonidan QO'LDA tozalanadi —
    // shuning uchun kanal rejasi yig'ilmaydi, faqat baza tozalanadi.
    if b["files"].as_bool() == Some(true) {
        let mut failed = 0usize;
        let mut failed_sqls: Vec<String> = Vec::new();
        let stmts: Vec<(&str, Vec<TursoArg>)> = vec![
            ("DELETE FROM tg_files", vec![]),
            ("DELETE FROM vd_queue", vec![]),
            ("DELETE FROM vd_mig", vec![]),
            ("DELETE FROM r2_files", vec![]),
            ("DELETE FROM bot_parts", vec![]),
            ("DELETE FROM frames_q", vec![]),
            ("DELETE FROM chat_messages", vec![]),
            ("DELETE FROM chat_threads", vec![]),
            ("DELETE FROM pack_db", vec![]),
            ("DELETE FROM pack_ops", vec![]),
            ("DELETE FROM pack_subs", vec![]),
            ("UPDATE users_db SET avatar_file=''", vec![]),
            ("UPDATE anime_db SET photo_url=''", vec![]),
            ("UPDATE anime_db SET photo_vd_msgs=''", vec![]),
            ("UPDATE translator_db SET photo_url=''", vec![]),
            ("DELETE FROM app_config WHERE cfg_key LIKE 'emoji_font%'", vec![]),
            ("DELETE FROM app_config WHERE cfg_key='wipe_plan'", vec![]),
        ];
        for (sql, args) in &stmts {
            if let Err(e) = turso_exec(env, sql, args.clone()).await {
                failed += 1;
                if failed_sqls.len() < 30 {
                    failed_sqls.push(format!("{} -> {}", sql.chars().take(80).collect::<String>(), e));
                }
            }
        }
        let remaining = turso_exec(env,
            "SELECT (SELECT COUNT(*) FROM tg_files) AS tg_files, (SELECT COUNT(*) FROM vd_queue) AS vd_files, \
                    (SELECT COUNT(*) FROM chat_messages) AS chat_msgs, (SELECT COUNT(*) FROM pack_db) AS packs, \
                    (SELECT COUNT(*) FROM anime_db WHERE photo_url<>'') AS anime_photos, \
                    (SELECT COUNT(*) FROM users_db WHERE avatar_file<>'') AS avatars", vec![]).await
            .ok().and_then(|r| first_row(&r)).unwrap_or(json!({}));
        return ok(json!({"ok": true, "phase": "files", "failed": failed,
                         "failed_sqls": failed_sqls, "remaining": remaining}));
    }
    let _ = vd::ensure(env).await;
    // Saqlangan reja: baza o'chach bo'lsa ham workflow xuddi shu ro'yxat bilan ishlayveradi.
    let stored = if dbonly { None } else {
        config_get(env, "wipe_plan").await.filter(|v| !v.trim().is_empty())
            .and_then(|p| serde_json::from_str::<Value>(p.trim()).ok())
            .filter(|v| v.get("phase").and_then(|x| x.as_str()) == Some("done"))
    };
    // 1) R2 bosqichi: kontent fayllarining R2 bo'laklari (har chaqiruvda bir qism).
    let r2limit = jint(b, "r2limit").clamp(1, 40);
    let _ = vd::wipe_r2_batch(env, r2limit).await;
    if let Ok(res) = turso_exec(env, "SELECT file_name FROM r2_files LIMIT ?", vec![TursoArg::int(r2limit)]).await {
        for r in rows_of(&res) {
            if let Some(f) = r["file_name"].as_str() { r2::finish(env, f).await; }
        }
    }
    let left = turso_exec(env, &format!(
        "SELECT (SELECT COUNT(*) FROM vd_queue WHERE chunk_ids<>'' AND ({WC})) AS a, \
                (SELECT COUNT(*) FROM r2_files) AS b"), vec![]).await
        .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "a") + jint(&r, "b")).unwrap_or(0);
    if left > 0 {
        return ok(json!({"ok": true, "phase": "r2", "left": left}));
    }
    // 2) Kanal xabarlarini yig'ish: qayta ishga tushishda SAQLANGAN reja ishlatiladi
    //    (baza bo'shagach yangi yig'ish bo'sh qolardi).
    let (mut vd_msgs, mut st_msgs): (Vec<i64>, Vec<i64>) = if dbonly {
        (Vec::new(), Vec::new()) // faqat baza o'chirishlari — kanal rejasi tegilmaydi
    } else { match &stored {
        Some(p) => {
            let mut vd = Vec::new();
            let mut st = Vec::new();
            if let Some(chans) = p["channels"].as_array() {
                for (i, c) in chans.iter().enumerate() {
                    let out = if i == 0 { &mut vd } else { &mut st };
                    for x in c["m"].as_array().map(|a| a.iter().filter_map(|v| v.as_i64()).collect::<Vec<i64>>()).unwrap_or_default() {
                        out.push(x);
                    }
                }
            }
            (vd, st)
        }
        None => {
            let mut vd = Vec::new();
            let mut st = Vec::new();
            let mut push = |s: &str, out: &mut Vec<i64>| {
                for x in s.split(',').filter_map(|v| v.trim().parse::<i64>().ok()) { if x > 0 { out.push(x); } }
            };
            if let Ok(r) = turso_exec(env,
                "SELECT q360_vd_msgs,q480_vd_msgs,q720_vd_msgs,q1080_vd_msgs,collage_msg FROM epizod_db", vec![]).await {
                for row in rows_of(&r) {
                    for c in ["q360_vd_msgs", "q480_vd_msgs", "q720_vd_msgs", "q1080_vd_msgs"] {
                        push(row[c].as_str().unwrap_or(""), &mut vd);
                    }
                    let cm = jint(&row, "collage_msg");
                    if cm > 0 { st.push(cm); }
                }
            }
            // Bo'lim posterlari: ANIME posteri bilan bir xil nom BO'LSA o'chirmaymiz (animega tegmaymiz).
            let mut anime_photos: Vec<String> = Vec::new();
            if let Ok(r) = turso_exec(env, "SELECT photo_url FROM anime_db WHERE photo_url<>''", vec![]).await {
                for row in rows_of(&r) {
                    anime_photos.push(row["photo_url"].as_str().unwrap_or("").trim().to_string());
                }
            }
            let mut photos: Vec<String> = Vec::new();
            if let Ok(r) = turso_exec(env, "SELECT photo_url, photo_vd_msgs FROM season_db", vec![]).await {
                for row in rows_of(&r) {
                    push(row["photo_vd_msgs"].as_str().unwrap_or(""), &mut vd);
                    let p = row["photo_url"].as_str().unwrap_or("").trim().to_string();
                    if !p.is_empty() && !anime_photos.iter().any(|a| a == &p) { photos.push(p); }
                }
            }
            if let Ok(r) = turso_exec(env, &format!("SELECT msg_ids FROM vd_queue WHERE {WC}"), vec![]).await {
                for row in rows_of(&r) { push(row["msg_ids"].as_str().unwrap_or(""), &mut vd); }
            }
            // Bo'lim posterlari vd navbatida ham bo'lishi mumkin (rasmlar migratsiya qilingan).
            for ch in photos.chunks(50) {
                let ph = vec!["?"; ch.len()].join(",");
                let args: Vec<TursoArg> = ch.iter().map(|s| TursoArg::text(s)).collect();
                if let Ok(r) = turso_exec(env, &format!("SELECT msg_ids FROM vd_queue WHERE name IN ({ph})"), args).await {
                    for row in rows_of(&r) { push(row["msg_ids"].as_str().unwrap_or(""), &mut vd); }
                }
            }
            // Saqlash kanali: asl video/kollaj/kadrlar (Bot API qismlari — ALOHIDA kanal, partdel o'z supurishida o'chiradi).
            if let Ok(r) = turso_exec(env, &format!(
                "SELECT msg_id FROM tg_files WHERE msg_id>0 AND msg_id<{BOT_OFFSET} AND (file_name LIKE 'ep\\_%' ESCAPE '\\' \
                 OR file_name LIKE 'orig\\_%' ESCAPE '\\' OR file_name LIKE 'collage\\_%' ESCAPE '\\' OR file_name LIKE 'frame\\_%' ESCAPE '\\')"), vec![]).await {
                for row in rows_of(&r) { st.push(jint(&row, "msg_id")); }
            }
            (vd, st)
        }
        }
    };
    vd_msgs.sort_unstable(); vd_msgs.dedup();
    st_msgs.sort_unstable(); st_msgs.dedup();
    // 3) Bazani tozalash: har buyruq alohida; QAYTA ISHGA TUSHGANDA HAMMASI QAYTA URINILADI
    //    (o'chirish idempotent — bitmaydiganlari keyingi urinishda tugaydi).
    let counts = turso_exec(env, &format!(
        "SELECT (SELECT COUNT(*) FROM anime_db) AS animes, (SELECT COUNT(*) FROM season_db) AS seasons, \
                (SELECT COUNT(*) FROM epizod_db) AS episodes, (SELECT COUNT(*) FROM watch_history_db) AS history, \
                (SELECT COUNT(*) FROM vd_queue WHERE {WC}) AS vd_files, \
                (SELECT COUNT(*) FROM tg_files WHERE msg_id>0 AND msg_id<{BOT_OFFSET} AND (file_name LIKE 'ep\\_%' ESCAPE '\\' \
                 OR file_name LIKE 'orig\\_%' ESCAPE '\\' OR file_name LIKE 'collage\\_%' ESCAPE '\\' OR file_name LIKE 'frame\\_%' ESCAPE '\\')) AS tg_files"), vec![]).await
        .ok().and_then(|r| first_row(&r)).unwrap_or(json!({}));
    let mut photos: Vec<String> = Vec::new();
    if stored.is_none() {
        if let Ok(r) = turso_exec(env, "SELECT photo_url FROM season_db WHERE photo_url<>''", vec![]).await {
            for row in rows_of(&r) {
                let p = row["photo_url"].as_str().unwrap_or("").trim().to_string();
                if !p.is_empty() { photos.push(p); }
            }
        }
    }
    let mut stmts: Vec<(String, Vec<TursoArg>)> = vec![
        ("DELETE FROM season_db".into(), vec![]),
        ("DELETE FROM season_voice".into(), vec![]),
        ("DELETE FROM season_janr".into(), vec![]),
        ("DELETE FROM epizod_db".into(), vec![]),
        ("DELETE FROM watch_history_db".into(), vec![]),
        ("DELETE FROM favorites_db".into(), vec![]),
        ("DELETE FROM ratings_db".into(), vec![]),
        ("DELETE FROM comments_db".into(), vec![]),
        ("DELETE FROM comment_likes".into(), vec![]),
        ("DELETE FROM reports_db".into(), vec![]),
        ("DELETE FROM frames_q".into(), vec![]),
        ("DELETE FROM announced".into(), vec![]),
        ("DELETE FROM encode_jobs".into(), vec![]),
        ("DELETE FROM encode_q".into(), vec![]),
        ("DELETE FROM origin_src".into(), vec![]),
        ("DELETE FROM anibla_jobs".into(), vec![]),
        ("DELETE FROM cmp_jobs".into(), vec![]),
        ("DELETE FROM vd_mig".into(), vec![]),
        ("DELETE FROM sync_batches".into(), vec![]),
        ("DELETE FROM stats_hourly".into(), vec![]),
        ("DELETE FROM stats_daily".into(), vec![]),
        ("DELETE FROM async_jobs".into(), vec![]),
        ("DELETE FROM r2_files".into(), vec![]),
        ("DELETE FROM bot_parts".into(), vec![]),
        (format!("DELETE FROM vd_queue WHERE {WC}"), vec![]),
        ("DELETE FROM tg_files WHERE msg_id>=?".into(), vec![TursoArg::int(BOT_OFFSET)]),
        ("DELETE FROM tg_files WHERE file_name LIKE 'ep\\_%' ESCAPE '\\' OR file_name LIKE 'orig\\_%' ESCAPE '\\' \
          OR file_name LIKE 'collage\\_%' ESCAPE '\\' OR file_name LIKE 'frame\\_%' ESCAPE '\\'".into(), vec![]),
        // Kodlash diapazon belgilari — endi kerak emas.
        ("DELETE FROM app_config WHERE cfg_key IN ('ep_purge','ep_purge_q')".into(), vec![]),
    ];
    // Bo'lim posterlari tg_files/vd_queue yozuvlari (anime posteri nomiga teng bo'lmaganlar).
    if stored.is_none() {
        let anime_photos: Vec<String> = turso_exec(env, "SELECT photo_url FROM anime_db WHERE photo_url<>''", vec![]).await
            .ok().map(|r| rows_of(&r).iter().filter_map(|r| r["photo_url"].as_str().map(|s| s.trim().to_string())).collect())
            .unwrap_or_default();
        for ch in photos.chunks(50) {
            let keep: Vec<&String> = ch.iter().filter(|s| !anime_photos.iter().any(|a| a == *s)).collect();
            if keep.is_empty() { continue; }
            let ph = vec!["?"; keep.len()].join(",");
            let args: Vec<TursoArg> = keep.iter().map(|s| TursoArg::text(s)).collect();
            stmts.push((format!("DELETE FROM tg_files WHERE file_name IN ({ph})"), args.clone()));
            stmts.push((format!("DELETE FROM vd_queue WHERE name IN ({ph})"), args));
        }
    }
    let mut failed = 0usize;
    let mut failed_sqls: Vec<String> = Vec::new();
    for (sql, args) in &stmts {
        if let Err(e) = turso_exec(env, sql, args.clone()).await {
            failed += 1;
            if failed_sqls.len() < 30 {
                failed_sqls.push(format!("{} -> {}", sql.chars().take(90).collect::<String>(), e));
            }
        }
    }
    // Reja: saqlangan bo'lsa shu qaytadi, bo'lmasa yangi yig'ilgan saqlanadi.
    let mut plan = match &stored {
        Some(p) => {
            let mut p = p.clone();
            p["failed"] = json!(failed);
            p["stored"] = json!(true);
            if !failed_sqls.is_empty() { p["failed_sqls"] = json!(failed_sqls); }
            p
        }
        None => {
            let plan = json!({
                "ok": true, "phase": "done", "failed": failed, "stored": false,
                "channels": [
                    {"c": vd::vd_channel(env), "m": vd_msgs},
                    {"c": tg_channel_id(env), "m": st_msgs},
                ],
                "counts": counts,
            });
            let mut plan = plan;
            if !failed_sqls.is_empty() { plan["failed_sqls"] = json!(failed_sqls.clone()); }
            config_put(env, "wipe_plan", &plan.to_string()).await;
            plan
        }
    };
    if !failed_sqls.is_empty() { plan["failed_sqls"] = json!(failed_sqls); }
    if dbonly { plan["dbonly"] = json!(true); }
    if dbonly && b["clear"].as_str() == Some("plan") {
        config_put(env, "wipe_plan", "").await;
        plan["cleared"] = json!(true);
    }
    ok(plan)
}
