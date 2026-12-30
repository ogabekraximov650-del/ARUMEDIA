// ══════════════════════════════════════════════════════════════
//  TG DOWNLOAD — kodlash botining "⬇️ TG Download" bo'limi
// ══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): tugma bosilgach bot Telegram havolasini so'raydi. Bitta xabarda IXTIYORIY CHAND havola
// bo'lishi mumkin — ularning hammasi ajratilib navbatga tushadi; havolani ochishni AVVAL asosiy akkaunt,
// so'ng har bir yuklovchi sessiya KETMA-KET urinib ko'radi — qaysi biri ochsa, o'sha yuklab, faylni
// xuddi o'zidek (turi, thumbnail, asl izohi) BOT CHATIGA (havola yuborilgan chat) yuboradi.
//
// BOT USERNAME yuborilsa: akkauntlar ro'yxati (id, username, ism) tugmalar bilan chiqadi — admin
// qaysi akkaunt orqali olishni tanlaydi va shu akkaunt o'sha bot chatidagi BARCHA fayllarni yuklab,
// adminning bot chatiga yuboradi.
//
// OQIM: havola(lar)/tanlov `tgdl_q` navbatiga (JSON) tushadi -> workflow dispatch -> skript
// `/api/tgdl/claim` bilan bitta ishni oladi (havola yoki bot-dump), bajaradi, natijani
// `/api/tgdl/report` bilan yuboradi va navbat bo'shaguncha davom etadi. Akkauntlar ro'yxati
// skript tomonidan `/api/tgdl/accounts` orqali yangilanadi (har run boshida).
//
// Suhbat holati: `app_config.encbot_mode = tgdl`.

use super::*;

pub(crate) const BTN: &str = "\u{2B07}\u{FE0F} TG Download";
const WORKFLOW: &str = "tgdl.yml";
/// Reply-tugma matni: "Account 1", "Account 2"... (ro'yxatdagi tartib raqami).
const ACC_BTN: &str = "Account ";
/// "Yuklash navbati" (anibla bo'limidagi kabi) — 30 tadan sahifalab ko'rsatiladi.
const BTN_QUEUE: &str = "\u{1F4CB} Yuklash navbati";
const PAGE: i64 = 30;
/// Jonli holat xabari bo'limi (`livewatch`).
const SEC: &str = "tgdl";

/// Bir qator, ko'pi bilan 40 belgi (holat ro'yxati uchun).
fn short(s: &str) -> String {
    let line = s.lines().next().unwrap_or("").trim();
    let mut o: String = line.chars().take(40).collect();
    if line.chars().count() > 40 {
        o.push('\u{2026}');
    }
    o
}

/// Havola ochish uchun tekshiruv: t.me/ yoki tg:// bilan boshlanadi.
fn link_ok(t: &str) -> bool {
    let t = t.trim().trim_end_matches(|c: char| c == ')' || c == ',' || c == '.' || c == '>');
    t.starts_with("https://t.me/") || t.starts_with("http://t.me/") || t.starts_with("t.me/")
        || t.starts_with("https://telegram.me/") || t.starts_with("tg://")
}

/// Xabar matnidagi HAMMA havolalarni ajratib oladi (qator/bo'sh joy bilan ajratilgan, istalgan son).
fn links_of(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace())
        .map(|s| s.trim())
        .filter(|s| link_ok(s))
        .map(|s| s.to_string())
        .collect()
}

/// Bu bot username'mi (@belgisiz ham): 5..32, harf bilan boshlanadi, [a-zA-Z0-9_].
fn is_bot_username(t: &str) -> bool {
    let t = t.trim().trim_start_matches('@');
    !(5..=32).contains(&t.len())
        || !t.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false)
        || !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Akkauntlar ro'yxati (`tgdl_accounts`): `[{"uid":123,"username":"x","name":"Ism"}]` —
/// skript har run boshida yangilab turadi.
async fn accounts_get(env: &Env) -> Vec<Value> {
    config_get(env, "tgdl_accounts").await
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default()
}

async fn accounts_put(env: &Env, list: &[Value]) {
    config_put(env, "tgdl_accounts", &serde_json::to_string(list).unwrap_or_else(|_| "[]".into())).await;
}

/// Navbat (`tgdl_q`): `[{"id":1,"link":"..."}]` yoki `[{"id":2,"kind":"botdump","bot":"x","uid":123}]`
/// yoki `[{"id":3,"kind":"accounts"}]`. `q_add` — oxiriga qo'shadi, qaytaradi: navbat uzunligi.
async fn q_add(env: &Env, items: Vec<Value>) -> usize {
    let mut q: Vec<Value> = config_get(env, "tgdl_q").await
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    let mut next = config_get(env, "tgdl_next").await.and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0) + 1;
    for mut it in items {
        it["id"] = json!(next);
        q.push(it);
        next += 1;
    }
    config_put(env, "tgdl_next", &next.to_string()).await;
    config_put(env, "tgdl_q", &serde_json::to_string(&q).unwrap_or_default()).await;
    q.len()
}

/// Navbatdan birinchi ishni oladi. Bo'sh — `None`.
async fn q_pop(env: &Env) -> Option<Value> {
    let mut q: Vec<Value> = config_get(env, "tgdl_q").await
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    if q.is_empty() {
        return None;
    }
    let first = q.remove(0);
    config_put(env, "tgdl_q", &serde_json::to_string(&q).unwrap_or_default()).await;
    Some(first)
}

/// Workflow'ni ishga tushirish (band bo'lmasa). Qaytaradi: adminga yoziladigan holat matni.
pub(crate) async fn kick(env: &Env) -> String {
    let repo = tg_secret(env, "GH_REPO");
    if !repo.contains('/') {
        return "\u{274C} GH_REPO o'rnatilmagan \u{2014} Actions ishga tushirilmadi.".into();
    }
    match gh_workflow_busy(env, &repo, WORKFLOW).await {
        Ok(true) => "\u{23F3} TG Download allaqachon ishlayapti \u{2014} navbatdagi ishlar o'sha run tomonidan bajariladi.".to_string(),
        Ok(_) => {
            match gh_api(env, Method::Post, &format!("/repos/{repo}/actions/workflows/{WORKFLOW}/dispatches"), Some(json!({"ref": "main"}))).await {
                Ok((204, _)) => "\u{25B6}\u{FE0F} GitHub Actions ishga tushirildi \u{2014} 1\u{2013}2 daqiqada boshlanadi.".to_string(),
                Ok((code, v)) => format!("\u{274C} Workflow ishga tushmadi (GitHub {code}): {}", v["message"].as_str().unwrap_or("")),
                Err(e) => format!("\u{274C} Workflow ishga tushmadi: {e}"),
            }
        }
        // UZ: TOPILGAN XATO — holatni o'qib bo'lmasa (token/ruxsat) workflow UMUMAN dispatch
        // qilinmasdi: navbatda havola turib qolardi, hech qanday run ochilmasdi. Endi baribir
        // urinamiz: band bo'lsa GitHub o'zi rad etadi (`concurrency` guruhi navbatga qo'yadi).
        Err(e) => {
            match gh_api(env, Method::Post, &format!("/repos/{repo}/actions/workflows/{WORKFLOW}/dispatches"), Some(json!({"ref": "main"}))).await {
                Ok((204, _)) => format!("\u{25B6}\u{FE0F} GitHub Actions ishga tushirildi (holatni o'qish xatosi: {e})."),
                Ok((code, v)) => format!("\u{274C} Workflow ishga tushmadi (GitHub {code}): {} \u{00B7} holat xatosi: {e}", v["message"].as_str().unwrap_or("")),
                Err(e2) => format!("\u{274C} Workflow ishga tushmadi: {e2} \u{00B7} holat xatosi: {e}"),
            }
        }
    }
}

/// Botga kelgan video/hujjatning `file_id` sini eslab qoladi (`tgdl_media`).
///
/// TOPILGAN XATO: yetkazishda `copyMessage(from_chat_id=<akkaunt>)` ishlatilardi va Telegram
/// "Bad Request: message to copy not found" qaytarardi — foydalanuvchi chatidan nusxa ko'chirish
/// ishonchsiz. Endi `file_id` saqlanadi va bot faylni **o'zi** `sendVideo(file_id=...)` bilan
/// kanalga yuboradi (thumbnail ham `file_id` bilan uzatiladi).
pub(crate) async fn remember_media(env: &Env, msg: &Value, chat: i64) {
    let (kind, m) = if msg["video"].is_object() {
        ("video", &msg["video"])
    } else if msg["document"].is_object() {
        ("document", &msg["document"])
    } else if msg["animation"].is_object() {
        ("animation", &msg["animation"])
    } else {
        return;
    };
    let fid = m["file_id"].as_str().unwrap_or("");
    let id = jint(msg, "message_id");
    if fid.is_empty() || id <= 0 {
        return;
    }
    let entry = json!({
        "kind": kind,
        "file_id": fid,
        "thumb": m["thumbnail"]["file_id"].as_str().unwrap_or(""),
        "caption": msg["caption"].as_str().unwrap_or(""),
        "w": jint(m, "width"),
        "h": jint(m, "height"),
        "dur": jint(m, "duration"),
        "name": m["file_name"].as_str().unwrap_or(""),
        "at": now_ms(),
    });
    let mut map: serde_json::Map<String, Value> = config_get(env, "tgdl_media").await
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    map.insert(format!("{chat}:{id}"), entry);
    while map.len() > 60 {
        let oldest = map.iter().min_by_key(|(_, v)| jint(v, "at")).map(|(k, _)| k.clone());
        match oldest {
            Some(k) => {
                map.remove(&k);
            }
            None => break,
        }
    }
    config_put(env, "tgdl_media", &Value::Object(map).to_string()).await;
}

/// Inline klaviatura yordamchilari (anibla bo'limi bilan bir xil ko'rinish uchun).
fn kb(rows: Vec<Vec<Value>>) -> Value {
    json!({"inline_keyboard": rows})
}

fn btn(text: &str, data: String) -> Value {
    json!({"text": text, "callback_data": data})
}

/// Xabarni joyida tahrirlaydi (inline sahifalash uchun), bo'lmasa yangisini yuboradi.
async fn list_show(env: &Env, chat: i64, edit: Option<i64>, text: &str, markup: Option<Value>) {
    if let Some(mid) = edit.filter(|m| *m > 0) {
        let mut body = json!({
            "chat_id": chat, "message_id": mid, "text": text, "parse_mode": "HTML",
            "disable_web_page_preview": true,
        });
        if let Some(m) = markup.clone() {
            body["reply_markup"] = m;
        }
        let r = encbot_api(env, "editMessageText", body).await;
        if r.is_err() {
            encbot_send(env, chat, text, markup).await;
        }
        return;
    }
    encbot_send(env, chat, text, markup).await;
}

/// "📋 Yuklash navbati" — anibla bo'limidagidek: 30 tadan, inline `⏮/⏭`, har ish uchun o'chirish.
async fn queue_list(env: &Env, chat: i64, offset: i64, edit: Option<i64>) {
    let q: Vec<Value> = config_get(env, "tgdl_q").await
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    let total = q.len() as i64;
    let offset = if total == 0 { 0 } else { offset.clamp(0, ((total - 1) / PAGE) * PAGE) };
    config_put(env, "tgdl_qpage", &offset.to_string()).await;
    if total == 0 {
        list_show(env, chat, edit, "\u{1F4CB} Yuklash navbati bo'sh.", None).await;
        return;
    }
    let mut text = format!("\u{1F4CB} <b>Yuklash navbati</b> \u{2014} {}-{} / {total} ta\n",
                           offset + 1, (offset + PAGE).min(total));
    let mut kb_rows: Vec<Vec<Value>> = Vec::new();
    for (i, item) in q.iter().skip(offset as usize).take(PAGE as usize).enumerate() {
        let idx = offset + i as i64;
        let n = idx + 1;
        let kind = item["kind"].as_str().unwrap_or("link");
        match kind {
            "botdump" => {
                text.push_str(&format!("\n{n}. \u{1F916} @{} \u{2192} akkaunt {}\n",
                    html_escape(item["bot"].as_str().unwrap_or("")), jint(item, "uid")));
            }
            "accounts" => text.push_str(&format!("\n{n}. \u{1F465} akkauntlar ro'yxati\n")),
            _ => {
                text.push_str(&format!("\n{n}. \u{23F3} navbatda\n   {}\n",
                    html_escape(item["link"].as_str().unwrap_or(""))));
            }
        }
        kb_rows.push(vec![btn(&format!("\u{1F5D1} #{n} ni olib tashlash"), format!("tgdx:{idx}"))]);
    }
    if total > 1 {
        kb_rows.push(vec![btn("\u{1F9F9} Navbatdagilarning hammasini o'chirish", "tgdclr".into())]);
    }
    let mut page: Vec<Value> = Vec::new();
    if offset > 0 {
        page.push(btn("\u{23EE}\u{FE0F} Oldingi 30", format!("tgdq:{}", (offset - PAGE).max(0))));
    }
    if offset + PAGE < total {
        page.push(btn("Keyingi 30 \u{23ED}\u{FE0F}", format!("tgdq:{}", offset + PAGE)));
    }
    if !page.is_empty() {
        kb_rows.push(page);
    }
    list_show(env, chat, edit, &text, Some(kb(kb_rows))).await;
}

/// Inline tugmalar: `tgdq:<offset>` sahifa, `tgdx:<indeks>` bittasini o'chirish, `tgdclr` hammasini.
pub(crate) async fn on_callback(env: &Env, chat: i64, msg_id: i64, data: &str) -> bool {
    if let Some(rest) = data.strip_prefix("tgdq:") {
        let off: i64 = rest.trim().parse().unwrap_or(0);
        queue_list(env, chat, off, Some(msg_id)).await;
        return true;
    }
    if let Some(rest) = data.strip_prefix("tgdx:") {
        let idx: i64 = rest.trim().parse().unwrap_or(-1);
        let mut q: Vec<Value> = config_get(env, "tgdl_q").await
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        if idx >= 0 && (idx as usize) < q.len() {
            q.remove(idx as usize);
            config_put(env, "tgdl_q", &serde_json::to_string(&q).unwrap_or_default()).await;
            encbot_send(env, chat, &format!("\u{1F5D1} #{} navbatdan olib tashlandi.", idx + 1), None).await;
        }
        queue_list(env, chat, 0, Some(msg_id)).await;
        return true;
    }
    if data == "tgdclr" {
        config_put(env, "tgdl_q", "[]").await;
        encbot_send(env, chat, "\u{1F9F9} Navbat tozalandi.", None).await;
        queue_list(env, chat, 0, Some(msg_id)).await;
        return true;
    }
    false
}

/// Navbatda ish bor bo'lsa workflow'ni MAJBURAN ishga tushiradi.
///
/// NEGA KERAK: ish tugagach `report` kelganda hozirgina tugagan run hali `in_progress`
/// ko'rinadi — `kick` "band" deb dispatch qilmasdi va keyingi ish 10 daqiqalik cron'ni
/// kutardi. `concurrency` guruhi (`cancel-in-progress: false`) tufayli ortiqcha dispatch
/// xavfsiz: GitHub uni joriy run tugagach darhol boshlaydi.
pub(crate) async fn kick_force(env: &Env) -> String {
    let repo = tg_secret(env, "GH_REPO");
    if !repo.contains('/') {
        return "GH_REPO yo'q".into();
    }
    match gh_api(env, Method::Post,
        &format!("/repos/{repo}/actions/workflows/{WORKFLOW}/dispatches"),
        Some(json!({"ref": "main"}))).await
    {
        Ok((204, _)) => "ishga tushirildi".into(),
        Ok((code, v)) => format!("GitHub {code}: {}", v["message"].as_str().unwrap_or("")),
        Err(e) => format!("xato: {e}"),
    }
}

pub(crate) async fn menu(env: &Env, chat: i64) {
    config_put(env, "encbot_mode", "tgdl").await;
    config_put(env, "post_edit", "").await;
    encbot_send(env, chat,
        "\u{2B07}\u{FE0F} <b>TG Download</b>\n\n\
         \u{1F517} <b>Havola(lar)</b> yuboring \u{2014} bitta xabarda istagan miqdorda (masalan: <code>https://t.me/c/123456789/42</code>). \
         Har havolani asosiy akkaunt va <b>Yuklovchi sessiyalar</b> bilan ketma-ket urinib ko'raman \u{2014} \
         qaysi ochsa, o'sha yuklab, faylni xuddi o'zidek shu bot chatiga yuboradi.\n\n\
         \u{1F916} <b>Bot username</b> yuborsangiz \u{2014} akkauntlar ro'yxati chiqadi: qaysi akkaunt orqali \
         o'sha bot chatidagi <b>barcha fayllarni</b> yuklashni tanlaysiz.",
        Some(encbot_keyboard(vec![
            vec![BTN_QUEUE.to_string(), ENCBOT_BTN_STATUS.to_string()],
            vec![postbot::BTN_HOME.to_string()],
        ]))).await;
}

/// Akkauntlar ro'yxati + tanlash tugmalari.
async fn show_accounts(env: &Env, chat: i64, target: &str) {
    let list = accounts_get(env).await;
    if list.is_empty() {
        encbot_send(env, chat,
            "\u{23F3} Akkauntlar ro'yxati hali yig'ilgan emas. Iltimos, 1\u{2013}2 daqiqa kuting \u{2014} \
             ro'yxat tayyor bo'lgach tanlash tugmalari o'zi chiqadi.", None).await;
        return;
    }
    let mut text = format!("\u{1F916} <b>@{}</b> chatidagi fayllarni qaysi akkaunt orqali yuklaymiz?\n\n", html_escape(target));
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    for (i, a) in list.iter().enumerate() {
        let uid = jint(a, "uid");
        let un = a["username"].as_str().unwrap_or("");
        let nm = a["name"].as_str().unwrap_or("");
        text.push_str(&format!("{}. <code>{}</code> | {}{} | {}\n",
            i + 1, uid, if un.is_empty() { "" } else { "@" }, html_escape(un), html_escape(nm)));
        row.push(format!("{ACC_BTN}{}", i + 1));
        if row.len() == 2 {
            rows.push(std::mem::take(&mut row));
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows.push(vec![postbot::BTN_HOME.to_string()]);
    encbot_send(env, chat, &text, Some(encbot_keyboard(rows))).await;
}

/// tgdl rejimidagi xabar. `true` — ishlandi.
pub(crate) async fn on_message(env: &Env, msg: &Value, chat: i64) -> bool {
    let text = msg["text"].as_str().unwrap_or("").trim().to_string();

    // 0) NAVBAT TUGMALARI.
    if text == BTN_QUEUE {
        queue_list(env, chat, 0, None).await;
        return true;
    }

    // 1) HAVOLA(LAR).
    let links = links_of(&text);
    if !links.is_empty() {
        let n = q_add(env, links.iter()
            .map(|l| json!({"link": l})).collect()).await;
        config_put(env, "tgdl_chat", &chat.to_string()).await;
        let kick = kick(env).await;
        encbot_send(env, chat, &format!(
            "\u{2705} Qabul qilindi: <b>{}</b> ta havola navbatga qo'yildi (jami navbatda: <b>{}</b>).\n{kick}",
            links.len(), n), None).await;
        return true;
    }

    // 2) AKKAUNT TANLASH TUGMASI ("Account N") — bot username kutilayotganda.
    let pending = config_get(env, "tgdl_bot").await.unwrap_or_default();
    if !pending.is_empty() && (text.starts_with(ACC_BTN) || text.starts_with('\u{1F464}')) {
        let idx: usize = text.trim_start_matches('\u{1F464}').trim()
            .strip_prefix(ACC_BTN.trim_end()).unwrap_or("").trim().parse().unwrap_or(0);
        let list = accounts_get(env).await;
        if idx >= 1 && idx <= list.len() {
            let acc = list[idx - 1].clone();
            let uid = jint(&acc, "uid");
            let target = pending.clone();
            config_put(env, "tgdl_bot", "").await;
            q_add(env, vec![json!({"kind": "botdump", "bot": target, "uid": uid})]).await;
            config_put(env, "tgdl_chat", &chat.to_string()).await;
            let kick = kick(env).await;
            encbot_send(env, chat, &format!(
                "\u{2705} <b>@{}</b> chatidagi barcha fayllar <code>{}</code> akkaunti orqali yuklanadi.\n{kick}",
                html_escape(&target), uid), None).await;
            return true;
        }
    }

    // 3) BOT USERNAME — akkaunt tanlash ro'yxati.
    if is_bot_username(&text) && !text.contains(' ') && !text.starts_with('/') {
        let target = text.trim().trim_start_matches('@').to_string();
        config_put(env, "tgdl_bot", &target).await;
        config_put(env, "tgdl_chat", &chat.to_string()).await;
        if accounts_get(env).await.is_empty() {
            // Ro'yxat hali yig'ilgan emas — workflow'dan so'raymiz; natija kelgach tugmalar o'zi chiqadi.
            q_add(env, vec![json!({"kind": "accounts"})]).await;
            let kick = kick(env).await;
            encbot_send(env, chat, &format!(
                "\u{23F3} <b>@{}</b> qabul qilindi. Akkauntlar ro'yxati yig'ilmoqda \u{2014} \
                 tayyor bo'lgach tanlash tugmalari shu yerga chiqadi.\n{kick}", html_escape(&target)), None).await;
        } else {
            show_accounts(env, chat, &target).await;
        }
        return true;
    }

    encbot_send(env, chat,
        "\u{26A0}\u{FE0F} Tushunmadim. Telegram havolasini yuboring (<code>https://t.me/...</code>) \
         yoki bot username'ini (<code>@botnomi</code>).", None).await;
    true
}

/// "📋 Holat": navbatdagi ishlar, workflow holati va oxirgi natija.
/// Jonli holat matni (navbat + jarayon + workflow + oxirgi natija).
async fn status_text(env: &Env) -> String {
    let q: Vec<Value> = config_get(env, "tgdl_q").await
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    let last = config_get(env, "tgdl_last").await.unwrap_or_default();
    let last_txt = if last.is_empty() { String::new() } else { format!("\n\n\u{1F550} <b>Oxirgi natija:</b>\n{}", html_escape(&last)) };
    let mut text = format!("\u{2B07}\u{FE0F} <b>TG Download</b>\n\n");
    // Jonli jarayon (`/api/tgdl/progress`): 3 daqiqadan eski bo'lsa ko'rsatilmaydi.
    if let Some(p) = config_get(env, "tgdl_prog").await
        .and_then(|v| serde_json::from_str::<Value>(&v).ok())
    {
        let age = now_ms() - jint(&p, "at");
        let stage = p["stage"].as_str().unwrap_or("");
        if age >= 0 && age < 180_000 && !stage.is_empty() && stage != "done" {
            let pct = jint(&p, "pct").clamp(0, 100);
            let filled = (pct / 10).clamp(0, 10) as usize;
            let bar = format!("{}{}", "\u{25B0}".repeat(filled), "\u{25B1}".repeat(10 - filled));
            let label = match stage {
                "download" => "\u{2B07}\u{FE0F} Yuklab olinmoqda",
                "upload" => "\u{2B06}\u{FE0F} Yuklanmoqda",
                _ => "\u{2699}\u{FE0F} Ishlamoqda",
            };
            let mb = |x: i64| (x as f64) / 1024.0 / 1024.0;
            let tag = p["tag"].as_str().unwrap_or("");
            let speed = p["speed"].as_f64().unwrap_or(0.0);
            text.push_str(&format!(
                "{}: <code>{}</code> <b>{}%</b> \u{00B7} {:.0}/{:.0} MB\n",
                label, bar, pct, mb(jint(&p, "done")), mb(jint(&p, "total"))));
            if speed > 0.0 {
                text.push_str(&format!("\u{26A1}\u{FE0F} <b>{speed:.1} MB/s</b>\n"));
            }
            text.push_str(&format!("{}\n\n", html_escape(tag)));
        }
    }
    if q.is_empty() {
        text.push_str("\u{1F4A4} Navbat bo'sh \u{2014} hozir yuklanayotgan ish yo'q.");
    } else {
        text.push_str(&format!("\u{1F4CB} Navbatda <b>{}</b> ta ish:\n", q.len()));
        for (i, item) in q.iter().take(15).enumerate() {
            let l = item["link"].as_str().unwrap_or("");
            let kind = item["kind"].as_str().unwrap_or("link");
            if kind == "botdump" {
                text.push_str(&format!("  {}. \u{1F916} @{} \u{2192} akkaunt {}\n", i + 1,
                    html_escape(item["bot"].as_str().unwrap_or("")), jint(item, "uid")));
            } else if kind == "accounts" {
                text.push_str(&format!("  {}. \u{1F465} akkauntlar ro'yxati\n", i + 1));
            } else {
                text.push_str(&format!("  {}. {}\n", i + 1, html_escape(&short(l))));
            }
        }
        if q.len() > 15 {
            text.push_str(&format!("  ... va yana {}\n", q.len() - 15));
        }
        let repo = tg_secret(env, "GH_REPO");
        if repo.contains('/') {
            match gh_workflow_busy(env, &repo, WORKFLOW).await {
                Ok(true) => text.push_str("\n\u{2699}\u{FE0F} Yuklash workflow'i ishlayapti \u{2014} navbatdagi ishlar ketma-ket bajariladi."),
                Ok(false) => text.push_str("\n\u{23F3} Workflow hozir ishlamayapti \u{2014} yangi ish yuborilganda ishga tushadi."),
                Err(e) => text.push_str(&format!("\n\u{26A0}\u{FE0F} Actions holatini o'qib bo'lmadi: {e}")),
            }
        }
    }
    text.push_str(&last_txt);
    text
}

/// "📋 Holat": xabar yuboriladi va `livewatch`ga qo'yiladi — jarayon kelganda SHU xabar
/// joyida tahrirlanib turadi (anibla bo'limidagi kabi).
pub(crate) async fn status(env: &Env, chat: i64) {
    let html = status_text(env).await;
    livewatch::start(env, SEC, chat, &html).await;
}

/// `/api/tgdl/*` — workflow bilan aloqa (`X-Encode-Token` bilan, partdel kabi).
pub(crate) async fn route(mut req: Request, env: &Env, path: &str, method: Method) -> Result<Response> {
    if !encode_token_ok(&req, env) {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    }
    if method != Method::Post {
        return err404("topilmadi");
    }
    let b: Value = req.json().await.unwrap_or(json!({}));

    // Workflow navbatdan BITTA ish oladi (bo'sh — `link: ""`, run tugaydi). `bot` — KODLASH
    // PANEL BOTINING username'i (`encbot_token` orqali): yuklagan akkaunt fayllarni o'sha botning
    // chatiga yuboradi, bot esa nusxalarini adminga ko'chiradi.
    if path == "/api/tgdl/claim" {
        // UZ: RUN O'LIB QOLSA ISH YO'QOLMASIN — oldingi claim 45 daqiqadan eski bo'lsa
        // (run yiqildi/to'xtatildi), o'sha ish navbat BOSHIGA qaytariladi (kodlovchi
        // workflow'lardagi lease kabi).
        if let Some(f) = config_get(env, "tgdl_inflight").await
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
        {
            let at = jint(&f, "at");
            if at > 0 && now_ms() - at > 45 * 60 * 1000 {
                let mut q: Vec<Value> = config_get(env, "tgdl_q").await
                    .and_then(|v| serde_json::from_str(&v).ok())
                    .unwrap_or_default();
                let mut back = f.clone();
                if let Some(o) = back.as_object_mut() {
                    o.remove("at");
                }
                q.insert(0, back);
                config_put(env, "tgdl_q", &serde_json::to_string(&q).unwrap_or_default()).await;
            }
            config_put(env, "tgdl_inflight", "").await;
        }
        let item = q_pop(env).await.unwrap_or_else(|| json!({"kind": "none", "link": ""}));
        // Ishlanayotgan ish belgisi (run o'lib qolsa qaytarish uchun).
        if item["kind"].as_str() != Some("none") {
            let mut inf = item.clone();
            if let Some(o) = inf.as_object_mut() {
                o.insert("at".into(), json!(now_ms()));
            }
            config_put(env, "tgdl_inflight", &inf.to_string()).await;
        }
        let bot = match encbot_api(env, "getMe", json!({})).await {
            Ok(me) => me["username"].as_str().unwrap_or("").trim_start_matches('@').to_string(),
            Err(_) => String::new(),
        };
        return ok_nostore(json!({
            "kind": item["kind"].as_str().unwrap_or(if item["link"].as_str().unwrap_or("").is_empty() { "none" } else { "link" }),
            "link": item["link"].as_str().unwrap_or(""),
            "bot_target": item["bot"].as_str().unwrap_or(""),
            "uid": jint(&item, "uid"),
            "bot": bot,
            "channel": tg_channel_id(env),
            // Havola yuborilgan panel chat — yetkazish shu yerga qaytariladi (`dest.tgd_chat`).
            "chat": config_get(env, "tgdl_chat").await
                .and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(ADMIN_TELEGRAM_ID),
        }));
    }

    // Akkauntlar ro'yxati (har run boshida skript yuboradi). Kutish paytidagi bot username bo'lsa —
    // tanlash tugmalari avtomatik chiqadi.
    if path == "/api/tgdl/accounts" {
        let list: Vec<Value> = b["accounts"].as_array().cloned().unwrap_or_default();
        if !list.is_empty() {
            accounts_put(env, &list).await;
        }
        let pending = config_get(env, "tgdl_bot").await.unwrap_or_default();
        if !pending.is_empty() && !list.is_empty() {
            let chat = config_get(env, "tgdl_chat").await
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|c| *c > 0)
                .unwrap_or(ADMIN_TELEGRAM_ID);
            show_accounts(env, chat, &pending).await;
        }
        return ok(json!({"ok": true}));
    }

    // Yuklangan fayllarni BOT CHATIDAN adminga ko'chirish: akkaunt fayllarni botga yuborgan
    // (`from` = akkaunt id, `msgs` = bot chatidagi xabar id'lari — albom bo'lsa bir nechta),
    // bot ularni aynan shu bot chatiga (havola yuborilgan `tgdl_chat`) nusxalaydi va bot
    // chatidagi asl nusxalar O'CHIRILADI.
    if path == "/api/tgdl/deliver" {
        let from = jint(&b, "from");
        let mut ids: Vec<i64> = b["msgs"].as_array()
            .map(|a| a.iter().filter_map(|v| v.as_i64()).filter(|m| *m > 0).collect())
            .unwrap_or_default();
        let one = jint(&b, "msg");
        if ids.is_empty() && one > 0 {
            ids.push(one);
        }
        ids.retain(|m| *m > 0);
        if from <= 0 || ids.is_empty() {
            return json_resp(&json!({"error": "from va msgs kerak"}), 400);
        }
        let chat = config_get(env, "tgdl_chat").await
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|c| *c > 0)
            .unwrap_or(ADMIN_TELEGRAM_ID);
        // UZ: YANGI OQIM (foydalanuvchi talabi):
        //   1) akkaunt videoni bot chatiga yuklaydi (skript shu ishni qiladi);
        //   2) bot uni KANALGA nusxalaydi (arxiv — `tgdl_channel`, bo'lmasa asosiy kanal);
        //   3) bot o'sha nusxani HAVOLA YUBORILGAN CHATGA qaytaradi — shunda chatda bot
        //      xabari bo'lib turadi (akkaunt "o'zi yuborgandek" ko'rinmaydi);
        //   4) akkauntning bot chatidagi asl xabari O'CHIRILADI.
        // Kanal orqali aylanib o'tish muhim: `chat == from` bo'lsa ham nusxa ishlaydi
        // (avval "message to copy not found" xatosi shu sababdan chiqardi).
        // EN: archive to the channel, then deliver channel → link chat, then drop the original.
        let chan = config_get(env, "tgdl_channel").await
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|c| *c != 0)
            .unwrap_or_else(|| tg_channel_id(env));
        if chan == 0 || chan == from {
            return json_resp(&json!({"error": "kanal sozlanmagan (TG_CHANNEL_ID / tgdl_channel)"}), 400);
        }
        let mut archived: Vec<i64> = Vec::new();
        let media: Value = config_get(env, "tgdl_media").await
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or(json!({}));
        for m in &ids {
            // 1) `file_id` bo'lsa — bot o'zi yuboradi (ishonchli yo'l).
            if let Some(e) = media.get(format!("{from}:{m}")) {
                let fid = e["file_id"].as_str().unwrap_or("");
                if !fid.is_empty() {
                    let thumb = e["thumb"].as_str().unwrap_or("");
                    let mut body = json!({
                        "chat_id": chan,
                        "caption": e["caption"].as_str().unwrap_or(""),
                        "supports_streaming": true,
                    });
                    let method = match e["kind"].as_str().unwrap_or("video") {
                        "document" => {
                            body["document"] = json!(fid);
                            if !thumb.is_empty() { body["thumbnail"] = json!(thumb); }
                            if !e["name"].as_str().unwrap_or("").is_empty() {
                                body["file_name"] = e["name"].clone();
                            }
                            "sendDocument"
                        }
                        "animation" => {
                            body["animation"] = json!(fid);
                            if !thumb.is_empty() { body["thumbnail"] = json!(thumb); }
                            "sendAnimation"
                        }
                        _ => {
                            body["video"] = json!(fid);
                            if !thumb.is_empty() { body["thumbnail"] = json!(thumb); }
                            if jint(e, "w") > 0 { body["width"] = json!(jint(e, "w")); }
                            if jint(e, "h") > 0 { body["height"] = json!(jint(e, "h")); }
                            if jint(e, "dur") > 0 { body["duration"] = json!(jint(e, "dur")); }
                            "sendVideo"
                        }
                    };
                    match encbot_api(env, method, body).await {
                        Ok(r) => {
                            let nid = r["message_id"].as_i64().unwrap_or(0);
                            if nid > 0 {
                                archived.push(nid);
                                continue;
                            }
                        }
                        Err(_) => {} // pastdagi nusxa yo'li sinaladi
                    }
                }
            }
            // 2) Zaxira: nusxa ko'chirish.
            match encbot_api(env, "copyMessage", json!({
                "chat_id": chan, "from_chat_id": from, "message_id": m,
            })).await {
                Ok(r) => {
                    let nid = r["message_id"].as_i64().unwrap_or(0);
                    if nid > 0 {
                        archived.push(nid);
                    }
                }
                Err(e) => return json_resp(&json!({
                    "error": format!("kanalga nusxalanmadi: {e}"), "failed_msg": m,
                }), 500),
            }
        }
        // Kanal → havola yuborilgan chat (bot xabari).
        for nid in &archived {
            if let Err(e) = encbot_api(env, "copyMessage", json!({
                "chat_id": chat, "from_chat_id": chan, "message_id": nid,
            })).await {
                return json_resp(&json!({"error": e.to_string(), "failed_msg": nid}), 500);
            }
        }
        // Kanalda nusxa bor — akkaunt chatidagi asl xabarlar o'chadi.
        for m in &ids {
            let _ = encbot_api(env, "deleteMessage", json!({"chat_id": from, "message_id": m})).await;
        }
        return ok(json!({"ok": true, "delivered": archived.len(), "channel": chan}));
    }

    // JONLI JARAYON: skript har ~3 soniyada yuboradi — "Holat" tugmasi shu foizni ko'rsatadi.
    if path == "/api/tgdl/progress" {
        let stage = b["stage"].as_str().unwrap_or("").trim().to_string();
        let pct = jint(&b, "pct").clamp(0, 100);
        let done = jint(&b, "done").max(0);
        let total = jint(&b, "total").max(0);
        let tag = b["tag"].as_str().unwrap_or("").trim().to_string();
        let speed = b["speed"].as_f64().unwrap_or(0.0).max(0.0);
        let v = json!({"stage": stage, "pct": pct, "done": done, "total": total,
                       "tag": tag, "speed": speed, "at": now_ms()});
        config_put(env, "tgdl_prog", &serde_json::to_string(&v).unwrap_or_default()).await;
        // Kuzatilayotgan "Holat" xabari bo'lsa — SHU YERDA joyida tahrirlanadi (foiz jonli).
        let _ = livewatch::edit(env, SEC, &status_text(env).await).await;
        return ok(json!({"ok": true}));
    }

    // Skript natijasi: adminga xabar va "Holat" uchun oxirgi natija saqlanadi.
    if path == "/api/tgdl/report" {
        // Yuborilgandan keyin jonli xabar yakuniy holat bilan yangilanadi (pastda).
        let text = b["text"].as_str().unwrap_or("").trim().to_string();
        let chat = config_get(env, "tgdl_chat").await
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|c| *c > 0)
            .unwrap_or(ADMIN_TELEGRAM_ID);
        if !text.is_empty() {
            config_put(env, "tgdl_last", &text).await;
            encbot_send(env, chat, &text, None).await;
        }
        // Ish yakunlandi — "ishlanmoqda" belgisi tozalanadi.
        config_put(env, "tgdl_inflight", "").await;
        // Jonli "Holat" xabari yakuniy holat (navbat + oxirgi natija) bilan yangilanadi.
        let _ = livewatch::edit(env, SEC, &status_text(env).await).await;
        // UZ: BITTA run — BITTA navbat ishi. Ish tugagach navbatda yana ish bo'lsa keyingi run
        // darhol ochiladi (cron ham buni 10 daqiqada takrorlaydi).
        let q: Vec<Value> = config_get(env, "tgdl_q").await
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        if !q.is_empty() {
            let _ = kick_force(env).await;
        }
        return ok(json!({"ok": true}));
    }

    err404("topilmadi")
}
