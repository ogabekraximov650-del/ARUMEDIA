// ══════════════════════════════════════════════════════════════
//  "📣 Post joylash" — ilovadagi mavjud qismni asosiy kanalga slaydshou post qilib joylash (kodlash boti)
// ══════════════════════════════════════════════════════════════
//
// UZ: "Ilova uchun" bilan bir xil yo'l: Tarjimon -> Anime -> Bo'lim -> Qism (pastdagi tugmalar). Farqi: qism tugmasi bosilsa video almashtirilmaydi —
//     shu qismning posti (saqlangan kadrlar albomi/muqova, "Tomosha qilish" tugmasi) asosiy e'lon kanaliga joylanadi (`announce::repost`, ilovadagi
//     admin "kanalga joylash" tugmasi bilan bir xil). Qism ilovada bo'lishi kifoya; qayta bosilsa qayta joylanadi.
//     Holat `app_config.encbot_mode = "pub"`; tanlov (`encbot_tr`, `encbot_anime`, `encbot_season`) "Ilova uchun" bilan umumiy.
// EN: A menu path like "Ilova uchun" (translator -> anime -> section -> episode) but pressing an episode posts its slideshow to the main channel.

use super::*;

pub(crate) const BTN: &str = "\u{1F4E3} Post joylash";
const MODE: &str = "pub";

/// "Qism qo'shish" matnlarini "post joylash" matniga almashtiradi (tugmalar o'sha).
fn retext(t: String) -> String {
    t.replace("Qaysi tarjimonning animesiga qism qo'shmoqchisiz?", "Qaysi tarjimonning animesi qismini kanalga joylamoqchisiz?")
        .replace("Qaysi animega yangi qism qo'shmoqchisiz?", "Qaysi animening qismini kanalga joylamoqchisiz?")
        .replace("Qaysi bo'limga qism qo'shamiz?", "Qaysi bo'limning qismini kanalga joylaymiz?")
        .replace("Avval ilovada Admin \u{2192} Animelarni boshqarish orqali tarjimon, anime va bo'lim qo'shing, keyin shu yerga qayting.", "Avval ilovada tarjimon, anime va bo'lim qo'shing.")
}

/// "🎞 12-qism" yoki belgili "🎞 12-qism ✓" / "🎞 12-qism ×" -> 12.
fn episode_number(text: &str) -> Option<i64> {
    let t = text.strip_prefix("\u{1F39E}")?.trim();
    t.split("-qism").next()?.trim().parse().ok()
}

/// Qism belgisi (emoji): to'liq kodlangan VA kadri tayyor — ✅; aks holda (kodlanmoqda / kadri hali tayyor emas) — ❌.
const MARK_DONE: &str = "\u{2705}";
const MARK_PENDING: &str = "\u{274C}";

/// Qismlar sahifasi: bir xabarda 100 ta qism tugmasi (Telegram paneli ~150 tugmani qabul
/// qiladi — 100 qism + boshqaruv qatorlari mos keladi). One Piece (330 qism) kabi animelarda
/// qismlar sahifalarga bo'linadi: "⬅️ Oldingi 100" / "Keyingi 100 ➡️".
const EP_PAGE: usize = 100;
const BTN_PREV_PAGE: &str = "\u{2B05}\u{FE0F} Oldingi 100";
const BTN_NEXT_PAGE: &str = "Keyingi 100 \u{27A1}\u{FE0F}";

/// Bo'limdagi qismlar: (raqam, to'liq tayyormi). To'liq tayyor = asl video o'chgan, kodlash navbatida emas VA kadri tayyor.
async fn episode_states(env: &Env, a: i64, s: i64) -> Vec<(i64, bool)> {
    let res = turso_exec(env,
        "SELECT e.epizod_number, e.epizod_id,
                (COALESCE(e.origin_video,'')<>'' OR COALESCE(e.collage_file_id,'')='' OR EXISTS (SELECT 1 FROM encode_jobs j WHERE j.anime_id=e.anime_id AND j.season_id=e.season_id AND j.epizod_id=e.epizod_id)) AS pending
           FROM epizod_db e WHERE e.anime_id=? AND e.season_id=? ORDER BY e.epizod_number ASC",
        vec![TursoArg::int(a), TursoArg::int(s)]).await;
    let mut out: Vec<(i64, bool)> = Vec::new();
    for r in res.map(|r| rows_of(&r)).unwrap_or_default() {
        let (n, pending) = (jint(&r, "epizod_number"), jint(&r, "pending") != 0 || r["pending"].as_bool() == Some(true));
        // Bir raqamda bir nechta yozuv bo'lsa (takror) — kodlanmagani ustun.
        match out.iter_mut().find(|x| x.0 == n) {
            Some(x) => x.1 |= pending,
            None => out.push((n, pending)),
        }
    }
    out
}

/// Bo'lim tugmasi matnidan bo'lim raqami: "📂 2-bo'lim: nomi — 6 ta qism" -> 2.
fn bolim_number(text: &str) -> Option<i64> {
    text.strip_prefix("\u{1F4C2}")?.trim().split("-bo'lim").next()?.trim().parse().ok()
}

pub(crate) async fn start(env: &Env, chat: i64) {
    config_put(env, "encbot_mode", MODE).await;
    config_put(env, "encbot_tr", "").await;
    config_put(env, "encbot_target", "").await;
    config_put(env, "post_edit", "").await;
    let (t, kb) = encbot_translator_page(env).await;
    encbot_send(env, chat, &retext(t), Some(kb)).await;
}

async fn anime_page(env: &Env, chat: i64, page: i64) {
    let (t, kb) = encbot_anime_page(env, page).await;
    encbot_send(env, chat, &retext(t), Some(kb)).await;
}

/// Bo'limdagi qismlar tugmalari (eng yangisi tepada, 3 tadan, sahifaga bo'lib — 100 tadan).
async fn episodes_page(env: &Env, chat: i64, a: i64, s: i64) {
    episodes_page_at(env, chat, a, s, 0).await;
}

/// Sahifa raqami bilan qismlar ro'yxati (`p` — 0 dan). Bo'lim tanlanganda 0-sahifa ochiladi,
/// sahifa tugmalari esa kerakli raqam bilan qayta chiziladi.
async fn episodes_page_at(env: &Env, chat: i64, a: i64, s: i64, p: i64) {
    let Some((an, sn)) = encbot_titles(env, a, s).await else {
        encbot_send(env, chat, "\u{274C} Anime yoki bo'lim topilmadi.", None).await;
        return;
    };
    config_put(env, "encbot_season", &format!("{a}/{s}")).await;
    config_put(env, "encbot_pub_ep", &p.to_string()).await;
    let mut states = episode_states(env, a, s).await;
    states.sort_unstable_by(|x, y| y.0.cmp(&x.0));
    let nums: Vec<i64> = states.iter().map(|x| x.0).collect();
    // Sahifalar: 100 tadan (Telegram panel chegarasidan past).
    let pages = states.len().div_ceil(EP_PAGE).max(1) as i64;
    let p = p.clamp(0, pages - 1);
    let start = p as usize * EP_PAGE;
    let part = &states[start..(start + EP_PAGE).min(states.len())];
    let mut kb: Vec<Vec<String>> = vec![vec![ENCBOT_BTN_ANIMES.to_string(), postbot::BTN_HOME.to_string()]];
    if pages > 1 {
        let mut nav = Vec::new();
        if p > 0 { nav.push(BTN_PREV_PAGE.to_string()); }
        if p + 1 < pages { nav.push(BTN_NEXT_PAGE.to_string()); }
        if !nav.is_empty() { kb.push(nav); }
    }
    for chunk in part.chunks(3) {
        kb.push(chunk.iter().map(|(n, pending)| format!("\u{1F39E} {n}-qism {}", if *pending { MARK_PENDING } else { MARK_DONE })).collect());
    }
    let body = if nums.is_empty() {
        "Bu bo'limda hali qism yo'q.".to_string()
    } else {
        let page_info = if pages > 1 {
            format!(" \u{00B7} {}\u{2013}{}-qismlar \u{00B7} {}/{}-sahifa", part[0].0, part[part.len() - 1].0, p + 1, pages)
        } else { String::new() };
        format!("\u{1F4DA} Bor qismlar: {}{page_info}\n\n\u{1F4E3} Qaysi qismning postini kanalga joylaymiz? Pastdagi qism tugmasini bosing \u{2014} slaydshou post asosiy kanalga joylanadi.\n\n\
                 {MARK_DONE} \u{2014} to'liq kodlangan va kadri tayyor\n{MARK_PENDING} \u{2014} kodlanmagan, kodlanmoqda yoki kadri hali tayyor emas",
            number_ranges(&nums))
    };
    encbot_send(env, chat, &format!("\u{1F4C2} <b>{}</b>, {}\n{body}", html_escape(&an), html_escape(&sn)), Some(encbot_keyboard(kb))).await;
}

/// Tanlangan bo'limning `n`-qismi postini kanalga joylaydi.
async fn publish(env: &Env, chat: i64, n: i64) {
    let Some((a, s)) = encbot_season(env).await else {
        encbot_send(env, chat, "Avval anime va bo'limni tanlang: /start", None).await;
        return;
    };
    let e = turso_exec(env,
        "SELECT epizod_id FROM epizod_db WHERE anime_id=? AND season_id=? AND epizod_number=? ORDER BY epizod_id DESC LIMIT 1",
        vec![TursoArg::int(a), TursoArg::int(s), TursoArg::int(n)]).await
        .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "epizod_id"));
    let Some(e) = e else {
        encbot_send(env, chat, &format!("\u{274C} {n}-qism topilmadi (o'chirilgan bo'lishi mumkin)."), None).await;
        return;
    };
    let names = encbot_titles(env, a, s).await.map(|(an, sn)| format!("{an}, {sn}")).unwrap_or_default();
    // Qism hali to'liq kodlanmagan bo'lsa ham joylanadi, lekin ogohlantiriladi (kadrlar kodlash tugagach olinadi).
    let pending = episode_states(env, a, s).await.iter().any(|x| x.0 == n && x.1);
    let warn = if pending { format!("\n{MARK_PENDING} Qism hali to'liq kodlanmagan: post kadrsiz (muqova bilan) bo'lishi mumkin.") } else { String::new() };
    let line = match announce::repost(env, a, s, e).await {
        Ok(()) => format!("\u{2705} <b>{}</b>, {n}-qism posti kanalga joylandi.{warn}", html_escape(&names)),
        Err(why) => format!("\u{274C} {n}-qism posti joylanmadi: <code>{}</code>", html_escape(&why)),
    };
    encbot_send(env, chat, &line, None).await;
}

/// "pub" rejimida kelgan matn. `true` — shu yerda hal qilindi.
pub(crate) async fn on_message(env: &Env, chat: i64, text: &str) -> bool {
    if text == ENCBOT_BTN_TRANSLATORS {
        config_put(env, "encbot_tr", "").await;
        let (t, kb) = encbot_translator_page(env).await;
        encbot_send(env, chat, &retext(t), Some(kb)).await;
        return true;
    }
    if text == ENCBOT_BTN_ANIMES {
        anime_page(env, chat, 0).await;
        return true;
    }
    // Tarjimon: "👤 Nom — 3 ta anime" yoki "👤 Nom (#2) — 3 ta anime".
    if let Some(rest) = text.strip_prefix("\u{1F464}") {
        let head = rest.rsplit_once(" \u{2014} ").map(|(h, _)| h).unwrap_or(rest).trim();
        let by_id = head.rsplit_once("(#").and_then(|(_, t)| t.strip_suffix(')')).and_then(|t| t.trim().parse::<i64>().ok());
        let tr = match by_id {
            Some(id) => Some(id),
            None if head == "Tarjimonsiz" => Some(0),
            None => turso_exec(env, "SELECT id FROM translator_db WHERE TRIM(name)=? ORDER BY id LIMIT 1", vec![TursoArg::text(head)]).await
                .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "id")),
        };
        if let Some(tr) = tr {
            config_put(env, "encbot_tr", &tr.to_string()).await;
            anime_page(env, chat, 0).await;
            return true;
        }
    }
    // Anime: "🎬 nomi" yoki "🎬 nomi (#12)".
    if let Some(rest) = text.strip_prefix("\u{1F3AC}") {
        let rest = rest.trim();
        let by_id = rest.rsplit_once("(#").and_then(|(_, t)| t.strip_suffix(')')).and_then(|t| t.trim().parse::<i64>().ok());
        let a = match by_id {
            Some(id) => Some(id),
            None => turso_exec(env,
                "SELECT a.id FROM anime_db a WHERE TRIM(a.name)=? AND EXISTS (SELECT 1 FROM season_db s WHERE s.anime_id=a.id) ORDER BY a.id DESC LIMIT 1",
                vec![TursoArg::text(rest)]).await.ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "id")),
        };
        if let Some(a) = a {
            config_put(env, "encbot_anime", &a.to_string()).await;
            let (t, kb) = encbot_seasons(env, a).await;
            encbot_send(env, chat, &retext(t), Some(kb)).await;
            return true;
        }
    }
    // Bo'lim: "📂 2-bo'lim: nomi — 6 ta qism" (anime — oxirgi tanlangan).
    if let Some(bolim) = bolim_number(text) {
        let a: i64 = config_get(env, "encbot_anime").await.and_then(|v| v.parse().ok()).unwrap_or(0);
        let sid = turso_exec(env,
            "SELECT season_id FROM season_db WHERE anime_id=? AND bolim_id=? ORDER BY season_id ASC LIMIT 1",
            vec![TursoArg::int(a), TursoArg::int(bolim)]).await.ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "season_id"));
        match sid {
            Some(s) => episodes_page(env, chat, a, s).await,
            None => anime_page(env, chat, 0).await,
        }
        return true;
    }
    // Qism: "🎞 12-qism" — kanalga joylash.
    if let Some(n) = episode_number(text) {
        publish(env, chat, n).await;
        return true;
    }
    // Sahifa tugmalari: "⬅️ Oldingi 100" / "Keyingi 100 ➡️" — shu bo'limning qism ro'yxati.
    if text == BTN_PREV_PAGE || text == BTN_NEXT_PAGE {
        let (a, s) = encbot_season(env).await.unwrap_or((0, 0));
        if a <= 0 || s <= 0 {
            encbot_send(env, chat, "Avval anime va bo'limni tanlang: /start", None).await;
            return true;
        }
        let cur = config_get(env, "encbot_pub_ep").await.and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
        let p = if text == BTN_NEXT_PAGE { cur + 1 } else { (cur - 1).max(0) };
        episodes_page_at(env, chat, a, s, p).await;
        return true;
    }
    // Sahifa tugmalari yoki boshqa matn — anime ro'yxati.
    let page = text.split_whitespace().find_map(|w| w.strip_suffix("-sahifa")).and_then(|n| n.parse::<i64>().ok()).map(|n| n - 1).unwrap_or(0);
    anime_page(env, chat, page).await;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tugma_matnlari() {
        assert_eq!(episode_number("\u{1F39E} 12-qism"), Some(12));
        assert_eq!(episode_number("\u{1F39E} 5"), Some(5));
        assert_eq!(episode_number("\u{1F39E} 12-qism \u{2705}"), Some(12));
        assert_eq!(episode_number("\u{1F39E} 7-qism \u{274C}"), Some(7));
        assert_eq!(episode_number("\u{1F39E} Anibla orqali"), None);
        assert_eq!(episode_number("12-qism"), None);
        assert_eq!(bolim_number("\u{1F4C2} 2-bo'lim: Nomi \u{2014} 6 ta qism"), Some(2));
        assert_eq!(bolim_number("\u{1F4C2} 11-bo'lim \u{2014} 3 ta qism"), Some(11));
        assert_eq!(bolim_number("\u{1F3AC} Anime"), None);
    }

    #[test]
    fn matn_almashadi() {
        let t = retext("Qaysi bo'limga qism qo'shamiz?".into());
        assert!(t.contains("kanalga joylaymiz") && !t.contains("qo'shamiz"));
    }
}
