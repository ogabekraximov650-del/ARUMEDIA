// ══════════════════════════════════════════════════════════════
//  DRIVE UPLOADER — kodlash botining "☁️ Drive Uploader" bo'limi
// ══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): tugma bosilganda bot fayl so'raydi; video/fayl yuborilsa uni Google Drive'ga
// (izohda yozilgan papkaga) yuklab qo'yadi va havolasini yuboradi.
//
// OQIM: fayl botga yuboriladi -> `copyMessage` bilan yopiq kanalga ko'chadi (fayl worker'dan o'tmaydi,
// hajm chegarasi yo'q) -> `drive_jobs` ga ish yoziladi -> `kick` GitHub Actions'dagi ALOHIDA workflow'ni
// (`drive.yml`, shablon `tool/drive/drive.workflow.yml`) ishga tushiradi -> `tool/drive/drive.py` ishni oladi
// (`/api/drive/claim`), kanaldan asosiy akkaunt bilan yuklaydi, Google Drive API (refresh token, `DRIVE_*`
// secretlari) bilan papkalar ochib yuklaydi, `/api/drive/finish` (havola botga yetib keladi; kanal nusxasi o'chadi).
//
// Suhbat holati: `app_config.encbot_mode = drive`.

use super::*;

pub(crate) const DDL: [&str; 2] = [
    // ch_msg — kanaldagi nusxa xabari; folder — Drive'dagi papka yo'li; state: queued | running | error.
    "CREATE TABLE IF NOT EXISTS drive_jobs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        chat INTEGER NOT NULL,
        name TEXT DEFAULT '',
        folder TEXT DEFAULT '',
        ch_msg INTEGER NOT NULL,
        size INTEGER DEFAULT 0,
        queued_at INTEGER NOT NULL,
        state TEXT DEFAULT 'queued',
        runner TEXT DEFAULT '',
        lease_until INTEGER DEFAULT 0,
        attempts INTEGER DEFAULT 0,
        error TEXT DEFAULT ''
    )",
    "CREATE INDEX IF NOT EXISTS idx_drive_q ON drive_jobs(state, queued_at)",
];

const DRIVE_WORKFLOW: &str = "drive.yml";
/// Bitta ish uchun ijara (run o'lsa shundan keyin qayta olinadi).
const DRIVE_LEASE_MS: i64 = 240 * 60 * 1000;
const DRIVE_MAX_ATTEMPTS: i64 = 3;

pub(crate) const BTN: &str = "\u{2601} Drive Uploader";
const BTN_QUEUE: &str = "\u{1F4CB} Drive navbati";
const BTN_CONNECT: &str = "\u{1F511} Drive'ni ulash";
const OAUTH_PATH: &str = "/api/drive/oauth";
const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";

fn keyboard() -> Value {
    encbot_keyboard(vec![
        vec![ENCBOT_BTN_STATUS.to_string(), BTN_QUEUE.to_string()],
        vec![BTN_CONNECT.to_string()],
        vec![postbot::BTN_HOME.to_string()],
    ])
}

/// Worker'ning ommaviy manzili (OAuth qaytish havolasi uchun): PUBLIC_URL -> API_BASE -> standart.
fn public_base(env: &Env) -> String {
    let b = tg_secret(env, "PUBLIC_URL").trim().to_string();
    if b.contains("://") {
        return b.trim_end_matches('/').to_string();
    }
    let b = tg_secret(env, "API_BASE").trim().to_string();
    if b.contains("://") {
        return b.trim_end_matches('/').to_string();
    }
    "https://arumediatv.uzcom.workers.dev".to_string()
}

async fn drive_linked(env: &Env) -> bool {
    config_get(env, "drive_linked").await.as_deref() == Some("1")
}

/// Kodni Actions'ga SHIFRLAB yuborish uchun (AES-128-CTR, naqsh — `anibla.rs` `cfg_key`;
/// alohida prefiks, `iv:ct` hex).
fn drive_seal(env: &Env, s: &str) -> Option<String> {
    use ctr::cipher::{KeyIvInit, StreamCipher};
    let mut h = <sha2::Sha256 as sha2::Digest>::new();
    sha2::Digest::update(&mut h, b"drive-link|");
    sha2::Digest::update(&mut h, tg_secret(env, "ENCODE_TOKEN").as_bytes());
    let d: [u8; 32] = sha2::Digest::finalize(h).into();
    let key: [u8; 16] = d[..16].try_into().ok()?;
    let iv_hex = random_hex(32);
    let iv: Vec<u8> = (0..iv_hex.len()).step_by(2)
        .filter_map(|i| u8::from_str_radix(iv_hex.get(i..i + 2)?, 16).ok()).collect();
    let iv: [u8; 16] = iv.try_into().ok()?;
    let mut buf = s.as_bytes().to_vec();
    let mut c = ctr::Ctr128BE::<aes::Aes128>::new(&key.into(), &iv.into());
    c.apply_keystream(&mut buf);
    Some(format!("{}:{}", hex_of(&iv), hex_of(&buf)))
}

fn hex_of(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub(crate) async fn menu(env: &Env, chat: i64) {
    config_put(env, "encbot_mode", "drive").await;
    config_put(env, "post_edit", "").await;
    let linked = drive_linked(env).await;
    let conn = if linked {
        "\u{2705} <b>Drive ulangan.</b>".to_string()
    } else {
        "\u{26A0}\u{FE0F} <b>Drive hali ulanmagan</b> \u{2014} pastdagi \u{1F511} <b>Drive'ni ulash</b> tugmasini bosing: bot havola beradi, ochib Google'da ruxsat berasiz \u{2014} tayyor.".to_string()
    };
    encbot_send(env, chat,
        &format!("\u{2601} <b>Drive Uploader</b>\n\n\
         {conn}\n\n\
         Video yoki fayl yuboring (hajmi cheklanmagan) \u{2014} men uni <b>Google Drive</b>'ga yuklab qo'yaman va havolasini yuboraman.\n\
         \u{1F4C1} Fayl <b>izohiga</b> (caption) papka yo'lini yozsangiz \u{2014} masalan <code>One Piece/Mavzular/12</code> \u{2014} Drive'da shu papkalar ochilib fayl o'sha yerga tushadi. Izoh bo'lmasa, Drive ildiziga yuklanadi.\n\
         Bir nechta fayl ketma-ket yuborsangiz, navbat bilan yuklanadi."),
        Some(keyboard())).await;
}

/// \u{1F511} "Drive'ni ulash": Google OAuth havolasi yuboriladi (kod brauzer orqali worker'ga qaytadi).
async fn connect_link(env: &Env, chat: i64) {
    let client_id = tg_secret(env, "DRIVE_CLIENT_ID").trim().to_string();
    let client_secret = tg_secret(env, "DRIVE_CLIENT_SECRET");
    if client_id.is_empty() || client_secret.trim().is_empty() {
        encbot_send(env, chat,
            "\u{26A0}\u{FE0F} Bir martalik sozlash kutilmoqda: worker'ga <code>DRIVE_CLIENT_ID</code> va <code>DRIVE_CLIENT_SECRET</code> secret'lari qo'yilishi kerak (Google Cloud'dagi OAuth client).\n\
             Ularni o'rnatgach, bu tugmani yana bosing \u{2014} havola beraman.",
            Some(keyboard())).await;
        return;
    }
    if drive_linked(env).await {
        encbot_send(env, chat, "\u{2705} Drive allaqachon ulangan. Yangilash uchun havola:", Some(keyboard())).await;
    }
    let base = public_base(env);
    let state = format!("{chat}:{}", now_ms());
    config_put(env, "drive_state", &state).await;
    config_put(env, "drive_redirect", &format!("{base}{OAUTH_PATH}")).await;
    let url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&state={}",
        urlencode(&client_id), urlencode(&format!("{base}{OAUTH_PATH}")), urlencode(SCOPE), urlencode(&state));
    encbot_send(env, chat, &format!(
        "\u{1F511} <b>Drive'ni ulash</b>\n\n\
         \u{1F517} Havolani oching va Google hisobingizda <b>Ruxsat berish</b> ni bosing:\n{}\n\n\
         Ruxsat bergach, bu botga \u{2705} <b>Drive ulandi</b> xabari keladi.",
        html_escape(&url)), Some(keyboard())).await;
}

fn urlencode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}




/// Google'dan qaytgan kod refresh token'ga almashtiriladi (worker'da, bir marta).
async fn oauth_exchange(env: &Env, code: &str) -> Result<String> {
    let client_id = tg_secret(env, "DRIVE_CLIENT_ID").trim().to_string();
    let client_secret = tg_secret(env, "DRIVE_CLIENT_SECRET").trim().to_string();
    let redirect = config_get(env, "drive_redirect").await.unwrap_or_default();
    let body = json!({
        "code": code, "client_id": client_id, "client_secret": client_secret,
        "redirect_uri": redirect, "grant_type": "authorization_code",
    });
    let h = Headers::new();
    h.set("Content-Type", "application/json")?;
    let req = Request::new_with_init(
        "https://oauth2.googleapis.com/token",
        RequestInit::new().with_method(Method::Post).with_headers(h)
            .with_body(Some(body.to_string().into())),
    )?;
    let mut r = Fetch::Request(req).send().await?;
    let d: Value = r.json().await?;
    let rt = d["refresh_token"].as_str().unwrap_or("").to_string();
    if rt.is_empty() {
        return Err(Error::RustError(format!("token olinmadi: {}", d["error"].as_str().unwrap_or("?"))));
    }
    Ok(rt)
}

/// Qabul qilingan fayl: (nom, hajm) yoki None. Har qanday media (video, fayl, rasm, audio).
fn classify(msg: &Value) -> Option<(String, i64)> {
    let id = msg["message_id"].as_i64().unwrap_or(0);
    for k in ["video", "document", "audio", "animation"] {
        let v = &msg[k];
        if v.is_object() {
            let name = v["file_name"].as_str().filter(|n| !n.is_empty()).map(|n| n.to_string())
                .unwrap_or_else(|| format!("fayl_{id}"));
            return Some((name, v["file_size"].as_i64().unwrap_or(0)));
        }
    }
    if let Some(arr) = msg["photo"].as_array() {
        let last = arr.last().cloned().unwrap_or(json!({}));
        return Some((format!("rasm_{id}.jpg"), last["file_size"].as_i64().unwrap_or(0)));
    }
    None
}

fn safe_folder(s: &str) -> String {
    let mut out = String::new();
    for part in s.split('/') {
        let p: String = part.trim().chars().filter(|c| !matches!(c, '/' | '\\')).take(80).collect();
        if !p.is_empty() {
            if !out.is_empty() {
                out.push('/');
            }
            out.push_str(&p);
        }
    }
    out.chars().take(200).collect()
}

/// Drive rejimidagi xabar. `true` — ishlandi.
pub(crate) async fn on_message(env: &Env, msg: &Value, chat: i64) -> bool {
    let text = msg["text"].as_str().unwrap_or("").trim().to_string();
    if text == BTN_QUEUE {
        queue_list(env, chat).await;
        return true;
    }
    if text == BTN_CONNECT {
        connect_link(env, chat).await;
        return true;
    }
    let Some((fname, size)) = classify(msg) else {
        encbot_send(env, chat, "Drive'ga yuklash uchun video yoki fayl yuboring.", Some(keyboard())).await;
        return true;
    };
    let channel = tg_channel_id(env);
    if channel == 0 {
        encbot_send(env, chat, "\u{274C} TG_CHANNEL_ID sozlanmagan.", Some(keyboard())).await;
        return true;
    }
    let msg_id = msg["message_id"].as_i64().unwrap_or(0);
    // Takror webhook: shu xabar uchun ish allaqachon bormi (kanalga ikki marta ko'chirmaslik).
    let dup = turso_exec(env, "SELECT id FROM drive_jobs WHERE chat=? AND name=? AND size=? AND queued_at>?",
        vec![TursoArg::int(chat), TursoArg::text(&fname.chars().take(120).collect::<String>()), TursoArg::int(size),
             TursoArg::int(now_ms() - 60_000)]).await.ok().and_then(|r| first_row(&r)).is_some();
    if dup && size > 0 {
        return true;
    }
    let ch_msg = encbot_api(env, "copyMessage", json!({
        "chat_id": channel, "from_chat_id": chat, "message_id": msg_id, "disable_notification": true,
    })).await.ok().and_then(|v| v["message_id"].as_i64()).filter(|m| *m > 0);
    let Some(ch_msg) = ch_msg else {
        encbot_send(env, chat, "\u{274C} Faylni kanalga ko'chirib bo'lmadi (bot kanalda admin ekanini tekshiring). Qayta yuboring.", Some(keyboard())).await;
        return true;
    };
    let caption = msg["caption"].as_str().unwrap_or("").trim().to_string();
    let name: String = if caption.is_empty() { fname } else { caption.lines().next().unwrap_or("").to_string() }.chars().take(120).collect();
    let folder = if caption.lines().count() > 1 { safe_folder(&caption.lines().skip(1).collect::<Vec<_>>().join("/")) } else { String::new() };
    let ins = turso_exec(env,
        "INSERT INTO drive_jobs (chat, name, folder, ch_msg, size, queued_at) VALUES (?,?,?,?,?,?) RETURNING id",
        vec![TursoArg::int(chat), TursoArg::text(&name), TursoArg::text(&folder), TursoArg::int(ch_msg),
             TursoArg::int(size), TursoArg::int(now_ms())]).await;
    let Some(id) = ins.ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "id")) else {
        let _ = encbot_api(env, "deleteMessage", json!({"chat_id": channel, "message_id": ch_msg})).await;
        encbot_send(env, chat, "\u{274C} Navbatga qo'yib bo'lmadi (baza xatosi). Qayta yuboring.", Some(keyboard())).await;
        return true;
    };
    let n = turso_exec(env, "SELECT COUNT(*) AS n FROM drive_jobs WHERE state IN ('queued','running')", vec![]).await
        .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "n")).unwrap_or(1);
    let kick = kick(env).await;
    encbot_send(env, chat, &format!(
        "\u{2705} Drive navbatiga qo'yildi: <b>#{id} {}</b>{}\n\u{1F4CB} Navbatda: {n} ta\n\n{kick}",
        html_escape(&short(&name)),
        if folder.is_empty() { String::new() } else { format!(" \u{2192} <code>{}</code>", html_escape(&folder)) }),
        Some(keyboard())).await;
    true
}

/// Navbatda ish bo'lsa-yu, hech kim ishlamayotgan bo'lsa — `drive.yml` ni ishga tushiradi.
pub(crate) async fn kick(env: &Env) -> String {
    let now = now_ms();
    let res = turso_exec(env,
        "SELECT
           (SELECT COUNT(*) FROM drive_jobs WHERE state='queued' OR (state='running' AND lease_until<=?)) AS pending,
           (SELECT COUNT(*) FROM drive_jobs WHERE state='running' AND lease_until>?) AS active",
        vec![TursoArg::int(now), TursoArg::int(now)]).await;
    let Some(r) = res.ok().and_then(|r| first_row(&r)) else {
        return "\u{26A0}\u{FE0F} Drive navbatini o'qib bo'lmadi.".into();
    };
    if jint(&r, "active") > 0 {
        return "\u{2699}\u{FE0F} Drive yuklash ishlayapti \u{2014} navbatdagilar ketma-ket yuklanadi.".into();
    }
    if jint(&r, "pending") == 0 {
        return String::new();
    }
    let repo = tg_secret(env, "GH_REPO");
    if !repo.contains('/') {
        return "\u{26A0}\u{FE0F} GH_REPO o'rnatilmagan \u{2014} Actions ishga tushirilmadi.".into();
    }
    match gh_workflow_busy(env, &repo, DRIVE_WORKFLOW).await {
        Ok(true) => return "\u{23F3} Drive yuklash (GitHub Actions) ishga tushmoqda \u{2014} biroz kuting.".into(),
        Ok(false) => {}
        Err(e) => return e,
    }
    // Ikki joydan bir vaqtda ikkita run ochilmasin — atomik belgi.
    let claim = turso_exec(env,
        "INSERT INTO app_config (cfg_key,cfg_value) VALUES ('drive_kicked_at', ?)
         ON CONFLICT(cfg_key) DO UPDATE SET cfg_value=excluded.cfg_value
           WHERE CAST(app_config.cfg_value AS INTEGER) < ?
         RETURNING cfg_key",
        vec![TursoArg::text(&now.to_string()), TursoArg::int(now - 3 * 60 * 1000)]).await;
    if !claim.ok().and_then(|r| first_row(&r)).is_some() {
        return "\u{23F3} Drive yuklash hozirgina ishga tushirilgan \u{2014} biroz kuting.".into();
    }
    match gh_api(env, Method::Post,
        &format!("/repos/{repo}/actions/workflows/{DRIVE_WORKFLOW}/dispatches"),
        Some(json!({"ref": "main"}))).await {
        Ok((204, _)) => "\u{25B6}\u{FE0F} Drive yuklash boshlandi (GitHub Actions ishga tushirildi).".into(),
        Ok((code, v)) => format!("\u{26A0}\u{FE0F} Drive yuklash boshlanmadi (GitHub {code}): {}",
            html_escape(v["message"].as_str().unwrap_or(""))),
        Err(e) => format!("\u{26A0}\u{FE0F} Drive yuklash boshlanmadi: {}", html_escape(&e.to_string())),
    }
}

fn short(s: &str) -> String {
    let line = s.lines().next().unwrap_or("").trim();
    let mut o: String = line.chars().take(40).collect();
    if line.chars().count() > 40 {
        o.push('\u{2026}');
    }
    if o.is_empty() { "(nomsiz)".into() } else { o }
}

fn state_icon(job: &Value) -> &'static str {
    match job["state"].as_str().unwrap_or("") {
        "running" if jint(job, "lease_until") > now_ms() => "\u{2699}\u{FE0F}",
        "error" => "\u{274C}",
        _ => "\u{23F3}",
    }
}

/// "📋 Holat" — Drive bo'limida.
pub(crate) async fn status(env: &Env, chat: i64) {
    let rows = turso_exec(env,
        "SELECT id, name, folder, state, lease_until FROM drive_jobs ORDER BY queued_at ASC LIMIT 10", vec![]).await
        .map(|r| rows_of(&r)).unwrap_or_default();
    let last = config_get(env, "drive_last").await.unwrap_or_default();
    let last_txt = if last.is_empty() { String::new() } else { format!("\n\n\u{1F550} <b>Oxirgi yuklash:</b>\n{}", html_escape(&last)) };
    if rows.is_empty() {
        encbot_send(env, chat, &format!("\u{2601} <b>Drive Uploader</b>\n\n\u{1F4A4} Navbatdagi yuklash yo'q.{last_txt}"), Some(keyboard())).await;
        return;
    }
    let mut text = String::from("\u{2601} <b>Drive Uploader</b>\n\n");
    for r in &rows {
        text.push_str(&format!("{} <b>#{} {}</b>{}\n", state_icon(r), jint(r, "id"), html_escape(&short(r["name"].as_str().unwrap_or(""))),
            if r["folder"].as_str().unwrap_or("").is_empty() { String::new() } else { format!(" \u{2192} <code>{}</code>", html_escape(r["folder"].as_str().unwrap_or(""))) }));
    }
    text.push_str(&last_txt);
    encbot_send(env, chat, &text, Some(keyboard())).await;
}

/// "📋 Drive navbati": ishlar ro'yxati, inline o'chirish/qayta urinish tugmalari.
pub(crate) async fn queue_list(env: &Env, chat: i64) {
    let rows = turso_exec(env,
        "SELECT id, name, state, lease_until, error FROM drive_jobs ORDER BY queued_at ASC LIMIT 20", vec![]).await
        .map(|r| rows_of(&r)).unwrap_or_default();
    if rows.is_empty() {
        encbot_send(env, chat, "\u{1F4CB} Drive navbati bo'sh.", Some(keyboard())).await;
        return;
    }
    let mut kb: Vec<Vec<Value>> = Vec::new();
    let mut text = format!("\u{1F4CB} <b>Drive navbati</b> ({} ta)\n\n", rows.len());
    for r in &rows {
        let id = jint(r, "id");
        text.push_str(&format!("{} <b>#{id} {}</b>{}\n", state_icon(r), html_escape(&short(r["name"].as_str().unwrap_or(""))),
            if r["state"].as_str() == Some("error") { format!(" \u{2014} {}", html_escape(r["error"].as_str().unwrap_or(""))) } else { String::new() }));
        let mut row = vec![json!({"text": format!("\u{1F5D1} #{id}"), "callback_data": format!("gd:{id}")})];
        if r["state"].as_str() == Some("error") {
            row.push(json!({"text": format!("\u{1F501} #{id}"), "callback_data": format!("gy:{id}")}));
        }
        kb.push(row);
    }
    encbot_send(env, chat, &text, Some(json!({"inline_keyboard": kb}))).await;
}

/// Inline tugmalar: gd (o'chirishni so'rash), gv (o'chirish), gn (bekor), gy (qayta urinish).
pub(crate) async fn on_callback(env: &Env, chat: i64, data: &str) -> bool {
    let mut it = data.split(':');
    let kind = it.next().unwrap_or("");
    if !matches!(kind, "gd" | "gv" | "gn" | "gy") {
        return false;
    }
    let id: i64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    match kind {
        "gd" => encbot_send(env, chat, &format!("\u{1F5D1} #{id} Drive ishi o'chirilsinmi?"), Some(json!({"inline_keyboard": [[
            {"text": "\u{2705} Ha, o'chirish", "callback_data": format!("gv:{id}")},
            {"text": "\u{274C} Yo'q", "callback_data": format!("gn:{id}")},
        ]]}))).await,
        "gv" => {
            let job = turso_exec(env, "DELETE FROM drive_jobs WHERE id=? RETURNING ch_msg", vec![TursoArg::int(id)]).await
                .ok().and_then(|r| first_row(&r));
            match job {
                Some(j) => {
                    channel_cleanup(env, jint(&j, "ch_msg")).await;
                    encbot_send(env, chat, &format!("\u{1F5D1} #{id} o'chirildi."), Some(keyboard())).await;
                }
                None => encbot_send(env, chat, &format!("#{id} allaqachon yo'q."), Some(keyboard())).await,
            }
        }
        "gn" => encbot_send(env, chat, "O'chirilmadi.", Some(keyboard())).await,
        _ => {
            let _ = turso_exec(env,
                "UPDATE drive_jobs SET state='queued', attempts=0, error='', runner='', lease_until=0 WHERE id=? AND state='error'",
                vec![TursoArg::int(id)]).await;
            let kick = kick(env).await;
            encbot_send(env, chat, &format!("\u{1F501} #{id} yana navbatga qo'yildi.\n\n{kick}"), Some(keyboard())).await;
        }
    }
    true
}

/// Ish tugagach kanaldagi nusxa o'chadi.
async fn channel_cleanup(env: &Env, ch_msg: i64) {
    let channel = tg_channel_id(env);
    if channel == 0 || ch_msg <= 0 {
        return;
    }
    let _ = encbot_api(env, "deleteMessage", json!({"chat_id": channel, "message_id": ch_msg})).await;
}

// ── Actions (`drive.yml` -> `tool/drive/drive.py`) ─────────────

fn status_head(id: i64, name: &str, attempt: i64) -> String {
    format!("\u{2601} <b>Drive #{id}: {}</b>{}", html_escape(&short(name)),
        if attempt > 1 { format!(" (urinish {attempt})") } else { String::new() })
}

async fn own(env: &Env, b: &Value) -> Option<Value> {
    let runner = b["runner"].as_str().unwrap_or("");
    if runner.is_empty() {
        return None;
    }
    turso_exec(env, "SELECT * FROM drive_jobs WHERE id=? AND runner=? AND state='running'",
        vec![TursoArg::int(jint(b, "id")), TursoArg::text(runner)]).await
        .ok().and_then(|r| first_row(&r))
}

async fn edit_status(env: &Env, chat: i64, msg: i64, html: &str) {
    if msg > 0 {
        let _ = encbot_api(env, "editMessageText", json!({
            "chat_id": chat, "message_id": msg, "text": html, "parse_mode": "HTML",
        })).await;
    }
}

pub(crate) async fn route(mut req: Request, env: &Env, path: &str, method: Method) -> Result<Response> {
    let now = now_ms();
    // Brauzer qaytishi: Google OAuth code shu yerga keladi (X-Encode-Token TALAB QILINMAYDI — oddiy foydalanuvchi brauzeri).
    // Brauzer qaytishi: Google OAuth code shu yerga keladi (X-Encode-Token TALAB QILINMAYDI — oddiy foydalanuvchi brauzeri).
    if path == OAUTH_PATH && method == Method::Get {
        let url = req.url()?;
        let qp = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.to_string()).unwrap_or_default();
        let (code, state) = (qp("code"), qp("state"));
        let want = config_get(env, "drive_state").await.unwrap_or_default();
        let chat: i64 = state.split(':').next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let page = |title: &str, ok: bool| -> Result<Response> {
            let color = if ok { "#0a7d33" } else { "#c0262c" };
            let mut resp = Response::from_bytes(format!(
                "<html><head><meta charset=\"utf-8\"><title>Drive</title></head>\
                 <body style=\"font-family:sans-serif;text-align:center;padding-top:60px\">\
                 <h1 style=\"color:{color}\">{title}</h1><p>Telegram botiga qaytishingiz mumkin.</p></body></html>").as_bytes().to_vec())?;
            let _ = resp.headers_mut().set("Content-Type", "text/html; charset=utf-8");
            Ok(resp)
        };
        if code.is_empty() {
            return page("\u{274C} Ruxsat berilmadi", false);
        }
        if state.is_empty() || state != want || chat <= 0 {
            return page("\u{274C} Havola eskirgan \u{2014} botda \"\u{1F511} Drive'ni ulash\" ni yana bosing", false);
        }
        // Kalitlar REPODA (Actions'da) saqlanadi (session.enc naqshi): kod shifrlanib
        // `drive_link.yml` ga beriladi — u token oladi va `drive_token.enc` qilib commit qiladi.
        let redirect = config_get(env, "drive_redirect").await.unwrap_or_default();
        let payload = json!({"code": code, "chat": chat, "redirect": redirect}).to_string();
        let Some(sealed) = drive_seal(env, &payload) else {
            return page("\u{274C} Shifrlashda xato \u{2014} botda qayta urinib ko'ring", false);
        };
        let repo = tg_secret(env, "GH_REPO");
        if !repo.contains('/') {
            encbot_send(env, chat, "\u{274C} GH_REPO o'rnatilmagan \u{2014} Actions ishga tushirilmadi.", Some(keyboard())).await;
            return page("\u{274C} GH_REPO yo'q", false);
        }
        match gh_api(env, Method::Post,
            &format!("/repos/{repo}/actions/workflows/drive_link.yml/dispatches"),
            Some(json!({"ref": "main", "inputs": {"d": sealed}}))).await {
            Ok((204, _)) => {
                config_put(env, "drive_state", "").await;
                return page("\u{23F3} Ruxsat qabul qilindi \u{2014} token olinmoqda, tayyor bo'lsa botga xabar keladi", true);
            }
            Ok((code, v)) => {
                let msg = format!("GitHub {code}: {}", v["message"].as_str().unwrap_or(""));
                encbot_send(env, chat, &format!("\u{274C} Drive ulash ishga tushmadi: <code>{}</code>", html_escape(&msg)), Some(keyboard())).await;
                return page("\u{274C} Ishga tushirilmadi \u{2014} botda qayta urinib ko'ring", false);
            }
            Err(e) => {
                encbot_send(env, chat, &format!("\u{274C} Drive ulash ishga tushmadi: <code>{}</code>", html_escape(&e.to_string())), Some(keyboard())).await;
                return page("\u{274C} Ishga tushirilmadi \u{2014} botda qayta urinib ko'ring", false);
            }
        }
    } else {
        if !encode_token_ok(&req, env) {
            return json_resp(&json!({"error": "unauthorized"}), 401);
        }
        if method != Method::Post {
            return err404("topilmadi");
        }
    }
    let b: Value = req.json().await.unwrap_or(json!({}));

    if path == "/api/drive/claim" {
        let runner = b["runner"].as_str().unwrap_or("").trim().to_string();
        if runner.is_empty() || runner.len() > 64 {
            return json_resp(&json!({"error": "runner"}), 400);
        }
        let channel = tg_channel_id(env);
        for _ in 0..5 {
            let res = turso_exec(env,
                "SELECT * FROM drive_jobs WHERE state='queued' OR (state='running' AND lease_until<=?)
                  ORDER BY queued_at ASC LIMIT 1", vec![TursoArg::int(now)]).await?;
            let Some(job) = first_row(&res) else {
                return ok(json!({"none": true}));
            };
            let id = jint(&job, "id");
            let name = job["name"].as_str().unwrap_or("").to_string();
            let chat = jint(&job, "chat");
            if jint(&job, "attempts") >= DRIVE_MAX_ATTEMPTS {
                let _ = turso_exec(env,
                    "UPDATE drive_jobs SET state='error', runner='', lease_until=0, error=? WHERE id=?",
                    vec![TursoArg::text(&format!("{DRIVE_MAX_ATTEMPTS} marta urinildi")), TursoArg::int(id)]).await;
                encbot_send(env, chat, &format!(
                    "\u{274C} Drive yuklash bajarilmadi: <b>#{id} {}</b> \u{2014} {DRIVE_MAX_ATTEMPTS} marta urinildi.\n\
                     \u{1F4CB} Drive navbatidan qayta urinish yoki o'chirish mumkin.", html_escape(&short(&name))), None).await;
                continue;
            }
            let got = turso_exec(env,
                "UPDATE drive_jobs SET state='running', runner=?, lease_until=?, attempts=attempts+1
                  WHERE id=? AND (state='queued' OR (state='running' AND lease_until<=?))
                  RETURNING attempts",
                vec![TursoArg::text(&runner), TursoArg::int(now + DRIVE_LEASE_MS), TursoArg::int(id), TursoArg::int(now)]).await?;
            let Some(got) = first_row(&got) else {
                continue;
            };
            if !drive_linked(env).await {
                let _ = turso_exec(env,
                    "UPDATE drive_jobs SET state='error', runner='', lease_until=0, error=? WHERE id=?",
                    vec![TursoArg::text("Drive ulanmagan \u{2014} \u{1F511} Drive'ni ulash tugmasini bosing"), TursoArg::int(id)]).await;
                encbot_send(env, chat, &format!(
                    "\u{274C} Drive: <b>#{id} {}</b> \u{2014} Drive hali ulanmagan.\n\u{1F511} Drive'ni ulash tugmasini bosib, keyin \u{1F4CB} Drive navbatidan qayta urining.",
                    html_escape(&short(&name))), None).await;
                continue;
            }
            let head = status_head(id, &name, jint(&got, "attempts"));
            let status_msg = encbot_api(env, "sendMessage", json!({
                "chat_id": chat, "parse_mode": "HTML", "text": format!("{head}\n\n\u{23F3} boshlanmoqda..."),
            })).await.ok().and_then(|v| v["message_id"].as_i64()).unwrap_or(0);
            return ok(json!({"channel": channel, "status_msg": status_msg,
                "job": {
                    "id": id, "chat": chat, "name": name, "folder": job["folder"].as_str().unwrap_or(""),
                    "ch_msg": jint(&job, "ch_msg"), "attempt": jint(&got, "attempts"),
                }}));
        }
        return ok(json!({"none": true}));
    }

    // Jonli holat: holat xabarini tahrirlaydi. Bazaga tegmaydi.
    if path == "/api/drive/progress" {
        let text: String = b["text"].as_str().unwrap_or("").chars().take(3000).collect();
        let (chat, msg) = (jint(&b, "chat"), jint(&b, "status_msg"));
        if !text.is_empty() && chat != 0 && msg > 0 {
            let head = status_head(jint(&b, "id"), b["name"].as_str().unwrap_or(""), jint(&b, "attempt"));
            edit_status(env, chat, msg, &format!("{head}\n\n{}", html_escape(&text))).await;
        }
        return ok_nostore(json!({"ok": true}));
    }

    // Workflow oxirida: navbatda yana ish bormi (bo'lsa yangi run ochiladi).
    if path == "/api/drive/peek" {
        let n = turso_exec(env,
            "SELECT COUNT(*) AS n FROM drive_jobs WHERE state='queued' OR (state='running' AND lease_until<=?)",
            vec![TursoArg::int(now)]).await.ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "n")).unwrap_or(0);
        return ok_nostore(json!({"pending": n}));
    }

    // Yuborishdan oldin: ish hali shu run'nikimi (admin o'chirmaganmi).
    if path == "/api/drive/check" {
        return match own(env, &b).await {
            Some(_) => ok(json!({"ok": true})),
            None => json_resp(&json!({"error": "lost"}), 409),
        };
    }

    if path == "/api/drive/finish" {
        let Some(job) = own(env, &b).await else {
            return json_resp(&json!({"error": "lost"}), 409);
        };
        let id = jint(&job, "id");
        let chat = jint(&job, "chat");
        let name = job["name"].as_str().unwrap_or("").to_string();
        let folder = job["folder"].as_str().unwrap_or("").to_string();
        let status_msg = jint(&b, "status_msg");
        let say = |line: String| format!("{}\n\n{line}", status_head(id, &name, jint(&job, "attempts")));
        if b["ok"].as_bool() == Some(true) {
            let link: String = b["link"].as_str().unwrap_or("").chars().take(300).collect();
            let size = jint(&b, "size");
            if !link.is_empty() {
                config_put(env, "drive_last", &format!("#{} {} \u{2014} {}", short(&name),
                    if folder.is_empty() { String::new() } else { format!("[{}] ", folder) }, link)).await;
            }
            if status_msg > 0 {
                edit_status(env, chat, status_msg, &say(format!(
                    "\u{2705} Drive'ga yuklandi\n\u{1F4E6} {} \u{2192} {}\n\u{1F517} {}",
                    jint(&b, "src_size") as f64 / 1048576.0, size as f64 / 1048576.0, html_escape(&link)))).await;
            }
            channel_cleanup(env, jint(&job, "ch_msg")).await;
            turso_exec(env, "DELETE FROM drive_jobs WHERE id=?", vec![TursoArg::int(id)]).await?;
            return ok(json!({"ok": true}));
        }
        let err = b["error"].as_str().unwrap_or("").chars().take(300).collect::<String>();
        if b["cancelled"].as_bool() == Some(true) {
            if status_msg > 0 {
                edit_status(env, chat, status_msg, &say("\u{23F8} Run to'xtatildi \u{2014} ish navbatga qaytdi".to_string())).await;
            }
            turso_exec(env,
                "UPDATE drive_jobs SET state='queued', runner='', lease_until=0, attempts=MAX(attempts-1,0) WHERE id=?",
                vec![TursoArg::int(id)]).await?;
            return ok(json!({"ok": true}));
        }
        let fatal = b["fatal"].as_bool() == Some(true) || jint(&job, "attempts") >= DRIVE_MAX_ATTEMPTS;
        if status_msg > 0 {
            edit_status(env, chat, status_msg, &say(format!(
                "{} xato: {}", if fatal { "\u{274C}" } else { "\u{26A0}\u{FE0F}" }, html_escape(&err)))).await;
        }
        turso_exec(env, "UPDATE drive_jobs SET state=?, runner='', lease_until=0, error=? WHERE id=?",
            vec![TursoArg::text(if fatal { "error" } else { "queued" }), TursoArg::text(&err), TursoArg::int(id)]).await?;
        encbot_send(env, chat, &format!(
            "{} Drive: <b>#{id} {}</b> \u{2014} <code>{}</code>\n{}",
            if fatal { "\u{274C}" } else { "\u{26A0}\u{FE0F}" }, html_escape(&short(&name)), html_escape(&err),
            if fatal { "To'xtadi. \u{1F4CB} Drive navbatidan qayta urinish yoki o'chirish mumkin." }
            else { "Keyinroq yana urinib ko'riladi." }), None).await;
        return ok(json!({"ok": true}));
    }

    // Actions (`link.py`) token olgach: bayroq + botga xabar. Drive kalitlari REPODA.
    if path == "/api/drive/linked" {
        let chat = jint(&b, "chat");
        if chat <= 0 {
            return json_resp(&json!({"error": "chat"}), 400);
        }
        if b["ok"].as_bool() == Some(true) {
            config_put(env, "drive_linked", "1").await;
            encbot_send(env, chat,
                "\u{2705} <b>Drive ulandi!</b>\n\nEndi fayl yuborsangiz, Google Drive'ga yuklanadi.",
                Some(keyboard())).await;
            return ok(json!({"ok": true}));
        }
        let err: String = b["error"].as_str().unwrap_or("").chars().take(300).collect();
        config_put(env, "drive_linked", "").await;
        encbot_send(env, chat,
            &format!("\u{274C} Drive ulanmadi: <code>{}</code>\n\u{1F511} Drive'ni ulash ni yana bosing.", html_escape(&err)),
            Some(keyboard())).await;
        return ok(json!({"ok": true}));
    }

    // Diagnostika (faqat uzunliklar — qiymatlar chiqmaydi): kalitlar worker'da bormi.
    if path == "/api/drive/diag" {
        return ok(json!({
            "client_id_len": tg_secret(env, "DRIVE_CLIENT_ID").chars().count(),
            "linked": drive_linked(env).await,
        }));
    }

    err404("topilmadi")
}
