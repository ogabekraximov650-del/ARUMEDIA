// ══════════════════════════════════════════════════════════════
//  KANALDAGI ESKI ASL VIDEO BO'LAKLARINI ASOSIY HISOB BILAN TOZALASH — ALOHIDA workflow
// ══════════════════════════════════════════════════════════════
//
// UZ: Anibla asl videosi Bot API bilan ALOHIDA kanalga (`ANIBLA_PARTS_CH`) ~18 MiB li bo'laklarda yuklanadi. Kodlash tugagach
//     (`tg_forget_file`) bo'laklar Bot API bilan o'chiriladi, LEKIN Bot API xabarni faqat 48 soat ichida o'chiradi: kodlash kechiksa
//     (navbat uzun, qayta urinish) bo'laklar kanalda qolib ketardi va `deleteMessages` buni JIM o'tkazib yuborardi.
//     Endi shu ALOHIDA workflow (`partdel.yml`, `avtoencode` repoda, shablon `tool/partdel/partdel.workflow.yml`) ASOSIY Telegram hisobi
//     bilan (u istalgan yoshdagi xabarni o'chira oladi) kanalni tozalaydi:
//   * worker uni cron (har 10 daqiqa) bilan: yangi bo'laklar o'chirilgan bo'lsa (`app_config.pdel_due`) yoki har 6 soatda bir marta ishga tushiradi;
//   * `/api/pdel/state` kanal raqamini va HOZIR KERAK bo'lgan (`tg_files` da qayd etilgan, ya'ni kodlanmagan asl videoning) xabar raqamlarini beradi;
//   * `tool/partdel/partdel.py` kanal tarixini o'qiydi va faqat "Bo'lak i/N" izohli, kerak bo'lmagan, 12 soatdan eski hujjatlarni o'chiradi.
// EN: Original-video parts live in a separate Bot-API channel. The Bot API can only delete messages younger than 48 h (and silently skips
//     the rest), so a separate workflow with the MAIN Telegram account garbage-collects the channel: it deletes part messages that are
//     not referenced by `tg_files` anymore and are older than 12 h.

use super::*;

const WORKFLOW: &str = "partdel.yml";
/// Ikki run orasidagi eng kam masofa va majburiy (kutilmagan qoldiqlar uchun) tekshiruv oralig'i.
const MIN_GAP_MS: i64 = 3 * 60 * 1000;
const FORCE_GAP_MS: i64 = 6 * 60 * 60 * 1000;

/// Hozir o'chirilgan bo'laklar belgisi: `tg_forget_file` qo'yadi, cron uni ko'radi (tashqi so'rovsiz — bitta baza yozuvi).
pub(crate) async fn mark_due(env: &Env) {
    config_put(env, "pdel_due", &now_ms().to_string()).await;
}

/// Cron: kerak bo'lsa `partdel.yml` ni ishga tushiradi. Natija matni (log uchun).
pub(crate) async fn tick(env: &Env) -> String {
    let now = now_ms();
    let get = |k: &'static str| async move { config_get(env, k).await.and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0) };
    let (due, last) = (get("pdel_due").await, get("pdel_kicked_at").await);
    if !(due > last || now - last > FORCE_GAP_MS) {
        return String::new();
    }
    if tg_secret(env, "ANIBLA_PARTS_CH").parse::<i64>().is_err() {
        return "ANIBLA_PARTS_CH yo'q".into();
    }
    let repo = tg_secret(env, "GH_REPO");
    if !repo.contains('/') {
        return "GH_REPO o'rnatilmagan".into();
    }
    match gh_workflow_busy(env, &repo, WORKFLOW).await {
        Ok(true) => return "partdel workflow'i ishlayapti".into(),
        Ok(false) => {}
        Err(e) => return e,
    }
    // Ikki joydan bir vaqtda ikkita run ochilmasin — atomik belgi.
    let claim = turso_exec(env,
        "INSERT INTO app_config (cfg_key,cfg_value) VALUES ('pdel_kicked_at', ?)
         ON CONFLICT(cfg_key) DO UPDATE SET cfg_value=excluded.cfg_value
           WHERE CAST(app_config.cfg_value AS INTEGER) < ?
         RETURNING cfg_key",
        vec![TursoArg::text(&now.to_string()), TursoArg::int(now - MIN_GAP_MS)]).await;
    if claim.ok().and_then(|r| first_row(&r)).is_none() {
        return "partdel workflow'i hozirgina ishga tushirilgan".into();
    }
    let res = gh_api(env, Method::Post, &format!("/repos/{repo}/actions/workflows/{WORKFLOW}/dispatches"), Some(json!({"ref": "main"}))).await;
    match res {
        Ok((204, _)) => "partdel workflow'i ishga tushirildi".into(),
        Ok((code, v)) => {
            // Ishga tushmadi (masalan, workflow fayli hali ko'chirilmagan): belgi qaytariladi — keyingi tikda qayta uriniladi.
            config_put(env, "pdel_kicked_at", &last.to_string()).await;
            format!("partdel workflow'i ishga tushmadi (GitHub {code}): {}", v["message"].as_str().unwrap_or(""))
        }
        Err(e) => {
            config_put(env, "pdel_kicked_at", &last.to_string()).await;
            format!("partdel workflow'i ishga tushmadi: {e}")
        }
    }
}

pub(crate) async fn route(mut req: Request, env: &Env, path: &str, method: Method) -> Result<Response> {
    if !encode_token_ok(&req, env) {
        return json_resp(&json!({"error": "unauthorized"}), 401);
    }
    if method != Method::Post {
        return err404("topilmadi");
    }
    let b: Value = req.json().await.unwrap_or(json!({}));

    // Kanal va HOZIR kerak bo'lgan xabarlar. Baza o'qilmasa XATO qaytadi (bo'sh ro'yxat emas): aks holda hammasi "keraksiz" bo'lib o'chib ketardi.
    if path == "/api/pdel/state" {
        let channel = tg_secret(env, "ANIBLA_PARTS_CH");
        let Ok(ch) = channel.parse::<i64>() else {
            return json_resp(&json!({"error": "ANIBLA_PARTS_CH yo'q"}), 503);
        };
        // `active`: `tg_files` dagi barcha Bot-API bo'laklari VA hali kodlanmagan (`queued`|`running`) ishlarning asl videolariga
        // tegishli bo'laklar — `tg_files` yozuvi tushib qolsa ham encode navbati videoga tegmasin.
        let res = turso_exec(env,
            "SELECT msg_id FROM tg_files WHERE msg_id >= ?1\
             \n UNION \
             \n SELECT t.msg_id FROM tg_files t\
             \n  WHERE EXISTS (SELECT 1 FROM encode_jobs j\
             \n                 WHERE j.state IN ('queued','running') AND j.origin <> ''\
             \n                   AND t.file_name LIKE j.origin || '.p%')",
            vec![TursoArg::int(BOT_OFFSET)]).await?;
        let active: Vec<i64> = rows_of(&res).iter().map(|r| jint(r, "msg_id") - BOT_OFFSET).filter(|m| *m > 0).collect();
        // `unsafe`: kodlash navbatida turgan asl videoning `tg_files` dagi yozuvlari YO'Q (bo'laklar manzili noma'lum).
        // Bunday holatda partdel hech narsa o'chirmaydi — aks holda kerakli bo'laklarni "keraksiz" deb o'chirib,
        // qismni to'liq qayta yuklashga tashlayveradi (Naruto aylanma sikli).
        let unsafe_jobs = turso_exec(env,
            "SELECT COUNT(*) AS n FROM encode_jobs j\
             \n WHERE j.state IN ('queued','running') AND j.origin LIKE 'orig_%'\
             \n   AND NOT EXISTS (SELECT 1 FROM tg_files t\
             \n                   WHERE t.file_name = j.origin OR t.file_name LIKE j.origin || '.p%')",
            vec![]).await
            .ok().and_then(|r| first_row(&r)).map(|r| jint(&r, "n")).unwrap_or(0);
        // `announce_channel`: e'lon kanali — u yerdagi (olib tashlangan lavha funksiyasidan qolgan) "preview.mp4" animatsiyalarini ham tozalash uchun.
        return ok_nostore(json!({"channel": ch, "active": active, "unsafe": unsafe_jobs > 0, "announce_channel": announce::channel(env)}));
    }

    // Run tugagach admin'ga qisqa hisobot (faqat nimadir o'chgan bo'lsa).
    if path == "/api/pdel/report" {
        let (deleted, scanned) = (jint(&b, "deleted"), jint(&b, "scanned"));
        if deleted > 0 {
            encode_notify(env, &format!("\u{1F9F9} Kanaldagi eski asl video bo'laklari tozalandi: {deleted} ta (tekshirildi: {scanned})." )).await;
        }
        return ok(json!({"ok": true}));
    }
    err404("topilmadi")
}
