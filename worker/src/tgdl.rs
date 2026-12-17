// ══════════════════════════════════════════════════════════════
//  TG DOWNLOAD — kodlash botining "⬇️ TG Download" bo'limi
// ══════════════════════════════════════════════════════════════
//
// TALAB (foydalanuvchi): tugma bosilgach bot Telegram havolasini so'raydi. Bitta xabarda IXTIYORIY CHAND havola
// bo'lishi mumkin (qatorlar/bo'sh joylar bilan ajratilgan) — ularning hammasi ajratilib navbatga tushadi.
// Har havola ikkinchi GitHub akkauntdagi ALOHIDA workflow bilan (`tgdl.yml`, shablon `tool/tgdl/tgdl.workflow.yml`)
// yuklanadi: u ASOSIY akkauntni va "🗂 Yuklovchi sessiyalar" (tool/encode/pool/*.enc) akkauntlarini KETMA-KET
// urinib ko'radi — havola qaysi akkauntda ochilsa, o'sha yuklaydi va faylni asosiy akkauntning
// HAVOLA YUBORILGAN BOT CHATIGA yuboradi (`tool/tgdl/tgdl.py`).
//
// OQIM: havola(lar) `tgdl_q` navbatiga (JSON) tushadi -> workflow dispatch -> skript `/api/tgdl/claim` bilan
// bir havolani oladi, yuklaydi, `/api/tgdl/report` bilan natijani yuboradi va navbat bo'shaguncha davom etadi.
//
// Suhbat holati: `app_config.encbot_mode = tgdl`.

use super::*;

pub(crate) const BTN: &str = "\u{2B07}\u{FE0F} TG Download";
const WORKFLOW: &str = "tgdl.yml";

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

/// Navbat (`tgdl_q`): `[{"id":1,"link":"..."}]`. `add` — oxiriga qo'shadi, qaytaradi: navbat uzunligi.
async fn q_add(env: &Env, links: &[String]) -> usize {
    let mut q: Vec<Value> = config_get(env, "tgdl_q").await
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    let mut next = config_get(env, "tgdl_next").await.and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0) + 1;
    for l in links {
        q.push(json!({"id": next, "link": l}));
        next += 1;
    }
    config_put(env, "tgdl_next", &next.to_string()).await;
    config_put(env, "tgdl_q", &serde_json::to_string(&q).unwrap_or_default()).await;
    q.len()
}

/// Navbatdan bir havolani oladi (birinchi). Bo'sh — `None`. Workflow (`/api/tgdl/claim`) chaqiradi;
/// bitta vaqtda bitta run ishlagani uchun (`concurrency` guruhi) poyga bo'lmaydi.
async fn q_pop(env: &Env) -> Option<String> {
    let mut q: Vec<Value> = config_get(env, "tgdl_q").await
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    if q.is_empty() {
        return None;
    }
    let first = q.remove(0);
    config_put(env, "tgdl_q", &serde_json::to_string(&q).unwrap_or_default()).await;
    first["link"].as_str().map(String::from)
}

pub(crate) async fn menu(env: &Env, chat: i64) {
    config_put(env, "encbot_mode", "tgdl").await;
    config_put(env, "post_edit", "").await;
    encbot_send(env, chat,
        "\u{2B07}\u{FE0F} <b>TG Download</b>\n\n\
         Telegram havola(lar)ni yuboring \u{2014} bitta xabarda istalgan miqdorda bo'lishi mumkin \
         (masalan: <code>https://t.me/c/123456789/42</code>, <code>https://t.me/kanalnomi/7</code> \u{2014} qatorlarga yozing).\n\n\
         Har havola ASOSIY akkaunt va <b>Yuklovchi sessiyalar</b> akkauntlari bilan ketma-ket urinib ko'riladi \u{2014} \
         qaysi akkaunt ochsa, o'sha yuklab, faylni xuddi o'zidek (thumbnail va asl izohi bilan) SHU BOT CHATIGA yuboradi.\n\
         Navbat bo'shaguncha yuklanaveradi \u{2014} yangi havolalar yuboraversangiz bo'ladi.",
        Some(encbot_keyboard(vec![
            vec![ENCBOT_BTN_STATUS.to_string()],
            vec![postbot::BTN_HOME.to_string()],
        ]))).await;
}

/// "📋 Holat": navbatdagi havolalar, workflow holati va oxirgi natija.
pub(crate) async fn status(env: &Env, chat: i64) {
    let q: Vec<Value> = config_get(env, "tgdl_q").await
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    let last = config_get(env, "tgdl_last").await.unwrap_or_default();
    let last_txt = if last.is_empty() { String::new() } else { format!("\n\n\u{1F550} <b>Oxirgi natija:</b>\n{}", html_escape(&last)) };
    let mut text = format!("\u{2B07}\u{FE0F} <b>TG Download</b>\n\n");
    if q.is_empty() {
        text.push_str("\u{1F4A4} Navbat bo'sh \u{2014} hozir yuklanayotgan havola yo'q.");
    } else {
        text.push_str(&format!("\u{1F4CB} Navbatda <b>{}</b> ta havola:\n", q.len()));
        for (i, item) in q.iter().take(15).enumerate() {
            let l = item["link"].as_str().unwrap_or("");
            text.push_str(&format!("  {}. {}\n", i + 1, html_escape(&short(l))));
        }
        if q.len() > 15 {
            text.push_str(&format!("  ... va yana {}\n", q.len() - 15));
        }
        let repo = tg_secret(env, "GH_REPO");
        if repo.contains('/') {
            match gh_workflow_busy(env, &repo, WORKFLOW).await {
                Ok(true) => text.push_str("\n\u{2699}\u{FE0F} Yuklash workflow'i ishlayapti \u{2014} navbatdagi havolalar ketma-ket yuklanadi."),
                Ok(false) => text.push_str("\n\u{23F3} Workflow hozir ishlamayapti \u{2014} keyingi havola yuborilganda yoki bir necha daqiqada o'zi ishga tushadi."),
                Err(e) => text.push_str(&format!("\n\u{26A0}\u{FE0F} Actions holatini o'qib bo'lmadi: {e}")),
            }
        }
    }
    text.push_str(&last_txt);
    encbot_send(env, chat, &text, Some(encbot_keyboard(vec![
        vec![ENCBOT_BTN_STATUS.to_string()],
        vec![postbot::BTN_HOME.to_string()],
    ]))).await;
}

/// tgdl rejimidagi xabar: havola(lar) qabul qilish. `true` — ishlandi.
pub(crate) async fn on_message(env: &Env, msg: &Value, chat: i64) -> bool {
    let text = msg["text"].as_str().unwrap_or("").trim().to_string();
    let links = links_of(&text);
    if links.is_empty() {
        encbot_send(env, chat,
            "\u{26A0}\u{FE0F} Havola topilmadi. Telegram havolasini yuboring \u{2014} \
             <code>https://t.me/c/123456789/42</code> yoki <code>https://t.me/kanalnomi/7</code> shaklida. \
             Bitta xabarda bir nechta havola ham bo'lishi mumkin.", None).await;
        return true;
    }
    let n = q_add(env, &links).await;
    config_put(env, "tgdl_chat", &chat.to_string()).await;
    let repo = tg_secret(env, "GH_REPO");
    if !repo.contains('/') {
        encbot_send(env, chat, "\u{274C} GH_REPO o'rnatilmagan \u{2014} Actions ishga tushirilmadi.", None).await;
        return true;
    }
    let kick = match gh_workflow_busy(env, &repo, WORKFLOW).await {
        Ok(true) => "\u{23F3} TG Download allaqachon ishlayapti \u{2014} navbatdagi havolalar o'sha run tomonidan yuklanadi.".to_string(),
        Ok(false) => {
            match gh_api(env, Method::Post, &format!("/repos/{repo}/actions/workflows/{WORKFLOW}/dispatches"), Some(json!({"ref": "main"}))).await {
                Ok((204, _)) => "\u{25B6}\u{FE0F} GitHub Actions ishga tushirildi \u{2014} 1\u{2013}2 daqiqada boshlanadi.".to_string(),
                Ok((code, v)) => format!("\u{274C} Workflow ishga tushmadi (GitHub {code}): {}", v["message"].as_str().unwrap_or("")),
                Err(e) => format!("\u{274C} Workflow ishga tushmadi: {e}"),
            }
        }
        Err(e) => format!("\u{274C} Actions holatini o'qib bo'lmadi: {e}"),
    };
    encbot_send(env, chat, &format!(
        "\u{2705} Qabul qilindi: <b>{}</b> ta havola navbatga qo'yildi (jami navbatda: <b>{}</b>).\n{kick}\n\
         \u{1F4E6} Fayllar ochgan akkaunt orqali yuklanib, xuddi shu bot chatiga yuboriladi (boshqa hech qayerda ko'rinmaydi).",
        links.len(), n), None).await;
    true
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

    // Workflow navbatdan BITTA havola oladi (bo'sh bo'lsa `link: ""` — run tugaydi). `bot` — KODLASH
    // PANEL BOTINING username'i (`encbot_token` orqali; `bot_username` asosiy ilova botini qaytaradi!):
    // yuklagan akkaunt faylni o'sha botning chatiga yuboradi, bot esa nusxasini adminga ko'chiradi.
    if path == "/api/tgdl/claim" {
        let link = q_pop(env).await.unwrap_or_default();
        let bot = match encbot_api(env, "getMe", json!({})).await {
            Ok(me) => me["username"].as_str().unwrap_or("").trim_start_matches('@').to_string(),
            Err(_) => String::new(),
        };
        return ok_nostore(json!({"link": link, "bot": bot}));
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
        for m in &ids {
            if let Err(e) = encbot_api(env, "copyMessage", json!({
                "chat_id": chat, "from_chat_id": from, "message_id": m,
            })).await {
                return json_resp(&json!({"error": e.to_string(), "failed_msg": m}), 500);
            }
        }
        // Nusxalar adminga bordi — bot chatidagi asl xabarlar ko'rinmasin.
        for m in &ids {
            let _ = encbot_api(env, "deleteMessage", json!({"chat_id": from, "message_id": m})).await;
        }
        return ok(json!({"ok": true, "delivered": ids.len()}));
    }

    // Skript natijasi: adminga xabar va "Holat" uchun oxirgi natija saqlanadi.
    if path == "/api/tgdl/report" {
        let text = b["text"].as_str().unwrap_or("").trim().to_string();
        let chat = config_get(env, "tgdl_chat").await
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|c| *c > 0)
            .unwrap_or(ADMIN_TELEGRAM_ID);
        if !text.is_empty() {
            config_put(env, "tgdl_last", &text).await;
            encbot_send(env, chat, &text, None).await;
        }
        return ok(json!({"ok": true}));
    }

    err404("topilmadi")
}
