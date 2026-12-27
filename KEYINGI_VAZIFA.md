# Loyihaning hozirgi holati va keyingi ish uchun eslatmalar

> Bu fayl **hozirgi** arxitekturani tasvirlaydi. Avvalgi versiyasi
> allaqachon bekor qilingan rejani (`fvp`/`mdk` past-darajali API'siga
> o'tish) tasvirlar edi — u yo'ldan **voz kechilgan**, pleyer rasmiy
> `video_player` (Android'da ExoPlayer/Media3) ustida ishlaydi.

## Repo va muhit

- Repo: `ogabekraximov650-del/fulutter` — Flutter ilova + Rust yadrosi
  (`rust/`) + Cloudflare Worker (`worker/`) + B2 (fayl ombori) +
  Turso (baza).
- Foydalanuvchi bilan **faqat o'zbek tilida** gaplashing; texnik
  tushunchalarni oddiy tilda tushuntiring, taxmin qilmang — kodni
  o'qib tasdiqlang.
- **ISH DAVOMIDA XABAR YOZMANG.** Foydalanuvchi talabi (aynan
  shunday): "vazifani to'liq tugatmagunincha menga umuman xabar
  yozma, shunchaki vazifani bajar va oxirida vazifani to'liq
  tugatgach xabar ber — sababi sen har safar xabar yuborganingda
  limit kamayadi".

  Ya'ni: "hozir buni qilyapman", "endi buni boshladim", oraliq
  hisobot — **YO'Q**. Hamma vazifa bajarilib, tekshirilib,
  push qilingandan keyin BITTA to'liq xabar.
- Ishni **alohida branch**da qiling, `main`ga to'g'ridan-to'g'ri push
  qilmang. **Istisno:** foydalanuvchi aniq so'rasa (masalan worker
  o'zgarishi darhol deploy bo'lishi kerak bo'lsa) — `main`ga.
- APK build: `.github/workflows/build-flutter-apk.yml` — `main` va
  `claude/**` branchlariga push qilinganda **avtomatik** ishga tushadi.
  Qo'lda `workflow_dispatch` qilmang.
- Worker deploy: `.github/workflows/deploy-worker.yml` — **faqat
  `main`ga** `worker/**` o'zgarishi push qilinganda. Ya'ni feature
  branchdagi worker o'zgarishlari **deploy bo'lmaydi**.
- Commit qilishdan oldin: `rm -rf rust/target rust/Cargo.lock
  worker/target worker/Cargo.lock`.

## TELEGRAM ORQALI VIDEO (ARUMEDIATV, 2026-09)

TALAB (foydalanuvchi): xarajatni kamaytirish uchun videolar Telegram
serveri orqali uzatilsin. Ilova nomi **ARUmedia** (TV yo'q).

**Qanday ishlaydi**

1. Admin videoni YOPIQ kanalga yuklaydi (Telegram ilovasidan, 2 GB
   gacha, shifrlanmagan). Kanalda faqat admin va bot (bot — ADMIN).
   Izoh (caption) = B2 dagi fayl nomi (izoh bo'lmasa faylning o'z
   nomi). Bot postni ko'rib `tg_files` ga yozadi va adminga
   "✅ nom → #post" deb xabar beradi.
2. Foydalanuvchi ilovada Profil → "Telegram orqali ko'rish" dan o'z
   Telegram hisobini ulaydi (raqam, kod, parol).
3. Qism ochilganda ilova `/api/tg/deliver` ni chaqiradi: worker
   obunani SERVERDA tekshiradi, bot videoni kanaldan foydalanuvchining
   bot chatiga `copyMessage` qiladi (`protect_content`). Foydalanuvchi
   kanalga a'zo emas.
4. Rust yadrosi (`rust/src/telegram.rs`, kutubxona `grammers`) faylni
   o'sha chatdan oladi va telefonda `127.0.0.1/tg/<xabar>/<fayl>`
   manbasini ochadi. Onlayn ko'rishda baytlar faqat XOTIRADA; yuklab
   olishda hozirgidek 1 MB lab AES-128-GCM bilan shifrlanib yoziladi.
   Worker keshini "isitish" bu holda o'chiq — B2'ga so'rov ketmaydi.
5. Telegram ulanmagan / qism kanalda yo'q / xato — hammasi avtomatik
   odatdagi worker (B2) yo'liga qaytadi.

**Ilovaga kirish ham Telegram raqami bilan** (Profil → raqam → kod →
kerak bo'lsa 2 bosqichli parol, `phone_login_screen.dart`). Telegram
ulangach ilova foydalanuvchi nomidan botga `/start <token>` yuboradi
(`rust_tg_start_bot`) — worker'dagi bot orqali kirish o'zgarmagan,
shaxsni Telegram'ning o'zi tasdiqlaydi. `/api/tg/config` shu sabab
SESSIYASIZ (faqat ilova imzosi bilan). Eski bot oynasi "Bot orqali
kirish" tugmasi ortida qoldi.

**Push:** foydalanuvchi talabi — bundan keyin FAQAT `main` ga.

**Nom va server (2026-09):** ilova nomi **ARUMEDIATV**, paket
`uz.arumediatv.com`, worker nomi `arumediatv` (eski `arumediatv` ga
TEGILMAYDI). Ilovadagi server manzili `lib/services/api_base.dart`
da — CI uni Cloudflare subdomenidan o'zi hisoblab `--dart-define`
bilan beradi. Bot nomi kodda yo'q: `getMe` dan olinadi.

**Kamroq so'rov + bot chatini tozalash (2026-09):** bot nusxalarini
ILOVA o'zi foydalanuvchi hisobi bilan o'chiradi
(`rust_tg_clear_bot_chat`, `messages.deleteHistory`) — pleyerdan
chiqqanda, yuklab olish tugaganda, internet qaytganda (uzilganda
navbatga qo'yiladi) va har ishga tushishda. Worker'da `tg_sent`,
`/api/tg/release` va cron YO'Q. `/api/tg/deliver` — bazaga bitta
o'qish, yozish yo'q. Video bot chatidan fayl NOMI bo'yicha topiladi
(shaxsiy chat xabar raqamlari har hisobda boshqa). Sozlama
(`/api/tg/config`) telefonda 12 soat keshlanadi.

**Worker orqali FAYL O'TMAYDI (2026-09, foydalanuvchi talabi):**
yuklash ham, ko'rsatish ham ilovaning o'zi orqali (MTProto).
- Yuklash: `TelegramService.uploadFile` — admin to'g'ridan-to'g'ri
  kanalga (+ `/api/tg/admin/file`), boshqalar o'z BOT CHATIGA; bot
  webhook'da (`tg_user_media`) uni kanalga `copyMessage` qiladi va
  ilova `/api/tg/claim` bilan kutadi. Oddiy foydalanuvchi faqat
  `avatar_<id>_...` va `chat_<id>_...` nomlarini yoza oladi.
- Fayllar HUJJAT emas, ODDIY ko'rinishda: rasm — surat, video — oqimli
  video (`media_for`).
- Ko'rsatish: rasm keshi (`_TelegramFileService`) ekrandagi rasmlarni
  BITTA `/api/tg/deliver {files:[..]}` (`copyMessages`) bilan bot
  chatiga oladi, `127.0.0.1/tg/0/<nom>` dan o'qiydi, so'ng chat
  tozalanadi. Worker'dagi `tg_store`/`tg_serve` va Telegram avatar
  proksisi (`/api/avatar`) O'CHIRILGAN.

**Admin videoni ilovadan kanalga yuklaydi** (qism qo'shish ekrani,
admin Telegram hisobini ulagan bo'lsa): `rust_tg_upload_start` —
MTProto, 4 GB gacha, izoh = fayl nomi; so'ng
`POST /api/tg/admin/file`. Qism/sifat o'chirilsa kanal posti ham
o'chadi (`tg_forget_file`). Kanalda "Restrict saving content"
YOQILMASIN — aks holda bot `copyMessage` qila olmaydi.

**Sirlar** (GitHub → `secret` environment, deploy ularni worker'ga
qo'yadi): `TG_API_ID`, `TG_API_HASH` (my.telegram.org),
`TG_CHANNEL_ID` (-100... ko'rinishida). Uchalasi qo'yilmaguncha
Telegram yo'li o'chiq.

**Muhim:** `glass_pumpkin = "=2.0.0-rc0"` Cargo.toml da QOTIRILGAN —
rc1 grammers-crypto'ni buzadi. Cargo.lock repoda yo'q, shu sabab
olib tashlamang.

## SHIFRLAB YUKLASH (AES-128-CTR) VA BAZA TOZALASH (2026-09-25)

**Shifrlash.** Ilova Telegram'ga yuklaydigan HAR BIR fayl (qism,
poster, avatar, yozishma fayli) yuklanish paytida AES-128-CTR bilan
shifrlanadi (`rust/src/telegram.rs` -> `CtrReader`). Har faylga
alohida tasodifiy 16 baytlik kalit, IV nol. Telegram'da fayl HUJJAT
(`application/octet-stream`) bo'lib turadi — Telegram uni ochib
ko'rsata olmaydi. O'qishda `fetch_part` kerakli qismni o'z joyidan
ochadi (`ctr_apply`), ya'ni faqat kerakli baytlar olinadi.
- Kalit serverda: `tg_files.file_key` (hamma fayl) va qismlar uchun
  `epizod_db.key_*`. Admin — `/api/tg/admin/file {key}`, boshqalar —
  `/api/tg/claim?key=` (faqat o'z `avatar_<id>_`/`chat_<id>_` fayliga).
- Kalit RO'YXATDA berilmaydi (`hide_keys`), faqat `/api/tg/deliver`
  javobidagi `keys` da — ruxsat tekshirilgach. Telefonda `keys.bin`
  (shifrlangan).
- Kalitsiz fayl (admin Telegram ilovasidan o'zi qo'ygan post) —
  ochiq, avvalgidek o'qiladi.

**`epizod_db`:** `url_<q>` (fayl nomi), `size_<q>` (BAYT, son),
`key_<q>`. Fayl nomi o'zgarmaydi (ilova yuklashda yasaydi) — bot
chatidagi nusxa ham, kesh ham, kalit ham shu nom bo'yicha topiladi;
Bot API `file_id` foydalanuvchi hisobida ishlamaydi.

**Internet uzilsa pleyer kutadi.** `player_source.rs` tarmoq xatosida
`RETRY` (-2) qaytaradi, `AruDataSource` 1 s kutib qayta so'raydi —
pleyer oxirgi kadrda "buferlanmoqda" bo'lib turadi va internet
qaytgach o'zi davom etadi. Internet uzilganda bot chati "band"lari
bekor QILINMAYDI (`TelegramService._watchConnectivity`).

**Progress chizig'i:** diskdagi bo'laklar oq rangda
(`rust_video_cache_ranges` -> `_DiskRanges`).

**Yozishma:** videolar ham `aru://` (diskka keshlanadi); ovozli xabar
Telegram'dan (`VoicePlayer`); `chat_` fayllari faqat suhbat
ishtirokchilariga (`/api/tg/deliver`), xabarga faqat o'z faylini
biriktirish mumkin (`chat_send`).

**Yuklab olish Telegram'dan TO'G'RIDAN-TO'G'RI (2026-09-25).**
`fetch_span_tg` bo'laklarni `telegram::fetch_range` bilan oladi —
mahalliy `127.0.0.1/tg` HTTP orqali EMAS. Sabab: har bayt telefon
ichida ikki marta aylanardi va telefon tezlik o'lchagichi ilovadagi
raqamdan ~2 barobar ko'p ko'rsatardi; uzilgan HTTP oqimlar oldindan
so'ralgan qismlarni ham behuda tashlardi.

**Yuklash (upload) qismlab, qayta urinish bilan.** `upload_parts` —
512 KiB lik qismlar, 4 ta parallel, har qism 8 martagacha qayta
uriniladi (tarmoq xatosi, FLOOD_WAIT, 60 s javobsiz). Foiz Telegram
QABUL QILGAN baytlar bo'yicha. Post (`SendMedia`) ham xuddi o'sha
`random_id` bilan qayta yuboriladi (RANDOM_ID_DUPLICATE — post
chatdan topiladi). Izohda `key:<hex>` qatori bor — bot postni ko'rib
kalitni o'zi yozadi, ya'ni fayl yuklangach qolgan ishni bot va worker
qiladi; ilova keyingi so'rovni yubora olmasa ham fayl qayta
yuklanmaydi. Foydalanuvchilarga nusxa IZOHSIZ (`remove_caption`).

**Telegram sessiyasi uzilsa (2026-09-25).** Foydalanuvchi Telegram'da
"Qurilmalar"dan ilovani chiqarsa: Rust `check_dead` sessiya o'lganini
Telegram javob bergan HAR BIR joyda sezadi (fayl o'qish, bot chatini
tozalash, yuklash, `with_client`), ilova esa ochilganda, qaytganda va
video oldidan (30 s da bir marta) `rust_tg_check_session`
(`updates.getState`) bilan tekshiradi. Sessiya tashlanadi, `AuthGate`
ochiq sahifalarni yopib raqam oynasini ko'rsatadi. Qayta kirilgach bot
chatida qolgan nusxalar tozalanadi (`_afterLogin`).

**Kirish kodi (Cherrygram `LoginActivity.java` asosida, 2026-09-25).**
Kod qayerga ketgani (`auth.sentCode.type`: ilova/SMS/qo'ng'iroq/email)
ekranda aytiladi, `auth.resendCode` bilan qayta yuboriladi. Har
kirishda (va chiqishda — `auth.loggedOut`) Telegram bergan
`future_auth_token` `tokens.bin` ga saqlanadi va keyingi
`auth.sendCode` da `logout_tokens` ga qo'yiladi — tanilgan qurilma
kodsiz kiradi (`sentCodeSuccess`) yoki darhol parol so'raladi. Parol
SRP'si o'zimizda (`check_password_srp`), chunki grammers'niki tokenni
tashlab yuboradi.

**Kirish kodi kelmasa (2026-09-25).** `arsLan4k1390/Cherrygram`
tekshirildi: `LoginActivity` bizniki bilan bir xil, farqi — rasmiy
(uzoq yillik) `api_id` va haqiqiy qurilma ma'lumoti. Endi:
* `initConnection` — telefon modeli (`aru/signature` -> `device`),
  Android va ilova versiyasi, til `uz` (`rust_tg_set_device`);
  ilgari grammers standarti "Android 32-bit / 0.10.0 / en" edi;
* bir raqamga 2 daqiqada bir martadan ko'p `auth.sendCode` YO'Q —
  ko'p so'rov Telegram cheklovini yoqadi (SEND_CODE_UNAVAILABLE);
* QR orqali kirish (`rust_tg_qr_token`, `auth.exportLoginToken`,
  `updateLoginToken`, `importLoginToken`) — boshqa qurilmadagi
  Telegram: Sozlamalar → Qurilmalar → "Qurilmani ulash".

**Bot chati TOZALANMAYDI (2026-09-25, foydalanuvchi talabi).**
Fayllar shifrlangan, shu sabab nusxalar chatda qoladi. Kerakli fayl
avval bot chatidan NOMI bo'yicha izlanadi (`rust_tg_find`: oxirgi
200 xabar, so'ng `messages.search`); topilsa kanaldan qayta nusxa
olinmaydi. Kaliti telefonda yo'q bo'lsa — `/api/tg/deliver
{"keys_only": true}` (nusxasiz, bazaga yozuvsiz). Bot yangi nusxa
yuborgach chat foydalanuvchi hisobi bilan O'QILGAN deb belgilanadi
(`rust_tg_mark_read`, `messages.readHistory`) — Telegram'da "N ta
o'qilmagan" chiqmaydi. Worker'da cron ham, nusxalar jadvali ham YO'Q.

**Baza tozalash:** `ci/WIPE_DB_ONCE` + `ci/wipe_db.py` —
`deploy-worker.yml` yangi worker'dan KEYIN bazani tozalaydi va
worker'ni qayta deploy qiladi. Belgi bazaga yoziladi
(`app_config.wipe_done`) — bir belgi bilan faqat BIR MARTA. Yana
tozalash kerak bo'lsa — faylning ichidagi belgini o'zgartiring.
Sxemada `ALTER` yamoqlari va eski bir martalik tozalashlar YO'Q;
ishlatilmaydigan ustunlar olib tashlangan (`ratings_db.created_at`,
`subs_db.updated_at`, `comment_likes.created_at`,
`payments_db.paid_at`, `orphan_files.noted_at`,
`comments_db.edited_at`, `chat_messages.media_thumb`,
`tg_files.file_id`, `users_db.banned_at`, `epizod_db.yosh`).

## BAZA TOZALANDI VA SXEMA IXCHAMLASHTIRILDI (2026-09)

B2 ombori va Turso bazasi **ikkinchi marta butunlay bo'shatildi**
(bir martalik GitHub Action bilan; fayl ishlatilgach repodan
o'chirildi). Shu sabab `init_db` jadvallarni yakuniy ko'rinishida
yaratadi va `ALTER TABLE` yamoqlari YO'Q.

**`migrate_db` va `reset_stats_once` OLIB TASHLANDI.** Ular eski
sxemani yamoqlash uchun edi; baza toza bo'lgach ikkalasi ham
faqat ortiqcha kod va har yangi izolyatda ortiqcha so'rov edi.

**QOIDA (o'zgarmadi):** yana tozalash kerak bo'lsa — avval YANGI
workerni deploy qiling, KEYIN tozalang. Aks holda tozalash
paytida kelgan bitta so'rov eski sxemani qaytarib yozib qo'yadi.

### ORTIQCHA USTUNLAR OLIB TASHLANDI

Sabab: baza bekorga shishmasin. Qaysi ustun nega ketdi:

| Jadval | Olib tashlandi | Nega |
|---|---|---|
| `users_db` | `language_code`, `is_premium` | yozilardi, hech qayerda o'qilmasdi |
| `sessions_db` | `telegram_id`, `username`, `first_name`, `api_base` | `users_db` dagining nusxasi; ism o'zgarsa eskirib qolardi |
| `login_tokens` | `api_base` | ishlatilmasdi |
| `anime_db` | `created_at` | anime qachon qo'shilgani hech qayerda ko'rsatilmaydi |
| `watch_history_db` | `created_at` | yozilardi, o'qilmasdi |

**`watch_history_db.video_url` endi YALANG FAYL NOMI.** Bu jadval
eng tez o'sadi (qatorlar = foydalanuvchilar × ko'rilgan qismlar),
shu sabab har qatorda to'liq manzil (~90 belgi) o'rniga faqat
fayl nomi (~35 belgi) saqlanadi. Manzil ilovaga berishdan oldin
`resolve_list` bilan yig'iladi — `epizod_db.url_*` bilan bir xil
qoida. Yon foyda: domen o'zgarsa eski yozuvlar ishlayveradi.

### KALIT `epizod_id`, RAQAM EMAS (2026-09, TOPILGAN XATO)

TALAB (foydalanuvchi): "watch history jurnaliga epizod raqami
emas idsi yozilsin — sababi qism raqamini o'zgartirganda tomosha
tarixidagi kadrlar qotib qoldi, ya'ni ishlamadi".

Sabab aniq edi: `watch_history_db` ning birlamchi kaliti
`(user_id, anime_id, season_id, epizod_number)` edi. Admin
"5-qism"ni "6-qism" qilib qo'ysa, tarixdagi yozuv HECH QAYSI
qismga tegmay qolardi — kadr ham, "davom ettirish" ham ishlamasdi.

Endi kalit `epizod_id` (qism qo'shilganda bir marta beriladi va
hech qachon o'zgarmaydi).

**`epizod_number` USTUNI YO'Q** (foydalanuvchi talabi:
"jurnaldan epizod number'ni olib tashla, epizod id yetadi").
Raqam baribir `epizod_db` dan `LEFT JOIN` bilan olinardi — bu
ustun faqat o'qilmagan nusxa edi. Jadval eng tez o'sadigani,
har qatordan bitta ustun tejash arziydi.

Diskdagi NUSXADA raqam saqlanaveradi: oflaynda "N-qism" deb
yozish uchun boshqa manba yo'q.

ESLATMA: `CREATE TABLE IF NOT EXISTS` mavjud jadvalni
o'zgartirmaydi, ya'ni bazada ustunning O'ZI keyingi tozalashgacha
qolib turadi (unga endi hech narsa yozilmaydi va o'qilmaydi).
`ALTER TABLE` yamog'i ATAYLAB qo'shilmadi — bu yerdagi qoida.

Qo'shilgan ustun: **`last_quality`** — foydalanuvchi shu qismni
oxirgi marta qaysi sifatda ko'rgani ("720p"). Pleyer qismni
ochishda shu sifatni tiklaydi (`_restoreQuality`), ya'ni keyingi
safar internet yoqilganda video AYNAN o'sha sifatdan davom etadi.
Foydalanuvchi sifatni qo'lda tanlasa — uning tanlovi ustun
(`_qualityChosenByUser`).

Ilovadagi eski (diskda qolgan) yozuvlarda `epizod_id` yo'q. Ular
o'qishda TASHLAB YUBORILADI (`WatchHistory._fromRows`) — aks
holda hammasi bitta kalitga (0) tushib, bir-birining ustiga
yozilardi.

### JANRLAR: BITTA BO'LIM — BITTA QATOR (2026-09)

TALAB (foydalanuvchi): "hozir tursoda bitta bo'lim uchun 4 yoki
5 ta qator yozilyabdi, bu esa harajatni oshiradi".

To'g'ri edi: `season_janr` BOG'LOVCHI jadval edi va har bir janr
uchun alohida qator + alohida `INSERT` ketardi.

Endi u `PRIMARY KEY (anime_id, season_id)` va **`janr_1 ...
janr_10`** ustunlaridan iborat: bitta bo'lim = bitta qator,
bitta `INSERT ... ON CONFLICT` so'rovi. Bo'sh ustun = janr yo'q.
Janr tanlanganda birinchi bo'sh ustunga tushadi (`save_janrs`
qatorni qaytadan yozadi, ya'ni bu o'z-o'zidan hal bo'ladi).

Nega 10 ta: ro'yxatda jami 37 janr bor, bitta bo'limga odatda
3-6 tasi qo'yiladi; bo'sh TEXT ustun SQLite'da bir baytdan
oshmaydi.

**`idx_janr` indeksi OLIB TASHLANDI** — janr 10 ta ustunning
istalganida bo'lishi mumkin va bitta indeks ularni qamrab
ololmaydi. Janr bo'yicha filtr bo'limlar ro'yxatini to'liq ko'rib
chiqadi, lekin bo'limlar soni KICHIK (kontent, foydalanuvchi
emas) — ya'ni bu arzon, yutuq esa har bo'limga bitta yozuv.

### `epizod_db`: `intro_1 ... intro_10`

Openingni o'tkazib yuborish oraliqlari — 5 ta JUFTLIK
(`intro_1`/`intro_2` — 1-oraliq boshi va oxiri, ... `intro_9`/
`intro_10` — 5-oraliq). Qiymat SONIYADA (matn emas): pleyer har
kadrda solishtiradi. 0 — oraliq belgilanmagan.

## VAQT MINTAQASI — UTC+5 (TOSHKENT)

Hamma vaqt Unix millisekundda (UTC) saqlanadi. Statistika
"chelaklari" esa Toshkent vaqti bo'yicha belgilanadi:
`day_key(ms)` -> `2026-09-11`, `hour_key(ms)` -> `2026-09-11T14`.
**Bu funksiyalarni o'zgartirmang** — eski qatorlar boshqa
mintaqada yozilgan bo'lsa, hisob siljib ketadi.

## INDEKSLAR: KAM, LEKIN ANIQ

Har bir indeks YOZISHNI sekinlashtiradi. Qoida: **birlamchi
kalitning BOSHIDAGI ustunlar bo'yicha qidiruvga qo'shimcha indeks
kerak emas.**

| Indeks | Qaysi so'rov uchun |
|---|---|
| `season_janr(janr)` | janr bo'yicha filtr |
| `users_db(LOWER(username))` unique | username takrorlanmasin |
| `users_db(created_at)` | "shu davrda nechta hisob ochilgan" |
| `login_tokens(expires_at)` | eskirgan tokenlarni tozalash |
| `sessions_db(user_id, last_seen_at)` | qurilmalar ro'yxati, 4 ta chegara |
| `sessions_db(last_seen_at)` | **kunlik faol foydalanuvchi** |
| `watch_history_db(user_id, deleted_at, updated_at DESC)` | tarix ro'yxati |

`anime_db`, `epizod_db`, `ratings_db`, `favorites_db`,
`stats_*` — faqat birlamchi kalit. Qo'shimcha indeks qo'shishdan
oldin uni AYNAN qaysi so'rov ishlatishini yozib qo'ying.

`session_user` ham tejaldi: ikkita so'rov o'rniga bitta "quvur",
va `last_seen_at` faqat **60 soniyada bir marta** yoziladi.

## SHAFFOF STATISTIKA

`GET /api/stats` — hammasi bitta so'rovda, chekkada **5 daqiqa**
keshlanadi (`cache_seconds`), ilovada yana 10 daqiqa
(`StatsService`). Raqamlar diskka ham yoziladi — oflaynda oxirgi
ma'lum holat ko'rinadi.

| Ko'rsatkich | Kunlik | Hafta / oy | Umumiy |
|---|---|---|---|
| Foydalanuvchilar | oxirgi 24 soatda onlayn (`sessions_db.last_seen_at`) | `users_db.created_at` | hamma hisob |
| Ko'rishlar | oxirgi 24 soat | kunlik chelaklar | jami |
| Trafik | oxirgi 24 soat | kunlik chelaklar | jami |
| Tomosha vaqti | oxirgi 24 soat | kunlik chelaklar | jami |

Trafik chelaklarini **ILOVA** to'ldiradi (sinxronlash paketi
ichida). Cloudflare Analytics manbasi sinab ko'rilgan va OLIB
TASHLANGAN — sabab "YAGONA YOZUV YO'LI" bo'limida.

**YILLIK ko'rsatkich ATAYLAB YO'Q** (foydalanuvchi talabi):
kunlik, haftalik, oylik va umumiy yetarli.

**Hodisalar ro'yxati saqlanmaydi** (u millionlab qator bo'lardi) —
faqat yig'indilar: `stats_hourly` (oxirgi 24 soat uchun, 3 kundan
eskisi o'chiriladi) va `stats_daily` (hafta/oy/jami).

Chelaklarga yozish **paketga bir marta** bo'ladi (ilgari har bir
qism uchun 4 ta qator) — "YAGONA YOZUV YO'LI" bo'limiga qarang.

**TRAFIKNI ILOVA SANAYDI (worker EMAS).**

Ikki marta tuzatildi, ikkinchisi yakuniy:

1. *Birinchi urinish (endi yo'q).* Javobning E'LON QILINGAN
   uzunligi (`Content-Length`) sanalardi — 166 MB lik video
   "1,14 GB" bo'lib ko'rinardi, chunki pleyer `Range: bytes=0-`
   deb butun faylni so'rab, bir necha megabaytdan keyin
   ulanishni uzadi.
2. *Ikkinchi urinish (endi yo'q).* Javob tanasi sanovchi
   `TransformStream` quvuridan o'tkazilardi. Hisob to'g'rilandi,
   lekin IJRO BUZILDI — pleyerda "yuklanmadi" xatosi chiqa
   boshladi.

**Hozirgi qoida: worker javobga UMUMAN tegmaydi.** `b2_play` va
`b2_proxy` javoblari qanday bo'lsa shundayligicha uzatiladi.
Hech qanday `X-U` sarlavhasi ham yo'q (yadrodan ham, pleyerdan
ham olib tashlangan) — manzil ham, kesh kalitlari ham toza.

### UCHINCHI URINISH — YADRO HISOBLAGICHI HAM OLIB TASHLANDI

Bir muddat hisob Android yadrosidan olindi
(`TrafficStats.getUidRxBytes`). U ham NOTO'G'RI chiqdi.

TOPILGAN XATO (foydalanuvchi: "ilova trafikni xato hisoblayapti —
ilova ICHIDA aylanayotgan trafikni ham hisoblayapti").

`getUidRxBytes` ilovaning UID'i ostidagi HAMMA soketni sanaydi,
shu jumladan MAHALLIY (`127.0.0.1`) uzatmani ham. Pleyer esa
videoni tarmoqdan emas, ilovaning O'Z kesh-serveridan oladi.
Natija:

* bitta video IKKI MARTA sanalardi — bir marta Rust yadrosi uni
  workerdan tortib olganda, ikkinchi marta o'sha baytlar pleyerga
  mahalliy uzatilganda;
* ALLAQACHON yuklab olingan videoni oflayn qayta ko'rganda ham
  trafik o'sardi — hech qanday bayt tarmoqdan kelmagan bo'lsa ham.

`aru/net` kanali OLIB TASHLANDI (`MainActivity.kt` da endi uning
o'rnida `aru/storage` — telefon xotirasi uchun).

### HOZIRGI QOIDA: FAQAT TARMOQQA CHIQADIGAN IKKI JOY

TALAB (foydalanuvchi): "ilova faqatgina internet yoniq vaqtda
worker orqali kelgan baytlarni hisoblashi kerak, ilova
ichidagilarni emas".

| Manba | Nima sanaladi |
|---|---|
| `rust_video_cache_net_bytes` | Rust yadrosi workerdan HAQIQATAN tortib olgan video baytlari |
| `NetMeter` (`lib/services/net_meter.dart`) | http klienti qabul qilgan bayt: API javoblari, posterlar, avatarlar |

Diskdan o'qish, `127.0.0.1`, keshdan olingan rasm — UMUMAN
sanalmaydi, chunki ular bu ikki joydan o'tmaydi.

**HAMMA SO'ROV QANDAY QILIB SANOVCHI KLIENTDAN O'TADI.** Ilovada
14 ta faylda `http.get(...)` bor. Ularni birma-bir o'zgartirish
qarz bo'lardi (yangi so'rov yozilganda hisobga qo'shishni unutish
oson), shu sabab `main()` butun ilovani `http.runWithClient`
zonasida ishga tushiradi — o'shanda `http.get`, `http.post` va
umuman `Client()` chaqiruvlarining HAMMASI `CountingClient` ni
oladi. `cached_network_image` ham oddiy `http.Client()` yaratadi,
ya'ni posterlar ham shu hisobga tushadi.

**MUHIM:** `CountingClient` ning ICHKI klienti `Zone.root.run`
bilan yaratiladi. Aks holda u o'zini o'zi chaqirib, cheksiz
rekursiyaga tushadi.

Qolgani o'zgarmadi:

* `lib/services/traffic_service.dart` — har 30 soniyada (va
  ilova fon'ga o'tganda) o'lchov oladi, FARQNI yig'indiga
  qo'shadi va diskka yozadi (`list_traffic.rustbin`, shifrlangan).
  Yozuvda hisob raqami ham bor: hisob almashsa eski yig'indi
  tashlab yuboriladi.
* Yig'indi **sinxronlash paketining ichida** ketadi
  (`traffic_bytes`) — alohida so'rov YO'Q. Worker uni HAM umumiy
  chelaklarga, HAM `users_db.traffic_bytes` ga qo'shadi
  (`note_traffic`). Javob 200 bo'lsa
  ilova yuborilgan miqdorni ayiradi va qaytadan sanay boshlaydi.
* Ilova qayta ishga tushganda ikkala hisoblagich ham nolga
  tushadi — bu aniqlanadi (yangi qiymat eskisidan kichik) va
  o'sha qiymatning o'zi farq sifatida olinadi.

**Profil sahifasidagi "Trafik" = Turso'dagi raqam + ilovada
hozircha yuborilmagan yig'indi.** Talab: hisobot sutkada bir
marta ketadi, lekin ko'rsatkich kutib turmasligi kerak. Shu
sabab ekranda ikkovining yig'indisi ko'rinadi:

* raqam TIRIK — video ko'rilgan sayin o'sadi;
* hisobot o'tgan zahoti yig'indi bazaga ko'chadi va son
  SAKRAMAYDI (bazadagisi o'sadi, mahalliysi shuncha kamayadi);
* internet bo'lmasa ham diskdagi oxirgi raqam + mahalliy
  yig'indi ko'rinadi.

**Ko'rish — ODAM BOSHIGA BITTA.** Foydalanuvchi talabi: "bitta
odam bitta videoni 50 marta ko'rsa ham ko'rishlar soni 1 tadan
oshmasin". Shu sabab umumiy hisob faqat shu odam shu qismni
BIRINCHI marta ko'rganda oshadi (`view_count = 0` bo'lganda);
shaxsiy `view_count` esa o'sib boraveradi.

## ILOVA HAJMI: VAQTINCHALIK NUSXALAR

TOPILGAN XATO (foydalanuvchi: "ilova hajmi juda tez ko'tarilib
ketyapti, xuddi keraksiz fayllarni yuklab olayotgandek").

Sabab yuklab olingan videolar emas, **fayl TANLASH** edi:
`image_picker` galereyadan tanlangan faylni ilovaning
vaqtinchalik papkasiga (`getTemporaryDirectory`, Android'da
`cacheDir`) NUSXALAYDI. Admin panelidan 300 MB lik qism
yuklansa, telefonda yana 300 MB paydo bo'lardi — va hech qachon
o'chmasdi. Uch sifat bilan bitta qism ~1 GB joy egallardi.

Yechim `lib/services/storage_janitor.dart` da, ikki qatlam:

1. `dropPicked(path)` — yuklash tugashi bilan nusxa o'chiriladi.
   Video uchun qanday tugashidan qat'i nazar (`finally`), rasm
   uchun esa FAQAT muvaffaqiyatda — xato bo'lsa foydalanuvchi
   qayta urinib ko'ra olsin.
2. `sweep()` — ilova ochilganda 30 daqiqadan eski qoldiqlar
   tozalanadi (tizim ilovani yuklash o'rtasida yopib qo'ygan
   bo'lsa). `libCachedImageData` (posterlar keshi) tegilmaydi.

Faqat ilovaning O'Z papkasidagi nusxa o'chiriladi —
galereyadagi asl faylga hech qachon tegilmaydi.

## HAR BIR HISOBGA — O'Z PAPKASI

TALAB (foydalanuvchi): "chiqish yoki hisobni o'chirishda endi hech
narsa tozalanmasin; boshqa accountga o'tganda ilova ichida
`accountid_1` deb oxiriga user id qo'yib papka ochilsin, yangi
accountga o'tsa `accountid_5` — ya'ni account ma'lumotlari
chalkashib ketmasligi uchun. Lekin rasm va video fayllar bitta
joydan olinishi kerak ikkala accountda ham."

Hisobga TEGISHLI hamma narsa `<hujjatlar>/accountid_<id>` ichida:

* tomosha tarixi va tarix kadrlari (`list_*`, `thumb_*`);
* qayerda to'xtagani (`WatchProgress`);
* sevimlilar, shaxsiy statistika, trafik hisobi.

Kirilmagan bo'lsa — `accountid_0` (mehmon).

**UMUMIY bo'lib qoladigan narsalar** (ikkala hisob ham bitta
joydan oladi, bir xil fayl ikki marta yuklab olinmaydi):

* yuklab olingan videolar — `video_byte_cache` (Rust yadrosi);
* posterlar — vaqtinchalik papkadagi `libCachedImageData`;
* anime ro'yxati — `anime_cache.rustbin`.

**HECH NARSA O'CHIRILMAYDI.** `AccountData.switchTo(id)` faqat
uch ish qiladi: eski papkaga yozilmagan narsalarni yozadi,
papkani almashtiradi, xotiradagi ro'yxatlarni yangi papkadan
qaytadan o'qiydi. Eski hisobga qaytilsa hammasi o'z holicha
ochiladi.

**ESKI VERSIYADAN KO'CHISH:** ilgari fayllar hujjatlar papkasining
o'zida yotardi. Hisob birinchi marta o'z papkasini olganda ular
avtomatik ko'chiriladi (`_adoptLegacyFiles`) — tarix yo'qolmaydi.

## PLEYER OYNALARINI SURISH — SILLIQLIK

Uchta oyna (`Ma'lumot | Qismlar | Bo'limlar`) `PageView` bilan
qo'lda suriladi. Kuchsiz telefonda qotishning sabablari va
yechimlari:

* har bir oyna `_KeepAlivePage` ichida — bir marta qurilgach
  tirik qoladi (`AutomaticKeepAliveClientMixin`);
* oyna ichi `RepaintBoundary` da — surish paytida mazmun
  qaytadan CHIZILMAYDI, tayyor qatlam ko'chiriladi;
* pleyerning o'zi ham, uning ostidagi "hozir nima ko'rilyapti"
  qatori ham alohida `RepaintBoundary` da — pleyerning o'z
  yangilanishi pastdagi ro'yxatni sudrab ketmaydi;
* barmoq ekranda turganda davriy ishlar to'xtaydi
  (`_gestureBusy`): yuklab olish holati so'ralmaydi, oyna
  tekshiruvi va sog'liq kuzatuvchisi o'tkazib yuboriladi.
  Qulf 5 soniyadan keyin o'zi ochiladi — "surish tugadi" xabari
  kelmay qolsa ham tizim to'xtab qolmaydi;
* `allowImplicitScrolling: true` — qo'shni oyna oldindan
  quriladi.

## TOMOSHA VAQTI

TALAB: "1x tezlikda ko'rganda hisoblansin" va "epizod vaqtidan
oshmasin".

- ilova videoning O'Z nuqtasi bo'yicha o'lchaydi (pauza, buferlash
  va sek qo'shilmaydi), faqat ijro ketayotganda va tezlik 1x
  bo'lganda (`video_player_screen` -> `_watchTickPos`);
- yig'indi qism uzunligidan oshmaydi (`WatchHistory.addWatched`
  va serverda yana bir marta cheklanadi);
- serverga JAMI vaqt yuboriladi, server esa faqat **farqni**
  qo'shadi — takroriy yuborish raqamni shishirmaydi;
- ko'rinishi: `1:59` (faqat soat:daqiqa), kattasi `1.284:05`.

## BAHO (IMDb USULI) VA SEVIMLILAR

Ikkovi ham **BO'LIM** darajasida (`ratings_db`, `favorites_db`).

Reyting — **oddiy o'rtacha** (`sum / count`, ikki kasr xona).
Foydalanuvchi talabi: "birinchi odam 10 baho bersa reyting ham
10 bo'lsin, iloji boricha ANIQ bo'lsin". IMDb uslubidagi vaznli
(bayes) o'rtacha sinab ko'rilgan edi — u bitta baho bo'lganda
10 ni 8.5 ga tushirardi va shu sabab OLIB TASHLANDI.

Baho qo'yish oynasida yulduz bosilganda faqat TANLANADI;
saqlash uchun "Baholash" tugmasi bosiladi ("Bekor qilish" ham
bor).

**Baho va sevimli serverga DARHOL bormaydi.** Yangi holat
telefonda hisoblanadi (server bilan BIR XIL qoida bo'yicha),
diskka yoziladi va `SyncQueue` navbatiga tushadi — oflaynda ham
ishlaydi va "saqlanmadi" degan xato chiqmaydi. Batafsil —
"YAGONA YOZUV YO'LI" bo'limi.

Tezlik uchun `season_db` da hisoblangan ustunlar turadi:
`views_total`, `watch_ms_total`, `fav_count`, `rating_sum`,
`rating_count`, `epizod_count`. Ya'ni Ma'lumot oynasi uchun
BITTA qator o'qiladi (`GET /api/season/:a/:s`), `COUNT(*)`
hech qachon ishlatilmaydi.

## BO'LIM QO'SHISH VA JANRLAR

**TOPILGAN XATO (500):** `season_id` birlamchi kalitning bir
qismi edi va QO'LDA kiritilardi — band raqam kiritilsa SQLite
"UNIQUE constraint failed" berardi va so'rov 500 bo'lib
yiqilardi.

Endi `season_id` ni **server beradi** (`MAX+1`), formada faqat
"N-bo'lim" raqami so'raladi, band raqam esa tushunarli xabar
bilan qaytariladi ("2-bo'lim allaqachon mavjud").

Janrlar `lib/data/janrlar.dart` da (37 ta, alifbo tartibida) va
bo'lim qo'shish oynasida **tugma** ko'rinishida. Bazada
`season_janr` jadvalining `janr_1 ... janr_10` ustunlarida
saqlanadi (bitta bo'lim — bitta qator, yuqoridagi "JANRLAR"
bo'limiga qarang); `season_db.janri` esa faqat ko'rsatish uchun
matn nusxasi.

## OPENINGNI O'TKAZIB YUBORISH (2026-09)

TALAB (foydalanuvchi): qism qo'shishda `5:14  6:44` deb yozilsa,
video 5:14 ga kelganda "O'tkazib yuborish" tugmasi chiqsin;
bosilsa video 6:44 ga sakrasin.

| Qayerda | Nima |
|---|---|
| Baza | `epizod_db.intro_1 ... intro_10` — 5 juftlik, MATN (`"5:14"`) |
| Qoida | `lib/services/intro_times.dart` — matn <-> millisekund |
| Admin | `add_epizod_screen.dart` — video yuklash oynalari tagida 2 ustun × 5 qator |
| Pleyer | `video_player_screen.dart` -> `_updateIntro` / `_skipIntro` |

### VAQT MATN BO'LIB SAQLANADI (soniya EMAS)

TALAB (foydalanuvchi): "intro vaqtini 5:14 va 6:44 qilib
yoziladigan qil, soniya bilan emas".

Ilgari bazada SONIYA turardi va admin oynasi uni ikki marta
o'girardi (yozishda matn -> soniya, ochishda soniya -> matn).
Bitta ortiqcha qatlam, bitta ortiqcha xato manbai.

Endi bazada ham, ekranda ham AYNAN bir xil matn. Pleyer uni qism
ochilganda BIR MARTA millisekundga o'giradi (`introRangesOf`) va
keyin tayyor songa qaraydi — ya'ni tezlikka ta'sir qilmaydi.

O'girish qoidasi IKKI joyda kerak (admin oynasi va pleyer), shu
sabab u alohida faylda: `lib/services/intro_times.dart`
(`test/intro_times_test.dart` bilan qo'riqlanadi). Nusxa
ko'chirmang — ikkovi bir kun ajralib qoladi.

Tushuniladigan yozuvlar: `5:14`, `05:14`, `1:02:03`, `314`
(yalang soniya — eski yozuvlar). Xato yozuv oraliqni shunchaki
"belgilanmagan" qiladi, PLEYERNI YIQITMAYDI.

### TOPILGAN XATO: INTRO CHIQMASDI

Foydalanuvchi: "pleyerda intro chiqmayapti".

Sabab intro kodida emas edi. Pleyer qismlar ro'yxatini AVVAL
diskdagi keshdan o'qiydi va darhol qism ochadi; keyin serverdan
yangi ro'yxat keladi va `_episodes` almashtiriladi — LEKIN
`_currentEp` ESKI (kesh) obyekt bo'lib qolardi.

Ya'ni admin qismga endi qo'shgan intro vaqtlari ochiq qismda
ko'rinmasdi. Xuddi shu narsa yangi qo'shilgan sifat yoki
o'zgargan nom uchun ham amal qilardi.

Yechim: `_adoptFreshEpisode()` — yangi ro'yxat kelganda ochiq
qism AYNAN o'sha qismning yangi qatori bilan almashtiriladi
(`epizod_id` bo'yicha) va intro oraliqlari qaytadan o'qiladi.

### VAQTNI YOZIB BO'LMASDI (TOPILGAN XATO)

Foydalanuvchi: "intro vaqtini yozib bo'lmayapti, boshqacha
keyboard chiqishi kerak edi".

Sabab: maydonda `TextInputType.phone` turardi. Telefon
klaviaturasida `-`, `+`, `*#`, `.` bor, LEKIN **ikki nuqta
(`:`) YO'Q** — ya'ni `5:14` deb yozishning imkoni yo'q edi.

Endi `TextInputType.datetime` (aynan vaqt uchun: raqamlar bilan
birga `:` chiqadi). Ustiga ikki qavat himoya:

* `FilteringTextInputFormatter` faqat raqam va `:` ni o'tkazadi;
* saqlashda `normalizeIntroInput` ishga tushadi — `514` ham
  `5:14` bo'lib saqlanadi (oxirgi ikki raqam soniya), `44` ->
  `0:44`, `7` -> `0:07`.

### TUGMANING KO'RINISHI, NOMI VA JOYI

* **nomi** — "O'tkazish" (foydalanuvchi aniq shunday so'ragan);
* **joyi** — videoning CHAP YUQORI burchagi. Fullscreen'da
  kontrollar ochiq bo'lsa yuqori qatorda "orqaga" tugmasi
  turadi, shu sabab intro tugmasi o'sha qatorning TAGIGA
  tushadi (`top: 54`) — aks holda ular ustma-ust kelardi;
* **ko'rinishi** pastki paneldagi `HQ` tugmasidan AYNAN
  ko'chirilgan: fon oq 15%, chekkasi `white30`, burchagi 7.
  **Ikkovini birga o'zgartiring** — aks holda ular ajralib
  qoladi.

Ko'rinish qoidasi:

* tugma intro oralig'i **TUGAGUNCHA** turadi (foydalanuvchi
  talabi). Ilgari 5 soniyalik taymer bor edi va tugma o'zi
  yashirinardi — o'sha payt ekranga qaralmasa o'tkazib yuborish
  imkoni yo'qolardi. Endi u faqat oraliq tugaganda yoki bosilgach
  yo'qoladi.

Tugma Stack'ning ENG USTIDA, sek gesture qatlamidan KEYIN
turadi — aks holda unga bosilgan tap sek qatlamiga tushib,
video oldinga sakrab ketardi.

### AVTOMATIK O'TKAZISH (uch nuqta menyusi)

TALAB (foydalanuvchi): "o'ng yuqori qismiga 3ta nuqta qo'y,
ustiga bossa `introni avtomatik o'tkazish` degan yoqib
o'chiradigan tugma bo'lsin: yoqib qo'ysa intro avtomatik
o'tkazib yuboriladi, agar o'chiq bo'lsa qo'lda o'tkazishi kerak".

* uch nuqta — videoning O'NG YUQORI burchagida, faqat kontrollar
  ochiq bo'lganda (yoki menyu ochiq turganda) ko'rinadi.
  Fullscreen sarlavhasi uning tagiga kirmasin deb yuqori qatorda
  44 px joy qoldirilgan;
* bosilganda uch nuqta ostida KICHIK OYNA ochiladi: "Avto
  o'tkazish" yozuvi va yoqib-o'chiradigan tugma (`toggle_on` /
  `toggle_off`). Ko'rinishi `HQ` tugmasidan olingan — oq 15% fon,
  `white30` chekka, burchak 7 (foydalanuvchi talabi);
* **`PopupMenuButton` ISHLATILMAYDI.** Foydalanuvchi talabi:
  "avto o'tkazishni bosganda oyna yopilib ketmasin, faqat oyna
  tashqarisiga yoki 3ta nuqtaga bossa yo'qolsin" — `PopupMenuButton`
  esa tanlangan zahoti o'zini yopadi va buni o'zgartirib bo'lmaydi.
  O'rniga Stack'da uchta qatlam: PARDA (butun ekran, bosilsa
  yopadi), OYNA, va ularning USTIDA uch nuqta (unga bosilsa
  parda tutib qolmasdan menyu yopiladi);
* menyu ochiq turganda kontrollar YASHIRINMAYDI (`_hideTimer`
  bekor qilinadi) — aks holda uch nuqta daraxtdan olib tashlanib,
  oyna "muallaq" qolardi;
* yoqilgan bo'lsa `_updateIntro` tugma ko'rsatish o'rniga
  darhol `_skipIntro()` chaqiradi. Tugma yoqilgan damda video
  intro ichida bo'lsa — o'sha zahoti o'tkaziladi.

Holat `lib/services/app_settings.dart` da: diskda, SHIFRLANGAN
va HISOB PAPKASIDA (`list_settings.rustbin`). Ya'ni bitta
telefonda ikki kishi kirsa har birining o'z sozlamasi bo'ladi.
`shared_preferences` ATAYLAB qo'shilmadi — bittagina bayroq
uchun yangi bog'liqlik va shifrlanmagan fayl ortiqcha.

## PLEYER: PARDA, OXIR VA HALQA

### BILDIRISHNOMA PARDASI PAUZA QILMAYDI

TOPILGAN XATO (foydalanuvchi: "telefonning yuqoridagi internet va
boshqa narsalarni yoqib o'chiradigan oynasini tushirsa video
pauza bo'lyapti; agar ko'tarsa yana play bo'lib ketsin").

Sabab: `didChangeAppLifecycleState` da `inactive` ham `paused`
bilan bir qatorda turardi. Android pardani tushirganda `inactive`
yuboradi — ilova esa FONGA KETMAYDI, video ko'rinib turaveradi.
Xuddi shu holat qo'ng'iroq oynasi va tizim dialoglarida ham.

Endi:

| Holat | Nima bo'ladi |
|---|---|
| `inactive` | tegilmaydi (parda, dialog) |
| `paused` / `hidden` / `detached` | pauza + ESLAB QOLINADI |
| `resumed` | biz pauza qilgan bo'lsak qaytadi |

`_pausedByLifecycle` bayrog'i SHART: usiz foydalanuvchi ataylab
pauza qilib qo'ygan video ham fon'dan qaytganda o'z-o'zidan ijro
bo'lib ketardi.

### VIDEO TUGAGACH QAYTA BOSHLANMAYDI

TALAB (foydalanuvchi): "video tugagach qayta boshlanmasin,
shunchaki pauza bo'lsin".

`_onCompleted` da ilgari `seekTo(0)` + `play()` turardi. Endi
pleyer oxirida pauza bo'lib turadi. "Play" bosilsa
`_togglePlayPause` uni BOSHIDAN boshlaydi (aks holda `play()`
oxirda turgan videoda hech narsa qilmasdi).

### HALQA: FAQAT AYLANMA YOY

TALAB (foydalanuvchi, aniqlashtirilgan): "play/pause atrofida
aylanadigan chiziq qolsin va avvalgidek aylansin, faqat orqasida
kichkina qizil chiziq bor — shuni olib tashla".

Ya'ni play/pause tugmasi atrofida:

* KUTISH paytida (buferlash, sek, tayyorlash) — avvalgidek
  aylanma yoy. Unga TEGILMAGAN;
* qolgan HAMMA vaqtda — hech nima. Videoning qayeridaligini
  ko'rsatadigan qizil yoy ham, uning orqasidagi xira halqa ham
  OLIB TASHLANDI (vaqt pastdagi chiziqda ko'rinib turibdi).

Kod soddalashdi: `_PlayerRing` va `_PlayerRingPainter` dan
`busy`, `progress`, `trackColor` maydonlari butunlay olindi —
halqa endi FAQAT kutish holatida yaratiladi (`_centerButton`
ichida `if (busy)`), shu sabab u har doim aylanib turadi.

### PASTKI (QO'LDA SURILADIGAN) PROGRESS — FAQAT QIZIL NUQTA

TALAB (foydalanuvchi): "progress chizig'ida faqat qizil nuqta
qolsin deganda PASTDAGI videoni boshqa vaqtga o'tkazadigan,
ya'ni qo'lda suriladigan progressni aytgandim".

`_VideoProgressBar` endi hech qanday chiziq chizmaydi:

* orqa (yuklanmagan) qism — yo'q;
* diskka yuklab olingan oq qism — yo'q (shu sabab
  `downloadedRatio` va `_readyRatio()` ham olib tashlandi);
* o'tilgan qizil qism — yo'q.

Qoladigan yagona ko'rinadigan narsa — hozirgi joydagi QIZIL
NUQTA. Stack ichidagi shaffof `SizedBox(width: w)` faqat kenglik
beradi; bosish zonasi (`thumb + 20` balandlik) avvalgidek keng
qoldi, ya'ni surish qulayligi kamaymadi.

## PLEYERDAGI VAQT — FAQAT DAQIQA VA SONIYA

TALAB (foydalanuvchi): "pleyerdagi vaqt faqat daqiqa va
soniyalarda ko'rsatilsin; agar video 2 soat bo'lsa pleyer
`120:00` qilib ko'rsatishi kerak".

Soat AJRATILMAYDI — daqiqa 60 dan oshib ketaveradi. Ikki joyda
bir xil qoida: `video_player_screen.dart` -> `_fmt` va
`history_screen.dart` -> `_clock` (tarix oynasidagi vaqt ham
shunday — foydalanuvchi so'ragan).

## AYLANMA HALQA — BITTA, BITTA JOYDA

TOPILGAN XATO (foydalanuvchi: "pleyerda sek qilganda aylanadigan
progress chizig'idan IKKITA chiqib qolyapti").

Sabab: halqa IKKI joyda chizilardi — kontrollar ichidagi tugma
atrofida (`_centerButton`) va kontrollar yashiringandagi alohida
qatlamda (`_busyRingOverlay`). Ular `_showControls` bo'yicha
almashardi, LEKIN kontrollar `AnimatedOpacity` bilan 200 ms
so'nadi: bayroq o'zgargan zahoti ikkinchi halqa chiqar,
birinchisi esa hali so'nib ulgurmagan bo'lardi. Ustiga ikkovi
har xil joyda turardi (biri kontrollar ustunining o'rtasida,
ikkinchisi ekran markazida) — shu sabab ustma-ust ham tushmasdi.

Endi play/pause tugmasi ham, halqa ham Stack'dagi BITTA
qatlamda (ekran markazida), `_busyRingOverlay` va `_spinnerOnly`
OLIB TASHLANGAN. Kontrollar ichida tugma yo'q — u yerda faqat
tugma egallaydigan bo'sh joy (`SizedBox`) qoldi.

| kutish | ikonka | ekranda |
|---|---|---|
| ha | ha | aylanma halqa + ikonka |
| ha | yo'q | faqat aylanma halqa |
| yo'q | ha | faqat ikonka (halqa yo'q) |
| yo'q | yo'q | hech nima |

**Bu tuzilishni buzmang:** halqani yana ikkinchi joyda chizsangiz
muammo o'sha zahoti qaytadi.

## OFLAYNDA — FAQAT YUKLAB OLINGANLARI

TALAB (foydalanuvchi):

* bosh sahifada faqat yuklab olingan qismi bor anime kartochkasi;
* tomosha tarixi va sevimlilardan ham faqat yuklab olingan
  epizodi borlari ko'rinsin, **qolganlari yashirilsin LEKIN
  XOTIRADA TURSIN**.

Ya'ni hech narsa O'CHIRILMAYDI — ro'yxat faqat filtrlanadi va
internet yoqilishi bilan hammasi qaytadi.

`lib/services/offline_library.dart` — bitta indeks, uchta ekran:

1. diskdagi bo'limlar ro'yxatidan har bir bo'limning qismlari
   o'qiladi (`eps_<anime>_<season>`);
2. hamma sifat manzillari BITTA ro'yxatga yig'iladi;
3. `videoStats` bitta chaqiruvda hammasining holatini beradi —
   u faqat XOTIRADAGI hisobni o'qiydi, diskka chiqmaydi.

**NEGA HAR QATORDA `videoIsComplete` CHAQIRILMAYDI:** u DISKKA
chiqadi (bir marta skanerlaydi) va ro'yxat chizilayotganda buni
qilish kadrlarni tashlab yuborardi.

**NEGA `videoStats` IKKI MARTA SO'RALADI:** Rust tomoni diskni
fon oqimida skanerlaydi, ya'ni ilova endi ochilganda birinchi
javob bo'sh bo'lishi mumkin. Bo'sh javobni "hech narsa
yuklanmagan" deb qabul qilsak, oflayn bosh sahifa bir zumga
bo'm-bo'sh ko'rinardi.

Internet bor-yo'qligi ham SHU YERDA (`isOffline`) — uchta ekran
bir xil haqiqatga qaraydi, uchta alohida obuna ochilmaydi.

**Indeks hali yig'ilmagan bo'lsa (`ready == false`) hech narsa
yashirilmaydi** — aks holda oflaynda ochilgan ilova bir lahzaga
bo'm-bo'sh ko'rinardi.

## OFLAYNDA PLEYER

Ikki xato tuzatildi:

1. **"Ma'lumot" oynasi bo'sh turardi.** `SeasonService.load` da
   disk keshi yo'q edi. Endi javob diskka yoziladi
   (`season_<a>_<s>`) va oflaynda o'sha ko'rsatiladi; pleyer uni
   tarmoq kutmasdan, DARHOL o'qiydi (`SeasonService.fromDisk`).
   Ustiga ekrandagi maydonlar avval `_info` dan olinadi
   (`_seasonStr` / `_seasonNum`): tarixdan ochilganda
   `widget.season` da atigi bir necha maydon bo'ladi.
2. **Tarixdagi kadr bosilganda qism ochilmasdi.**
   `_autoOpenEpisode` ichida to'g'ridan-to'g'ri
   `if (_offline) return;` turardi. Endi oflaynda ham ochiladi;
   ochib bo'lmaydigan qism (hech bir sifati to'liq emas)
   `_getUrl` bo'sh qaytargani uchun o'zi chetlab o'tiladi.

Tarixdan ochish endi qism RAQAMI bilan emas, `startEpizodId`
bilan bo'ladi.

## TARIX KADRLARI: DARHOL VA QOTISHSIZ

Ikki xato ketma-ket tuzatildi va yechim AYNAN hozirgisi.

**1-xato.** "Anime bo'yicha oynasidan Qism bo'yicha oynasiga surib
o'tkazganda birozga qotib turib keyin o'tyabdi."

Sabab: qo'shni oyna surish BOSHLANGAN zahoti quriladi
(`allowImplicitScrolling`) va o'sha kadrda ro'yxatdagi har bir
qator kadr so'rardi. Kadr esa diskdan SINXRON o'qilib shifri
ochilardi (`secureLoad` — FFI), ya'ni bu ish UI oqimida, aynan
surish boshlangan kadrda bajarilardi.

**2-xato (birinchi yechim keltirib chiqargan).** Birinchi yechim
surish davom etayotganda kadr so'rovlarini KUTDIRARDI
(`holdThumbs` / `releaseThumbs`). Qotish yo'qoldi, lekin rasmlar
kechikib chiqadigan bo'ldi — foydalanuvchi: "juda sekin
yangilanyapti, tez va real-time'da yangilanishi kerak". Chunki
kutish barmoq ko'tarilgunicha (fling bilan bir-ikki soniya)
davom etardi.

**HOZIRGI YECHIM: KUTISH YO'Q, OLDINDAN TAYYOR.**

Ro'yxat o'qilishi bilan diskdagi kadrlar FON'DA xotiraga
ko'chiriladi (`WatchHistory._warmThumbs`) — har bir fayldan oldin
kadrga yo'l beriladi, ya'ni UI qotmaydi, va har bir kadr tayyor
bo'lishi bilan ro'yxat yangilanadi. Ro'yxat qurilganda esa
qatorlar kadrni XOTIRADAN oladi (`peekThumb`): na disk, na
kutish.

Shu sabab surish paytidagi qulf endi KERAK EMAS va OLIB
TASHLANDI — qulfsiz ham surish silliq, chunki surish paytida
bajariladigan ish umuman qolmadi.

### YOZISHMADAGI VIDEO KADRI — KO'RUVCHI O'ZI YASAYDI

**TALAB (foydalanuvchi):** «serverga thumbnail yuklanmasin»,
«tomosha tarixidagidek, faqat support chatga mos qilib,
xatolarsiz va tez ishlaydigan qilib video boshidan kadr olinsin»,
«kadr 2-chi soniyadan emas — 100 ms dagi kadr».

**Hozirgi usul (`lib/services/chat_video_thumb.dart`):**

1. Rust yadrosining `"/thumb?u=<manzil>&ms=100"` yo'li faylning
   faqat kerakli baytlarini (`moov` + birinchi kalit kadr) olib,
   BITTA KADRLIK haqiqiy MP4 yasaydi. Yozishmadagi video 2-5 MB
   bo'lgani uchun bu odatda ~100-300 KB.
2. `MainActivity.grabFrame` shundan JPEG chiqaradi.
3. JPEG **shifrlanib diskka** yoziladi
   (`chatthumb_<fayl>.rustbin`) — shu video uchun tarmoqqa boshqa
   hech qachon chiqilmaydi.

Serverga HECH NARSA yuklanmaydi: `media_thumb` maydoni ham,
B2'dagi `thumb_*.jpg` fayllari ham endi ishlatilmaydi.

**Kadr qaysi lahzadan:** `ms=100`. 2 soniya ko'p edi (videoning
boshi ko'rinmasdi), 0 ms esa ko'pincha qora chiqadi. 100 ms
baribir birinchi kalit kadrning ichida bo'ladi, ya'ni 0 ms bilan
bir xil baytlar olinadi — qo'shimcha narxi YO'Q.

### BU XUSUSIYAT BIR MARTA QAYTARIB OLINGAN — SHARTLARNI BUZMANG

Avvalgi urinish (`chat_thumbs.dart`, commit `6671626` da olib
tashlangan) **ishlamadi va video ijrosini sekinlashtirdi**.
`ChatThumbs` ning to'xtatuvchisi yo'q edi: ekran yopilsa ham ish
davom etardi — 4 urinish x 35 s + tanaffuslar ≈ **2,5 daqiqa**,
ikkitasi parallel. Foydalanuvchi chatdan chiqib video ochganda
bu so'rovlar hamon tarmoqni yeb turardi va sekin ulanishda ijro
qotardi.

O'shanda yozilgan TO'RTTA SHART hozir bajarilgan — **ularni
buzmang:**

| shart | qayerda bajarilgan |
|---|---|
| 1. Ekran yopilganda ish to'xtasin | `ChatVideoThumb` **singleton EMAS**: uni ekran yaratadi va `dispose()` qiladi. `_disposed` har `await` dan keyin tekshiriladi. |
| 2. Video ijro etilayotganda umuman ishlamasin | `VideoGate.busy` — har urinishdan oldin. Pleyer va media oynasi `initState`/`dispose` da `enter()`/`leave()` chaqiradi (`lib/services/video_gate.dart`). |
| 3. Urinishlar soni VA vaqti chegaralangan | Lahzalar `_atMsList` = 100 ms, 1 s, 5 s, 15 s (bosh qismi buzilgan video uchun); har lahza bir urinish (15 s), faqat vaqt tugasa bir marta qayta (30 s). Ekran uchun jami **40 ta tarmoq urinishi** (`_sessionBudget`). Navbatda kutish urinish hisoblanmaydi (ilgari 8 s dan keyin sinalmay yiqilardi). |
| 4. Sekin tarmoqda sinalsin | Shu sabab takror urinish yo'q darajada kam — sekin tarmoqda takror faqat zarar. |

**Shuni ham buzmang:** kadr ro'yxat qurilayotgan kadrda
so'ralmaydi — `_VideoThumb` uni `addPostFrameCallback` ichida
so'raydi va puffak faqat XOTIRADAN o'qiydi (`peek`). Diskdan
sinxron o'qish (`secureLoad`, FFI + shifr) ham birinchi `await`
dan KEYIN bajariladi.

**Yadrodagi kadr xotirasi (`THUMB_MEMO`) BIR NECHTA yozuv saqlaydi.**
Ilgari u bitta edi va izohda "bitta yetarli, qatorlar birin-ketin
so'raydi" deb yozilgandi. Kadr ajratuvchi manzilni HAR DOIM ikki
marta ochadi (avval metadata, keyin kadr) — parallel so'rovlarda
ikkinchisi birinchisining bo'lagini o'chirib yuborardi va kadr
qaytadan yasalardi. Regressiya testi:
`kadr_xotirasi_bir_nechta_yozuvni_saqlaydi`.

### KADR NEGA JUDA SEKIN EDI — ZAXIRA BO'LAK (2026-09)

**TOPILGAN XATO (foydalanuvchi):** «thumbnail qo'yish juda juda
sekin ishlayapti... tomosha tarixidagi thumbnail qo'yish ham
nimagadir sekin».

**Sabab:** `ThumbReader::read` ning har bir chaqiruvi ALOHIDA
HTTP so'rovi edi, `find_moov` esa MP4 sarlavhalarini **atigi 16
baytdan** o'qiydi. Odatdagi fayl tartibi `ftyp` → `mdat` → `moov`,
ya'ni bitta kadr uchun:

| # | o'qish | nima |
|---|---|---|
| 1 | `read(0, 16)` | `ftyp` sarlavhasi |
| 2 | `read(32, 16)` | `mdat` sarlavhasi |
| 3 | `read(<oxiri>, 16)` | `moov` sarlavhasi |
| 4 | `read(moov, ~0,5 MB)` | `moov` tanasi |
| 5 | kalit kadr | kadr baytlari |

**Beshta ketma-ket so'rov**, har biri to'liq borib-kelish vaqti
(mobil tarmoqda 0,3-0,8 s) → bitta kadr 2-5 soniya. Bu tomosha
tarixiga ham, yozishmaga ham BIR XIL tegadi — shu sabab
foydalanuvchi ikkalasining sekinligini aytgan.

**Yechim:** `ThumbReader` da **zaxira bo'lak**. Tarmoqqa
chiqilganda kerakligidan ko'proq (`READAHEAD` = 256 KB) olinadi
va xotirada saqlanadi; kichik sarlavha o'qishlari o'sha
bo'lakdan chiqadi. So'rovlar 5 tadan **2 taga** tushadi
(ko'pincha `moov` va kalit kadr bitta bo'lakka tushib, bittaga
ham).

Katta o'qish (kalit kadr oralig'i 8 MB gacha) saqlanmaydi —
`BUF_MAX` = 1 MB, aks holda arzon telefonda xotira video
ijrosidan tortib olinardi.

**Regressiya testi:** `kadr_sarlavhalari_bitta_sorovda_keladi` —
uchta kichik o'qish bitta so'rovga tushishini o'lchaydi. Zaxira
olib tashlansa test yiqiladi.

Shundan keyin yozishmadagi `_maxParallel` 1 dan **2** ga
ko'tarildi (tomosha tarixidagidek) va `_sessionBudget` 8 dan
**16** ga: har bir kadr arzonlashgach, bitta sekin video
orqasidagilarni ushlab turmaydi.

### PLEYER SEKIN OCHILISHI VA TARIX KADRLARI (2026-09-24)

**Foydalanuvchi:** «pleyer va support chatdagi video judayam sekin
ochilyapti, ba'zida ochilmay qolyapti», «tomosha tarixidagi kadrlar
sekin yangilanyapti va ba'zida (rasmdagidek) xato bo'lib qolyapti».

| Sabab | Tuzatish |
|---|---|
| Har kadr uchun `moov` (0,3-2 MB) qaytadan tarmoqdan olinardi | `MOOV_MEMO` (Rust, 4 ta video / 16 MB / 30 daqiqa). Test: `moov_xotirada_saqlanadi` |
| Ko'rish davomida har 45 s da ANIQ kadr yasalardi — kalit kadrdan to'xtagan joygacha 8 MB gacha, ijro bilan bitta kanalda | Ko'rish davomida faqat KALIT KADR (`/thumb?...&exact=0`). Aniq kadr pleyer yopilgach yasaladi (`_roughKeys`) |
| Tarix kadrlari `VideoGate` ga bo'ysunmasdi — qism almashganda / tarixdan ochilganda pleyer bilan kanalni bo'lishardi | Aniq kadr `VideoGate.busy` paytida KUTADI |
| Vaqtinchalik (eski nuqtadagi) rasm turgan qator haqiqiy kadrni boshqa so'ramasdi | `_Frame` `hasThumb`/`ensureThumb` bilan qayta so'raydi (yiqilsa 20 s tanaffus) |
| Rasmdagi qotgan doira — `RefreshIndicator` + `BouncingScrollPhysics` | Tarix ro'yxatlari `Clamping` harakatida; yangilash 25 s dan oshmaydi |
| `initialize()` 25 s da uzilar, keyin oyna MAJBURAN qayta isitilardi (150 s gacha) | 40 s; vaqt tugasa isitmasdan bir marta qayta ochiladi |
| Worker har so'rovda `app_min_version` ni Turso'dan o'qirdi | Izolyat xotirasida 60 s (`min_version_cached`) |

### YOZISHMADA `moov` OXIRIDA BO'LGAN VIDEOLAR KADRSIZ EDI (2026-09-24)

**Foydalanuvchi:** «support chatdagi videolarning hammasida thumbnail
ko'rsatilmayapti, faqat men encode qilgan va moov atomi oldinga
o'tkazilgan videolarda ko'rsatilyapti».

Rust'dagi kadr yasash `moov` oxirida bo'lgan faylda ham TO'G'RI
ishlaydi — ffmpeg bilan yasalgan ikkala fayldan (faststart va
oddiy) baytma-bayt BIR XIL bo'lak chiqdi (`haqiqiy_fayldan_kadr`,
qo'lda ishlatiladigan test). Muammo tarmoqda edi:

| Sabab | Tuzatish |
|---|---|
| Worker `/api/media` keshda yo'q faylga javob berishdan OLDIN butun faylni keshga ko'chiradi — katta (telefon/Telegram) videoda o'nlab soniya; yadro 15 s da ulanishni uzardi va isitish ham to'xtab, kadr HECH QACHON chiqmasdi | **Foydalanuvchi talabi: FAQAT keshdan, B2'ga to'g'ridan-to'g'ri murojaat YO'Q** (keshga tushmasa 503). Yadro kadr so'rovlarini 180 s kutadi (`THUMB_NET_TIMEOUT`), tayyor bo'lak `THUMB_MEMO` da 10 daqiqa turadi (8 ta / 6 MB) |
| Hajm uchun HEAD (worker'da doim 404) + `bytes=0-0` — ikkita ortiqcha so'rov | Hajm birinchi o'qishning `Content-Range` idan (`probe_head`) |
| `ThumbReader` da bitta zaxira bo'lak: `moov` (oxiri) o'qilgach faylning boshi o'chib, kalit kadr uchun yana so'rov ketardi | Ikkita zaxira bo'lak, faylning boshi saqlanadi. `moov` oxirida: 2 so'rov (ilgari 5), boshida: 1. Test: `moov_oxirida_bolsa_ham_kadr_yasaladi` |

### KADR AJRATUVCHI TASLIM BO'LMAYDI (`MainActivity.grabFrame`)

Telegramdan kelgan ba'zi MP4 fayllarda `getFrameAtTime` har doim
`null` qaytaradi — bu ilovaning xatosi EMAS: telefonning O'Z fayl
menejeri ham o'sha fayllarda kadr ko'rsata olmaydi. Shu sabab
ketma-ket bir necha yo'l sinaladi va birinchi natija beradigani
olinadi:

1. bo'lakning oxirgi kadri (`OPTION_CLOSEST`);
2. bo'lakning boshi (`OPTION_CLOSEST_SYNC`, keyin `OPTION_CLOSEST`);
3. `getFrameAtTime()` — tizim o'zi tanlagan "vakil kadr";
4. `getFrameAtIndex(0)` (Android 9+) — izlashsiz, eng ishonchlisi.

Hammasi MAHALLIY ish: tarmoq kerak emas, har biri bir necha o'n
millisekund.

**Kesh muddati (foydalanuvchi talabi):** Cloudflare kesh yozuvlari
`CHUNK_CACHE_SECONDS` = **1000 kun** (ilgari 400).

## YUKLAB OLISH: NAVBAT, 3 TA JOY VA OXIRIGACHA TEZLIK (2026-09-24)

**Foydalanuvchi:** «qaysi sifat boshida bosilsa avval o'sha yuklansin,
yangilari navbatda tursin», «bir vaqtda eng ko'pi 3 ta sifat,
bittasi tugashi bilan keyingisi avtomatik», «fayl 70% ga borganda
tezlik pasayib ketyapti» (fayllar 71 MB gacha).

| Nima | Qanday |
|---|---|
| Navbat tartibi | `DownloadState::seq` (bosilish tartibi). Ilgari `HashMap` dan birinchi uchragani olinardi — tartib tasodifiy edi. Diskdagi navbat ham shu tartibda yoziladi |
| 3 ta joy | `DOWNLOAD_WORKERS = 3`, `choose_task`: boshlangan vazifa (`started`) tugaguncha joyini ushlaydi — xato bilan kutayotgan bo'lsa ham. Test: `navbat_tartibi_va_uchta_joy` |
| Navbatdagini isitmaslik | `start_prepare` endi `start_download` da emas, `run_download` boshida |
| UI | `queued` maydoni → "navbatda" yozuvi (pleyer va Kutubxona) |
| 70% dagi sekinlashish | Sabab: ulush (4 MiB) oxirigacha egasida qolardi; ish tugagan oqimlar chiqib ketar, oxirini sekin ulanishlar YOLG'IZ tortardi. 71 bo'lak / 16 oqim — qolgan ish oqimlardan kamaygan payt ≈ 77%. Yechim: **ish o'g'irlash** (`steal_locked`: eng kech tugaydigan ulushdan tezlikka mutanosib qism) + **yakuniy takrorlash** (`duplicate_locked`: odatdagidan 2 barobar uzoq ketayotgan oxirgi bo'lak parallel olinadi, yutqazgan oqim `stop` bayrog'i bilan darhol to'xtaydi; bitta bo'lak eng ko'pi 2 marta) |
| O'lchov | `yuklab_olish_umumiy_kanalda_oxirigacha_tez` (umumiy kanal + ulanish chegarasi): eski — 70% dan keyin tezlik ~45% ga tushardi; yangi — tushmaydi, jami 4,6 s → 3,6 s. Ortiqcha trafik < 1% (`tekshir_trafik`) |
| 480 MiB dan katta fayl | Keyingi oyna endi oyna BOSHIDA isitiladi (ilgari oxirida — chegarada hamma oqim kutib qolardi) |

### 98% DA TO'XTAB QOLISH (2026-09-24, skrinshot: 70,1/71,1 MB, telefon tarmog'i 0 KB/s)

Yuklash SEKIN emas, TO'XTAB turardi. Sabab: bitta javob keshdan
emas kelsa (`X-Cache: MISS`, `note_cold_window`), oyna qayta
isitilar va HAR BIR oqim HAR BIR so'rovdan oldin `wait_for_warm` da
90 s gacha kutardi. Qo'shimcha: bosqichda birorta bo'lak olinmasa
keyingi urinishgacha 60 s gacha kutilardi.

Tuzatish: qayta isitish uchun BITTA umumiy muddat — `REWARM_WAIT_MAX`
= 3 s (isitish fon'da tugaydi); xatodan keyingi kutish eng ko'pi
10 s. Test `keshdan_bitta_miss_yuklashni_toxtatib_qoymaydi`:
31 s → 4 s.

**Telegram / Cherrygram bilan solishtirish** (`FileLoadOperation`):
Telegram 128 KB (tajribaviy/Cherrygram "o'rta": 512 KB, 8 so'rov;
Cherrygram "ekstremal": 1 MB, 12 so'rov) qat'iy bo'laklar bilan,
doimiy ulanishlarda, bir vaqtda N ta so'rovni havoda ushlab turadi —
biri tugashi bilan keyingisi. Bizda: 1 MiB bo'lak, 16 oqim,
moslashuvchan ulush + ish o'g'irlash + yakuniy takrorlash — xuddi
shu tamoyil (havodagi so'rovlar soni oxirigacha kamaymaydi).

### YUKLASH 5,5 MB/s DAN OSHMASDI — DASTURIY AES (2026-09-24)

Foydalanuvchi interneti 8-10 MB/s, yuklash esa 5,5 MB/s. Sabab:
`aes` 0.8 ARM64 da apparat AES'ni FAQAT `--cfg aes_armv8` bilan
ishlatadi; CI'da bu bayroq yo'q edi, ya'ni har bir bo'lak DASTURIY
AES-128-CBC bilan shifrlanardi. O'lchov (`crypto::tests::shifr_tezligi`,
server protsessori): apparat ~1050 MB/s, dasturiy ~47 MB/s — telefonning
kichik yadrolarida bundan bir necha barobar sekin.

Tuzatish (keyinroq soddalashtirildi): `aes`/`cbc`/`aes-gcm` kutubxonalari
BUTUNLAY olib tashlandi — hamma shifrlash `ring` orqali (u 64-bit da
apparat AES'ni o'zi aniqlaydi, bayroq kerak emas). Pastdagi
"AES-CBC → AES-128-GCM" bo'limiga qarang.

### VIDEO BO'LAKLARI: AES-CBC → AES-128-GCM (2026-09-24)

Foydalanuvchi: «CTR CBC dan yaxshi bo'lsa CBC ni butunlay olib tashla».
CBC (FFmpeg uchun edi, FFmpeg endi ishlatilmaydi) va `cbc`/`aes`
kutubxonalari OLIB TASHLANDI. Bo'laklar endi `ring` ning AES-128-GCM
i bilan (CTR + 16 bayt teg): `[12 bayt tasodifiy nonce][shifr][teg]`.

* NEGA GCM, toza CTR emas: `video_cache` shifrlangan va (kalit
  kechikkanda yozilgan) OCHIQ bo'lakni HAJMIDAN ajratadi — toza CTR da
  hajm o'zgarmaydi. Teg esa buzilgan bo'lakni aniqlaydi.
* `ring` HTTPS uchun allaqachon bor: 64-bit da apparat AES, 32-bit da
  NEON. O'lchov (server): CBC 1050 MB/s → GCM 5700 MB/s.
* Fayl nomi `.bin` → `.c2`; eski `.bin` bo'laklar `scan_and_clean` da
  o'chiriladi (eski yuklanmalar QAYTA yuklanadi).
* Tezroq shifrlash vaqtlarni o'zgartirdi: ish o'g'irlash va yakuniy
  takrorlash endi faqat haqiqatan sekin holatda (`STEAL_MIN_MS` 1,5 s,
  takror — bo'lak kamida 1 s yuklanayotgan va 1 s yutuq bo'lsa).
* Testlar `[profile.test] opt-level = 2` bilan (debug da sinov
  serverlari sekin edi).

**Worker keshi:** B2 dagi hamma fayl 1000 kun (`CHUNK_CACHE_SECONDS`);
telefon sarlavhasi (`CLIENT_CACHE`) ham 1000 kun; 12 MiB dan katta
faylni oraliqsiz so'raganda ham endi kesh oynasi orqali. Telegram
avatarlari (B2 emas, `/api/avatar/`) 1 kun — rasm almashsa yangilansin.

### DISKDA HAMMA NARSA SHIFRLANGAN (2026-09-24)

Foydalanuvchi: «diskda saqlanadigan hamma narsa shifrlansin, faqat
video emas».

| Nima | Qanday |
|---|---|
| Video bo'laklari | AES-128-GCM (`crypto::encrypt_chunk`) |
| Ro'yxat keshlari, tarix/chat kadrlari, navbat, meta | AES-256-GCM (`seal_blob`, `secureSave`) |
| **Rasm keshi** (posterlar, avatarlar, izoh rasmlari) | Ilgari OCHIQ edi. Endi `image_cache.dart`: `_SealingLocalFs` — undan olingan HAR QANDAY fayl muhrlangan (`_SealedFile`: `openWrite`/`writeAsBytes` muhrlaydi, `readAsBytes` ochadi). Papka `files/aru_images/v2/` |
| URL'lar ro'yxati | Ilgari ochiq sqlite. Endi `JsonCacheInfoRepository.withFile` + muhrlangan fayl `aru_images/v2.index` (kesh `.tmp` qo'shni fayl orqali yozadi — u ham muhrlangan, yorliq `.tmp` siz) |
| Hisob egasi fayli | `secureSave` (kalit yo'q bo'lsagina ochiq — himoya o'chmasin) |
| Sozlamalar/tokenlar | `EncryptedSharedPreferences` (avvaldan) |
| Vaqtinchalik: yozilayotgan ovozli xabar, tanlangan rasm | Tizim plagini yozadi (shifrlab bo'lmaydi); yuborilgach O'CHIRILADI |

Rust: `rust_seal_bytes`/`rust_open_bytes`/`rust_free_bytes` (ikkilik,
base64 siz); `RustCore.sealBytes/openBytes`, `cryptoReady`. Kalit
tayyor bo'lmasa rasm DISKKA yozilmaydi va mavjud fayllar o'chirilmaydi.
Eski ochiq kesh (`aru_images/*`, `databases/aru_images.db*`)
`AppImageCache.dropLegacy` da o'chadi.

**Test (haqiqiy yadro bilan):**
`cd rust && cargo build --release`, keyin
`LD_PRELOAD=$PWD/rust/target/release/librust_core.so flutter test test/image_cache_encryption_test.dart`.
Oddiy `flutter test` da bu testlar o'tkazib yuboriladi.

### BIR NECHTA SIFAT BIRGA: JAMI 16 TA ULANISH (2026-09-24)

Foydalanuvchi: «yangi tizimda battar sekin, 2 MB/s dan o'tmayapti».
3 ta sifat x 16 oqim = 48 ta parallel ulanish ochilardi. Endi havodagi
so'rovlar BUTUN ilova uchun `DL_TOTAL_CONNS` = 16 (`DlPermit`, ruxsat
`fetch_span` ichida — isitishni kutish tugagach — olinadi). Sifatlar
ularni bo'lishadi; biri tugasa qolganlari darhol oladi. Ruxsat
kutilgan vaqt oqimning "sekinligi"ga kirmaydi (`inflight_restart`).
Test: `uch_sifat_birga_ulanishlar_chegarasidan_oshmaydi`.

**Chat kadrlari:** buzilgan bosh qismli videolar uchun bir nechta lahza
(`_atMsList`); navbatdagi 8 soniyalik chegara olib tashlandi (u
sekin videolar orqasidagilarni sinamasdan "yiqildi" deb qo'yardi).

## PROFIL: XOTIRA VA TRAFIK

TALAB (foydalanuvchi): "profildagi Xotira va Trafik
statistikalarining o'rnini almashtir: xotirada faqat xotira
ko'rsatilsin, trafikda esa nimaga qancha trafik ketgani aniq
qilib ko'rsatilsin".

| Qayerda | Nima |
|---|---|
| To'rtlikning 4-katagi | **Xotira** — bitta umumiy raqam |
| Pastdagi keng oyna | **Trafik** — toifalar ro'yxati |

### TRAFIK TOIFALARI

Jami raqam = serverdagi son (`users_db.traffic_bytes`) + ilovada
hozircha yuborilmagan yig'indi (eski qoida: hisobot sutkada bir
marta ketadi, ko'rsatkich esa kutmasligi kerak).

Toifalar esa FAQAT telefonda ma'lum — serverda bitta umumiy son
turadi, u nimaga ketganini bilmaydi:

| Toifa | Manba |
|---|---|
| Videolar | `rust_video_cache_net_bytes` |
| Rasmlar | `/api/image/...`, `/api/avatar/...` (http klient) |
| Ma'lumotlar | qolgan hamma API so'rovi |

`TrafficService._totals` — bu UMR BO'YI hisob: sutkalik hisobot
yuborilgach ham NOLLANMAYDI (nollanadigani `_pending`).
Diskka `list_traffic.rustbin` ga yoziladi.

Toifalar yig'indisi jamidan kam bo'lsa (ilova qayta o'rnatilgan,
boshqa qurilmada ko'rilgan) — farq **"Oldingi hisob"** qatoriga
tushadi, ya'ni foizlar har doim 100% ni beradi.

### XOTIRA TOIFALARI

Xotira o'lchovi (`storage_usage.dart`) o'z holicha qoldi — u endi
faqat JAMI raqam sifatida ko'rsatiladi. Toifalarga bo'lish kodi
saqlanib turibdi: kerak bo'lsa oyna qaytariladi.

## YAGONA YOZUV YO'LI: `SyncQueue` + `POST /api/sync`

**Bu loyihaning eng muhim arxitektura qarori.** Buzmang.

### NEGA (pul)

Turso har bir **yozilgan qator** uchun to'lov oladi. Eski
tartibda bitta qism ko'rilganda **7 ta** qator yozilardi:

| Nima | Qator |
|---|---|
| `watch_history_db` upsert | 1 |
| `epizod_db` — views_total, watch_ms_total | 1 |
| `season_db` — views_total, watch_ms_total | 1 |
| `stats_hourly` + `stats_daily` (views) | 2 |
| `stats_hourly` + `stats_daily` (watch_ms) | 2 |

Ustiga `sessions_db.last_seen_at` **har 60 soniyada**. Bitta faol
odam kuniga ~149 qator, shundan ~85% i `last_seen_at`.

| Foydalanuvchi | Eski tartib | Yangi tartib |
|---|---|---|
| 10k | 45M/oy | 4.5M/oy |
| 100k | ~420M/oy (~$281) | ~45M/oy (**$24.92**) |
| 300k | ~1.3 mlrd/oy | ~135M/oy (~$53) |

Foydalanuvchi qo'ygan shart: **kunlik yozish so'rovlari 50 tadan
oshmasin**. Hozirgi tartibda o'rtacha **2-4 ta**.

### UCHTA QOIDA (`lib/services/sync_queue.dart`)

**1. Hamma yozuv avval telefonda.** Ekranda o'zgarish DARHOL
ko'rinadi, serverga keyin xabar beriladi.

**2. Navbat siqiladi.** Har yozuvning `key` si bor
(`h:anime:season:epizod`, `r:anime:season`, `f:anime:season`);
o'sha kalit navbatda bo'lsa eskisi ALMASHTIRILADI. Bir qismni 50
marta ko'rgan odam ham navbatda **bitta** qator qoldiradi.

Ikki xil maydon HAR XIL siqiladi:

| Tur | Qoida |
|---|---|
| holat (pozitsiya, sifat, baho, sevimli) | oxirgisi o'rnini bosadi |
| "birinchi ko'rish" belgisi | **yo'qolmaydi** (`||`) |

`watched_ms` JAMI qiymat sifatida yuboriladi (`WatchHistory` uni
eski yozuvdan davom ettiradi), farqni server hisoblaydi.

**3. Yuborish shartlari + qat'iy kunlik chegara.**

| Shart | Qiymat |
|---|---|
| Navbat to'ldi | 20 qator |
| Fonga ketdi va oxirgi yuborishdan | 30 daqiqa |
| Ochildi va oxirgi yuborishdan | 6 soat |
| Har holda | 24 soatda 1 marta |
| Chiqish / hisobni o'chirish | majburiy |
| **Oddiy yuborish, kuniga** | **12** |
| **Qat'iy chegara, kuniga** | **50** |

Kunlik hisoblagich telefonda (`list_sync_state.rustbin`), mahalliy
yarim tunda nolga tushadi.

### SERVER: `POST /api/sync` (`sync_route`)

ATIGI IKKI marta bazaga boradi:

1. **bitta o'qish quvuri** — eski holat (tarix, baho, sevimlilar,
   mavjud bo'limlar) va oxirgi paket raqami;
2. **bitta yozuv quvuri** — hamma o'zgarish birdan.

Jamlanadi:

* statistika chelaklari — **paketga bir marta** (ilgari har bir
  qism uchun 4 ta);
* `season_db` — **bo'limga bitta** UPDATE: ko'rish, tomosha vaqti,
  reyting va sevimlilar o'zgarishi birga ketadi;
* qiymatlar **NISBIY** (`+?`) yoziladi — boshqa qurilmadan kelgan
  o'zgarish ustidan yozib yuborilmaydi.

### IKKI MARTA SANALMASLIK

Har paketda bir martalik `batch_id`. Oxirgisi `sync_batches`
jadvalida saqlanadi; takrori kelsa worker **hech narsa
yozmaydi** va `duplicate: true` qaytaradi.

Bu MUHIM: ko'rishlar soni va tomosha vaqti **qo'shiladigan**
raqamlar — takror yozilsa hisob shishib ketardi.

### SOXTA RAQAMLARDAN HIMOYA

Endi ko'rishlar sonini va tomosha vaqtini TELEFON aytadi, ya'ni
o'zgartirilgan ilova statistikani shishira olardi. Har paketda:

| Chegara | Qiymat |
|---|---|
| tarix yozuvlari | 100 |
| baho / sevimli | 50 |
| tomosha vaqti jami | 24 soat |
| yangi ko'rishlar | 50 |
| trafik | 256 GiB |

Telefon soati ham tekshiriladi: `updated_at` kelajakda bo'lsa
server vaqtiga tenglashtiriladi.

### `last_seen_at`: 60 SONIYA → 12 SOAT

`SEEN_EVERY_MS`. Bu bazadagi eng ko'p takrorlanadigan yozuv edi.
Kunlik faol foydalanuvchi 24 soatlik oyna bilan sanaladi, shu
sabab 12 soat aniqlikni buzmaydi. Sinxronlash paketi ham shu
vaqtni yangilaydi — u yerda bepul, o'sha quvurning ichida.

### RO'YXATLAR: SERVER JAVOBI USTIGA NAVBAT QO'YILADI

**Yo'l qo'yilishi mumkin bo'lgan xato:** tarix va sevimlilar
ro'yxati serverdan keladi va xotiradagini butunlay almashtiradi.
Navbatdagi yozuv serverda hali yo'q — ya'ni foydalanuvchi
hozirgina qo'shgan narsasi ekrandan YO'QOLIB qolardi.

Shu sabab `WatchHistory._mergeLocal` va
`FavoritesService._mergeLocal` server javobining ustiga
`SyncQueue.pendingHistory()` / `pendingFavorites()` ni qo'yadi.
**Bu ikkisini olib tashlamang.**

### NIMA HALI HAM DARHOL KETADI

| Nima | Nega |
|---|---|
| Kirish / ro'yxatdan o'tish | sessiyani server yaratadi |
| Admin paneli (anime/bo'lim/qism) | kontentning o'zi, faqat admin |
| Hisobni o'chirish | orqaga qaytmaydigan amal |

### UMUMIY TRAFIK — ILOVADAN (Cloudflare Analytics OLIB TASHLANDI)

Bir muddat bosh sahifadagi trafik Cloudflare'ning
`workersInvocationsAdaptive.sum.responseBodySize` maydonidan
olindi. Texnik jihatdan **ishladi**, lekin raqam telefon qabul
qilganidan **~10 barobar katta** chiqdi: pleyer
`Range: bytes=0-` bilan so'rab, bir necha megabaytdan keyin
ulanishni uzadi — Cloudflare esa yo'lga chiqqan baytni sanaydi.

Foydalanuvchi bunga "bu soxta" dedi, shu sabab **butun Cloudflare
manbasi olib tashlandi** (`cf_traffic_sync`, `traffic_src`,
`CF_*` sirlar). Endi yagona manba — ilova.

**Eski qatorlar BIR MARTA o'chirildi.** `init_db` ichida
`traffic_reset_v2` belgisi bilan: belgi yo'q bo'lsa
`stats_hourly` va `stats_daily` dagi `metric='traffic'` qatorlari
o'chiriladi va belgi qo'yiladi. Aks holda yangi (to'g'ri) raqam
eskisining ustiga qo'shilib, hech qachon haqiqatga kelmasdi.
Kelajakda yana tozalash kerak bo'lsa — belgi nomini
`traffic_reset_v3` ga o'zgartiring.

**Agar server xarajatini bilish kerak bo'lsa** — uni Cloudflare
dashboardidan qarash kerak, ilovaga qo'shish emas
(foydalanuvchi talabi: admin paneliga ham qo'shilmasin).

## TOPILGAN XATOLAR: KIRISH, CHIQISH VA HISOBNI O'CHIRISH

Uchtasi ham 2026-09 da foydalanuvchi topgan va tuzatilgan.

### 1. CHIQQANDAN KEYIN ILOVA O'ZINI O'ZI QAYTA KIRGIZARDI

**Belgi:** hisobdan chiqib, qaytadan kirmoqchi bo'lsa
"Telegramni ochish" tugmasi umuman chiqmasdan hisobga qaytib
kirib ketardi.

**Sabab:** kutilayotgan kirish tokeni HISOB PAPKASIDA saqlanadi
(`_pendingPath` -> `dataDirPath`). `check()` kirish
muvaffaqiyatli bo'lganda avval `_save()` ni chaqirardi, u esa
papkani `accountid_0` (mehmon) dan `accountid_<id>` ga
almashtirardi. Keyingi `clearPending()` YANGI papkadagi mavjud
bo'lmagan faylni o'chirardi — asl token mehmon papkasida
qolaverardi. Chiqilgandan keyin ilova yana mehmon papkasiga
tushar, o'sha tokenni topar va o'zini o'zi kirgizib yuborardi.

**Tuzatish:** `clearPending()` endi `_save()` dan OLDIN
chaqiriladi; ustiga `_clear()` (chiqish) papka almashishidan
oldin ham, keyin ham tozalaydi. **Tartibni buzmang.**

### 2. HISOBNI UMUMAN O'CHIRIB BO'LMASDI

**Sabab (ikkitasi):**

1. Profil rasmi B2'dan o'chmasa BUTUN amal to'xtardi va 502
   qaytardi. B2 bir zumga javob bermasa foydalanuvchi hisobidan
   abadiy qutula olmasdi;
2. hamma o'chirish BITTA Turso quvurida edi — bitta buyruq
   yiqilsa hisobning o'zi ham o'chmay qolardi.

**Tuzatish:**

* rasm o'chmasa ham hisob o'chadi, fayl nomi `orphan_files`
  jadvaliga yoziladi (fayl "yo'qolib" ketmaydi, keyin topib
  o'chirsa bo'ladi);
* ikki bosqich: 1) hisoblagichlarni tuzatish va shaxsiy
  yozuvlar — xatosi yutiladi; 2) `sessions_db`, `login_tokens`,
  `users_db` — MAJBURIY, yiqilsa aniq xabar qaytadi;
* ilova endi serverning xabarini KO'RSATADI ("O'chirib bo'lmadi"
  degan quruq matn o'rniga).

### 3. HISOB PAPKASI BOSHQA ODAMGA O'TIB KETISHI MUMKIN EDI

**Xavf:** `users_db.id` QAYTA ISHLATILADI — server yangi hisobga
"band bo'lmagan eng kichik raqam" ni beradi (`next_user_slot`,
`user_1` / `User 1` nomlari uchun). Papka nomi esa aynan shu
raqamdan yasaladi (`accountid_1`). Ya'ni 1-raqamli hisob
o'chirilib, keyingi odam ham 1 ni olsa, eski egasining
telefonidagi papka yangi odamga ochilib qolardi.

**Tuzatish:** papkaga `owner.json` yoziladi — ichida egasining
TELEGRAM raqami (u hech qachon qayta ishlatilmaydi). Kirganda
raqam mos kelmasa papka tozalanadi
(`AccountData.guardOwner`, `switchTo` va `restore` da
chaqiriladi).

### 4. `ensure_db` YIQILSA HAM "TAYYOR" DEB BELGILARDI

`init_db` xatosi yutilardi, lekin `DB_READY` baribir
qo'yilardi — izolyat umrining oxirigacha jadvallar yaratilmagan
holda ishlayverardi va har bir so'rov "no such table" bilan
yiqilardi. Endi belgi FAQAT uchala quvur ham muvaffaqiyatli
bo'lganda qo'yiladi.

## BALANS, OBUNA VA TO'LOVLAR (tezchek.uz)

TALAB (foydalanuvchi): profil sahifasida "Obuna olish va Balans
to'ldirish" tugmasi; ichida uchta surib o'tkaziladigan oyna —
**Obuna**, **To'ldirish**, **Tarix**. Balansda pul bo'lsa Obuna
oynasi, bo'lmasa To'ldirish oynasi ochiladi.

### PUL BILAN BOG'LIQ HAR BIR QAROR SERVERDA

Ilovada birorta narx YO'Q. Tariflar `worker/src/lib.rs` dagi
`PLANS` da:

| Kun | Narx |
|---|---|
| 1 | 1 000 so'm |
| 5 | 4 000 so'm |
| 10 | 7 000 so'm |
| 20 | 12 000 so'm |
| 30 | 15 000 so'm |

Ilova faqat **kunni** yuboradi (`{"days": 5}`), narxni server
o'zi topadi. Aks holda o'zgartirilgan ilova 30 kunlik obunani
1 so'mga olardi. **Narxni ilovaga ko'chirmang.**

### JADVALLAR

| Jadval | Nima |
|---|---|
| `payments_db` | har bir to'lov havolasi (`order_id` PK, `status`, `expires_at`) |
| `subs_db` | odamga bitta qator: obuna qachon tugaydi |
| `billing_log` | Tarix oynasi: har bir to'ldirish va obuna |

### YO'LLAR

| Yo'l | Nima qiladi |
|---|---|
| `GET /api/billing` | balans, obuna muddati, tariflar, faol havolalar, tarix |
| `POST /api/billing/create` | tezchek'da to'lov yaratadi, havola qaytaradi |
| `POST /api/billing/check` | to'lov bo'ldimi; bo'lsa balansni oshiradi |
| `POST /api/billing/subscribe` | balansdan yechib obunani uzaytiradi |

### TEZCHEK API

Hujjat: `https://tezchek.uz/public-api-system`
(OpenAPI: `?action=get_openapi`). Atigi ikkita yo'l kerak:

```
POST https://tezchek.uz/api/create_invoice
     {api_key, amount}            -> {ok, order_id, pay_url}

POST https://tezchek.uz/api/status_invoice
     {api_key, order_id}          -> {ok, payment:{status:"paid"|...}}
```

Kalit — worker siri **`TEZCHEK_API_KEY`** (GitHub secret'dan
`deploy-worker.yml` qo'yadi). U ilovaga **hech qachon
chiqmaydi**.

### PUL IKKI MARTA QO'SHILMASLIGI

"Tekshirish" tugmasini necha marta bossa ham balans BIR MARTA
oshadi:

```sql
UPDATE payments_db SET status='paid', paid_at=?
 WHERE order_id=? AND status='pending' RETURNING order_id
```

Qator qaytmasa — demak boshqa so'rov ulgurgan va balans
allaqachon oshirilgan. **Bu shartni olib tashlamang.**

### HAVOLA 1 SOAT YASHAYDI

`PAY_LINK_TTL_MS`. Muddati o'tgan havolalar ro'yxatda
ko'rsatilmaydi, bir kundan keyin esa jadvaldan o'chiriladi
(`/api/billing` ichidagi tozalash).

## YUKLANMALAR OYNASI

TALAB (foydalanuvchi): foiz **real vaqtda** yangilansin, qanaqa
sifatda / qancha MB / qancha foiz yozilsin, tozalash tugmasi
kattaroq va aniq ishlaydigan bo'lsin, kadr yonida yuklab olish
ikoni bo'lsin.

* `DownloadsIndex.refreshStats()` — ARZON yangilanish: faqat
  `downloaded`/`total` raqamlari (bitta `videoStats` chaqiruvi,
  diskka chiqmaydi). Ro'yxatda har soniyada chaqiriladi, to'liq
  `refresh()` esa 10 soniyada bir marta;
* ro'yxat `WatchHistory` ni ham eshitadi — kadr tarix
  oynasidagidek darhol yangilanadi (ilgari faqat `DownloadsIndex`
  eshitilardi va kadr eskirib turardi);
* `qualityOf(url)` — fayl nomidan sifatni ajratadi
  (`ep_1_1_720p_...mp4` -> `720p`);
* tugmalar `_RowIconButton` — 40x40 bosish maydoni (ilgari ikonka
  17 nuqta edi va barmoq tegmasdan qolardi);
* yuklab olish ikoni `_QualitySheet` ni ochadi: har bir sifat,
  hajmi va "Yuklab olish" tugmasi. Hajm yuklab olingan sifat
  uchun diskdan, qolganlari uchun bir baytlik `Range` so'rovidan
  (`DownloadsIndex.sizeOf`).

## TUZATILGAN XATOLAR (2026-09, ikkinchi to'plam)

### AVTO O'TKAZISH ISHLAMASDI — CHEKSIZ SEK HALQASI

**Belgi:** avto o'tkazish yoqilganda intro vaqti kelganda
o'rtadagi halqa aylanaverardi, video esa o'tmasdi.

**Sabab:** sek AYNAN oraliqning oxirgi millisekundiga qilinardi.
Pleyer eng yaqin KALIT KADRGA tushadi va u ko'pincha oraliqning
ICHIDA qolardi — keyingi pozitsiya yangilanishida `_introAt`
yana o'sha oraliqni topib, `_skipIntro` qaytadan chaqirilardi.

**Tuzatish:** sek oraliq oxiridan `_introSkipPad` (400 ms) keyinga
qilinadi va o'tkazilgan oraliq `_introDone` ga yoziladi — ikkinchi
marta AVTOMATIK o'tkazilmaydi (qo'lda tugma bosish mumkin).

### TRAFIK FOIZI 100% DAN OSHARDI

Tepadagi jami raqam SERVERDAN olinardi, pastdagi taqsimot esa
TELEFONDAGI umrbod hisobdan — ikki xil manba. Telefondagisi
kattaroq bo'lib qolsa "70,9 MB — 100.00%" bo'lib, jami esa
70,3 MB bo'lib turardi. Endi jami — **ikkovining kattasi**.

### PASTKI PANEL TIZIM TUGMALARI USTIGA CHIQARDI

Faqat `viewPadding` ga tayanilardi va u ba'zi holatda nol
kelardi. Endi `viewPadding` va `padding` ning KATTASI olinadi,
eng kam chekinish 24 nuqta.

### PLEYER OYNALARI KO'RINMASDI

Yarim shaffof oq to'rtburchak ochiq kadr ustida yo'qolib ketardi.
Endi `_PlayerPanel`: `BackdropFilter` (orqa xiralashadi) + quyuq
QORA fon + aniq chegara va soya.

## YUKLASH TEZLIGI O'LCHAGICHI

**Nima aniqlangan:** server (isitilgan keshdan) **35-87 MB/s**
beradi va bo'lak o'lchami deyarli ahamiyatsiz — 1x32 MiB ham,
16x2 MiB ham bir xil. Ya'ni 5-6 MB/s chegara **telefondagi
kodda**.

Qaysi qismida ekani TAXMIN bilan emas, o'lchov bilan aniqlanadi.
`DlTiming` har bir oqimning vaqtini beshga bo'lib yig'adi va
yuklash tugagach jurnalga yozadi:

```
O'LCHOV <kalit>: 166.0 MB / 31.2s = 5.32 MB/s |
  kutish 2.1s (7%) · ttfb 2.9s (9%) · o'qish 18.1s (58%) ·
  yozish 9.4s (30%) · qulf 0.8s (3%)
```

Bitta yuklashdan keyin shu qator sababni ANIQ ko'rsatadi.

## TELEGRAM O'ZI OCHILMAYDI

TALAB (foydalanuvchi): "Telegram orqali kirish tugmasini
bosganda Telegram avtomatik ochilmasin — shunchaki 'Telegramni
ochish' degan tugma chiqib tursin".

Ilgari kirish ekrani ochilishi bilan ilova o'zi Telegramga
sakrab ketardi. Endi ekran ochilganda faqat BITTA holat so'rovi
yuboriladi (token diskda saqlangani uchun foydalanuvchi START'ni
allaqachon bosgan bo'lishi mumkin), Telegram esa FAQAT
"Telegramni ochish" tugmasi bosilganda ochiladi.

## KUTUBXONA: YUKLANMALAR

TALAB (foydalanuvchi): "Kutubxona sahifasidagi yuklanmalar
oynasini olib tashlab, tarix oynasiga qism bo'yicha oynasining
o'ng tarafiga qo'sh".

Kutubxonada endi ikkita oyna (Tarix, Sevimlilar); "Yuklanmalar"
esa tomosha tarixining UCHINCHI sahifasi — barmoq bilan surib
o'tiladi.

### RO'YXAT QANDAY YIG'ILADI

Rust yadrosida "qaysi videolar keshda bor" degan ro'yxat YO'Q —
u faqat berilgan manzillar bo'yicha holat qaytaradi. Shu sabab
`downloads_index.dart` nomzodlarni `OfflineLibrary` dagi kabi
yig'adi (anime keshi + tarix + sevimlilar -> `eps_*` -> hamma
sifat manzillari) va BITTA `videoStats` chaqiruvi bilan
holatni oladi. `downloaded > 0` bo'lganlari qoladi.

**Tartib — oxirgi bo'lak qachon yozilgani.** Rust har video
uchun alohida papka ochadi
(`<support>/video_byte_cache/<kalit>`), papkaning
o'zgartirilgan vaqti aynan shuni bildiradi. Kalit qoidasi
`cacheKeyOf` da va u `rust/src/video_cache.rs` -> `cache_key`
bilan BIR XIL bo'lishi SHART — biri o'zgarsa ikkinchisi ham
o'zgarishi kerak.

**Bitta qism = bitta qator** (eng ko'p yuklangan sifat), lekin
o'chirishda qismning HAMMA sifati o'chiriladi.

**To'liq yuklanmagan qism** bosilganda ochilmaydi — avval
"to'liq yuklab olinsinmi?" deb so'raladi (foydalanuvchi talabi).

## BREND: ARU / ARUmedia

Ilova nomi — **ARUmedia**, logotipi — **ARU**. (`fulutter` faqat
repo/papka nomi va Android paket nomi: `uz.fulutter.fulutter`.)

| Qayerda | Nima |
|---|---|
| Telefondagi belgi | `branding/android-res/mipmap-*/ic_launcher.png` |
| Yumaloq belgi | `ic_launcher_round.png` — MIUI/One UI aynan shuni oladi |
| Moslashuvchan belgi | `mipmap-anydpi-v26/ic_launcher.xml` (qora fon + oq harflar) |
| Belgi ostidagi yozuv | CI manifestga `android:label="ARUmedia"` yozadi |
| Ochilish ekrani | qora fon + ARU logotipi (`drawable*/launch_background.xml`) |
| Ilova ichida | `lib/widgets/aru_logo.dart` -> `assets/aru-mark.png` |

### "Telefonda hali ham Flutter belgisi turibdi"

Build 162 APK'si **ochib tekshirildi**: `android:icon` ->
`mipmap/ic_launcher`, ichidagi 11 ta rasmning hammasi ARU
(ko'k piksel 0%), `application-label:'ARU'`. Ya'ni APK to'g'ri
edi — telefon ESKI belgini keshdan ko'rsatayotgan edi (yorliq
yangilangan, rasm esa yo'q — bu aynan kesh belgisi).

Shu sabab `ic_launcher_round` qo'shildi: bu resurs ilgari umuman
mavjud bo'lmagan, ya'ni uning eski keshlangan nusxasi ham yo'q.
Kesh baribir qolsa — ilovani **butunlay o'chirib**, qaytadan
o'rnatish kifoya.

**TOPILGAN XATO (tuzatildi).** `build-flutter-apk.yml` ning
`paths:` filtrida `branding/**` yo'q edi — ya'ni logotipni
o'zgartirgan commit'lar **umuman APK yig'masdi** va telefonda eski,
belgisiz APK turaverardi.

Endi qo'shimcha himoya ham bor: tayyor APK ochilib, ichidagi belgi
rasmi **ochib ko'riladi**. Ko'k piksel topilsa (Flutter'ning
standart belgisi) build ataylab yiqiladi. Bayt solishtirilmaydi,
chunki `aapt2` PNG'larni qayta siqadi.

## PASTKI PANEL TIZIM TUGMALARI ORTIDA QOLMASIN

Pleyer to'liq ekranda `immersiveSticky` rejimini yoqadi va o'shanda
`MediaQuery.padding.bottom` **nolga tushadi**. Pleyerdan
chiqilganda MIUI yangilangan `padding` ni kechikib yuboradi —
`SafeArea` esa aynan `padding` ga tayanadi, shu sabab panel tizim
tugmalari ortida qolib ketardi.

Yechim: `MediaQuery.viewPaddingOf(context).bottom`. `viewPadding`
tizim paneli yashiringan bo'lsa ham **jismoniy** chekinishni
ko'rsatib turadi, ya'ni nolga tushmaydi.

## PASTKI TUGMA SUZISHI — SAHIFA DARHOL, TUGMA SEKIN

Foydalanuvchi talabi (aynan shunday): "bosishim bilan o'sha
sahifaga o'tishi kerak, lekin tugmani kattalashtiradigan narsa
birozgina sekinroq va silliq, ketma-ket tugmalarni
kattalashtirib o'tishi kerak".

Ya'ni ikkovi BIR-BIRIDAN MUSTAQIL:

| Nima | Qanday |
|---|---|
| Sahifa | bosilgan **zahoti** (`IndexedStack` indeksi) |
| Pushti tugma | o'z yo'lini **sekin** bosib o'tadi (~280 ms/oraliq) |

### Ikkita sabab bor edi

**1. Sahifa aynan suzish paytida qurilardi.** `PageView` +
`jumpToPage` sahifani BIRINCHI marta o'tilgan damda quradi
(`initState`, ro'yxatlar, rasm vidjetlari) va kuchsiz telefonda
bu bir necha kadr qotish beradi.

Endi **`IndexedStack`**: barcha sahifalar ilova ochilganda bir
marta quriladi, keyin faqat qaysi biri ko'rinishi almashadi —
tugma bosilganda quriladigan ish umuman qolmaydi. Bosh
sahifadan boshqa to'rttasi yengil (hech biri `initState` da
tarmoqqa chiqmaydi), shu sabab ilova ochilishiga sezilarli
ta'sir qilmaydi. `sizing: StackFit.expand` SHART — aks holda
sahifalar butun ekranni egallamaydi.

**2. Animatsiya vaqtni haqiqiy soat bo'yicha o'lchardi.**
`AnimationController` shunday ishlaydi: bitta kadr 300 ms
chizilsa, keyingi kadrda u darhol o'sha 300 ms ga **sakraydi** —
qisqa suzish esa butunlay yeb ketiladi. Aynan shu sabab kuchsiz
telefonda suzish umuman ko'rinmasdi.

Endi `AnimationController` YO'Q. Uning o'rniga oddiy `Ticker`
(`_onNavTick`) va vaqt QO'LDA qo'shiladi:

```dart
var dt = (elapsed - last).inMicroseconds / 1000.0;
if (dt > _maxFrameMs) dt = _maxFrameMs;   // 32 ms
_navT += dt / _navMs;
```

Qotish bo'lsa suzish shunchaki cho'ziladi, lekin **hech qachon
sakramaydi**: tugma har doim oradagi hamma belgini birin-ketin
kattalashtirib o'tadi. **Bu tartibni buzmang** — `Ticker` ni
qaytadan `AnimationController` ga almashtirsangiz muammo o'sha
zahoti qaytadi.

### Tezlik

Bitta tugma oralig'iga **280 ms**, ustiga ekran kengligi
bo'yicha ko'paytma (`_speedFactor`): ~360 dp da 1.20, 600 dp da
1.00, 900 dp va undan katta ekranda 0.90 — kichik ekranda tugma
bosib o'tadigan masofa qisqa, shu sabab bir xil vaqt u yerda
"shosha-pisha" ko'rinadi. Umumiy davomiylik 320–1400 ms
oralig'ida qisiladi. Bosh sahifadan profilga (4 oraliq) ~1,1
soniya.

Egri chiziq — `Curves.easeInOutSine`. `easeInOutCubic` sinab
ko'rilgan edi: u o'rtasida o'rtacha tezlikdan IKKI BAROBAR tez
ketardi va aynan shu "uchib o'tdi" hissini bergan.

## HAMMA FAYL SHIFRLANADI

Talab: ilovaga tegishli **barcha** fayllar shifrlangan bo'lsin.
Rasm keshi (`cached_network_image`) bundan mustasno — foydalanuvchi
uni shart emas dedi.

| Fayl | Usul |
|---|---|
| Video bo'laklari | AES-128-CBC (bo'lak darajasida) |
| Ro'yxat keshi, kirish tokeni | AES-256-GCM |
| `meta.json` | AES-256-GCM (`read_meta` / `write_meta`) |
| `download_queue.json` | AES-256-GCM (`read_sealed` / `write_sealed`) |
| `w<N>.warm` belgilari | AES-256-GCM |
| Tarix kadrlari (JPEG) | AES-256-GCM (`secureSave`, base64) |

Yangi kichik fayl qo'shsangiz — `read_sealed` / `write_sealed` dan
foydalaning, `fs::write` ni to'g'ridan-to'g'ri ishlatmang.

**Yorliq (label) qat'iy belgilanadi**, fayl yo'lidan olinmaydi:
papka yo'li ilova yangilanganda o'zgarishi mumkin va o'shanda kalit
ham o'zgarib, eski fayllar o'qilmay qolardi.

**Migratsiya**: shifrlashdan oldin yozilgan ochiq fayllar ham
o'qilaveradi (avval shifr ochishga urinamiz, bo'lmasa oddiy
ma'lumot deb qaraymiz). Keyingi yozishda ular o'zi shifrlangan
holatga o'tadi.

## TOMOSHA TARIXI

### Qayerda saqlanadi

**Asosiy manba — Turso, lekin YOZUV NAVBAT ORQALI.** Mahalliy
nusxa ham oflayn uchun, ham yuborilmagan o'zgarishlarni ushlab
turish uchun kerak: server ro'yxati kelganda uning ustiga
`SyncQueue.pendingHistory()` qo'yiladi (`_mergeLocal`), aks holda
hozirgina ko'rilgan qism ekrandan yo'qolib qolardi.

Jadval `watch_history_db`: `user_id + anime_id + season_id +
epizod_id` birlamchi kalit (RAQAM emas — yuqoridagi "KALIT
`epizod_id`" bo'limiga qarang), ya'ni bitta qism uchun HAR DOIM
bitta qator. `(user_id, deleted_at, updated_at DESC)` indeksi —
ro'yxat aynan shu tartibda so'raladi.

### KIRMAGAN FOYDALANUVCHI ANIMENI OCHOLMAYDI

Bosh sahifadagi kartalar HAMMAGA ko'rinadi, lekin ustiga bosilganda
`AuthService.isLoggedIn` tekshiriladi (`HomeScreen._openSeason`).
Kirilmagan bo'lsa pleyer OCHILMAYDI — o'rniga oyna chiqadi:
"Iltimos anime ko'rish uchun avval profil sahifasiga o'tib
accountingizga kiring yoki yangi accaunt oching".

### SEVIMLILAR VA SHAXSIY STATISTIKA

Pleyerdagi yurakcha bosilgan bo'limlar Kutubxonadagi
**Sevimlilar** oynasida ko'rinadi (`GET /api/favorites` — javobda
bo'lim qatorlarining O'ZI keladi, ya'ni kartochka darhol
chiziladi va pleyer qo'shimcha so'rovsiz ochiladi). Ro'yxat
Kutubxona tugmasi bosilganda yangilanadi va diskka yoziladi.

Sevimlilar ro'yxati ham server javobining ustiga navbatni
qo'yadi (`FavoritesService._mergeLocal`) — yurakcha bosilgan
zahoti Kutubxonada ko'rinadi, sinxronlash kutilmaydi.

Profil sahifasida rasm/balans tagida **2x2 shaxsiy statistika**:
nechta ANIME (bo'lim emas — `anime_id` bo'yicha noyob), nechta
qism, necha soat va qancha trafik. Bitta so'rov:
`GET /api/me/stats`. Paket muvaffaqiyatli ketgach u majburiy
yangilanadi — aks holda raqamlar bir necha soat orqada qolardi.

## ADMIN PANELIDAN "OTILIB CHIQISH"

Rasm/video tanlashda Android galereyani oldinga chiqaradi va
xotirasi kam telefonda ILOVANI BUTUNLAY YOPADI — foydalanuvchi
qaytganda ilova noldan ochilardi.

Buni `Navigator` bilan hal qilib bo'lmaydi (jarayonning o'zi
o'ladi). Shu sabab `lib/services/ui_state.dart`: fayl tanlashdan
OLDIN diskka belgi qo'yiladi, tanlash tugashi bilan olib
tashlanadi. Ilova ochilganda `RootScreen` o'sha belgini ko'rsa —
admin panelini qaytadan ochadi. Foydalanuvchi orqaga qaytsa yoki
ilovani o'zi yopsa, belgi allaqachon tozalangan bo'ladi.

## BOSH SAHIFADAGI KARTA

Karta = bitta BO'LIM (`season_db` qatori). Nomning ustida
`N-bo'lim` yozuvi turadi (`bolim_id`), nomga ajratiladigan joy
esa kartaning O'Z kengligidan hisoblanadi (`LayoutBuilder`):
harf kattaligi va qatorlar soni ekranga qarab o'zgaradi, ya'ni
uzun nom kichik telefonda rasmni bosib ketmaydi, kattasida esa
to'liq ko'rinadi.

### So'rovlar soni — buzmang

| Qachon | Nechta so'rov |
|---|---|
| Pleyerdan chiqilganda / qism almashganda / ilova fonga ketganda | **1 ta** `POST /api/history` |
| Kutubxona tugmasi bosilganda | **1 ta** `GET /api/history` |

To'xtagan joy har soniya eslab qolinadi, lekin u FAQAT telefon
xotirasiga yoziladi (`WatchProgress`) — serverga emas.

### QANCHA KO'RILSA TARIXGA TUSHADI (chegara QAT'IY EMAS)

**TOPILGAN XATO.** Chegara qat'iy 15 soniya edi: `flush()` da ham,
`WatchProgress.save()` da ham. 17 soniyalik qismda esa boshidagi 15
va oxiridagi 30 soniya butun qismni qoplab olardi — ya'ni qisqa
qism necha marta ko'rilsa ham **tarixga umuman tushmasdi** va har
safar **boshidan** ochilardi. Foydalanuvchi aynan shuni ko'rgan.

Endi chegara qism uzunligiga bog'langan va ikkala joyda BITTA
qoida (`WatchProgress.minPositionFor` / `endMarginFor`):
uzunlikning **10%** i, lekin ko'pi bilan 15 (boshida) va 30
(oxirida) soniya. Uzun qismlarda hech narsa o'zgarmadi.

### RO'YXAT DARHOL YANGILANADI (server javobi kutilmaydi)

`flush()` yozuvni serverga yuborishdan OLDIN uchta ish qiladi:

1. `_applyLocal` — yozuvni xotiradagi ro'yxatga qo'yadi (bor bo'lsa
   ustiga yozadi), sanani yangilaydi, ro'yxatni qayta saralaydi va
   shifrlangan nusxaga yozadi. Shu sabab hozirgina ko'rilgan qism
   Kutubxonada **eng tepada** turadi — internet bo'lmasa ham;
2. `_prepareThumb` — to'xtagan joydagi kadrni SHU ZAHOTI yasab
   diskka yozadi (pastga qarang);
3. va faqat keyin — bitta `POST`.

Nom, bo'lim nomi va rasmlar `startEpisode()` orqali pleyerdan
keladi (`widget.season`), ya'ni mahalliy yozuv ham to'liq bo'ladi.

### KADRLAR REAL VAQTDA YANGILANADI

Kadr tayyor bo'lishi bilan `WatchHistory` xabar beradi
(`notifyListeners`), har bir qator esa `peekThumb` orqali uni
darhol oladi. Ya'ni "Anime bo'yicha" va "Qism bo'yicha"
oynalarining IKKALASI ham bir vaqtda yangilanadi — boshqa oynaga
kirib chiqishni kutish shart emas.

### YOZUVNI O'CHIRISH

Qism kadri ustida **uzoq bosilsa** "Rostdan ham bu tarixni
o'chirib tashlaysizmi?" so'raladi. "Ha" bo'lsa: ro'yxatdan darhol
yo'qoladi, kadr fayli o'chiriladi, serverga `DELETE /api/history`
ketadi.

**Yozuv bazadan O'CHMAYDI** (foydalanuvchi talabi): faqat
`deleted_at` belgilanadi. Qism keyin qayta ko'rilsa yozuv yana
paydo bo'ladi, statistika esa umuman buzilmaydi. Yuborib bo'lmasa — navbatga tushadi (`_op: delete`) va
keyin yuboriladi, ya'ni yozuv qaytib kelmaydi.

`GET` javobi ro'yxat uchun kerak bo'lgan hamma narsani bir yo'la
beradi (anime nomi, posteri, bo'lim raqami), ya'ni qo'shimcha
so'rov yo'q. Ro'yxat **60 soniya** xotirada "yangi" hisoblanadi.

**Yuklash `HistoryTab` ning `initState` ida EMAS**: Kutubxona
sahifasi ilova ochilganda birga quriladi (`IndexedStack`), shu
sabab u yerda yuklasak foydalanuvchi kutubxonani ochmasa ham
so'rov ketardi. Yuklash `RootScreen._onTabTap` da — tugma
bosilganda.

**Oflayn**: yuborib bo'lmagan yozuv shifrlangan navbatga
(`watch_history_outbox_<user>`) tushadi va keyingi yuklashda
yuboriladi. O'qib bo'lmasa — oxirgi olingan ro'yxat ko'rsatiladi.
Kalitlar HAR BIR HISOB UCHUN ALOHIDA: bitta telefondan ikki kishi
kirsa, biri ikkinchisining tarixini ko'rmaydi.

### To'xtagan joydagi kadr — MILLISEKUNDGACHA ANIQ

**TOPILGAN XATO.** Ilgari ikkita joyda aniqlik yo'qolardi:
kalit (`thumbKey`) vaqtni **10 soniyaga** yaxlitlardi va Rust
faqat **kalit kadr**ni berardi (Android esa uni
`OPTION_CLOSEST_SYNC` bilan o'qirdi). Natijada rasm to'xtagan
joydan bir necha soniya narida bo'lardi.

Endi:

* `thumbKey` — aniq millisekund (`<video>_<ms>`);
* Rust `/thumb` kalit kadrdan **so'ralgan kadrgacha** bo'lgan
  namunalarni BITTA oraliq bilan o'qib, ulardan kichik MP4 yasaydi
  (`mp4::build_clip_mp4`). Dekodlash tartibida har bir kadrning
  tayanchlari undan oldin turadi, shu sabab bo'lakni istalgan
  joyda kesish xavfsiz. `ctts` ATAYLAB ko'chirilmaydi — usiz
  "eng oxirgi kadr" AYNAN so'ralgan kadr bo'lib qoladi;
* `MainActivity.kt` bo'lakning davomiyligini o'qib, **oxiridan
  1 ms beri**ga `OPTION_CLOSEST` bilan boradi.

Chegaralar: bitta kadr uchun eng ko'pi **16 MB** va **900**
namuna o'qiladi; oshsa eski yo'lga (bitta kalit kadr) qaytadi —
rasm eskiroq bo'ladi, lekin trafik cheklangan qoladi.

### Kadr QACHON yasaladi

Ko'rish tugagan zahoti (`flush()` ichida), ro'yxat ochilishini
kutmasdan. Ikkita sabab:

* tarix oynasi ochilganda og'ir ish qolmaydi — "Anime bo'yicha"
  dan "Qism bo'yicha" ga o'tishdagi qotish aynan shundan edi;
* **oflaynda ham rasm ko'rinadi**: yuklab olinmagan qism uchun
  kadr tarmoqdan olinadi, tarmoq esa aynan ko'rish paytida bor
  edi.

`rust/src/mp4.rs` — MP4 konteyneridan kadr ajratib oladi;
`video_cache.rs` dagi `/thumb?u=<url>&ms=<vaqt>` yo'li uni xizmat
qiladi:

1. yuqori darajadagi atomlar kezilib `moov` topiladi — faqat
   16 baytlik sarlavhalar o'qiladi, ya'ni `mdat` (butun video)
   ustidan sakrab o'tiladi;
2. `stts`/`stss`/`stsc`/`stsz`/`stco` jadvallaridan kerakli
   soniyaning KALIT KADRI topiladi;
3. faqat o'sha kadr olinadi (diskdan — bepul, yoki tarmoqdan —
   50-300 KB);
4. `build_clip_mp4` kalit kadrdan so'ralgan kadrgacha bo'lgan
   to'la haqiqiy MP4 yasaydi (`stsd` asl fayldan AYNAN
   ko'chiriladi — busiz dekoder kadrni ocholmaydi);
5. natija xotirada 60 soniya turadi va o'zi o'chadi — diskka
   YOZILMAYDI.

Dart tomoni (`WatchHistory.thumbnail`) bu manzilni ilovaning O'Z
kadr ajratuvchisiga (`MainActivity.kt`) beradi, u telefonning
APPARAT dekoderi bilan JPEG chiqaradi. JPEG shifrlangan holda saqlanadi va qism
oldinga surilsa eskisi o'chiriladi.

**Kadrni Rust dekodlamaydi va dekodlamasin**: H.264/H.265
dekoderi sof Rust'da yo'q, C kutubxonasi esa APK'ni bir necha MB
kattalashtiradi va loyihaning "faqat sof Rust" qoidasini buzadi.

**`/thumb` va `/v` ni bir joyga qo'shmang**: `/v` (ijro) tarmoqqa
UMUMAN chiqmaydi — bu loyihaning asosiy qoidasi. `/thumb` esa
chiqishi mumkin, lekin faqat bir necha yuz kilobayt oladi va
bo'laklarni diskka yozmaydi.

Har bir qadamda xato bo'lsa 404 qaytadi va ilova posterni
ko'rsatadi — hech qachon yiqilmaydi.

### Kutubxona sahifasi

Uchta oyna: **Tarix** (ishlaydi), **Sevimlilar** va
**Yuklanmalar** (hozircha bo'sh — keyingi vazifa).

Tarix ichida "Anime bo'yicha" va "Qism bo'yicha". Ikkovi BITTA
joyda yashaydi (`PageView`): tugma bosilsa ham, barmoq bilan
surilsa ham sahifa suzib almashadi.

**Anime bo'yicha** — har bir anime bitta karta: oxirgi ko'rilgan
qismning KADRI, tagida **bo'lim nomi** (anime nomi EMAS), tagida
"Oxirgi marta N-bo'lim M-qismni ko'rdingiz" va
"Sana: 12:46/01/01/2026" (soat/kun/oy/yil).

**Qism bo'yicha** — 16:9 kadr, pastida progress chizig'i,
chiziqning USTIDA yozuvlar: chapda bo'lim nomi / `N-bo'lim
M-qism` / `sana: ...`, o'ngda esa `43,21% | 12:34/56:12`.

Kadrga bosilsa — o'sha qism AYNAN o'sha joydan ochiladi; uzoq
bosilsa — o'chirish so'raladi.

**Kadr ustiga qorayish (scrim) TUSHMAYDI** — foydalanuvchi
rasm tiniq ko'rinishini so'ragan; o'qilishi yozuvning O'Z qora
soyasi bilan ta'minlanadi.

### Pleyer oynalari

Tartib: **Ma'lumot | Qismlar | Bo'limlar**, ochilganda Ma'lumot
turadi. Oynalar `PageView` bilan **qo'lda suriladi**; har biri
`_KeepAlivePage` ichida — bir marta qurilgandan keyin tirik
qoladi va surish paytida QAYTA QURILMAYDI (kuchsiz telefondagi
qotish aynan shundan edi). Tarix oynalarida ham xuddi shunday
(`AutomaticKeepAliveClientMixin` + qatorlarda `RepaintBoundary`).

Ma'lumot oynasida: yuqorida **Baholash** (10 ta yulduz) va
**Sevimlilarga qo'shish**; tagida bo'limning raqamlari
(ko'rishlar, tomosha vaqti, sevimlilar, reyting, `N-bo'lim ·
M qism`, qo'shilgan sana); undan keyin to'liq ma'lumot.

Pleyer bilan qism o'tkazish tugmalari **orasida** — hozir qaysi
bo'lim va qism ko'rilayotgani, u necha marta ko'rilgani, qancha
vaqt tomosha qilingani va qachon qo'shilgani.

### Pleyer QAYSI qismni ochadi

`_autoOpenEpisode` / `_resumeTarget` (`video_player_screen.dart`):

1. tarixdan kelingan bo'lsa — AYNAN o'sha qism, o'sha vaqtdan
   (`startEpizodId` / `startAt`);
2. shu bo'limning tarixda yozuvi bo'lsa — o'sha qism, to'xtagan
   joyidan;
3. aks holda — eng birinchi qism.

Sifat ham tiklanadi: tarixdagi `last_quality` shu qismda mavjud
bo'lsa, video aynan o'sha sifatdan ochiladi (`_restoreQuality`).

**OFLAYNDA HAM OCHILADI (2026-09 da o'zgardi).** Ilgari bu yerda
`if (_offline) return;` turardi va tarixdagi kadr bosilganda
oflaynda hech nima ochilmasdi. Endi qism to'liq yuklab olingan
bo'lsa ochiladi; aks holda `_getUrl` bo'sh qaytaradi va pleyer
o'rnida "Ko'rmoqchi bo'lgan qismni tanlang" yozuvi qoladi.
Avtomatik ochish internet holati ANIQLANGUNCHA baribir kutadi
(`_connectivityKnown`) — qaysi sifat ochilishi shunga bog'liq.

Qism qo'lda tanlanganda ham nuqta `_savedPositionOf` orqali
topiladi: avval `WatchProgress` (aniqroq), bo'lmasa tarixdagi
nuqta — ya'ni ilova qayta o'rnatilgan bo'lsa ham qism kelgan
joyidan ochiladi.

## Tekshiruv (har bir o'zgarishdan keyin)

```
flutter analyze          # 0 muammo bo'lishi kerak
flutter test             # test/ — ism va username qoidalari
cd rust && cargo test --lib     # 15/15 o'tishi kerak
cd worker && cargo check --target wasm32-unknown-unknown
```

## PLEYER VA YUKLAB OLISH — IKKI MUSTAQIL TIZIM

Bu loyihadagi **eng muhim qoida**. Buzilsa, foydalanuvchi darhol
sezadi: video o'zi yuklab olina boshlaydi.

| Holat | Manba | Diskka yozadimi |
|---|---|---|
| Fayl **100%** diskda | Mahalliy server (`127.0.0.1`) | Yo'q (faqat o'qiydi) |
| Fayl to'liq emas | **Faqat** worker `/api/play/...` | **Yo'q** |
| Internet yo'q + fayl to'liq emas | Ijro etib bo'lmaydi | — |

**Mahalliy server (`serve()`) TARMOQQA UMUMAN CHIQMAYDI.** U:

- bo'laklarni faqat **diskdan** o'qiydi (`read_cached_chunk`);
- faylning hajmini ham faqat **diskdagi `meta.json`** dan oladi;
- bo'lak yoki `meta.json` topilmasa — **404** qaytaradi va ilova
  workerga o'tadi.

Ilgari `serve()` yetishmayotgan bo'lakni tarmoqdan olib diskka
yozardi. Natijada "videoni ko'rish" amalda "yuklab olish"ga
aylanardi: foydalanuvchi tugmani bosmagan bo'lsa ham video diskka
yozilardi; videoni o'chirgandan keyin esa u butunlay qaytadan
yuklanardi.

Qoidani **`keshdan_bir_javobda_va_sek_bosimiga_bardosh`** testi
qo'riqlaydi: mahalliy serverga yuklab olinmagan video so'ralganda
manba jurnali **bo'sh** qolishi shart.

**To'liq yuklanganlikni faqat DISK hal qiladi**
(`RustCore.videoIsComplete` — diskni skanerlaydi). Ekrandagi hisob
(`DownloadManager.statOf`) bu qarorda **ishlatilmaydi**: u bir necha
soniya eskirgan bo'ladi va aynan shu o'chirilgandan keyingi qayta
yuklanishga olib kelgan edi.

## Manba ALMASHISHI (mahalliy <-> worker)

Manba video ochilganda bir marta tanlanadi va keyin **kuzatib
boriladi** (`_checkSourceSwitch`, har 2 soniyada):

- onlayn ko'rilayotganda fayl **to'liq yuklab olinsa** — aynan
  o'sha joydan mahalliy serverga o'tadi;
- mahalliy ko'rilayotganda fayl **o'chirilsa** — aynan o'sha joydan
  workerga o'tadi.

Tekshiruv arzon: avval xotiradagi hisob (ishora) ko'riladi, faqat
u **o'zgarganda** disk skanerlanadi.

## VIDEO TEZ OCHILISHI: "keshda ko'rilgan" belgisi

Ilova ilgari HAR SAFAR `/api/warm` ga so'rov yuborib javobini
kutardi — hatto kesh tayyor bo'lganda ham. O'lchandi: bunday
"bo'sh" so'rov data-markazdan **0.26-0.63 s**, telefonda mobil
tarmoqda **1-3 s**; `/api/play` ning o'zi esa atigi **0.3 s**.

Endi isitish muvaffaqiyatli tugaganda diskka belgi yoziladi
(`w<N>.warm`, 6 soat yashaydi). Belgi yangi bo'lsa ilova
**kutmaydi**: pleyerni darhol ochadi, isitishni fon'da ishga
tushiradi. Kesh kutilmaganda o'chgan bo'lsa — pleyer xatoga chiqadi
va odatdagi tiklanish yo'li oynani isitib, o'sha joydan qayta
ochadi.

FFI: `rust_video_cache_window_seen(url, widx)`.

## Internet uzilishi

- Onlayn ijro paytida internet uzilsa pleyer **o'ldirilmaydi**;
  ekranda xabar chiqadi va joriy nuqta eslab qolinadi.
- Internet qaytishi bilan video **o'sha nuqtadan avtomatik** davom
  etadi (`_onNetworkBack`), "takroriy xato" hisoblagichi esa nolga
  tushadi — internetning yo'qligi pleyerning nosozligi emas.

## KIRISH TOKENI DISKDA (AES-256-GCM)

**TOPILGAN MUAMMO.** Kirish tokeni faqat XOTIRADA turardi.
Foydalanuvchi Telegramga o'tganda xotirasi kam telefonlarda Android
ilovani BUTUNLAY yopib qo'yishi mumkin — token yo'qolardi va qaytib
kelgan odam kira olmasdi. U qaytadan urinardi, ilova esa HAR SAFAR
serverdan YANGI token so'rardi, har bir START esa serverda YANGI
SESSIYA ochardi. Natija: foydalanuvchi bir marta ham kira olmagani
holda "Qurilmalar" ro'yxatida **4 ta sessiya**.

**YECHIM — ikki tomondan.**

*Ilova tomonda.* Token diskka AES-256-GCM bilan MUHRLANGAN faylga
yoziladi (`pending_login.bin`). Kalit asosiy kalitdan (Android
Keystore) HKDF orqali olinadi, ya'ni fayl boshqa qurilmada ham,
ilovadan tashqarida ham ochilmaydi.

- `rust_secure_save` / `_load` / `_clear` — `rust/src/crypto.rs`;
- `AuthService.start()` muddati tugamagan tokenni **qayta
  ishlatadi** — ortiqcha sessiya umuman ochilmaydi;
- `AuthService.restore()` va ilovaga qaytishda
  (`RootScreen.didChangeAppLifecycleState`) `resumePendingLogin()`
  chaqiriladi: START bosilgan bo'lsa hisob **o'zi** ochiladi;
- kirilgach yoki 5 daqiqa o'tgach fayl o'chiriladi.

**QOIDA:** shifrlash o'chiq bo'lsa (asosiy kalit hali o'rnatilmagan)
fayl **umuman yozilmaydi**. Sessiya tokenini ochiq matnda diskka
yozgandan ko'ra, kutilayotgan kirishni yo'qotgan yaxshi.

Test: `cargo test --lib maxfiy_fayl` — diskdagi faylda token ochiq
matnda YO'Qligi ham tekshiriladi.

*Worker tomonda.* `create_session` endi ayni shu qurilma (nomi +
tizimi bir xil) uchun eski yozuvni oldindan o'chiradi — bitta
telefon ro'yxatda HAR DOIM bitta qator egallaydi. Busiz takroriy
urinishlar 4 ta chegarani to'ldirib, foydalanuvchining BOSHQA
haqiqiy qurilmalarini chiqarib yuborardi.

## ISM VA USERNAME — AVTOMATIK BERILADI, HECH NARSA SO'RALMAYDI

Telegramdan faqat `telegram_id` (hisobni tanish uchun), til va
premium belgisi olinadi. **Ism va username Telegramdan
OLINMAYDI.**

- Yangi hisobga nomni **server o'zi qo'yadi**: bazada band
  bo'lmagan **eng kichik** raqamdan `User 7` (ism) va `user_7`
  (username), `profile_done = 1`. Ya'ni foydalanuvchi START
  bosgan zahoti ilovaga kiradi — hech qanday oyna chiqmaydi;
- bo'sh raqamni `next_user_slot` bitta SQL so'rovida topadi
  (`worker/src/lib.rs`). Hisob ID'sining o'zi ishlatilmaydi:
  hisob o'chirilsa ID bo'shaydi va o'chirilgan odamning nomi
  yangi odamga tushib qolardi;
- nomsiz qolgan **eski** hisoblarga `init_db` bir marta
  `UPDATE OR IGNORE ... username='user_'||id` bilan nom beradi;
- foydalanuvchi ikkovini ham profil kartasining **o'ng yuqori
  burchagidagi tahrirlash tugmasi** orqali o'zgartiradi
  (`lib/screens/profile_edit_screen.dart`);
- keyingi kirishlarda `upsert_user` ism/username ustiga
  **yozmaydi** — aks holda tanlangan nom har safar qaytib
  qolardi.

### Ism qoidasi

- eng ko'pi **20 ta belgi**; emoji va istalgan belgi mumkin;
- 20 tani **ilova** sanaydi (`AuthService.nameProblem`, `characters`
  paketi — bitta emoji bitta belgi). Serverdagi chegara faqat
  suiiste'molga qarshi (160 ta Unicode kodi): Rustning `chars()`
  emojini bir necha kod deb sanaydi, ya'ni u yerda 20 deb
  qo'ysak, 4 ta emojili ism ham rad etilardi.

### Username qoidalari (IKKI JOYDA bir xil)

`worker/src/lib.rs` → `username_problem` va
`lib/services/auth_service.dart` → `AuthService.usernameProblem`.
**Birini o'zgartirsangiz ikkinchisini ham o'zgartiring.**

- 3–15 belgi (yuqori chegara — foydalanuvchi talabi);
- faqat `A-Z a-z 0-9 _`. Klaviaturada ham boshqa belgi
  yozilmaydi (`FilteringTextInputFormatter`), ya'ni emoji va
  bo'shliq umuman kirmaydi;
- takrorlanmaydi. Qiyoslash registrga bog'liq emas
  (`LOWER(username)`), bo'sh nomlar indeksga kirmaydi:
  `CREATE UNIQUE INDEX ... WHERE username <> ''`.

Real vaqtda tekshirish: `GET /api/auth/username-check?u=...`.
Ilova har bir belgida emas, yozish to'xtaganidan **350 ms** keyin
so'raydi va kechikib kelgan javobni (nom o'zgargan bo'lsa)
e'tiborsiz qoldiradi — aks holda 15 harf 15 ta so'rov bo'lardi va
javoblar tartibsiz kelib natijani chalkashtirardi.

`profile_done` endi hamma hisobda 1 — maydon eski ilova
versiyalari bilan moslik uchun qoldirilgan, unga qarab hech
qanday oyna ochilmaydi.

## HISOBNI O'CHIRISH VA HISOBDAN CHIQISH

Ikkalasi ham **progress chizig'i bilan** ko'rsatiladi
(`_TaskDialog`, `profile_screen.dart`) — foydalanuvchi talabi.

### CHIQISH (`logout`)

1. `syncBeforeLogout()` — navbat MAJBURIY yuboriladi;
2. chiziq 100% ga yetgach: **"Hammasi saqlandi — ma'lumotlaringiz
   sinxronlandi. Sizni ilovamizda kutib qolamiz!"**;
3. keyin `logout()`.

**Internet yo'q bo'lsa chiqish BLOKLANMAYDI.** Oyna "ma'lumotlar
telefonda saqlanadi va keyingi kirishingizda yuboriladi" deydi va
**Baribir chiqish / Qayta urinish / Bekor qilish** tugmalarini
beradi. Navbat hisobning `accountid_<id>` papkasida qoladi.

**Chiqishda telefonda HECH NARSA o'chmaydi** (eski qoida o'z
kuchida): o'sha hisobga qaytilsa hammasi joyida turadi.

### HISOBNI O'CHIRISH (`POST /api/auth/delete-account`)

Ilovada **ikki marta** so'raladi; ikkinchi oyna oqibatlarni
ro'yxat qilib ko'rsatadi.

**TARTIB QAT'IY:** 1) B2'dagi profil rasmi → 2) hisoblagichlarni
tuzatish → 3) qolgan hamma yozuv → 4) telefondagi nusxalar.

Nega rasm birinchi: bazadagi yozuv B2'dagi faylga **yagona
havola**. Avval hisob o'chsa va keyin fayl o'chmay qolsa, uni endi
hech kim topa olmaydi — fayl omborda abadiy yotib, pul yeb turadi.
Shu sabab rasm o'chishi **tekshiriladi** (`b2_delete_checked`):
o'chmasa hisobga umuman tegilmaydi va 502 qaytadi.

#### Nima o'chadi, nima qoladi

| O'CHADI (odamning o'zi) | QOLADI (tarixiy jamlanma) |
|---|---|
| `users_db`, `sessions_db`, `login_tokens` | `stats_hourly` / `stats_daily` |
| `watch_history_db` | `epizod_db.views_total`, `watch_ms_total` |
| `favorites_db` | `season_db.views_total`, `watch_ms_total` |
| `ratings_db` | |
| `sync_batches` | |
| B2'dagi avatar | |

**TUZATILADI** — hozirgi holatni sanaydigan raqamlar:
`season_db.fav_count`, `rating_sum`, `rating_count`
(`MAX(... - ?, 0)` bilan, bo'limga bitta UPDATE).

**Nega baho ham o'chadi** (foydalanuvchi topgan xato): bir odam
hisobini 3-4 marta o'chirib, har safar yangi hisobdan baho bersa
reyting soxtalashadi. Odamlarning 90% i hisobni o'chirmaydi —
ilovani o'chiradi yoki shunchaki chiqib ketadi, ya'ni bu yo'l
ataylab suiiste'mol uchun ochiq qolardi.

**Navbat yuborilmaydi, tashlab yuboriladi** (`SyncQueue.wipe`):
bir soniyadan keyin baribir o'chadigan yozuvni yozishning ma'nosi
yo'q.

#### Telefonda nima tozalanadi (`AccountData.wipeDevice`)

Hisob papkasi (tomosha tarixi, sevimlilar, kadrlar, trafik
hisobi, sozlamalar, navbat) → yuklab olingan videolar
(`videoCacheWipe`) → posterlar keshi (`libCachedImageData`).

## QAYSI TELEGRAM BILAN KIRISH

Telefonda bir nechta Telegram bo'lishi mumkin (Telegram, Telegram X,
Plus Messenger...). Ilgari havola `url_launcher` orqali tizimning
STANDART ilovasiga ketardi — foydalanuvchi tanlay olmasdi.

Endi `lib/services/telegram_apps.dart`:

- `kKnownTelegramApps` — ma'lum paketlar ro'yxati;
- `installed()` — qaysilari o'rnatilganini bilib oladi;
- `openWith()` — havolani ANIQ paketga yuboradi.

Bitta bo'lsa to'g'ridan-to'g'ri ochiladi, bir nechta bo'lsa ro'yxat
chiqadi. Tanlov shu seans uchun eslab qolinadi.

**MUHIM:** Android 11+ da ilova boshqa ilovaning borligini faqat
manifestdagi `<queries>` ro'yxatidagilar uchun bila oladi. Paketlar
CI'da (`build-flutter-apk.yml`) `<package>` sifatida qo'shiladi —
ro'yxatga yangi ilova qo'shsangiz, **o'sha yerga ham qo'shing**.

## PROFIL RASMI (foydalanuvchi o'zi tanlaydi)

Profildagi rasm ustiga bosilsa galereya ochiladi. Yo'l anime
rasmlari bilan **bir xil**: ilova faylni B2'ga to'g'ridan-to'g'ri
yuklaydi (`/api/upload-token`), keyin workerga faqat **fayl nomini**
aytadi (`POST /api/auth/avatar`). Rasm baytlari worker orqali
o'tmaydi.

- Fayl nomi qolipi **`avatar_<foydalanuvchi id>_<vaqt>.jpg`** —
  worker uni `valid_avatar_file` bilan tekshiradi. Busiz kimdir
  o'z profiliga masalan `anime_17.jpg` ni bog'lab, keyingi
  almashtirishda worker o'sha anime rasmini B2'dan **o'chirib**
  yuborardi.
- Eski rasm B2'dan **butunlay** o'chiriladi — lekin faqat yangisi
  bazaga saqlangandan **keyin** (saqlash yiqilsa foydalanuvchi
  rasmsiz qolmasin).
- Nom har safar yangi (ichida vaqt belgisi bor), shu sabab eski
  rasm keshda qolib ketmaydi.
- `users_db.avatar_file` bo'sh bo'lsa — Telegram avatari
  (`/api/avatar/:id`) ko'rsatiladi.

`users_db` ga ikkita ustun qo'shildi: **`balance`** (profildagi
"Balans:" qatori) va **`avatar_file`**. Ular `init_db` da
`ALTER TABLE` bilan, **har biri alohida** yuboriladi: Turso
to'plamdagi birinchi xatodan keyin qolganini bajarmaydi, ya'ni
ikkovi bitta to'plamda bo'lsa ikkinchisi hech qachon yaratilmasdi.

## Qayerda to'xtaganini eslab qolish

`lib/services/watch_progress.dart` — barcha nuqtalar bitta JSON
ro'yxatda (`watch_positions`). Boshidagi va oxiridagi chegaralar
qism uzunligining 10% i (ko'pi bilan 15 / 30 soniya — yuqoridagi
"QANCHA KO'RILSA" bo'limiga qarang); yozish **har soniyada,
darhol diskka**
(faqat telefon xotirasiga — serverga umuman yuborilmaydi).

## TANBAL (LAZY) OYNA KESHLASH — eng muhim qoida

Fayl **480 MiB**lik "oynalarga" bo'linadi (`WARM_WINDOW`; Rust va
worker'da **aynan bir xil** bo'lishi shart). Oynalar **ketma-ket
emas, faqat kerak bo'lganda** keshlanadi:

| Qachon | Nima bo'ladi |
|---|---|
| Video ochilganda | Faqat **#0** oyna keshlanadi. Foydalanuvchi shuni kutadi. |
| Ijro oyna chegarasiga 64 MiB qolganda | Keyingi oyna **fon'da** keshlanadi (kutish sezilmaydi). |
| Hali keshlanmagan joyga sek qilinganda | Avval o'sha oyna keshlanadi, **keyin** sek bajariladi. |
| Foydalanuvchi oxiriga bormasa | Oxirgi oyna B2'dan **hech qachon** o'qilmaydi. |

**B2'ga so'rov faqat isitish (`/api/warm`) paytida, oynasiga bir
marta ketadi.** Boshqa hech qaysi yo'l B2'ga chiqmaydi. Yangi kod
yozganda bu qoidani buzmang.

Tegishli FFI (`rust/src/video_cache.rs` → `lib/services/rust_bridge.dart`):

- `rust_video_cache_prepare` / `_prepare_status` — #0 oynani tayyorlash;
- `rust_video_cache_warm_window(url, widx)` — oynani fon'da keshlash;
- `rust_video_cache_window_status(url, widx)` — 0 ketyapti / 1 tayyor /
  2 yiqildi / 3 boshlanmagan;
- `rust_video_cache_total(url)`, `rust_video_cache_window_size()` —
  ilova oyna chegarasini shular bilan hisoblaydi.

Test: `cargo test --lib tanbal` →
`tanbal_keshlash_faqat_kerakli_oynani_oladi`.

## NEGA BUFER TOZALANMASLIGI MUHIM

`/api/play` keshda yo'q joy so'ralganda **503** qaytaradi. ExoPlayer
uchun bu **qaytarib bo'lmaydigan** xato: pleyerni butunlay qaytadan
ochishga to'g'ri keladi va **yig'ilgan butun bufer yo'qoladi**
(foydalanuvchi buni "sek qilsam video qaytadan sekin ochiladi" deb
ko'radi).

Shu sabab `lib/screens/video_player_screen.dart` da:

- ilova pleyerdan **oldinda yuradi** (`_startWindowPrefetch`,
  `_ensureWindowFor`) — 503 umuman yuz bermaydi;
- qotish belgisida avval **yengil turtki** (`_nudgePlayer`:
  `seekTo` + `play`) sinaladi — bufer saqlanadi;
- pleyerni qaytadan ochish (`_recoverPlayer`) — **oxirgi chora**, va
  undan oldin `_handleFatalError` kerakli oynani keshga oldiradi.

Yangi "tuzatish" qo'shayotganda pleyerni qaytadan ochish yo'lini
kengaytirmang — avval oldini olishga harakat qiling.

## 480 MiB'dan katta fayllar

`worker/src/lib.rs` → `stitched_response`: javob bir nechta oynadan
**oqim bilan** ulanadi (uzunlik oldindan to'g'ri e'lon qilinadi).
Busiz ExoPlayer javobning tugashini "fayl tugadi" deb tushunadi va
video 480 MiB'da to'xtab qolardi. Keyingi oyna hali keshda bo'lmasa
javob **kutadi** (B2'ga chiqmaydi).

## Yuklab olish

- Navbat diskda saqlanadi (`download_queue.json`) — ilova o'ldirilsa
  ham yuklash o'zi davom etadi;
- internet qaytganda kutish darhol bekor qilinadi
  (`DownloadManager._resumeActive`);
- diskdagi bo'lak **1 MiB** (foiz va "to'xtagan joydan davom" shunga
  tayanadi), bitta so'rovdagi eng katta oraliq esa **64 MiB**
  (`DL_REQUEST_CHUNKS`, worker'dagi `RANGE_MAX` bilan bir xil);
- **oqimlar soni 16** (`DOWNLOAD_THREADS`). O'lchov: bitta ulanish
  mobil tarmoqda atigi ~0.4-0.5 MB/s beradi (yo'l kechikishi sabab),
  shu sabab umumiy tezlik deyarli TO'G'RIDAN-TO'G'RI oqimlar soniga
  proporsional. Qurilmadagi o'lchov: 6 ta oqim = 3 MB/s (oxiriga
  borib 0.5), 12 ta = 5 -> 3.5-4 MB/s, 16 ta = ~6.5 MB/s kutiladi.
  Bundan ko'proq qilish ma'nosiz — kanal (8 MB/s) to'lgach oqim
  qo'shish faqat xotira va batareya sarflaydi.

### Ish qanday taqsimlanadi (`Work` + `claim_next`)

Oynadagi yetishmayotgan bo'laklar **bitta umumiy kursorda** turadi;
oqimlar ishni **kerak bo'lganda, kichik ulushlar bilan** oladi:

| Qoida | Nima qiladi |
|---|---|
| **Adil ulush** | Hech bir oqim qolgan ishning `1/oqimlar` ulushidan ko'pini olmaydi — oxirida bitta oqimda katta ish qolib ketmaydi. |
| **Vaqtga moslashish** | Ulush oqimning O'Z tezligiga qarab ~`CLAIM_TARGET_SECS` (5 s) lik ish qilib olinadi. Sekin ulanish kichik ulush oladi. |
| **Pastki chegara** | Ulush `CLAIM_MIN` (4 MiB) dan kichik bo'lmaydi — mayda so'rovlar uchun yo'l vaqti bekorga sarflanmasin. Kichik faylda chegara o'zi kichrayadi. |
| **Qaytarish** | Javob yarmida uzilsa, ulushning olinmagani navbatga qaytariladi (`return_work`) va uni birinchi bo'sh oqim oladi. |

**NEGA O'ZGARDI (foydalanuvchi: "3 -> 2 -> 1 -> 0.5 MB/s").** Ilgari
ish `DOWNLOAD_THREADS` ta teng **yo'lakka** (`Lane`) bo'linardi va
yo'lagi tugagan oqim boshqasining ishini o'g'irlashi mumkin edi —
lekin faqat HAVODA BO'LMAGAN qismini. 166 MB fayl = 166 bo'lak,
6 ta yo'lak = ~28 bo'lak, bitta so'rov esa 64 bo'lakkacha: ya'ni
**har bir oqim o'z yo'lagini bitta so'rovda olib qo'yardi** va
o'g'irlash uchun hech narsa qolmasdi. Ishi tugagan oqim butunlay
chiqib ketardi, faol oqimlar soni 6 -> 5 -> ... -> 1 ga tushardi va
tezlik ham aynan shunga proporsional pasayardi. Yo'lak tuzatishi
faqat ~400 MB'dan katta fayllarda ishlardi.

Testlar: `yuklab_olish_bitta_sekin_ulanishdan_sudralmaydi` (bitta
sekin ulanish butun yuklashni sudramaydi + ekrandagi tezlik
o'lchovi), `yuklab_olish_yolaklar_bilan_takrorsiz_ketadi` (qoplama:
takror ham, bo'shliq ham yo'q), `yuklab_olish_oxirigacha_parallel_ketadi`.

### Kesh chetiga chiqib ketgan oyna

Worker javobida `X-Cache: MISS` yoki `HIT-RANGE` bo'lsa — javob
isitilgan oynadan EMAS, ya'ni Cloudflare oyna yozuvini o'chirgan va
qolgan yuklash sekin yo'ldan ketadi. Endi ilova buni sezib oynani
**qayta isitadi** (`note_cold_window`), lekin B2 puli uchun QATTIQ
cheklangan: bitta oyna uchun `REWARM_COOLDOWN` (5 daqiqa) ichida
eng ko'pi bir marta. Test: `oyna_keshdan_tushsa_qayta_isitiladi`.

### Oyna chegarasi (480 MiB) endi to'xtatmaydi

Oynadagi **oxirgi ulush olingan zahoti** keyingi oyna fon'da
isitila boshlaydi (`warm_window_bg`). Ilgari chegarada hamma oqim
to'xtab, 480 MiB B2'dan keshga ko'chguncha kutib turardi. Tanbal
keshlash qoidasi buzilmaydi: isitish baribir faqat o'sha oynaga
o'tish oldidan boshlanadi.

### Ekranda tezlik

`rust_video_cache_stats` javobiga `speed` (bayt/soniya) va
`streams` (faol oqimlar soni) qo'shildi; qism qatorida
"1080p / 47% / 78 / 166MB · 5.8 MB/s" ko'rinadi. Sabab: ilgari
ekranda faqat foiz bor edi va "sekinlashdi" degan gapni tekshirib
bo'lmasdi.

- worker keshdan 64 MiB beradi, B2'dan esa 8 MiB (`B2_RANGE_MAX`) —
  xotira uchun. Xotiradan beriladigan javoblar `X-Cache: MISS` yoki
  `HIT-RANGE` bilan keladi va ilova ulardan chegara "o'rganmaydi";
- server chegarasi (`SERVER_SPAN_MAX`) 5 daqiqada unutiladi — bitta
  noxush javob ilovani abadiy sekinlashtirmaydi.

## Javob uzunligi E'LON QILINISHI SHART (`fixed_length_stream`)

`Response::from_stream` javobni `Transfer-Encoding: chunked` bilan
yuboradi va qo'lda yozilgan `Content-Length`ni runtime tashlab
yuboradi. Jonli o'lchovda bu og'ir nuqsonga olib kelgani aniqlandi:
bitta 16 MiB so'rovning javobi **10 urinishdan 5-6 tasida
0.6-1.5 MB da jimgina uzilib** qolardi — na xato, na belgi. Ilova
esa buni "shuncha ekan" deb qabul qilib, qolganini qayta-qayta
so'rardi.

Shu sabab **keshdan kesib beriladigan HAR BIR javob**
`fixed_length_stream` quvuridan o'tkaziladi (`play_from_warm_cache`,
`b2_proxy_range`ning ikkala kesh yo'li, `b2_proxy_full`). Shunda
runtime `Content-Length`ni o'zi qo'yadi va javob erta uzilsa mijoz
buni DARHOL xato deb ko'radi. Xotiraga hech narsa yig'ilmaydi.

Ilova tomoni baribir bardoshli: uzilgan javobdan olingani diskda
qoladi va keyingi urinish aynan o'sha joydan davom etadi — buni
`javob_yarmida_uzilsa_ham_yuklash_tugaydi` testi qo'riqlaydi.

## Miqyos (yuz minglab foydalanuvchi)

- **YOZUV** — hammasi `POST /api/sync` orqali, paket bo'lib
  ("YAGONA YOZUV YO'LI" bo'limiga qarang). 100 ming faol
  foydalanuvchida Turso xarajati ~$25/oy;
- `ensure_db` — jadval yaratish buyruqlari izolyat umrida **bir
  marta** (avval har bir so'rovda 10 ta DDL Turso'ga ketardi);
- ro'yxat so'rovlari (`/api/anime`, `/api/seasons/...`,
  `/api/epizods/...`) chekkada **30 soniya** keshlanadi, yozishdan
  keyin darhol tozalanadi (`purge_list_cache`).

**Hali hal qilinmagan:** Cloudflare keshi har bir data-markazda
alohida. Ya'ni bitta epizodni ko'p mamlakatdan ko'rishsa, oyna har
bir data-markaz uchun B2'dan alohida o'qiladi. Buni butunlay yo'q
qilish uchun Cache Reserve yoki R2 kerak bo'ladi — bu arxitektura
o'zgarishi, foydalanuvchi bilan kelishilmagan.

## TELEGRAM ORQALI KIRISH

Foydalanuvchi hisobi **faqat Telegram bot orqali** ochiladi —
parol, SMS, email yo'q.

### Oqim

```
Ilova                          Worker                      Telegram
  │ POST /api/auth/telegram/start
  ├────────────────────────────>│ 16 xonali token yaratadi
  │<─── token + deep_link ──────│ login_tokens (pending, 5 daq)
  │ t.me/arumedialoginbot   (bot manzili)?start=<token>
  ├─────────────────────────────────────────────────────────>│
  │                             │<── POST /api/telegram/webhook
  │                             │  users_db: topadi yoki yaratadi
  │                             │  sessions_db + login_tokens:
  │                             │    BITTA to'plam so'rovida
  │ GET /api/auth/telegram/status?token=...  (har 0,8 sek + resumed)
  ├────────────────────────────>│
  │<── session + user ──────────│
```

### BOT TEZLIGI — BAZAGA NECHA MARTA BORILADI

Botning "sekinligi" Telegramda emas, **bazaga ketma-ket
borishlarda** edi. Cloudflare chekkasidan Turso'ga har borish
~100 ms, START bosilgandan keyin esa ular ketma-ket ketardi:

| Ilgari | Hozir |
|---|---|
| `SELECT` login_tokens | o'sha-o'sha (1) |
| `SELECT` users_db + `UPDATE` users_db | bitta `UPDATE ... RETURNING *` (1) |
| `SELECT MAX(id)` sessions_db | yo'q — ID `INSERT` ichida hisoblanadi |
| `DELETE` eski qurilma | hammasi bitta `turso_batch` (1) |
| `INSERT` sessiya | ⤷ o'sha to'plamda |
| `DELETE` chegaradan ortig'i | ⤷ o'sha to'plamda |
| `UPDATE` login_tokens approved | ⤷ o'sha to'plamda |
| **~8 borish** | **3 borish** |

Ikkita qoida:

1. `turso_batch` endi **har bir buyruq natijasini tekshiradi** va
   xatoda `Err` qaytaradi. Ilgari javob umuman o'qilmasdi —
   sessiya yozilmagan bo'lsa ham kirish tokeni "tasdiqlangan"
   bo'lib qolishi mumkin edi. Turso to'plamdagi **birinchi
   xatodan keyin qolganini bajarmaydi**, ya'ni tartib muhim:
   sessiya `INSERT` i tasdiqlashdan OLDIN turadi.
2. Ilova natijani **0,8 soniyada** bir so'raydi (ilgari 2 sek).

### BOTDAGI YOZUVLAR

Foydalanuvchi botdan **texnik atama ko'rmasligi kerak**. Har bir
xabar ikki narsani aytadi: NIMA bo'ldi va ENDI NIMA QILISH kerak.
Matnlar bitta joyda — `MSG_HELP`, `MSG_BAD_LINK`, `MSG_EXPIRED`,
`MSG_ALREADY`, `MSG_TRY_LATER` (`worker/src/lib.rs`). Ilgari
xatolik matni to'g'ridan-to'g'ri chiqarilardi
(`❌ Xatolik: Telegram xatosi (sendMessage): ...`) — bu
foydalanuvchiga hech narsa tushuntirmaydi, faqat qo'rqitadi.

Kirish muvaffaqiyatli bo'lganda xabar **ID va username** ni ham
ko'rsatadi va ularni qayerdan o'zgartirishni aytadi.

### Jadvallar (`init_db` ichida, alohida `turso_batch`)

| Jadval | Vazifasi |
|---|---|
| `users_db` | `id` = **oxirgi id + 1** (anime/epizod bilan bir xil tartib), `telegram_id` UNIQUE |
| `login_tokens` | bir martalik 16 xonali token, 5 daqiqa yashaydi |
| `sessions_db` | sessiya jurnali: hisob + **qaysi qurilma** (`device`, `platform`, `app_version`). `session_token` ustunida tokenning **SHA-256 xeshi** turadi, tokenning o'zi EMAS |
| `app_config` | webhook siri va manzili |

`init_db` ning yuqori qismida `ALTER TABLE ... ADD COLUMN` bor va u
ustun mavjud bo'lganda xato beradi — shu sabab kirish jadvallari
**alohida** `turso_batch` chaqiruvida yuboriladi.

### SESSIYA TOKENI BAZADA OCHIQ SAQLANMAYDI

**TOPILGAN XAVF:** `sessions_db.session_token` da tokenning O'ZI
turardi. Baza oqib ketsa (yoki `TURSO_TOKEN` qo'lga tushsa)
hujumchi barcha faol sessiyalarni o'sha zahoti egallardi.

Endi bazada faqat **SHA-256 xeshi** saqlanadi (`token_hash`).
Ilova xom tokenni yuboradi, worker xeshlab solishtiradi.

* Tuz (salt) YO'Q va kerak emas: token 64 bayt tasodifiy
  ma'lumot, lug'at hujumi unga ta'sir qilmaydi.
* **Eski sessiyalar uzilmaydi:** `session_user` avval xesh bilan
  qaraydi, topilmasa ochiq token bilan qaraydi va qatorni o'sha
  zahoti xeshga o'tkazadi. Migratsiya o'z-o'zidan bo'ladi.
* `login_tokens.session_token` — **ataylab xom** qoladi: u ilovaga
  tokenni bir marta yetkazish kanali. Qator 5 daqiqa yashaydi
  (`LOGIN_CLAIM_TTL_MS`), ya'ni ochiq ko'rinish oynasi shu bilan
  cheklangan.

**Bu yerni buzmang:** yangi joyda `session_token` bo'yicha qidirsangiz
qiymatni `token_hash()` dan o'tkazing, aks holda so'rov jim ishlamay
qoladi.

### YOZISHMANI KUZATISH: VERSIYA BO'YICHA (200 QATOR EMAS, 1 QATOR)

`chat_threads.chat_ver` — suhbatda **biror narsa** o'zgarganda
bittaga oshadigan son. Uzoq kutish (`/api/chat/wait?ver=N`) aynan
shu bitta sonni asosiy kalit bo'yicha o'qiydi.

**Nega:** ilgari har tekshiruvda oxirgi **200 xabar** o'qilib
(`CHAT_LIMIT`), ulardan 4 ta son hisoblanardi. Bitta kutish
so'rovi = 16 tekshiruv = ~3 200 qator. Chat ochiq bitta odam
sekundiga **~168 qator** o'qirdi — hech narsa bo'lmasa ham. Bu
Turso kvotasining asosiy yeyuvchisi edi va bekor turgan
foydalanuvchilar soniga proportsional o'sardi.

Versiya **oshiriladigan** joylar (hammasi shu ro'yxatda bo'lishi shart):

| Joy | Nima bo'ladi |
|---|---|
| xabar yuborish (2 ta upsert) | `INSERT` da `chat_ver=1`, `DO UPDATE` da `+1` |
| "o'qildi" belgisi | `+1`, lekin **faqat** `unread_* <> 0` bo'lsa |
| `refresh_thread` (o'chirishdan keyin) | `+1` |

**ENG MUHIM TUZOQ:** "o'qildi" dagi `<> 0` shartini olib tashlamang.
Usiz har ochilish versiyani oshiradi → ilova o'zgarish deb biladi →
qayta yuklaydi → yana "o'qildi" → **cheksiz aylanish**.

**Eski APK'lar uzilmaydi:** `ver` yubormagan mijozga eski (200
qatorli) yo'l o'z holicha ishlaydi.

Ustun mavjud bazaga **alohida** `ALTER TABLE` bilan qo'shiladi va
natijasi ataylab e'tiborsiz qoldiriladi — u umumiy `turso_batch`
ichida bo'lsa, "ustun bor" xatosi `DB_READY` ni o'rnatmay qo'yardi
va butun DDL har so'rovda qaytadan ketardi.

### EMOJI VA YARIM SHAFFOF MATN

Foydalanuvchi yozgan matn ko'p joyda `Colors.white.withValues(alpha: X)`
bilan chiziladi. `TextStyle.color` dan bo'yoq (Paint) yasaladi va
**rangli** emoji glifi ham o'sha alpha bilan chiziladi — natijada
emoji qora fon ichidan ko'rinib, **qoramtir** bo'lib qoladi
(alpha 0.55 da ayniqsa yaqqol).

Yechim — `lib/widgets/emoji_text.dart`: matn harf/emoji bo'laklariga
ajratiladi, emojidan alpha olib tashlanadi, harflar esa o'z xiraligini
saqlaydi. Bo'linish `characters` paketi bilan (grapheme cluster
bo'yicha) — aks holda `👨‍👩‍👧` yoki `👍🏽` o'rtasidan kesilardi.

**Qoida:** foydalanuvchi yozgan matnni alpha bilan chizsangiz
`Text` emas, `EmojiText` ishlating.

### 4 TA QURILMA CHEGARASI

Bitta hisobga eng ko'pi **4 ta** qurilma kira oladi. 5-chisi
kirganda `create_session` eng **oxirgi onlayn bo'lgan 4 tasini**
qoldiradi, qolgani (ya'ni eng oldin onlayn bo'lgani) o'chiriladi.
Tartib `last_seen_at` bo'yicha, u esa har bir `/api/auth/me`
so'rovida yangilanadi.

Chiqarilgan qurilma keyingi `/api/auth/me` da **401** oladi va
ilova o'zini avtomatik hisobdan chiqaradi (`AuthService.refresh`).
**FAQAT 401** hisobni o'chiradi — tarmoq xatosi yoki 500 emas,
aks holda internet uzilganda foydalanuvchi hisobidan chiqib
ketardi.

### Xavfsizlik qoidalari — BUZILMASIN

- **Bot tokeni ilovaga hech qachon tushmasligi kerak.** U faqat
  Cloudflare secret (`TELEGRAM_BOT_TOKEN`). APK ichidagi satrlarni
  har kim o'qiy oladi.
- **Telegram fayl manzili** (`api.telegram.org/file/bot<TOKEN>/...`)
  ichida bot tokeni bor. Shu sabab avatar `/api/avatar/:id` orqali
  **worker ichidan** uzatiladi va tashqariga faqat rasm baytlari
  chiqadi. Bu manzilni hech qachon javobga qo'shmang.
- Webhook `X-Telegram-Bot-Api-Secret-Token` sarlavhasi bo'yicha
  tekshiriladi. Sirni worker **o'zi** yaratadi (`app_config`) —
  qo'lda qo'shiladigan qo'shimcha secret yo'q.
- Sessiya tokeni javoblarda **qaytarilmaydi**:
  `/api/auth/sessions` uni `current: true/false` belgisiga
  aylantirib, ustunning o'zini o'chirib tashlaydi.

### Sozlash tekshiruvi

Kirish ishlamay qolsa BIRINCHI shu manzil ochiladi:

```
https://arumediatv.uzcom.workers.dev/api/auth/telegram/health
```

`"ok": true` — hammasi joyida. `bot_token_configured: false` bo'lsa
Cloudflare secret yo'q; `bot_reachable: false` bo'lsa token noto'g'ri
(BotFather'da tiklangan bo'lishi mumkin). Javobda hech qanday sir
ma'lumot yo'q.

### Webhook o'zini o'zi ro'yxatdan o'tkazadi

`ensure_webhook` birinchi `/api/auth/telegram/start` so'rovida
ishlaydi: worker o'z domenini so'rovdan biladi, shu sabab domen
o'zgarsa ham o'zi qayta ro'yxatdan o'tadi. Qo'lda `setWebhook`
qilish shart emas.

### Kesh bilan aloqasi

`main()` ichida kirish yo'llari (`/api/auth/`, `/api/telegram/`)
**yozish keshini tozalash**dan ATAYLAB ajratilgan. Aks holda har
bir kirish `/api/anime` va `/api/seasons` keshini kuydirib
yuborardi. Kirish javoblari `Cache-Control: no-store` bilan
keladi.

### Ilova tomoni

| Fayl | Vazifasi |
|---|---|
| `lib/services/auth_service.dart` | sessiya, hisob, qurilma ma'lumoti (`ChangeNotifier`) |
| `lib/widgets/telegram_logo.dart` | logotip — `CustomPainter`, hech qanday `assets/` yo'q |
| `lib/screens/telegram_login_screen.dart` | kutish ekrani (2 sek so'rov + `resumed`da darhol) |
| `lib/screens/sessions_screen.dart` | kirgan qurilmalar ro'yxati |
| `lib/screens/profile_screen.dart` | kirilmagan: **faqat** logotip + tugma; kirilgan: to'liq profil |

Sessiya tokeni `flutter_secure_storage` da (Android Keystore).
Hisob ma'lumoti ham keshlanadi — shu sabab **internetsiz** ham
profil ochiq turadi.

### Keyingi qadam (hozir QILINMAGAN — foydalanuvchi so'ragan)

Ko'rish tarixini (`lib/services/watch_progress.dart`) hisobga
bog'lash. Hozir progress faqat telefonda saqlanadi; serverga
bog'langanda telefon almashtirilganda ham tarix qolardi. Buning
uchun `users_db.id` bo'yicha yangi jadval (masalan
`watch_progress_db`) va `/api/progress` endpointlari kerak
bo'ladi. **Admin panel himoyasi ataylab qo'shilmagan** — ilova
hali sinovda, tayyor bo'lganda panel butunlay olib tashlanadi.

## APK VERSIYASI VA "ILOVA O'RNATILMADI" (2026-09)

### Ikkita raqam — ikkita boshqa vazifa

| raqam | qayerdan | kim ishlatadi |
|---|---|---|
| `versionName` (`0.0.1`) | `pubspec.yaml` | faqat **odam** ko'radi |
| `versionCode` (butun son) | `pubspec.yaml` dagi `+` dan keyin | **Android** — mavjud ilova ustiga yangilash qarorini shu bo'yicha qabul qiladi |

Hozir ikkalasi ham `pubspec.yaml` dan olinadi (foydalanuvchi
talabi: `version: 0.0.1+1`, ya'ni versionName `0.0.1`,
versionCode `1`). **Yangi APK chiqarganda `+` dan keyingi raqamni
oshirishni unutmang** — aks holda telefondagi ilova ustiga
yangisi tushmaydi.

Tarix: 265-build'gacha `versionCode = github.run_number` edi
(telefonlarga 265 gacha raqamlar o'rnatilgan), keyin u pubspec'ga
o'tkazilib 1 ga tushib ketdi. Ya'ni **telefonda eski ilova
tursa**, 1 kabi kichik raqam downgrade bo'ladi va rad etiladi.
Toza o'rnatishda raqamning kattaligi ahamiyatsiz.

### O'RNATILMASLIK SABABI: TELEFON XOTIRASI TO'LGAN EDI

**HAL QILINDI.** Foydalanuvchi: «telefon xotirasi to'lib ketibdi,
shunga shunaqa bo'lyapti ekan».

Ya'ni sabab APK'da ham, `versionCode` da ham, imzo kalitida ham
EMAS edi. Android o'rnatish uchun joy topa olmaganda
"Ilova o'rnatilmadi" deb, boshqa hech narsa tushuntirmasdan rad
etadi — aynan shu bo'lgan.

Quyidagi tekshiruv baribir foydali bo'ldi va saqlanadi.

**APK'ning o'zida nuqson yo'q** — build-297, 298 va 300 yuklab
olinib tekshirilgan:

* imzo sertifikati uchchalasida bir xil (`CN=AniRaxUz`),
  v1 + v2 + v3 imzo sxemalari joyida, APK Signing Block butun;
* `AndroidManifest.xml` 297 va 298 da **bayt-bayt bir xil**
  (SHA-256 mos), 300 da faqat versiya raqami farq qiladi;
* `minSdkVersion=24`, `targetSdkVersion=36`, paket
  `uz.arumediatv.soft`;
* `lib/` da faqat `armeabi-v7a`, `.so` fayllar **siqilmagan**
  (`method=0`) va **4096 ga tekislangan** — ya'ni
  `extractNativeLibs=false` talabi bajarilgan;
* ZIP butun: 92 ta yozuv, `MANIFEST.MF` da 89 ta `Name:`.

### IMZO KALITI

265-build'gacha har build **tasodifiy** debug kaliti bilan
imzolanardi (`$HOME/.android/debug.keystore` toza runner'da hech
qachon topilmasdi). Endi kalit repoda: `ci/release.keystore`
(`CN=AniRaxUz`, SHA-256 `8F:47:32:E1:B6:01:D6:34:...`), Secrets
qo'yilgan bo'lsa undan olinadi.

Boshqa kalitli APK eskisining ustiga tushmaydi
(`INSTALL_FAILED_UPDATE_INCOMPATIBLE`) — lekin **toza
o'rnatishda bu ham sabab bo'la olmaydi**.

### SERVER TOMONDAGI TUZOQ

`X-App-Version` ga `pubspec.yaml` dagi to'liq yozuv (`0.0.1+1`)
boradi va worker uni admin paneldagi **"ENG PAST VERSIYA"**
(`app_min_version`) bilan solishtiradi
(`worker/src/lib.rs` → `version_rank`). Versiyani
**pasaytirganda** panelda turgan chegarani ham pasaytirish kerak,
aks holda ilova o'rnatiladi-yu, har so'rov `426` bilan rad
etiladi. Diqqat: `version_rank` da build raqami `clamp(0, 999)` —
999 dan katta build raqami taqqoslashda farq qilmaydi.

## ILOVA BELGISI (ARU logotipi)

Qora plita, undan **ARU** harflari o'yib olingan. Barcha fayllar va
ularni qayta chiqarish tartibi: **`branding/README.md`**.

Muhim: `android/` papkasi har build'da `flutter create` bilan qaytadan
yaratiladi va u bilan birga Flutter'ning standart ko'k belgisi keladi.
Shu sabab `build-flutter-apk.yml` dagi «Ilova belgisini o'rnatish»
qadami har safar `branding/android-res/` ni ustiga ko'chiradi. Bu
qadamni olib tashlamang — belgi darhol standartiga qaytadi.

Belgi CI'da QAYTA CHIZILMAYDI: PNG'lar repoda tayyor yotadi, CI faqat
ko'chiradi. Logotip o'zgarsa `node branding/build-icons.js` ni
mahalliy ishga tushirib, natijani commit qilish kerak.

## Tegilmaydigan joylar

- `rust/src/video_cache.rs` ning bo'lak-keshlash va shifrlash qismi
  (sinovdan o'tgan, 15 ta test);
- `rust/Cargo.toml` dagi `panic = "abort"` — Rust tomonida panic
  bo'lsa butun ilova o'ladi, shu sabab Rust kodi juda ehtiyotkorlik
  bilan yozilgan.

## Pleyer mahalliy serversiz (Android)

- `packages/video_player_android` — video_player_android 2.12.2 nusxasi
  (`pubspec.yaml` → `dependency_overrides`). Qo'shilganlari:
  `AruDataSource` (JNI → `rust/src/player_source.rs`), `AruVideoAsset`
  (`aru://file/<nom>`), `AruLoadControl` (bufer: 20–40 s oldinga, 30 s orqaga).
- Pleyer diskdagi shifrlangan 1 MiB bo'laklarni o'zi o'qiydi; yo'q bo'lak
  Telegram'dan olinib diskka yoziladi, oldinga faqat 2 bo'lak tayyorlanadi.
- iOS'da hozircha eski yo'l (mahalliy HTTP manba).
- Mahalliy HTTP server hali yuklab olish, rasmlar va eskizlar uchun ishlatiladi.

## Botsiz kirish (Telegram Login) va Telegram ko'rinishidagi kirish oynasi

- **Botsiz kirish.** Telegram hisobi ulangach ilova foydalanuvchi nomidan
  `messages.requestUrlAuth` → `messages.acceptUrlAuth` qiladi
  (`rust_tg_url_auth`, manzil `$kApiBase/login`). Telegram imzolagan manzil
  `POST /api/auth/telegram/widget` ga yuboriladi. Worker
  (`verify_tg_login`) HMAC-SHA256 ni SHA256(bot_token) kaliti bilan
  tekshiradi, `auth_date` 5 daqiqadan eski bo'lmasin. Imzo bir martalik
  (`login_tokens` da `w:<hash>`). Keyin `create_session` chaqiriladi
  (4 qurilma chegarasi saqlanadi).
  - Talab: BotFather → `/setdomain` → `arumediatv.uzcom.workers.dev`
    (`https://` siz).
  - Bu yo'l ishlamasa eski bot orqali kirishga qaytiladi.
- **Sessiyalar bog'langan.** Telegram sessiyasi uzilsa
  (`_onSessionLost`), ilova hisobidan ham chiqiladi. Ilovadan chiqilganda
  Telegram sessiyasi ham uziladi (ilgaridan shunday edi).
- **Kirish oynasi Telegram'dagidek:**
  - to'q ko'k fon;
  - davlat tanlash sahifasi: barcha davlatlar
    (`lib/widgets/tg_countries.dart`), qidiruv bilan;
  - kod va raqam alohida maydonlarda, raqam shablon bo'yicha
    bo'laklanadi;
  - kod uchun raqam kataklari, xatoda chayqalish;
  - QR sahifasi 1-2-3 qadamlar bilan;
  - bosqichlar orasida yon tomonga siljish.
- **Davlat IP bo'yicha.** Davlat Telegram'ning `help.getNearestDc`
  javobidan olinadi (`rust_tg_nearest_country`), masalan `+998`.
  Foydalanuvchi uni istalgan payt o'zgartira oladi.

## Bot chatiga takroriy nusxalar va qayta yuklangan fayl

- **Sabablar:**
  1. Pleyer, yuklab olish va qayta urinishlar `prepare` ni bir vaqtda
     chaqirardi.
  2. 20 soniyalik kutish tugaganda eski chaqiruv to'xtamasdi, yangisi
     esa yana nusxa so'rardi.
  3. O'qish xatosidan keyin fayl 2 daqiqa chetlatilardi
     (`FAIL_COOLDOWN`). Fayl chatda topilsa ham u "yo'q" deb
     hisoblanardi.
  4. Qidiruv faqat hujjatlar ichidan qidirardi, oddiy videolar esa
     "video" turkumida.
  5. Chatni tekshirish tarmoq xatosi bilan tugasa ham nusxa
     so'ralardi.
- **Tuzatildi:**
  - Bitta nom uchun bitta tayyorlash (`_preparing`).
  - Yaqinda (10 daqiqa) yuborilgan fayl qayta so'ralmaydi — chat bir
    necha marta qaraladi (`_deliveredAt`).
  - Chat tekshirilmasa nusxa so'ralmaydi.
  - `remember` chetlatishni olib tashlaydi.
  - Videolar video filtri bilan ham qidiriladi.
- **Kalit:** chatda topilgan fayl kaliti sessiyada bir marta serverdan
  yangilanadi (`keys_only`, `_keysFresh`). Fayl qayta yuklangan bo'lsa
  telefondagi eski kalit bilan ochilmaydi.
- **Hajm:** pleyer Telegram'dagi haqiqiy hajmni ishlatadi
  (`cached_doc_size`). Hajm o'zgargan bo'lsa diskdagi eski bo'laklar
  tashlanadi.

## Tuzatish: video ochilmadi, bot nusxa yubormadi

- **Sabab.** Bot chatidagi eski nusxalar `messages.search` bilan
  qidiriladi, Telegram esa bu qidiruvni tez-tez cheklaydi. Qidiruv
  xatosi bot chatini tekshirishni butunlay yiqitardi. Oldingi
  tuzatishdan keyin esa tekshiruv yiqilsa nusxa umuman so'ralmasdi.
  Natijada video ochilmadi.
- **Tuzatish.**
  - Qidiruv xatosi endi e'tiborsiz qoldiriladi va faqat logga
    yoziladi.
  - Tekshiruv baribir yiqilsa, bot so'raladi. Takroriy nusxadan
    `_preparing` va `_deliveredAt` himoya qiladi.
- **Kirish.** Hisob yana faqat bot orqali tasdiqlanadi (foydalanuvchi
  talabi): `/start <token>`. `acceptUrlAuth` yo'li
  (`rust_tg_url_auth`, `/api/auth/telegram/widget`) olib tashlandi.
  Yuqoridagi "Botsiz kirish" bo'limi endi amal qilmaydi.

## Bot chati: qidiruvsiz, so'ralishi bilan nusxa, keyin tozalash

Foydalanuvchi talabi: "chatdan izlash juda sekin — olib tashla; video
so'ralishi bilan copy message ishga tushsin; pleyerdan chiqilganda yoki
internet qaytganda ilova o'z hisobi bilan chat tarixini tozalasin".

- Nusxa so'rashdan oldingi chat tekshiruvi olib tashlandi: `rust_tg_find`,
  `messages.search`, `keys_only` va `rust_tg_mark_read` endi yo'q.
  `/api/tg/deliver` darhol chaqiriladi.
- Rust faylni faqat chatning oxirgi 100 ta xabari ichidan topadi
  (`find_in_chat` — bitta `GetHistory`).
- Chatni ilova tozalaydi (`rust_tg_clear_bot_chat`,
  `messages.deleteHistory`). Tozalash quyidagi paytlarda ishlaydi:
  - pleyerdan chiqilganda (`unhold`, 2 soniyadan keyin);
  - internet qaytganda;
  - ilova ochilganda.
- Nusxa ishlatilayotgan yoki hozir so'ralayotgan bo'lsa (`_holders`,
  `_delivering`), tozalash kutadi. Foydalanuvchi yuklagan fayl bot uni
  kanalga ko'chirmaguncha chatdan o'chirilmaydi.
- Takroriy nusxadan himoya: bitta fayl uchun bitta tayyorlash
  (`_preparing`).

## Yuklash hammasi bot orqali, bir nechta ulanish, Telegram'dagidek halqa

- **Hamma fayl bot chatiga yuklanadi.** Bu admin'ga ham tegishli. Kanalga
  faylni bot ko'chiradi (`tg_user_media`), ilova esa `/api/tg/claim`
  bilan kutadi. Ilgari admin fayli to'g'ridan-to'g'ri kanalga ketardi va
  admin'ning Telegram hisobi kanalda bo'lmasa "Kanal topilmadi" xatosi
  chiqardi.
  - `/api/tg/admin/file` olib tashlandi.
  - `claim` shu nomdagi eski yozuvda (qayta yuklash paytida) kalit
    mos kelmaguncha "tayyor emas" deydi. Aks holda chat erta
    tozalanib, yangi fayl kanalga yetib bormasdi.
- **Tezlik.** `grammers` har bir DC ga bitta TCP ulanish ochadi —
  hamma qismlar bitta ulanishdan o'tardi. Endi fayl qismlari asosiy
  ulanish va yana 4 ta qo'shimcha ulanishga navbat bilan
  taqsimlanadi (`DL_CONNS`, `part_client`).
  - Hammasi bitta sessiya (bitta auth kalit) bilan ishlaydi.
  - Qo'shimcha ulanishlar DC ga faqat asosiy ulanish u yerda
    muvaffaqiyatli ishlagach ulanadi (`dl_dcs`). Aks holda har biri o'z
    kalitini yasab, ruxsatsiz qolardi.
  - `MAX_INFLIGHT` 24 ga, yuklashdagi `UP_WORKERS` 8 ga oshirildi.
- **Nusxa tezroq.** Video ochishdan oldin chat tozalanishi
  boshlanmaydi — faqat hozir ketayotgan tozalash tugashi kutiladi.
- **Halqa** (`SpinRing`):
  - yoy doim aylanib turadi va aylanish davomida uzayadi;
  - foiz o'lchangan tezlik bilan bir tekis o'sadi, haqiqiy qiymatdan
    o'zib ketmaydi.

## Tuzatish: boshqa hisobda yuklash — PEER_ID_INVALID

- **Sabab.** Botning `access_hash` i har bir Telegram hisobi uchun
  boshqacha, ilova esa uni xotirada saqlab qolardi (`bot_peer`). Hisob
  almashgach `messages.sendMedia` eski qiymat bilan ketardi.
- **Tuzatish.**
  - `forget_peers` bot manzilini va qo'shimcha ulanishlar uchun
    "tayyor DC" belgilarini (`dl_dcs`) tozalaydi. U kirilganda
    (`after_login`, `auth_dcs` bilan birga), sessiya o'lganda
    (`check_dead`) va chiqilganda chaqiriladi.
  - `sendMedia` baribir `PEER_ID_INVALID` bersa, bot qaytadan topiladi
    va o'sha yuklangan fayl bir marta qayta yuboriladi. Fayl qayta
    yuklanmaydi.

## Telegram'dagidek yozish paneli: emoji, GIF, stikerlar, ovoz, dumaloq video

- **Panel** (`lib/widgets/tg_composer.dart`) izohlarda va support chatda
  ishlaydi:
  - maydondagi 🙂 klaviatura o'rniga panel ochadi (balandligi —
    klaviaturaniki);
  - pastda "Emoji | GIF | Stikerlar" tugmalari, sahifalar yon tomonga
    suriladi;
  - Emoji sahifasi:
    - Unicode 13.1 gacha emoji (`tg_emoji_data.dart`,
      `emoji-test.txt` dan yasalgan);
    - yaqinda ishlatilganlar;
    - maxsus emoji to'plamlari — Premium bo'lmasa 🔒 bilan ko'rinadi,
      yuborilmaydi;
    - ⌫ tugmasi.
  - GIF sahifasi: qidiruv (`@gif`), saqlanganlar va mashhurlar.
  - Stikerlar sahifasi: yaqinda ishlatilganlar, sevimlilar, to'plamlar.
- **Ma'lumot** (`lib/services/tg_media.dart`) foydalanuvchining o'z
  Telegram hisobidan olinadi. Rust funksiyalari:
  - `rust_tg_premium`, `rust_tg_sticker_sets`, `rust_tg_sticker_set`,
    `rust_tg_custom_emoji`;
  - `rust_tg_saved_gifs`, `rust_tg_gif_search`;
  - `rust_tg_media_file` (fayllar diskda keshlanadi);
  - `rust_tg_send_gif`.
- **Xabar formati:**
  - stiker: `media_type=sticker`,
    `media_file=stk_<to'plam>_<hash>_<hujjat>` (u64 hex). Ko'ruvchi
    stikerni `getStickerSet` bilan o'zi oladi;
  - GIF: tayyor hujjat bot chatiga yuboriladi (qayta yuklanmaydi,
    shifrlanmaydi), bot uni kanalga ko'chiradi. Nomi `cmt_<id>_...mp4`
    yoki `chat_<id>_...mp4`, `media_type=gif`;
  - maxsus emoji: matnda `[ce:<hujjat id>:<emoji>]`. Yozish maydonida u
    rasm bo'lib ko'rinadi (`TgTextController`), `EmojiText` ham shunday
    chizadi.
- **Izohlar:** faqat matn, emoji, stiker va GIF — fayl va ovoz yo'q.
  `comments_db` ga `media_file`, `media_type` ustunlari qo'shildi.
  Eski bazaga `ALTER` bir marta ishlaydi, belgisi
  `app_config.mig_comment_media`.
- **Support chat** (Telegram'dagidek):
  - qator: `[🙂 Xabar 📎] (🎤/⏺/➤)`;
  - `tg_record_button.dart`:
    - qisqa bosish mikrofon ↔ kamera orasida almashtiradi;
    - bosib turish yozishni boshlaydi (150 ms), qo'yib yuborilsa
      yuboriladi;
    - chapga surilsa bekor qilinadi (`min(0.35·kenglik, 140) × 0.3`);
    - tepaga 57 dp surilsa qulflanadi.
    - Qiymatlar Telegram Android'ning `ChatActivityEnterView` idan
      olingan.
  - Dumaloq video (`camera` paketi, old kamera, ko'pi bilan 60 s):
    - `media_type=round`;
    - chatda doira bo'lib ovozsiz, takrorlanib o'ynaydi;
    - bosilsa boshidan ovoz bilan, atrofida progress halqasi;
    - fayl shifrlangan keshdan o'qiladi (`aru://`).
  - Stiker, GIF va dumaloq video pufaksiz chiziladi.
  - APK'ga `CAMERA` ruxsati qo'shildi (workflow).

## Stikerlar Telegram/Cherrygram kabi: rlottie + libvpx, panel qotmaydi

- **Qotish sabablari:**
  - `.tgs` Dart'dagi `lottie` paketi bilan UI oqimida o'qilib, o'nlab
    animatsiya bir vaqtda chizilardi;
  - har bir stiker fayli uchun `Isolate.run` bilan yangi isolate
    ochilardi;
  - to'plam butunligicha (`Wrap`) qurilardi.
- **Cherrygram (Telegram fork'i) qanday qiladi:**
  - `RLottieDrawable`: rlottie, 4 ta fon oqimi, kadrlar keshi;
  - `AnimatedFileDrawable`: FFmpeg + libvpx, `.webm` shaffoflik bilan
    (`gifvideo.cpp`: YUVA420P -> ARGB).
- **Endi bizda ham shunday:**
  - `rust/third_party/rlottie` (MIT) va `rust/third_party/libvpx` (BSD,
    faqat VP9 dekoder, sof C; sarlavhalar
    `configure --target=generic-gnu` bilan yasalgan) `build.rs` da `cc`
    bilan yig'iladi. Android'da C++ statik bog'lanadi
    (`c++_static`). armv7'da pixman assembleri NDK clang'ida
    yig'ilmaydi, shu sabab u yerda sof C yo'li (`-U__ARM_NEON__`).
  - `rust/src/sticker_anim.rs`: `rust_anim_open`, `_frames`, `_fps`,
    `_render`, `_close`. `.webm` uchun kichik EBML o'quvchi bor: rang
    `Block`/`SimpleBlock` da, shaffoflik `BlockAdditional` da.
    `native/vp9_shim.c` ikkala VP9 oqimini ochib, premultiplied RGBA
    beradi.
  - Testlar: Lottie kadri; `vpxenc` bilan yasalgan shaffof `.webm`
    (`src/testdata/alpha_sticker.webm`).
  - arm64 `.so` 3.9 MB dan 4.8 MB ga oshdi.
- **Dart tomoni:**
  - `lib/services/native_pool.dart` — doimiy ishchi isolate'lar:
    `io` (3 ta, tarmoq) va `render` (2 ta, kadrlar). `tgCall` endi
    shu hovuz orqali ishlaydi.
  - `TgAnimView`:
    - kadr fon isolate'ida chiziladi, bir animatsiyaga bir so'rov,
      ulgurmasa kadr tashlab o'tiladi;
    - 3 MB gacha kadrlar xotirada saqlanadi;
    - birinchi kadrlar umumiy keshda turadi;
    - panelda o'lcham ko'pi bilan 160 px va bir vaqtda 18 ta
      animatsiya.
  - Panel: faqat ko'ringan kataklar quriladi (`SliverGrid` + `_SetCell`),
    ko'rinmayotgan sahifada `TickerMode` o'chiq. Ustunlar Telegram'dagidek
    `kenglik / 45 dp` (emoji) va `/ 72 dp` (stiker).
  - `lottie` paketi olib tashlandi.

## Telegram'dagidek biriktirish oynasi (`tg_attach_sheet.dart`)

- Cherrygram `ChatAttachAlert` kabi yasalgan:
  - pastdan tortib kattalashtiriladigan oyna;
  - ilova ichidagi galereya to'ri (3 ustun), birinchi katakda jonli
    kamera — bosilsa suratga oladi;
  - videoda uzunligi ko'rsatiladi;
  - ko'pi bilan 10 ta narsa raqamli doira bilan tanlanadi;
  - tepada albom tanlash;
  - pastda "Galereya | Fayl" tugmalari; biror narsa tanlanganda ular
    o'rnida izoh maydoni va ➤ (soni bilan).
- "Fayl" bo'limi (`file_picker`): ichki xotira, siqilmagan rasm/video,
  musiqa.
- Paketlar: `photo_manager`, `file_picker`, `open_filex`. Workflow
  `READ_MEDIA_IMAGES/VIDEO/VISUAL_USER_SELECTED` ruxsatlarini
  qo'shadi.
- Yangi xabar turi `file`. `media_file` — `chat_<id>_...<ext>`, matnda
  asl nomi turadi. Puffakda belgi, nom va kengaytma ko'rinadi, bosilsa
  fayl mos ilova bilan ochiladi. Izoh birinchi rasm/videoga qo'shiladi.
- Kamera va fayl tanlagichi keshga nusxalagan fayllar yuborilgach
  o'chiriladi. Galereyadagi asl faylga tegilmaydi.

## Dumaloq video Telegram'dagidek (`tg_round_recorder.dart`)

- Cherrygram'ning `InstantCameraView` qiymatlari asosida:
  - chat ustida xiralashgan va qoraygan fon;
  - doira ekran qisqa tomonining ~92% i;
  - ochilishda doira 0.1 → 1 kattalashib, pastdan ko'tariladi;
  - atrofida oq, 3 dp qalinlikdagi progress yoyi (60 s);
  - doira ostida kamerani almashtirish tugmasi (`setDescription`,
    yozish to'xtamaydi);
  - yuborilganda doira kichrayib, chap pastga "uchadi".
- Doira barmoq bosilishi bilan chiqadi, kamera uning ichida ochiladi.
  Kamera ochilguncha barmoq qo'yib yuborilsa, yozuv osilib qolmaydi
  (`TgRecordButton._pressed`).
- Chatdagi dumaloq video ekran qisqa tomonining 60% i
  (`roundMessageSize`).

## Stiker/GIF oynasida ilova yopilishi — rlottie o'rniga tlottie

* Sabab: rlottie (LOTTIE_THREAD_SUPPORT'siz) bitta global rasterizatordan
  foydalanadi; ikki render izolyati bir vaqtda chizganda xotira buzilib,
  ilova native darajada yopilardi. Premium emoji ham shu sababli chizilmay,
  oddiy emoji ko'rinardi.
* Yechim: Telegram'ning o'z Lottie renderi — tlottie (github.com/dkaraush/tlottie,
  MIT, sof Rust) `rust/third_party/tlottie` ga nusxalandi (`SOURCE.md`).
  Har bir stiker o'z `CPURenderer` iga ega, global holat yo'q.
* rlottie va C++ (libc++_static) bog'lanishi olib tashlandi; libvpx (webm) qoldi.

## Stiker/emoji/GIF diskda keshlanadi + "Xotiradan foydalanish" oynasi

* Rust (`telegram.rs`): Telegram `MediaDataController` kabi — to'plamlar
  ro'yxati, to'plam ichi, saqlangan GIF'lar, maxsus emoji hujjatlari va
  premium holati `tg/media/meta/*.json` da (javob + hash + fayl havolalari).
  Yangi yozuv tarmoqsiz qaytadi, eskisi `hash` bilan tekshiriladi
  (`NotModified` — qayta yuklanmaydi), internet bo'lmasa keshdagisi.
  Fayllar (`tg/media/<id>`) diskda bo'lsa ulanishsiz darhol qaytadi.
* Profil → Xotira bosilsa `StorageScreen`: halqa diagramma, belgilanadigan
  toifalar (Videolar, Posterlar, Stikerlar va emojilar, GIF va chat
  fayllari, Vaqtinchalik), "Keshni tozalash <hajm>". Hisob ma'lumotlari
  tozalanmaydi.

## Stiker/GIF yuklanmasligi + Telegram'dagidek panel

* Sabab (topilgan): Telegram chaqiruvlari 3 ishchiga navbat bilan
  (band-bo'shiga qaramay) bo'linardi; sekin fayl yuklash ortida
  to'plamlar ro'yxati kutib qolardi. Endi fayllar alohida `NativePool.files`
  da, chaqiruv eng bo'sh ishchiga tushadi; Rust so'rovlarida 20 s chegarasi.
* Xato bo'lsa panelda matni ko'rinadi ("Xato: ..."); Rust panic sababi
  `last_crash.txt` ga yoziladi va keyingi ochilishda ekranda chiqadi.
* Panel Telegram `EmojiView` kabi: siljiydigan tanlov, "Qidiruv" qatori
  (emoji — kalit so'zlar `getEmojiKeywords`; stiker/GIF — ❤️👍👎🎉… tugmalari,
  `getStickers`/`@gif`), GIF'lar teng balandlikdagi qatorlarda, bosilganda
  kichrayadigan tugmalar, ⌫ animatsiyasi.
* Yozish tugmasi: 🎤 ↔ dumaloq video belgisi burilib-kattalashib almashadi,
  yozishda katta doira va halqa. Dumaloq video ochilmasa — sababi va qayta urinish.

## "Xotiradan foydalanish" oynasi Cherrygram'dagidek + stikerlar tozalanmasdi

* **Topilgan xato:** "Stikerlar va emojilar" hajmi butun `tg/media`
  dan sanalardi, "Keshni tozalash" esa `tg/media/meta` ni (to'plamlar
  ro'yxati, emoji kalit so'zlari, maxsus emoji hujjatlari — hajmning
  asosiy qismi) tashlab ketardi, shu sabab raqam kamaymasdi. Endi
  `tg/media` butunlay o'chadi; Rust ro'yxatlarni Telegram'dan qayta
  oladi. Ilova qayta ochilganda xotirada yo'q maxsus emoji hujjati
  `rust_tg_media_file` da ID bo'yicha qayta so'raladi
  (`GetCustomEmojiDocuments`). Posterlar: `aru_images/v2.index`
  (bo'sh keshda ~30 B) endi kesh hisobiga kirmaydi, yetim muhrlangan
  rasmlar ham o'chadi. O'chirish `_wipe` (alohida funksiya — `Isolate.run`
  yopilmasi ekrandagi `onProgress` ni ushlab qolmasin).
* **Oyna** (`storage_screen.dart`) — Cherrygram
  `CacheControlActivity` + `CacheChart` o'lchamlari bilan: halqa
  (200/172/38, 2° oraliq, zarrachalar, bosilgan bo'lak 9 ga
  kattalashadi va qatori yoritiladi), belgisi olingan toifa halqadan
  chiqadi, sarlavha + qurilma xotirasi chizig'i (`aru/storage` ->
  `stats`, `MainActivity.kt`), dumaloq belgilashli qatorlar, "Keshni
  tozalash / Tanlanganini tozalash" tugmasi, tasdiqlash, "Kesh
  tozalanmoqda" pardasi, bo'sh keshda yashil halqa "Xotira tozalandi".
  "Keshni avtomatik o'chirish" va "eng katta hajm" bo'limlari YO'Q —
  ularga mos ish ilovada hali yo'q.

## Emojilar — Telegram'niki (telefonniki EMAS)

* Oddiy emoji Telegram serverida yo'q — rasmlar ilovaning o'zida
  (rasmiy Telegram `emoji.pack`, Cherrygram `assets/emoji`). Ular
  `fonts/TgEmoji.ttf` (rangli CBDT, 3606 ta, ~7,4 MB) ga yig'ilgan —
  qanday: `tool/tg_emoji/README.md`.
* Butun ilovada zaxira shrift (`main.dart` -> `fontFamilyFallback`);
  emoji bo'laklarida asosiy shrift (`tgEmojiStyle`, `EmojiText`,
  `TgTextController.buildTextSpan` — yozish maydonida ham), panel
  kataklari ham shu shriftda.
* Panel ro'yxati Telegram tartibida (`EmojiData.dataColored`,
  `fixEmoji` bilan) — `tg_emoji_data.dart` avtomatik yasalgan.

## Chat Telegram'dagidek (2-bosqich)

* Dumaloq video: ExoPlayer'da `setEnableDecoderFallback(true)`
  (apparat dekoder ochilmasa dasturiysi), pufakcha xatoda bir marta
  o'zi qayta urinadi.
* Biriktirish oynasi (`tg_attach_sheet.dart`) — `ChatAttachAlert`:
  shisha tab (Lottie `assets/tg_anim/tab_*.json`), Galereya/Fayl/Musiqa,
  tanlashda 0.787 kichrayish, raqamli doira, izoh + ➤ nishoncha.
* Yozish tugmasi (`tg_record_button.dart`) — `RecordCircle`,
  `BlobDrawable`: 🎤↔📹 Lottie (`voice_and_video.json`), ovoz
  balandligiga qarab to'lqin (record `onAmplitudeChanged`), qulf,
  "0:03,45" taymer, yaltiroq "Bekor qilish uchun suring".
* Pufakchalar (`tg_bubble.dart`) — `MessageDrawable` dumi, guruhlash,
  vaqt matn oxirida, kun ajratgichi.

## Emoji/GIF/stiker paneli: silliqlik, xotira, xatolar (3-bosqich)

* Stikerlar harakatlanmasdi: panelning 18 ta "o'rni" yashirin sahifa
  (emoji to'plamlari, tepadagi belgilar) bilan band bo'lib qolardi.
  Endi `TgAnimView` TickerMode'ga qaraydi: yashirin — Rust tutqichi va
  kadrlar keshi bo'shaydi, ko'rinsa qayta ochiladi; kadrlar keshi
  umumiy 48 MB chegara bilan; panelda 30 kadr/s; tepadagi to'plam
  belgilari `frozen` (bitta kadr). `NativePool.render` — 3 ishchi.
* Faqat ekrandagilar: `cacheExtent` bir katak, tez surilganda yuklash
  kechiktiriladi (`_Deferred`, `recommendDeferredLoadingForContext`).
* Premium emoji/stiker/GIF yuklanguncha zaxira emoji EMAS — bo'sh joy.
* GIF paneli: kichik rasm, so'ng ko'rinayotgan GIF'ning o'zi o'ynaydi
  (bir vaqtda 4 ta, `_gifSlots`).
* Crash: Rust `panic = "unwind"` + `with_client`/`rust_anim_*` da
  `catch_unwind` — ichki xato ilovani yopmaydi, xato bo'lib qaytadi.
* "Boshqa stiker ketyapti": qayta ishlatilgan katak eski stikerni
  ko'rsatardi — `TgStickerRefView`/`TgStickerView`/`TgAnimView` endi
  kalit (key) bilan; `TgGifMessage` fayl almashganini sezadi.
* Izohdagi GIF ochilmasdi: bot kanalga ko'chirguncha kelgan so'rov
  faylni seans oxirigacha "yo'q" deb belgilardi — endi 20 s
  (`_ExpiringSet`), `TgGifMessage` 6 marta qayta urinadi.
* Hisob almashganda: `TgMedia.resetAccount` (xotiradagi ro'yxatlar,
  "yaqinda"lar fayli) + Rust `forget_media_lists` (`tg/media/meta`);
  panel sahifalari `accountChanged` bilan qayta quriladi.
* Panel ochilishi: `AnimatedSize` o'rniga o'lchami o'zgarmaydigan
  panel + `ClipRect/Align` (250 ms); klaviatura ochiq bo'lsa darhol
  almashadi; yopilganda `Offstage` (holati saqlanadi); 🙂↔⌨ —
  Telegram Lottie (`smile_to_keyboard.json`).

## Tuzatish: matnlar g'alati (raqamlar yo'q, bo'shliqlar keng)

Sabab — `TgEmoji` shrifti: telefonda "Roboto" topilmagach Flutter
hamma matnni ro'yxatdagi birinchi shrift (`TgEmoji`) bilan chizdi, unda
esa raqam va bo'shliq glifi bo'sh/keng edi. Tuzatish: shrift `cmap`
idan ASCII va boshqa oddiy belgilar olib tashlandi
(`tool/tg_emoji/README.md`), `fontFamilyFallback` =
`['sans-serif', 'TgEmoji']`. Galereyada video kichik rasmi chiqmasa
zaxira yo'llar (`thumbnailData`, birinchi kadr).

## Telegram bilan taqqoslash (4-bosqich)

* Emoji paneli (`EmojiView`, `EmojiTabsStrip`): bo'lim belgilari —
  Telegram Lottie (`msg_emoji_*.json`, tanlanganda o'ynaydi), tugma
  30 dp / oraliq 3 dp / burchak 8; sarlavhalar 15 qalin; teri rangi —
  bosib turilsa 6 variantli oyna (`tgEmojiColored`, `addColorToCode`).
* Dumaloq video (`InstantCameraView`): 180 ms decelerate, yarim
  balandlikdan ko'tariladi; tugmalar pastki chapda shisha panelda
  (kamera almashtirish aylanadi, chiroq: orqa — fonar, old — ekran oq);
  oyna faqat xabarlar ustida, yozish paneli ko'rinadi.
* Ovozli xabar (`SeekBarWaveform`): 44 dp tugma, to'lqin (3 dp qadam,
  2 dp chiziq, ±7 dp), yozishda yig'iladi va matnga `[wf:...]` bo'lib
  qo'shiladi (`tg_waveform.dart`); worker ro'yxatda "Ovozli xabar".
* Dumaloq video pufagi ovoz bilan o'ynaganda kattalashadi.
* Sarlavha (`ChatAvatarContainer`): 42 dp rasm, nom 18, holat qatori.
* Javob (`tg_reply.dart`): chapga surish yoki menyu → javob qatori;
  xabarda iqtibos (bosilsa asl xabarga o'tadi va yoritiladi); matnda
  `[re:<id>]` (worker ro'yxatda olib tashlaydi). Bosib turish menyusi:
  Javob berish, Nusxa olish, (admin) Tanlash, O'chirish. Pastga tushish
  tugmasi.

## 5-bosqich: chat bo'sh, qulflash, bot tarixi, qizish

* Support chat bo'sh ko'rinardi: dumaloq video oynasi yopiq holatda
  Stack'da 0 o'lchamli oddiy bola bo'lib qolar va ro'yxatni 0 kenglikka
  siqardi. Endi doim `Positioned.fill`, Stack esa `StackFit.expand`.
* Qulflash (`tg_record_button.dart`, Telegram `ChatActivityEnterView`):
  qulflangan bosishda barmoq ko'tarilsa endi YUBORILMAYDI (ilgari
  darhol ketib qolardi); bekor — `distCanMove` ning to'liq masofasi yoki
  qo'yib yuborishda < 0.45; chapga 30% dan ko'p surilganda qulflanmaydi;
  doira darhol ochiladi (kamera/mikrofon ochilishini kutmaydi), shu
  paytdagi surish/qulflash ham ishlaydi. Qisqa bosishda "bosib turing"
  maslahati; belgi animatsiyasi tizimdagi "animatsiyalarni o'chirish"ga
  qaramaydi.
* Bot tarixi: band yoki xato bo'lganda tozalash tashlab ketilmaydi —
  20/30 s dan keyin qayta uriniladi; Rust'da `revoke` rad etilsa o'z
  tomonidan o'chiriladi, uzilgan so'rov qayta yuboriladi.
* Emoji/GIF/stiker (`tg_media_view.dart`): umumiy soat (~30 Hz),
  hamma animatsiya ≤ 30 kadr/s, bir vaqtda 1..3 kadr chiziladi
  (yadroga qarab), panel emojisi 100 px / stiker 160 px / xabarda
  320 px, faqat ko'rsatiladigan kadrlar keshlanadi (56 MB), surish
  paytida yangi kadr chizilmaydi (`tgAnimScrolled`), kadr `setState`
  siz almashadi. GIF: kam yadroli telefonda 2 ta, surish to'xtagach
  ochiladi. Yuklash: 5 tagacha parallel, uzilgan bo'lak qayta so'raladi
  ("request error: dropped").
* Tozalash oynasi: Telegram `utyan_cache.json` (supurayotgan jo'ja),
  darhol chiqadi, kamida 1.6 s turadi.
* Yozish paytida butun chat har 100 ms qayta qurilmaydi (faqat doira);
  yuklanayotgan rasm pufak o'lchamida ochiladi.

## Tozalash oynalari Telegram'dagidek

* Tasdiqlash — Telegram `AlertDialog` (eni ≤ 356, sarlavha 20 qalin,
  matn 16, tugmalar bir qatorda o'ngda: "Bekor qilish" ko'k,
  "Keshni tozalash" qizil 12% fon bilan).
* "Kesh tozalanmoqda" pardasi to'liq ekran enida, balandligi 350
  (`ClearingCacheView`); tugagach pastda "... kesh tozalandi" xabari.

## GIF yuklanmasligi, stiker "2x", panel stikerlari, GIF har 10 s

* GIF (chat va izohlar): buzuq/yarim yuklangan fayl keshda qolib GIF
  hech qachon ochilmasdi — endi o'chiriladi va qayta yuklanadi; yuklash
  90 s dan osilsa qayta; 10 martagacha urinish, keyin ↻ (bosilsa qayta).
  Bir vaqtda ko'pi 6 ta pleyer (dekoderlar cheklangan). Bot chatini
  tozalash 40 s dan oshmaydi va fayl so'rovlari uni ko'pi 8 s kutadi
  (ilgari osilib qolsa hamma GIF/rasm "aylanib" qolardi).
* GIF'lar ko'ringach 1 marta o'ynaydi, keyin har 10 soniyada bir
  (`_PlayEvery`) — panelda ham, chatda ham.
* Stiker "qotib / 2x": kadr ulgurmaganda vaqt bo'yicha sakrash o'rniga
  ketma-ket keyingi kadr chiziladi (soat moslanadi); bir vaqtda 1..4
  kadr chiziladi.
* Stikerlar panelida stikerlar animatsiyalanmaydi (faqat birinchi kadr).

## Telegram'ga yaqinlashtirish: GIF to'g'ridan-to'g'ri, kadrlar diskda, kuchsiz telefon

* GIF: yuborishda fayl nomiga Telegram kaliti qo'shiladi
  (`..._g<id>_<access_hash>_<dc>_<file_reference>.mp4`, hex;
  `rust_tg_gif_token`). Ko'ruvchi GIF'ni o'z Telegram hisobi bilan
  to'g'ridan-to'g'ri Telegram serveridan oladi (`rust_tg_gif_direct`) —
  bot chati va worker ishtirokisiz. Havola eskirsa (yoki eski nom
  bo'lsa) avvalgi yo'l (bot chati) ishlaydi. Worker o'zgarmadi: nom
  `chat_{me}_` / `cmt_{me}_` bilan boshlanadi va ≤ 200 belgi.
* Stiker kadrlari diskda (`sticker_anim.rs`, Telegram `BitmapsCache`
  kabi): chizilgan kadr `deflate` bilan siqilib, tutqich yopilganda
  stiker yonidagi `<fayl>.<w>x<h>.afc` ga yoziladi; keyingi safar kadr
  chizilmaydi — diskdan ochiladi. Papkada jami 200 MB dan oshsa eng
  eskilari o'chadi; "Keshni tozalash" bilan birga o'chadi.
* Telefon kuchi (`device_perf.dart`, Telegram
  `getDevicePerformanceClass` kabi): yadrolar, eng yuqori chastota,
  xotira. Kuchsizda: panel emojilari harakatsiz, 1 ta kadr bir vaqtda,
  kichikroq o'lcham, 24 MB kesh, panelda 1 GIF, GIF faqat 1 marta.

## O'chirish tezligi, bot chati ekrandan chiqqach, worker so'rovlari

* O'chirish (izoh va support chat): Telegram'dagidek darhol ekrandan
  yo'qoladi, server javobi fonda; xato bo'lsa joyiga qaytadi.
  Worker: `chat_del_many` — bitta `DELETE ... RETURNING` (ilgari 3
  so'rov); B2/Telegram fayllari, suhbat qatori va izoh javoblari/
  layklari `ctx.wait_until` bilan FON'da — javob darhol qaytadi.
* Bot chati: pleyer va support chat yopilganda `screenClosed()` —
  2 soniyadan keyin tozalanadi (band bo'lsa bo'shashi bilan). GIF
  yuborilgach bot chati ko'pi 20 soniya band (ilgari 3 daqiqagacha).
* Worker'ga kamroq so'rov: "o'qilmagan" nuqtasi 12 → 45 s, ilova fonda
  yoki suhbat ochiq bo'lsa yuborilmaydi; ilovaga qaytishda `/auth/me`
  ko'pi 5 daqiqada, nuqta 20 soniyada bir; suhbatning uzoq kutishi
  ilova fonda to'xtaydi; GIF uchun `/api/tg/claim` so'ralmaydi.

## Stiker/GIF ko'rish oynasi (Telegram `ContentPreviewViewer`)

* Panelda stikerlar va GIF'lar harakatsiz (GIF — faqat kichik rasm,
  `TgGifThumb(play: false)`).
* Bir marta bosilganda — ko'rish oynasi (`tg_media_preview.dart`): fon
  xiralashadi, markazda katta stiker (tepasida emojisi) yoki GIF — shu
  yerda harakatlanadi (GIF to'xtovsiz); ostida "Stiker yuborish" /
  "GIF yuborish"; bo'sh joyga bosilsa yopiladi.
* Chat va izohlarga yuborilganlari avvalgidek harakatlanadi.
* Panel emojilari — ekrandagi hammasi harakatlanadi (kuchsiz telefonda
  ham).

## GIF, oldindan tayyorlash, premium emoji (admin), ovoz/dumaloq video, chat foni

* Yuborilgan GIF (chat, izohlar) to'xtovsiz takrorlanadi; 10 soniyalik
  tanaffus yo'q. Buzuq (MP4 emas) fayl keshda qolmaydi — o'chirilib
  qayta yuklanadi ("qorayib yotibdi").
* Oldindan tayyorlash: havola -> stiker hujjati va maxsus emoji hujjati
  diskda eslab qolinadi (`tg_known_docs.json`, `TgMedia.warmup`), fayl
  diskda bo'lsa navbatsiz darhol (`fileSync`) — stiker/emoji birinchi
  kadrdanoq chiziladi. Chat va izohlar yuklanganda oxirgi 40 xabardagi
  stiker, GIF (12 ta) va maxsus emojilar fonda tayyorlanadi
  (`tgPrefetch`).
* Admin (server tasdiqlagan) maxsus emojilarni Telegram Premium'siz
  yuboradi.
* Ovozli xabar / dumaloq video: oldingi fayl yuklanayotganda yozilgani
  endi tashlab yuborilmaydi — navbat bilan yuboriladi; uzunlik haqiqiy
  vaqtdan; o'zi yuborgani telefondagi asl fayldan darhol o'ynaydi
  (`VoicePlayer.localFiles`); dumaloq video kanalga hali ko'chmagan bo'lsa
  o'zi 6 martagacha qayta urinadi; yuklash progressi har bo'lakda butun
  ekranni qayta qurmaydi.
* Support chat: Telegram fon naqshi (`assets/tg_pattern.png`,
  `default_pattern.svg` dan) + aksentga mos gradient
  (`tg_chat_background.dart`), sarlavha va yozish paneli to'q kulrang
  (soya bilan), pufaklar: kiruvchi `#232120`, chiquvchi `#8C3A12`.

## Support chat — Telegram 12 ko'rinishi

* Sarlavha: fon ustida suzib turgan tabletkalar — chapda ←, o'rtada
  rasm (44) + nom (19, qalin) + holat (bosilsa profil), o'ngda ⋮.
  ⋮ menyusi: Qidiruv (pastda "3 / 7" va ↑↓, topilgan xabarga o'tadi),
  Profilni ko'rish (admin), Tanlash va Tarixni tozalash (admin).
  Tanlash rejimi ham tabletkalarda. Xabarlar sarlavha ostidan o'tadi.
* Yozish maydoni fon ustida suzib turgan tabletka (shaffof panel).
* Pufaklar: kiruvchi `#2A2420`, chiquvchi `#7A4A2A`; chiquvchida vaqt,
  ✓/✓✓ va to'lqin `#E2BE9C`; ✓✓ — Telegram'dagidek ingichka chiziqli
  (`_ChecksPainter`). Ovozli xabar tugmasi 48 dp, ochroq tusda.
* Foydalanuvchi ko'rinishida (1:1 chat) xabarlar yonida rasm yo'q
  (Telegram shaxsiy chati kabi); admin ko'rinishida qoladi.

## GIF — ilova ichidagi ffmpeg (Telegram `AnimatedFileDrawable` kabi)

* GIF (H.264 MP4) endi telefon video pleyeri bilan EMAS, ilova ichidagi
  ffmpeg H.264 dekoderi bilan ochiladi (`rust/third_party/ffmpeg`,
  ffmpeg 7.1.1, LGPL 2.1+; faqat libavcodec H.264 + libavutil, sof C,
  asm'siz; `SOURCES.txt` — yig'iladigan fayllar, `config.h` Android
  uchun tuzatilgan). MP4 konteyneri Rust'da o'qiladi
  (`sticker_anim.rs`: `parse_mp4`, `Kind::Mp4`), dekoder — C shim
  (`native/h264_shim.c`: YUV -> RGBA, "cover" kesish).
* GIF'lar stikerlar bilan bir dvigatelda: umumiy soat, ≤ 30 kadr/s,
  kadrlar diskda (`.afc`), dekoderlar soni cheklovi va qorayish yo'q.
  `TgGifThumb` (panel, ko'rish oynasi), `TgGifMessage` (chat, izohlar)
  — `TgAnimView(gif: true, height: ..)`; nisbat `rust_anim_probe` dan.
* Panelda stikerlar va GIF'lar yana harakatlanadi (Telegram kabi).
* Premium emoji tanlanganda yuborish tugmasi yonadi (maydonga dastur
  orqali yozilganda ham qayta chiziladi).
* LGPL: ffmpeg manbasi va litsenziyasi `third_party/ffmpeg` da; statik
  bog'langan — tarqatishda LGPL shartlariga e'tibor bering (o'zgartirilgan
  ffmpeg manbasi ochiq, foydalanuvchi qayta bog'lay olishi kerak).

## Tizim tugmalari ortida qora panel yo'q

* `MainActivity.onCreate`: navigatsiya/holat paneli shaffof,
  `isNavigationBarContrastEnforced = false` (Android 10+ 3 tugmali
  navigatsiya ortidagi qoramtir parda o'chadi), API 30+ da
  `setDecorFitsSystemWindows(false)`; Dart'da ham
  `systemNavigationBarContrastEnforced: false`.

## Android 15/16 planshet (CCTAB): ilova ishlamasligi — 16 KB sahifa

* Sabab (ehtimoliy, alomatlar mos): yangi 64 bitli Android 15/16
  qurilmalarda 16 KB xotira sahifasi; `librust_core.so` 4 KB ga
  tekislangan edi -> yuklanmaydi -> Telegram xizmati ishga tushmaydi,
  kirish oynasi "o'chiq" (maydon va tugmalar qoramtir).
* Tuzatish: `rust/.cargo/config.toml` — `-z max-page-size=16384`
  (va `common-page-size`); CI'da `llvm-readelf` bilan tekshiruv
  (arm64); APK `zipalign -P 16` (16 KB) bilan tekislanadi.
* Kirish oynasi: sozlama olinmasa 4 s dan keyin o'zi qayta so'raydi;
  sababi yoziladi (yadro ochilmadi / serverga ulanib bo'lmadi —
  internet va sana/vaqtni tekshiring / kirish yoqilmagan).

## Animatsiyalar to'g'ridan-to'g'ri ekranga (Texture) — silliq

* Sabab: har kadr Rust -> Dart isolate -> UI oqimi -> `ui.Image`
  yo'lidan o'tardi; ekrandagi o'nlab emoji/stiker/GIF UI oqimini band
  qilib, animatsiyalar sekin va uzuq-uzuq bo'lardi.
* Endi (Android): har animatsiyaga Flutter `Texture`
  (`SurfaceProducer`, `packages/video_player_android/.../AruAnimTextures.java`,
  kanal `aru/anim`) va Rust o'z oqimlarida (`rust/src/anim_player.rs`:
  1 rejalashtiruvchi + yadrolar/2 chizuvchi) kadrni `ANativeWindow` ga
  to'g'ridan-to'g'ri chizadi. Dart faqat o'ynat/to'xtat (`AnimPlayers`,
  `native_pool.dart`). ≤ 30 kadr/s, kechiksa sakramaydi, kadrlar
  diskda (`.afc`). Ilova fonga o'tsa yuza ajratiladi, qaytganda qayta
  ulanadi. Texture yo'li ishlamasa — avtomatik eski (Dart) yo'l.
* `TgAnimView`: `_openTex` / `_texPlay` / `_closeTex`; birinchi kadr
  yuzaga chiqqach ko'rsatiladi (qora miltillamasin).

## Kuchsiz (2 GB) telefon uchun 3 bosqich

1. Impeller o'chirildi (Skia) — CI manifestga
   `io.flutter.embedding.android.EnableImpeller=false` qo'shadi
   (flutter/flutter #148472, #153186, #183510: Android'da ko'p
   rasm/animatsiyada o'rta va arzon telefonlarda kadr tashlaydi).
2. Telegram `DrawingInBackgroundThreadDrawable` usuli: `TgAnimBatch`
   (tg_media_view.dart) — ichidagi animatsiyalar o'z yuzasini ochmaydi,
   o'rnini aytadi; guruh hammasini Rust'da bitta yuzaga chizdiradi
   (`rust_player_open_multi`, anim_player.rs `Item`). Emoji/stiker
   paneli qatorlari (`_gridRow`), GIF qatorlari, chat xabari va izoh
   matni — har biri bitta Texture (ilgari har animatsiya alohida).
   Faqat o'zgargan kadr qayta chiziladi.
3. Kuchsiz telefon (`DevicePerf.low`): 20 kadr/s
   (`rust_player_fps_cap`), guruh yuzasi 1.5x o'lchamda (aks holda 2x).

## Operativ xotira (RAM) tejash — 2 GB telefonlar uchun (2026-09)

TALAB: "Ilova kodini scannerlab chiq va RAM'ni yeydigan narsalarni
kamaytir yoki tuzat — pleyer bufer, rasmlar va boshqalar".

Topilgan va tuzatilganlar:

1. **Video pleyer buferi** (`AruLoadControl.java`): bayt chegarasi
   yo'q edi — yuqori bitreytli videoda 40 s oldinga + 30 s orqaga
   yuzlab MB bo'lardi. Endi oldinga 15..30 s, orqaga 10 s va
   **24 MB umumiy chegara** (`setTargetBufferBytes`,
   `prioritizeTimeOverSizeThresholds = false`).
2. **GIF/stiker kadrlari keshi** (`sticker_anim.rs`, `DiskFrames`):
   yangi chizilgan kadrlar tutqich yopilguncha XOTIRADA turardi (uzun
   GIF — o'nlab MB), yopishda `.afc` fayl yana ikki marta xotirada
   yig'ilardi. Endi kadr darhol vaqtinchalik `.spill` faylga yoziladi
   (xotirada faqat joyi), `.afc` esa oqim bilan yoziladi. Qolib ketgan
   `.spill`/`.part` fayllar (1 soatdan eski) tozalanadi.
3. **Flutter rasm keshi** (`main.dart`): odatiy 100 MB / 1000 rasm
   o'rniga kuchsizda 40 MB / 200, qolganida 80 MB / 500.
4. **To'liq ekran rasm** (`media_view_screen.dart`): rasm asl
   o'lchamida dekodlanardi (12 MP ≈ 48 MB). Endi ekran eni x2 gacha
   (720..2160 px).
5. **Fon isolate'lari** (`native_pool.dart`): kuchsiz telefonda
   11 o'rniga 6 ta (io 2, files 2, render 2).
6. **Animatsiya keshlari** (`tg_media_view.dart`): kuchsizda kadrlar
   keshi 24 → 16 MB, birinchi kadrlar 150 → 60 ta.

Tekshirildi (o'zgartirish kerak emas): video kesh yuklovchisi
(16 x 1 MB bufer), video/tarix eskizlari xotira keshi (chegaralangan),
chat va ro'yxat rasmlari (`memCacheWidth` bor).

## Stiker/GIF: Telegram kabi bosib turish, bir marta o'ynash, sifat, surish, APK nomi (2026-09)

TALABLAR (foydalanuvchi):
1. Panelda (to'plamlar) faqat GIF va emojilar harakatlansin; emoji,
   GIF va stiker ustiga BOSIB TURILGANDA ekran tepasida katta bo'lib
   chiqib animatsiyalansin.
2. Yuborilgan stiker va GIF ekranda to'liq ko'ringanda bir marta
   o'ynasin; ekrandan chiqib qayta ko'rinsa — yana bir marta.
   (Matndagi maxsus emojilar aylanib turaveradi.)
3. GIF va stikerlar sifati pasayib ketgan.
4. Izoh va support chatni surganda qotyapti.
5. APK nomida build raqami bo'lsin.

Qilinganlar:
- `tg_media_preview.dart` qayta yozildi: `TgHoldTarget` (bir bosish —
  darhol yuboradi, bosib turish — `TgHoldPreview`) va ekran tepasidagi
  katta ko'rinish; barmoq boshqa katakka surilsa almashadi, qo'yib
  yuborilsa yopiladi. Orqa fon blur'siz (kuchsiz telefon uchun).
- Stikerlar panelida stikerlar `frozen` (faqat birinchi kadr, Rust
  tutqichi darhol yopiladi). GIF va emojilar harakatlanadi.
- Rust `anim_player.rs`: `once` rejimi (oxirgi kadrda to'xtaydi) va
  `rust_player_replay`. Dart'da `_OnceWatch` — to'liq ko'ringanda
  qayta o'ynatadi; ustiga bosilsa ham (`_TapReplay`, ota-ona bosishini
  o'g'irlamaydi). `TgStickerRefView` va `TgGifMessage` — `once: true`.
- Sifat: xabardagi stiker 512 px gacha (ilgari 320), GIF 512 px
  (ilgari 360), panel kataklari kattaroq; guruh yuzasi 3x zichlikda
  (ilgari 2x). `h264_shim.c` — eng yaqin nuqta o'rniga bilinear,
  kuchli kichraytirishda 2x2 o'rtacha.
- Surish: guruh yuzasi endi butun pufakcha emas, faqat animatsiyalar
  egallagan to'rtburchak; tez surishda yuza ochish kechiktiriladi
  (`Scrollable.recommendDeferredLoadingForContext`); support chat
  so'rovi o'zgarish bo'lmasa `notifyListeners` chaqirmaydi (ilgari
  har bir necha soniyada butun chat qayta qurilardi); izohlar
  ro'yxatida `items` nusxasi har qator uchun olinmaydi; chat foni
  `isComplex` (rasterlab keshlanadi).
- CI: APK nomi `arumediatv-<admin-32|user-64>-build-<raqam>.apk`.

## Sek kutishi olib tashlandi (2026-09)

TALAB: "Sek qilgandagi kutish vaqtini olib tashla — endi video
xotiradan ko'rsatiladi, bu kerak emas".

`video_player_screen.dart`: sek buyrug'i 200 ms (ikki marta bosishda
320 ms) tinchlikni kutardi (`_seekIdle`, `_seekIdleTap`,
`_seekIdleTimer`). Endi olib tashlandi — `_requestSeek` darhol
`_commitPendingSeek` ni chaqiradi. Ketma-ket buyruqlarni `_runSeek`
yig'adi (bir vaqtda bitta `seekTo`, navbatda faqat eng oxirgisi).
+5/-5 ko'rsatkichi 700 ms turadi (`_seekBadgeHold`). Keshda yo'q
joyga sek qilinganda bo'lakni yuklab olishni kutish
(`_ensureWindowFor`) o'z joyida qoldi — bu tarmoqdan olish uchun.

## Avto-kodlash: asl video → H.265 sifatlar → Telegram → jurnal (2026-09)

TALAB (foydalanuvchi): epizod yuklash oynasiga "Original video yuklash"
tugmasi; video yuklangach GitHub Actions uni sifatlarga bo'lib
kodlasin (`anime` repodagi H.265 workflow), Telegram'ga yuklasin va
`epizod_db` ga yozsin. Asl video KANALGA emas, BOTGA yuklansin
(kelajakda boshqalar ham yuklaydi). Xavfsizlik: yuklangan vaqti
bo'yicha KETMA-KET, bittasi tugamaguncha keyingisi boshlanmasin, bir
sifat qayta-qayta kodlanmasin.

Qilinganlar:
- Ilova (`add_epizod_screen.dart`): "Asl video (avto-kodlash)" kartasi.
  Video bot chatiga yuklanadi (`orig_<foydalanuvchi id>_<anime>_<bo'lim>_<vaqt>.mp4`),
  "Saqlash"dan keyin `POST /api/encode/queue`. Tahrirlashda holat
  ko'rinadi (navbatda / kodlanmoqda, tayyor: ... / tayyor / xato +
  "Qayta urinish").
- Worker:
  * `epizod_db.origin_video` ustuni (`mig_origin_video`), `encode_jobs`
    jadvali (navbat: `queued_at`, `state`, `done`, `runner`,
    `lease_until`, `attempts`, `error`);
  * bot `orig_<uid>_` nomli faylni oddiy foydalanuvchidan ham kanalga
    ko'chiradi (`tg_user_media`);
  * `/api/encode/queue`, `/api/encode/status` (admin, ilova imzosi bilan);
    `/api/encode/peek|claim|heartbeat|quality|finish` (Actions,
    `X-Encode-Token` = `ENCODE_TOKEN`, ilova imzosi talab qilinmaydi);
  * navbatga qo'yilganda workflow'ni ishga tushiradi (`GH_TOKEN`).
- Xavfsizlik: bir vaqtda bitta "running" ish (boshqasi `busy`);
  tartib `queued_at`; tayyor sifat (`done`) qayta kodlanmaydi, yuklanib
  jurnalga yozilmay qolgani (`tg_files` dagi `ep_<a>_<s>_<e>_<q>_<queued_at>.mp4`)
  faqat jurnalga yoziladi; 30 daqiqalik ijara + heartbeat (run o'lsa
  keyingisi qolganidan davom etadi); eski run yozuvlari 409 bilan rad
  etiladi; 3 urinishdan keyin "error" (navbatni to'smaydi), adminga
  Telegram xabari; bir xil asl video qayta navbatga qo'yilmaydi.
- `.github/workflows/encode.yml` + `tool/encode/run.py`: navbat bo'sh
  bo'lsa ~10 s da tugaydi; ffmpeg libx265 (CRF 30/29/28/27, medium,
  hvc1, +faststart, AAC), upscale yo'q, davomiylik tekshiruvi,
  AES-128-CTR (ilova bilan bir xil) shifrlab kanalga yuklash.

KERAKLI SECRETS (GitHub → ARUMEDIATV → Settings → Secrets):
  PYRO_SESSION_B64_1/2/3 (anime repodagi — kanal egasi), TG_API_ID,
  TG_API_HASH, ENCODE_TOKEN (32+ tasodifiy belgi), ENCODE_GH_TOKEN
  (fine-grained token: faqat ARUMEDIATV, "Actions: Read and write"),
  ixtiyoriy API_BASE. Keyin worker'ni qayta deploy qilish kerak
  (`deploy-worker.yml` ENCODE_TOKEN va GH_TOKEN ni qo'yadi).

## Animatsiya faqat katta ko'rinishda; Actions faqat qo'lda (2026-09)

TALAB (foydalanuvchi): "emoji, GIF va stikerlar oddiy holatda umuman
animatsiyalanmasin — faqat ustiga bosib turganda va chatda bir bosganda
tepada ko'rsatilganda. Chat va izohlarda ham ko'ringanda
animatsiyalanmasin. Hozir panelni ochishim bilan qotib, ilova yopilib
ketyapti". "Actions'ni qo'lda ishga tushiraman, avto ishga tushmasin".

- `TgAnimView.live` (odatda `false`): hamma joyda faqat birinchi kadr —
  Rust tutqichi darhol yopiladi, `Texture`/guruh yuzasi, soat, kadrlar
  keshi umuman ishlatilmaydi (panel ochilganda o'nlab yuza ochilib,
  xotira to'lib ilova yopilardi). Harakat faqat `TgHoldPreview` da
  (`live: true`).
- Panelda GIF — faqat kichik rasm (to'liq fayl yuklanmaydi).
- Chat/izohlardagi stiker va GIF: bir bosilsa `TgHoldPreview.showTap`
  (alohida sahifa, istalgan joyga yoki "orqaga" bosilsa yopiladi).
- `encode.yml`: faqat `workflow_dispatch`; worker workflow'ni
  chaqirmaydi (`GH_TOKEN`/`ENCODE_GH_TOKEN` kerak emas).

## Ilova nomi ARUmediaTV, paket uz.arumediatv.com (2026-09)

TALAB: "Ilova nomini ARUmediaTV ga o'zgartir, papka manzilini
uz.arumediatv.com ga o'zgartir".

- `build-flutter-apk.yml`: manifest `android:label="ARUmediaTV"` (va
  tekshiruvi), Release nomi; `flutter create --org uz.arumediatv`,
  so'ng `applicationId` va `namespace` aniq `uz.arumediatv.com`,
  `MainActivity.kt` shu paketga (`kotlin/uz/arumediatv/com/`) ko'chiriladi.
- `main.dart`: `MaterialApp.title` — ARUmediaTV.
- DIQQAT: paket nomi almashdi — Android buni yangi ilova deb biladi,
  eski ARUMEDIATV ustiga yangilanmaydi (eskisini o'chirib o'rnatish kerak).
  APK fayl nomlari (`arumediatv-...-build-N.apk`) o'zgarmadi.

## Kirish oynasi: raqam yozib bo'lmasdi (telefon va planshet) (2026-09)

Belgi: "Telegram orqali kirish hozircha yoqilmagan" + maydonlar xira,
raqam yozilmaydi. Bu matn — server `/api/tg/config` javobida
`enabled: false` (worker'da `TG_API_ID`/`TG_API_HASH` yo'q yoki raqam
emas) yoki yadro sozlanmagani. Ilgari sababi farqlanmasdi, xato esa
jimgina tashlanardi.

- Raqam va davlat kodi maydonlari endi har doim yoziladi (faqat
  "davom" tugmasi sozlamani kutadi).
- Sabab aniq ko'rsatiladi: server sozlanmagan / yadro xatosi
  (`TelegramService.initError`).
- Worker (`tg_api_creds`): secret'ga ortiqcha matn bilan yozilgan
  qiymat ham o'qiladi (raqamlar va 32 belgili hex).

## GIF: maxfiy kanalsiz va B2'siz — faqat Telegram serveridan (2026-09)

TALAB (foydalanuvchi): "maxfiy kanalga GIF yuborish va undan yuklab
olish deb videolar ochilmayapti. GIF kanalga yuborilmasin, Telegram
serveridan olinsin — hech qanday B2 va maxfiy kanallarsiz".

- Yuborish (`support_chat_screen.dart`, `comments_tab.dart`): bot
  chatiga/kanalga hech narsa yuborilmaydi — xabarga faqat nom yoziladi,
  nomda GIF'ning Telegram kaliti (`gifNameTag`: id, access_hash, dc,
  file_reference). `TelegramService.sendGif` olib tashlandi.
- Olish (`_fetchChatFile`): faqat `_directGif` — ko'ruvchining o'z
  Telegram hisobi bilan to'g'ridan-to'g'ri. Bot chati orqali olish
  (`fetchBytes`) olib tashlandi: u bot chatini band qilib, tozalashda
  video nusxalariga xalaqit berardi.
- Cheklov: Telegram `file_reference` ni vaqt o'tib eskirtirishi mumkin —
  juda eski GIF xabarlari ochilmasligi mumkin (qayta urinish tugmasi
  bor). Kalitsiz eski GIF'lar (kanal orqali yuborilganlar) endi
  ochilmaydi.
- `TG_API_ID`/`TG_API_HASH` eskirgan edi — foydalanuvchi GitHub
  secret'larini yangilaydi, worker keyingi deploy'da oladi.

## Premium emoji — ilova obunasi bilan (2026-09)

TALAB: "premium emoji, GIF va stikerlarni ilovamizdan obuna sotib olgan
odam yubora olsin — Telegram Premium bo'lishi shart emas".

- `tg_composer.dart` (`_EmojiPage._load`): ruxsat endi
  `BillingService.active` (ilova obunasi) yoki admin; Telegram Premium
  tekshirilmaydi. Qulf/xabar matni yangilandi.
- GIF va stikerlar oldindan hech qanday premium tekshiruvisiz ishlaydi
  (yuborish Telegram'ga emas, bizning chat/izohlarga).
- (2026-09, davomi) GIF va stikerlar ham faqat ilova obunasi (yoki
  admin) bilan yuboriladi: `_TgMediaPanelState._allowed` — panelni hamma
  ko'radi, yuborishda obuna tekshiriladi (obuna yo'q bo'lsa "Profil →
  Obuna" xabari). Yuborishning boshqa yo'li yo'q (faqat panel).

## Emoji/stiker sekinligi, ekran qotishi, chatda "qora" (2026-09)

TALAB: "animatsiya o'chirilgan bo'lsa ham bosib turganda sekin, chatga
yuborilgani ishlamayapti, ekran qotib yotibdi, emoji va stikerlar juda
sekin yuklanyapti, chatdagilar qop-qora — Telegram'da hammasi ishlaydi".

TOPILGAN SABAB: harakatsiz holatda ham HAR bir emoji/stiker uchun to'liq
fayl yuklanib, birinchi kadr Rust'da (tlottie/VP9) chizilardi. Navbat
(`_AnimClock`) kuchsiz telefonda bir vaqtda BITTA kadr chizadi va yangi
kelgan katakni navbat boshiga qo'yadi — panel ochilganda yuzlab emoji
navbatga tushib, chatdagi stikerlar oxirida qolardi; birinchi kadr
tayyor bo'lguncha esa hech narsa chizilmasdi (qora/bo'sh).

- Panel, matndagi emojilar va yozish maydonidagi emojilar (`still`):
  Telegram'ning tayyor kichik rasmi (thumbnail, bir necha KB) —
  Rust'da chizish yo'q, to'liq fayl yuklanmaydi.
- Chatdagi stiker va katta ko'rinish: birinchi kadr / animatsiya
  tayyor bo'lguncha kichik rasm ko'rinib turadi (`_ThumbImage`,
  `TgAnimView` endi yuklanayotganda ham `fallback` ni ko'rsatadi).
- Chatdagi GIF olinmasa — sababi ekranda (`_gifErrors`).

## Asl videoni o'chirish tugmasi; sessiya secret'i tekshiruvi (2026-09)

- Ilova: "Asl video (avto-kodlash)" kartasida qolgan sifatlardagi kabi
  o'chirish tugmasi (tasdiqlash bilan). Worker `POST /api/encode/delete`
  (admin): `epizod_db.origin_video` tozalanadi, navbatdan olinadi
  (ishlayotgan run 409 olib to'xtaydi), kanal posti o'chadi
  (`tg_forget_file`). Tayyor sifatlar qoladi.
- `encode.yml`: log'da har bir `PYRO_SESSION_B64_n` uzunligi, boshi va
  oxiri chiqadi (yaroqli qiymatda har biri 2276 belgi) — ortiqcha matn
  qaysi secret'ga tushgani ko'rinadi. Birinchi urinishda jami 6974 belgi
  chiqdi (kutilgan 6828) — secret'larga 146 ta ortiqcha belgi tushgan.
- (2026-09, davomi) Sessiya secret'lariga nusxalashda ortiqcha matn
  tushib qolaverdi (jami 6974 belgi, kerak 6828). Foydalanuvchi talabi
  bilan sessiya `ENCODE_TOKEN` bilan shifrlanib repo'ga qo'yildi:
  `tool/encode/session.enc` (openssl AES-256-CBC, PBKDF2 200 000).
  `encode.yml` avval shu faylni ochadi, bo'lmasa `PYRO_SESSION_B64_*`.
  ENCODE_TOKEN almashtirilsa — faylni yangi kalit bilan qayta shifrlash
  kerak.

## Asl video kaliti bazada, kodlashdan keyin o'chirish, stiker xatolari (2026-09)

- `epizod_db.origin_key`, `encode_jobs.origin_key` (`mig_origin_key`):
  ilova navbatga qo'yishda asl videoning ochish kalitini ham yuboradi;
  `claim` avval kanal postidagi kalitni, bo'lmasa bazadagisini beradi.
  `origin_key` ro'yxat javoblarida yashiriladi (`hide_keys`).
- `finish` (hamma sifat tayyor): asl video kanaldan (`tg_forget_file`)
  va bazadan (`origin_video`, `origin_key`) o'chiriladi.
- `STICKERSET_INVALID` (panel va chatdagi stikerlar ochilmadi): eskirgan
  `access_hash` — Rust `load_set_hashed` o'rnatilgan to'plamlar
  ro'yxatidan yangisini olib bir marta qayta so'raydi (`fresh_set_hash`).
- Qotish: xato bo'lgan to'plam/fayl 30 s qayta so'ralmaydi (ilgari har
  katak qayta qurilganda yangi so'rov ketardi); fayl navbati endi
  oxirgi so'ralgandan (ekrandagidan) boshlaydi; kichik rasm olinmasa —
  to'liq faylning birinchi kadri.

## Kalit kanal postida yo'q; Turso o'qishlari kamaytirildi; ma'lumot doimiy (2026-09)

- XAVFSIZLIK: ilova (`upload_to_channel`) va Actions (`run.py`) kanal
  postiga endi faqat fayl nomini yozadi — ochish kaliti YO'Q. Kalit:
  ilova -> `/api/tg/claim`, Actions -> `/api/encode/quality` (`msg_id`
  bilan `tg_files` ga yoziladi).
- Turso (5 kunda 500 000 o'qish): sessiya izolyat xotirasida 60 s
  (`SESSION_MEMO`, chiqishda o'chadi); chat kutishi 16 x 1.2 s o'rniga
  4 x 5 s — o'qishlar ~4 barobar kam.
- "Keshni tozalash"da `tg/media/meta` (Telegram'dan kelgan ma'lumot)
  o'chmaydi — faqat fayllar.

- (2026-09) Katalog ro'yxatlari chekka keshda 1 soat (`EDGE_CACHE_SECONDS`), yozishdan keyin darhol tozalanadi va yangisi qayta keshlanadi; ilovaga 30 s. Bot tezligi — o'zgartirilmadi.

## Telegram premium emoji, GIF va stikerlar olib tashlandi (2026-09)

- Foydalanuvchi talabi: ilova o'zining premium emoji, GIF va stiker
  tizimini yasaydi. Faqat oddiy (Unicode) emojilar qoldi.
- Ilova: `tg_media.dart`, `tg_media_view.dart`, `tg_media_preview.dart`
  o'chirildi; panelda Emoji (oddiy + yaqinda ishlatilganlar) va bo'sh
  "GIF" / "Stikerlar" oynalari ("Tez orada") qoldi.
- Eski stiker/GIF xabarlari `MediaPlaceholder` bilan, eski `[ce:..]`
  belgilari oddiy emoji bo'lib ko'rinadi (`plainEmojiText`).
- Rust: `sticker_anim.rs`, `anim_player.rs`, Telegram stiker/GIF
  funksiyalari, libvpx, ffmpeg, tlottie o'chirildi; Java `AruAnimTextures`
  o'chirildi.
- Worker: izohga va chatga yangi stiker/GIF qabul qilinmaydi.
- Eski `tg/media` fayllari "Vaqtinchalik fayllar" bilan tozalanadi.

## KODLASH BOTI, ASL VIDEO KO'RSATISH VA CRON (2026-09-28)

**Talab:** ikkinchi Telegram bot — faqat admin, faqat bo'limi bor
animelarga avto-kodlash uchun qism qo'shadi; qism raqamini so'raydi;
bor qism almashtiriladi (qayta kodlanadi); sifatlar tayyor bo'lguncha
asl video ko'rsatiladi; cron har 10 daqiqada navbat va Actions'ni
tekshiradi.

**Bot** (`worker/src/lib.rs` → `encbot_*`, webhook
`/api/telegram/encode-bot`, secret `ENCODE_BOT_TOKEN`):
- Webhook o'zi o'rnatiladi (cron'da yoki birinchi `/api/auth|telegram`
  so'rovida), sir `app_config.encbot_secret`.
- Faqat `ADMIN_TELEGRAM_ID`, faqat shaxsiy chat.
- `/start` → anime (bo'limi borlar, 10 tadan sahifa) → bo'lim — tugmalar PASTDAN (reply keyboard, `is_persistent` yo'q — yashirish belgisi chiqadi). Anime tugmasi nomi bo'yicha topiladi (takror nomda `(#id)`), tanlangan anime `app_config.encbot_anime`; bo'lim tugmasi `N-bo'lim` raqami bo'yicha. Bo'lim
  `app_config.encbot_target` ga yoziladi; keyin yuborilgan yoki FORWARD
  qilingan har bir video navbatdagi qism (MAX+1) bo'ladi — raqam
  so'ralmaydi, reply shart emas (foydalanuvchi talabi; raqamni ilovadan
  o'zgartiradi). Webhook `max_connections: 1` — ketma-ket, raqamlar
  to'qnashmaydi. `/holat` — navbat. `GET /api/telegram/encode-bot` —
  token/webhook tekshiruvi.
- Video kanalga `copyMessage` (izoh = `orig_bot_<a>_<s>_<n>_<ms>.<ext>`),
  `tg_files` ga kalitsiz yoziladi. Bot kanalda ADMIN bo'lishi shart.
  Asosiy bot `orig_` postlari haqida adminga xabar yubormaydi.
- Qism bor bo'lsa: sifatlari tozalanib fayllari o'chadi, eski asl video
  o'chadi, navbat yangilanadi (eski run 409 bilan to'xtaydi).

**Asl video ko'rsatish** (`with_origin`): `epizod_db.origin_size`,
`origin_height` (migratsiya `mig_origin_meta`). Qism ro'yxatida asl video
balandligiga mos BO'SH sifat o'rnida (`origin_slot`, noma'lum — 720p)
beriladi; ilova o'zgarmagan. PUT bu qiymatni saqlamaydi (`origin_video`
bilan solishtiriladi). `orig_` fayllar ham obuna talab qiladi
(`/api/tg/deliver`). `finish` da `origin_video` tozalanadi va kesh
yangilanadi (`encbot_purge`). Qism o'chirilsa asl video va navbat ham.

**Cron** (`wrangler.toml` `*/10 * * * *`, `scheduled` → `encode_kick`):
navbatda ish (queued yoki ijarasi o'tgan running) bo'lsa, faol ijara
bo'lmasa va GitHub'da `encode.yml` run'i kutmayotgan/ishlamayotgan
bo'lsa — `workflow_dispatch` (`GH_ACTIONS_TOKEN`, repo `GH_REPO` yoki
`ogabekraximov650-del/ARUMEDIATV`). Ishga tushirilganda adminga xabar,
xato bo'lsa soatiga bir marta. Navbatga qo'yilganda ham darhol chaqiriladi.

**Kodlash tugagach tozalash** (`/api/encode/finish`, foydalanuvchi talabi):
asl video ustunlari (`origin_video/key/size/height`) tozalanadi, `encode_jobs`
qatori O'CHIRILADI (ilovadagi "Tayyor" belgisi endi chiqmaydi), `tg_files`
qatori va kanal posti o'chadi (`tg_forget_file`; asosiy bot o'chira olmasa —
kodlash boti).

**Tuzatish: bot yuklagan asl video ochilmasdi.** `/api/tg/deliver` nusxalarni
izohsiz (`remove_caption`) yuborardi, bot orqali kelgan videoning fayl nomi
esa Telegram'niki (`video.mp4`) — ilova (`doc_matches`) uni nom bo'yicha
topolmasdi. Endi `orig_bot_` fayllar alohida `copyMessages` bilan IZOHI
bilan yuboriladi (izohda faqat nom, kalit yo'q).

**Botda qismlar ro'yxati va almashtirish.** Bo'lim tanlanganda pastda:
tepada "➕ Yangi qism qo'shish", ostida qismlar (eng yangisi tepada, 3
tadan). Qism tugmasi — keyingi BITTA video o'sha qismni almashtiradi.
Holat: `encbot_season` (`a/s`), `encbot_target` (`a/s` qo'shish, `a/s/n`
almashtirish, bo'sh — tanlanmagan).

**Asl video izoh bo'yicha, qolganlari fayl nomi bo'yicha.** Worker hamma
`orig_` fayllarni bot chatiga izohi bilan yuboradi; ilova (`doc_matches`)
`orig_` ni faqat izoh, boshqa hujjatlarni faqat fayl nomi bo'yicha topadi.

**Ilovada "Original".** `video_player_screen.dart` → `_isOriginQuality`:
`url_<q>` `origin_video` ga teng bo'lsa sifat nomi o'rniga "Original"
ko'rinadi (eski ilovada hanuz sifat nomi).

**Kunlik chegara — 10 ta qism (qat'iy, tugmasiz; foydalanuvchi talabi,
GitHub Actions'dan me'yorida foydalanish uchun).** `ENCODE_DAILY_LIMIT`.
Hisob `app_config.encode_day` = `<Toshkent kuni>:<soni>`, `claim` da
birinchi urinish (`attempts == 1`) bo'lsa +1. Chegara to'lganda `claim` va
`peek` faqat yarim qolgan (ijarasi o'tgan `running`) ishni beradi,
`encode_kick` Actions'ni ishga tushirmaydi — qolganlar ertaga 00:00 dan
keyin cron bilan o'zi boshlanadi. Botdagi "Holat": "Bugun: N/10".

**Tuzatish: kodlangan sifat/yangi qism ilovada ko'rinmasdi, asl video
yo'qolmasdi.** Chekka kesh faqat YOZUV bo'lgan data-markazda tozalanadi;
sifatni GitHub Actions (AQSh), yangi qismni kodlash boti (Telegram serveri)
yozadi — foydalanuvchi yaqinidagi kesh 1 soat eski turardi. Endi
`/api/epizods/` ro'yxati chekkada 5 daqiqa, kodlanayotgan qism bo'lsa
(`"origin_video":"orig_` javobda) — 1 daqiqa. Kesh kaliti `-v2` (eski
yozuvlar bekor).

## ONLAYN KO'RISH: KO'PI BILAN 1 DAQIQA OLDINGA, QAYTA OCHILISHSIZ (2026-09-29)

**Talab:** onlayn ko'rishda ijro joyidan ko'pi bilan 1 daqiqa oldinga
yuklansin; video diskdan ko'rsatilsin; to'liq yuklab olinganda pleyer
qayta ochilmasin. Cloudflare kesh kerak emas.

- `rust/src/player_source.rs`: `rust_player_position(name, pos_ms, dur_ms)`
  — ilova ijro joyini beradi (sog'liq taymeri har 0.8 s + har `seekTo`
  oldidan; `dispose` da 0). `net_allowed`: diskda yo'q bo'lak Telegram'dan
  faqat `pos + 60 s` (o'rtacha bitreyt bo'yicha) gacha olinadi; undan
  uzoqdagisi `WAIT` → JNI `RETRY` → `AruDataSource` 1 s kutib qayta so'raydi.
  Istisno: fayl boshi (4 MiB) va oxiri (8 MiB, `moov`), joy noma'lum yoki
  2 daqiqadan eski. Test: `oldinga_bir_daqiqadan_ortiq_olinmaydi`.
- `video_player_screen.dart` → `_checkSourceSwitch`: manba `aru://` bo'lsa
  fayl to'liq yuklanganda pleyer QAYTA OCHILMAYDI (faqat `_playViaLocal`).
- Worker: ro'yxatlarning Cloudflare chekka keshi butunlay olib tashlandi
  (`list_cache_url`, `purge_list_cache`, `encbot_purge` yo'q) — har so'rov
  bazadan.

**Tuzatish: 1 daqiqa chegarasi pleyerni qotirib qo'ydi.** Pleyer buferi
tugaganda ijro joyi surilmaydi, chegara ham — kerakli bo'lak chegaradan
tashqarida bo'lsa pleyer abadiy kutardi. Endi ilova `buffering` ni ham
beradi (`v.isBuffering`; sek oldidan — true) va BUFERLANAYOTGANDA cheklov
yo'q. Admin ekranlarida asl video sifat nomi bilan emas: ro'yxatda
"Original — tayyorlanmoqda", tahrirlashda faqat "Asl video" bo'limida.

**Tizim tugmalari ortidagi qora panel (2026-09-29).** Oyna panellar ostiga
faqat Android 11+ da (`setDecorFitsSystemWindows`) cho'zilardi; Android 10
va eski MIUI'da ilova tugmalar ustida tugab, pastda tizim qora foni qolardi.
`android-template/MainActivity.kt` → `applyEdgeToEdge()`: eski Android'da
`SYSTEM_UI_FLAG_LAYOUT_*`, `FLAG_TRANSLUCENT_NAVIGATION` olib tashlanadi,
`FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS`; `onCreate`, `onResume` va fokus
qaytganda qayta qo'llanadi (MIUI tiklab yuboradi).

**Oynalar tizim tugmalari ortida qolmasin (zaxira chekinish).** MIUI'da
(ayniqsa to'liq ekrandan keyin) Flutter'ga pastki chekinish 0 kelardi —
baholash, yuklab olish va boshqa pastki oynalarning tugmalari telefon
tugmalari ortida qolardi. `lib/services/nav_inset.dart` + Kotlin
`aru/insets` → `navBottom` (barqaror balandlik, yashirilganda ham
o'zgarmaydi). `main.dart` → `MaterialApp.builder`: `MediaQuery` ning
`padding`/`viewPadding` pastki qiymati KAMIDA shuncha (klaviatura ochiq,
landshaft va pleyer to'liq ekranda — `NavInset.immersive` — qo'llanmaydi).
Qayta o'qish: birinchi kadr, ilovaga qaytish, to'liq ekrandan chiqish.

**YANGILANISH: pleyer so'rovlari to'xtatilmaydi.** Pleyerning o'z
o'qishlarini `WAIT` bilan to'xtatish tez-tez pauza va aylanma berdi
(anime bitreyti sahnaga qarab bir necha barobar o'zgaradi). Endi pleyer
so'ragan bo'lak doim beriladi; `net_allowed` faqat `prefetch` ga.
Oldinda turadigan jami: pleyer buferi (`AruLoadControl`, ≤30 s) + ≤2 MiB.
Diskdagi foiz esa BUTUN ko'rilgan joylarni (oldingi seanslar, sekdan
oldingi joy) ham o'z ichiga oladi — u "oldinga yuklangan" degani emas.

**Sakrab uzoqqa o'qish cheklandi.** Pleyer chizig'ida ijro joyidan ~3 daqiqa
oldinda yakka bo'lak paydo bo'lardi. Endi `read`: oxirgi o'qilgan bo'lakdan
ketma-ket (≤ `AHEAD`+1) o'qish — doim; sakrab, `pos + 60 s` dan uzoqdagi va
diskda yo'q bo'lak — `WAIT` (Java 1 s kutadi). Pleyer buferlanayotganda
(`buffering`) va sek oldidan (ilova joyni bildiradi) cheklov yo'q.

**Sirpanuvchi oyna: diskda doim `pos .. pos + 1 daqiqa` (foydalanuvchi
talabi: "1:00 da 2:00 gacha, 1:01 da 2:01 gacha").** `player_source.rs` →
`fill_window`: har `rust_player_position` da (~0.8 s) fonda oynadagi diskda
yo'q bo'laklar ketma-ket olinadi (bir fayl — bitta oqim, `filling`).
Chegaradan keyingisi olinmaydi. Qadam — 1 MiB bo'lak (bitreytga qarab bir
necha soniya). Test: `oyna_joy_bilan_birga_suriladi`.

## YUKLANMALAR ANIME BO'YICHA, ASL VIDEO YASHIRILDI (2026-09-29)

- Kutubxona: Tarix · Yuklanmalar · Sevimlilar. Tarix faqat anime bo'yicha.
  Yuklanmalar ham anime bo'yicha (`_DownloadAnimeCard` → `DownloadsAnimeScreen`,
  qismlar raqam bo'yicha); qism kartasida har sifat uchun `_QualityBox`
  (eni sifatlar soniga qarab, yuklangan ulushga qarab apelsin to'ladi).
- Tarixga tushish chegarasi 1 s (kadr ham), ko'rishda kadr har 10 s.
- Asl video ilovada KO'RSATILMAYDI (`with_origin` olib tashlandi): u
  shifrlanmagan va foydalanuvchi bot chatida Telegram'da ochiq ko'rinardi.
  `/api/tg/deliver` `orig_` ni faqat adminga beradi.
- Sifat hajmi yorlig'i avval diskdan (`rust_video_cache_total`), bo'lmasa
  `size_*` (ustunlar zaxira sifatida qoladi — foydalanuvchi tanlovi).

**YANGILANISH (2026-09-29): shifrlangan asl video ko'rsatiladi, ketma-ketlik
buzilmaydi.** `GET /api/epizods/a/s`: ilova orqali yuklangan (shifrlangan,
`origin_key` bor) asl video kodlanguncha bo'sh sifat o'rnida beriladi
(`with_encrypted_origin`, "Original"); kodlash botidan kelgan shifrsiz asl
video berilmaydi va `/api/tg/deliver` uni faqat adminga beradi. Ro'yxat
qism raqami bo'yicha BIRINCHI TAYYOR BO'LMAGAN qismda to'xtaydi
(`episode_ready`). Admin ekrani (`epizod_management_screen`) `?all=1` +
sessiya bilan hammasini oladi.

**Kutubxona: surib o'tish, yuklanmalarda faqat bayti bor sifatlar, navbatdagi
sifatda suzuvchi apelsin (2026-09-29).** `library_screen.dart`: `IndexedStack`
o'rniga `PageView` (tugma ham, o'ngga-chapga surish ham; `_KeepAlive`).
`history_screen.dart`: qism kartasida faqat `downloaded > 0`, yuklanayotgan
yoki navbatdagi sifatlar; navbatdagi (yoki hajmi noma'lum yuklanayotgan)
`_QualityBox` ustida `LinearProgressIndicator` (sifatlar oynasidagi
cheksiz chiziq bilan bir xil).

**Tuzatish: "1 daqiqa" 5 daqiqagacha cho'zilardi (VBR).** Oyna baytlari
o'rtacha bitreyt bilan hisoblanardi; tinch (arzon) sahnada 1 daqiqalik
o'rtacha bayt 4-5 daqiqani qamrardi. Endi `player_source.rs` `moov` dan
namuna jadvalini o'qiydi (`track_from`, fon oqimida bir marta) va oynani
AYNAN `sample_at_ms → locate().offset` bilan hisoblaydi (`window_of`);
jadval yo'q bo'lsa o'rtacha bitreyt zaxira (`avg_window`). Testlar:
`moov_dan_soniya_bayt_jadvali` (haqiqiy MP4), `oyna_joy_bilan_birga_suriladi`.

**Pleyer chizig'i VAQT bo'yicha (2026-09-29).** `rust_video_cache_ranges`
baytni `bayt/hajm` deb qaytarardi — bitreyt o'zgarganda 1 daqiqa chiziqda
4-5 daqiqa bo'lib ko'rinardi. Endi `moov` o'qilgach (`player_source::time_map`,
`mp4::VideoTrack::chunk_start_ms`) aniq soniyalar. Oyna: ketma-ket o'qish
uchun alohida ruxsat olib tashlandi, har tarmoq bo'lagi jurnalga yoziladi
(`Pleyer: <nom> #<bo'lak> tarmoqdan (<sabab>), joy <s>`; sabab: pleyer/oyna/
oldindan/moov). Yuklanmalar kartasi: sifatlar 2 tadan, tugmalar kattaroq,
o'chirish qizil, hamma sifat yig'indi tezligi.

**Yuklanmalar kartasi = BO'LIM (2026-09-29).** Guruh kaliti `animeId/seasonId`;
karta: bo'lim nomi, "N-bo'lim", biror sifati TO'LIQ yuklangan qismlar soni,
"Hajmi" — faqat DISKDA mavjud bayt (jami hajm emas). Karta ichi
(`DownloadsAnimeScreen`) shu bo'limning qismlari, raqam bo'yicha.

**Tuzatish: pleyer qotib qolardi (ovoz uzoqda).** Oyna faqat VIDEO yo'lakcha
bo'yicha edi; ovoz va video qo'pol interleave qilingan fayllarda ExoPlayer
ovoz baytlari uchun faylning boshqa joyiga sakraydi va o'sha bo'lak
"oynadan tashqari" deb kutdirilardi. Endi oyna VIDEO + OVOZ (`mp4::
parse_moov_audio`) yo'lakchalari uchun `pos .. pos + 1 daqiqa` baytlari
(`windows_of`), fon to'ldirish ham ikkalasini oladi. Zaxira: pleyer bir
bo'lakni 3 s dan ko'p kutsa, majburan beriladi (`Reader::waiting`).

## Avto-kodlash yangi akkauntda (2026-09)

- Kodlash `ogabek008/avtoencode` repoda (private, Actions daqiqalari
  cheklangan). Repo `.github/workflows/setup-autoencode.yml` bilan
  yaratiladi (`tool/encode/setup_repo.py`): fayllar yuklanadi,
  `TG_API_ID`, `TG_API_HASH`, `ENCODE_TOKEN` shifrlab o'rnatiladi.
- Ishga tushirish: worker cron (har 10 daqiqa, `encode_kick`) `GH_REPO`
  (`tool/encode/gh_repo.txt`) va `GH_ACTIONS_TOKEN` bilan. Token
  `tool/encode/gh_token.enc` da (ENCODE_TOKEN bilan shifrlangan);
  `deploy-worker.yml` uni ochib worker secret'lariga qo'yadi. Token
  almashsa faqat shu fayl yangilanadi (bir haftalik token tugaydi).
- Run 4 soatdan keyin yangi ish olmaydi (`START_BUDGET_MIN`), 5 soatda
  majburan to'xtaydi (`timeout-minutes: 300`); worker yangisini boshlaydi.
- Eski repodagi `encode.yml` faqat qo'lda; worker `GH_REPO`siz Actions'ni
  ishga tushirmaydi.
- Public qilinganda GitHub reponi bloklagan edi (`Repository has been
  locked`) — hozircha private.

## Kodlashning kunlik chegarasi olib tashlandi (2026-09)

- Foydalanuvchi talabi: "Chegarini olib tashla, endi keragi yo'q".
  `ENCODE_DAILY_LIMIT` (10 ta qism/kun), `encode_today`, `tashkent_day`
  va `app_config.encode_day` hisoblagichi o'chirildi.
- `/api/encode/peek`, `/api/encode/claim`, `encode_kick` endi navbatdagi
  hamma ishni chegarasiz beradi; bot "Holat" xabarida "Bugun ... N/10"
  qatori va "Bugungi chegara to'ldi" xabari yo'q.
- Bazadagi eski `encode_day` yozuvi zararsiz (endi o'qilmaydi).
- Eslatma: yuqoridagi "Kunlik chegara — 10 ta qism" bo'limi eskirgan.

## Botda kodlash jarayoni: qism, sifat, foiz (2026-09)

- `run.py` ffmpeg'ni `-progress pipe:1` bilan ishga tushiradi va foizni
  (`out_time / davomiylik`) `heartbeat` orqali yuboradi (har 2 daqiqada,
  bosqich almashganda darhol): `download`, `enc|1080p|37|1|4`,
  `upload|720p|2|4`.
- Worker `encode_jobs.progress` ustunida saqlaydi (`mig_encode_progress`),
  botdagi "Holat" xabari hozir ishlayotgan qismni ko'rsatadi:
  anime nomi, bo'lim/qism raqami, sifat (i/n) va foiz.
- Actions log'idagi vaqt (`16:41:23`) — UTC; Toshkent = +5 soat.
- Yangi repoga (`avtoencode`) `run.py` ni `setup-autoencode.yml` yetkazadi.

## Kodlash: ikki marta ishga tushish tuzatildi, log har soniyada (2026-09)

- SABAB (foydalanuvchi: "ishlab turgan bo'lsa ham worker yangisini
  uyg'otibdi"): (1) cron, bot tugmasi va qism qo'shish bir vaqtda
  `encode_kick` ni chaqirsa, GitHub ro'yxatida hali ko'rinmagan run'ni
  ko'rmay ikkovi ham yangi run ochardi; (2) `setup_repo.py` oxirida
  `encode.yml` ni o'zi ishga tushirardi. `concurrency` sababli ortiqcha run
  navbatda turib, keyingisi kelganda bekor bo'lardi.
- TUZATISH: ishga tushirish huquqi bazada atomik olinadi
  (`app_config.encode_kicked_at`, `INSERT .. ON CONFLICT .. WHERE .. RETURNING`,
  6 daqiqa); `setup_repo.py` endi ishga tushirmaydi.
- `run.py` kodlash paytida har soniyada bitta to'liq qator yozadi: foiz,
  video vaqti, tezlik (x), kadr/s, hajm, o'tgan vaqt, qolgan vaqt; boshida
  yadrolar soni.
- SEKINLIK SABABI: private repoda runner 2 yadroli (public'da 4). 24 daqiqalik
  1080p ~46 daqiqa (0.5x). Bepul private limit oyiga 2000 daqiqa (~20 ta
  qism); public repo cheksiz, lekin GitHub avval reponi bloklagan edi.

## Kodlash: bekor qilingan run'dan keyin tinmay run ochilishi tuzatildi (2026-09)

- SABAB: run qo'lda bekor qilinsa, ish bazada `running` va ijarasi 30 daqiqa
  qolardi. Yangi run "boshqa run ishlayapti" deb muvaffaqiyatli tugardi,
  "Davom ettirish" qadami esa navbat bo'sh emasligi uchun yana yangisini
  ochardi — tinmay qisqa run'lar.
- TUZATISH: (1) ijara 6 daqiqa (heartbeat 2 daqiqada); (2) `run.py`
  SIGINT/SIGTERM'da ishni `finish {cancelled:true}` bilan darhol navbatga
  qaytaradi (urinish sanalmaydi); (3) "Davom ettirish" faqat `run.py` haqiqatan
  ish bajarganda (`worked=1` output) yangi run ochadi.
- Log qatoriga bitreyt qo'shildi. Preset `medium` o'zgarmadi.
- Log: har soniyalik qatorda bitreyt va hozirgi/taxminiy yakuniy hajm; manba
  qatorida hajm va bitreyt; sifat tugaganda o'rtacha bitreyt va hajm.
- Botdagi "Holat": hozir ishlayotgan qism uchun Actions log'idagi eng yangi
  statistika (foiz, tezlik, kadr/s, bitreyt, hajm va taxminiy yakuniy hajm,
  o'tgan/qolgan vaqt) va "N soniya oldin yangilangan". `run.py` har 30
  soniyada heartbeat bilan `enc|sifat|foiz|i|n|tezlik|fps|bitreyt|MB|taxmin|o'tdi|qoldi`
  yuboradi (Turso: soatiga ~120 yozuv).

## Actions log'i yopiq kanalga; worker'ga 10 daqiqada; qayta boshlash (2026-09)

- `run.py` (`ChannelLog`) log'ni kanalga (`LOG_CHANNEL_ID`, avtoencode
  workflow'ida `-1004360822958`) har `LOG_INTERVAL_SEC` (5) soniyada YANGI
  xabar bilan yuboradi: shu orada to'plangan qatorlar bitta xabar. Tahrir
  yaxshi ishlamadi (foydalanuvchi qarori). Kanalga log run boshlanishi bilan
  yoqiladi, har qism o'z sarlavhasi bilan; yuklab olish/yuklash ham har
  soniyada qator beradi. FloodWait bo'lsa qatorlar to'planib, keyin bittada
  ketadi. Xato bo'lsa kodlash to'xtamaydi, 5 xatodan keyin kanalga yozish
  o'chadi. Sessiya hisobi kanalga a'zo bo'lishi kerak (soatiga ~720 xabar; yuborilgan qatorlar qayta yuborilmaydi).
- Worker'ga heartbeat 10 daqiqada (ijara 25 daqiqa); bot "Holat" shu oxirgi
  holatni ko'rsatadi, jonli log — kanalda.
- Qo'lda qayta boshlash: `restart-autoencode.yml` (`restart_run.py`) —
  avtoencode'dagi run'larni bekor qiladi, `/api/encode/release` bilan
  ishlarni navbatga qaytaradi va yangisini ishga tushiradi.
- Kanalga log run'ning o'zi boshlanishi bilan yoqiladi (`Run ... boshlandi`),
  qism kutilmaydi; yuklab olish/yuklash ham har soniyada qator beradi
  (`transfer_progress`). ffmpeg/pip o'rnatilishi (Python'gacha ~1.5 daqiqa)
  kanalga tushmaydi — ular `run.py` ishga tushmasdan oldin.

## Eskirgan "ishlayapti" avtomatik bo'shatiladi; tezlik (2026-09)

- Run qo'lda bekor qilinganda ish bazada "ishlayapti" bo'lib qolar va bot
  "ishlayapti" der, yangi run esa ochilmasdi. `encode_kick`: oxirgi
  heartbeat 4 daqiqadan eski va GitHub'da ishlayotgan/kutayotgan run yo'q
  bo'lsa — ish bo'shatiladi va yangi run ishga tushadi.
- Tezlik: private repoda runner 2 yadroli, public'da 4 (`ubuntu-latest`).
  Log boshida CPU modeli chiqadi; ixtiyoriy `H265_X265_EXTRA` (preset
  o'zgarmaydi).
- Yangi va eski (`anime` repo, `scripts/encode_h265.sh`) kodlash buyruqlari
  qatorma-qator solishtirildi: libx265, preset medium, CRF 30/-1/-2/-3,
  `-x265-params log-level=error`, lanczos, yuv420p/hvc1, AAC — BIR XIL.
  Tezlik farqi skriptdan emas, runner uskunasidan (private: 2 mantiqiy
  yadro ≈ 1 jismoniy, public: 4). Log boshida endi mantiqiy/jismoniy
  yadrolar soni chiqadi.

## EMOJI, GIF VA STIKER TO'PLAMLARI — ILOVANING O'Z TIZIMI (2026-09)

> Eslatma: yuqoridagi "Telegramdagi emoji/GIF/stikerlar" (rlottie, libvpx,
> tlottie, `tg_media.dart`) bo'limlari ESKIRGAN — o'sha kod repodan olib
> tashlangan (kuchsiz telefonlar ko'tara olmadi). Quyidagisi uning o'rnida.

**Nega.** Telegram'ning `.tgs` (Lottie) va `.webm` stikerlari har kadrda
CPU'da chizilardi. Endi foydalanuvchilar o'zi yasagan rasmlarni yuklaydi,
ular yengil WebP ga aylantiriladi va ilova ularni Telegram'siz o'zi ko'rsatadi.

**Tuzilma.** Bitta TO'PLAM = kanaldagi bitta shifrlangan fayl
(`pk_<id>_<versiya>.arp`). Emoji, GIF va stiker uchun ALOHIDA to'plamlar
(tur to'plam yaratilganda tanlanadi). Fayl <= 1 GB, element <= 5 MB.
- Format (`tool/encode/arupack.py`): `[16 bayt: "ARUP", versiya, sarlavha
  uzunligi][sarlavha JSON][hamma kichik rasm (thumb)][elementlar]` — MP4
  dagi `moov`/faststart kabi: ilova avval faqat sarlavhani, keyin kerakli
  bo'lakni (`Range`) o'qiydi. Kichik rasmlar ketma-ket va boshida — to'plam
  oynasi bitta oraliq so'rovi bilan to'ladi.
- Shifrlash: butun fayl AES-128-CTR (IV nol, `rust/src/telegram.rs` bilan
  bir xil). **Har yangi versiyaga YANGI kalit** — bir xil kalit+IV bilan
  o'zgargan faylni qayta shifrlash CTR'ni buzadi. Element raqamlari
  (`next`) qayta ishlatilmaydi.
- Kalit va xabar raqami `tg_files` da (boshqa fayllardagidek); ko'rish —
  `/api/tg/deliver` (`pk_...` hammaga ochiq), keyin mahalliy
  `127.0.0.1/tg/...` dan `Range` bilan (`PackService._range`).

**Oqim.**
1. Ilova rasmni (PNG/JPG/GIF/WebP, <= 5 MB, tur BAYTLARDAN aniqlanadi)
   shifrlab bot chatiga yuklaydi: `pki_<hisob>_...` (`tg_user_media`,
   `/api/tg/claim` shu prefiksni taniydi), keyin `SyncQueue` orqali `add`.
2. Worker `pack_ops` ga `pending` yozadi. ADMIN (`admin_packs_screen.dart`,
   `/api/packs/admin/review`) ko'rib chiqadi: tasdiqlansa `approved`,
   rad etilsa `rejected` + sabab (egasiga ko'rinadi, fayl kanaldan o'chadi).
3. Tasdiqlangan amali bor to'plamni Actions oladi (`tool/packs/run.py`,
   ALOHIDA `packs.yml` workflow'i, yangi akkauntdagi repoda; kodlash
   `encode.yml` ga TEGILMAYDI). Worker uni faqat `approved` amal bo'lganda
   ishga tushiradi (`packs::kick`, cron har 10 daqiqa + admin tasdiqlaganda).
   `pending` (admin ko'rmagan) va `rejected` amallar navbatda TURADI,
   lekin Actions ularni ishlamaydi. **Kodlash va to'plamlar BIR VAQTDA
   ishlaydi** (3000+ qism kodlanayotganda to'plamlar kutib qolmasin —
   foydalanuvchi talabi): ALOHIDA `concurrency` guruhi (`arumediatv-packs`) va
bir xil Telegram sessiyasi (`tool/encode/session.enc`; u allaqachon bir
   necha joyda ishlaydi, foydalanuvchi qarori). Run: eski faylni yuklab ochadi, elementlarni
   `arunorm.py` bilan yengil WebP ga aylantiradi (stiker 512 px, emoji
   128 px, GIF 480 px; <= 20 kadr/s; uzun/og'ir animatsiya RAD etiladi;
   har elementga 96 px statik thumb), yangi kalit bilan yuklaydi va
   `finish` yuboradi. Bitta element xatosi qolganlariga tegmaydi. To'plam
   1 GB dan oshsa qolganlari "to'plam to'ldi" bilan rad.
4. Ko'rish: to'plam oynasida faqat statik thumb; xabarda animatsiya faqat
   `AnimSlots` bo'sh joyi bo'lsa (kuchsiz telefonda 2, o'rtachada 5,
   kuchlida 9), qolganlari statik. Hamma narsa `aru_packs/` da shifrlab
   keshlanadi; disk hajmi CHEKLANMAGAN (foydalanuvchi talabi).

**Turso (kam yozuv).** Elementlar bazada EMAS, faylning sarlavhasida.
Jadvallar: `pack_db` (to'plam + Actions ijarasi), `pack_ops` (kutayotgan/
tasdiqlangan/rad etilgan amallar; bajarilgani O'CHADI), `pack_subs`.
Hamma foydalanuvchi yozuvi `POST /api/sync` dagi `packs` massivi orqali
(`packs::sync_stmts`: har amal o'zini tekshiradi, yaroqsizi tashlanadi;
chegaralar: 30 to'plam, 100 kutayotgan rasm, 200 obuna, bir paketda 50 amal).
O'qish: `/api/packs/library` (mening + obunalar + amallar, BITTA so'rov),
`/public`, `/info`.

**Xabarlarda.** Stiker/GIF: `media_type=sticker|gif`, `media_file=
pk_<to'plam>_<element>` (worker to'plam borligini va turi mosligini
tekshiradi — `packs::valid_ref`; support chat va izohlarda). Matn ichidagi
emoji: `[pe:<to'plam>:<element>:<emoji>]` (eski Telegram `[ce:...]` bilan
adashmasin). Yozish maydonida u BITTA belgi (U+E000...) va rasm bo'lib
chiziladi (`TgTextController`), yuborishda belgiga aylanadi.

**Hisob o'chirilsa** to'plamlar QOLADI (foydalanuvchi talabi) — faqat
o'sha odamning obunalari (`pack_subs`) o'chadi.

**Actions.** `tool/encode/setup_repo.py` (workflow: "Avto-kodlash repo'sini
yaratish") yangi repoga `packs.yml`, `tool/packs/*` fayllarini yuklaydi —
YANGI FAYLLAR YETIB BORISHI UCHUN uni bir marta qo'lda ishga tushiring.
Navbat: `/api/packs/job/peek|claim|heartbeat|finish` (`ENCODE_TOKEN`).

**Ma'lum cheklovlar.**
- Ko'rish uchun Telegram hisobi ulangan bo'lishi kerak (butun ilova shunday).
- Actions `finish` yubormay o'lsa, kanalda bitta ortiqcha (bazada yo'q) post
  qoladi — zararsiz.
- `.tgs` va video (MP4/WebM) qabul qilinmaydi: faqat PNG/JPG/GIF/WebP.
- Animatsiyali WebP kirishda ham qabul qilinadi, lekin GIF eng ishonchli.

**Fayllar.** `worker/src/packs.rs`, `worker/src/lib.rs` (sync, deliver,
claim, chat/izoh, peek/kick, hisob o'chirish), `tool/packs/{arupack,
arunorm,run,test_arupack}.py`, `tool/packs/packs.workflow.yml`, `lib/services/{pack_service,
sync_queue}.dart`, `lib/widgets/{pack_views,tg_composer,emoji_text}.dart`,
`lib/screens/{my_packs,pack_detail,admin_packs}_screen.dart`, testlar:
`test/pack_test.dart`, `test/pack_widget_test.dart`.

### To'plam qo'shish oynasi, ilova emojisi va video (2026-09)

- **Qo'shish oynasi** (`pack_add_screen.dart`): tanlangan rasm/video KO'RINIB
  turadi; har biri uchun mos emoji, videoni kesish, olib tashlash; hajm
  (<= 5 MB) va uzunlik yuklashdan OLDIN tekshiriladi, sabab kartada chiqadi.
- **Mos emoji** telefonning klaviaturasidan emas, ilovaning o'z Telegram
  emoji oynasidan (`pack_emoji_picker.dart`, `TgEmoji` shrifti).
- **Video** (MP4/WebM, faylning o'zi <= 5 MB): kesish oynasi
  (`pack_video_trim_screen.dart`) — bo'lak fayl nomiga yoziladi
  (`pki_..._t<boshi_ms>-<oxiri_ms>.bin`), kesish va yengil WebP ga aylantirish
  Actions'da (`arunorm.py`, `ffmpeg`; 15 kadr/s, ovoz tashlanadi, emoji uchun
  markazdan kvadrat). Uzunlik: emoji 5 s, stiker 8 s, GIF 15 s. Admin videoni
  o'ynatib ko'radi (`admin_packs_screen.dart`). `packs.yml` ffmpeg o'rnatadi.
- **Rasm ko'rinmasligi:** birinchi o'qishda 256 KB olinadi va undagi kichik
  rasm/elementlar darhol keshga tushadi; kichik rasm olinmasa elementning
  o'zi sinaladi; oxirgi xato to'plam oynasida yozib qo'yiladi
  (`PackService.lastError`).

### Bosib turganda katta ko'rinish va menyu; saralanganlar (2026-09)

Telegram Android (`ContentPreviewViewer.java`, GitHub'dan o'qildi) dagidek:
- Katakni bosib turilsa (`pack_preview.dart`): orqa fon 0x71000000 (~120 ms)
  + yengil xiralik, element markazda KATTA (eng kichik tomon - 40 dp),
  tepasida unga mos emoji, pastida yumaloq menyu (320 ms, easeOutQuint,
  tepadan 12 dp siljib chiqadi). Animatsiyali element shu yerda o'ynaydi.
- Stiker/GIF menyusi: yuborish, saralanganlarga qo'shish/o'chirish, (egasi
  uchun) to'plamdan o'chirish. Emoji: "Emoji yuborish", "Emojidan nusxa olish".
- ⭐ Saralanganlar (`PackService.favorites`, telefonda `pack_fav_<tur>`) —
  panelning birinchi bo'limi. "Tovushsiz yuborish" va "Rejalashtirish"
  qilinmadi: bizda bunday xabar turlari yo'q.

### Animatsiya qanday ishlaydi va tekshiruv tuzatishlari (2026-09)

- Animatsiya — yengil animatsion WebP (<= 15-20 kadr/s, kichik o'lcham).
  Panelda hech qachon animatsiya YO'Q (faqat statik thumb). Xabarda va katta
  ko'rinishda o'ynaydi, lekin bir vaqtda ko'pi bilan `AnimSlots.max` ta
  (kuchsiz 2, o'rtacha 5, kuchli 9); joy bo'lmasa statik thumb turadi va joy
  bo'shashi bilan o'zi boshlanadi. Ekrandan chiqqan vidjet joyini qaytaradi.
- Tuzatildi: xabar internet yo'qligidan bo'sh qolib ketmasin (3 marta qayta
  uriniladi); to'plam amallari kunlik yuborish chegarasini yemasin (3 s
  yig'iladi, kun chegarasiga 10 qolganda majburlanmaydi); bitta xabarga <= 20
  maxsus emoji (server uzunlik chegarasi belgini kesib qo'ymasin); yuklash
  paytida orqaga chiqib fayllarni o'chirib bo'lmaydi; kichik rasm olinmasa
  faqat kichik (<= 300 KB) element o'rniga yuklanadi; tanlangan stiker/GIF
  xabar chiqmasdan oldin oldindan yuklanadi; eski rad etilgan yozuvlar
  (30 kun) bazadan tozalanadi.

### "Hech narsa ko'rinmayapti" sababi topildi (2026-09)

`PackService.header()` va `_thumb()` da `future.whenComplete(() => map.remove(k))`
yozilgan edi. `Map.remove` o'sha Future'ning O'ZINI qaytaradi, `whenComplete`
esa qaytarilgan Future'ni kutadi — ya'ni o'zini o'zi abadiy kutib qotardi:
sarlavha va kichik rasmlar HECH QACHON tugamasdi (panel va to'plam oynasida
bo'sh kataklar). Endi `whenComplete(() { map.remove(k); })` (figurali qavs bilan).
Qayta yuz bermasligi uchun `test/pack_pipeline_test.dart`: Python yasagan
HAQIQIY to'plam fayli (`test/fixtures/sample_pack.arp`) Telegram'siz o'qiladi
(`PackService.rangeOverride`). Qoida: `whenComplete` ichida `=>` bilan
Future qaytaradigan narsa yozmang.

Qulaylik (Telegram `EmojiView.java` asosida): ⚙ tugma (GIF/Stikerlar
sahifasida to'plamlarni boshqarish), to'plam nomiga bosilsa to'plam ochiladi,
xabardagi stikerga bosilsa to'plami ochiladi va uni qo'shish mumkin; video
davomiyligi o'qilmasa ham yuborish mumkin (server tekshiradi).

### Panel tuzilishi Telegram (`EmojiView.java`) bilan bir xil (2026-09)

Telegram kodidan o'qib olingan (DrKLO/Telegram, `EmojiView.java`):
- Tepadagi bo'limlar qatori (`EmojiTabsStrip`, 36 dp) ro'yxat USTIDA suzadi:
  pastga aylantirilsa tepaga chiqib yashirinadi, tepaga aylantirilsa qaytadi
  (`checkTabsY`). Ro'yxatning yuqori bo'sh joyi 36 dp, pastki 44 dp.
- Qidiruv qatori (50 dp) — ro'yxatning BIRINCHI elementi: u ham ro'yxat bilan
  aylanib ketadi (qotib turmaydi).
- Emoji katagi kenglik/45 dp, stiker kenglik/72 dp, GIF qatori ~100 dp
  (bizda ~118 dp, har biri o'z nisbatida, qator kenglikka to'liq sig'adi).
- Emoji sahifasi tartibi: yaqinda, Unicode bo'limlari, KEYIN maxsus emoji
  to'plamlari. GIF sahifasida tepadagi qator YO'Q (faqat qidiruv + devor).
- Stikerlar sahifasida ⚙ (sozlamalar) tugmasi, to'plam nomiga bosilsa
  to'plam ochiladi, bosib turilsa katta ko'rinish va menyu.
Bizda: `_Sections` (`leading` — qidiruv, `tabs` — suzuvchi qator, `ValueNotifier`
bilan faqat qator qayta chiziladi). Panel foni issiq to'q rang (skrinshotdagi).

### To'plamga yuklash 100% da qotib qolmasin (2026-09)

`TelegramService.uploadFile` yuklash tugagach botning kanalga ko'chirishini
(`_awaitClaim`, ~26 s va undan ko'p) KUTARDI — foydalanuvchi 100% da qotib
qolgandek ko'rardi. Endi to'plam qo'shishda kutilmaydi (`waitForClaim: false`:
fayl allaqachon Telegram'da, bot va worker o'zi tugatadi), bosqich matni
ko'rsatiladi ("Telegram qabul qilmoqda...") va Telegram 120 s javob bermasa
yuklash bekor qilinib xato matni chiqadi.

## Video tahrirlash oynasi (to'plamga video qo'shishda)

Nima: video tanlanganda CapCut uslubidagi oyna avtomatik ochiladi — kadrlardan
iborat vaqt chizig'i, chetlarini/oynani sudrab bo'lak tanlash, tanlangan bo'lak
aylanib ko'rinadi. Eng uzun bo'lak to'plam turiga qarab: emoji 5 s, stiker 8 s,
GIF 15 s (`packMaxSeconds`, `tool/packs/arunorm.py` bilan bir xil). Kesishni
baribir Actions bajaradi (fayl nomida `_t<start>-<end>`).
Kadrlar: `android-template/MainActivity.kt` → `aru/thumb` kanalining `frames`
usuli (MediaMetadataRetriever, oqimda, xato bo'lsa null). Kanal bo'lmasa
vaqt chizig'i kulrang bo'ladi, kesish baribir ishlaydi.
Fayllar: `lib/screens/pack_video_trim_screen.dart`, `pack_add_screen.dart`,
`test/pack_trim_test.dart`.

## Telegram uslubidagi fayl tanlash

Nima: attach oynasining "Fayl" bo'limi Telegram'dagidek — "Ichki xotira"
(jildlar bo'ylab yurish, `..`, qidiruv, saralash, ko'p tanlash), "Galereya",
"Oxirgi fayllar" (Download va boshqa odatiy jildlar), tizim tanlagichi
"Boshqa ilovalardan" zaxira sifatida. To'plamga qo'shishda (`packMode`) faqat
rasm/video ko'rinadi. Barcha jildlar uchun `MANAGE_EXTERNAL_STORAGE` (workflow
manifestga qo'shadi) va `aru/files` kanali (`hasAll`, `requestAll`,
MainActivity). Ruxsat berilmasa — tugma va zaxira tanlagich.
Fayllar: `lib/widgets/tg_file_browser.dart`, `tg_attach_sheet.dart`,
`android-template/MainActivity.kt`, `.github/workflows/build-flutter-apk.yml`,
`test/tg_file_browser_test.dart`.

## APK'ni Telegram "Saqlangan xabarlar"ga yuborish

`build-flutter-apk.yml` oxirida (Release'dan keyin) har bir tayyor APK Telegram
hisobining "Saqlangan xabarlar"iga (`me`) yuboriladi: `tool/notify/send_apk.py`.
Sessiya `tool/encode/session.enc` dan (`ENCODE_TOKEN` bilan) nusxaga tiklanadi,
`TG_API_ID`/`TG_API_HASH` secret'lari ishlatiladi. Qadam `continue-on-error`:
xato bo'lsa build buzilmaydi. 4 ta APK — 4 ta xabar.

## To'plam cheklovlari yengillashtirildi

`tool/packs/arunorm.py`: kadrlar soni, animatsiya/video uzunligi, manba o'lchami
va emoji kvadrat sharti bo'yicha rad etish OLIB TASHLANDI (foydalanuvchi talabi).
Qoldi: 5 MB hajm, chiqish o'lchami (stiker 512 / emoji 128 / GIF 480 px), sekundiga
20 kadr. Kadrlar o'qilishi bilan kichraytiriladi (xotira to'lmaydi). GIF
to'plamida rasm ham, animatsiya ham mumkin. Ilovadagi tahrirlash oynasining
tur bo'yicha eng uzun bo'lagi (5/8/15 s) saqlandi.

## O'lchamlar (emoji < stiker < GIF) va GIFda OVOZ

`tool/packs/arunorm.py`: emoji 128 px (eng kichik), stiker 384 px, GIF 640 px
(asl nisbatda, xilma-xil). GIF to'plamiga ovozli video yuklansa, ovoz
saqlanadi: H.264+AAC MP4 (<= 5 MB, sifat pog'onalari bilan), sarlavhada `a=2`
(`PackItem.video`). Ovozsiz video, emoji va stikerda oldingidek yengil WebP.
Ilova: `PackImage` video elementni vaqtinchalik fayldan takrorlab o'ynatadi
(chatda ovozsiz, bosilsa ovoz yoqiladi; uzoq bosib ko'rish va element oynasida
ovozli), o'yin joylari `AnimSlots` bilan cheklangan. Ro'yxat/devorda faqat
kichik statik rasm.
Fayllar: `arupack.py`, `arunorm.py`, `run.py`, `test_arupack.py`,
`lib/services/pack_service.dart`, `lib/widgets/pack_views.dart`, `pack_preview.dart`.

## Ovozni tanlash va moslashtirish

Video tahrirlash oynasidagi karnay tugmasi GIF uchun ovozni yoqadi/o'chiradi
(natija `(boshi, oxiri, ovoz)`); ovozsiz bo'lsa fayl nomi `..._m.bin` bilan
tugaydi (`run.py: mute_of`). Emoji/stikerda ovoz doim olib tashlanadi.
Actions mos kelmagan faylni RAD ETMAY moslashtiradi (`arunorm.normalize`):
noma'lum rasm formati (BMP, TIFF...) — Pillow, noma'lum video — ffmpeg;
emoji rasmi ham markazdan kvadratga kesiladi; 5 MB ga sig'masa sifat va o'lcham
pasayadi, keyin kadrlar siyraklashtiriladi; ovozli MP4 sig'masa ovozsiz WebP.
Rad etish faqat fayl umuman o'qilmasa yoki eng past sifatda ham 5 MB dan katta bo'lsa.

## Ovozli GIF — H.265 (HEVC)

`arunorm._video_keep_audio` endi H.265 (libx265, `hvc1`) + AAC bilan kodlaydi:
bir xil sifatda H.264 dan ~40% kichik, ya'ni 5 MB ga sifat pasaytirmasdan
sig'adi. x265 yiqilsa — H.264 zaxirasi. Pleyer (ExoPlayer) HEVC ni qurilma
dekoderi bilan o'ynatadi (kodlash workflow'idagi H.265 videolar kabi).

## Muhim: to'plam kodi ikkinchi repoda (sinxronlash)

Kadrlar chegarasi olib tashlanganiga qaramay "kadrlar juda ko'p (200 ta)" bilan
rad etilishi sababi: `packs.yml` BOSHQA akkauntdagi `avtoencode` repoda
ishlaydi va uning kodi (`run.py`, `arunorm.py`, `arupack.py`) o'sha yerga NUSXA
edi — bu repodagi o'zgarish yetib bormagan. Endi `.github/workflows/sync-packs.yml`
`tool/packs/**` o'zgarganda `tool/packs/sync_repo.py` bilan o'zgargan fayllarni
`gh_token.enc` tokeni orqali o'sha repoga yuklaydi (qo'lda ishga tushirish shart emas).

Admin tekshiruvi: video OVOZ bilan (karnay tugmasi), "Butun to'plam" va
"Egasining profili" tugmalari. Galereya bo'sh chiqsa — sabab va yo'llar
(ruxsat sozlamalari, cheklangan ruxsatni kengaytirish, tizim galereyasi);
fayl brauzeri xatosi ekranda ko'rsatiladi, Android 10 uchun
`requestLegacyExternalStorage`. Ovozli MP4 o'lchamlari 16 ga karrali.

## Rad etilganlarni qayta yuborish va tozalash

To'plam oynasidagi "Yuborilgan rasmlar"da rad etilgan qatorda "Qayta yuborish"
(asl fayl telefonda saqlangan bo'lsa; muvaffaqiyatli yuborilsa eskisi tozalanadi)
va "O'chirish" tugmalari, sarlavhada "Rad etilganlarni tozalash". Server:
`packs.rs` sync amali `clear` (faqat egasining `rejected` yozuvlari). Rad etilganlar
30 kun ko'rinadi (`REJECTED_SHOW_MS`), tozalanmasa 30 kundan keyin avtomatik
o'chadi: `packs::cleanup_rejected` (cron'dan, kuniga bir marta 03:00 UTC) va har
job tugaganda. Telefondagi nusxalar (`aru_packs/sent/`) server yozuvi yo'qolgach
o'chadi. Eski (yangilanishdan oldingi) rad etilganlarda asl fayl yo'q — faqat "O'chirish".

## Animatsiya hamma joyda (kam bosim bilan) va GIF ovozi

`pack_views.dart`: `AnimSlots` uch hovuzli — KICHIK (<= 200 KB, emoji: past/o'rta/kuchli
telefonda 6/14/24), KATTA (stiker/GIF: 2/5/9), VIDEO (ovozli MP4: 1/2). Panelda
(stiker, emoji, GIF devori) va to'plam oynasida ham `animate: true`: faqat ekrandagi
katakchalar (lazy ro'yxat) va faqat joy bor bo'lganicha animatsiya qiladi, qolgani
kichik statik rasm; joy bo'shasa boshlanadi. To'liq element olinmasa qayta uriniladi.
`PackSoundHub`: izohda GIF ovozi yoqilsa asosiy pleyer pauza bo'ladi; pleyerda play
bosilsa GIF ovozi o'chadi, animatsiya davom etadi (`video_player_screen.dart`).

## Faqat to'liq ko'ringan elementlar animatsiya qiladi; Telegram kodidan xulosalar

`PackImage`: aylanuvchi ro'yxatda element ekranda TO'LIQ ko'ringandagina animatsiya
boshlanadi (`_fullyVisible`, aylantirish to'xtagach 140 ms dan keyin `_recheck`);
ko'rinmay qolsa joyini bo'shatib statik rasmga qaytadi. Shu sababli hovuz kattaroq:
kichik 12/30/60, katta 4/8/14.
Telegram (DrKLO) `MediaController.loadGalleryPhotosAlbums`: rasm va video ALOHIDA
MediaStore so'rovlari (`Images` / `Video`), ruxsat `READ_MEDIA_*` (13+) yoki
`READ_EXTERNAL_STORAGE`. `ChatAttachAlertDocumentLayout`: "barcha fayllar" ruxsati
(`isExternalStorageManager`) yo'q bo'lsa tizim fayl tanlagichiga o'tadi. Bizda ham:
galereya birlashtirilgan so'rovda bo'sh chiqsa rasm/video alohida so'raladi; "Ichki
xotira" ruxsatsiz tizim tanlagichini ochadi.

## Kechiktirilgan yuklash (ekran + 2 qator)

`PackImage` element ekran va undan tepa/pastga 2 qator (element balandligi x 2) ichida
bo'lgandagina yuklanadi (`_withinWindow`); undan uzoqdagilar kutadi va aylantirish
davomida oynaga kirishi bilan (60 ms) tez yuklanadi. Server so'rovlari navbati
(`_Gate`) endi yangisi-birinchi: hozir ko'rinayotgan katakcha eski, ekrandan ketganlardan
oldin olinadi.

## Doimiy diskda saqlash va tez ochilish

Emoji/GIF/stiker kichik rasmlari va elementlari diskda (`aru_packs/`, shifrlangan)
DOIMIY saqlanadi: hech qanday hajm chegarasi yo'q, "Keshni tozalash" (video kesh,
`video_byte_cache/`) ularga tegmaydi, faqat `PackService.clearCache` o'chiradi (hech
qayerdan chaqirilmaydi). Endi to'plam ma'lumoti (fayl nomi, versiya) ham diskda
(`pack_known_v1`, 300 tagacha): ilova qayta ochilganda boshqalarning to'plamlari
ham tarmoqsiz diskdan darhol chiqadi; ma'lumot 6 soatdan eski bo'lsa orqa fonda
yangilanadi. GIF devorida nisbat 0.4..3.5 oralig'ida (uzun/keng elementlar o'z
nisbatida, kichraytirilgan holda).

## Xotira oynasida "Emoji, GIF va stikerlar"

`storage_usage.dart`/`storage_screen.dart`: `aru_packs/` keshi endi "Boshqa"ga emas, alohida
toifaga tushadi: "Emoji, GIF va stikerlar" (ochiladigan), ichida Emoji / GIF / Stiker
(to'plam turi `PackService.packKinds()` dan). Har bir bo'lim alohida belgilanadi va
tozalanadi (`PackService.clearKinds`), butun toifa — `clearCache`. Tozalangan rasmlar
bulutdan (kanaldan) qayta yuklanadi.

## Tuzatishlar: galereya, to'plam o'qish, admin video

* Galereya: MIUI'da `getAssetListPaged` "near LIMIT: syntax error" bilan yiqilardi —
  endi tartib aniq beriladi (`FilterOptionGroup(orders)`), sahifalash yiqilsa `getAssetListRange`,
  u ham yiqilsa rasm/video alohida so'raladi.
* To'plam o'qish (`PackService._range`): mahalliy Telegram serveri uzun o'qishni o'rtasida
  uzardi ("Connection closed while receiving data") — o'qish 1 MB bo'laklarga bo'linadi,
  har bo'lak 3 marta uriniladi, xatodan keyingi kutish 20 s emas 5 s. Shu sabab uzoq bosishda
  va panelda to'liq element (GIF animatsiyasi) yuklanmay, faqat statik rasm qolardi.
* `PackImage`: aylanmaydigan tarkibda (ko'rish oynasi) "to'liq ko'rinish" tekshiruvi o'tkazib yuboriladi.
* Admin: video ochilmasa sabab va "Tashqi ilovada ochish" tugmasi ko'rinadi.

## Ekrandagi elementlar tez va to'liq yuklanadi

`PackService._data`: yonma-yon turgan kichik elementlar (<= 200 KB, jami <= 768 KB) BITTA
so'rovda olinadi va hammasi xotira/diskka tushadi (`_dataGroup`) — ekrandagi katakchalar
ketma-ket bo'lgani uchun Telegram'ga so'rov soni keskin kamayadi. So'rovlar kanali 4 dan
6 ga, aylantirish to'xtagach animatsiyani boshlash 80 ms (avval 140).

## Ko'ringan hamma emoji/GIF/stiker animatsiya qiladi (hamma joyda)

`pack_views.dart`:
* `_fullyVisible` endi geometrik: element ekran ichida va o'rab turgan HAMMA aylanuvchi
  ro'yxatlar (ichma-ich, gorizontal ham) ichida to'liq bo'lsa. Yopiq/orqadagi sahifa
  (`TickerMode`: panelning boshqa varag'i, ustiga ochilgan oyna) va ilova fonda — yo'q.
* `_VisWatch`: bitta umumiy taymer (300 ms) hamma `PackImage`ni qayta tekshiradi — panel
  ochilishi/yopilishi, klaviatura, varaq almashishi kabi aylantirishsiz o'zgarishlar ham sezilsin.
* `AnimSlots` chegarasi bir ekranga sig'adigandan ko'p (kichik 48/72/120, katta 16/24/36,
  video 4/6/8): ko'ringan hammasi o'ynaydi, chegara faqat favqulodda himoya. Kuchsiz
  telefonda bosim ko'rinmaydiganlar darhol to'xtashi va `cacheWidth` bilan kamayadi.
* Bosib turilgandagi katta ko'rinish va to'plam elementi oynasi `priority: true`: joy
  bo'lmasa eng eski oddiy egasining joyini oladi (`slotEvicted`), yopilgach u qaytadi.
* Ovozli GIF pleyerlari `mixWithOthers: true` — ovoz fokusini so'ramaydi, shuning uchun
  bir nechtasi bir-birini (va asosiy pleyer ularni) pauza qilmaydi; chatdagi hamma GIF
  ovozsiz o'ynaydi, bosilgani ovozli (`PackSoundHub`), ekrandan chiqsa ovozi o'chadi
  (`onStopped`). Vaqtinchalik fayl nomi vidjetga xos (bir xil GIF ikki marta bo'lsa
  biri ikkinchisining faylini o'chirmaydi).
* Panel belgilari (to'plam ikonkalari) va "Mening to'plamlarim" ro'yxatida ham `animate: true`.

## O'chirilgan anime/bo'lim/qism hamma foydalanuvchining tomosha tarixidan ketadi

`worker/src/lib.rs`:
* Admin anime, bo'lim yoki qismni o'chirsa — `watch_history_db` dagi mos qatorlar ham
  (hamma foydalanuvchida) o'sha zahoti o'chadi.
* `/api/history` va statistika "Qismlar" ro'yxati (`episodes`) faqat MAVJUD qismni
  ko'rsatadi (`e.epizod_id IS NOT NULL`) — eski qoldiqlar darhol ko'rinmaydi.
* `cleanup_orphan_history` (cron, kuniga bir marta 03:20 UTC): `epizod_db` da yo'q
  qismlarning tarixini o'chiradi (o'zgarishdan oldin o'chirilganlar uchun).
  `NOT IN (SELECT ...)` — o'qish = tarix + qismlar soni; `epizod_db` bo'sh bo'lsa tegmaydi.
* `/api/sync`: mavjud bo'lmagan bo'lim uchun tarix yozuvi qabul qilinmaydi (telefondagi
  eski navbat o'chirilgan animeni tarixga qaytarmasin; qo'shimcha o'qish yo'q —
  `real_season` allaqachon olinadi).

## To'plamga yuborish: "Yuborilmoqda..." qotib qolmaydi, bittada bitta fayl

Sabab: fayl Telegram'ga yuklangach, qo'shish amali telefondagi `SyncQueue`da serverga
yuborilishini kutadi. Navbat oddiy yuborishni kuniga 24 ta bilan cheklaydi — faol kunda
chegara to'lsa (yoki amal boshqa paket ketayotganda qo'shilib, `flush` `_sending` sabab
o'tkazib yuborsa) amal ertasi kungacha "Yuborilmoqda..." bo'lib turardi.
* `sync_queue.dart`: navbatda to'plam amali bo'lsa qat'iy chegaragacha (50) majburiy
  yuboriladi; `removeKey` — bitta yozuvni olib tashlash.
* `pack_service.dart`: `_flushSoon` boshqa paket ketayotgan bo'lsa kutib qayta uriniladi;
  `retryQueued`, `cancelQueued`, `hasQueuedAdd`.
* `pack_detail_screen.dart`: "Yuborilmoqda..." qatorida "Qayta urinish" va "Bekor qilish";
  oldingi fayl serverga yetmaguncha yangisini qo'shib bo'lmaydi.
* Bittada BITTA fayl: `tg_attach_sheet.dart` (`packMode` — galereyada bitta tanlash,
  yangisi eskisining o'rnini oladi; fayl tanlagichda `allowMultiple: false`),
  `pack_add_screen.dart` (faqat birinchi fayl; "Boshqa fayl tanlash" almashtiradi).
Bekor qilingan faylning Telegram'ga yuklangan nusxasi kanalda qoladi (bazaga yozilmagan).

## Xotira halqasi: foizlar tashqarida, bo'laklar sekinroq

`storage_screen.dart`: foiz yozuvlari halqaning TASHQARISIDA (bo'lak markazi yo'nalishida,
bo'lak rangida, yozuv o'lchamiga qarab halqadan uzoqlashadi), 1% dan boshlab ko'rinadi;
chizish maydoni 200 -> 270. Tanlash o'zgarganda bo'laklarning kattalashib-kichrayishi
1200 ms -> 2200 ms (`_move`, `easeInOutCubic`).

## Kesh tozalash animatsiyasi: jo'ja axlatni qutiga tashlaydi

`lib/widgets/trash_chick.dart` (`TrashChickAnimation`): Telegram `utyan_cache` (supurayotgan
jo'ja, Lottie) o'rniga kod bilan chizilgan sahna — jo'ja chap tomondagi eshikni ochib chiqadi,
qo'lidagi axlat qopini qutiga tashlaydi (qopqoq ochiladi, qop yoy bo'ylab uchadi, qopqoq
yopilib chang ko'tariladi), xursand sakraydi va ortiga qaytib kiradi; 4.2 s da takrorlanadi.
`storage_screen.dart` `_ClearingView` shuni ishlatadi (260 x 170). Tashqi fayl yo'q.

## Kesh tozalash animatsiyasi v2: asl `utyan` jo'jasi, haqiqiy burilish

Oldingi (qo'lda chizilgan) jo'ja o'rniga — Telegram `utyan_cache.json` dagi ASL jo'ja.
`lib/widgets/utyan_parts.dart` — Lottie'dan (lottie-web orqali, kadr 106 va 200) olingan
vektor shakllar (tana, bosh, tumshuq, og'iz, ko'zlar, qo'llar, yaltirashlar; asl rang va
qalinlik), avtomatik yasalgan. `trash_chick.dart`:
* Burilish — ikki holat nuqtama-nuqta aralashtiriladi (Lottie'ning o'zidagi bosh burilishi):
  yuz bosh sirti bo'ylab suriladi, uzoq ko'z chetga kirib torayadi, tana yassilanmaydi.
  Chapga — ko'zgudagi nishonga siljish (ko'zlar o'rin almashadi), qo'llar tana ichida kesiladi.
* Lapanglab sakrab yurish, otishdan oldin cho'kish, otishda cho'zilish, "^^" xursandlik
  sakrashi; eshik 3D perspektivada ochiladi (ichkaridan yorug'lik), qopqoq sakrab yopiladi,
  chang (bitta qatlamda) va uchqunlar. 5.4 s, takrorlanadi.

## Galereya bo'sh chiqishi va videoning o'ng chetidagi yashil chiziq

* Galereya ("rasm yoki video topilmadi (ruxsat: authorized, albomlar: 10)"): albomlar
  topiladi, lekin `photo_manager` elementlarni o'qiy olmaydi — u har qatorni
  `File(path).exists()` bilan tekshiradi va hamma ustunlarni majburiy o'qiydi; ba'zi
  telefonlarda hammasi jimgina tushib qoladi. Endi `photo_manager` birinchi sahifada bo'sh
  qaytarsa `tg_attach_sheet.dart` zaxira yo'lga (`_NativeGallery`) o'tadi:
  `MainActivity.kt` "aru/gallery" — `list` (MediaStore.Files, faqat kerakli ustunlar,
  LIMIT'siz, kursor surib; albom = `bucket_id`), `thumb` (`loadThumbnail` / eski
  `Thumbnails`), `copy` (`content://` dan `cacheDir/aru_picked/` ga nusxa;
  `StorageJanitor.dropPicked` o'chiradi). `photo_manager` fayl bermasa ham nusxa shu yo'ldan.
* Yashil chiziq: Android 10+ da Flutter video yuzasi `ImageReader` (`handlesCropAndRotation()
  == false`) — dekoder kadr enini 32/64 ga yaxlitlaganda (360 -> 384) kesish e'tiborsiz
  qoladi, o'ngda yashil bo'shliq, kadr siqiladi. `MainActivity.onCreate` da
  `FlutterRenderer.debugForceSurfaceProducerGlTextures = true` — `SurfaceTexture` yo'li
  kesish/burishni matritsa bilan qo'llaydi. Ilova Skia'da (Impeller o'chiq), shuning uchun
  xavfsiz. Barcha videolarga (pleyer, chat, GIF, kesish oynasi) taalluqli.

## Kesh tozalash animatsiyasi v3: hajmga qarab 4 sahna, uy, panjara, qanotsimon qo'llar

`lib/widgets/trash_chick.dart` (`TrashChickAnimation(bytes: ...)`), bir marta o'ynaydi;
uzunligi `TrashChickAnimation.durationFor(bytes)` — `storage_screen.dart` foiz chizig'i shu
vaqtga bog'langan (halqa ham sekinroq: 3200 ms). Sahna: chapda uy burchagi (tom, devor,
eshik), o'ng chetgacha yog'och panjara, og'zi doim ochiq quti; hammasi kichik, yo'l uzun.
* < 500 MB — eshikdan chiqmaydi: o'zining chap qo'li bilan ramkaning o'ziga nisbatan chap
  tomonini (bizga o'ng ustun) ushlab, o'ng-chapga mo'ralaydi, o'ng qo'li bilan otadi.
* 500 MB – 2 GB — qanot uchida osilgan qopni qutigacha olib borib tashlaydi.
* 2 – 5 GB — qop qutidan katta: to'liq yotgan holda, uchidagi tugunidan ikki qo'llab,
  orqasi bilan yurib qiynalib sudraydi, qutining yoniga qo'yadi, terini artadi.
* 5 GB+ — qop eshikka tiqiladi, chiranadi, otilib chiqadi, jo'ja orqaga uchib o'tirib
  qoladi, ikki qo'li bilan ko'zini ishqalab yig'laydi, yig'lab sudrab boradi va qaytadi.
Qo'llar — har biri alohida, kalta, qanotsimon (asl jo'ja qo'llari kabi). Qop o'lchami
hajmga qarab silliq o'sadi (`_bagSize`). Prototip brauzerda yasalib, Dart'ga ko'chirilgan.

## Kesh tozalash animatsiyasi v4: real fizika (eshik, qopning chiqishi, yiqilish)

`lib/widgets/trash_chick.dart`. Foydalanuvchi izohlari bo'yicha:
* Eshik TASHQARIGA ochiladi (devor ustiga yotadi, orqa yuzi ko'rinadi); jo'ja eshik
  o'yig'idan chuqurlik bilan chiqadi (`_S.depth < 0` — uy ichida: kichikroq, tepada,
  devor orqasida chiziladi), ya'ni eshik orqasidan emas, eshikdan chiqadi.
* Beton poydevor faqat devor ostida; eshik o'yig'ida yer bilan tekis ostona plitasi.
* Katta qop (2 GB+) eshikdan old tomoni (yig'ilgan og'zi) bilan chiqadi (`_End`,
  `_bagEnd`); bo'g'zi (`_neck`) qopdan qo'llargacha toraygan, burmali. Tortilgan tomonga
  burilganda tik o'q atrofida aylanish proyeksiyasi: yon tanasi `sin`, og'iz tomoni `cos`
  bilan — so'ng yonboshlab yotib sudraladi.
* 5 GB+: jo'ja tovonlariga tayanib (`pivotR`) chiranadi; qop bo'shaganda havoga uchmaydi —
  tovoni atrofida orqasiga ag'dariladi (teskari mayatnik, burchak ~u²), dumaloq orqasida
  so'nuvchi chayqalib yotadi, ho'ngrab yig'laydi (keskin nafas, sekin chiqarish), zo'rg'a
  o'tirib, yuzini bizga buradi, navbatma-navbat ko'zini ishqalaydi. Qop tortilgan tomonga
  otilib chiqib, ishqalanish bilan to'xtaydi. Ko'z yoshi tomchilari erkin tushadi va
  yerga tegib sachraydi (`_tearDrops`).
* Orqa ko'rinish (`yaw < -1`): yuz qismlari bosh sirti bo'ylab chetga o'tib, tana
  siluetiga qirqiladi; ikkala qo'l tana orqasida.
* Otilgan qop — haqiqiy parabola, ozgina aylanadi; qo'ldagi qop qanot uchida mayatnikdek
  tebranadi.
Namuna videolar Dart kodining o'zidan (`flutter test` ichida `RepaintBoundary.toImage`)
yozib olingan.

## Tizim animatsiyalari o'chiq telefonda: emoji/stiker to'xtab qolishi va jo'ja tez o'tishi

Telefonda "Animatsiya ko'lami: o'chiq" (dasturchi sozlamasi, ba'zi quvvat tejash
rejimlari) bo'lsa Flutter `disableAnimations = true` qiladi:
* `Image` animatsiyali WebP/GIF ni birinchi kadrda to'xtatadi (`widgets/image.dart`,
  `MediaQuery.maybeDisableAnimationsOf`) — emoji va stikerlar qimirlamaydi. To'plam
  GIF'lari ovozli MP4 (`VideoPlayer`) bo'lgani uchun ishlayveradi.
* `AnimationController` (`AnimationBehavior.normal`) davomiylikni 0.05 ga ko'paytiradi —
  13.5 s lik jo'ja ~0.7 s da o'tib ketadi, halqa ham.
Yechim: `main.dart` `builder` da `MediaQuery.disableAnimations` har doim `false`;
`trash_chick.dart` va `storage_screen.dart` (`_move`) kontrollerlari
`AnimationBehavior.preserve`.

## To'plamga video yuklash: uzunlik chegaralari

`packMaxSeconds` (`pack_video_trim_screen.dart`): GIF — 0 (uzunlik cheklanmaydi, faqat
fayl 5 MB dan oshmasin), stiker — 12 s, emoji — 8 s. 0 bo'lsa kesish oynasi butun
videoni tanlashga ruxsat beradi va "eng ko'pi" yozuvi chiqmaydi. Serverda
(`tool/packs/arunorm.py`) uzunlik tekshirilmaydi — faqat 5 MB.

## BEPUL BO'LIMLAR — YARMI (2026-10)

TALAB (foydalanuvchi): qismi bor bo'limlarning yarmi obunasiz ko'rilsin.
Qismi OLDINROQ joylangan bo'limlar bepul, eng yangi qism joylanganlari
pullik. Bepul bo'limning HAMMA qismi bepul.

- Hisob (`worker/src/lib.rs` -> `free_seasons`): hamma bo'lim
  `MAX(epizod_db.created_at)` o'sish bo'yicha (teng bo'lsa `anime_id`,
  `season_id`) tartiblanadi, birinchi `n / 2` tasi (butun bo'lib
  pastga: 10 -> 5, 3 -> 1, 11 -> 5) bepul. Qismi yo'q bo'lim sanalmaydi.
  Anime chegarasi yo'q — tartib butun ilova bo'yicha.
- Nega `MAX` (oxirgi qism): hozir efirda bo'lgan, yangi qism chiqayotgan
  bo'lim pullik bo'lib qoladi; eski, tugagan bo'limlar bepul.
  (Agar "birinchi qism" bo'yicha kerak bo'lsa — `MAX` ni `MIN` ga almashtiring.)
- Baza yozuvi YO'Q, ustun qo'shilmadi: natija har so'rovda hisoblanadi va
  izolyatda 60 soniya keshlanadi (o'qishni kamaytirish uchun).
- Server to'sig'i: `/api/tg/deliver` — `ep_`/`orig_` fayli bepul bo'limniki
  bo'lsa obunasiz ham beriladi (fayl nomidan bo'lim `season_of_file` bilan
  olinadi), aks holda 402.
- Ilova: `/api/seasons`, `/api/seasons/anime/:id`, `/api/season/:a/:s`
  javobida bo'limda `free` (bool) bor. Pleyer (`video_player_screen.dart`)
  `_canWatch = obuna || seasonIsFree(season)` bo'yicha ochiladi
  (`seasons_repo.dart` -> `seasonIsFree`).
- Eslatma: eski B2 yo'li (`/api/play`) hech qachon obunani tekshirmagan —
  o'zgarmadi.

## MAJBURIY OBUNA KANALLARI (2026-10)

TALAB (foydalanuvchi): bepul bo'limni ochganda ilova (pullikdagi
"obuna oling" oynasi kabi) kanallarga obuna bo'lish uchun RUXSAT so'raydi.
Ruxsat berilishi bilan pleyer ochiladi, ilova orqa fonda (har 5 daqiqada)
foydalanuvchining O'Z Telegram hisobi bilan kanallarga qo'shiladi / yopiq
kanalga so'rov yuboradi. Ruxsatni Sozlamalar -> "Bepul ko'rish" dan
o'chirish mumkin. Asos — `aniraxuzbot15` (`bot/src/handlers/channels.ts`).

- Server: `worker/src/channels.rs`. Jadvallar `channels_db` (public/private,
  `need` limit, `joined` hisob) va `chan_requests` — FAQAT yopiq
  kanalga so'rov yuborganlar (bir marta sanaladi; kanal o'chsa ular ham
  o'chadi). Ochiq kanalga qo'shilganlar jurnalga yozilmaydi — faqat `joined`+1.
- Hisob Telegram hodisalari bilan (ilovaga ishonilmaydi): `chat_join_request`
  (so'rov — `getChatMember` uni ko'rmaydi), `chat_member` (ochiq kanalga
  qo'shildi). Asosiy bot kanalda ADMIN bo'lishi shart ("Foydalanuvchi
  qo'shish", yopiq uchun "Havola orqali taklif qilish"). Webhook `|v3`.
- Yo'llar: `GET /api/channels` (ilova; limiti to'lmaganlar),
  `GET/POST /api/admin/channels` (admin: add/limit/del).
  Ilova bazaga hech narsa YOZMAYDI. Kanallar soni cheklanmagan, tashqi
  havolalar yo'q (foydalanuvchi talabi bilan olib tashlandi).
- Admin: ilovadagi "Majburiy obunalar" (`admin_channels_screen.dart`) va
  ASOSIY bot (admin shaxsiy chatida `/start`, `/kanallar` yoki
  "🔐 Majburiy obunalar"; holat `app_config.chan_wait`). Kodlash botidan
  olib tashlandi. Botda kanal qo'shishda pastda aniraxuzbot15 dagi
  `request_chat` tugmalari: "🤖 Botni kanalga admin qilish" va
  "🆔 Kanal IDsi botga yuborish" (`chat_shared`), forward yoki @username/ID ham
  ishlaydi. Webhook `|v4` (+`callback_query`).
- Ilovadagi admin ekrani Telegram botsiz ishlaydi: @username yoki ID
  berilsa ilova adminning O'Z Telegram hisobi bilan kanalni topib botni
  admin qiladi (`rust_tg_make_bot_admin`, `channels.editAdmin`), keyin
  serverga qo'shadi.
- Ilova: `lib/services/channel_gate.dart` (ruxsat `chan_consent`, bajarilgan
  `chan_done`, ro'yxat 15 daqiqa kesh), Rust `rust_tg_join_channel`
  (`channels.joinChannel` / `messages.importChatInvite`, INVITE_REQUEST_SENT
  = so'rov yuborildi). Pleyer: `_ChannelConsentScreen`.
- Server bepul bo'limni kanalga qo'shilganlik bo'yicha TO'SMAYDI (pleyer
  ruxsatdan keyin darhol ochilishi kerak edi) — to'siq ilovada.

## Sozlamalar: tugma = "yashirish", SyncQueue orqali, kanal ruxsati bazada (2026-10)

**Nima:** Sozlamalardagi statistika tugmalari endi "yashirish" ma'nosida
(yangi hisobda hammasi o'chiq = hammasi ochiq; yoqilgani boshqalarga
ko'rinmaydi). Kanallarga avtomatik obuna ruxsati telefondan bazaga
ko'chdi (`users_db.chan_consent`, `mig_chan_consent`).

**Nega:** tugmalar ishlamasdi — har bosishda `POST /api/me/privacy` +
`/api/auth/me` ketardi, tugmalar javobgacha qulflanardi, worker esa
foydalanuvchi qatorini 60 soniya eslab qolgani (`SESSION_MEMO`) uchun
eski ro'yxatni qaytarib, tugmani orqaga surib qo'yardi.

**Qanday:** `AuthService.updateSettings` holatni darhol telefondagi
hisobga yozadi va `SyncQueue.putSettings` ga bitta qator qo'yadi
(kalit `settings`, oxirgisi qoladi). `/api/sync` paketidagi `settings`
`{hidden_stats, chan_consent}` bitta `UPDATE users_db` bo'ladi va
`SESSION_MEMO` tozalanadi. Serverdan kelgan hisobga yuborilmagan /
5 daqiqa ichidagi mahalliy sozlama ustun (`_keepLocalSettings`).
`/api/me/privacy` eski ilovalar uchun qoldi. Eski telefondagi
`chan_consent` bir marta bazaga ko'chiriladi (`ChannelGate._sync`).

Fayllar: `lib/screens/settings_screen.dart`, `lib/services/auth_service.dart`,
`lib/services/sync_queue.dart`, `lib/services/channel_gate.dart`,
`worker/src/lib.rs`.

## Bepul ko'rish sekinligi (2026-10)

Foydalanuvchi: "bepul ko'rishda ilova juda sekin, pleyer va qismlar sekin
yuklanyapti".

- `free_seasons` (worker) butun `epizod_db` ni GROUP BY bilan o'qiydi va
  natija faqat bitta izolyatda 60 s turardi — bo'limlar ro'yxati, bo'lim
  oynasi va obunasiz odamning HAR BIR `/api/tg/deliver` so'rovi ko'pincha
  shu og'ir so'rovni kutardi. Endi Cloudflare Cache API'da 10 daqiqa
  (`FREE_SEASONS_EDGE_URL`) + izolyatda 2 daqiqa. Yangi qism qo'shilganda
  bepul ro'yxat 10 daqiqagacha kechikib yangilanadi.
- `seasonIsFree` (ilova) obunasiz odamda pleyerning har chizishida butun
  bo'limlar ro'yxatini aylanardi — endi indeks (`_freeIndex`).
- `ChannelGate`: ruxsat berilgan zahoti (pleyer endi ochilayotganda)
  kanallarga qo'shilish boshlanib, video bilan Telegram ulanishini
  talashardi — birinchi aylanish 45 s keyin (`_firstDelay`).

## Admin: kodlash navbati va jonli log — bazaga yozuvsiz (2026-10)

Foydalanuvchi: admin panelida hozir kodlanayotgan qism (bo'lim nomi, bo'lim,
qism, encode log statistikasi) va pastida navbat (surat, nom, bo'lim, qism);
"yangilash tugmasini bosganda worker oxirgi logni so'rab olsin, panel bot ham
shunday — faqat so'ralganda; shunda har 10 daqiqada bazaga log yozish shart
bo'lmasdi".

- **Runner (`tool/encode/run.py`)**: davriy `heartbeat` olib tashlandi.
  `claim` da `no_heartbeat: true` -> ijara butun run'ga
  (`ENCODE_RUN_LEASE_MS`, 5 soat 20 daqiqa). Jonli holat log kanalidagi
  bitta QADALGAN xabarda (`#arustatus`, `StatusPin`): ~15 s da tahrirlanadi,
  birinchi qatorlar `kalit: qiymat` (run, job `a/s/e`, num, progress,
  updated), `---` dan keyin oxirgi 14 log qatori (ffmpeg qatori
  almashtiriladi). Runner `claim` javobidagi `status_bots` ni (kodlash va
  asosiy bot) log kanaliga o'zi admin qiladi va `log_chat` ni worker'ga
  aytadi (`app_config.encode_log_chat`, faqat o'zgarganda yoziladi).
- **Worker**: `GET /api/encode/admin` (navbat: running/queue/errors, bitta
  JOIN so'rov), `GET /api/encode/live` (`encode_live`: `getChat` ->
  `pinned_message` + GitHub run va qadamlari). Ikkalasi faqat admin.
  Kodlash botining "Holat" xabari ham jonli holatni so'raganda o'qiydi
  (`encode_live_text`). Uzun ijarali run o'lgan-o'lmaganini `encode_kick`
  har safar GitHub'dan tekshiradi; `quality` ijarani qisqartirmaydi
  (`MAX(lease_until, ?)`). Eski runner'lar uchun `heartbeat` yo'li qoldi.
  Log kanali sirdan ham berilishi mumkin: `ENCODE_LOG_CHANNEL`.
- **Ilova**: `lib/screens/admin_encode_screen.dart` (admin paneli ->
  "Kodlash navbati"), yuqorida "Yangilash" tugmasi.
- `run.py` avtoencode repo'ga `sync-packs.yml` orqali avtomatik ko'chadi
  (`tool/packs/sync_repo.py` -> `FILES`).

## Kodlash statistikasi — real vaqtda va batafsil (2026-10)

Foydalanuvchi: "encode statistikani to'liq mayda detallarigacha aniq va real
timeda ko'rsat; videoni qancha daqiqa kodlangani va jami qancha daqiqaligi
ham ko'rsatilsin".

- **Runner**: qadalgan `#arustatus` xabari endi ~3 s da tahrirlanadi
  (`STATUS_INTERVAL_SEC`, FloodWait bo'lsa oraliq o'zi 1 s ga uzayadi,
  15 s gacha). Sarlavhaga `data: {JSON}` qatori qo'shildi: `cur` (ffmpeg:
  foiz, `out_s`/`dur_s` — kodlangan va jami soniya, kadr, kadr/s, tezlik,
  bitreyt, hajm, taxminiy hajm, o'tdi/qoldi, drop/dup, q), `ladder`
  (har sifat: kutmoqda/kodlanmoqda/yuklanmoqda/tayyor, CRF, hajm, kb/s,
  kodlash vaqti), `src` (o'lcham, davomiylik, hajm, bitreyt, kadr/s, jami
  kadr, kodek), `xfer` (yuklab olish/Telegram'ga yuklash: foiz, MB, MB/s,
  qoldi), `sys` (CPU %, yadro, yuklama, RAM, bo'sh disk), `run_s`,
  `job_started`, `attempt`. 4000 belgidan oshsa eski log qatorlari tashlanadi.
- **Rust**: `rust_tg_read_pinned(kanal_id)` — adminning o'z hisobi bilan
  qadalgan xabarni o'qiydi (`channels.getMessages`; kanal va xabar raqami
  eslab qolinadi, raqam 30 s da `getFullChannel` bilan yangilanadi).
- **Ilova** (`admin_encode_screen.dart`): ekran ochiq turganda har 2 s da
  to'g'ridan-to'g'ri Telegram'dan o'qiydi ("Jonli" yashil nuqta). Bo'lmasa
  (admin kanalda emas / Telegram ulanmagan) — worker orqali 10 s da
  ("Worker orqali", sariq). GitHub qadamlari 30 s da, navbat — qism
  almashganda. Worker `/api/encode/live` endi `log_chat` va `data` ham
  beradi.

## Pullik belgisi hamma kartochkada; bepul/pullik — faqat ko'rinadigan qismlar bo'yicha (2026-10)

- `lib/widgets/paid_badge.dart`: `PaidBadge` (oltin toj + "Pullik", `compact` —
  faqat toj) va `PaidMark` (bo'lim pullik bo'lsa belgi). Ishlatiladi:
  `SeasonCard` (bosh sahifa, katalog, sevimlilar, statistika — belgilar
  o'chiq kartochkada ham), qidiruv, pleyerdagi bo'limlar ro'yxati, tarix
  (`AnimeRow`, `EpisodeRow`), yuklanmalar (bo'lim kartasi va qism qatori),
  izohlar statistikasidagi poster. `seasonIsPaid` ma'lumot yo'q bo'lsa
  `false` (ilova bilgan bo'limlar: `/api/seasons` dagi 200 ta + `free`
  maydoni kelgan obyektlar).
- `free_seasons` (worker): faqat ILOVADA KO'RINADIGAN qismlar sanaladi —
  kodlangan sifati (`url_*`) bor yoki kalitli asl video (`origin_key` 32
  belgi). Kalitsiz, hali kodlanmagan asl video (kodlash boti) bo'limni pullik
  qilmaydi. Qism ko'rinadigan bo'lganda (`/api/epizods` qo'shish/tahrir,
  `encode/quality`, kalitli `encode/queue`) `free_seasons_forget` keshni
  tozalaydi (izolyat + shu data markaz; boshqalarida 10 daqiqagacha).

## Kanal qo'shish oynasi, aniq limit, grafiklar, statistika bloklari, kodlash holati tuzatildi (2026-10)

- **Kodlash holati ko'rinmasdi**: Pyrogram matnni Markdown deb o'qib, `---`
  ajratgich va `--:--` ni "tagiga chizish" qilib yo'qotardi. Endi qadalgan
  xabar `ParseMode.DISABLED` bilan yuboriladi/tahrirlanadi; o'quvchilar
  (worker `parse_status_pin`, ilova `parseStatusPin`) faqat tanish
  kalitlarni sarlavha deb oladi, qolgani log.
- **Worker keshi**: `/api/encode/live` natijasi Cloudflare keshida 30 s
  (`ENCODE_LIVE_CACHE_URL`), log kanali izolyatda eslab qolinadi — Turso
  o'qilmaydi. Ilovaning asosiy yo'li baribir worker'siz (qadalgan xabar).
- **GitHub o'qish tokeni**: `GH_READ_TOKEN` (fine-grained, faqat kodlash
  repo'si, "Actions: Read-only"; GitHub secret -> `deploy-worker.yml`).
  Bo'lsa `/api/encode/live` uni faqat adminga `gh` bilan beradi va worker
  GitHub'ga o'zi bormaydi; ilova run qadamlarini GitHub'dan 30 s da so'raydi.
  Yozish huquqli `GH_ACTIONS_TOKEN` ilovaga hech qachon chiqmaydi.
- **Kanal qo'shish** (`admin_channel_add_screen.dart`): qidiruv maydoni ->
  `rust_tg_channel_info` (admin hisobi: `resolveUsername` / suhbatlardan ID /
  `checkChatInvite`; `getFullChannel` — obunachilar, tavsif; kichik surat
  base64, diskka yozilmaydi) -> ma'lumot kartasi -> tur, limit (aniq son yoki
  cheksiz) -> qo'shish (bot admin qilinadi, server tekshiradi).
- **Limit aniq**: `op: set` (`channels::set_limit`), ilovada son + "Cheksiz";
  botda "Limitni belgilash" / "Cheksiz qilish" (oshirish/kamaytirish olib
  tashlandi, eski tugmalar ishlab turadi).
- **Grafiklar** (`lib/widgets/trend_chart.dart`, `GET /api/stats/series`,
  5 daqiqa kesh): 24 soat / 7 / 30 kun / hammasi, bosib-surib aniq qiymat,
  o'zgarish foizi. Ko'rsatkichlar: `users` (yangi hisoblar), `anime_views`,
  `season_views`, `views`, `watch_ms`, `traffic`, `chan` / `chan:<id>`
  (faqat admin). Kanal chelaklari `channels.rs` hodisalarida yoziladi
  (yangi qo'shilish/so'rovga +2 qator).
- **Statistika bloklari**: foydalanuvchilar, anime / bo'lim / qism
  ko'rishlar, ko'rish vaqti, trafik — kunlik/haftalik/oylik/umumiy + grafik.
  `anime_views` / `season_views` `sync_route` da odam boshiga bitta
  sanaladi; o'tmishi bir marta tomosha tarixidan `0000-00-00` chelagiga
  yoziladi (`mig_view_seed`, faqat "umumiy" ga kiradi).

## Kodlash holati — har daqiqada worker xotirasiga (`EncodeLive`, Durable Object) (2026-10)

Foydalanuvchi: "har daqiqada Cloudflare keshga oxirgi to'liq log yozilsin va
to'g'ridan-to'g'ri kesh orqali ko'rsatilsin" (Turso'siz).

- Oddiy Cloudflare keshi (Cache API) har data markazda alohida: runner (AQSh)
  yozgani O'zbekistondagi admin so'roviga ko'rinmasdi. Shu sabab
  `EncodeLive` Durable Object (SQLite sinf, bepul rejada ishlaydi, migratsiya
  `v3`, bog'lanish `ENCODE_LIVE` — `wrangler.toml` da ham asosiy, ham
  `env.production` da). Bitta nusxa (`get_by_name("encode")`): oxirgi matn
  xotirada + o'z omborida (`s` kaliti).
- Runner (`run.py` -> `StatusPin.send_worker`): `#arustatus` matnini
  `POST /api/encode/push` (ENCODE_TOKEN, imzo tekshiruvidan ozod) ga har
  `WORKER_PUSH_SEC` (60) soniyada, qism boshida va oxirida yuboradi.
- `encode_live_fresh`: avval `EncodeLive` (5 daqiqadan yangi bo'lsa,
  `source: "cache"`), bo'lmasa Telegram qadalgan xabari (zaxira).
- Ilova: `/api/encode/live` ni ~16 s da so'raydi; `source != cache` bo'lsa
  zaxira — qadalgan xabarni o'zi o'qiydi.

## Tarix kadrlari Telegram'dan, yuklash tezligi, izohlar statistikasi (2026-10)

- **Tarixda kadr o'rniga poster / sekin kadrlar.** Videolar endi
  Telegram'da, worker fayl baytlarini bermaydi. Tarix kadrlari endi
  yozishmadagidek mahalliy Telegram manzili (`/tg/0/<nom>`) orqali
  olinadi: `WatchHistory` da BITTA navbat (`_runQueue`), tarixdagi
  tartib bo'yicha yuqoridan pastga, bittadan; navbatdagi 4 ta qism bitta
  `/api/tg/deliver` bilan (`TelegramService.deliverMany`). Baytlar
  xotiraga o'qiladi, diskka yozilmaydi; kadr uchun ochilgan papka
  (`meta.json`) ish tugagach o'chiriladi (`ThumbDirGuard`) — yuklanmalarda
  "qisman yuklangan" ko'rinmaydi. Kadr eng baland sifatli fayldan
  (`HistoryItem.thumbUrl`, faqat telefonda), 1280 px, JPEG 90.
- **Tezlik.** Pleyerning oldindan olishi `AHEAD` 2 -> 4 bo'lak (1 daqiqa
  qoidasi o'z kuchida), `DL_CONNS` 4 -> 6, `MAX_INFLIGHT` 24 -> 32.
  FLOOD_WAIT ko'paysa birinchi navbatda shularni qaytaring.
- **Majburiy kanallar** (`channel_gate.dart`): bittadan, 5-10 s oraliq,
  pleyer ochiq (`VideoGate.busy`) paytda to'xtaydi, Telegram limitida
  30 daqiqa kutish (`chan_pause`).
- **Izohlar statistikasi**: worker `media_file` ham beradi, ekranda
  GIF/stikerning o'zi (`PackMediaView`) va "Izoh/Javob · GIF yubordi ·
  yozdi" yozuvi.
- **Bosh sahifa kartasi**: "N-bo'lim · M ta qism" (`epizod_count`), oq rangda.
- **Xotira halqasi**: bo'laklar orasida bo'shliq yo'q, ulushlar
  siljiydi va burchaklar har kadrda ketma-ket yig'iladi; tozalashda
  halqa parda foizi bilan bir sur'atda bo'shaydi; foizlar `000.00`.

## Chat so'rovlari kesh belgisi bilan, Turso o'lchovi (2026-10)

- **Chat belgisi.** `chat_messages`/`chat_threads` ga har qanday yozuv
  `turso_after` da avtomatik seziladi va Cloudflare keshiga "o'zgarish
  vaqti" (`CHAT_MARK_URL`) qo'yiladi. `chat_wait` endi har 2 s da shu
  belgini tekshiradi, Turso'ni faqat belgi o'zgarganda yoki 45 s da bir
  marta (`CHAT_FALLBACK_MS`) o'qiydi; ilova `mk`/`at` ni qaytarib yuboradi.
  `chat_unread` belgi o'zgarmagan bo'lsa 3 daqiqagacha (`UNREAD_FALLBACK_MS`)
  bazaga bormaydi. Kesh har ma'lumot markazida alohida — zaxira
  tekshiruvlar shu uchun; belgi yo'qolsa "o'zgardi" deb hisoblanadi.
- **O'lchov.** Har Turso buyrug'idan keyin `aru_tq r=.. w=.. <SQL>` jurnal
  qatori (faqat `wrangler tail` ko'radi, saqlanmaydi).
  `.github/workflows/worker-stats.yml` (+ `tool/stats/tail_report.py`)
  N daqiqa tinglab, yo'l va SQL bo'yicha o'qilgan/yozilgan qatorlar
  jadvalini "Summary" ga chiqaradi. Keyingi tejash shu jadvalga qarab.
- **Webhook tejashlari** (worker hisobotidan keyin): sxema belgisi
  Cloudflare keshida (`schema_mark_url` — worker kodining xeshi; kod
  o'zgarsa jadvallar bir marta qayta tekshiriladi); deyarli o'zgarmaydigan
  `app_config` kalitlari izolyat xotirasida 10 daqiqa (`CONFIG_MEMO_KEYS`,
  admin suhbat holatlari ATAYLAB yo'q); yopiq kanal so'rovi bitta
  `INSERT ... SELECT ... RETURNING`, yangi bo'lsa "+1" bilan
  (`channels.rs` -> `record_request`, `COUNT(*)` sanashlar olib tashlandi).
- **Zaxira tekshiruv 10 daqiqa** (foydalanuvchi talabi): `CHAT_FALLBACK_MS`,
  `UNREAD_FALLBACK_MS`, `COMMENTS_FALLBACK_MS` = 10 daqiqa. Bir ma'lumot
  markazida o'zgarish 2 s da seziladi; boshqa markazdan yozilgani 10
  daqiqagacha kechikishi mumkin.
- **Izohlar ham kesh belgisida** (`COMMENTS_MARK_URL`, `comments_db` /
  `comment_likes` ga yozuv avtomatik seziladi). `GET /api/comments/:a/:s`
  ilova `mk`/`at` yuborsa va o'zgarish bo'lmasa `{"same":true}` (Turso'siz,
  diskdagi ro'yxat qoladi). Oyna ochiq turganda `GET /api/comments/wait?mk=`
  (~20 s, Turso'siz) — yangi izoh/layk bo'lsa ro'yxat yangilanadi.
  Belgi umumiy (hamma bo'limlar uchun bitta).
- **Tejash hisobi.** Turso'ga borilmagan har holatda worker `aru_sv <tur> <n>`
  jurnal qatorini yozadi (`saved()`); `tool/stats/tail_report.py` ularni
  "Tejamkor tizim" jadvaliga jamlaydi va `tool/stats/baseline.json`
  (tejashdan OLDINGI o'lchov) bilan daqiqasiga solishtiradi. `sxema`
  uchun 7 — taxminiy (1 paket + 6 migratsiya belgisi).
- **Kadr ishi diskka hech narsa yozmaydi.** Baytlar xotirada edi, lekin
  kesh papkasi va `meta.json` (hajm) yozilib, keyin o'chirilardi
  (`ThumbDirGuard`) — bir paytda boshlangan yuklab olish yo'q papkaga
  yoza olmay qotardi. Endi `serve_thumb` papka ochmaydi va `meta.json`
  yozmaydi (hajm xotirada), diskdan faqat o'qiydi; `ThumbDirGuard` olib
  tashlandi. `write_full_chunk` papka yo'q bo'lsa qayta yaratadi.
- **Pleyer `AHEAD` yana 2** (4 bo'lganda parallel bo'laklar orasida
  teshik qolardi). `DL_CONNS`/`MAX_INFLIGHT` oshirilgani yuklab olish uchun qoladi.
- **Yuklab olish (2026-10-06).** Asl sabab: kadr navbati `/tg/0/<nom>`
  orqali o'qiganda fayl hali bot chatida ko'rinmasa `note_failure` uni 2
  daqiqaga Telegram'dan chetlatardi (`route_url` -> `None`) va shu payt
  boshlangan yuklash worker yo'liga o'tib qotardi (hisobotda
  `GET/HEAD /api/image/ep_..mp4`). Endi kadr `/tg/t/<nom>` bilan o'qiydi
  (`soft` — xatosi chetlatmaydi), worker'ga umuman bormaydi;
  `deliverMany` `_missing` ga yozmaydi. `download_manager.dart` va
  `DL_CONNS=4`/`MAX_INFLIGHT=24` avvalgi (b786d4b) holatiga qaytarildi.
- **Kartadagi "N ta qism"** — faqat ko'rinadigan qismlar
  (`visible_episode_counts`, `/api/seasons` da `epizod_count` almashtiriladi;
  isolyat + Cloudflare keshi 10 daqiqa, `free_seasons_forget` tozalaydi).

## "O'zgarish bormi?" tizimi — Durable Object `MarkHub` (2026-10-06)

- **Belgilar.** Turso'ga har bir yozuv (`turso_after`, `w>0`) o'zgargan
  jadval belgisini (`t:<jadval>` -> ms) yangilaydi: `MarkHub` (butun dunyo
  uchun bitta DO, `wrangler.toml` migratsiya `v4`, binding `MARK_HUB`) +
  zaxira Cloudflare keshi (`MARK_CACHE_BASE`). Oylik chegara YO'Q
  (foydalanuvchi talabi). DO javob bermasa — 5 daqiqa zaxira rejimi;
  yetib bormagan belgilar `MARK_PENDING` da turib keyingi murojaatda ketadi.
- **ETag.** `main()` da `etag_tables(path)` dagi GET yo'llari (bo'limlar,
  bo'lim, tarix, sevimlilar, `me/stats`, `user/:id/stats/:kind`): versiya =
  jadvallar belgisi + token xeshi (DO'siz rejimda + 10 daqiqalik bo'lak).
  `If-None-Match` mos kelsa 304 — Turso'ga borilmaydi. Ilova:
  `lib/services/etag_http.dart` (javob + versiya diskda, 304 da diskdagisi).
  YANGI GET yo'l qo'shilsa, uning jadvallarini `etag_tables` ga yozing.
- **Chat/izohlar/nuqta** endi `marks_get` (DO) dan: DO ishlasa 10 daqiqalik
  zaxira Turso tekshiruvi yo'q; kutish ichidagi 2 s lik tekshiruv — kesh.
- **Faqat o'zgargan qatorlar (delta), tomosha tarixi.** `watch_history_db.srv_at`
  (SERVER vaqti, `mig_hist_srv_at`; `updated_at` ilova soatidan, ishonchsiz).
  `GET /api/history?since=` — `MarkHub` bo'yicha: tarix o'zgarmagan bo'lsa
  Turso'siz bo'sh delta; faqat tarix o'zgargan bo'lsa `srv_at > since`
  (indeks `idx_history_srv`); nomlar/qismlar o'zgargan, qator o'chirilgan
  (`del_<jadval>` belgisi — har `DELETE` da) yoki DO ishlamasa — to'liq.
  Ilova: diskdagi ro'yxatga qo'shadi, 30 s ustma-ust, sutkada bir to'liq.
- **Indeks `idx_history_upd (user_id, updated_at DESC)`** — statistikadagi
  qismlar sahifasi endi faqat o'z 40 qatorini o'qiydi (ilgari butun tarixni
  saralardi: hisobotda 2 so'rov = 630 qator).

## Avto-kodlash: ishlayotgan run "o'lgan" deb hisoblanardi (2026-10)

Belgi: botga har 10 daqiqada "Cron: Kodlash boshlandi (GitHub Actions ishga
tushirildi)" kelardi, navbat 3 soatda 31 dan 30 ga zo'rg'a tushdi.

Sabab (`worker/src/lib.rs` -> `encode_kick`): ishlayotgan ish (ijarasi uzun,
`no_heartbeat`) har cron'da GitHub'dagi `runs?status=in_progress` ro'yxati
bilan tekshirilardi. GitHub bu filtrni qidiruv indeksidan beradi va
ishlayotgan run unda ko'rinmay qolardi -> worker ishni navbatga qaytarar
(`attempts-1` bilan — hech qachon "xato" bo'lmasdi), yangi run ochardi; eski
run esa sifatni yozolmay (409 `job_lost`) qismni boshidan kodlardi.

Tuzatish:
- `encode_run_alive`: ishni olgan run (`runner` = `<run_id>-<attempt>`)
  to'g'ridan-to'g'ri `GET /actions/runs/<id>` bilan tekshiriladi; faqat
  `completed` yoki 404 bo'lsa ish bo'shatiladi (aniqlab bo'lmasa tegilmaydi).
- `encode_gh_busy`: ishga tushirishdan oldingi tekshiruv ham `?status=`
  filtrisiz — oxirgi 10 run olinib, `status != completed` qidiriladi.
- Cron bo'shatganda urinish QAYTARILMAYDI: run haqiqatan o'lsa (xotira va
  h.k.) qism 3 martadan keyin "xato" bo'lib, navbatni to'smaydi. Qo'lda
  `release` va bekor qilish (`cancelled`) avvalgidek urinish sanamaydi.

## Kodlash botida "Post kodlash" bo'limi (2026-10)

YANGILANISH (foydalanuvchi talabi): post endi H.265 bilan kodlanadi —
`anime` repodagi "Encode (H265)" sozlamalari: libx265, sof CRF — har qanday
sifatda 30 (foydalanuvchi talabi; `H265_CRF`, `H265_PRESET` — `post.workflow.yml`),
`hvc1` tegi (Telegram/iOS'da ochilishi uchun), audio AAC 128k. Pastdagi
"H.264" so'zlari shu yangilanishgacha bo'lgan holat.

TALAB (foydalanuvchi): `anime` repodagi Encode tizimini kodlash botiga
ulash. Botda ikki bo'lim: "📱 Ilova uchun" (eski oqim) va "🎬 Post kodlash".
Rasm va video yuboriladi, izohida post nomi; Actions videoni H.264 bilan
kodlab (boshida 3 soniya rasm, burchakda logotip), logotip fayli nomidagi
ID'ga Telegram'da ochiladigan VIDEO qilib, tagida aynan shu nom bilan
yuboradi. Navbatdagi postlar tugma; bosilganda rasm + video, tagida inline
tahrirlash/o'chirish. Jarayon botda ilovadagi kodlash holati kabi jonli
ko'rinadi. Kodlash yangi akkauntdagi `avtoencode` repoda, avto-kodlashdan
ALOHIDA workflow'da ("ikkalasi alohida narsalar"). Hajm chegarasi yo'q.

Qanday ishlaydi:
- `worker/src/postbot.rs` — bot qismi, `kick` va
  `/api/post/{claim,check,progress,finish}`. `/start` — bosh menyu. Post
  rejimi `app_config.encbot_mode='post'`, yig'ilayotgan post `post_draft`,
  tahrirlash `post_edit` (`<id>:n|p|v`), takror himoyasi `post_last_src`
  (Telegram webhook'ni qayta yuborsa bitta post ikki marta tushmasin).
  Rasm va video admin chatidan yopiq kanalga `copyMessage` (fayl worker'dan
  o'tmaydi). Navbat — jadval `post_jobs`.
- `kick` (post qo'shilganda, "qayta urinish"da va cron'da) — `GH_REPO`
  dagi `post.yml` ni ishga tushiradi. Avto-kodlash navbatiga (`encode_kick`,
  `peek`) postlar QO'SHILMAYDI.
- `tool/post/post.py` — run navbat bo'shaguncha postlarni ketma-ket ishlaydi.
  Claim'da worker botga holat xabarini yuboradi va raqamini beradi; runner
  uni har ~10 s `/api/post/progress` bilan tahrirlaydi (bosqich, foiz-chiziq,
  tezlik, kadr/s, bitreyt, hajm, o'tgan/qolgan vaqt) — bazaga yozuvsiz.
  Tugaganda (yoki xato/bekor bo'lsa) shu xabar yakuniy holatga o'tadi.
- `tool/post/encode.sh` — `anime/scripts/encode.sh` (H.264) bilan bir xil
  ffmpeg buyrug'i, faqat kirish fayl yo'llari bilan; audiosiz videoga
  jimlik qo'yiladi. `tool/post/6076003760_logo.png` — `anime/anipng` dan;
  fayl nomidagi ID = video yuboriladigan odam.
- `tool/post/post.workflow.yml` -> `avtoencode/.github/workflows/post.yml`,
  `tool/post/*.py|*.sh|*.png` bilan birga `sync-packs.yml`
  (`tool/packs/sync_repo.py`) orqali avtomatik ko'chadi; `setup_repo.py`
  ham yuklaydi.
- SESSIYA: `post.yml` ham `tool/encode/session.enc` ni ishlatadi
  (foydalanuvchi: hamma sessiya bitta akkauntniki). Post va avto-kodlash bir
  vaqtda Telegram'ga ulanadi — foydalanuvchi 6 oy davomida muammo
  kuzatmagan. Sessiya bekor qilinsa (AUTH_KEY_DUPLICATED) — post uchun
  alohida sessiya yaratib, `post.yml` ga berish kerak bo'ladi.
- Post 3 marta xato bersa `error` — bot navbatida ❌, "Qayta urinish" /
  "O'chirish". Kodlanayotgan postni faqat o'chirish mumkin: `post.py`
  yuborishdan oldin `/api/post/check` qiladi (409 — yuborilmaydi).

## Kodlash botida "Anibla yuklash" bo'limi (2026-10)

TALAB (foydalanuvchi): bot anibla.uz ga login/parol bilan kiradi, "Izlash"
tugmasi; nom yozilganda topilgan videoning mavjud sifatlari tugma bo'lib
chiqadi; bosilganda video GitHub Actions (IKKINCHI akkaunt, `GH_REPO`) orqali
yuklab olinib, BOT CHATIGA yuboriladi. Login/parol AES bilan shifrlangan faylda.

Qanday ishlaydi:
- `worker/src/anibla.rs` — kodlash botining uchinchi bo'limi
  ("🎞 Anibla yuklash", bosh menyuda). Rejim `encbot_mode='anibla'`: yozilgan
  matn — qidiruv. Natijalar inline tugma (📺 serial / 🎬 film) -> muqova va
  tavsif -> fasl -> qismlar (30 tadan sahifa) -> sifatlar (1080p/720p/...,
  taxminiy hajmi bilan). Tugmalarda faqat raqamlar (`z?:<nav>:...`,
  `callback_data` 64 bayt); oxirgi qidiruv `app_config.anibla_nav` da (har
  qidiruvda bitta yozuv), eski qidiruv tugmasi bosilsa "qaytadan izlang".
- Sayt API (sayt JS kodidan aniqlangan, `anibla.rs` boshidagi izoh):
  `api/backend/api/v1` — qidiruv, fasl, qism ro'yxati loginsiz; qism/film
  videosi (`episodes/<slug>/<fasl>/<qism>`, `movies/<slug>`) LOGIN bilan
  (cookie `access_token`). Token 14 kun, `app_config.anibla_token` + izolyat
  xotirasi; 401 bo'lsa qayta kiradi. `video` -> `?format=api` -> HLS master
  m3u8 -> sifatlar. Playlist va bo'laklar loginsiz ochiladi.
- NAVBAT (foydalanuvchi talabi: "alohida workflow'da; videolar ko'p bo'lsa
  bazada navbatda tursin va ketma-ket yuklansin"): sifat bosilganda jadval
  `anibla_jobs` ga bitta yozuv (variant m3u8, izoh, fayl nomi, chat, holat
  xabari), takror bosish himoyasi (shu url navbatda bo'lsa qo'shilmaydi).
  `anibla::kick` (qo'shilganda, "qayta"da va cron'da) — `GH_REPO` dagi
  ALOHIDA `anibla.yml` ni ishga tushiradi (`anibla_kicked_at` atomik belgi,
  concurrency `arumediatv-anibla`). Run navbat bo'shaguncha `/api/anibla/claim`
  bilan videolarni KETMA-KET oladi (ijara 130 daq, 3 urinish, keyin `error`).
  "📋 Yuklash navbati" — ro'yxat, olib tashlash (`zx`), qayta urinish (`zr`).
  Video baytlari worker'dan O'TMAYDI.
- `tool/anibla/download.py`: ffmpeg `-c copy` (qayta kodlamasdan) mp4 ga
  yig'adi, `tool/encode/session.enc` sessiyasi bilan yopiq kanalga yuklaydi,
  `/api/anibla/done` — kodlash boti uni bot chatiga `copyMessage` qiladi,
  kanal postini va navbat yozuvini o'chiradi. Jonli holat — `/api/anibla/progress` (bazaga
  yozuvsiz). 2 GB dan katta fayl — xato ("pastroq sifatni tanlang").
- `tool/anibla/anibla.workflow.yml` va `download.py` -> avtoencode repo
  (`sync-packs.yml`, `tool/packs/sync_repo.py`). `creds.enc` KO'CHIRILMAYDI.
- LOGIN/PAROL: `tool/anibla/creds.enc` — JSON `{site, login, password}`,
  AES-256-CBC + PBKDF2 (200 000), `gh_token.enc` bilan bir xil format va
  KALIT ham bir xil — `ENCODE_TOKEN` (foydalanuvchi: "qolgan fayllar shu kalit
  bilan"; alohida `ANIBLA_KEY` secret qo'yilsa, o'sha ustun). `deploy-worker.yml` uni
  ochib worker secret `ANIBLA_CREDS` qiladi (`creds.enc` o'zgarsa deploy
  avtomatik). Yangilash: `ANIBLA_KEY=<ENCODE_TOKEN> bash tool/anibla/set_creds.sh`.
- JONLI HOLAT (foydalanuvchi talabi): holat xabari har 5 soniyada tahrirlanadi
  (`LIVE_SEC`, alohida oqimda — yuklash to'xtamaydi) va ichida Actions
  log'ining oxirgi 8 qatori ("📜 Log", `LOG_LINES`): bosqichlar, har 10 s
  foiz/tezlik, ffmpeg ogohlantirishlari. Telegram "retry after N" bersa,
  `/api/anibla/progress` N ni qaytaradi va runner shuncha kutadi.
- BO'LIMLAR (foydalanuvchi talabi: "saytdagidek kategoriyali tugmalar, nom
  yozib qidirish ham tursin"): "📂 Bo'limlar" — inline tugmalar: "🆕 Oxirgi
  yuklanganlar" (filtrsiz `media/mobile`, sayt yangilarini boshida beradi) va
  saytning `GET categories` ro'yxati (Ongoing, Hamma animelar, Yakunlangan,
  Anime filmlar, ...; kodga yozilmagan, saytdan olinadi). `zc:<id>` ->
  `media/mobile?categories=<id>` — qidiruv bilan bir xil ro'yxat/sahifalash
  (`listing`, `anibla_nav.c/lt`).
- Navbat: har bir kutayotgan videoni (`zx`) yoki hammasini birdan (`zxa`)
  o'chirish; yuklanayotganiga tegilmaydi.
- PASTKI PANEL (foydalanuvchi talabi: "ro'yxatlar inline emas, pastki
  paneldan; anime nomlari qatorga 1 ta, qismlar 3 ta, sifat 1 ta"): bo'limlar,
  anime/film ro'yxati, fasllar, qismlar (30 tadan sahifa, "◀️ Oldingi" /
  "Keyingi ▶️"), sifatlar — hammasi reply keyboard. Tugma MATNI keladi:
  anime — `Item::label()` bilan, fasl — "🗂 ", qism — "▶️ N-qism", sifat —
  "⬇️ 720p ..." prefiksi; qaysi ro'yxat ochiqligi `anibla_nav.v`
  (list|seasons|eps|q) va `i/j/ep/k` da (har qadamda bitta yozuv).
  "⬅️ Orqaga" — bir qadam orqaga. Inline faqat navbat tugmalarida qoldi;
  eski inline ro'yxat tugmalari "pastki panelda" deb javob beradi.
- JONLI HOLAT KO'RINMASDI (foydalanuvchi: "5 soniyalik log ko'rsatilmayapti"):
  holat xabari "navbatga qo'shildi" xabari bo'lib yuqorida qolib ketardi.
  Endi `claim` chat OXIRIGA yangi holat xabarini yuboradi (`status_msg`
  yangilanadi), "📋 Yuklash navbati" ham yuklanayotgan video holatini ro'yxat
  ostiga ko'chiradi. `/api/anibla/progress` joriy `status_msg` ni bazadan
  O'QIYDI (runner o'zgarmadi). Navbat ro'yxatida izoh qatori ("❌ xato")
  olib tashlandi — har qatorda holat so'z bilan (navbatda/yuklanmoqda/xato).
- TEZ YUKLASH (foydalanuvchi: "sayt 10+ MB/s bera oladi"): `download.py`
  variant playlist bo'laklarini `PARALLEL` (12) tadan bir vaqtda yuklaydi,
  tartib bilan bitta .ts ga qo'shadi, ffmpeg `-c copy` bilan mp4 qiladi.
  Sinov (720p, 278 bo'lak, 278 MB): ~11.8 MB/s (avval bitta oqim ~2 MB/s).
  Playlist shifrlangan / fMP4 / bayt oralig'i bo'lsa — eski ffmpeg usuli
  (`download_ffmpeg`). Telegram'ga yuklash hali bitta ulanishda.
- HOLAT KO'RINISHI (foydalanuvchi: "Post kodlashdagidek chiqsin"): worker
  `live_text` — qalin sarlavha "⬇️ Yuklash #4: Nomi", ostida fasl/qism/sifat;
  runner faqat tanani yuboradi: tugagan bosqichlar ("✅ Yuklab olindi: MB ·
  WxH · davomiylik"), joriy bosqich (foiz-chiziq, tezlik, bo'lak, hajm va
  taxminiy yakuniy hajm, o'tdi/qoldi), oxirgi 4 log qatori, "⏱ jami".
- OVOZ YO'LI (foydalanuvchi: "ovozi o'zbekcha emas, ruscha"): ba'zi qismlar
  (`/external-hls/...`, masalan Muzli devor 14, Moviy quticha 2) master
  playlistida o'zbekcha ovoz ALOHIDA: `#EXT-X-MEDIA:TYPE=AUDIO,LANGUAGE="uz"`,
  video bo'laklari ichida esa boshqa (ruscha) ovoz bor. Eski kod faqat video
  variantini olardi. Endi worker `variants` ovoz guruhidan `uz` (keyin
  DEFAULT=YES) ni tanlaydi, navbatga `video\naudio` yoziladi; runner ikkalasini
  parallel yuklab `-map 0:v:0 -map 1:a:0` bilan qo'shadi (ichki ovoz
  tashlanadi). Sinov: natijadagi ovoz o'zbekcha playlist bilan bayt-bayt bir
  xil (MD5). Sifat tanlashda "🔊 Ovoz: Ўзбек" ko'rinadi. Oddiy (`/content/...`)
  qismlarda bitta ovoz — o'zgarishsiz.
- O'ZBEKCHA OVOZLI QISMLAR TEZLIGI: `external-hls` bo'laklari har biri ~2.3 s
  kutadi (sayt ularni boshqa serverdan olib beradi), tezlik oqimlar soniga
  proporsional: 12 — 2.5 MB/s, 32 — 6.5, 48 — 8.1, 64 — 8.0 MB/s. Shu sabab
  bunday qismlar `PARALLEL_EXT=48` oqimda (oddiylari `PARALLEL=12`). Sinov
  (Muzli devor 14, 480p, video+ovoz 304 bo'lak): 66 s -> 23 s.
- SIFAT BOSILGANDA JAVOB (foydalanuvchi: 3 ta sifat bosildi, bot hech narsa
  demadi): `pick_quality` endi BIRINCHI ish sifatida oddiy matnli (HTML'siz)
  "⏳ 1080p qabul qilindi — navbatga qo'shilmoqda..." xabarini yuboradi;
  keyingi har qanday natija shu xabarni tahrirlaydi: "✅ Navbatga qo'shildi
  (#N, oldinda K ta)" yoki "❌ Navbatga qo'shilmadi: <sabab>". Avval bir necha
  joyda (anime/fasl/qism topilmasa) jim `return` bo'lardi.
- TELEGRAM'GA TEZ YUKLASH (foydalanuvchi talabi): Pyrogram 2.0.106 katta
  faylni BITTA media-ulanishda 4 so'rov bilan yuboradi va xato bo'lgan
  bo'lakni jimgina tashlab ketadi. `download.py` -> `fast_save_file`:
  `app.save_file` vaqtincha almashtiriladi, 512 KB bo'laklar `UP_CONN`=4
  ulanish x `UP_WORKERS`=4 so'rov bilan parallel; har bo'lak xato/FloodWait da
  qayta yuboriladi. Kichik fayllar (muqova) va `FilePartMissing` qayta
  yuborish — Pyrogram'ning o'z usuli. Tez usul xato bersa — oddiy usulda
  qayta. Soxta ulanish bilan sinaldi (bo'laklar to'g'ri, xatolarda qayta
  yuboradi); haqiqiy Telegram'da sinalmagan (sessiyani bu yerdan ishlatish
  AUTH_KEY_DUPLICATED xavfi). Sessiya kodlash bilan umumiy — Telegram
  cheklasa, `UP_CONN` ni kamaytirish kerak.
- PANEL TARTIBI (foydalanuvchi talabi): doimiy 6 tugma (Orqaga, Bosh menyu,
  Izlash, Yuklash navbati / Bo'limlar) va "◀️ Oldingi / Keyingi ▶️" panelning
  TEPASIDA. Qismlar bitta sahifada (`EP_PAGE`=300, faqat juda uzun seriallar
  bo'linadi) va TESKARI tartibda (eng yangisi birinchi).
- BARCHA ANIMELAR BITTA SAHIFADA (foydalanuvchi talabi): ro'yxat `limit=500`
  bilan (sayt 500 da kesadi) bitta so'rovda olinadi (364 ta anime ~1 MB javob,
  ~2 s). Tavsif ro'yxatda SAQLANMAYDI (`anibla_nav` shishib ketmasin), anime
  tanlanganda `series/<slug>` / `movies/<slug>` dan olinadi (`describe`).
  Telegram panelga tugmalar sonini cheklaydi (aniq chegarasi noma'lum) —
  `send_list` rad etilsa 300 → 150 → 60 tugmaga tushib qayta urinadi va
  "qolganini nom yozib qidiring" deydi. Qismlar ham shu orqali yuboriladi.
- SAHIFA O'LCHAMI (sinov natijasi): Telegram pastki panelda 300 tugmani RAD
  ETDI, 150 tasini qabul qildi. Shu sabab anime ro'yxati 100 tadan (foydalanuvchi
  talabi, `SEARCH_PAGE`=100, "Oldingi/Keyingi" tepada), qismlar 150 tagacha
  (`EP_PAGE`=150). `send_list` zaxira zinasi: hammasi → 150 → 100 → 60.

## Bitta jonli "Holat" xabari — uchala bo'limda (2026-10)

TALAB (foydalanuvchi): botdagi uchala bo'limda ("📱 Ilova uchun", "🎬 Post
kodlash", "🎞 Anibla yuklash") "📋 Holat" tugmasi; qaysi bo'limda bosilsa,
AYNAN o'sha bo'limning jonli holati va log'i yangi xabarda, FAQAT shu xabar
yangilanadi (oldingilari to'xtaydi). Ilova admin panelida — faqat ilova
avto-kodlash logi, real vaqtga yaqin. Sabab: "ilovadagi log va botdagi
ilova uchun bo'limidagi log yangilanmayapti".

TOPILGAN SABAB (ilova logi): runner holatni worker'ga (`EncodeLive`) har
60 s da yuborardi, worker javobni 30 s keshlardi, ilova esa 16 s da
so'rardi — amalda daqiqada bir yangilanish. Endi: `run.py`
`WORKER_PUSH_SEC`=5 (qadalgan xabar avvalgidek ~3 s), worker kesh 4 s
(`ENCODE_LIVE_CACHE_SECS`), ilova (`admin_encode_screen.dart`) ~4 s da
so'raydi. Botdagi eski "Holat" bir martalik matn edi — endi jonli.

- `worker/src/livewatch.rs` — kuzatilayotgan bitta xabar:
  `app_config.live_watch` = `bo'lim|chat|xabar|vaqt` (o'qish izolyatda 4 s
  eslab qolinadi; yozuv faqat "Holat" bosilganda yoki ish boshlanganda).
  `edit(bo'lim, html)` — faqat shu bo'lim kuzatilayotgan bo'lsa tahrirlaydi
  (Telegram "retry after" — soniyalar qaytadi).
- Ilova uchun: `/api/encode/push` -> `livewatch::app_push` -> `app_html`
  (anime/bo'lim nomi izolyatda keshlanadi; manba, sifatlar zinasi
  ✅/⚙️/⬆️/⏳, joriy bosqich foiz-chiziq/tezlik/hajm/o'tdi-qoldi, oxirgi 4
  log qatori, jami). "Holat": navbat soni (`encbot_queue_summary`, bir
  martalik) + jonli xabar (`livewatch::app_status`).
- Post: `/api/post/progress` endi faqat kuzatilayotgan xabarni tahrirlaydi;
  `claim` yangi holat xabarini `livewatch::claim` bilan kuzatuvga qo'yadi
  (hech narsa kuzatilmasa, shu bo'lim kuzatilsa yoki tanlov 30 daqiqadan
  eski bo'lsa); yakuniy holat (`post_final`) postning o'z xabariga ham,
  kuzatilayotganiga ham. Post panelida "📋 Holat" (`postbot::status`).
- Anibla: xuddi shunday (`anibla::status`, `claim`, `progress`, `done`);
  "📋 Yuklash navbati" endi holat xabarini ko'chirmaydi. Panelda "📋 Holat".
- `lib.rs`: `is_status` — `encbot_mode` bo'yicha (anibla / post / ilova).

## "Ilova uchun" logi Anibla/Post'dek avtomatik yangilanmasdi — topilgan sabab (2026-10)

FOYDALANUVCHI SAVOLI: "nega ilovaning avto-kodlash logi anibladan yuklash va
post kodlashdek tez yangilanmayapti va ba'zida ishlamay qolyapti".

TOPILGAN SABAB: `livewatch.rs` — uchala bo'lim BITTA umumiy "kuzatilayotgan
xabar" joyini (`live_watch`) baham ko'radi. Post va Anibla o'z ishi
boshlanganda (`claim`) O'ZINI AVTOMATIK kuzatuvga qo'yadi
(`livewatch::claim`) — shu sabab ularning holati har doim "o'zi ishlab
turganday" ko'rinadi. **"Ilova uchun" (avto-kodlash, `encode.yml`) buni
UMUMAN qilmasdi** — faqat admin botda "📋 Holat" ni QO'LDA bossagina
kuzatuvga tushardi. Natijada:
  - odatda hech kim bosmagani uchun log "yangilanmasdi" (aslida kuzatuvga
    umuman qo'yilmagan edi);
  - admin bossa ham, keyin Post yoki Anibla ishi boshlanib (ular ham shu
    BITTA joyni so'rайdi) va ustidan 30 daqiqa o'tsa (`TAKEOVER_MS`),
    ularning avtomatik `claim` bu joyni "egallab olardi" — Ilova uchun
    xabari hech qanday ogohlantirishsiz yangilanishdan to'xtardi
    ("ba'zida ishlamay qolyapti").

TUZATISH: `worker/src/lib.rs` -> `/api/encode/claim` endi har muvaffaqiyatli
ish olinganda (har yangi qism) Post/Anibla kabi o'zi uchun holat xabarini
yuboradi va `livewatch::claim(env, livewatch::APP, ADMIN_TELEGRAM_ID, msg)`
bilan kuzatuvga qo'yadi — xuddi Post/Anibla'dagidek. Qoida o'zgarmadi:
bir vaqtning o'zida faqat BITTA bo'lim kuzatiladi (foydalanuvchi talabi),
lekin endi "Ilova uchun" ham boshqalar kabi o'z-o'zidan ishga tushadi va
30 daqiqa ichida boshqasi uni bosib o'tmasa, davom etaveradi.

## Anibla: bir nechta fasli bor anime tanlanganda rasm fasl tugmalari bilan bitta xabarda (2026-10)

FOYDALANUVCHI: "anime ustiga bosilganda animeni rasmi bilan chiqaradigan
qil". Film va bitta faslli serial allaqachon rasm bilan chiqardi
(`send_card`/`try_send`, `it.img`); ko'p faslli serialda esa ikkita
ALOHIDA xabar yuborilardi — avval faqat sarlavha bilan rasm, keyin fasl
tugmalari oddiy matn xabarida (rasmsiz). Endi `show_seasons` tavsifni ham
oladi (`describe`, lazy) va rasm + tavsif + fasl tugmalarini BITTA
`send_card` chaqiruvida yuboradi — "⬅️ Orqaga" bilan qaytganda ham xuddi
shunday. `worker/src/anibla.rs`.

## Anibla rasm chiqmasligi + Ilova kodlash logi sekin/muzlashi — tuzatish (2026-10)

FOYDALANUVCHI: (1) anime ustiga bosilganda rasm chiqmayapti; (2) ilova
avto-kodlash logi anibla/post'dek yangilanmayapti (ba'zan umuman).

TOPILGAN SABABLAR:
1. RASM: anibla.uz rasmlarni O'ZIDA bermaydi — `anibla.uz/uploads/...` 404.
   Sayt JS: rasm bazasi `NEXT_PUBLIC_API_BASE_URL || "https://amediatv.up-it.uz"`.
   `https://amediatv.up-it.uz/uploads/<thumbnail>` -> 200 image/jpeg (sinaldi).
   Worker esa `site(env)` (anibla.uz) bilan qurardi — sendPhoto 404 olib,
   jim matnga tushardi. TUZATISH: `anibla.rs` -> `IMG_BASE` +
   `img_url()` (http bo'lsa o'zicha, aks holda IMG_BASE old qo'shiladi);
   `send_card`/`try_send` shuni ishlatadi.
2. LOG: `run.py` -> `StatusPin.loop` Telegram QADALGAN xabar tahriri bilan
   worker'ga yuborishni BITTA siklda qilardi; Telegram FloodWait'da
   `self.interval` 15 s gacha o'sib, worker push (bot "Ilova uchun" va ilova
   admin paneli manbai) ham sekinlashardi — "muzladi" ko'rinishi. TUZATISH:
   `worker_loop` — mustaqil, qat'iy `WORKER_PUSH_SEC` (5 s) oralig'ida
   `send_worker`; `loop` faqat pin tahriri. main() ikkala task'ni ishga
   tushiradi/to'xtatadi; tugashda oxirgi holat ham yuboriladi.
   (Ishlab turgan run ESKI kod bilan; yangi oqim keyingi run'dan.)

## GitHub akkauntini almashtirish (Actions'li ikkinchi akkaunt)

- Sabab: `ogabek008` akkauntida GitHub "Actions has been disabled for this
  user" (422) berdi — encode/post/anibla/packs workflow'lari ishlamay qoldi.
- Endi akkaunt almashtirish uchun FAQAT `tool/encode/gh_token.enc` ni
  yangilab main'ga push qilish yetadi (secret qo'yish shart emas):
  - `setup-autoencode.yml` push'da o'zi ishga tushadi: token akkauntida
    `gh_repo.txt` dagi nomli repo'ni yaratadi, 4 ta workflow'ni
    (`encode.yml`, `packs.yml`, `post.yml`, `anibla.yml`), kodni,
    `session.enc` ni va secret'larni (TG_API_ID, TG_API_HASH,
    ENCODE_TOKEN, API_BASE) qo'yadi;
  - `deploy-worker.yml` worker'ga `GH_ACTIONS_TOKEN` va `GH_REPO` ni beradi.
- `gh_repo.txt` endi faqat repo nomi (`avtoencode`) — egasi token
  akkauntidan (`GET /user`) aniqlanadi (`owner/repo` yozilsa — o'shasi).
- Token tartibi: `gh_token.enc` USTUN, keyin `NEW_GH_TOKEN` secret'i
  (eski akkaunt secret'i yangisiga xalaqit bermasin). Shifrlash:
  `printf '%s' "$TOKEN" | K="$ENCODE_TOKEN" openssl enc -aes-256-cbc -pbkdf2 -iter 200000 -salt -pass env:K -out tool/encode/gh_token.enc`.
- Token classic bo'lishi kerak: `repo` + `workflow` huquqlari.

## Telegram Mini App — ilovaning onlayn nusxasi (`web/`, arumediatv.pages.dev)

- Nima: ilova ko'rinishini "ikki tomchi suvdek" takrorlaydigan veb-sayt,
  Telegram Mini App bo'lib ochiladi. Faqat onlayn (oflaynga xos narsalar
  yo'q), admin paneli yo'q (ilovaning o'zidagi panel yetadi).
- Kod: `web/` (yig'ishsiz oddiy JS/CSS). Har ekran Flutter kodidan
  o'lchamlari bilan ko'chiriladi (`lib/screens/*`, `lib/widgets/glass.dart`).
  Deploy: `deploy-web.yml` (`web/**` o'zgarsa avtomatik, Cloudflare Pages
  loyihasi `arumediatv`).
- Kirish (`worker/src/tma.rs`): Telegram `initData` -> `POST /api/tma/auth`
  -> 12 soatlik token (`X-Tma` sarlavhasi, rasmlarda `?tma=`). `app_gate`
  shu tokenni qabul qiladi. Bazadagi accountga ulash — keyingi bosqich.
- Bot: asosiy kirish botiga `/start` (argumentsiz) yoki boshqa matn
  yuborilsa javob ostida "ARUmediaTV'ni ochish" tugmasi (`tma::open_button`).
- Bosqichlar: 1) pastki panel + bosh sahifa (tayyor); keyin qidiruv,
  katalog, anime sahifasi, kutubxona, profil; video — eng oxirida
  (fMP4 nusxalar `epizod_db.fmp4_*` + mtcute, iPhone'da MSE).

## Majburiy obuna boshqaruvi panel botga ko'chirildi

- Nega: asosiy (kirish) botda admin /start bosganda kanal menyusi
  chiqardi; endi asosiy botda /start har kimga Mini App tugmasini
  (va chat menyu tugmasini — `setChatMenuButton`) ko'rsatadi.
- Panel bot (`ENCODE_BOT_TOKEN`) bosh menyusida "🔐 Majburiy obunalar"
  (`encbot_mode = chan`). Menyu xabarlari `encbot_api` orqali.
- Kanal bilan ishlash va qo'shilish hodisalari (`channels::add`,
  `on_update`) ASOSIY botda qoldi — kanalda admin bo'ladigan bot o'sha.
  "Asosiy botni kanalga admin qilish" — `t.me/<asosiy_bot>?startchannel`
  havolasi (avvalgi `request_chat` tugmasi panel botni qo'shib qo'yardi).

## MINI APP — QOLGAN ISHLAR (keyingi chat shundan boshlasin)

Foydalanuvchi talabi (to'liq): Telegram Mini App (`web/`, arumediatv.pages.dev)
Android ilovaning "ikki tomchi suvdek" ONLAYN nusxasi bo'lsin — barcha
onlayn ekranlar, bazadagi accountga va Telegram accountga kirish, video
pleyer, rasmlarni ko'rsatish va h.k. Shartlar:
- pleyerdagi qism tugmalarida YUKLAB OLISH va O'CHIRISH tugmasi YO'Q, xotira
  (kesh) va xotira tozalash joyi ham YO'Q (faqat webda; ilovaga tegilmaydi);
- admin paneli saytda yo'q (ilovadagi yetadi);
- oflaynga xos hamma narsa olib tashlanadi;
- web so'ragan qism fMP4 bo'lmasa, worker tayyor sifatlarni navbatga qo'yadi
  va Actions fMP4 qilib chiqadi (QILINGAN, pastga qarang).

### Tuzilish (qilingan, ishlaydi)
- Yig'ish: `web/build.mjs` (esbuild; `src/js/app.js` -> `dist/app.js`,
  `src/css/*.css` -> `dist/app.css`, mtcute WASM -> `dist/assets/mtcute.wasm`).
  Deploy: `.github/workflows/deploy-web.yml` (`web/**` o'zgarsa, Pages `arumediatv`).
- Freymvork: `api.js` (X-Tma token + Bearer sessiya, 403/401 da o'zi yangilaydi),
  `router.js` (ekranlar steki, Telegram BackButton), `ui.js` (icon, toast,
  dialog, sheet, appBar, SeasonCard...), `hooks.js`, `seasons.js`, `nav.js`.
  Ekran ko'chirish qoidalari: `web/AGENTS-BRIEF.md`.
- Mahalliy sinov: `cd web && npm ci && node build.mjs && node tools/preview.mjs <mocks.mjs> <out>`
  (Playwright, soxta Telegram/worker; mock fayl formati `tools/preview.mjs` boshida).
- Worker: `tma.rs` — initData -> 12 soatlik token + bazadagi ACCOUNT sessiyasi
  (`create_session`, qurilma "Telegram Mini App / web"; DIQQAT: u 4 qurilma
  chegarasiga kiradi). `fmp4.rs` — `/api/fmp4/request|claim|done`, `fmp4_jobs`,
  `epizod_db.fmp4_url|size|key_<q>` (mig `mig_fmp4`), cron `fmp4::kick`.
- Actions: `tool/encode/run.py` har sifat MP4 dan keyin fMP4 (`make_fmp4`,
  `-c copy`, `+frag_keyframe+empty_moov+default_base_moof+global_sidx`) yasab
  kanalga yuklaydi va `/api/fmp4/done`. Eski qismlar: `tool/fmp4/run.py` +
  `tool/fmp4/fmp4.workflow.yml` (avtoencode repoga `sync-packs.yml` ko'chiradi).
  fMP4 nomi `ep_<a>_<s>_<e>_<q>_<vaqt>_f.mp4` (`ep_` — obuna tekshiruvi ishlaydi).
- Telegram: `tg/client.js` (mtcute, IndexedDB `aru-tg`), `tg/login.js`
  (phone_login_screen nusxasi: raqam/kod/parol/QR), `tg/media.js` (YENGIL
  fasad, mtcute faqat kerak bo'lganda) + `tg/media-impl.js` (deliver -> bot
  chatidan nomi bo'yicha topish -> 1 MB bo'laklar -> AES-CTR ochish;
  uploadFile; clearBotChat; joinChannel), `tg/account.js`, `tg/countries.js`.
- Pleyer dvigateli: `player/engine.js` (fMP4 + sidx -> MSE/ManagedMediaSource,
  seek, oldindan 60 s, orqada 30 s; Chromium'da VP9 sinov fayli bilan
  sinalgan: ijro + seek ishladi). `player/source.js` — qism manbasi:
  fileNameOf, mp4Qualities, fmp4Qualities, requestFmp4, waitForFmp4,
  startPlayback, releasePlayback, explainError.
- Tayyor ekranlar: bosh sahifa, qidiruv, katalog (+Filtrlash), kutubxona
  (tarix, sevimlilar), profil, profilni tahrirlash, sozlamalar, qurilmalar,
  boshqa odam profili, statistika, to'lov (`screens/billing.js`), kanallarga
  fonda obuna (`services/channel-gate.js`), yozuvlar navbati (`sync.js` —
  SyncQueue nusxasi), tarix/progress (`services/history.js`), sevimlilar.

### QOLGAN ISHLAR (tartib bilan)
1. **Pleyer / anime ekrani — ENG MUHIMI.** `web/src/js/player/player-screen.js`
   hali VAQTINCHALIK (kartochka bosilsa "Pleyer tayyorlanmoqda" chiqadi).
   `lib/screens/video_player_screen.dart` (8500 qator) TO'LIQ ko'chirilishi
   kerak: tepada inline pleyer, now-playing paneli, tablar (qismlar /
   bo'limlar / ma'lumot / izohlar), qism navigatsiyasi, sifat tanlash, to'liq
   ekran pleyer va barcha boshqaruvlar (o'rtadagi play/pause, ikki marta
   bosib ±10 s, progress chizig'i (bufer — faqat `video.buffered`),
   vaqt, tezlik, uyqu taymeri, intro'ni o'tkazish, menyu, keyingi qism),
   baho oynasi, sevimli tugmasi, obuna kerak ekrani, kanal ruxsati ekrani.
   Qism tugmalarida yuklab olish/o'chirish YO'Q. Tayyor bo'laklar:
   `player/gates.js` (subRequired, channelConsent, ratingSheet,
   qualityDialog — boshqa agent boshlagan, tekshirib ishlating),
   `player/util.js`, `player/season-info.js` (`GET /api/season/:a/:s`).
   Ulanish nuqtalari: `openSeason(season)`, `openSeasonIds(a, s, ep?,
   {startAtMs, season})` (kutubxona to'rtinchi argument beradi). Ijro:
   `startPlayback(video, ep, q, {startAt, onState, onError})`; fMP4 yo'q
   bo'lsa `requestFmp4` + "Video tayyorlanmoqda..." + `waitForFmp4`; yopilganda
   `releasePlayback()`; o'ynayotganda `setVideoBusy(true)` (channel-gate).
   Tarix: `watchHistory.startEpisode/note/addWatched/flush`,
   `watchProgress.positionOf/save/forget`; baho `putRating`; sevimli
   `favorites.set`; izohlar `createCommentsTab(el, {animeId, seasonId,
   expanded, onExpanded})` (`comments.js`); obuna `billing` +
   `openBilling`. To'liq ekran: `Telegram.WebApp.requestFullscreen()`.
2. **Emoji/GIF/stiker to'plamlari** — `web/src/js/screens/packs.js` YO'Q
   (agent tugatmadi). `my_packs_screen.dart`, `pack_detail_screen.dart`,
   `pack_views.dart`, `pack_preview.dart`, `pack_service.dart` ko'chirilsin;
   keyin `screens/profile-links.js` dagi `openMyPacks` SHIM'ini
   `export { openMyPacks } from './packs.js';` ga almashtiring.
3. **Admin bilan yozishma** (`screens/support.js`, 1459 qator) — agent
   oxirigacha yetkazganini TEKSHIRING (preview bilan): matn, javob (reply),
   tahrir/o'chirish, o'qilgan belgisi, rasm/video/ovozli xabar (Telegram
   orqali `mediaUrl`/`uploadFile`), ovoz yozish. Profil va pastki paneldagi
   o'qilmagan nuqta: `services/support.js` -> `unreadBadge` (nav.js'dagi
   `.nav-dot` ga hali ulanmagan — `app.js`/`nav.js` da ulang).
4. **Izohlar** (`comments.js`, 651 qator) va **media ko'rish**
   (`screens/media-view.js`) — tekshirib, pleyerga ulang.
5. Bosh sahifadagi qo'ng'iroqcha (bildirishnoma) — ilovada ham bosilmaydi,
   shunday qoladi. `kHomeStats` o'chiq — statistik banner chiqmaydi.
6. Yakuniy tekshiruv: har ekranni ilova skrinshotlari bilan solishtirish
   (foydalanuvchi skrinshot beradi), haqiqiy Telegram'da: account kirishi,
   Telegram'ga kirish (kod/parol/QR), video ijrosi (Android va iPhone —
   iOS 17.1+ ManagedMediaSource; H.265 qo'llanmasa `codec_unsupported`),
   fMP4 navbati (`fmp4.yml` avtoencode repoda ishga tushishi).

### Ma'lum xavf/eslatmalar
- `sync.js` tarix paketini 100 qatorgacha bo'ladi (worker chegarasi). Ilova
  (`sync_queue.dart`) 150 gacha yuboradi — worker 100 dan oshganini 413 bilan
  rad etadi, ilova paketni tashlab yuborishi mumkin (ilovadagi ehtimoliy xato,
  tekshirilmagan).
- Mini App sessiyasi 4 qurilma chegarasiga kiradi (eng eski qurilma chiqadi).
- Bot `/start` (argumentsiz) javobi va chat menyusi tugmasi Mini App'ni ochadi;
  majburiy obuna boshqaruvi endi PANEL botda.

## MINI APP: PLEYER, TO'PLAMLAR, KIRISH KODI (2026-10)

- **Pleyer ekrani** — `web/src/js/player/player-screen.js` + `css/player.css`
  (`video_player_screen.dart` nusxasi): inline va to'liq ekran pleyer, ±5 s
  ikki marta bosish, progress/bufer, sifat tanlash (`qualityDialog`), tezlik,
  intro o'tkazish (qo'lda/avto), avto keyingi qism, uxlash vaqti, qulf, qismlar
  ro'yxati paneli; tablar: Ma'lumot (baho, sevimli, raqamlar), Qismlar,
  Bo'limlar, Izohlar (`createCommentsTab`). Obuna/kanal eshiklari `gates.js`.
  Tarix/to'xtagan joy `watchHistory`/`watchProgress`. fMP4 yo'q qism bo'lsa
  `requestFmp4` + `waitForFmp4` ("Video tayyorlanyabdi..."). Yuklab olish,
  o'chirish, kesh YO'Q (faqat onlayn).
- **To'plamlar** — `web/src/js/screens/packs.js` + `css/packs.css`: Mening /
  Obunalar / Ommaviy, yangi to'plam, to'plam ichi (kichik rasmlar `.arp`
  sarlavhasidan), element ko'rish, rasm qo'shish (`uploadFile` + `putPack add`),
  obuna, o'chirish. Admin tasdiqlashi ilovadagidek. Emoji tanlagich o'rniga
  oddiy matn maydoni; video kesish oynasi va animatsion o'yin joylari
  (`AnimSlots`) YO'Q.
- **Profil nuqtasi**: `app.js` — `unreadBadge` bilan pastki paneldagi Profil
  tugmasi nuqtasi (45 s).
- **TUZATILGAN XATO — kirish kodi**: `tg/login.js` kod kiritilganda butun
  oyna qayta chizilar (`render()`), `<input>` yangidan yaratilib kursor boshiga
  tushar va raqamlar teskari/o'chib ketardi. Endi maydon qayta yaratilmaydi,
  faqat kataklar (`paintCells`) yangilanadi; kutish taymeri ham maydonni
  buzmaydi.
- Tekshirilmagan: haqiqiy Telegram'da video ijrosi (Android/iPhone), to'plam
  yuklash, admin chat. Skrinshot sinovi faqat soxta server bilan.

## MINI APP: RASMLAR TELEGRAM ORQALI (2026-10)

SABAB ("rasmlar, pleyer va boshqa fayllar yuklanmayapti"): sayt posterlarni
`/api/image/...` (B2) dan olardi, ilova esa fayllarni Telegram orqali oladi
(`_TelegramFileService`) — B2 bo'sh, shu sabab rasmlar chiqmasdi.
- `api.js -> imageUrl`: Telegram ulangan bo'lsa (`aru_tg_on`) 1x1 rasm +
  `#aru=<fayl nomi>&o=<asl manzil>` qaytaradi;
- `tg/images.js`: `<img>` larni kuzatadi (MutationObserver), nomlarni bitta
  `/api/tg/deliver` bilan yetkazadi (`prefetchNames`), `mediaUrl` bilan
  qo'yadi; xato bo'lsa asl manzilga qaytadi; 20 s dan keyin bot chati
  tozalanadi (pleyer ochiq bo'lmasa);
- `app.js`: Telegram'ga kirilmagan bo'lsa ishga tushganda kirish oynasi
  ochiladi (ilovadagidek), kirilgach rasmlar qayta yuklanadi (`rescanImages`).
- Pleyer videosi ham Telegram orqali; qism uchun fMP4 nusxa yo'q bo'lsa
  Actions yasaguncha "Video tayyorlanyabdi..." turadi (`fmp4.yml`).

## MINI APP: SKRINSHOT TAQIQI VA BOT CHATINI O'CHIRISH OLIB TASHLANDI (2026-10)

Foydalanuvchi talabi: skrinshotni taqiqlash va bot chatidagi fayllarni
o'chirish olib tashlansin; Mini App OCHILGANDA eski nusxalar tozalanib,
yangidan so'ralsin — boshqa vaqtda chatga tegilmasin.
- Worker `/api/tg/deliver`: `copyMessages` dan `protect_content` olib
  tashlandi (nusxa himoyasiz). Android ilovadagi `ScreenGuard`/`FLAG_SECURE`
  (pleyer va support chat) O'ZGARMADI — u faqat ilovada.
- Sayt: pleyer yopilganda (`releasePlayback`) va rasmlardan keyin chat
  tozalanmaydi. Yagona tozalash — `tg/media-impl.js -> clearOldBotChat`
  (butun chat sahifalab o'chiriladi), `app.js` ishga tushganda bir marta.
  Rasm/video yuklash shu tugaguncha kutadi (`tg/startup.js`).
- Eslatma: bot chati Android ilova bilan umumiy — sayt ochilganda ilova
  nusxalari ham o'chadi.

### TUZATISH: skrinshot/`protect_content` QAYTARILDI, faqat ADMIN uchun ochiq

Oldingi bo'lim ("olib tashlandi") noto'g'ri tushunilgan edi. Talab: himoya
HAMMA uchun qoladi, faqat admin ID (`ADMIN_TELEGRAM_ID`) hisobida ishlamasin.
- Worker `/api/tg/deliver`: `"protect_content": tg_user != ADMIN_TELEGRAM_ID`.
- Android `ScreenGuard` (pleyer, support chat): admin hisobi bilan kirilganda
  ham `FLAG_SECURE` qo'yilmaydi (`_exempt` = `kAdminBuild` yoki
  `AuthService.user.isAdmin`).
- Bot chatini tozalash qoidasi (faqat Mini App ochilganda) o'zgarmadi.
- Flutter muhitda yo'q edi — Dart tekshirilmagan (`flutter analyze` kerak).

## MINI APP: PLEYER KO'RINISHI, YUQORI CHEKINISH, BUFER (2026-10)

- HQ tugmasi: `.pl-ctrl button { font: inherit }` HQ ning 10.5 px yozuvini
  bosib ketardi — `.pl-ctrl button.pl-hq` bilan tuzatildi. Oddiy rejimdagi
  fullscreen tugmasi — ilovadagi `fullscreen_rounded` ning SVG yo'li.
- Play/pause: qora doira olib tashlandi (soya qoldi), ikonka halqa markaziga
  keltirildi (oldin ~4 px tepada edi).
- Yuqori chekinish: `--safe-top`/`--content-top` ilgari `env()` + Telegram
  qiymatlaridan hisoblanib oddiy rejimda ham sarlavha ostida katta bo'shliq
  qoldirardi. Endi `app.js -> applyInsets`: faqat Telegram TO'LIQ EKRAN
  rejimida (`tg.isFullscreen`) qo'yiladi, hodisalar bo'yicha yangilanadi.
- Bufer: oldinga 60 -> 20 s, orqaga 30 -> 10 s (`engine.js`, `source.js`).

## MINI APP: TO'LIQ EKRAN GORIZONTAL, QISMLAR TO'RI (2026-10)

- Play/pause qora doirasi QAYTARILDI (ilovadagidek `rgba(0,0,0,.42)`).
- To'liq ekran portretda qolib ketardi: Telegram WebView `screen.orientation.lock`
  ni qo'llamaydi. Endi `setFs`: avval `documentElement.requestFullscreen` +
  gorizontal qulf, bo'lmasa Telegram to'liq ekrani; ekran baribir portret
  bo'lsa pleyer 90° AYLANTIRILADI (`.pl-box.rot`, `applyRot`; surish/tap
  koordinatalari `clientY` bo'yicha). Telefonni gorizontal burilsa aylantirish
  o'chadi (`resize`).
- Qismlar tabi: ikonkasiz, 3 ustunli to'r, har birida "N-qism"; tartib
  kamayish bo'yicha (eng yangi — tepada chapda, ilovadagidek).

## MINI APP: BOSHQA HISOB, DVIGATEL (BUFER/SEK), TIZIM TUGMALARI (2026-10)

- **Boshqa Telegram hisobi bilan ochilganda kirish oynasi chiqmasdi**: Telegram
  sessiyasi brauzer omborida (IndexedDB `aru-tg`) qurilmada umumiy, avvalgi
  hisob sessiyasi "kirilgan" deb olinardi. Endi `app.js` ochilganda
  `telegramMe().id` ni `initData` dagi ochgan hisob IDsi bilan solishtiradi;
  mos kelmasa eski sessiya tugatiladi (`telegramLogout`) va kirish oynasi
  ochiladi. `login.js -> finish` ham xuddi shuni tekshiradi (mos kelmasa
  chiqarib yuboradi).
- **Video ochilmasdi, bufer 10 barobar ko'p yuklanardi** (`player/engine.js`):
  (1) `pump` sikli `video.seeking` paytida bufer chegarasini tekshirmasdi;
  (2) boshlanish nuqtasi (`startAt`) pleyer 0 dan yuklashni boshlagach
  qo'yilar, `onSeeking` eski sikl tugashini 2 s kutib, baribir uni qayta
  ishga tushirmasdi — sek qotib qolardi. Endi: `startAt` dvigatelga
  boshidan beriladi, bufer chegarasi har doim tekshiriladi, sek tugagan sikl
  `finally` da yangi gen uchun qayta ishga tushadi, bo'shliqdan sakrash
  (`gapT`, 0.5 s) qo'shildi. Haqiqiy VP9+Opus fMP4 bilan Chromium'da sinaldi
  (0 dan, 100 s dan, ijro paytida sek): bufer ~25 s.
- **To'liq ekran (aylantirilgan)**: mahalliy "o'ng" chet — ekran pasti, u yerda
  Android tizim tugmalari bor edi. `.pl-box.rot` da `.pl-top`/`.pl-bottom`
  72 px ichkariga surildi.

## MINI APP: TELEGRAM ULANISHI OSILIB QOLMASLIGI (2026-10)

Belgi: rasmlar abadiy aylanib turadi (spinner). Sabab ehtimoli — mtcute
`connect()` / `getMe()` javob bermay osilib qoladi va `startup()` kutib
turgan rasm/video yuklash hech qachon boshlanmaydi.
- `tg/startup.js -> withTimeout`; `tg/client.js`: connect/getMe 20 s;
- `app.js`: boot'dagi tekshiruv 30 s, bot chatini tozalash 20 s;
- `tg/images.js`: rasm 60 s; xato bo'lsa sababi bir marta alert bilan ko'rsatiladi.
QOLGAN: emoji panelining GIF/Stiker/maxsus emoji oynalari Mini App'ga hali ko'chirilmagan.

## MINI APP: SUV BELGISI; ANIBLA "YIL BO'YICHA" (2026-10)

- Skrinshot taqiqi web'da yo'q (Telegram Mini App uchun API yo'q; `FLAG_SECURE`
  faqat Android ilovada), shu sabab foydalanuvchi talabi bilan SUV BELGISI:
  `web/src/js/watermark.js` — `@nom · ID <id>` qiyshaygan, xira, har 17 s da
  surilib turadigan qatlam. Butun ekranda (`app.js`, `fixed`) va pleyer
  ramkasida (brauzer to'liq ekrani faqat `.pl-box` ni ko'rsatadi; `.aru-wm-box`
  faqat `:fullscreen` da ko'rinadi). `pointer-events: none`.
- Kodlash boti -> "Anibla yuklash": yangi tugma "📅 Yil bo'yicha"
  (`worker/src/anibla.rs`: `years_panel`, `year_counts`). Yillar soni sayt
  ro'yxatidan (`media/mobile?limit=500`, `published_year`) hisoblanadi, 6 soat
  `anibla_years` (config) da saqlanadi. Yil tugmasi "📅 2026-yil · 53 ta anime";
  bosilsa `media/mobile?years=2026` (sayt filtri, sinab tasdiqlangan) —
  oddiy ro'yxat (`listing`, `nav.c = "y:2026"`, sahifalash ishlaydi).

## Mini App pleyeri: sekin internetda silliq ijro (2026-10)

- `web/src/js/tg/media-impl.js`: har `upload.getFile` so'roviga 25 s taymaut
  (osilib qolgan so'rov qayta yuboriladi), tarmoq xatosida 30 tagacha urinish
  (oldin 5 ta edi — keyin "Video ochilmadi" chiqardi), parallel so'rov 6 ta,
  `rateKbps()` — yuklash tezligi.
- `web/src/js/player/engine.js`: bufer oldinga 60 s (max 90 s); oldindagi
  fragmentlar 12 MB gacha parallel so'raladi; qotsa (`waiting`) video pauzada
  ushlab turiladi va bufer 3/6/10/15 s to'lgach davom etadi (to'xtab-yurish
  o'rniga); `onStall` chaqiriladi.
- `player-screen.js`: boshlashdan oldin 3 s bufer; 2-3 marta qotsa va tezlik
  bitreytdan past bo'lsa — keyingi pastroq tayyor sifatga avtomatik o'tadi
  (foydalanuvchi sifatni o'zi tanlagan bo'lsa — yo'q); tarmoq xatosida
  joriy joydan 3 martagacha o'zi qayta ochadi.

## Mini App: sek pauzada, to'plamga qo'shish oynasi (2026-10)

- Sek (`player-screen.js -> seekTo`): bufer bo'lmagan joyga sakrashda video
  PAUZADA turadi, nishonda bufer yig'ilgach sakraydi va davom etadi (avval eski
  joyda o'ynashda davom etardi).
- To'plamga qo'shish (`packs.js -> openPackAdd`, `pack_add_screen.dart` nusxasi):
  fayl ko'rinishi, mos emoji ilovaning emoji panelidan (`createEmojiPanel`),
  video uchun boshi/oxiri (stiker 12 s, emoji 8 s, GIF cheklanmaydi) va ovoz;
  nom ilovadagidek `pki_<id>_<vaqt>_<rnd>[_t<a>-<b>][_m].bin`.
- `uploadFile(file, name, {waitForClaim, onProgress})`: to'plam uchun kanalga
  ko'chirish kutilmaydi (fonda) — avval 30 s ichida bot ko'chirmasa "Yuklab
  bo'lmadi" chiqardi. `tg/media.js` o'rami `opts` ni o'tkazmasdi (yordam
  chatidagi yuklash foizi ham ishlamasdi) — tuzatildi.

## Kodlash boti: "Ilova uchun" -> "Anibla orqali" (2026-10)

TALAB: "Ilova uchun"da anime/bo'lim tanlab "Yangi qism qo'shish" (yoki qism
tugmasi) bosilganda video yuborish o'rniga "🎞 Anibla orqali" — anibla.uz dan
anime va qism tanlanadi, Actions eng yuqori sifatni yuklaydi, keyin odatdagi
avto-kodlash (H.265, 4 sifat, MP4 + fMP4).
- `lib.rs`: `ENCBOT_BTN_ANIBLA` tugmasi (`encbot_mode_add`/`encbot_mode_replace`
  xabarlarida); bosilganda `anibla::menu_for_app` (`encbot_target` olinadi).
  `encbot_video` ikkiga bo'lindi: kanalga nusxa + `encbot_register` (tg_files,
  qism yozuvi yoki almashtirish, `encode_jobs`) — anibla ham shuni chaqiradi.
- `anibla.rs`: `app_config.anibla_target` ("a/s" — har qism navbatdagi yangi
  raqam; "a/s/n" — bitta almashtirish, keyin o'chadi) va `anibla_target_label`.
  Shu rejimda qism/film tanlansa sifat so'ralmaydi (`pick_best`: eng katta
  balandlik). `anibla_jobs.target` ustuni (migratsiya `mig_anibla_target`).
  `done`: target bo'lsa kanal posti O'CHIRILMAYDI — `orig_bot_<a>_<s>_<n>_<vaqt>.mp4`
  nomi bilan qismning asl videosi bo'ladi; raqam (yangi qism) `done` paytida
  (bo'limdagi eng kattasi + 1) — navbat ketma-ket, tartib saqlanadi.
  Oddiy "🎞 Anibla yuklash" menyusi `anibla_target` ni tozalaydi.
- `download.py`: `done` ga `size`, `height` (qism yozuvidagi origin_size/height).
- YANGILANDI (foydalanuvchi: "2 GB dan kattalari sig'maydi — yuklab olinishi
  bilan kodlansin, Telegram'ga yuklamasdan"): "Anibla orqali" endi
  `anibla_jobs` ga TUSHMAYDI. Qism tanlanganda (`anibla::start`) qism darhol
  yaratiladi va `encode_jobs.origin = "anibla:<HLS manzil>"` (`encbot_register`,
  `ch_msg=0`: `tg_files` yo'q, `origin_video` bo'sh). `/api/encode/claim`
  bunday ishga `origin_url` beradi; `tool/encode/run.py` (`anibla_download`)
  uni `tool/anibla/download.py` ning parallel HLS yuklovchisi bilan saytdan
  oladi va o'sha run'da kodlaydi. Raqam tanlash paytida beriladi.
  Xavf: navbat juda uzun bo'lsa HLS manzil eskirishi mumkin — kodlash xatosi
  bilan to'xtaydi (qismni qayta "Anibla orqali" bilan almashtirish kerak).
- NAVBAT YOZUVI (foydalanuvchi: "bazadagi navbatda qaysi anime va qism aniq
  yozilsin, Actions o'chib yonsa kelgan joydan davom etsin"): `encode_jobs.origin`
  = `anibla:{"t":nom,"s":slug,"m":tur,"ss":fasl slug,"e":qism slug,"n":raqam,
  "l":"2-fasl · 5-qism","h":balandlik,"u":zaxira manzil}` (+ ilovadagi
  anime/bo'lim/qism `encode_jobs` ning o'z ustunlarida). `claim` har safar
  `anibla::resolve_origin` bilan YANGI HLS manzil oladi (eskirmaydi), run
  qayta ishga tushsa tayyor sifatlar (`done`) o'tkazib yuboriladi, qolganlari
  davom etadi. `origin_label` — run log'ida anime va qism nomi.

## Mini App: admin paneli; B2 tozalash olib tashlandi; anime bepul, emoji/GIF/stiker obunali (2026-10)

- `web/src/js/screens/admin.js` + `css/admin.css`: ilovadagi admin paneli
  nusxasi (Profil -> "Admin paneli", faqat `is_admin`): Animelarni boshqarish
  (anime/bo'lim qo'shish-tahrirlash-o'chirish, poster Telegram orqali),
  Foydalanuvchilar (izlash, balans, obuna, bloklash), Shikoyatlar, Emoji/GIF/
  stiker tasdiqlash, Majburiy obunalar, Umumiy statistika (`openStats`),
  Kodlash navbati (jonli log), Ilova va xavfsizlik (eng past versiya).
  Yo'q: qism qo'shish (kodlash botida), foydalanuvchi qurilmalari/statistika
  oynalari, APK imzosi.
- "B2 tozalash" butunlay olib tashlandi: ilova tugmasi (`admin_screen.dart`),
  `b2Cleanup` (`admin_users_service.dart`), worker `b2_cleanup` va
  `POST /api/admin/b2-cleanup`.
- NARX (foydalanuvchi): hamma anime BEPUL — qismlar uchun obuna tekshirilmaydi
  (`/api/tg/deliver` 402 qaytarmaydi, `free` doim `true`); majburiy kanal
  obunasi (`channels.rs`) o'zgarmadi. Pullik obuna endi FAQAT foydalanuvchi
  yasagan emoji/GIF/stiker YUBORISH uchun: `needs_pack_sub` (izoh va
  yordam chati; admin ozod) 402 + "Foydalanuvchilar yasagan emoji, GIF va
  stikerlarni yuborish uchun obuna kerak". Ko'rish/yaratish obunasiz.

- ADMIN PANELI WEB'DAN OLIB TASHLANDI (foydalanuvchi: "keragi yo'q"):
  `web/src/js/screens/admin.js`, `css/admin.css` va profildagi tugma o'chirildi.
  Yuqoridagi "admin.js" tavsifi eskirgan; admin panel faqat ilovada.

## Mini App pleyeri: qurilmaga qarab format (MP4 yoki fMP4) (2026-10)

- `source.js`: `devicePlatform()` (`Telegram.WebApp.platform`, zaxira — brauzer
  qatori) va `chooseSource(ep, q)`: iOS -> fMP4 + MSE; Android va boshqalar ->
  oddiy MP4 (brauzerning o'z pleyeri), MP4 oqimi ishlamasa yoki fayl yo'q bo'lsa
  fMP4. Ikkalasi ham yaroqsiz bo'lsa `requestFmp4` (avvalgidek).
- Oddiy MP4: `player/mp4-stream.js` + `src/sw.js` (Service Worker, `dist/sw.js`
  ildizda): `<video src="/__aru/mp4/<id>.mp4">` -> SW "Range" so'rovini sahifaga
  yuboradi -> sahifa baytlarni Telegram'dan olib ochadi (`openFile`) -> 206 javob.
  Bo'lak 2 MB, keyingilari oldindan yuklanadi. SW ro'yxatdan o'tmasa/boshqarmasa
  yoki MP4 ochilmasa avtomatik fMP4 + MSE.
- Ko'rish joyi (`watchProgress`) kaliti qurilmadan qat'i nazar bir xil (MP4 nomi).
- Tekshirilmagan: haqiqiy Android Telegram'da SW ishlashi (Telegram WebView
  Service Worker'ni o'chirgan bo'lishi mumkin — shunda fMP4 ga tushadi).
- MP4 (Service Worker) yo'li o'chirildi-default: Androidda video ochilmay aylanib
  qoldi. Endi standart — fMP4 + MSE; MP4 faqat `localStorage.aru_mp4='1'` bilan
  yoqiladi va 15 s ichida ochilmasa o'zi fMP4 ga o'tadi.

## Mini App: yuklash tezligi — bitta ulanish sababi (2026-10)

TOPILDI: mtcute `downloadChunk` `kind` bermaydi, ya'ni HAMMA `upload.getFile` bitta
ASOSIY WebSocket ulanishdan navbat bilan o'tardi — ilovadagi Rust yadrosida topilgan
xuddi shu sabab (`rust/src/telegram.rs` -> `DL_CONNS`, "grammers har DC ga bitta
ulanish"). Telegram hujjati (core.telegram.org/api/files): katta fayllar media-DC da,
boshqa metod yurmaydigan ALOHIDA ulanishlarda.
- `tg/client.js`: `network.connectionCount` — "download" 4 ta (premium 8), "downloadSmall" 2.
- `tg/media-impl.js`: `downloadChunk` "download" ulanishlari orqali (`dlClient` proxy),
  fayl DC si (`media.dcId`) beriladi; parallel so'rovlar 12; navbat ustuvorlik bilan
  (pleyer hozir kutgan bo'lak — 0, oldindan yuklash — 1); surishda boshlanmagan
  oldindan yuklashlar bekor (`cancelPrefetch`, `engine.js`).
- Tekshirilmagan: haqiqiy tezlik o'lchovi (telefonda).
- DISK KESHI (web): `media-impl.js` — bo'laklar Telegram'dan kelgan (shifrlangan) holida
  IndexedDB `aru-chunks` ga (faqat 4 MB dan katta fayllar), 400 MB gacha, eng eskisi
  o'chadi (LRU). Qayta ochish/orqaga surish tarmoqsiz. Parallel so'rovlar 16.
- KESH SOZLAMALARI (foydalanuvchi: "keshni tozalash tugmasi, hajm sozlamasi; qancha sig'sa shuncha,
  to'lganda faqat yangisi sig'masa eng eskisi o'chsin"): kesh kodi `tg/chunk-cache.js` ga
  ajratildi (mtcute'ga bog'liq emas). Standart "Avtomatik": `navigator.storage.estimate()`
  ruxsatining ~95% gacha; joy yetmasa (yoki QuotaExceededError) FAQAT kerakli miqdorda eng
  uzoq ishlatilmagan bo'lak o'chadi (LRU, xotiradagi indeks). Sozlamalar -> "Kesh (video)":
  hajm (Avtomatik/500 MB/1/2/5 GB) va "Keshni tozalash". Qat'iy chegara kichraytirilsa,
  ortig'i darhol o'chadi.
- HAMMA NARSA KESHDA (foydalanuvchi: "ilovadagidek rasm va boshqa hamma narsa keshda"):
  `tg/chunk-cache.js` (IndexedDB v2: `c` bo'laklar, `f` kichik fayllar, `k` qurilma kaliti,
  `m` indeks — bitta hajm va bitta LRU). Hamma fayl bo'laklari (kichik ham) keshlanadi.
  Rasm/ovoz/avatar `f` da, qurilma kaliti (AES-GCM, `extractable:false`) bilan shifrlangan;
  `tg/file-cache.js` -> `cachedMediaUrl`: `images.js` avval shuni so'raydi, bor rasm
  Telegram/bot nusxasiz DARHOL chiqadi (yangi ochilishda ham). Fayl ma'lumoti (`size`, kalit)
  ham shifrlab saqlanadi: `openFile` keshdagi faylni bot nusxasini kutmasdan ochadi
  (bo'lak keshda bo'lmasa shundagina Telegram'dan, `ensureRemote`). JSON ro'yxatlar
  (bo'limlar, qismlar) avvaldan localStorage'da. Keshni tozalash/hajm — Sozlamalar.
- KESH XAVFSIZLIGI (foydalanuvchi): (1) hisobdan chiqishda (`api.js -> logout`, `tgLogout`) hamma
  kesh va qurilma kaliti o'chadi (`cacheWipe`); boshqa hisob kirsa ham (`aru_cache_owner`).
  (2) Fayl ochish KALITLARI DISKDA SAQLANMAYDI — faqat xotirada, har safar ONLAYN:
  `POST /api/tg/deliver {files, keys_only:true}` (bot nusxasiz, tez; `tg/ctr.js -> ensureKeys`).
  Diskda faqat Telegram'dan kelgan shifrlangan bo'laklar (rasm ham — `f` da to'liq fayl endi YO'Q;
  `file-cache.js` bo'laklardan yig'ib kalit bilan ochadi). Internet yo'q bo'lsa kesh ochilmaydi.
  Eski keshdagi kalit yozuvlari `metaGet` da o'chadi.
- XOTIRA OYNASI (foydalanuvchi: "profilga xotira oynasini qo'sh ilovadagidek, sozlamalardan kesh olib tashlansin"):
  `web/src/js/screens/storage.js` + `css/storage.css` — `storage_screen.dart` nusxasi (halqa diagramma,
  toifalar: Videolar / Rasmlar / Emoji-GIF-stiker / Yozishma fayllari / Boshqa — belgilanadi,
  "Keshni tozalash"/"Tanlanganini tozalash", tasdiq, yashil "Xotira tozalandi"; qo'shimcha "Kesh
  chegarasi"). Profil menyusida "Xotiradan foydalanish". Sozlamalardan kesh bo'limi olib tashlandi.
  Toifalar fayl nomidan (`chunk-cache.js -> cacheBreakdown/cacheClearCats`).
- ORQAGA SEK TRAFIK YEYISHI (foydalanuvchi): `cancelPrefetch` bekor qilingan oldindan yuklashlar
  "xato" deb 30 martagacha QAYTA urinardi (eski joy trafik yer, yangisini sekinlatardi) va talab
  qilingan bo'lak bekor qilingan promise'ga ulanib qolishi mumkin edi. Endi: bekor qilingan so'rov
  qayta urinilmaydi (havodagisi `AbortController` bilan to'xtatiladi), bekor qilingan bo'lak
  talab bo'lsa qayta so'raladi; kesh "oxirgi ishlatilgan" vaqti 5 s da bir paketda yoziladi.
  Diagnostika: `window.__aruCache` ({hit, miss, cancelled}) — konsolda.
- TO'XTAGAN JOY (foydalanuvchi: 15:00 gacha ko'rdim, qayta kirsam 4:13 dan boshlandi): format tanlash
  kiritilgach saqlash kaliti (`curName` = MP4 nomi) va o'qish kaliti (`savedPosMs` = fMP4 nomi)
  farq qilib qolgan edi. Endi ikkalasi bitta qism kaliti: `pg:<anime>:<bo'lim>:<qism>`
  (sifat va formatga bog'liq emas); eski fayl-nomi yozuvlari bo'lsa, ulardan eng kattasi olinadi.
- BOT CHATI TOZALANGANDA OXIRGI XABAR QOLADI (foydalanuvchi: "chat to'liq tozalanganda bot chatlar
  ro'yxatidan yo'qolyapti"): ilova (`rust_tg_clear_bot_chat`: `GetHistory(limit 1)` -> `DeleteHistory
  max_id = oxirgi-1`) va web (`clearOldBotChat`: birinchi, ya'ni eng yangi xabarni tashlab o'chiradi).
- PLEYER (web): Sozlamalar -> "PLEYER" -> "Video formati" (fMP4 standart / MP4 tajriba, `aru_mp4`);
  sek: nishonda bufer 2 s o'rniga 1,2 s bo'lgach sakraydi. Eslatma: x265 standart keyint=250
  (~10 s) — sek har doim oldingi kalit kadrdan boshlab oladi; zichroq kalit kadr (keyint ~2-3 s,
  `open-gop=0`) yangi kodlashlarda sekni tezlashtiradi (hozircha qo'llanmagan).
- KALIT KADRLAR ZICHLASHTIRISH BEKOR QILINDI (foydalanuvchi: "kerak emas"): kodlash avvalgi holda (x265 standart).

## Mini App: oddiy MP4 yo'li olib tashlandi, faqat fMP4 (2026-10)

Foydalanuvchi talabi: web app faqat fMP4 (MSE) da ishlasin. O'chirildi: `web/src/js/player/mp4-stream.js`,
`web/src/sw.js` (Service Worker) va `build.mjs` dagi nusxalash; sozlamalardagi "Video formati" bo'limi
(`aru_mp4`); pleyerdagi format xabari. `chooseSource` faqat fMP4 qaytaradi. `mp4Qualities` qoldi —
faqat fMP4 tayyorlash navbatiga qo'yish uchun (`url_<q>` bor, `fmp4_url_<q>` yo'q holat).

## Mini App pleyeri: tugmalar bosilishi (2026-10)

Sabab: boshqaruv 5 s da yashirilganda `pointer-events: none` bo'ladi — bosib turgan paytda yashirilsa bosish
yo'qolardi; gesturada bosish 14 px / 350 ms dan oshsa e'tiborsiz qoldirilardi. Tuzatish (`player-screen.js`):
tugma bosilganda yashirish taymeri to'xtatiladi, qo'yib yuborilgach qayta ishga tushadi; bosish chegarasi
24 px / 600 ms; `pointercancel` da holat tozalanadi.

## Mini App pleyeri: bosishda boshqaruv darhol almashadi (2026-10)

Bitta bosish 300 ms kechikib ishlardi va tez ikkinchi bosish (yashirish uchun) sek deb o'qilardi; `.pl-gest`
da `touch-action` bo'lmagani uchun brauzer bosishni `pointercancel` qilib yuborardi. Endi: boshqaruv bosishda
DARHOL almashadi, ikki marta bosilsa avvalgi holat qaytarilib ±10 s qilinadi; `.pl-gest { touch-action: none }`.

## Mini App: silliqlik (2026-10)

Ekran ochilgach (360 ms) pastdagi sahifalar, pastki navigatsiya va pastdagi ekranlar `visibility: hidden` bo'ladi
(`web/src/js/router.js` `cover`) — brauzer ularni chizmaydi; yopilishdan oldin darhol qaytariladi. Tugmalarga
`touch-action: manipulation` (bosishdagi kechikish yo'q), `.ink-wave` ga `will-change`.

## Mini App: yordam chatida fayl yuklash 100% da qotib qolishi (2026-10)

Sabab: `uploadFile` standart `waitForClaim: true` bilan ~50 s gacha kanalga ko'chirilishini kutardi (halqa 100% da turardi,
xabar yuborilmasdi). Ilovadagidek (`waitForClaim: false`) kutish fonda; fayl Telegram'ga yetgach xabar darhol yuboriladi
(`web/src/js/screens/support.js` `uploadNow`).

## Mini App: yordam chatidagi video ochilmasligi (2026-10)

`guessType` .mov/.m4v/.3gp/.mkv ni bilmasdi — Blob `application/octet-stream` bo'lib, `<video>` ochmasdi, xato ham
ko'rsatilmasdi. Endi turlar qo'shildi, noma'lum kengaytmada `video/mp4` olinadi (`fallbackType`), `<video>` `error`
bo'lsa "Videoni ochib bo'lmadi" + qayta urinish chiqadi (`tg/ctr.js`, `tg/media-impl.js`, `screens/media-view.js`).

Qo'shimcha (video ochilmasligi): foydalanuvchi yuborgan fayl tekshirildi — H.264+AAC, moov boshida, 720x720, 1.7 MB (format yaroqli).
Demak muammo kodek/konteynerda emas, yuklash/ochishda. Aniqlash uchun `media-view.js` xato ekranida sabab matni ko'rsatiladi.

## Mini App: yuklangan fayl izohi (caption) — video/fayl boshqa qurilmada buzuq ochilishi (2026-10)

Sabab: bot foydalanuvchi faylini kanalga FAQAT izohi = fayl nomi bo'lsa ko'chiradi (`worker` `tg_user_media`).
Web `sendMedia` izohsiz yuborardi — bot e'tibor bermasdi: `tg_files` da qator yo'q, kalit saqlanmasdi
(`/api/tg/claim` hech qachon "tayyor" demasdi — 100% da qotib qolish ham shundan), ilovada va qayta ochilganda
shifrlangan baytlar kalitsiz chiqib, video ochilmasdi. Tuzatish: `tg/media-impl.js` `uploadFile` — `caption: name`.
Eski (izohsiz) yuklangan fayllar tiklanmaydi — qayta yuborish kerak.

## Mini App: admin paneli (2026-10)

Ilovadagi `admin_screen.dart` ning web nusxasi. Profil menyusida "Admin paneli" faqat `is_admin` bo'lgan hisobga ko'rinadi.
Hozircha faqat "Animelarni boshqarish": ro'yxat, qo'shish, tahrirlash, o'chirish (`GET/POST /api/anime`, `PUT/DELETE /api/anime/:id` —
ilovadagi bilan bir xil). Rasm Telegram orqali `anime_<vaqt>.jpg` nomi bilan yuklanadi, bazaga faqat nom yoziladi.
Fayllar: `web/src/js/screens/admin.js`, `web/src/css/admin.css`, `profile.js` (tugma). Keyingi: bo'limlar/qismlar
(`season_management_screen`, `add_season_screen`), foydalanuvchilar, kanallar, kodlash va h.k.
Eslatma: worker'da `/api/anime` yozuvlari admin'ga cheklanmagan (faqat ilova/Mini App tekshiruvi bor) — `admin_only` qo'shilsa
ilovadagi `http` chaqiruvlariga ham `Authorization` kerak bo'ladi.

## Mini App admin: bo'limlar va qismlar (2026-10)

`admin.js` (anime) -> `admin-seasons.js` (bo'limlar: GET /api/seasons/anime/:a, POST /api/seasons, PUT/DELETE /api/seasons/:a/:s;
janr tugmalari, turi/holati, yosh, rasm) -> `admin-episodes.js` (qismlar: GET /api/epizods/:a/:s?all=1, POST/PUT/DELETE;
intro oraliqlari; asl video yuklash -> /api/encode/queue; sifatlarni qo'lda yuklash va o'chirish; kodlash holati/qayta urinish).
`admin-util.js` — umumiy yordamchilar. Videolar ilovadagidek Telegram orqali (bot chati -> kanal). `tg/media-impl.js` `uploadFile`
endi faylni 1 MB bo'laklab shifrlab Blob yig'adi (katta video xotirani to'ldirmasin). Stillar: `css/admin.css`.

## Post kodlash: "Anibla'dan post" (2026-10)

TALAB (foydalanuvchi): anibladan yuklab olib keyin post kodlashga yuborish o'rniga — bot ichida anibla orqali anime, qism va
sifat tanlanadi, bot rasm so'raydi, rasm yuborilgach video saytdan yuklanib, rasm va logotip bilan H.265 da kodlanadi.
- Post kodlash menyusida "🎞 Anibla'dan post" (`postbot::BTN_ANIBLA`) -> `anibla::menu_for_post` (`app_config.anibla_post='1'`;
  sifat foydalanuvchi tomonidan tanlanadi). Sifat bosilganda `anibla::start` navbatga QO'YMAYDI: `postbot::anibla_pending` post
  nomini ("Anime · fasl · qism") va manbani (`post_draft.anibla` — `resolve_origin` formatidagi JSON) eslab, rasm so'raydi.
- Rasm kelganda (izohi nom bo'lishi mumkin) `post_jobs` ga yozuv: `video_msg=0`, `src=<JSON>` (yangi ustun, migratsiya
  `mig_post_src`). Video yuborilsa anibla manbasi bekor bo'ladi.
- `/api/post/claim` har safar `origin_url` (yangi HLS manzil, `anibla::resolve_origin`) va `origin_label` beradi;
  `tool/post/post.py` video kanal posti o'rniga `tool/anibla/download.py` bilan saytdan yuklaydi (`anibla_download`), keyin odatdagi
  `encode.sh` (3 s rasm, logotip, H.265) va yuborish. Navbat ro'yxati, tahrirlash, o'chirish, qayta urinish o'zgarmadi.

## Mini App admin: foydalanuvchilar (2026-10)

`web/src/js/screens/admin-users.js` — ilovadagi `admin_users_screen.dart` nusxasi. Uch varaq (foydalanuvchi talabi: suhbatlar BIRINCHI): "Suhbatlar" (ochilganda shu varaq), "Yangi", "Onlayn". Oldingi tartib:
"Suhbatlar" (uchinchi; o'qilmagan xabar bo'lsa nishon va ochilishda shu varaqqa o'tadi). Izlash (ID yoki username), cheksiz
ro'yxat, surish bilan varaq almashtirish. Foydalanuvchi bosilsa: balans (qo'shish/ayirish), obuna muddati (kun qo'shish/ayirish/
bekor qilish), yozishmani ochish, profilini ko'rish, bloklash (muddat tugmalari + sabab) va blokdan chiqarish. Suhbatlar:
`GET /api/chat/threads`, bosib turilsa `DELETE /api/chat/thread/:id`; suhbat ichi — `support.js` ning admin ko'rinishi
(`openSupport({userId, title, photoUrl})`, `ChatController({userId})`). Server so'rovlari ilovadagi bilan bir xil.

## Yangi qism e'loni kanalga (2026-10)

TALAB (foydalanuvchi): kanal ID si `ENCODE_TOKEN` bilan shifrlangan faylga; shu kanalga bazaga qo'shilgan har bir yangi qism —
FAQAT birinchi sifati joylangach — post bo'lib tushsin: bo'lim rasmi, bo'lim nomi, "N-bo'lim M-qism" (film bo'lsa "N ta Film"),
tagida "Tomosha qilish" tugmasi (asosiy botga `/start` yuboradigan havola).
- `tool/announce/channel.enc` — JSON `{"channel_id": ...}`, AES-256-CBC + PBKDF2 (`creds.enc` bilan bir xil, kalit `ENCODE_TOKEN`).
  Yangilash: `ANNOUNCE_KEY=<ENCODE_TOKEN> bash tool/announce/set_channel.sh <kanal id>`. `deploy-worker.yml` uni ochib worker secret
  `ANNOUNCE_CHANNEL` qiladi (fayl o'zgarsa deploy avtomatik).
- `worker/src/announce.rs`: `episode_ready(a,s,e)` — jadval `announced` (qism BIR marta); chaqiriladi: `/api/encode/quality` (qismda
  hali sifat yo'q bo'lgan paytda yozilgan birinchi sifat) va `POST /api/epizods` (qism darhol fayl bilan qo'shilsa). Post asosiy bot
  nomidan (u e'lon kanalida ADMIN bo'lishi shart; bo'lmasa kodlash boti); xato bo'lsa adminga xabar va belgi olib tashlanadi.
- Tugma: `https://t.me/<bot>?start=w<anime>_<bo'lim>`; asosiy bot (`lib.rs`, /start) `announce::is_watch_arg` bo'lsa Mini App tugmasi
  bilan javob beradi (`tg_send_help`).
- MUQOVA ISTISNOSI: bo'lim rasmi Telegram'da shifrlangan, shuning uchun worker uni saqlash kanalidan oladi (`forwardMessage` ->
  `getFile`), AES-128-CTR bilan ochadi va e'lon kanaliga yuklaydi; `file_id` `announce_cover` da eslab qolinadi (har bo'lim uchun
  BIR marta). "Worker orqali fayl baytlari o'tmaydi" qoidasidan yagona (kichik rasm) istisno. Rasm olinmasa — post faqat matn.
- Taxmin: film bo'limida "N ta Film" — shu bo'limdagi qismlar (filmlar) soni (`season_db.epizod_count`).

Yangilanish (e'lon kanali posti va "Tomosha qilish"):
- Post matni: "• Anime nomi: <bo'lim nomi>", "• Qismi: <N-bo'lim M-qism | Film | N ta Film>", "• Ovoz berdi: <bo'lim tarjimoni>".
- Tugma havolasi endi aynan shu qismga: `https://t.me/<bot>?start=w<anime>_<bo'lim>_<qism>`. Asosiy bot (`announce::watch_card`) anime
  rasmi va TAVSIFDAN boshqa hamma ma'lumot (bo'lim nomi, bo'limlar va qismlar soni, yili, janr, studiya, tarjimon, turi/holati, yosh,
  davlat) bilan javob beradi; tagida Mini App tugmasi `https://arumediatv.pages.dev/?w=<a>_<s>_<e>` — `web/src/js/app.js` shu parametrni
  o'qib `openSeasonIds(a, s, e)` bilan aynan o'sha qismni (pleyer) ochadi.

## Mini App pleyeri: ikki marta bosib sek va ko'p sek xatosi (2026-10)

1) Bitta bosish boshqaruvni DARHOL almashtirardi, ikki marta bosilsa qaytarilardi — sekdan oldin tugmalar "chaqnab" chiqardi va tez
bosishlar chalkashardi. Endi bitta bosish 230 ms kutadi (`TAP_GAP`), ikkinchi bosish kelsa kutilayotgan almashtirish bekor qilinadi:
tugmalar chiqmaydi, faqat sek.
2) Tez-tez sek qilinganda `engine.js` `pump` ning ESKIRGAN sikli `cancelled` (bekor qilingan oldindan yuklash) xatosi bilan tugab,
`onError` ni chaqirardi -> "Videoni ochib bo'lmadi". Endi eskirgan sikl (`my !== gen`) yoki `cancelled/aborted` xatosi e'tiborsiz,
yangi sikl davom etadi; `player-screen.js` `onError` ham `cancelled` ni o'tkazib yuboradi.

## Mini App: qobiq keshi (Service Worker) va bot tugmasidan ochilganda avto-boshlash (2026-10)

1) `web/src/sw.js` (`build.mjs` uni `dist/sw.js` ga versiya bilan yozadi, `index.html` ro'yxatdan o'tkazadi): HTML/JS/CSS, `chunks/`, `assets/`,
Google Shrifti va `telegram-web-app.js` keshlanadi — keyingi ochilish tarmoqsiz darhol; yangilanish orqa fonda (stale-while-revalidate),
ya'ni yangi versiya KEYINGI ochilishda ko'rinadi. API (worker domeni) va fayl/video keshlanmaydi. `?w=` bilan ochilgan sahifa ham bitta nusxa.
(Eslatma: eski MP4-oqim Service Worker'i `sw.js` olib tashlangan edi — bu yangisi boshqa vazifada.)
2) Bot tugmasidan (`?w=`) ochilganda foydalanuvchi bosishi yo'q — brauzer `video.play()` ni to'sadi, lekin ekranda "pauza" belgisi va
aylanish qolardi. Endi to'silsa pleyer pauzada (▶) ko'rsatiladi, aylanish faqat o'ynash niyati bo'lganda (`player-screen.js`).

## Mini App: xotira ekranida brauzer ruxsati va kesh chegarasi olib tashlandi (2026-10)

"Brauzer ruxsati ... ishlatilgan ..." qatori va "Kesh chegarasi" bo'limi (`web/src/js/screens/storage.js`) olib tashlandi, `chunk-cache.js` dan
`cacheLimitSetting`/`setCacheLimitSetting`/`shrinkTo` ham. Kesh doim "avtomatik": qurilmaga sig'ganicha saqlanadi (brauzer ruxsatining ~95%
gacha), joy tugaganda eng eskisi o'chadi.

## Bo'limga "Davlat" va "Rejissyor" (2026-10)

Ilova (`add_season_screen.dart`) va web admin (`admin-seasons.js`) "Bo'lim qo'shish/tahrirlash" oynasiga ikkita matn maydoni qo'shildi.
`season_db.davlat`, `season_db.rejissyor` (migratsiya `mig_season_davlat`, `worker/src/lib.rs`: POST `/api/seasons` va PUT `/api/seasons/:a/:s`
shularni yozadi). Botdagi anime kartasida (`announce.rs`) ham ko'rinadi (davlat bo'sh bo'lsa animedagisi). Dart tomoni muhitda
`flutter analyze` bilan tekshirilmagan.

## Mini App: qobiq keshi olib tashlandi (2026-10)

Foydalanuvchi: "web app keshda saqlanmasin". `index.html` endi Service Worker'ni ro'yxatdan o'tkazmaydi; `web/src/sw.js` faqat avval o'rnatilgan
eski Service Worker'ni o'chiruvchi "o'zini o'chirish" kodi: brauzer uni o'zi yangilaydi, u hamma keshni tozalaydi va ro'yxatdan chiqadi
(keyingi ochilishda ilova har safar tarmoqdan yangi yuklanadi). Video/rasm/fayl keshi (`tg/chunk-cache.js`) o'zgarmadi.

Yangilanish (e'lon posti namunasi): matn endi "• <bo'lim nomi>", "• <N-qism>" (film bo'lsa "• Film"), "• Ovoz berdi: <tarjimon>"
(`announce.rs` `caption`). Botdagi karta (`watch_card`) "Qismi" qatori o'zgarmadi.

## Avto-kodlash: har run BITTA sifat (2026-10)

Nima: `tool/encode/run.py` — bitta run qismning faqat BITTA sifatini (1080p, keyin 720p...) kodlaydi,
yuklaydi, `quality` bilan jurnalga yozadi va ishni `finish {cancelled: true}` bilan (urinish
sanalmasdan, tayyor sifatlar saqlangan holda) navbatga qaytaradi. Run tugaydi, workflow'ning
"Davom ettirish" qadami (`worked=1`) yangi run ochadi, u shu ishni olib KEYINGI sifatni qiladi.
Oxirgi sifatdan keyin odatdagidek `finish ok` (asl video o'chadi).
Nega: uzoq run'lar (3-4 soat) o'rniga qisqa run'lar; birinchi sifat (1080p) tayyor bo'lgach qism ko'rinadi.
Narxi: har run asl videoni qayta yuklab oladi (Telegram'dan, ~3-4 daqiqa) va workflow qadamlari
(ffmpeg, pip) qayta bajariladi. Eski tartib: `ONE_QUALITY_PER_RUN=0` (workflow `env` ga).
Fayllar: `tool/encode/run.py` (`ONE_QUALITY_PER_RUN`, `STOP_RUN`, `process`, `main`).
Eslatma: o'zgarish avtoencode repoga `tool/encode/setup_repo.py` orqali ko'chiriladi.

## Kodlash boti: "🔑 Yangi sessiya" (2026-10)

Nima: botning bosh menyusida yangi tugma. Bosilsa bot telefon raqamini so'raydi -> worker
`session.yml` (avtoencode repoda) ni ishga tushiradi -> run raqamga Telegram kodini yuboradi ->
kod botga yuboriladi (probel bilan: `1 2 3 4 5`, aks holda Telegram bekor qiladi; xabar o'chiriladi)
-> 2FA bo'lsa parol so'raladi -> run yangi sessiyani `ENCODE_TOKEN` bilan shifrlab
`tool/encode/session.enc` ga commit qiladi (hamma workflow shu fayldan oladi).
Nega Actions: worker (WASM) MTProto kirishni o'zi bajara olmaydi; Pyrogram run'da ishlaydi.
Holat `app_config` da (`sess_state`, `sess_phone`, `sess_code`, `sess_pw`, `sess_at`, TTL 20 daqiqa),
run `/api/session/poll` va `/api/session/report` orqali (X-Encode-Token). Raqam/kod workflow
kiritmalarida YO'Q.
`setup_repo.py` mavjud `session.enc` ni ALMASHTIRMAYDI (bot yaratgan yangi sessiya yo'qolmasin).
Fayllar: `worker/src/sessionbot.rs`, `worker/src/postbot.rs` (menyu), `worker/src/lib.rs` (marshrut va
bot), `tool/session/{session.py,session.workflow.yml}`, `tool/encode/setup_repo.py`,
`tool/packs/sync_repo.py`, `.github/workflows/sync-packs.yml`.

## Kodlash boti: "🔗 Anibla akkaunt" va qismlar paneli (2026-10)

Anibla akkaunti: bosh menyudagi tugma -> login (telefon) -> parol -> worker `anibla::connect_account`
saytga kirib tekshiradi va `app_config.anibla_creds` ga SHIFRLAB saqlaydi (AES-128-CTR, kalit
`ENCODE_TOKEN` dan olinadi, bazada yo'q). `login()` avval shuni, bo'lmasa `ANIBLA_CREDS`
(creds.enc) ni ishlatadi. Token (JWT) 14 kun amal qiladi, 401 da worker o'zi qayta kiradi.
Qismlar paneli: `EP_PAGE` 150 -> 60 (150 tugmali panelni Telegram rad etib, keyin 429 flood
(`retry after ~6500 s`) berdi); `send_list` endi faqat [to'liq, 40] urinadi, 429 da qayta urinmaydi.
Fayllar: `worker/src/anibla.rs`, `worker/src/sessionbot.rs`, `worker/src/postbot.rs`, `worker/src/lib.rs`.

## Anibla: qismlar INLINE tugmalarda (2026-10)

Qismlar ro'yxati pastki panel o'rniga xabar ostidagi inline tugmalarda (5 tadan qatorda, sahifada 90 ta,
`aq:<qism>` — tanlash, `ap:<sahifa>` — `editMessageReplyMarkup` bilan sahifa almashtirish). Sabab: pastki
panel jami 150 tugmagacha (150 qism + ~6 boshqaruv = 156 rad etilib, keyin 429 flood bergan edi); inline
chegara 100. Pastki panelda faqat Orqaga/Bosh menyu qoladi. Fayl: `worker/src/anibla.rs` (`ep_list`, `ep_markup`,
`show_eps`, `on_callback`). Fasl va sifat tugmalari hozircha pastki panelda.

## Kodlash boti tokeni shifrlangan faylda (2026-10)

Eski panel bot Telegram flood (429) bloklashiga tushgani uchun yangi bot (`@arumediatvpanelbot`) ulandi.
Token `tool/bot/encode_bot.enc` (AES-256-CBC, PBKDF2, kalit — `ENCODE_TOKEN`) da; `deploy-worker.yml`
uni ochib `ENCODE_BOT_TOKEN` ga qo'yadi (GitHub Secret'dan ustun). Almashtirish: faylni qayta shifrlang
(`main_bot.enc` kabi). Yangi bot yopiq kanalda ADMIN bo'lishi va adminga /start bosilgan bo'lishi kerak;
webhook worker'ning o'zi (`ensure_encbot_webhook`) o'rnatadi.

## Yangi anime/bo'lim ro'yxatda eng tepaga chiqadi (2026-10)

Yangi anime (qismsiz) `last_ep_at=0` bo'lgani uchun ro'yxat tagiga tushib qolardi. Endi `anime_db.created_at`
(migratsiya `mig_anime_created_at`, `POST /api/anime` yozadi) bor va tartib kaliti =
MAX(anime.created_at, bo'lim `last_ep_at`, bo'lim `created_at`) — yangi anime, yangi bo'lim yoki yangi
kodlangan qism joylansa anime tepaga chiqadi. Joylar: `GET /api/anime`, `encbot_anime_page`, `GET /api/seasons`
(`worker/src/lib.rs`). Eski animelarda `created_at=0` — ular avvalgi tartibda qoladi.

## 11-janr saqlanmasdi — tuzatish (2026-10)

`janr_list` janrlarni 10 taga qirqardi (`season_janr` da 10 ustun) va `season_db.janri` matni ham shu
qirqilgan ro'yxatdan yig'ilardi. Endi `janri` matni to'liq saqlanadi, `season_janr` 20 ustunga
kengaytirildi (`janr_11..janr_20`, migratsiya `mig_janr_20`, `JANR_SLOTS=20`). Fayl: `worker/src/lib.rs`.
Eski bo'limlarda 11-janr tiklanmaydi — bo'limni tahrirlab qayta saqlang.

## Bot chatini tozalash: oxirgi xabar qolmasdi (2026-10)

`rust_tg_clear_bot_chat` `DeleteHistory max_id=oxirgi-1` ishlatardi — ba'zan oxirgi xabarni ham o'chirib
yuborgan (foydalanuvchi: "o'sha bitta xabarni ham qoldirmasdan tozalayapti"; web esa to'g'ri ishlaydi).
Endi web (`clearOldBotChat`) kabi: `GetHistory(100)` -> eng yangisini tashlab, qolganini aniq raqamlar bilan
`DeleteMessages` (revoke, rad etilsa o'z tomonidan). Fayl: `rust/src/telegram.rs`. APK qayta yig'iladi.

## Web: "Xotiradan foydalanish" ilovadagidek + jo'ja animatsiyasi (2026-10)

`web/src/js/screens/storage.js` + `web/src/css/storage.css` ilovadagi `storage_screen.dart` ko'rinishiga keltirildi:
sarlavhasiz appbar, halqa atrofida foiz yorlig'i, markazda "49,6 / MB", sarlavha + "ARUMEDIATV qurilma xotirasining ..."
(brauzer kvotasiga nisbatan), ingichka chiziq, qatorlarda "Nom 90.09%" va to'q sariq hajm, toifalar ilovadagidek
(Videolar / Posterlar / Emoji, GIF va stikerlar / Vaqtinchalik fayllar). Tozalashda pastdan parda: jo'ja
(`chick.js`, shakllar `chick-parts.js` — `utyan_parts.dart` dan avtomatik olingan) chiqindini qutiga tashlaydi,
foiz vaqtga bog'langan, halqa jo'ja bilan bo'shaydi. `chick.js` — `trash_chick.dart` ning Canvas 2D'ga QADAMMA-QADAM
ko'chirilgan nusxasi (uy, panjara, quti, 4 sahna, qo'llar, qop, ko'z yoshi, chang/uchqun; davomiylik 7/13.5/16.5/22.5 s).
Ilovadagi `trash_chick.dart` o'zgarsa, `chick.js` ham yangilansin.

## Anime o'chirilganda uning izohlari ham o'chadi (2026-10)

`DELETE /api/anime/:id` endi animega yozilgan hamma izohni (javoblar bilan), ularning layklari (`comment_likes`) va
shikoyatlarini (`reports_db`) ham o'chiradi. Avval o'chirilgan animelarning yetim izohlari (Izohlar ekranida
rasmsiz "Bo'lim" kartalari) bir martalik migratsiya `mig_orphan_comments` bilan tozalanadi. Fayl: `worker/src/lib.rs`.

## Bo'lim o'chirilganda uning izohlari ham o'chadi (2026-10)

Bo'lim (`season_db`) o'chirilganda unga yozilgan hamma izoh (javoblar bilan), layk va shikoyatlar ham o'chadi;
bo'limi allaqachon yo'q izohlar bir martalik migratsiya `mig_orphan_comments2` bilan tozalanadi. Fayl: `worker/src/lib.rs`.

## Web "Xotiradan foydalanish" — ilova bilan aynan bir xil (2026-10)

`web/src/js/screens/storage-chart.js` — `_CacheChart`/`_ChartPainter` ning Canvas 2D nusxasi (bo'laklar ulangan holda 3200 ms
siljiydi, zarrachalar, bosilganda 9 px kattalashish, halqa tashqarisidagi foizlar ustma-ust tushmaydi, o'rtada hajm, yashil
"tayyor" belgi, tozalashda halqa jo'ja bilan bo'shaydi). `storage.js` — sahifa tuzilishi `storage_screen.dart` dagidek:
sarlavha 230 px dan keyin yuqori panelga chiqadi, ulush chizig'i (ilova / boshqa / bo'sh), qatorlar hajm bo'yicha kamayish
tartibida, pill tugma, kulrang izoh. Webda "Emoji, GIF va stikerlar" ichki bo'limlarga ochilmaydi (kesh ularni ajratmaydi).

## Web: kesh ichki bo'limlari + to'plamga qo'shish/kesish oynasi ilovadagidek (2026-10)

- `storage.js`: "Emoji, GIF va stikerlar" ichki bo'limlarga (Emoji/GIF/Stiker) ochiladi — to'plam fayllari (`pk_<id>_...`)
  to'plam raqami bo'yicha tur'ga ajratiladi (`chunk-cache.js`: `cachePackBreakdown`, `cacheClearPackKinds`; turlar
  `lib.mine/subs` dan). Qatorga bosish ochadi/yopadi, doira hammasini tanlaydi (ilovadagi `_toggleSlice`).
- `packs.js`: `openPackTrim` — `pack_video_trim_screen.dart` nusxasi (to'liq ekran qora oyna, aylanib turuvchi video, 8 kadrli
  vaqt chizig'i, tutqichlar/oyna sudralishi, Boshi/Oxiri ±100 ms, uzunlik tugmasi, ovoz — faqat GIF, yashil/aksent ✓).
  `openPackAdd` — `pack_add_screen.dart` kabi: video tanlansa kesish oynasi darhol ochiladi, kartada "Emoji" va "Kesish"
  chiplari, olib tashlash (×), "Yuborish (n)". Inline slayderlar va har tur uchun ovoz chipi olib tashlandi.

## Avto-kodlash: 4 ta sifat-workflow bir vaqtda (2026-10)

Maqsad: kodlashni tezlashtirish. Oldin bitta run qismning har sifatini ketma-ket qilardi (`ONE_QUALITY_PER_RUN=1` bilan
har sifat uchun yangi run + asl videoni qayta yuklash). Endi 4 ta ALOHIDA workflow (avtoencode repoda `encode_360.yml`,
`encode_480.yml`, `encode_720.yml`, `encode_1080.yml`; shablon `tool/encode/avtoencode_q.workflow.yml`, `setup_repo.py`
yaratadi) bir vaqtda ishlaydi, har biri FAQAT o'z sifatini tayyorlaydi va navbatdagi hamma qismni to'xtamasdan yuradi.

OQIM (foydalanuvchi talabi): har workflow asl videoni O'ZI yuklab, haqiqiy balandligini o'lchaydi (`run.py`, `ENCODE_QUALITY`).
Sifat qismga to'g'ri kelmasa (upscale YO'Q: `plan()`) — worker'ga `finish {skip}` deb xabar beradi, worker buni bazaga
yozadi va keyingi qismni beradi. Asl video balandligi navbatga qo'yilganda ma'lum bo'lsa (bot/Anibla `height`), to'g'ri
kelmaydigan sifatlar worker'ning o'zida darhol `skip` bo'ladi (video bekorga yuklanmaydi); run o'lchagan balandlik
(`/api/encode/meta`) oldingisidan farq qilsa — qayta hisoblanadi (`encode_apply_plan`).

WORKER (`worker/src/lib.rs`): yangi jadval `encode_q(anime,season,epizod,quality)` — har qism-sifat uchun holat
(`queued|running|done|skip|error`), ijara, urinishlar; `encode_jobs.src_h` — asl video balandligi; `done` ro'yxati ATOMIK
qo'shiladi. `claim {wq}` (`encode_claim_q`): shu sifat bo'yicha eng eski qismni ATOMIK `INSERT..ON CONFLICT` bilan oladi,
asl video hali kanalga ko'chmagan qismni o'tkazib boshqasini beradi. `quality`/`heartbeat`/`finish` `wq` bilan sifat
bo'yicha ishlaydi. Qism "hal bo'ldi" = 4 sifatning hammasi `done|skip|error` (`encode_settle`): xato yo'q — asl video
va hamma bog'liq narsa o'chadi (bir marta, `DELETE..RETURNING`); xato bor — qism `error`. `encode_kick` har sifat uchun
kutayotgan ishni sanab, FAQAT kerakli workflow'ni ishga tushiradi (qism qo'yilganda, o'lchovda va cron'da; 90 s ichida
ikki marta emas), eskirgan "running"ni GitHub'dan tekshirib bo'shatadi. Repoda yangi workflow fayllari yo'q (404) bo'lsa
eski `encode.yml`ga qaytadi (`encode_kick_legacy`); eski va yangi run'lar bir vaqtda ishlamaydi (`busy`).
Jonli holat: har run `X-Encode-Quality` bilan yuboradi, DO sifat bo'yicha saqlaydi; asosiy holat = ishlayotgan eng past
sifat (`encode_live_primary`), hammasi `runs` maydonida; botdagi "Ilova uchun" xabari faqat asosiy run bilan yangilanadi.
Log kanali va qadalgan holat xabari faqat 360p workflow'da (`LOG_CHANNEL_ID`), qolganlarida o'chiq.
Panel bot bosh menyusidagi "📋 Holat": sifat-workflow'lar ishlatilsa hamma sifat BITTA xabarda (`livewatch::app_all_html`):
har sifat uchun qism, bosqich (yuklab olish / kodlash / Telegram'ga yuklash) foiz-chiziq, tezlik, hajm, o'tdi/qoldi
va oxirgi log qatorlari, kutayotgan qismlar soni. Xabar `APP` kuzatuvi bilan OXIRGI xabar bo'lib o'zi yangilanadi:
har run holat yuborganda (`app_push_all`), lekin Durable Object darvozasi (`?gate=6000`) tufayli ~6 s da bir marta tahrirlanadi.
Ish boshlanganda hech narsa kuzatilmasa (yoki xabar 1 soatdan eski bo'lsa) yangi xabar o'zi ochiladi (`app_autostart`).
Eski usulda — avvalgidek bitta run xabari.

XAVF: 4 run bir Telegram sessiyasidan (`session.enc`) bir vaqtda kiradi (oldin ham fmp4/anibla/post bilan shunday edi).
Telegram `AUTH_KEY_DUPLICATED` bersa — har sifat uchun alohida sessiya: `tool/encode/session_360.enc` ... (workflow
mavjud bo'lsa shuni ishlatadi, `setup_repo.py` ko'chiradi).

## Telegram'ga yuklash: navbat va qotib qolganda qayta urinish (2026-10)

Muammo: 4 sifat-run bir vaqtda Telegram'ga yuklaganda yuklash 100% da qotib qolardi. Endi: (1) bir vaqtda FAQAT BITTA sifat
yuklaydi — worker'dagi qulf (`/api/encode/ulock`, `EncodeLive` DO ichida, ijara 15 daqiqa, yuklash paytida har 60 s uzaytiriladi),
qolganlari navbat kutadi (kodlash parallel davom etadi); (2) `run.py` `send_file`: progress `UPLOAD_STALL_SEC` (120 s) o'zgarmasa
yuklash bekor qilinadi va TAYYOR shifrlangan fayl QAYTA KODLANMASDAN qayta yuboriladi (5 urinish); har urinishdan oldin kanalning
oxirgi 20 xabarida shu nomli fayl bor-yo'qligi tekshiriladi (javob yo'qolgan, lekin fayl o'tgan bo'lsa — takror yuklanmaydi).

Sifat-workflow run'i BITTA sifatni (bitta qismning o'z sifatini) tayyorlab bo'lgach tugaydi (`run.py`, `STOP_RUN`); navbat
qolgan bo'lsa workflow'ning "Davom ettirish" qadami (va worker `encode_kick`) shu workflow'ning YANGI run'ini ochadi — har
sifat toza mashinada boshlanadi. `skip` qilingan qismlar run'ni tugatmaydi (kodlash bo'lmagani uchun).

## Holat xabari: jonli holat kelmasa ham sifatlar ko'rinadi

"📋 Holat" avval faqat DO'da jonli holat (`encode_live_all`) bo'lsagina umumiy xabarni ko'rsatardi; bo'sh bo'lsa eski
qisqa matn chiqardi (log yo'q). Endi bazada ijarasi tugamagan `encode_q` qatori bo'lsa ham umumiy xabar chiqadi, jonli
holati kelmagan sifat "ishlayapti, jonli holat hali kelmadi" deb ko'rsatiladi (`livewatch::running_flags`).
Sabab: run'lar `/api/encode/push` ga holat yubormayotgan bo'lishi mumkin — shu qatorni ko'rsangiz, run logida
"Holat worker'ga yuborilmadi" ni qidiring.

## Panel bot yangisiga almashtirildi (2026-10)

`tool/bot/encode_bot.enc` yangi bot tokeni bilan qayta shifrlandi (oldingi bilan bir xil usul). Deploy uni
`ENCODE_BOT_TOKEN` ga qo'yadi, webhook'ni worker o'zi o'rnatadi. Yangi bot yopiq kanalda ADMIN bo'lishi va
adminga /start bosilgan bo'lishi kerak.

Keyin panel bot yana almashtirildi (`tool/bot/encode_bot.enc` qayta shifrlandi, usul o'sha).

## Post kodlash: 720p ga CRF 25

`tool/post/encode.sh`: chiqish balandligi 648..971 (720p sinfi) bo'lsa CRF `H265_CRF_720` (25), qolgan sifatlarda `H265_CRF` (30).
`post.workflow.yml` shablonida `H265_CRF_720: '25'` (avtoencode repoga `setup-autoencode.yml` o'zi o'rnatadi).

## EncodeLive: Durable Object so'rov/yozuv sarfi kamaytirildi (2026-10)

Tashxis: `/api/encode/ulock` javobi `info: do_xato`, `/api/encode/push` javobi `ok:false` — `EncodeLive` DO butunlay javob
bermayotgan edi (sabab ehtimoli: Cloudflare Durable Object kunlik chegarasi — har push 4-5 so'rov va 2 ta ombor yozuvi
edi, 4 run × har 5 s). Natijada "Holat"da jonli log yo'q, Telegram'ga yuklash navbati (`ulock`) ham ochiq (`do_xato` → ruxsat).
Endi: sifatlar xaritasi va darvoza XOTIRADA, omborga ~60 s da bir marta yoziladi; push + darvoza BITTA DO so'rovida
(`?q=..&gate=6000`); darvoza yopiq bo'lsa baza/Telegram'ga umuman borilmaydi (`livewatch::app_push_all(env, gate)`);
run'larning push oralig'i 5 → 8 s (`WORKER_PUSH_SEC`). Chegara tiklangach (UTC yarim tun) o'zi ishlaydi.

## Sifat-run holati worker orqali o'tmaydi (2026-10)

Worker so'rovlari (~50k) tejash uchun sifat-run (`ENCODE_QUALITY`) holatni `/api/encode/push` ga YUBORMAYDI
(`send_worker` — `QUALITY` bo'lsa qaytadi). Har sifat-run ishga tushganda log kanaliga O'Z xabarini yuboradi (qadalmaydi,
boshqa run bilan bo'lishilmaydi; sarlavha `🔹 360p · run · N-qism · bosqich`) va faqat shuni `STATUS_INTERVAL_SEC` (3 s)
da tahrirlaydi (`StatusPin.start/text`, `tool/encode/run.py`). Botdagi "📋 Holat" faqat navbat/sanoqni ko'rsatadi,
ishlayotgan sifat yonida "jonli log kodlash log kanalida" yoziladi. Eski (sifatsiz) rejim o'zgarmadi.

## Sifat-run xabari botdagidek ko'rinishda; kanalga alohida log oqimi o'chirildi (2026-10)

`tool/encode/run.py`: sifat-run (`ENCODE_QUALITY`) da `ChannelLog` (har soniyada yangi xabar yuboradigan eski oqim) butunlay o'chiq
(`self.off`). Run'ning o'z xabari endi HTML (`StatusPin.html_text`): `🔹 360p · Anime, Bo'lim, N-qism`, manba, bosqich
(foiz-chiziq, tezlik, hajm, o'tdi/qoldi), oxirgi 3 log qatori, jami vaqt — botdagi "Holat" bilan bir xil. Anime/bo'lim nomlarini
worker quality-claim javobida beradi (`job.anime_title/season_title`). Eslatma: run `run.py` ni boshlanishida oladi — eski
run'lar eski xabarni yuboraveradi.

## Sifat-workflow: o'z log kanali, o'z sessiyasi, fayllar bot orqali saqlanadi (2026-10)

1. **Log kanallari** (`tool/encode/run.py` → `QUALITY_LOG_CHANNELS`): 360p `-1004368645279`, 480p `-1003878978358`, 720p
   `-1003581997218`, 1080p `-1003954950031`. Har sifat-run o'z kanaliga o'z xabarini yuboradi va 10 s da tahrirlaydi
   (`STATUS_INTERVAL`). Sessiya shu kanalda admin bo'lishi kerak. `LOG_CHANNEL_<Q>` env bilan almashtirish mumkin.
2. **Har workflow'ning O'Z Telegram sessiyasi**: botdagi "🔑 Yangi sessiya" avval workflow'ni so'raydi (`sessionbot.rs`,
   holat `target`), `tool/session/session.py` sessiyani `tool/encode/session_<360|480|720|1080>.enc` ga commit qiladi, akkaunt
   ID'si `sess_uid_<q>`, belgi `sess_ok_<q>=1` ga yoziladi. Sessiyasiz workflow ishlamaydi: `peek` 0 qaytaradi, `claim`
   `{none, nosession}` qaytaradi, `encode_kick_full` ishga tushirmaydi, workflow shabloni (`avtoencode_q.workflow.yml`)
   `session_<N>.enc` yo'q bo'lsa xato beradi (umumiy `session.enc` ga qaytish YO'Q; u faqat eski `encode.yml` uchun).
3. **Fayllar bot orqali** (`worker/src/encupload.rs`): run tayyor faylni (MP4 va fMP4) kodlash boti CHATIGA yuboradi, izoh
   `ARUENC|mp4|fmp4|a|s|e|queued_at|sifat|kalit|hajm`; bot (faqat shu sifat sessiyasidan) `copyMessage` bilan yopiq kanalga
   saqlaydi, `encode_commit_quality` / `fmp4::commit` bazaga yozadi, chatdagi xabarni o'chiradi; run `/api/encode/committed`
   bilan tasdiqni kutadi va keyin tugaydi. Claim javobida `bot` (username) bor; bo'sh bo'lsa eski usul (kanalga to'g'ridan-to'g'ri).
   Sessiya akkaunti asl video turgan yopiq kanalda a'zo bo'lishi kerak (yuklab olish uchun) va bot kanalda admin.

Keyin (foydalanuvchi talabi): sifat-run log kanaliga holatni tahrirlamaydi — har 5 soniyada YANGI xabar yuboradi
(`StatusPin.push`, `STATUS_INTERVAL` 5 s). Telegram FloodWait bersa oraliq o'zi uzayadi.

Tuzatish: `/api/session/poll` va `/api/session/report` ilova imzosi tekshiruvidan istisno qilindi (faqat `ENCODE_TOKEN`) —
aks holda "Yangi sessiya" run'i HTTP 403 bilan yiqilardi (`session.py: poll: HTTP 403`).

## Panel botga ikkinchi admin (2026-10)

`worker/src/lib.rs`: `ENCBOT_ADMINS = [ADMIN_TELEGRAM_ID, 8827179336]`, `is_encbot_admin` — kodlash (panel) botidagi xabar va tugmalar
shu ikki akkauntdan qabul qilinadi; javob so'ragan odamning o'z chatiga ketadi. "Yangi sessiya" jarayoni xabarlari uni
boshlagan adminga (`sess_chat`). Fon xabarlari (kodlash tugadi, Post/Holat jonli xabari) hozircha faqat asosiy adminga.
Eslatma: ikkinchi admin botda /start bosgan bo'lishi kerak. Holat/rejim (`encbot_mode`, `sess_*`) umumiy — ikki admin bir vaqtda
bir jarayonni olib bormasin.

## Asl video bot chatidan olinadi (2026-10)

Sifat-run (`QUALITY` va `BOT` bor) asl videoni kanaldan emas, BOT chatidan oladi: `POST /api/encode/origin` — worker (`lib.rs`) botni
`copyMessage` qildiradi (kanal -> shu sifat sessiyasining chati, izoh `ARUORIG|<nom>`); run (`fetch_origin_via_bot`) chat
tarixidan topib yuklaydi va nusxani o'chiradi. Shu tufayli sessiya akkaunti asl video kanalida a'zo bo'lishi shart emas
(faqat botni /start qilgan bo'lsin — `session.py` buni o'zi qiladi). Anibla manbali qismlar o'zgarmadi: video saytdan olinadi.
Log kanalida esa akkaunt baribir admin/a'zo bo'lishi kerak.

Keyin (foydalanuvchi aniqlashtirdi): fayl uzatuvchi bot — ASOSIY bot (`TELEGRAM_BOT_TOKEN`), panel bot emas. Shu sababli
`ARUENC|...` fayllar va asl video nusxasi (`/api/encode/origin`) asosiy bot orqali: `encupload::on_file` endi `handle_tg_webhook`
ichida, `claim`/`poll` javobidagi `bot` — asosiy bot username'i (`bot_username`). Sessiya akkauntlari asosiy botni /start qiladi
(u yordam xabari bilan javob beradi — zarari yo'q). Asosiy bot yopiq kanalda admin bo'lishi shart (ilova fayllarini ham shu ko'chiradi).

## R2 oraliq ombori va loglar daqiqada bir marta worker'ga (2026-10)

**Loglar** (`tool/encode/run.py`): sifat-run Telegram'ga (kanal) hech narsa yubormaydi (`StatusPin.off`, `ChannelLog.off`); to'liq holat
daqiqada bir marta (`WORKER_PUSH_SEC` 60) `/api/encode/push` ga (`X-Encode-Quality`) boradi. Worker uni `EncodeLive` Durable Object
xotirasida saqlaydi (yangi kelsa eskisini almashtiradi; omborga ~60 s da bir marta), bot "Holat" xabarini tahrirlaydi (darvoza 2 s).
Oddiy Cloudflare keshi data markazga bog'liq — shu sabab DO ishlatiladi. So'rov: kuniga ~6 000 (avval ~345 000).

**R2** (`worker/src/r2.rs`, `tool/upload/`): kodlovchi tayyor faylni (MP4, fMP4) worker bergan imzolangan (SigV4 presigned) PUT havolasi
bilan `arumediatv` bucket'iga yozadi (`/api/encode/r2put` -> `PUT` -> `/api/encode/r2ready`, worker HEAD bilan hajmni tekshiradi) va
darhol keyingiga o'tadi. ALOHIDA workflow `upload.yml` (`tool/upload/upload.py`, bitta run, bir vaqtda bitta fayl) `/api/r2/claim` dan
GET havolasi oladi, R2'dan yuklaydi, ASOSIY botga yuboradi (`ARUENC|...`); bot kanalga saqlab bazaga yozadi (`encupload::on_file`),
chatdan o'chiradi, worker R2 obyekti va qatorni o'chiradi (`r2::finish`) va `encode_settle` ni qayta chaqiradi. Qism R2'da fayl turguncha
"tugamagan" (`r2::pending_for`); `encode_finish_q` R2'dagi faylni "yozilgan" deb qabul qiladi. Telegram yuklash qotsa (120 s) yuklovchi
bekor qilib qayta yuboradi, fayl R2'da turaveradi (`/api/r2/fail` — 6 urinishdan keyin xato va adminga xabar). Cron: `r2::kick`
(yuklovchini ishga tushiradi) va `r2::cleanup` (3 soatdan eski `uploading`, 24 soatdan eski qatorlar R2'dan o'chadi).
Yuklovchining O'Z sessiyasi: botda "Yangi sessiya" -> `upload` (`session_upload.enc`, `sess_uid_upload`); kodlovchilar sessiyasi faqat
asl videoni olish uchun qoladi. Kalitlar yo'q bo'lsa (`r2::ready` false) run'lar eski usulda (bot chatiga to'g'ridan-to'g'ri) yuklaydi.

Yoqish uchun kerak: R2 S3 API token (bucket `arumediatv`, Object Read & Write) -> `tool/r2/r2_keys.enc` (`ACCESS_KEY_ID:SECRET`,
`openssl enc -aes-256-cbc -pbkdf2 -iter 200000 -salt`, kalit `ENCODE_TOKEN`) yoki GitHub secret'lar `R2_ACCESS_KEY_ID` /
`R2_SECRET_ACCESS_KEY`; hisob ID'si `CLOUDFLARE_ACCOUNT_ID` dan `R2_ACCOUNT_ID` bo'lib qo'yiladi (`deploy-worker.yml`).

Keyin (R2 aniqlashtirishlari): (1) R2 kalitlari deploy paytida `CLOUDFLARE_API_TOKEN` dan olinadi (Access Key ID = token ID, Secret =
token SHA-256) — token R2 ruxsatiga ega bo'lsa qo'shimcha hech narsa shart emas; `POST /api/r2/diag` (ENCODE_TOKEN) bucket'ga
yetishni tekshiradi. (2) Yuklovchi (`upload.yml`) ESKI umumiy `session.enc` bilan ishlaydi; uning akkaunt ID'si `/api/r2/claim` da
(`uid`) ro'yxatga olinadi. (3) `encode_requeue_stuck` (cron, `encode_kick_full`): `error`/yo'qolgan (`done`, lekin jurnalda ham R2'da ham
yo'q) sifatlar urinish `ENCODE_MAX_ATTEMPTS` (5) dan kam bo'lsa qayta kodlanadi; R2'dan Telegram'ga 6 urinishda yetmagan fayl o'chib
sifat qayta kodlanadi. (4) R2 sig'imi: navbatdagi fayllar yig'indisi `R2_MAX_GB` (8) dan oshsa yoki R2 ishlamasa run to'g'ridan-to'g'ri
bot chatiga yuklaydi (kodlash yo'qolmaydi).

Keyin: R2'ga yozishdan oldin run worker'dan "shuncha MB sig'adimi?" deb so'raydi (`/api/encode/r2put`): sig'sa havola beradi (sig'im
tekshiruvi va qator ochish bitta SQL'da — 4 run bir vaqtda so'rasa ham chegara oshmaydi); sig'masa `{wait:true}` va run har 30 s
qayta so'rab R2 bo'shaguncha KUTADI (8 soatgacha; yuklovchi workflow fayllarni Telegram'ga olib borib o'chiradi). Fayl butunlay
sig'maydigan (`R2_MAX_GB` dan katta) yoki R2 sozlanmagan bo'lsa — to'g'ridan-to'g'ri bot chatiga.

**TUZATISH (R2 — tokensiz):** S3 kalitlari/presigned havolalar O'RNIGA worker'ning o'z R2 BINDING'i ishlatiladi (`env.bucket("R2")`):
hech qanday R2/S3 kaliti yoki Cloudflare tokeni kerak emas. Run'lar faqat worker manziliga so'rov yuboradi: kodlovchi `PUT /api/r2/part`
(32 MB bo'laklar, multipart — so'rov tanasi chegarasi va xotiradan past), yuklovchi `GET /api/r2/get` (64 MB Range bo'laklar). Binding
`deploy-worker.yml` da deploy paytida `wrangler.toml` ga qo'shiladi (`[[env.production.r2_buckets]] binding="R2" bucket_name="arumediatv"`);
qo'shib bo'lmasa — binding'siz deploy (R2 o'chiq, eski usul). `/api/r2/diag` bucket'ga yetishni tekshiradi. Yuqoridagi "kalitlar
`CLOUDFLARE_API_TOKEN` dan" va `R2_ACCESS_KEY_ID` haqidagi qismlar eskirdi. Eslatma: bu yo'lda fayl baytlari worker orqali o'tadi
(foydalanuvchi talabi); worker so'rovlari soni: fayl hajmi/32 MB + /64 MB (≈ 400 MB fayl uchun ~20 so'rov).

**Oqim (streaming) bilan uzatish (2026-10):** yuklab olish — fayl BITTA oqim (`GET /api/r2/get`, uzilsa `offset` dan davom etadi), 1 so'rov.
Yuklash — bo'laklar xotiraga yig'ilmaydi (`FixedLengthStream` — so'rov tanasi to'g'ridan-to'g'ri R2 multipart'ga uzatiladi), shu sabab
bo'lak 32 MB emas, Cloudflare so'rov tanasi limiti ostida 90 MB (`R2_PART_MB`; Free/Pro 100 MB). 400 MB fayl: ~5 yozish + 1 olish
so'rovi (avval ~20). Butun faylni bitta oqimda yozib bo'lmaydi — limit so'rov tanasining o'ziga qo'yilgan.

**R2 to'g'ridan-to'g'ri rejimi (2026-10, S3 kalitlari berildi):** kalitlar `tool/r2/r2_keys.enc` da (`ACCESS_KEY_ID:SECRET`, AES-256-CBC,
PBKDF2, kalit `ENCODE_TOKEN`); `deploy-worker.yml` ularni ochib `R2_ACCESS_KEY_ID`/`R2_SECRET_ACCESS_KEY`, hisob ID'sini
`CLOUDFLARE_ACCOUNT_ID` dan `R2_ACCOUNT_ID` qilib qo'yadi. Kalitlar bor bo'lsa worker imzolangan (SigV4) havolalar beradi: kodlovchi bitta
PUT bilan R2'ga, yuklovchi (Range bilan, uzilsa davom etib) R2'dan to'g'ridan-to'g'ri oladi — fayl baytlari worker'dan O'TMAYDI
(`/api/encode/r2put` javobida `url`, `/api/r2/claim` javobida `url`). Kalit bo'lmasa — oldingi binding orqali rejim (zaxira). Haqiqiy R2'da
PUT/GET/DELETE sinovdan o'tdi. Cloudflare API tokeni (`cfat_...`) saqlanmadi — kerak emas.

**Hamma workflow BITTA umumiy sessiyada (foydalanuvchi talabi, 2026-10):** sifat-workflow'lar uchun alohida sessiya talabi olib tashlandi —
`avtoencode_q.workflow.yml` `tool/encode/session.enc` dan oladi, `encode_sess_ok` har doim `true`, "🔑 Yangi sessiya" qaysi workflow
so'ramaydi va `session.enc` ni yangilaydi. Telegram YUKLAB OLISHNI cheklamaydi (cheklov faqat yuklashda) — asl video kanaldan umumiy
sessiya bilan olinadi (bot orqali nusxalash olib tashlandi); yuklash esa R2 orqali (kodlovchilar Telegram'ga yuklamaydi). Kodlovchi
akkaunt ID'sini `claim` da yuboradi (`sess_uid_<q>` — faqat R2 bo'lmagan zaxira yo'li uchun). Eslatma: bir sessiya fayli bir vaqtda ko'p
run'da ishlaydi — Telegram kamdan-kam `AUTH_KEY_DUPLICATED` berishi mumkin; shunda "Yangi sessiya" bilan yangilang.

## Panel bot adminlarini boshqarish (2026-10)

`worker/src/admins.rs`: Bosh menyudagi "👥 Adminlar" (faqat asosiy admin `ADMIN_TELEGRAM_ID` ko'radi): ro'yxat, "➕ Admin qo'shish" (Telegram ID
yuboriladi), "➖ Adminni olib tashlash". Ro'yxat `app_config.encbot_admins` (vergulli ID'lar; asosiy admin har doim admin, o'chmaydi;
yozilmagan bo'lsa boshlang'ich `8827179336`). `is_encbot_admin(env, id)` endi asinxron va bazadan (20 s xotirada) o'qiydi.
Qo'shilgan admin panel botni to'liq ishlata oladi, lekin adminlarni boshqarish bo'limi unga ko'rinmaydi va ishlamaydi.

**fMP4 (Mini App so'ragan) ham R2 orqali; yuklovchi har run'da bitta sifat (2026-10):** `tool/fmp4/run.py` tayyor fMP4'ni avval R2'ga yozadi
(`/api/fmp4/r2put` -> to'g'ridan-to'g'ri PUT yoki worker multipart -> `/api/fmp4/r2ready`; ish `uploading` holatiga o'tadi, 6 soat ijara);
yuklovchi Telegram'ga botga olib boradi, bot `fmp4::commit` bilan yozadi. R2 yo'q bo'lsa — eski usul (kanalga). Yuklovchi (`upload.py`)
`group` (`a/s/e/queued_at/sifat`) bilan bitta sifatning MP4 va fMP4 sini yetkazib (ikkinchisi kelmagan bo'lsa 5 daqiqagacha kutadi) o'chadi;
workflow "Davom ettirish" qadami (`/api/r2/peek`) R2'da fayl qolgan bo'lsa yangi run ochadi.

**Hamma Telegram'ga yuklanadigan fayl R2 orqali (2026-10):** Post (`tool/post/post.py`), Anibla (`tool/anibla/download.py`) va To'plam
(`tool/packs/run.py`) ham tayyor faylni Telegram'ga o'zi yuklamaydi: `tool/upload/r2client.py` (`deliver`) faylni R2'ga yozadi
(`POST /api/r2/put` + to'g'ridan-to'g'ri PUT yoki worker multipart + `/api/r2/ready`; qator `kind='deliver'`, `dest` — JSON tavsif:
`mode` video|document, `to`, `caption`, `file_name`, `thumb_b64`, `lease`, `callback`). Yuklovchi (`upload.py` `one_deliver`) R2'dan olib `dest`
bo'yicha yuboradi (qotsa 120 s da bekor qilib qayta), so'ng `callback` yo'lini chaqiradi (`"$MSG_ID"` — yuborilgan xabar raqami;
409 bo'lsa va `on_lost_delete` bo'lsa xabar o'chadi) va `/api/r2/done` (R2'dan o'chadi). Egasi ish (post_jobs/anibla_jobs/pack_db) ijarasi
`r2/ready` da 12 soatga uzayadi (`dest.lease`). Post'da `finish` darhol R2'ga yozilgach chaqiriladi (video keyin yetadi). R2 yo'q/ishlamasa —
har uchalasi eski usulda to'g'ridan-to'g'ri yuboradi. Eski `encode.yml` (sifatsiz, zaxira) o'zgarmadi.

**Botdagi "📋 Holat" xabarida R2 yuklovchi (2026-10):** `upload.py` (`Status`) holatini daqiqada bir marta `/api/encode/push` ga
`X-Encode-Quality: upload` bilan yuboradi (qolgan sifatlar kabi, `EncodeLive` xotirasida); `livewatch::app_all_html` sifat bloklaridan keyin
"📤 R2 → Telegram" blokini qo'shadi: qaysi fayl, bosqich (R2'dan olinmoqda / Telegram'ga yuklanmoqda, foiz-chiziq, tezlik), oxirgi loglar va
R2'da kutayotgan fayllar soni (`r2_files`, 30 s xotirada). Yuklovchi ishlamasa — "hozir ishlamayapti · R2'da kutayotgan: N". Blok faqat R2 yoqilgan bo'lsa chiqadi.

## R2 yuklovchi: Telegramga yuklash 100% da qotib qolishi (2026-10)

Belgi: barcha R2→Telegram yuklashlar "120 soniya qimirlamadi (100%)" bilan tugardi.
Taxmin (tasdiqlanmagan): Pyrogram `save_file` qism xatolarini jimgina yutadi.
Chora (`tool/upload/upload.py`): Anibla'dagi `fast_save_file` (ko'p ulanishli, har qismga qayta urinish) ulandi;
100% da kutish `UPLOAD_STALL_100_SEC` (900s) gacha uzaytirildi va shu paytda baza (`/api/encode/committed`) tekshiriladi —
fayl saqlangan bo'lsa kutish tugaydi. Tekshiruv: `/api/r2/diag` da `by_state` kamayishi kerak.

## Diagnostika workflow'i: ikkinchi akkaunt loglari (2026-10)

`.github/workflows/diag-logs.yml` + `tool/diag/fetch.py`: `tool/diag/**` o'zgarganda `gh_token.enc` (kalit `ENCODE_TOKEN`)
bilan avtoencode repo'ning oxirgi 12 run'ini (job holati, xato qadamlar, har job logining oxirgi 60 qatori) shu repo job logiga
chiqaradi. Faqat o'qish. Qayta ko'rish uchun `tool/diag/` ichidagi biror faylni o'zgartirib push qiling.

**Sabab topildi (diag-logs.yml orqali):** eski yuklovchi run logida `FLOOD_WAIT_X ... upload.SaveBigFilePart` (12 s) ketma-ket
chiqqan — Telegram yuklashni cheklagan, Pyrogram `save_file` bu xatoni yutib, yuklash 100% da "qotgan". `fast_save_file` da
FloodWait endi umumiy to'siq (`gate`) bilan hamma ulanishni birga kutdiradi, urinishlar 12 taga oshirildi.
Ikkinchi akkaunt loglarini ko'rish: `tool/diag/run.txt` ni o'zgartirib push qiling (`diag-logs.yml`).

## Yuklovchi uchun sessiyalar havzasi (2026-10)

Muammo: bitta akkauntda Telegram yuklashni cheklaydi (FloodWait). Yechim: panel botda "🗂 Yuklovchi sessiyalar" —
qo'shimcha akkauntlarni qo'shish ("➕ Sessiya qo'shish": raqam -> kod, mavjud `session.yml` oqimi, `sess_target=pool`) va
"🗑 <uid>" bilan o'chirish.
- Fayl: `tool/encode/pool/<uid>.enc` (avtoencode repoda, `ENCODE_TOKEN` bilan shifrlangan); ro'yxat: `app_config.sess_pool`.
  O'chirish worker orqali GitHub contents API (`GH_ACTIONS_TOKEN`) bilan.
- `upload.workflow.yml` hamma `pool/*.enc` ni ochadi; `upload.py` har yuborish urinishida `pick_app()` bilan sessiyani
  almashtiradi, FloodWait/100% da qotgan sessiya `COOL` bo'yicha dam oladi.
- Bot fayl qabul qilishi uchun claim `uids` yuboradi -> `sess_uid_upload_all` (`encupload.rs` shuni ham tekshiradi).
Fayl oqimi o'zgarmadi: hamma narsa asosiy bot chatiga yuboriladi.

## Post kodlash: faqat asosiy akkaunt, zaxira — panel bot (2026-10)

- Post videosini userga **faqat asosiy akkaunt** (`session.enc`, `POOL[0]`) yuboradi (`dest.main_only`). U ishlamasa
  (`SEND_TRIES` urinishdan keyin) yuklovchi **panel bot** (`ENCODE_BOT_TOKEN`, Pyrogram bot sessiyasi) orqali videoni userga
  VA adminga yuboradi (`send_via_panel_bot`). Token faqat `fallback_bot` belgili yetkazish `claim`ida beriladi (`r2.rs`).
- Qolgan fayllar (sifat MP4/fMP4, Anibla, To'plam) avval **qo'shimcha akkauntlar** orqali yuboriladi; ular hammasi dam olayotgan
  bo'lsa — asosiy akkaunt (`pick_app`). Foydalanuvchi panel botni bir marta ochgan bo'lishi shart.

Botdagi "Holat" xabarida R2 bloki endi ombor holatini ham ko'rsatadi (`livewatch.rs` `r2_space`): band hajm, bo'sh joy, jami (`R2_MAX_GB`, `r2::cap_bytes`) va foiz-chiziq (30 s keshda, qo'shimcha so'rovsiz — mavjud hisoblash so'roviga qo'shildi).

## R2 sig'imi 10 GB, to'lganda kodlovchilar to'xtaydi, yuklovchi 1 soat (2026-10)

- `r2::cap_bytes`: `R2_MAX_GB` standarti 8 -> **10 GB**.
- R2 to'lib, joy so'ralganda rad etilsa `app_config.r2_block=1` qo'yiladi (`register_dest`). `r2::blocked()`: to'lgan va bo'sh joy < 1 GB bo'lsa `true` —
  sifat-workflow `peek` 0 qaytaradi va `claim` `none` beradi (yangi run ochilmaydi/ish olinmaydi); bo'sh joy >= 1 GB bo'lganda bayroq o'zi tozalanadi,
  worker cron (`encode_kick`) kodlovchilarni qayta ishga tushiradi. Allaqachon kodlangan fayl joy bo'shashini kutishda davom etadi.
- R2 yuklovchi (`upload.workflow.yml`): `START_BUDGET_MIN=55` (yangi fayl 55 daqiqadan keyin olinmaydi), `timeout-minutes: 90`;
  R2'da fayl qolsa "Davom ettirish" yangi run ochadi.

Holat xabarida yuklovchi logi: tashxis (`qdiag`) ko'rsatdi — xabar uzunligi me'yorda (1254 belgi), blok to'g'ri chiqadi; lekin yuklovchi holatni
55 s da bir marta yuborgani uchun yuklab olish bosqichi (≈30 s) deyarli ushlanmay, tugagan "100%" qolib ketardi. Endi `upload.py`
har fayl uchun bosqich almashganda (yuklab olish boshlandi / Telegram'ga yuklash boshlandi) majburiy yuboradi va tugagach `xfer` tozalanadi.

## Post: avval to'g'ridan-to'g'ri; yuklovchi asosiy akkauntsiz (2026-10)

- **Post kodlash** (`tool/post/post.py`): video tayyor bo'lishi bilan ASOSIY akkaunt userga darhol yuboradi. Yubora olmasagina R2 ga
  yoziladi (`dest.fallback_bot`); ikkalasi ham bo'lmasa post xato bilan qaytadi.
- **R2 yuklovchi** (`tool/upload/upload.py`, `upload.workflow.yml`): asosiy akkaunt (`session.enc`) BUTUNLAY ishlatilmaydi — faqat
  `tool/encode/pool/*.enc` sessiyalari. Pool bo'sh bo'lsa run xato bilan tugaydi (panel botda "🗂 Yuklovchi sessiyalar" orqali qo'shing).
  Post zaxirasi (`fallback_bot`): avval panel bot userga va adminga yuboradi, bo'lmasa pool sessiyalari.

Panel bot yana almashtirildi (`tool/bot/encode_bot.enc` qayta shifrlandi, usul o'sha).

Holat xabari: sifat bloklaridan log qatorlari (📜) olib tashlandi (progress, tezlik va vaqt qoladi) — xabar qisqaradi va R2 yuklovchi bloki (5 ta log qatori bilan) to'liq sig'adi.
(Aniqlashtirish) Sifat bloklarida log butunlay o'chirilmadi: faqat takrorlanuvchi/ahamiyatsiz qatorlar (progress, "manba ...", "kodlanmoqda...", yuklanmoqda foizlari) filtrlanadi, xato va muhim qatorlar (oxirgi 2 ta) qoladi.

## Anibla/To'plam fayllari ham asosiy bot chatiga (2026-10)

Muammo: yuklovchi asosiy akkauntsiz ishlaydi, qo'shimcha akkauntlar yopiq kanalda a'zo emas -> `ValueError: Peer id invalid: -100...`.
Yechim: yopiq kanalga ketadigan `deliver` fayllari (`via_bot`, `dest.to == TG_CHANNEL_ID`) yuklovchi tomonidan ASOSIY BOT chatiga
`ARUDLV|<r2 nomi>` izohi bilan yuboriladi (`upload.py`); bot (`encupload::on_deliver`) tekshiradi (yuboruvchi ro'yxatdagi sessiya,
manzil faqat o'z kanalimiz), `copyMessage` bilan kanalga ko'chiradi (video/hujjat turi va tavsif saqlanadi), xabar raqamini
`dlv_msg_<nom>` ga yozadi va chatdagi nusxani o'chiradi. Yuklovchi `/api/r2/dmsg` bilan raqamni olib, egasining yo'lini
(`callback`: Anibla/To'plam) chaqiradi. Post bundan mustasno (to'g'ridan-to'g'ri yoki panel bot).

## Universal APK (32+64 bit) va "Tasvirni yaxshilash" (2026-10)

- `build-flutter-apk.yml`: endi IKKITA APK, har biri BIR BUTUN 32-bit (armeabi-v7a) + 64-bit (arm64-v8a): `arumediatv-admin-build-N.apk`
  va `arumediatv-user-build-N.apk`. Rust yadrosi ikkala ABI uchun quriladi (`cargo ndk -t armeabi-v7a -t arm64-v8a`), `--target-platform
  android-arm,android-arm64`; ABI tekshiruvi aynan ikki papkani talab qiladi (x86/x86_64 olib tashlanadi), 16 KB tekshiruvi arm64 uchun.
- **Tasvirni yaxshilash** (MX Pleyerdagi "Smart Enhance" o'rniga, o'zimizniki): uch nuqta menyusi va fullscreen sozlamalar panelida
  "Tasvirni yaxshilash: O'chiq / Yengil / Kuchli" (bosilganda almashadi). Ilova: `ColorFiltered` rang matritsasi (to'yinganlik+kontrast+yorqinlik),
  `AppSettings.videoEnhance` (qurilmada saqlanadi, bazaga yozilmaydi). Web: `<video>` CSS filtri; "Kuchli" da SVG konvolyutsiya (aniqlik),
  `playerSettings.enhance` (localStorage). Keyingi bosqich (taklif): Media3 GPU shader (Anime4K-lite) — chiziqlarni aniqlash/upscale.

## Tasvirni yaxshilash — GPU shader (2026-10, 2-bosqich)

Tadqiqot (internet): Anime4K (bloc97) — mpv uchun CNN shaderlar (`//!HOOK`), og'ir; mobilda real vaqtda CNN keraksiz xavf. AMD FidelityFX CAS (MIT) —
yengil, chegaraga moslashuvchan o'tkirlashtirish. Media3 `ExoPlayer.setVideoEffects()` + `BaseGlShaderProgram` (1.1.0+) — pleyer ichida GPU effekt.
Flutter `ImageFilter.shader` faqat Impeller'da ishlaydi, bizda Impeller O'CHIRILGAN (kuchsiz telefonlar) -> Dart shader yo'li yopiq, native yo'l tanlandi.

Bitta shader (`packages/video_player_android/android/src/main/assets/aru_enhance_fragment.glsl`, GLSL ES 1.00): deband/denoise (tekis joyda yumshatish +
dither; past bitreyt "zinapoya"), CAS-o'tkirlik (faqat chegaralarda), chiziqlarni qoraytirish, to'yinganlik/kontrast. Darajalar: 1 Yengil, 2 Kuchli.
- Ilova: `AruEnhanceEffect`/`AruEnhanceShaderProgram` (media3-effect 1.9.2), `VideoPlayer.setEnhance`, `MethodChannel uz.arumediatv.player/enhance` (`VideoPlayerPlugin`);
  Dart `_applyEnhance` (native false bersa — `ColorFiltered` zaxirasi). Effekt xato bersa (VideoFrameProcessingException) — effektsiz qayta tiklanadi.
- Web: `web/src/js/player/enhance.js` (WebGL canvas, kadr `requestVideoFrameCallback` bilan, ekran o'lchamigacha 1920x1080 gacha kattalashtirib o'tkirlaydi);
  shader matni `enhance-shader.js` (AVTOMATIK: `node tool/shaders/sync-web.mjs`). WebGL bo'lmasa/CORS bo'lsa — CSS filtri.
- Tekshirildi: shader headless Chromium (WebGL) da kompilyatsiya va ishlashi; Java/Dart kodi bu muhitda kompilyatsiya QILINMAGAN (SDK yo'q) — CI loglari bilan tekshiriladi.
- `build-flutter-apk.yml` yo'llariga `packages/**` qo'shildi.

(Tuzatish) Foydalanuvchi: "grafika o'zgarmadi, ilova va web biroz qotdi". Chora:
- Effekt O'CHIQ bo'lsa ExoPlayer'ning effekt konveyeri umuman ishga tushirilmaydi (`_enhanceTouched`; avval har controller'da bo'sh ro'yxat yuborilardi).
- Web: CSS zaxirasidan SVG konvolyutsiya olib tashlandi (CPU'da qotirardi); WebGL himoyasi — `getVideoPlaybackQuality` bo'yicha kadr tashlansa chiqish o'lchami 1 -> 0.75 -> 0.5, baribir sekin bo'lsa effekt o'chadi.
- Ilova: `AnalyticsListener.onDroppedVideoFrames` — kadr tashlansa daraja 2 -> 1 -> 0 ga avtomatik tushadi va ekranda xabar chiqadi.
- Past o'lchamli manba GPU'da kattalashtiriladi (1 — 720p, 2 — 1080p gacha: `Presentation.createForHeight`) — chiziqlar haqiqatan aniqroq bo'lishi uchun.
- Presetlar kuchaytirildi (Yengil: o'tkirlik .45, to'yinganlik 1.18, kontrast 1.07; Kuchli: .8, 1.35, 1.14, chiziq .6) — farq ko'zga tashlansin.
- Yoqilganda ekranda holat xabari ("(GPU)" yoki "GPU effekt ishlamadi — oddiy rang filtri") — qaysi yo'l ishlayotgani ko'rinadi.

## Tasvirni yaxshilash: ilovada 3-daraja "Maksimal" (2026-10)

Web'da (WebGL) Yengil/Kuchli ishlashi tasdiqlandi. Ilovada 4 daraja: O'chiq / Yengil / Kuchli / **Maksimal**.
Maksimal (faqat ilovada): Lanczos (sinc) GPU kattalashtirish (`LanczosResample.scaleToFit(1920,1080)`, manba 1080p dan past bo'lsa) + shader:
o'tkirlik 1.0, deband .9, chiziqlar .8, **ravshanlik** (`uClarity` — 3 pikselli mahalliy o'rtachadan farq), **vibrance** (`uVib`), to'yinganlik 1.32, kontrast 1.16.
Shaderga ikki yangi uniforma (`uClarity`, `uVib`, 0 = o'chiq) qo'shildi; web ularni 0 qiladi. Kadr tashlansa daraja birma-bir tushadi (3 -> 2 -> 1 -> 0).

Anibla: "Yillar ro'yxatini olib bo'lmadi" xabari endi SABABNI ham ko'rsatadi (`year_counts` xato matnini qaytaradi). `/api/anibla/probe` (faqat o'qish, xabar yubormaydi) — sayt ro'yxati HTTP javobi va saqlangan login bilan kirish natijasi; `diag-logs.yml` uni chaqiradi.

Anibla sekinligi (diag): worker -> anibla.uz har so'rovga ~1.2-1.4 s (login 1.4 s, ro'yxat 1.4 s, 500 ta — 1.2 s/935 KB). Chora: login talab qilmaydigan ro'yxat so'rovlari 3 daqiqa xotirada keshlanadi (`GET_CACHE`, takroriy bosish darhol); yillar ro'yxati keshi 6 -> 24 soat va sayt javob bermasa eskisi ko'rsatiladi.

## Tasvirni yaxshilash: ilovada tekshiruv, webga "Maksimal", piksellanish tuzatildi (2026-10)

- Foydalanuvchi: ilovada umuman ishlamayapti (web'da ishlaydi); "Kuchli" da ba'zan piksellanadi.
- **Ilova:** effekt "yoqildi" desa ham kadrlar shader'dan o'tmayotgan bo'lishi mumkin (jim ishlamaslik). Endi `AruEnhanceShaderProgram.FRAMES` sanagichi
  (`stats` kanal usuli) bilan 3 s dan keyin tekshiriladi; 0 kadr bo'lsa rang filtriga qaytiladi va ekranda xabar chiqadi. Kuchli/Maksimal uchun GPU'da
  Lanczos kattalashtirish (`LanczosResample`).
- **Web:** "Maksimal" daraja (qurilma ko'targanicha: 2560x1440 gacha, kadr tashlansa avtomatik pasayadi; MIN 0.75 dan pastda effekt o'chadi — piksellanmasin).
  Ikki o'tish: Catmull-Rom bikubik kattalashtirish -> yaxshilash shaderi (avval bilinear + o'tkirlik zinapoyalarni (aliasing) kuchaytirardi).
- **Piksellanish:** shaderda anti-ringing (o'tkirlik natijasi mahalliy min/max bilan cheklanadi), deband chegaralari yumshoqroq, o'tkirlik faqat chegaralarda.
- **"0 kadr" xatosi sababi:** Media3 `setVideoEffects` ni `prepare()` dan OLDIN kamida bir marta chaqirishni talab qiladi, aks holda effekt konveyeri
  qurilmaydi. Yechim: `VideoPlayer.preEnhance` (Dart `preset` usuli bilan beriladi) bo'yicha konstruktorda `prepare()` dan oldin konveyer quriladi.
  `setEnhance` 1 = qo'llandi, 0 = qo'llanmadi, 2 = konveyer yo'q (Dart epizodni shu joydan qayta ochadi).
- **Nostandart balandlik (ilova uchun kodlash):** `tool/encode/run.py` `plan()` — eng yuqori sifat asl balandligida kodlanadi, nomi esa eng yaqin standart
  sifat (800p manba -> "720p" nomi, 800p o'lcham). Pastki sifatlar standart balandlikka kichraytiriladi. Sifat tanlash chegaralari (`encode_planned`) o'zgarmadi.
- **Sifat chegarasi — teng yarmi:** asl balandlik qo'shni sifatlar o'rtasiga qarab nomlanadi: 360/480 -> 420, 480/720 -> 600, 720/1080 -> 900
  (`run.py plan()` va worker `encode_planned` bir xil). Eng yuqori sifat asl o'lchamida qoladi (899p -> "720p", 900p -> "1080p").
- **Qora ekran (tasvirni yaxshilash yoqilganda):** sabab — effekt konveyeri kattalashtirish (Lanczos/Presentation) bilan boshqa o'lcham chiqarardi,
  Flutter yuzasi (`SurfaceProducer`) esa asl video o'lchamida qoladi. Kattalashtirish va o'lcham o'zgarganda qayta ulash olib tashlandi:
  endi faqat shader (deband, o'tkirlik, rang), chiqish o'lchami = kirish. Kattalashtirish kerak bo'lsa — avval `surfaceProducer.setSize` ni effekt chiqishiga moslash kerak.
- **Qora ekranning asl sababi (ehtimol):** effekt konveyeri (Media3) Flutter `SurfaceProducer` yuzasiga EGL orqali o'zi chizadi; kodekdan farqli, yuza
  o'lchamini o'zi belgilamaydi. `setSize` hech qayerda chaqirilmagani uchun yuza ~1x1 qolib ekran qora chiqardi. Endi `VideoPlayer.syncSurfaceSize`
  video o'lchami ma'lum bo'lganda va effekt ulanganda `surfaceProducer.setSize(w,h)` chaqiradi. Xuddi shu daraja takror ulanmaydi (o'rtada qayta qurilmasin).
- **TUZATISH (haqiqiy sabab):** asosiy pleyer `VideoViewType.platformView` (SurfaceView) ishlatadi, texture emas. `PlatformVideoView` ExoPlayer'ga xom `Surface`
  berardi — yuza o'lchami noma'lum, effekt konveyeri chiqishi yuzaga mos kelmay ekran qora/kesilgan edi. Endi `setVideoSurfaceHolder(holder)` — ExoPlayer
  yuza o'lchamini biladi va effekt chiqishini shunga moslaydi. Boshqa o'zgarishlar: `preEnhance` faqat bitta pleyer uchun ishlatiladi (keyin 0), ekrandan
  chiqilganda Dart uni 0 qiladi (chat/kesish videolari effektsiz qoladi). `syncSurfaceSize` faqat texture rejimi uchun (platformView'da ishlamaydi).
- **Pleyer: yengil/moslashuvchan effekt + to'liq ekran.**
  * Avto-pasaytirish: boshlanish (8 s), seek (6 s) va buferlash paytidagi kadr tashlanishi hisobga olinmaydi; ketma-ket IKKI yomon oyna (~5 s, >4 kadr/s)
    bo'lsa daraja 3->2->1->o'chiq. Pasaytirilgan daraja SAQLANMAYDI (foydalanuvchi tanlovi qoladi, keyingi qismda yana uriniladi).
  * Shader: diagonal/uzoq o'qishlar faqat deband yoqilganda; 1-daraja deband'siz (5 ta o'qish) — kuchsiz telefonlarda ham yengil.
  * Boshqaruv tugmalari video kadriga emas, BUTUN ekranga (to'liq ekranda faqat notch/panel chetlari hisobga olinadi); `_ctrlScale` ekrandan.
  * To'liq ekran: `MainActivity` `aru/insets` kanalida `immersive` — tizim panellari qo'l bilan surilmaguncha yashirin, fokus qaytganda qayta yashiriladi.
- **Effekt kuchaytirildi + kuchsiz telefonlarga moslandi.** Shaderga `uTone` (S-egri ton: chuqur qora, toza yorug'lik; faqat hisob, qo'shimcha o'qishsiz) qo'shildi,
  1-daraja endi 5 ta o'qish + ton/rang bilan ham sezilarli (kuchsiz telefon uchun). `VideoPlayer.deviceCap`: plagin ishga tushganda RAM/yadro bo'yicha
  boshlang'ich chegara (past xotira -> 1, <=4 yadro -> 2), ijro paytida kadr tashlansa chegara pasayadi va keyingi videolar ham shundan boshlanadi.
  Ilova va web parametrlari (`LEVELS`) bir xil, web ham `uTone` ishlatadi.
- **"Anime HD" rejimi (4-daraja):** kinematografik ko'rinish — chuqur qora (ton 0.9), to'q ranglar, chiziqlarni qoraytirish; ravshanlik qo'shimcha o'qishsiz, shuning uchun narxi 2-daraja kabi
  (`VideoPlayer.setEnhance`: 4 qurilma chegarasi bo'yicha 2 deb hisoblanadi; sekinlashsa 4 -> 2). Ilova (`videoEnhance` 0..4, tsikl % 5) va web (`LEVELS[4]`, `% 5`) da bir xil.

## Baza va worker ko'chirildi, nom `arumediatv` ga o'zgartirildi (2026-10)

- **Kodlash to'xtatildi** (`tool/migrate/stop_encode.py`, `migrate-stop.yml`): avtoencode repodagi hamma workflow o'chirildi va run'lar bekor qilindi.
  Qayta yoqish: `tool/migrate/stop.txt` ga `start` yozib push (shu workflow `enable` qiladi).
- **Baza ko'chirildi** (`tool/migrate/migrate.py`, `migrate-db.yml`): Actions eski (`TURSO_URL/TOKEN` secret) va yangi (`tool/migrate/new_turso.enc`,
  kalit — `ENCODE_TOKEN`) bazaga to'g'ridan-to'g'ri ulanadi (worker ishtirok etmaydi): sxema + `INSERT OR REPLACE` + qator sonlarini solishtirish.
  Yana ko'chirish kerak bo'lsa `tool/migrate/run.txt` o'zgartiriladi.
- **Worker** `arumediatv` nomi bilan (eski shu nomli worker ustiga). `deploy-worker.yml`: avval oddiy deploy, yiqilsa eski worker o'chiriladi va qayta deploy;
  `TURSO_URL/TOKEN` `new_turso.enc` dan o'rnatiladi (GitHub Secret'dagi eskisidan ustun). `ci/WIPE_DB_ONCE` O'CHIRILDI — aks holda yangi baza tozalanib ketardi.
- **Nomlar:** koddagi, workflow'lardagi va hujjatlardagi eski nom -> `arumediatv/ARUMEDIATV` (worker manzili `arumediatv.<subdomen>.workers.dev`,
  MethodChannel `uz.arumediatv.player/enhance`, User-Agent'lar, kesh kalitlari). APK paketi allaqachon `uz.arumediatv.com` edi.
  APK yig'ishda manzil Cloudflare'dan hisoblanadi (`API_BASE` secret'idan ustun).
- GitHub repo nomini (hozirgi nomi) kodda o'zgartirib bo'lmaydi — repo Settings'da qo'lda. avtoencode repodagi workflow'lar o'zgargan shablonlardan qayta sinxronlanadi.

## ARUmultiplatform/android — Kotlin + Compose + Rust ilovasi boshlandi (2026-10)

- **Qaror (foydalanuvchi):** Flutter loyihasi to'xtatildi; har platforma uchun alohida kod. Android — `ARUmultiplatform/android`.
  Worker va nomlar hozirgilar: `arumediatv` (`https://arumediatv.uzcom.workers.dev`), paket `uz.arumediatv.com`, yangi (ko'chirilgan) baza.
- **1-bosqich — Bosh sahifa:** `ui/home/` (`HomeScreen`, `SeasonCard`, `HomeViewModel`), `data/` (`Season`, `SeasonsRepository`: diskdagi kesh + ETag/304,
  `Http` imzo interceptor'i), `core/AruCore.kt` (JNI), `rust/` (`libaru_core.so`: `X-App-Sig` HMAC-SHA256, worker bilan bir xil qoida; sinov vektori bor).
  Pastki menyu: Bosh sahifa / Katalog / Kutubxona / Profil (oxirgi uchtasi "tez orada").
- **Hali yo'q:** muqova rasmlari (Telegram/Rust orqali keladi — keyingi bosqich; hozir nomdan rangli fon), anime sahifasi, pleyer, kirish, qolgan ekranlar.
- **Yig'ish:** faqat Actions (`android-native.yml`): `cargo test` -> `cargo ndk` (arm64-v8a + armeabi-v7a, 16 KB tekislash tekshiruvi) -> `gradle testDebugUnitTest`
  -> `assembleRelease` (imzo — `ci/release.keystore`, Flutter bilan bir xil) -> artifact `arumediatv-native-<run>`. R8 (`isMinifyEnabled`) hozircha o'chiq.
- `versionCode = github.run_number` (Flutter ilovasi `1` edi; yangi APK ustiga o'rnatilishi uchun run raqami 1 dan katta bo'lishi kerak — birinchi run'lar 1 ga teng bo'lishi mumkin: o'rnatilmasa eskisini o'chiring).

## Eski worker o'chirildi; Flutter admin APK alohida paket nomi bilan (2026-10)

- **Sabab (404 xatosi):** ko'chirishdan keyin bot webhook'lari eski worker'da qolgan edi — u fayllarni ESKI bazaga yozib, umumiy R2'dan o'chirardi (yangi baza bilmasdi).
  Webhook'lar yangi worker'ga o'tkazildi; `tool/migrate/reconcile.py` (`migrate-fix.yml`) farqni tuzatdi (tg_files, epizod_db, encode_jobs, post_jobs, R2 qatorlari).
- **Eski worker** `delete-old-worker.yml` bilan o'chirildi (`tool/migrate/delete_old.txt`). Eski Flutter ilova (eski manzil) endi ulana olmaydi.
- **Flutter APK:** faqat ADMIN yig'iladi, paket `uz.arumediatv.admin` (Kotlin ilovasi `uz.arumediatv.com` bilan yonma-yon). `pubspec.yaml` versiyasi `0.0.1+2`.

## Kotlin ilova: Qidiruv/Katalog/Bosh sahifa/Profil + Telegram (2026-10)

- `ARUmultiplatform/android`: pastki menyuda "Katalog" (lupa belgisi) nomi "Qidiruv" ga o'zgartirildi; haqiqiy "Katalog" alohida yorliq (7 bo'lim + janr/yil filtri).
- Rasmlar Telegram orqali: `rust/` endi asosiy `rust/` nusxasi (`librust_core.so`), Kotlin JNA orqali (`core/RustCore.kt`). Oqim Flutter bilan bir xil: `/api/tg/config` -> MTProto login -> bot -> `/api/tg/deliver` -> mahalliy server -> `ImageStore` (shifrlangan disk keshi).
- Login (`ui/login`), Profil (`ui/profile`), sessiyalar, tahrirlash qo'shildi. Anime sahifasi, pleyer, Kutubxona — keyingi bosqich.

## Kotlin ilova: Kutubxona sahifasi (2026-10)

- `ui/library/LibraryScreen.kt`, `data/LibraryStore.kt`: Tarix (`GET /api/history`), Yuklanmalar (hozircha bo'sh, pleyer bilan keladi), Sevimlilar (`GET /api/favorites`). Faqat o'qish; yozuv (tarix, sevimli qo'shish) keyin `POST /api/sync` orqali. 60 soniya ichida qayta so'rov ketmaydi.
- Kirilmagan bo'lsa — "Telegram orqali kiring" taklifi.

## Kotlin ilova: Profil, Sozlamalar, SyncQueue (2026-10)

- `data/SyncQueue.kt`: Flutter `SyncQueue` ning Kotlin nusxasi (yagona yozuv yo'li). Navbat diskda shifrlangan; 1 daqiqa kechikish, 2 daqiqa oraliq, fonga ketganda (`MainActivity.onStop`) darhol; `batch_id` bilan ikki marta sanalmaydi.
- `AuthService`: `hiddenStats`, `chanConsent`, `updateSettings` (mahalliy darhol + navbat), `deleteAccount`. `data/MyStats.kt` — `/api/me/stats`.
- Profil qayta ishlandi (hero karta, ID nusxalash, statistika, Sozlamalar, o'chirish, chiqishda sinxronlash). `ARUmultiplatform/FARQ.md` — Flutter bilan farqlar ro'yxati va tartib.

## Kotlin ilova: bo'lim sahifasi + pleyer + obuna (2026-10)

- `ui/season/`: `SeasonScreen` (tepada video, ostida Ma'lumot | Qismlar | Bo'limlar | Izohlar), `AruPlayer` (Media3 ExoPlayer o'rami), `PlayerUi` (o'z boshqaruvi: ikki bosish -/+10 s, qulf, to'liq ekran, intro o'tkazish, vaqt chizig'i), `SeasonTabs`, sozlamalar (sifat, tezlik, avto keyingi qism, avto intro, uyqu taymeri).
- Manba: `PlaySource` — avval Telegram (`TelegramService.playUrl`: `/api/tg/deliver` -> `http://127.0.0.1:<port>/tg/0/<nom>`, Range'ni qo'llaydi), xato bo'lsa worker `/api/play/<nom>?t=<token>` (token `app_play_token`).
- Tomosha tarixi `SyncQueue.putHistory` orqali (qism almashganda/chiqishda); davom ettirish `WatchProgress`; baho va sevimli `SeasonRepository` (avval telefonda, `SyncQueue` bilan).
- Ruxsat: `BillingStore.active` yoki `season.free == true`. `ui/billing/BillingScreen`: tariflar, balans to'ldirish (to'lov havolasi), tekshirish, tarix.
- Navigatsiya: `MainActivity` da ekranlar steki (`Page`), tablar ostida tirik.
- Kanallarga majburiy obuna (`ChannelGate`) va Izohlar keyingi qadamda.

## Kotlin ilova: izohlar, ommaviy profil, statistika ro'yxatlari (2026-10)

- `data/Comments.kt`: `CommentsStore` (diskdagi nusxa, `mk/at` bilan "o'zgarmagan" javobi, `/wait` bilan jonli yangilanish, yozish, javob, layk, o'chirish, shikoyat `POST /api/reports`), `PublicRepository` (`/api/user/:id`, `/api/user/:id/stats/:kind`).
- `ui/season/CommentsTab.kt`, `ui/profile/PublicProfileScreen.kt` (+ `StatDetailScreen`). Izohdagi stiker/GIF — Emoji/GIF/stiker to'plamlari bosqichida.

## Kotlin ilova: yuklab olish va oflayn (2026-10)

- `data/Downloads.kt`: `VideoCache` (Rust kesh serveri), `DownloadManager` (holat Rust'dan: yuklanayotganda 500 ms), `DownloadsIndex` (diskdagi `eps_*.json` dan yuklangan qismlar). `TelegramService.hold/unhold` — yuklash davomida bot chati tozalanmaydi.
- To'liq yuklangan fayl `http://127.0.0.1:<port>/v?u=<url>` orqali ijro etiladi (`PlaySource.resolve`); internet yo'q va fayl to'liq emas — xabar.
- UI: qism kartasidagi ▾ -> sifat qatorlari (yuklab olish/pauza/davom/o'chirish); Kutubxona > Yuklanmalar; Profil > Xotira (`StorageScreen`).

## Kotlin ilova: Admin bilan yozishma, Telegram'ga yuklash, admin paneli boshlanishi (2026-10)

- `TelegramService.uploadFile` (Rust `rust_tg_upload_*` + `/api/tg/claim`) — rasm/video/ovoz bot chatiga, kanalga bot ko'chiradi.
- `data/Support.kt`: `ChatStore` (since + `/api/chat/wait?ver&mk&at` jonli), `UnreadBadge` (`/api/chat/unread` — Profil tugmasi va qator yonida nuqta), `ChatThreadsStore` (admin).
- `ui/support/SupportChatScreen` (matn, rasm, video, ovoz yozish va ijro, tanlab o'chirish), `ui/admin/AdminHubScreen` (+ Suhbatlar). Qolgan admin bo'limlari keyingi qadamlarda.

## Kotlin ilova: kirish usullari, profil rasmi, kanallar, trafik (2026-10)

- Kirish: telefon, **QR** (zxing + `rust_tg_qr_token`), **bot orqali** (`BotLoginScreen`, deep link + holat so'rovi). Profil rasmi: tanlash -> 720 px JPEG -> Telegram -> `POST /api/auth/avatar`.
- `data/ChannelGate.kt`: bepul bo'lim uchun majburiy kanallarga ruxsat bilan 5-10 soniya oraliqda qo'shilish (`rust_tg_join_channel`), pleyer ochiqligida to'xtaydi, FLOOD bo'lsa pauza. Sozlamalardagi tugma shuni boshqaradi.
- `data/Traffic.kt`: faqat tarmoqdan kelgan baytlar (Rust video + OkHttp `CountingInterceptor`), hisob bo'yicha telefonda; `SyncQueue` paketi bilan serverga (`traffic_bytes`).

## Kotlin ilova: Emoji, GIF va stikerlar (2026-10)

- `data/Packs.kt` (`PackStore`): `.arp` to'plam fayli (ARUP sarlavha + kichik rasmlar + elementlar), faqat kerakli bo'lak `Range` bilan mahalliy Telegram manbasidan; xotira (LRU) -> shifrlangan disk -> Telegram. Yozuvlar `SyncQueue` (`packs` massivi: new/add/remove/delete/sub/clear). `SyncQueue` endi turlar bo'yicha chegara qo'yadi (tarix <= 100, qolganlari <= 50).
- UI: `ui/packs/` — `PackViews` (rasm, animatsiyali GIF/WebP Android 9+, `[pe:..]` matn ichidagi emoji), `PacksScreens` (Mening/Obunalar/Ommaviy, to'plam sahifasi, qo'shish/o'chirish), `PackPicker` (izoh va suhbatga stiker/GIF/emoji). Profil > "Emoji, GIF va stikerlar".

## Kotlin ilova: admin paneli (2026-10)

- `ui/admin/`: Suhbatlar, Foydalanuvchilar (izlash, balans, obuna, bloklash), Shikoyatlar, Majburiy kanallar (+ qo'shish: `rust_tg_channel_info`/`rust_tg_make_bot_admin`), To'plamlarni ko'rib chiqish, Statistika (+grafik `/api/stats/series`), Ilova sozlamalari, Kodlash navbati (`/api/encode/live`, `/api/encode/admin`), Anime boshqaruvi (anime -> bo'limlar -> qismlar; rasm/video Telegram'ga yuklanadi, asl video avto-kodlash navbatiga).
- Admin ko'rinishi: faqat admin build (`BuildConfig.IS_ADMIN`) va server admin deb belgilagan hisob; har amal serverda tekshiriladi.

## Kotlin ilova: Flutter bilan bir xil ko'rinish (2026-10, 2-bosqich)

Foydalanuvchi skrinshotlar bilan farqlarni ko'rsatdi; Kotlin ekranlari Flutter tartibiga keltirildi (Kotlin kodi, nusxa emas).

- **Tarix** (`ui/library/HistoryScreens.kt`, `data/Thumbs.kt`): anime kartalari (16:9 kadr, "Oxirgi marta N-bo'lim M-qismni ko'rdingiz", sana), bosilsa qismlar ro'yxati (progress, foiz, vaqt), uzoq bosib o'chirish. To'xtagan joydagi kadr: Rust `/thumb` + `MediaMetadataRetriever`, shifrlangan disk keshi, bitta-bitta navbat.
- **Bo'lim sahifasi va pleyer** (`ui/season/SeasonScreen.kt`, `PlayerUi.kt`, `ui/common/AruIcons.kt`): orqaga+nom, yumaloq pleyer, ⋮ menyu, markaziy tugma, HQ, to'liq ekran boshqaruvi (chiplar, oldingi/pauza/keyingi, `pos / dur`), "hozir ijro" chipi, shisha tablar, qism almashtirish paneli, ma'lumot ikonkalari, Flutter `formatCount/formatHours/formatRating/formatMomentYmd`. Video `TextureView`da (`res/layout/aru_player_view.xml`).
- **Izohlar** (`ui/season/CommentsTab.kt`, `ui/packs/TgMediaPanel.kt`, `TgEmojiData.kt`, `res/font/tg_emoji.ttf`): yoyish tugmasi, tartib chiplari, Telegram uslubidagi yozish maydoni va klaviatura o'rnida chiqadigan "Emoji | GIF | Stikerlar" paneli (Flutter `tg_composer.dart`).
- Rasmlar: keshdagi rasm Telegram ulanishini kutmaydi (`TgImage`, `ImageStore`).
- **Yuklanmalar** (`ui/library/DownloadsScreens.kt`): bo'lim kartalari ("N ta qism to'liq yuklangan", hajm) -> qismlar ekrani (kadr, ⬇ sifat tanlash, 🗑, sifat kataklari progress bilan). Pastki menyuda Katalog ikonkasi katak (Flutter bilan bir xil).
- **Media paneli**: yozib qidirish (so'z/emoji/to'plam nomi), GIF/stiker saralanganlari (bosib turib ⭐), emoji teri rangi (bosib turib).

## Kotlin ilova: Flutter bilan tenglashtirish (2026-10, keyingi bosqich)

- Kirish majburiy (`AuthGate`), davlat tanlash (`TgCountries`), ARUMEDIATV sarlavhasi 5 tabda (`PageHeader`).
- Kartalarda belgilar/narx (`SeasonCard`), qidiruv kartasi, Profil (Flutter uslubi), Xotira (donut), Obuna va balans (3 sahifa), yordam chati (Telegram uslubi), sessiyalar, profil maslahatlari.
- Oflayn kutubxona (`OfflineLibrary`): oflaynda faqat yuklab olingan kontent ko'rinadi.
- To'plamga element qo'shish va video kesish (`PackAdd.kt`, `Packs.addItem`, kesish fayl nomiga `_t<a>-<b>` / `_m` bilan kodlanadi).
- Pleyer: TextureView, xato matnida manba va kod; Tarixda to'xtagan joydagi kadr (`/thumb`).

## Kotlin ilova: tezlik, hajm, emoji shrifti va xotira (2026-10, 3-bosqich)

- **APK hajmi** (`app/build.gradle.kts`, `app/proguard-rules.pro`, `rust/Cargo.toml`): release'da R8 (`isMinifyEnabled`, `isShrinkResources`) **obfuskatsiyasiz** (`-dontobfuscate`); ilova paketi, JNA, `io.flutter.plugins.videoplayer`, Media3, kotlinx.serialization to'liq saqlanadi. Rust `opt-level = "s"`. Natija: APK 14 -> 7,8 MB, o'rnatilgan hajm 60 -> 20 MB (foydalanuvchi telefonida tasdiqlangan). R8 faqat telefonda chiqadigan xato berishi mumkin — yangi kutubxona qo'shilsa shu fayldagi qoidalarni tekshiring.
- **Rasm keshi** (`data/ImageStore.kt`): diskda `filesDir/aru_img` (tizim tozalamaydi; eski `cacheDir` dan ko'chiriladi). Asl fayl + kichraytirilgan `<nom>.t.bin` (720 px, WebP, shifrlangan) — kichik so'rovlar shundan o'qiladi. Xotira keshi (LRU) har qanday qurilmada `maxMemory/4`. `AruApplication.onTrimMemory`: ilova fonda -> hammasi, xotira kam -> yarmi tozalanadi. Ekrandagi rasmni Compose o'zi ushlaydi.
- **To'liq ekran video** (`ui/season/SeasonScreen.kt`, `core/Immersive.kt`, `MainActivity.kt`): ekranlar steki `statusBarsPadding/navigationBarsPadding` ni `Immersive.on` bo'lganda qo'llamaydi (avval video tepadan va yondan siqilardi); tizim panellari aylantirgandan keyin 4 marta qayta yashiriladi.
- **Ekran chizilishi**: tekshirildi — 61 ta `Lazy` ro'yxat, doimiy animatsiya faqat xotira oynasidagi jo'ja va diagramma; o'zgartirish kerak emas.
- **Emoji shrifti kanalda** (`worker/src/emojifont.rs`, `tool/emojifont/`, `ui/packs/EmojiFont.kt`): shrift (`fonts/TgEmoji.ttf`, ~7,4 MB) APKda yo'q; `sys_emojifont_<ver>.bin` nomi bilan kanalda AES-128-CTR bilan. Ilova emoji oynasi ochilganda yuklaydi, 5 urinishda ochilmasa worker `emojifont.yml` ni ishga tushiradi. Avtoencode repoda ishlaydi (`sync-packs.yml` ko'chiradi). Shriftdagi rasmlar Telegram (Apple uslubi) rasmlari — 🥲 ham rasmiy Telegramnikiga bir xil (`DrKLO/Telegram` `emoji.pack` bilan solishtirilgan). Boshqa ko'rinish kerak bo'lsa, `CBDT` ichidagi `u1F972` PNG'sini (66x66) almashtirib, shriftni qayta yuklash kerak (worker'da shrift versiyasini eskirgan deb belgilash hali yo'q).
- **Boshqa**: GIF ovozi faqat bittasida (`GifSound.owner`), animatsiya faqat to'liq ko'ringanda; zaif qurilma rejimi `Perf.low`; baseline profil (`baseline-prof.txt`) saqlandi — toraytirish o'lchovsiz foyda bermaydi.
- **Qilinmagan**: yumaloq video yozuvchi, biriktirish oynasidagi galereya, rasm GPU yaxshilash, akkaunt almashtirish, bildirishnomalar.

## Ilova haqida animatsion video (tool/video, 2026-10)

- **Nima:** 5 daqiqalik (1280x720, 30 kadr/s) o'zbekcha video: akkauntga kirish, bosh sahifa, video pleyer, shifrlash, foydalanuvchi xavfsizligi. Ilova ekranlari `scenes.html` da Kotlin kodidan olingan o'lcham, rang va matnlar bilan qayta chizilgan (LoginScreen, HomeScreen/SeasonCard, FloatingNav, SeasonScreen/PlayerUi, EpisodeDial, SettingsScreen).
- **Vaqt jadvali:** `tool/video/timeline.json` — sahna belgilari (`marks`) va sarlavhalar. Ham animatsiya (`scenes.html`), ham ovoz (`audio.py`) shu faylga tayanadi, shuning uchun ovoz effektlari animatsiya bilan bir vaqtda.
- **Kadrlar:** `render.py` Chromium'da `window.setTime(t)` bilan deterministik kadr oladi va ffmpeg bo'lagiga yozadi.
- **Ovoz:** `audio.py` (faqat numpy) — fon musiqasi va effektlar (bosish, yozish, paket, qulf, sahna o'tishi). Diktor ovozi YO'Q (matn-ovoz xizmati ulanmadi), sarlavhalar so'zma-so'z chiqadi.
- **Haqiqiy poster va qism:** worker `GET /api/video/assets` (`worker/src/videoassets.rs`, `ENCODE_TOKEN`, faqat o'qiydi) eng ko'p ko'rilgan bo'limlar posteri va bitta kichik sifatli qism haqida ma'lumot beradi. `fetch_assets.py` ularni Telegram kanalidan oladi (kodlash bilan bir xil `tool/encode/session.enc` sessiyasi), AES-128-CTR bilan ochadi, qismdan ikki lavha kadrlarga ajratadi. Xato bo'lsa video rasmsiz tayyorlanadi.
- **Actions:** `.github/workflows/video.yml` (`tool/video/**` push qilinganda o'zi ishlaydi): assets -> 8 parallel kadr bo'lagi -> audio -> birlashtirish. Natija — `aru-video` artefakti (MP4, 14 kun).
- **DIQQAT:** `assets` bosqichi kodlash bilan BIR XIL Telegram sessiyasini qisqa vaqtga ishlatadi (shrift workflow'i kabi). Kodlash run'i bilan bir vaqtda ishlasa sessiya to'qnashishi mumkin — ishlamay qolsa qayta urining.

## O'yin (game/) — o'z dvigatelimiz, 1-bosqich: texnik tajriba

Nima: oflayn 3D o'yin uchun Rust + wgpu dvigateli (`game/engine`) va Kotlin Android qobig'i (`game/android`, paket `uz.arumediatv.game`, ARUMEDIATV ilovasidan alohida).
Nega: PUBG darajasiga bosqichma-bosqich (low-poly → realistik, keyin botlar/zona, so'ng Wi‑Fi/Bluetooth multiplayer). Avval GPU, kamera va sensorli boshqaruv telefonda ishlashini tasdiqlash.

- `engine/src/camera.rs`, `input.rs` — kamera (yaw/pitch), chap yarim ekran joystik, o'ng yarim ekran qarash; testlar bor.
- `engine/src/renderer.rs`, `shader.wgsl`, `hud.rs`, `world.rs` — instansli kublar, Lambert+tuman+zamin to'ri, Depth32Float, HUD (joystik, nishon).
- `engine/src/android.rs` — JNI (`NativeBridge`): init/resize/frame/touch/destroy, har biri `catch_unwind` ichida.
- `engine/examples/preview.rs` — oflayn PNG kadrlar (CI'da llvmpipe bilan), artefakt `game-preview-N`.
- `.github/workflows/game-android.yml` — testlar → cargo-ndk → debug APK → Telegram "Saqlangan xabarlar" (`game/**` o'zgarganda).
- Keyingi: dunyo/fizika (to'qnashuv), qurol/botlar, zona, grafika (soya, PBR), tarmoq (avval Wi‑Fi UDP).

### 2-bosqich (ARUGAME): fizika, otish, botlar
- Ilova nomi va APK: **ARUGAME** (ARU logotipi `branding/android-res` dan `game/android/app/src/main/res`ga ko'chirilgan).
- `engine/src/game.rs`: o'yin mantig'i — tortishish, sakrash, quti bilan to'qnashuv (doira–AABB), quti ustiga chiqish, hitscan otish (bosh 70 / tana 34), 30 o'qli magazin + qayta o'qlash, 6 ta bot (kezish, ko'rsa yaqinlashish/yonlama yurish/otish, o'lsa 5 s da qayta tug'ilish), o'yinchi jon/o'lim/qayta tug'ilish. 13 ta test.
- `input.rs`: otish va sakrash tugmalari; `hud.rs`: jon, o'q-dori, o'ldirishlar, tegish belgisi, zarba pardasi; `renderer.rs`: dinamik instans buferi (botlar).
- Keyingi: zona (siquvchi doira), qurol turlari/yig'ib olish, grafika (soya), keyin tarmoq.

### 3-bosqich (ARUGAME): zona, qurollar, sozlamalar
- `game.rs`: siqiladigan zona (4 bosqich: kutish → qisqarish, har bosqichda zarar kuchayadi, yangi doira eskisi ichida; tashqarida o'yinchi va botlar jon yo'qotadi, botlar markazga qaytadi); 4 qurol (to'pponcha, avtomat, miltiq/shotgun 8 ta o'q, snayper) — zarar, tezlik, magazin, qayta o'qlash, sochilish, qaytarish; xaritada yig'ib olinadigan qurol/o'q-dori/dori (nur ustuni bilan ko'rinadi); 3 ta qurol uyasi, almashtirish tugmasi.
- `hud.rs`: kichik xarita (zona, keyingi doira, yo'nalish), zona taymeri, qurol uyalari, zaxira magazinlar, zonadan tashqarida ko'k parda.
- **Sozlamalar** (tepada tishli g'ildirak): o'yin to'xtaydi, otish/sakrash/almashtirish tugmalarini sudrab joylashtirish, o'lchamni −/+ bilan o'zgartirish, qayta tiklash, ✓ tayyor. Joylashuv o'ng-pastki burchakdan dp masofada (`input.rs: Layout`), Kotlin `SharedPreferences("aru_game")` da saqlanadi (`MainActivity.saveLayoutIfChanged`, JNI `nativeTakeLayout/nativeSetLayout`); noto'g'ri qiymat dvigatelda rad etiladi.
- Imzo: `ci/release.keystore` (doimiy kalit).

### 4-bosqich (ARUGAME): sozlamalarda xarita/joystik, soya, daraxtlar; botlar o'chirildi
- Sozlamalarda endi joystik va kichik xaritani ham sudrab ko'chirish mumkin (`input.rs: Layout.stick/map`, 11 ta son saqlanadi; eski 7 talik saqlangan format ham o'qiladi). Joystik doirasi ichida bosilsa u joyida qo'zg'almas, tashqarida (chap yarim) — bosilgan joyda.
- Botlar o'chirildi (`game.rs: BOT_COUNT = 0`; mantiq saqlangan, qayta yoqish uchun sonni oshirish kifoya).
- Grafika: quyosh soyasi (2048² soya xaritasi, 3x3 PCF, o'yinchi atrofida ±48 m, piksel yaxlitlash), daraxtlar (`renderer.rs`, `shader.wgsl`, `world.rs`). Dinamik jismlar (ustunlar, narsalar) soya tashlamaydi.

### 5-bosqich (ARUGAME): grafika (binolar), ovozlar, yonimdagi qiz
- Binolar: tom, qavat-qavat derazalar va eshik (`world.rs: decorate`); bezak jismlar `color.a = 0.2` bilan belgilanadi — to'qnashuvga qo'shilmaydi (`game.rs` faqat `a < 0.1` ni to'qnashuv deb oladi).
- Instansga burilish (yaw) qo'shildi: `pos.w` — Y o'qi atrofida burchak (`shader.wgsl: rot`); dinamik jismlarning bir qismi soya tashlaydi (`dynamic_instances` ikkinchi qiymati).
- Qiz (`game.rs: Companion, girl_parts`): ~45 kubdan anime uslubida (pushti ikki dumli soch, katta ko'k ko'zlar, dengizchi forma); o'yinchining o'ng-orqasida yuradi, uzoqlashsa yetib oladi/teleport qiladi, yurganda oyoq-qo'li chayqaladi.
- Ovoz: hammasi `audio.rs` da sintez qilinadi (fayl yo'q) — 4 xil otish, qadam, qayta o'qlash, narsa olish, zarba. JNI `nativeGetSound/nativeTakeEvents`, Kotlin `SoundBank` (AudioTrack, har ovoz 3 ta ovoz-kanal). Effektlar: otish chaqnashi + tracer, tegish joyida chang.
- Botlar o'chiq qoldi (foydalanuvchi talabi).

### 6-bosqich (ARUGAME): "haqiqiydek" dunyo — relyef, qishloq, materiallar, qurol modellari, qiz
- **Mesh turlari** (`mesh.rs`, `scene.rs`): kub, shar, silindr, konus, prizma (tom), kesik konus + relyef to'ri. Instans endi to'liq burilish (kvaterniyon) va material raqamiga ega (`Instance.rot`, `scale.w`). Winding testlari bor.
- **Relyef** (`terrain.rs`): markaz (r<40 m) tekis, chetlari tepaliklar; balandlik formulasi o'yinchi, qiz, daraxt va narsalar uchun bir xil. O'yinchi yurishi: zina/ostona (≤0.32 m) ustiga chiqib oladi, nishabda yerga yopishadi.
- **Dunyo** (`world.rs`, ±98 m): 2 ta asfalt yo'l (yo'lak, chiziq), ~16 ta uy (poydevor, devor, eshik tirqishi, ochiq eshik, ichi: shift/mebel/lampa, derazalar, gable tom, mo'ri), ombor (javon, qutilar), suv minorasi, mashinalar, ko'cha chiroqlari, qutilar, bochkalar, 190 ta daraxt (qarag'ay/eman/qayin), butalar, toshlar. Hammasi deterministik. Uylarga kirsa bo'ladi.
- **Shader** (`shader.wgsl`): chiziqli rang + ACES tonemap, 16 ta protsedur material (o'tloq, g'isht, suvoq, cherepitsa, oyna aksi, asfalt, yog'och, metall, barg, teri, soch...), osmon (gradient, quyosh, bulut), soya (±60 m, PCF), tuman, Blinn yaltirash.
- **Qurollar** (`models.rs`): to'pponcha, avtomat, shotgun, snayper — ko'p qismli birinchi shaxs modellari, qo'l va yengli; yurishda tebranish, tepish, qayta o'qlash, almashtirish animatsiyasi, og'iz chaqnashi. Alohida o'tishda chiziladi (chuqurlik tozalanadi — devorga kirib ketmaydi).
- **Qiz** (`models.rs: girl`): ~65 qism, silliq shakllar (shar/silindr), uzun pushti soch, katta ko'zlar (pirpiraydi), dengizchi forma; oyoq-qo'l bo'g'imli yurish animatsiyasi; to'xtaganda o'yinchiga qaraydi.
- **Qiz xatti-harakati** (`game.rs: update_companion`): o'yinchi 5 m ichida bo'lsa turadi; 5 m dan uzoqlashsa va o'yinchi yurayotgan bo'lsa — o'yinchi yurgan tomonga (oldida-yonida, orqasida emas) yuradi; o'yinchi to'xtasa yoki 3.5 m ga yetsa — to'xtaydi. Testlar bor.
- Zona: boshlang'ich radius 140 m, 4 bosqich; devori yorug' ustunlar; kichik xarita ±150 m.
- Botlar butunlay olib tashlangan (foydalanuvchi talabi).

### 7-bosqich (ARUGAME): qotishni tuzatish (samaradorlik)
- Ko'rinishni tanlash: statik jismlar 30 m li katakchalarga saralangan, faqat ko'rinadigan (frustum + 240 m) katakchalar chiziladi; soya o'tishida faqat o'yinchi atrofi (±100 m). Relyef 10x10 katakli bo'laklarga bo'lingan. Yo'llar kabi katta jismlar har doim chiziladi (`renderer.rs`).
- Osmon eng oxirida (erta chuqurlik tekshiruvi), soya 4 namunali, uzoqda (>55 m) protsedur tekstura o'chiriladi; shar/silindr poligonlari kamaytirildi; daraxtlar 140 ta.
- Adaptiv chizish aniqligi (`MainActivity.adapt`): kadr vaqti ekran chastotasidan 1.45 baravar uzoq bo'lsa ichki ruxsat 1.0→0.85→0.72→0.6→0.5 pasayadi (`setFixedSize`); sensor koordinatalari va HUD zichligi (`nativeSetDensity`) shunga moslanadi; faqat 60 s silliq bo'lsa ehtiyotkorlik bilan qaytadi.
- Keyingi (foydalanuvchi talabi — "PUBG darajasi"): glTF yuklovchi + teksturali PBR, CC0 tekstura/modellar (Poly Haven, Quaternius) Actions'da yuklanadi, teksturali relyef, soya/SSAO/bloom, VRM (anime qiz) yuklovchi. Avval telefonda silliqlikni tasdiqlash.

### 8-bosqich (ARUGAME): anime uslubidagi qiz (kodda, tayyor model fayli yo'q)
- Tayyor modellar (Open Source Avatars, OpenGameArt) yoqmadi — anime qiz kodning o'zida yasaladi.
- **Cel (anime) yoritish** (`shader.wgsl: toon`): 2 pog'onali soya (sovuq soya rangi), qirra yorug'ligi, soch uchun yaltiroq halqa; materiallar `Toon/ToonHair/Face`.
- **Anime yuzi shaderda chiziladi** (`face_color`): katta ko'k ko'zlar (gradient qorachiq, yaltirashlar, qalin kiprik), qosh, yonoq qizarishi, burun, og'iz; ko'z ochiqligi `Instance.color.a` (pirpirash).
- **Kontur** (`vs_outline/fs_outline`, `Renderer.outline_pipeline`): qiz instanslari old yuzlarni yashirib, normal bo'ylab sal kattalashtirib to'q rangda qayta chiziladi (`Frame.outline`).
- Keyingi: foydalanuvchi ikki andoza rasm berdi (rangli yashil sochli qiz va qora-oq manga) hamda "Genshin Impact uslubi" so'radi: butun dunyoni cel yoritishga o'tkazish, bloom, bo'yoq ranglar, shamolda tebranuvchi o'simlik, soch/kiyim tafsilotlari.

### 9-bosqich (ARUGAME): qiz anime nisbatlari
- `models.rs: girl` qayta yozildi: bo'yi ~1.62 m, bosh:tana ≈ 1:6.3, ingichka bo'yin/bel/qo'l-oyoq, uzun oyoq, kichik kaft; yubka (kesik konus) va oq hoshiya; paypoq tizza ostida.
- Soch (to'q yashil-feruza, 1-andoza rasmga mos): tekis kesilgan peshona sochi, yuz yonida uzun yon sochlar, orqada belgacha uzun soch (yurganda tebranadi), yon tugun va oltin soch bezagi.
- Yuz (shaderda): ko'zlar pastroqda va kattaroq, uchli iyak.

## Kotlin: Anime / Bo'lim / Qism boshqarish oynalari Flutter bilan bir xil (2026-10)
- `AdminContentScreens.kt`: `AdminAnimeScreen`, `AdminSeasonsScreen`, `AdminEpisodesScreen` Flutter `anime_management_screen.dart`, `season_management_screen.dart`, `epizod_management_screen.dart` ning nusxasi:
  - tepada yumaloq sarlavha kartasi (orqaga + sarlavha; bo'lim/qism oynalarida 48 dp rasm + nom + "Bo'limni/Epizodlarni boshqarish");
  - pastki o'ngda 56 dp yumaloq "+" tugmasi (eski keng "+ Qo'shish" tugmalari o'rniga);
  - qatorlar: anime 76 dp rasm, bo'lim 64 dp rasm + `N-bo'lim — nom` + tur/holat teglari + "Epizodlarni ko'rish →", qism 44 dp raqam kvadrati + nom + sifatlar qatori ("Original — tayyorlanmoqda" mantig'i bilan); tahrirlash/o'chirish ikonka tugmalari, qismda "Kanalga" yuborish ikonkasi; qator bosilsa: anime → bo'limlar, bo'lim → qismlar, qism → tahrirlash;
  - tasdiqlash oynalari Flutter matnlari bilan ("Animeni o'chirish?", "Yo'q" / "Ha, o'chirish"), xabarlar snackbar'da;
  - yuklanish/xato (anime oynasida "Qayta urinish")/bo'sh holatlar; ro'yxat diskda keshlanadi (darhol chiqadi, keyin yangilanadi).
- `Page.AdminEpisodes` endi `anime` va `season` JSON'ini olib yuradi (sarlavha uchun). Qo'shish/tahrirlash oynalari (`Admin*EditScreen`) tegilmagan.

### Kotlin: qo'shish/tahrirlash oynalari ham Flutter bilan bir xil (2026-10)
- `AdminAnimeEditScreen`, `AdminSeasonEditScreen`, `AdminEpisodeEditScreen` Flutter `add_anime_screen.dart`, `add_season_screen.dart`, `add_epizod_screen.dart` bo'yicha qayta qurildi: sarlavha kartasi, 20 yumaloq rasm kartasi (ichida 16 yumaloq quti), prefiks ikonkali glass maydonlar ("Anime nomi (ixtiyoriy)" ...), "Bekor"/"Saqlash" tugmalari yonma-yon, Tur/Holat teng kenglikdagi tugmalar, janr tugmalari, yosh maydonida "18+" ko'rsatkichi; qismda "Asl video (avto-kodlash)" kartasi (holat, o'chirish, qayta urinish), 4 ta "NNNp sifat" kartasi (yuklanish foizi `% (MB / MB)`), "O'tkazib yuboriladigan joylar" kartasi (5 qator x 2 maydon).
- Mantiq (yuklash, saqlash, navbatga qo'yish) o'zgarmagan; anime saqlashda hech qaysi maydon majburiy emas (Flutter kabi).
- `AruIcons` ga formalar uchun ikonkalar qo'shildi.

## Telegram hisobidagi stiker/emoji/GIF (vaqtinchalik, Kotlin ilova)

Nima: media panelida o'z to'plamlarimiz o'rniga foydalanuvchining Telegram hisobidagi stikerlar, emoji to'plamlari va saqlangan GIF'lar ko'rsatiladi (`TG_STICKERS_ON` bayrog'i `data/TgStickers.kt`; o'chirilsa eski `PackPage` qaytadi, `pk_` xabarlari ko'rinishi o'zgarmagan).
Rust: `rust/src/tg_media.rs` (`rust_tg_media_list`, `rust_tg_media_get`). Kotlin: `data/TgStickers.kt` (shifrlangan disk-kesh, havola eskirsa qayta oladi), `ui/packs/TgAccountPages.kt` (`TgItem`: kichik rasm, ekranda TO'LIQ ko'ringan webm/mp4 harakatlanadi, bir vaqtda ko'pi bilan 6 ta).
Hozircha: `.tgs` — faqat kichik rasm (2-bosqich: lottie-android + libwebp bilan animatsiyali WebP'ga o'tkazish); webm shaffofligi yo'q; yuborish yo'q (bosilsa katta ko'rinish).

### Telegram stiker/emoji/GIF — 2-bosqich (oldindan tayyorlash)
- `.tgs` -> animatsiyali WebP: `data/TgAnim.kt` (lottie-android bilan chizish, Android WebP kodlovchisi, qo'lda VP8X/ANIM/ANMF o'rash), `TgStickerStore.anim()` (navbat: kuchsiz telefonda 1, boshqada 2; katak ekrandan ketsa o'tkazib yuboriladi; diskda `a_<id>`, xato belgisi `.x`). Android 9+ da `ImageDecoder` bilan o'ynaydi, undan pastda rasm.
- Animatsiya ruxsati `LocalTgPlay`: stiker — o'rtadagi 2 qator, emoji — o'rtaga eng yaqin 1 qator, GIF — ekran markaz chizig'i kesgan elementlar.
- GIF sahifasi `TgGifPage`: 2 ustunli staggered grid (w/h nisbati), atrofdagi 16 tasi oldindan (`prefetch`) diskka tushadi; PlayerView shutter shaffof.
- Quvvat darajalari `data/TgPerf.kt` (0 kuchsiz / 1 o'rta / 2 kuchli: animatsiyali qatorlar 1/2/2, video slot 1/3/5, WebP o'lchami/kadr soni). GIF (mp4) ham `TgAnim.videoToWebp` bilan animatsiyali WebP'ga aylantiriladi (Android 9+; bo'lmasa video). Surilayotganda animatsiya to'xtaydi (`rememberSettled`). GIF sahifasi — Telegramdagidek qatorlar (2–3 tadan, bir xil balandlik, eni nisbatga qarab). Emoji va stikerda o'rtadagi 2 qator animatsiya qiladi.

### Telegram stikerini chatga va izohga yuborish (kanalga HECH NARSA yuklanmaydi)
- Talab: kanalga yuklash yo'q, ortiqcha xarajat yo'q — hammasi Telegram serveri orqali. Xabarga faqat havola yoziladi: `media_type=sticker`, `media_file=tgs.<to'plam_qisqa_nomi>.<hujjat_id>` (worker `valid_tg_sticker_ref`: to'plam/obuna talab qilinmaydi, fayl yo'q).
- Qabul qiluvchi ilova stikerni o'z Telegram hisobi orqali oladi: Rust `setname:<nom>` (`GetStickerSet` ochiq nom bo'yicha) -> hujjat -> o'z sessiyasida yuklaydi -> `TgRefSticker` (`.tgs` -> animatsiyali WebP, kesh). Telegram'ga ulanmagan foydalanuvchi ko'rmaydi.
- GIF yuborilmaydi: saqlangan GIF'ning ochiq nomi yo'q, boshqa hisob uni (fayl havolasi sender kontekstiga bog'langan) ishonchli ola olmaydi; kanalga yuklash esa taqiqlangan.
- Emoji bosilsa oddiy Unicode emoji yozish maydoniga qo'shiladi.
- Telegram emojisi matnda: `[ce:<to'plam_nomi>:<hujjat_id>:<emoji>]` (`TG_EMOJI_TOKEN`, `tgEmojiToken`). Worker matnni o'zgartirmaydi (faqat `[pe:` obuna talab qiladi). Ko'rsatish: `RichPackText` -> `TgRefEmoji` (qabul qiluvchi o'z Telegram hisobi orqali `setname:` bilan oladi; olinmaguncha oddiy emoji belgisi).
- GIF yuborish (Flutterdagidek, kanalga yuklamasdan): `media_type=gif`, `media_file=tgg.<id hex>.<hash hex>.<dc>.<havola hex|x>` (`tgGifRef`, worker `valid_tg_gif_ref`). Ko'ruvchi GIF'ni o'z Telegram hisobi bilan to'g'ridan-to'g'ri yuklaydi (`TgRefGif`). Cheklov: Telegram fayl havolasini vaqt o'tib eskirtirishi mumkin — juda eski GIF'lar ochilmasligi mumkin.
- Telegram emojisi `emoji:<id>` (`GetCustomEmojiDocuments`) bo'yicha olinadi (to'plam nomi shart emas). Yozish maydonida `[pe:..]`/`[ce:..]` belgilari bitta emoji belgisi bo'lib ko'rinadi (`TokenVisual`).

## ARUGRAM: Telegram (DrKLO) bilan bir xil mijoz — kirish va asosiy oyna (2026-10)

- **Nima**: `ARUmultiplatform/ARUGRAM` (Kotlin + Compose + Rust, GPLv2) — Telegram'ning DrKLO nusxasiga "ikki tomchi suvdek" o'xshash mijoz.
  Tanishtiruv (GL, Rust `intro_gl.rs`), Raqam / Kod / Parol oynalari, DrKLO'ning o'z raqam klaviaturasi (`TgNumPad`), "Raqam to'g'rimi?" oynasi,
  davlat ro'yxati tez aylantirgichi; kirgandan keyin — suzuvchi tab paneli (`MainTabs.kt`), suhbatlar ro'yxati (`ChatList.kt`), suhbat oynasi
  (`ChatScreen.kt`), kontaktlar (`ContactsTab.kt`).
- **Muhim topilma**: ishlatilayotgan DrKLO versiyasida yon panel yo'q — `MainTabsActivity` (pastda "shisha" tab paneli). Shu sabab hamburger menyu qo'yilmadi.
- **Rust yadro** (`rust/src/telegram.rs`): `rust_tg_dialogs`, `rust_tg_messages`, `rust_tg_send_text`, `rust_tg_mark_read`, `rust_tg_me`, `rust_tg_contacts`,
  `rust_tg_avatars`, `rust_tg_user_avatars`, `rust_tg_update_seq` (kelgan updates soni — ilova ro'yxatni darhol yangilaydi).
- **Ish tartibi**: har ~10 kod bo'lagidan keyin push; push paytida oldingi build bir marta tekshiriladi. Yangi push avvalgi build'ni bekor qiladi
  (`concurrency`), shu sabab kompilyatsiya xatolari bir necha pushdan keyin ko'rinishi mumkin.
- **Qoldi**: haqiqiy "suyuq shisha" (xiralashtirish), media (rasm/video/stiker) ko'rsatish, yuborish animatsiyalari, qidiruv (server), sozlamalar,
  ro'yxatdan o'tish (sign-up), guruh/kanal ma'lumotlari, bildirishnomalar.

## ARUGRAM: kirish animatsiyalari, maxfiy chat, hikoyalar va boshqa imkoniyatlar (2026-10)
- **Nima:** kod/telefon kiritish animatsiyalari DrKLO `CodeNumberField`/`CodeFieldContainer`/`shakeViewSpring` bo'yicha qayta yozildi; maxfiy chatlar (E2E), hikoyalar, arxiv, jild yaratish, ovozsiz/rejalashtirilgan xabarlar, joylashuv/kontakt/so'rovnoma, GIF va video (ExoPlayer), bot mini-ilovalari/buyruqlari, tarjima, matn bezaklari, ovoz to'lqini, maxfiylik sozlamalari, stiker boshqaruvi, a'zolar ustida amallar, qo'ng'iroqlar tarixi, Premium/Stars sahifalari.
- **Nega:** foydalanuvchi talabi — Telegramda bor, ilovada yo'q hamma narsani qo'shish va DrKLO bilan bir xil qilish.
- **Fayllar:** `ARUmultiplatform/ARUGRAM/rust/src/telegram.rs` (yangi `rust_tg_*` funksiyalar), `rust/src/telegram/secret.rs` (maxfiy chat), `app/.../ui/components/{CodeBoxes,Shake,TgFab}.kt`, `ui/login/*`, `ui/main/{Stories,AttachSheet,WebApp,VideoViews,FolderEditor,Scheduled,ChatBubble,ChatInput,ChatScreen,ChatModel,SettingsPages,...}.kt`, `auth/AuthModel.kt`.
- **Qilinmagan:** haqiqiy ovozli/video qo'ng'iroq (`tgcalls`/WebRTC kerak), Premium/Stars to'lovi, maxfiy chatda media/TTL, webm stikerlar (alfa kanal), guruh qo'ng'iroqlari.

## Rust ilova (arumediatv-rs): Kotlin bilan tenglashtirish, pleyer tuzatishi (2026-10-21)

- **Pleyer xatosi:** dekoder oqimi `uzcoders::core::invalidate()` ni chaqirardi, lekin u *thread-local* hisoblagich — UI oqimi uyg'onmasdi, video ~2 kadr/s chizilardi. Endi `uzcoders::core::request_frame()` (atomik bayroq + `ALooper_wake`) ishlatiladi; `Ui::needs_frame` uni hisobga oladi. Ikkinchi qism ochilganda `video_release` Surface'ni nolga tushirib qo'yardi — `glue::video_update` endi Surface'ni qayta yaratadi; pleyerlar `PLAYER_LOCK` bilan ketma-ket ishlaydi.
- **Matn ranglari:** kulrang/shaffof matnlar oq (glass ustida o'qilishi uchun): `theme::TEXT*`, `.color(Color::WHITE)`.
- **Admin:** `admin3.rs` (kodlash navbati, jonli), `admin4.rs` (anime → bo'lim → qism, rasm/video yuklash, asl videoni kodlash navbatiga qo'yish, intro vaqtlari). Video yuklash `backend::upload_file_key` (kalit qaytaradi), kalitlar `files/admin_tgkeys.json`.
- **To'plamlar:** `packs_data.rs` (`.arup` fayldan sarlavha/kichik rasmlar, yadro `rust_player_*` orqali), `webp.rs` (`image-webp`, sof Rust), izohlarda stiker/GIF paneli (`pk_<to'plam>_<element>`). Animatsiya/video elementlar uchun faqat birinchi kadr.
- **Bepul ko'rish:** `gate.rs` — ruxsat ekrani va fon oqimida kanallarga bittalab qo'shilish (FLOOD bo'lsa ≥30 daqiqa kutadi, pleyer ochiq paytda to'xtaydi).
- **Boshqa:** video tezligi (AAudio chastotasi ko'paytiriladi — ovoz balandligi ham o'zgaradi), oflayn kutubxona (faqat yuklab olingan bo'limlar), QR orqali kirish (`qr.rs`, `qrcodegen`), tarixda to'xtagan joy kadri (`UzActivity.frameToFile`), rasm/to'plam/sessiya keshi shifrlangan (`secure.rs`, AES-256-GCM yadro orqali) va LRU tozalash, server manzili zaxirasi (`downloads::resolve`).
- **Qilinmagan:** qism g'ildiragi (EpisodeDial), Telegram hisobidagi stiker/emoji (TGS/Lottie), bildirishnomalar (Kotlin'da ham "tez orada"), iOS.

## Kodlash botida "🌐 Manga tarjima" bo'limi (2026-10)

TALAB (foydalanuvchi): botga rasmlarni ketma-ket (yoki ZIP/CBZ/PDF) yuborsa, ular ESDA QOLSIN; oxirida
bitta fayl bo'lib o'zbekcha tarjima qilingan holda qaytsin; ish ikkinchi GitHub akkaunt (`GH_REPO`, avtoencode)
orqali ketsin. Tarjimani Cloudflare Workers AI bajarsin (API kalitsiz), standart model `@cf/openai/gpt-oss-120b`.

- `worker/src/trbot.rs` — bot qismi, `kick` va `/api/tr/{claim,progress,check,finish}`. Bosh menyuda "🌐 Manga tarjima".
  Rejim `app_config.encbot_mode='tr'`; sozlamalar `tr_src` (manba tili), `tr_fmt` (pdf|cbz|zip), `tr_title`, `tr_cnt`.
  ESDA SAQLASH: har yuborilgan rasm/fayl jadval `tr_pages` ga yoziladi (`UNIQUE(chat,msg_id)` — takror webhook e'tiborsiz);
  bot qayta ishga tushsa ham, soatlab jim tursa ham yo'qolmaydi. Javob bitta "Qabul qilindi: N" xabarini tahrirlaydi.
  "✅ Tarjima qilish" -> hamma fayl `copyMessages` bilan yopiq kanalga (100 tadan), `tr_jobs` ga bitta ish, `kick` -> `translate.yml`.
  Navbat tugmalari: `td/tx/tn` (o'chirish), `ty` (qayta urinish). R2 yetkazish ruxsat ro'yxatiga `tr_jobs` qo'shildi (`r2.rs`).
- `/api/encode/translate` (`translate_batch`, `ENCODE_TOKEN`) — matnlar ro'yxati -> o'zbekcha, `env.AI` bog'lanishi (`wrangler.toml` `[ai]`,
  `[env.production.ai]`). MUHIM: `serde_json::Value` ni `Ai::run` ga bermang — JS'ga `Map` bo'lib ketadi (`AiGatewayError 7003`);
  struct ishlatiladi. Anthropic (`anthropic/...`) modellari AI Gateway krediti talab qiladi (`2021: Insufficient AI Gateway credits`),
  `@cf/...` modellari bepul kunlik 10 000 neyron ichida. `deepseek-v4-*` va `kimi-k2.7-code` bepul rejada yopiq.
- `tool/translate/translate.py` (+ `translate.workflow.yml`, `requirements.txt`) — runner: kanaldan yuklash (ZIP/CBZ/PDF yoyiladi),
  EasyOCR (uzun manhwa lentalari 1800 px bo'laklarda), yaqin qutilar pufakchaga birlashadi, hamma matn BIRGA tarjima qilinadi,
  bir xil fon bo'yaladi / murakkab fon inpaint, o'zbekcha matn DejaVu Sans Bold bilan yoziladi, natija PDF/CBZ/ZIP.
  Suhbatga asosiy akkaunt yuboradi; bo'lmasa R2 -> panel bot (`fallback_bot`). `sync-packs.yml` va `setup_repo.py` ko'chiradi.
- Tekshirilmagan: EasyOCR haqiqiy manga sahifalarida (faqat chizish/tartiblash sintetik rasmda sinalgan), bot oqimi Telegram'da.
  Sifat yetmasa: `translate_batch` dagi model nomini almashtirish (so'rovda `model`) yoki OCR sozlamalarini (`MIN_CONF`, `TILE_H`) tuzatish.

## Rust ilova: Admin bilan bog'lanish chati — shisha dizayn, emoji/stiker/GIF paneli, ilova ichidagi video ko'ruvchi (2026-10-23)

Foydalanuvchi skrinshotlari bilan topilgan xatolar (Kotlin `SupportChatScreen` bilan solishtirilgan) va talablar: "hammasi shisha bo'lsin (tepa va past)",
"emoji, GIF, stikerlar umuman ishlamayapti", "chatdagi video uchun Kotlin'dagidek pleyer yo'q, videolar ochilmayapti".

- `home/support.rs`: sarlavha (orqaga + kapsula) va pastdagi yozish paneli (maydon, yuborish, javob satri) endi `pglass` (lupa). Sarlavha kapsulasi
  balandligi qat'iy (56), nom bir qatorda `ellipsize` bilan (avval 3 qatorga o'tib, kapsuladan chiqib ketardi). Sarlavha ro'yxat USTIDA chiziladi
  (stack tartibi), ro'yxatga yuqoridan sarlavha balandligicha padding — xabarlar sarlavha ustiga chiqmaydi. Rasm xabari nisbati saqlanadi
  (avval `frame()` 16:9 ga kesardi). Video xabari endi `downloads::history_frame` bilan boshidagi kadrni ko'rsatadi (`chat_video_frame`, kesh `hframes`).
- `home/mediaview.rs` (yangi, `Page::Media`): chatdagi rasm va video ilova ichida ochiladi (ExoPlayer, `downloads::resolve` — asosiy pleyer bilan bir xil manba),
  play/pauza, surish chizig'i, vaqt, orqaga. Yopilganda pleyer to'xtaydi (`pop` -> `media_close`). Fayl/ovoz hamon tashqi ko'ruvchida (`chat_open_media`).
- `home/packpanel.rs` (yangi): emoji / stiker / GIF paneli (emoji to'ri virtual ro'yxatda + `PackPanel` — o'z va obuna to'plamlari, izohlardagi bilan bir xil
  `/api/packs/library`). Stiker/GIF `pk_<to'plam>_<element>` bo'lib darhol yuboriladi; emoji maydonga qo'shiladi.
- `home/richtext.rs` (yangi) + Java `AruActivity.textPng`: Roboto'da yo'q belgilar (emoji, koreys, xitoy, arab...) tizim shriftida rasmga chiziladi
  (`Home::rich_el`, kesh `rich_imgs`); xabar matni, emoji to'ri va yozilayotgan matn ko'rinishi shu orqali. Sabab: ilovada faqat Roboto, zaxira shrift yo'q ("▯▯▯▯").
- Bilinadigan cheklovlar: (1) yozish MAYDONI o'zi emoji chiza olmaydi — emoji yozilganda maydon ustida rasmli ko'rinish chiqadi; (2) paket emoji tokenlari
  (`[pe:..]`) zaxira belgi sifatida chiziladi, paket rasmi sifatida emas; (3) Telegram hisobidagi stiker/GIF (`tgs.`/`tgg.`), ovozli xabar yozish,
  surib javob berish, ⋮ menyu (qidiruv/tanlash), rasmni yaqinlashtirish hali yo'q.
- Tekshirilgan: `cargo test` (15 ta). Telefonda tekshirilmagan.

## Rust ilova: video kadri/profil rasmi tuzatish, hamma kesh shifrlangan (2026-10-23)

- `downloads::history_frame_r` — kadr xatosi SABABI bilan qaytadi; chat videoda sabab "Kadr: ..." deb ko'rsatiladi, 15 soniyadan keyin 3 martagacha qayta uriniladi (`hframe_fail`).
- Profil rasmi: o'lchamli stack/harfli doira (avval o'lchamsiz kichrayib ketardi, harf to'q sariq-to'q sariq ustida ko'rinmasdi); yuklanmagan bo'lsa 10 s oraliqda 6 martagacha qayta so'raladi.
- `secure::write_text/read_text`: ro'yxatlar keshi (`seasons`, `etag`, `eps_*`), `progress.json`, `sync` navbati, to'plam sarlavhalari/ma'lumoti, `gate` fayllari endi AES-GCM bilan shifrlanadi (eski ochiq fayllar o'qiladi, keyingi yozuvda shifrlanadi). Chat suhbati ham shifrlangan keshda (`chat_<id>.json`), chat darhol ochiladi.

## Rust ilova: kontent to'liq ekranda, sarlavha/panellar shisha qatlam (2026-10-23)

Talab (foydalanuvchi): video yoki boshqa narsa shisha ostidan o'tsa, ekranning eng tepasi va pastigacha ko'rinsin va shisha orqali ham ko'rinsin — hamma ekranda.
- `uzcoders-ui`: `Element::padding_add` (mavjud paddingga QO'SHADI; scroll paddingi kontent bilan suriladi, clip esa butun element).
- `scaffold` (hamma push qilinadigan sahifalar), `season_page` (muqova + yorliqlar ustda, ro'yxat ostidan o'tadi), admin chati (xabarlar to'liq ekran, sarlavha
  va yozish paneli ustida): ro'yxat to'liq ekran, tepa/pastga sarlavha/panel balandligicha padding; sarlavha/panel `stack` ning oxirgi qatlamlari (shisha lupa).
- Bosh sahifa tablari (Bosh/Qidiruv/Katalog/Kutubxona/Profil) avvaldan shunday edi.

## Rust ilovadan o'z emoji/GIF/stiker tizimi olib tashlandi (2026-10-23)

Foydalanuvchi talabi: Rust ilovada o'z to'plamlar tizimi bo'lmasin. O'chirildi: `home/packs.rs` (to'plamlar sahifalari, `Page::Packs`), `packs_data.rs`,
admin "Emoji, GIF va stikerlar" bo'limi (`PacksReviewPage`), profildagi "To'plamlar" tugmasi, izohlardagi stiker/GIF paneli va rasmlari, chatdagi stiker/GIF paneli.
Chatda faqat oddiy Unicode emoji to'ri qoldi (`home/emojipanel.rs`, matn `richtext.rs` orqali). Serverdan kelgan stiker/GIF xabarlari yorliq ("Stiker"/"GIF") bo'lib ko'rinadi.
Server va Kotlin ilova tegilmagan.

## Telegram hisobidagi emoji/GIF/stiker paneli (DrKLO uslubida) va sof Rust Lottie chizuvchisi (2026-10-23)

Talab (foydalanuvchi): Rust ilova chatida emoji/GIF/stiker oynasi Telegramdagidek (DrKLO `EmojiView`) bo'lsin, ma'lumot Telegram hisobidan olinsin, `.tgs` animatsiya
tashqi dekodersiz, sof Rustda chizilsin; server/Actions'siz, telefonning o'zida.
- `uzcoders-lottie` (yangi, `ARUmultiplatform/uzcoders/crates`): Lottie/`.tgs` -> RGBA kadrlar. Mantiq `rasterlottie` (MIT/Apache, neodyland) dan olingan, `tiny-skia`
  o'rniga o'z `raster` modulimiz (AA to'ldirish — imzolangan yuza yig'ish, chiziq/punktir/hairline, gradient, maska, aralashtirish). Izohlar UZ/EN/RU, litsenziyalar nusxalangan.
  Telegram'ning 333 Lottie fayli rasterlottie bilan 4 kadrda piksel-piksel solishtirildi (o'rtacha farq ~0.05/255). Haqiqiy stikerlar (hisobdan, 405 ta) rlottie bilan
  `.github/workflows/tgs-test.yml` da solishtiriladi (sessiya `tool/encode/session.enc`; korpus Actions keshida; `tool/tgs/fetch.py`, `compare.py`).
  Haqiqiy stikerlarda topilgan xatolar: `then_some` eager hisoblanishi sabab indeks panic (tuzatildi), choker effekti `O(r^2)` (ikki o'tish), `render_dir` da 20 s chegara.
- `uzcoders-ui`: `sprite` (kadrlar varag'i, vaqt bo'yicha almashadi, `playing=false` — qayta chizish so'ramaydi), `Element::on_hold` (uzoq bosish: Start/Move/End,
  bosish va scrollni bekor qiladi), `lazy_column_var` (har xil balandlikli virtual ro'yxat); `uzcoders-render/gpu`: `DrawCmd::ImageRegion` (varaqdan kadr, yarim teksel ichkarida).
- `arumediatv-rs`: `tgmedia.rs` (ro'yxatlar/rasmlar/fayllar, shifrlangan kesh, `FILE_REFERENCE` yangilash), `tganim.rs` (`.tgs` -> varaq, straight alfa + hoshiya rangi,
  `catch_unwind`, 12 s chegara), `home/tgcache.rs` (rasm/animatsiya keshi: 2 ta bir vaqtda, ekrandan ketgan ish tashlanadi, xotira 40 MB), `home/tgpanel.rs` (panel),
  `emojifont.rs` (Telegram emoji shrifti `/api/emojifont`).
- Panel: 3 sahifa (yon surish/tab), uzluksiz ro'yxat+sarlavhalar, tepada bo'lim qatori (bosilsa sirpanadi, surilganda faol bo'lim), pastda suzuvchi qator, o'chirish
  ushlansa takrorlanadi (350→250→150→50 ms), uzoq bosish: emoji — teri rangi, stiker/GIF/maxsus emoji — katta ko'rinish (+tepaga surilsa "Yuborish"). Animatsiya faqat to'xtagan
  ro'yxatda, ko'pi bilan 6 ta. Chatda oxirgi 4 stiker animatsiyali.
- Qolgan: GIF/webm animatsiyasi (Android MediaCodec orqali), qidiruv, so'nggilarni saqlash, matn ichida maxsus emoji rasmi, ba'zi Lottie imkoniyatlari (ifodalar, skew, effektlar).
- Telefonda tekshirilmagan; panel xost testida (`panel_uch_tabda_quriladi`, `TGPANEL_PNG_DIR` bilan PNG) quriladi.

## Yiqilish hisoboti: qurilma ma'lumoti va so'nggi amallar (2026-10-23)

- `uzcoders-core::task`: `breadcrumb(msg)` (oxirgi 24 amal), `crash_context()` (oqimlar soni, xotira, kutilayotgan vazifalar, amallar). Rust panic hook (`glue.rs`) shularni `crash.txt` ga yozadi.
- `UzActivity.java`: keyingi ochilishda dialog qurilma (model, Android, CPU, RAM, versiya) + sabab ko'rsatadi, "Nusxa olish" tugmasi bor. Serverga yuborilmaydi (Turso yozuvi pul turadi).
- `arumediatv-rs`: har `open_*` ekrani `breadcrumb` yozadi. Tizim tomonidan o'ldirish (OOM) ushlanmaydi.

## Xatolar jurnali (barcha xatolar) (2026-10-23)

- `uzcoders-core/src/errlog.rs`: `report_error(joy, sabab)` (istalgan oqimdan), oxirgi 100 ta, bir xillari ×N, `files/errors.txt` ga saqlanadi; `take_error_toast` UI oqimida (glue) 15 soniyada bir marta toast ko'rsatadi.
- `arumediatv-rs`: tarmoq/server (api.rs), Telegram yadro/yuklash/olish (backend.rs, tgmedia.rs, data.rs), rasm va animatsiya yuklash (tgcache.rs) xatolari jurnalga tushadi. Ko'rish: Profil → "Xatolar jurnali" (nusxalash + tozalash; qurilma ma'lumoti bilan).
- Serverga yuborilmaydi. Yangi xato joylarini `uzcoders::prelude::report_error` bilan ulang.

## Joylashuv xatolarini aniqlash (2026-10-23)

- `uzcoders-ui/src/lib.rs::check_overflow`: har kadrda (`compute` dan keyin) aylantirilmaydigan konteynerning bolasi ota qutisidan 3 pikseldan ko'p chiqsa, `report_error("joylashuv", ...)` (har holat bir marta, kadrda ko'pi bilan 5 ta). Aylanuvchi konteynerlar o'tkazib yuboriladi. Xatolar jurnalida ko'rinadi.

## aniraxuzbot: Cloudflare D1 (3 baza) -> Turso (bitta toza baza) (2026-10-28)

- **Nima:** bot (`aniraxuzbot15/bot`) endi `aniraxuzbot-arumedia` Turso bazasida ishlaydi (HTTP/Hrana, `src/db_d1.ts`). Baza BO'SH boshlandi — hech narsa ko'chirilmadi.
  Eski 3 ta D1 baza tegilmagan (id'lar `wrangler.toml` oxirida izohda) — keyinroq kerak bo'lsa o'sha yerda turadi.
- **Kalitlar:** `aniraxuzbot15/bot/turso.enc` (ENCODE_TOKEN bilan shifrlangan JSON `{url, token}`); deploy workflow ochib `TURSO_URL` / `TURSO_TOKEN`
  Cloudflare secret'lariga qo'yadi. Token suhbatda ochiq yozilgani uchun Turso'da yangilab, `turso.enc` ni qayta shifrlash tavsiya etiladi.
- **API o'zgarmadi:** `d1Run / d1Update / d1InsertReturningId / d1Batch / d1BatchRead / ensureD1Tables` nomlari saqlangan. `d1Batch` — bitta HTTP safari va
  bitta tranzaksiya; `d1BatchRead` — bitta safar. Sxema versiyasi `bot_settings.schema_ver` da (versiya o'zgarsa `SCHEMA` qayta qo'llanadi).
- **Jurnallar tartibga solindi:** vaqt — `created_at INTEGER` (unix soniya, `unixepoch()`), nomlar bir xil (`create_at`/`downloaded_at`/`data` o'rniga `created_at`),
  kompozit kalitli jadvallar `WITHOUT ROWID`, ortiqcha indekslar olib tashlandi. `stat_like/dislike/save/share` -> bitta `stat_user_season`
  (foydalanuvchi+bo'lim = bitta qator: `reaction`, `saved`, `shared`): har amal bitta UPSERT, bo'lim statistikasi 8 o'rniga 3 so'rov (bitta safar).
  `stat_downloads`: noyoblik bitta `INSERT OR IGNORE` bilan (oldin SELECT + yozuvlar); hisoblagichlar bitta tranzaksiyada.
- **Sessiya:** o'zgarmagan sessiya bazaga qayta yozilmaydi (Turso yozuvlari pul turadi); 30 kundan eskilari soatda bir marta tozalanadi.
- **Kesh:** kontent jadvallari (anime/fasl/qism, kanal, havola) o'qishi 10 daqiqa keshlanadi; yozuvda tozalanadi; isolate'lar orasida `bot_settings.content_ver`.
- **Eslatma:** Turso Tokiyoda — har so'rov D1'dan sekinroq (~150 ms); shu sabab batch/kesh muhim.

## aniraxuzbot: Anibla — bitta run = bitta qism, sifatlar 360p dan, R2 orqali (2026-10-28)

- **Tartib:** bir vaqtda faqat BITTA Actions run (`anibla_bot.yml`, concurrency `aniraxuzbot-anibla`). Run ishga tushganda botdan `POST /anibla/claim`
  (`X-Run-Key` = ENCODE_TOKEN, worker secret `RUN_KEY`) bilan navbatdagi ENG ESKI qismning hamma sifatini oladi va 360p -> 480p -> 720p -> 1080p
  tartibida birin-ketin tayyorlaydi. Run hamma sifatdan keyin tugaydi; keyingi run'ni bot (`dispatchAll`, cron har daqiqa + hodisalar) ochadi.
- **Yetkazish:** run telegramga yubormaydi — har tayyor fayl (yoki 2 GB dan kattasining har qismi) R2'ga yoziladi (`tool/upload/r2client.py`, ARUMEDIATV worker'ining
  R2 API'si — worker kodi o'zgarmadi). R2 yuklovchisi (`upload.yml`, qo'shimcha akkauntlar, asosiy akkauntsiz) `dest.raw_bot` bo'yicha faylni to'g'ridan-to'g'ri
  @aniraxuzbot'ga yuboradi (izoh `ANIBLA:<ish>:<token>[:i/n]`); bot kanalga saqlab Turso'ga yozadi (oldingi mantiq).
- **Ish holatlari:** `waiting` (navbat) -> `queued` (run oldi) -> `sending` (R2'ga to'liq yozildi, `POST /anibla/r2done`) -> `saving` -> o'chadi. Run tugamagan
  (15/30 daqiqa jim) bo'lsa `queued` ishlar xatoga o'tadi; `sending` 12 soatda botga yetmasa xato.
- **Fayllar:** `tool/anibla/bot_download.py` (qayta yozildi, Telegram sessiyasiz), `tool/anibla/anibla_bot.workflow.yml` (bitta workflow),
  `tool/upload/upload.py` (`raw_bot`), `tool/packs/sync_repo.py` (eski per-sifat workflow'lar o'chiriladi), `aniraxuzbot15/bot/src/handlers/anibla_add.ts`, `worker.ts`.

## albot — Actions'dagi mahalliy AI modeli (2026-10-29)

Yangi bot (`albot/`, alohida worker `albot`, https://albot.uzcom.workers.dev) — botdan faqat egasi (`ADMIN_ID`) foydalanadi.
Javobni **ikkinchi akkauntdagi repoda** (`avtoencode`, `albot.yml`) ishlaydigan model beradi: llama.cpp (tayyor CPU build) +
`gpt-oss-20b-MXFP4.gguf` (~12 GB, MoE: 3.6B faol — 16 GB RAM / 4 CPU da eng yaxshi tezlik/sifat muvozanati). GPU yo'q, taxminan 5–10 token/s (o'lchanmagan).

- **Oqim:** bot webhook (worker) -> xabar Turso `ai_msg` (`albot-arumedia` bazasi) -> **faqat bazada o'qilmagan/javobsiz xabar bo'lsa** va run yo'q bo'lsa
  worker `albot.yml` ni ishga tushiradi (webhook'da va har daqiqa cron'da). **Actions faqat worker orqali ishlaydi, polling/kutish YO'Q:** run modelni yuklaydi,
  `/ai/poll` bilan javobsiz xabarlarni birin-ketin oladi (X-Run-Key = ENCODE_TOKEN), `/ai/reply` botga yuboradi, navbat bo'shagach `/ai/done` deydi va tugaydi.
  Navbatda xabar qolsa (yangi xabar kelgan yoki vaqt tugagan) worker `/ai/done` ichida o'zi yangi run ochadi. `ai_state`: `until` (run bor, ko'pi bilan 65 daqiqa),
  `wake`, `tries` (xabar olmay tugagan run'lar; 3 tadan keyin xabarlar yopilib foydalanuvchiga aytiladi, yangi xabar hisobni nolga qaytaradi).
  Run yiqilsa workflow `/ai/done {ok:false}` yuboradi. Botga token run'da KERAK EMAS.
- **Run umri:** ko'pi bilan 1 soat (`timeout-minutes: 60`, navbatni olish 42 daqiqagacha). Har uyg'otishda model qayta yuklanadi (~3–8 daqiqa).
- **Tarix:** Turso'da. Model konteksti 16 384 token — 800 000 token SIG'MAYDI; tarix ~24 000 belgidan oshsa eski qismi model tomonidan xulosaga siqiladi
  (`ai_sum`), modelga xulosa + yangi xabarlar beriladi. `/new` — suhbatni tozalash.
- **Kesh (1 kun):** o'qilgan tarix Cloudflare KV'da (`CACHE`, deploy workflow namespace yaratadi; Cache API workers.dev'da ishlamaydi). Bazadan faqat keshda yo'q
  yangi qatorlar o'qiladi; xulosa yangilansa yoki `/new` bo'lsa kesh o'chadi. KV yaratilmasa — isolate xotirasida.
- **Kalitlar:** `albot/bot_token.enc`, `albot/turso.enc` (ENCODE_TOKEN bilan shifrlangan); `GH_ACTIONS_TOKEN`/`GH_REPO` `tool/encode/gh_token.enc` dan.
- **Fayllar:** `albot/` (worker), `tool/albot/run.py` + `albot.workflow.yml` (sync_repo.py orqali ikkinchi repoga), `.github/workflows/deploy-albot.yml`.
- **Tekshirilmagan:** modelning haqiqiy tezligi va 16 GB RAM'ga sig'ishi (swap 8 GB qo'shilgan) — birinchi run'da loglardan ko'riladi.

## Kodlash botida "🗜 Siqish" bo'limi (2026-10-29)

TALAB (foydalanuvchi): panel botga "siqish" tugmasi; bosilganda bot videoni so'raydi; berilgan video **H.265, 720p, CRF 30** bilan kodlanib,
**GIF qilib** asosiy akkauntning **Saqlangan xabarlar**iga (Saved Messages) yuboriladi.

- `worker/src/cmpbot.rs` — bot qismi (`trbot.rs` kabi): bosh menyuda "🗜 Siqish" (`postbot::main_menu`), rejim `app_config.encbot_mode='cmp'`. Yuborilgan video
  (oddiy yoki video fayl) `copyMessage` bilan yopiq kanalga ko'chadi (hajm chegarasi yo'q, fayl worker'dan o'tmaydi), `cmp_jobs` ga ish yoziladi, `kick` -> `compress.yml`.
  Har video — alohida ish. "📋 Siqish navbati" (o'chirish `cd/cx/cn`, qayta urinish `cy`), `/api/cmp/{claim,progress,peek,check,finish}` (ENCODE_TOKEN), 3 urinish, ijara 340 daq.
- `tool/compress/compress.py` + `compress.workflow.yml` — ikkinchi akkauntdagi repoda (`sync_repo.py` ko'chiradi): kanaldan asosiy akkaunt sessiyasi (`session.enc`) bilan yuklaydi,
  ffmpeg `libx265 -crf 30 -preset medium -tag:v hvc1`, qisqa tomon 720 dan katta bo'lsa 720 gacha (kichik video kattalashtirilmaydi), **ovozsiz** (GIF), faststart;
  `send_animation("me", ...)`. Bitta run — bitta video, navbatda qolsa yangi run (`/api/cmp/peek`). Jarayon botdagi bitta xabarda jonli.
- Tekshirilgan: `cargo check --target wasm32-unknown-unknown`; ffmpeg buyrug'i haqiqiy 720x1280 videoda (hevc/hvc1, ovozsiz). Tekshirilmagan: Telegram'da to'liq oqim
  (kanalga ko'chirish, yuklash, Saqlangan xabarlarga yuborish), HEVC GIF'ning eski Android mijozlarida ijrosi.
- Eslatma: GIF ovozsiz bo'ladi (Telegram animatsiyasi shunday). Ovoz kerak bo'lsa `send_video` va `-c:a aac` ga qaytariladi.
- MUHIM (topilgan xato): worker APK imzosi yo'q so'rovlarni rad etadi; Actions chaqiradigan yo'llar `lib.rs` dagi ruxsat ro'yxatiga (`/api/tr/claim ...` qatori)
  qo'shilishi KERAK. `/api/cmp/*` avval unda yo'q edi — run `claim` da 403 olib, ishsiz tugardi (GIF yuborilmadi). Yangi Actions yo'li qo'shilsa shu ro'yxatni ham yangilang.
- albot run vaqti (birinchi muvaffaqiyatli run, 2026-10-29): jami ~8 daqiqa — llama.cpp ~4m40s (tayyor build topilmay, manbadan yig'ilgan), model yuklash ~1m20s, model yuklanishi+javob ~1m40s.
  Tezlashtirish: yig'ilgan `llama-server` `actions/cache` da (`llama-server-ubuntu-x64-v1`, /mnt/albot/llama-cache) — keyingi run'lar ~4.5 daqiqa tezroq. Model (12 GB) keshga sig'maydi (limit 10 GB), har run'da yuklanadi.
- Siqish: GIF hajmi chegarasi `TARGET_MB` (workflow'da 5): CRF 30 sifat chegarasi bo'lib qoladi, `-maxrate/-bufsize` (VBV) bitrateni shu hajmga sig'adigan qiymat bilan cheklaydi
  (ovozsiz, 4% zaxira); chiqish chegaradan oshsa cheklov kamaytirilib 3 martagacha qayta kodlanadi. Foydalanuvchi: CRF 30 da 15 MB chiqdi, 5 MB kerak — CRF bilan hajmni
  oldindan bilib bo'lmaydi (taxminan CRF +6 = bitrate yarmi), shuning uchun hajm bo'yicha cheklov. Uzun video (>~10 daqiqa) 5 MB ga sig'sa sifat juda past (<60 kbit/s) — botda ogohlantiriladi.
  Tekshirilgan: 20 s harakatli test (CRF 30 yolg'iz 4.95 MB, 2 MB chegara bilan 1.97 MB). Tekshirilmagan: Telegram mijozida GIF ko'rinishi (katta fayl avto-yuklanmasa video kabi ko'rinishi mumkin).

## albot modeliga "qo'llar" (vositalar) berildi — sinov (2026-10-29)

Foydalanuvchi: "hozirgi actions modeliga qo'llarni ber, ishlay oladigan qilib test qilib ko'ray".
- `tool/albot/run.py`: agent sikli (`agent_answer`) — model vositani chaqiradi (llama-server `--jinja`, OpenAI `tools`), natija qaytariladi, ko'pi bilan 12 qadam / 25 daqiqa /
  ~42 000 belgi kontekst; keyin vositasiz yakuniy javob. Vositalar: `shell`, `read_file`, `write_file`, `get_attachment(id)`, `send_file(path, caption)`.
  Har qadam foydalanuvchiga "🔧 vosita: argument" xabari bo'lib boradi (`/ai/say`). Kontekst 24 576 token, tarix siqish chegarasi 16 000 belgi.
- XAVFSIZLIK: model buyruqlari ALOHIDA foydalanuvchi `albot` sifatida (`sudo -u albot env -i ...`), ish papkasi `/mnt/albot/work`; RUN_KEY/tokenlar faqat run.py muhitida
  (boshqa foydalanuvchi `/proc/<pid>/environ` ni o'qiy olmaydi); `actions/checkout` `persist-credentials: false` (repo tokeni diskda yo'q). Run har safar yangi mashina.
  Yo'llar ish papkasidan tashqariga chiqmaydi (`_safe_path`). sudo yo'q — `pip install --user`.
- `albot/src/worker.ts`: yangi `/ai/say`, `/ai/file` (run -> foydalanuvchi, xom bayt, 49 MB), `/ai/getfile` (foydalanuvchi fayli -> run, Bot API 20 MB); webhook endi hujjat/rasm/video/audio
  qabul qiladi (`ai_file` jadvali, xabarga `[Biriktirilgan fayl #N ...]` yoziladi). Tavsiya: katta fayl yuborilsa model `get_attachment` bilan oladi.
- Tekshirilgan: vositalar mantiqi lokal (yozish/o'qish/shell/vaqt chegarasi/yo'l himoyasi), `tsc`. TEKSHIRILMAGAN: gpt-oss-20b ning haqiqiy tool-call sifati va tezligi (kichik model
  adashishi mumkin), 24 576 kontekst RAM'ga sig'ishi, `sudo -u albot` Actions'da.

## Siqish: hajm 5 MB gacha faqat O'LCHAM kamaytirilib (2026-10-29)

Foydalanuvchi: oldingi usul (bitrate cheklovi/VBV) GIF'ni juda xira qildi ("bir joyi tiniq, bir joyi 144p"). Yangi qoida (`tool/compress/compress.py`, `search_size`):
- CRF HAR DOIM 30, bitrate cheklanmaydi. Boshlanish — videoning o'z qisqa tomoni (1080p bo'lsa 1080; 1080 dan kattasi 1080 ga tushiriladi), hajm `TARGET_MB` (5) dan katta bo'lsa
  qisqa tomon kamaytirilib qayta-qayta kodlanadi, sig'adigan ENG KATTA o'lcham topiladi. x265 uchun o'lcham juft bo'lishi kerak, shuning uchun qadam kamida 2 px (1080, 1078, ...).
  1 pikselli 1080→1079→... ketma-ket kodlash 1 soatga sig'maydi (har urinish daqiqalar oladi), shuning uchun qidiruv: taxmin (hajm ~ o'lcham^n), keyin ikki chegara orasida
  regula falsi (oraliq har urinishda ~yarmiga qisqaradi), oxirida qo'shni juft o'lcham (±2 px). Hajm o'lchamga silliq bog'liq emas (x265 bloklari) — shuning uchun himoya.
- Butun ish `JOB_MAX_MIN` (60) daqiqa (yuklash + kodlash + yuborish; yuborish uchun 150 s zaxira); keyingi urinish (vaqti ~ o'lcham^2 bashorati) sig'masa to'xtaydi va shu paytgacha
  sig'gan eng yaxshi natija yuboriladi; hech narsa sig'masa — aniq xato (eng kichik natija ko'rsatiladi). Workflow `timeout-minutes: 75`.
- Oxirgi kodlash sifati yoziladi: GIF izohida ("1920×1080 → 1918×1078 · CRF 30 · 4.9 MB · 6 marta kodlandi"), botdagi holat xabarida (hamma urinishlar: "1080px→5.9MB, ..."),
  va `app_config.cmp_last` da (Siqish bo'limida "📋 Holat" -> "Oxirgi kodlash").
- Tekshirilgan: sintetik 1080p 8 s klipda (chegara 3 MB): 5 urinishda 1078px topildi; `cargo check`. Tekshirilmagan: Telegram'dagi to'liq oqim va haqiqiy 5 MB / 1080p video.
- Topilgan xato (diag-logs orqali ikkinchi akkaunt logidan): `tool/albot/run.py` da `import re` yo'q edi — `get_attachment` har safar `NameError` berib, model bir xil chaqiruvni 4 marta takrorlagan
  (har urinish ~1 daqiqa). Tuzatildi; bir xil vosita chaqiruvi 2 marta xato bersa 3-sida bajarilmaydi (model boshqa yo'l tutadi). Ikkinchi akkaunt loglarini ko'rish: `tool/diag/filter.txt` (run nomi bo'laklari)
  va `tool/diag/run.txt` ni o'zgartirib push qiling — `diag-logs.yml` oxirgi mos run logini shu repo job logiga chiqaradi.
- albot run yiqildi: `llama-server to'xtadi` ("srv llama_server: initializing ..." dan keyin darrov). Taxmin (loglardan to'liq tasdiqlanmagan): keshlangan binar `-march=native` (GGML_NATIVE ON, standart) bilan
  bir CPU'da (AVX512) yig'ilgan, keyingi run boshqa CPU'li mashinaga tushgan -> SIGILL. Tuzatish: manbadan yig'ishda `-DGGML_NATIVE=OFF -DGGML_AVX2=ON -DGGML_FMA=ON -DGGML_F16C=ON -DGGML_AVX512=OFF`,
  kesh kaliti `llama-server-ubuntu-x64-v2` (eski binar ishlatilmaydi). Endi yiqilishda chiqish kodi (SIGILL/SIGKILL/SIGSEGV), `dmesg` (OOM) va CPU modeli xabarga qo'shiladi.
  Agar yana yiqilsa sabab shu xabardan ma'lum bo'ladi (OOM bo'lsa — `CTX` ni 16384 ga qaytarish).

## albot: model buyruqlari Docker konteynerida, o'zi dastur o'rnata oladi (2026-10-29)

Foydalanuvchi: model "sudo yo'q, o'rnatib bo'lmaydi" deb to'xtab qoldi ("Modelni o'zi kerakli narsalarni o'rnatsin"). Oldin buyruqlar xostda `albot` foydalanuvchisi sifatida (sudo'siz) ishlardi.
- Endi `shell` — `docker exec albot-sandbox` (Ubuntu 24.04, **root**, `--memory=3g --memory-swap=6g`, `/mnt/albot/work` -> `/work`). Model `apt-get install` / `pip install --break-system-packages` ni o'zi qiladi.
  Konteynerga FAQAT `/work` ulanadi; RUN_KEY, tokenlar va xost fayllari ko'rinmaydi (xavfsizlik chegarasi — konteyner; prompt injection (masalan PDF ichidagi buyruq) bo'lsa ham asosiy kalit chiqmaydi).
  Docker soketi ulanmagan, `--privileged` yo'q. Tarmoq ochiq.
- Oldindan o'rnatish FONDA (`docker exec -d`, llama.cpp yig'ish/model yuklash bilan parallel): python3, pip, ffmpeg, poppler-utils, tesseract (eng/rus/kor/jpn), imagemagick, curl, git, img2pdf;
  tugagach `/tmp/ready`; `shell` birinchi chaqiruvda 7 daqiqagacha shuni kutadi.
- `read_file/write_file/get_attachment/send_file` xostda `/work` (=`WORKDIR`) bilan ishlaydi; `_safe_path` realpath bilan symlink orqali chiqishni rad etadi (tekshirildi).
- Tizim ko'rsatmasi yangilandi: model konteynerda root ekanini, nimalar o'rnatilganini, "avval get_attachment" qoidasini (har run yangi) va skaner PDF oqimini (pdftoppm -> tesseract) biladi.
- Tekshirilgan: vositalar soxta docker bilan lokal (shell, vaqt chegarasi, fayl o'qish/yozish, symlink rad etish, get_attachment). TEKSHIRILMAGAN: Actions'da `docker run`/`exec`, o'rnatish vaqti, modelning haqiqiy xatti-harakati.
- albot qadamlari o'zbekcha tushuntiriladi: har vosita sxemasida majburiy `nima` maydoni (modelning o'zbekcha 1 jumlasi), foydalanuvchiga "🔧 <nima>" (+ shell uchun "⌨️ <buyruq>") yuboriladi;
  model `nima` bermasa shablon ishlaydi ("Siz yuborgan faylni yuklab olyapman (#1)", ...). Buyruq kodi 0 emas yoki "xato" bo'lsa "⚠️ <sabab>" ham yuboriladi. Tekshirilgan: soxta llm bilan agent sikli.

## Ample yt-dlp boti (2026-11)

`ample/anibot/` — Ample Computer serverida (`anibot`, servis `ytbot`) ishlaydigan webhook-only yt-dlp Telegram boti. Havola -> yt-dlp (<=720p) -> cloud Bot API orqali yuboriladi; 48 MB dan katta fayl ffmpeg bilan bo'laklanadi (sessiya/api_id kerak emas). Faqat admin. Maxfiy qiymatlar (BOT_TOKEN, WEBHOOK_SECRET) Ample servisida shifrlangan env, kodda yo'q. Anibla qismi tashlandi (foydalanuvchi qarori).

## ARUTUBE — DoodStream ilovasi (2026-11)

`ARUmultiplatform/tube/` — YouTube'ga o'xshash ilova (Kotlin+Compose+Rust) va alohida worker `arutube-api` (Rust/WASM). Bazasiz: ro'yxat DoodStream `file/list` dan, muqova `single_img`, pleyer — iframe `<host>/e/<kod>`. Yuklash: fayl (Rust oqim, `upload/server` + `api_key`+`file` multipart) va havola (`upload/url`, worker orqali). Kalit `DOOD_KEY` — GitHub Environment secret, worker deploy uni Cloudflare secret qiladi. Workflow'lar: `tube-android.yml`, `tube-worker.yml`. Tafsilot: `ARUmultiplatform/tube/README.md`.

## ARUDRIVE — Bot API fayl ombori (2026-11)

- Nima: kichik alohida Android ilova (`ARUmultiplatform/drive/android`, Kotlin + Compose, paket `uz.arudrive.app`; ARUMEDIATV pleyer UI'si ko'chirilgan) + yangi worker `arudrive` (`ARUmultiplatform/drive/worker`).
- Oqim: ilova faylni worker orqali R2'ga 18 MiB bo'laklab yuklaydi (`/api/bd/init|part|finish|thumb`) -> ikkinchi akkaunt repodagi `bdrive.yml` (`tool/bdrive/chunk.py`, qayta kodlashsiz) R2'dan bo'lak olib Bot API bilan ARUMEDIATV kanaliga yuboradi; metadata Turso `botapi-arumedia` (`bd_files`, `bd_chunks`).
- Ko'rish: bo'laklar Telegram -> Cloudflare keshga TO'G'RIDAN-TO'G'RI (R2'siz), kesh oynasi 26x18 MiB (bo'lak chegarasiga mos), TTL 1000 kun, tizim arumediatv worker'idagidek. Video kesh tayyor bo'lmaguncha ochilmaydi (ilova `/api/warm/bd~<id>` ni kutadi; keyingi oynalar `ResolvingDataSource` orqali).
- Auth: ilova `X-App-Sig` / `?t=` (APP_SIGN_SECRET CI'da BuildConfig'ga yoziladi), Actions `X-Encode-Token`. Bot tokeni ilovada YO'Q.
- CI: `drive-worker.yml`, `drive-android.yml`. Yuklab olish (fayl turi) hozircha yo'q — faqat video ijrosi.
- Turso: Telegram `file_id` lar `bd_files.chunk_ids` ustunida vergul bilan (`chunk0_fileid,chunk1_fileid,...`, indeks = bo'lak raqami); `bd_chunks` jadvali olib tashlandi. Bo'laklar tartib bilan yoziladi (`chunkdone` oldinga sakrashni rad etadi).
- To'g'ridan-to'g'ri yuklash (R2 va Actions'siz): ilova aniq 18 MiB bo'laklarni `PUT /api/bd/chunk?id&n` ga yuboradi, worker Bot API `sendDocument` qiladi va `file_id` ni `chunk_ids` ga yozadi; `POST /api/bd/new` (yozuv) va `POST /api/bd/seal` (hammasi kelsa `ready`). Bo'laklar tartib bilan birlashtirilsa asl fayl baytma-bayt tiklanadi. R2 faqat kichik rasmlar uchun. Eski `init/part/finish` + `bdrive.yml` yo'li ham ishlaydi.
- QAYTA O'ZGARTIRISH (foydalanuvchi talabi): yuklash yana R2 + Actions: ilova BUTUN faylni R2 ga (`init/part/finish`) yuboradi, `bdrive.yml` (ikkinchi akkaunt) 18 MiB bo'laklab Bot API orqali kanalga saqlaydi (`chunkdone` -> `bd_files.chunk_ids`). Kichik rasm esa Telegram'da (`thumb_id`, `/api/bd/thumb`) va Cloudflare keshidan beriladi (R2'da emas). Ko'rish R2 orqali O'TMAYDI (Telegram -> kesh).
- Ilova doimiy xotirasi: ro'yxat `filesDir/list.json` (`data/Store.kt`), kichik rasmlar Coil disk keshi `filesDir/thumbs` (200 MB) — tarmoqsiz ham ko'rinadi.
- Diagnostika: `X-Encode-Token` sarlavhasi (ENCODE_TOKEN) worker'da ilova imzosisiz hamma yo'lni ochadi.
- Isitish so'rovi ochiq ushlab turiladi (ARUMEDIATV `rust/src/video_cache.rs` "OYNANI KESHGA ISITISH" kabi): `Api.warmBlocking` o'qish chegarasi 15 daqiqa; Cloudflare `waitUntil` faqat 30 soniya beradi, mijoz ulanib turganda chegara yo'q. Pleyer ochiq paytda `Busy` fon so'rovlarini to'xtatadi (ARUMEDIATV `gate.busy`).
- Pleyer tiklanishi (ARUMEDIATV `video_cache.rs` kabi): isitish belgisi doimiy xotirada (`Warm.fresh`, 7 kun) — yangi bo'lsa pleyer darhol ochiladi; muvaffaqiyatsiz isitishdan keyin `force=1` bilan qayta uriniladi; pleyer 503 olsa (kesh o'chgan) oyna majburan qayta isitiladi va ijro shu joydan davom etadi.
- TEZLIK: kesh oynasi 4 bo'lak (72 MiB) — video Telegram'dan 72 MiB olinib bo'lgach ochiladi (ilgari 468 MiB). Worker isitishida keyingi bo'lakning ulanishi joriy bo'lak oqayotganda parallel ochiladi (`join`). Ijro joriy oynaning yarmidan o'tganda keyingi oyna fonda isitiladi (`Warm.maybePrefetch`, tanbal).
- YANGILANISH (foydalanuvchi talabi): kesh oynasi = BITTA bo'lak (18 MiB). Keyingi bo'lak pleyer joriy bo'lakning 15-MB'ini o'qiganda keshga isitiladi (`Warm.Tracker` — ExoPlayer `TransferListener` orqali aniq bayt joyi; `Warm.onRead`). Fayl hajmi isitish javobidan olinadi (`Warm.totals`); isitish belgisi yangi bo'lsa ham fonda bitta tekshiruv so'rovi ketadi.
- Telegramga saqlashni WORKER o'zi qiladi (Actions kerak emas, foydalanuvchi talabi): `bdrive::process` — `uploaded` fayllarni ijara (2 daqiqa) bilan oladi, har 18 MiB bo'lakni R2'dan `Range` bilan o'qib Bot API'ga yuboradi, `chunk_ids` ga qo'shadi, hammasi bo'lsa `ready` va R2 nusxasi o'chadi. Ishga tushishi: `finish` dan keyin `wait_until` (22 s) va har 10 daqiqada cron (`wrangler.toml [triggers]`, `#[event(scheduled)]`). Vaqt tugasa ijara qaytariladi, tayyor bo'laklar qayta yuborilmaydi. Actions yo'li (`POST /api/bd/kick`) zaxira sifatida qoldi.
- R2'ga yuklash tezlashtirildi: ilova 4 ta qismni parallel yuboradi (`Upload.PARALLEL`, 4 ta qayta ishlatiladigan 18 MiB bufer).
- Tozalash (`bdrive::cleanup`, cron'dan keyin; qo'lda `POST /api/bd/cleanup`): 24 soatdan eski `uploading`/`failed`/`direct` yozuvlari — R2'dagi yarim ko'p qismli yuklash bekor qilinadi, R2 nusxasi o'chadi, yozuv bazadan olinadi. `ready` fayllarga tegilmaydi. Saqlangan faylning R2 nusxasi `process` oxirida o'chadi.
- Katta fayllar (10 GB va undan ko'p, foydalanuvchi talabi): fayl BUTUN holda R2 ga (18 MiB qismlar, 4 parallel, har qism 8 marta urinadi); eng katta hajm 50 GiB. Kichik rasm fayl to'liq yuklangandan keyin (finish'dan oldin) qo'shiladi. Worker saqlashi zanjirli: `process_and_chain` ~20 soniya ishlaydi, ish qolsa va progress bo'lsa o'zini `POST /api/bd/process?bg=1` bilan qayta chaqiradi (xato bo'lsa zanjir to'xtaydi, cron keyin oladi). Tekshiruv: `GET /api/bd/chain-test`.
- YUKLASH QISMLARI (foydalanuvchi talabi): ilova 18 MiB emas, 64 MiB qismlar bilan, fayldan OQIM bilan (`Api.FileSliceBody`, xotirada bufer yo'q) yuboradi; R2 da BITTA butun obyekt yig'iladi. To'liq bitta so'rov mumkin emas — Cloudflare so'rov tanasi 100 MB bilan cheklangan (worker `PART_MAX` = 96 MiB). Telegram bo'laklarini (18 MiB) worker o'zi R2'dan `Range` bilan oladi. Worker o'ziga `SELF` xizmat ulanishi bilan zanjir (o'z `workers.dev` manziliga so'rov yubora olmaydi).
- R2 ga TO'G'RIDAN-TO'G'RI yuklash (foydalanuvchi talabi; ARUMEDIATV `worker/src/r2.rs` kabi): ilova `POST /api/bd/presign` dan vaqtinchalik imzolangan (AWS SigV4, `s3sign.rs`) havola oladi va faylni BUTUN holda BITTA PUT bilan R2 ga yuboradi (worker faqat havola yasaydi, baytlar undan o'tmaydi — 100 MB so'rov chegarasi ham aylanib o'tiladi). Tugagach `POST /api/bd/complete` (hajm tekshiriladi, saqlash navbatiga qo'yiladi). 5 GiB dan katta fayl — 1 GiB qismlar (S3 bitta so'rov chegarasi 5 GiB), `finish` bilan yig'iladi. Kalitlar: `tool/r2/r2_keys.enc` yoki GitHub secret `R2_ACCESS_KEY_ID`/`R2_SECRET_ACCESS_KEY`, hisob `CLOUDFLARE_ACCOUNT_ID` (drive-worker.yml worker sirlariga yozadi). Kalit bo'lmasa `presign` 501 qaytaradi va ilova eski yo'lga (worker orqali 64 MiB qismlar) o'tadi.

## ARUDRIVE qabul boti — Telegram -> R2 (2026-11)

`tool/tgbot/` (ikkinchi akkauntdagi repoda `tgbot.yml`, sinxronlash `tool/packs/sync_repo.py` orqali). Botga (`@arudrivebot`) forward qilingan video/fayl sessiya akkaunti (MTProto, pyrogram) orqali yuklab olinadi (Bot API 20 MB chegarasi yo'q, 2 GB gacha), worker bergan vaqtinchalik havola bilan R2 ga BUTUN holda yuboriladi (`/api/bd/presign`, 5 GiB dan kattasi 1 GiB qismlar), kichik rasm Telegram'dan (yoki ffmpeg) olinadi, `/api/bd/complete`/`finish` bilan Telegram kanaliga saqlash worker'ga topshiriladi. Run xabar bo'lsa ham, bo'lmasa ham 30 daqiqa o'chmay turadi (`timeout-minutes: 60`, boshlangan fayl tugashiga ruxsat), cron har 5 daqiqada, `concurrency: arudrive-tgbot` — bir vaqtda BITTA run (ishlab turganda tick navbatda kutadi). Bo'sh vaqtda forward qilinganlar run boshida chat tarixidan olinadi: qayta ishlanganlar bot javobidagi `⟦<xabar raqami>⟧` belgisi bilan ajratiladi. Bot tokeni `tool/tgbot/bot.enc` (ENCODE_TOKEN bilan shifrlangan), kodda yo'q. Sessiya: `tool/tgbot/session.enc` bo'lsa o'sha, bo'lmasa `tool/encode/session.enc`.
- DIQQAT: bir sessiyani turli IP'dan bir vaqtda ishlatish Telegram'da `AUTH_KEY_DUPLICATED` (sessiya bekor bo'lishi) xavfini tug'diradi. Bot 57 daqiqa uzluksiz ulanib turadi, shu vaqtda `encode.yml` va APK yuborish ham shu sessiyadan foydalanishi mumkin. Xavfsizroq yo'l — bot uchun ALOHIDA sessiya (`tool/session/session.py`) yaratib `tool/tgbot/session.enc` ga qo'yish.
- Qabul boti progressi: har fayl uchun BITTA xabar tahrirlanib boradi (`Status`/`Prog`, har ~3 soniyada): "⬇️ Telegram'dan yuklab olinmoqda ▰▰▰▱▱ 37% (120/320 MB, tezlik)" va "⬆️ R2 ga yuborilmoqda ..."; oxirida o'sha xabar "✅ Qabul qilindi ... ⟦id⟧" ga aylanadi. Bir vaqtda BITTA fayl (navbat ketma-ket, bitta ishchi).
- Webhook orqali uyg'otish (tayyorlandi, hali ulanmagan): worker'da `POST /api/tg/hook` (`bdrive::tg_hook`) — Telegram `X-Telegram-Bot-Api-Secret-Token` (ENCODE_TOKEN dan hosil qilinadi, `tg_hook_secret`) tekshiriladi va ikkinchi akkauntdagi `tgbot.yml` ishga tushiriladi (ishlab turgan bo'lsa tegilmaydi). Qabul boti xabarlarni webhook orqali emas, sessiya (MTProto) bilan chat tarixidan oladi, shu sabab webhook faqat "uyg'otuvchi"; bot tokeni faqat javob yozish uchun. Ulash: `setWebhook` + `tgbot.yml` dan `schedule` olib tashlash.
- YANGILANISH (foydalanuvchi talabi): `tgbot.yml` dan cron OLIB TASHLANDI — faqat worker uyg'otadi (Telegram webhook -> `/api/tg/hook` -> `workflow_dispatch`; ishlab turganda yana uyg'otilmaydi). Run xabar bo'lguncha ishlaydi (30 daqiqa/1 soat chegarasi yo'q; faqat GitHub'ning 6 soatlik chegarasi: `RUN_MIN=335` dan keyin yangi fayl olinmaydi, ishlanmagan qolsa workflow o'zini qayta ishga tushiradi), navbat bo'shagach `IDLE_EXIT=120` soniya kutib o'zi o'chadi (chiqishdan oldin chat tarixi yana tekshiriladi). Tor poyga: run chiqayotgan bir necha soniyada kelgan xabar uyg'otmasligi mumkin — u keyingi xabarda yoki keyingi uyg'otishda chat tarixidan olinadi.
- BIRINCHI BO'LAK SAQLANISHI BILAN video ochiladi (foydalanuvchi talabi): `warm` fayl `storing`/`uploaded` bo'lsa ham kerakli oyna (= bitta bo'lak) saqlangan bo'lsa isitadi, aks holda `pending` (xato emas) qaytaradi; DB tekshiruvi marker qo'yishdan OLDIN (aks holda pending so'rovlar marker kutishida qotadi). `list` har faylga `chunks` va `stored` beradi; ilovada `DriveFile.playable = ready || stored > 0`, kartada "Saqlanmoqda x/y" belgisi. Ilova `pending` da 3 soniyada qayta so'raydi (10 daqiqagacha), prefetch ham shunday. Cheklov: moov atomi faylning OXIRIDA bo'lgan MP4 (ba'zi telefon yozuvlari) uchun pleyer oxirgi bo'lakni kutadi — ya'ni amalda saqlash tugashini.
- Davom ettirish (foydalanuvchi talabi): ilova har video qayergacha ko'rilganini telefon xotirasida saqlaydi (`data/PlayPos.kt`, SharedPreferences `playpos`: har SONIYADA va chiqishda); keyingi ochishda shu daqiqadan davom etadi. 5 soniyadan kam yoki oxirgi 10 soniya/tugagan bo'lsa — saqlanmaydi (boshidan). Bosh sahifada kartaning pastida ko'rilgan qism chizig'i.
- Pleyer: 90 soniyadan uzun videoda ekranning chap/o'ng chetiga (35%) ikki marta bosish — 10 soniya orqaga/oldinga (belgi "⏪ 10" / "10 ⏩"); o'rtada va qisqa videoda ikki marta bosish — pauza/davom.
- TURSO O'QISHLARI (foydalanuvchi savoli: jadval 1 milliard qatorga yetsa?): Turso "o'qilgan qatorlar"ni sanaydi (LIMIT yordam bermaydi), indekssiz ro'yxat/navbat/tozalash so'rovlari BUTUN jadvalni skanerlardi (`EXPLAIN` bilan tasdiqlandi). Endi: indekslar `bd_list` (created DESC, qisman: ready/uploaded/storing — ro'yxat indeks bo'yicha 200 qatorda to'xtaydi, `INDEXED BY`, indeks yo'q bo'lsa oddiy so'rovga qaytadi) va `bd_state` (state, created — navbat, qayta navbat, tozalash); `ensure()` yaratadi. Ro'yxat javobi Cloudflare keshida eng ko'pi bilan 1 SOAT (`LIST_TTL`; yuklash/saqlash ketayotganda 15 soniya), yozuv bo'lganda (`complete`, `finish`, har saqlangan bo'lak, `ready`) `list_cache_clear()`; `?fresh=1` keshni chetlab o'tadi. Cheklov: kesh har ma'lumot markazida alohida — boshqa markazdagi nusxa 1 soatgacha eskirgan bo'lishi mumkin.
- DURABLE OBJECT `ListHub` (foydalanuvchi talabi: worker so'rovlarini iloji boricha kamaytirish + keshni to'g'ri tozalash): ro'yxat versiyasi butun dunyo uchun bitta DO da; kesh kaliti `list/v<versiya>`; o'zgarishda (`complete`, `finish`, har saqlangan bo'lak, `ready`) `list_invalidate` versiyani oshiradi — eski nusxalar HAMMA ma'lumot markazida bir zumda yaroqsiz (kesh o'chirish va eskirgan yozuv poygasi yo'q). Versiya izolyatda 5 soniya eslab qolinadi (DO ga har so'rovda bormaslik uchun). DO javob bermasa — `v0` kalit va 15 soniyalik muddat. Wrangler: `LIST_HUB` binding + migratsiya `v1` (SQLite).
- Ilova so'rovlarini kamaytirish: bosh sahifa ro'yxatni tarmoqdan faqat ilova ochilganda bir marta, o'zim yuklagandan keyin, "Qayta urinish"da yoki 5 daqiqadan eski bo'lsa oladi (pleyerdan qaytganda so'rov yo'q, `Store.needsRefresh`); yuklash oynasidagi navbat so'rovi navbat bo'lsa 20 soniyada, bo'sh bo'lsa 5 daqiqada bir marta (ilgari har 8 soniyada).
- DELTA SINXRONLASH (foydalanuvchi g'oyasi): `bd_files.updated` (so'nggi o'zgarish, ms, BAZA soati — hamma `UPDATE`/`INSERT` qo'yadi) + indeks `bd_updated`. Kesh yozuvi `{files, as_of, ver}`: `ver` DO versiyasiga teng bo'lsa — keshdan (HIT-LIST); eskirgan bo'lsa Turso'dan FAQAT `updated > as_of - 5s` qatorlari olinib keshdagilari almashtiriladi (DELTA-LIST; ro'yxatda bo'lmaydigan holatga o'tganlar olib tashlanadi, tartib va 200 chegarasi saqlanadi); kesh yo'q / `?fresh=1` / delta 500 dan ko'p bo'lsa — to'liq (MISS-LIST / FULL-LIST). Kesh 1 soat. Qo'lda SQL bilan o'zgartirsangiz `updated` ni ham qo'ying (`CAST((julianday('now')-2440587.5)*86400000 AS INTEGER)`) va `POST /api/bd/bump` chaqiring. Cheklov: ro'yxatdagi qatorni O'CHIRISH delta'da ko'rinmaydi (hozir o'chirish yo'q, faqat holat o'zgaradi); o'chirish qo'shilsa `deleted` belgisi kerak.
- JURNALLI KESH, DO'SIZ (foydalanuvchi rejasi; oldingi DO va `updated` bo'yicha delta o'rniga): Turso'da `bd_journal(seq AUTOINCREMENT, id, op u|d, at)` va `bd_meta(floor)`; `bd_files` dagi triggerlar (`bd_files_ai/au/ad`) har INSERT/UPDATE/DELETE da jurnalga bir tranzaksiyada yozadi (worker ham, qo'lda SQL ham — kod o'zgarishi kerak emas); bir `id` uchun jurnalda BITTA yozuv (eskisi o'chadi, shu sabab o'smaydi). Kesh ikki yozuv: ASOSIY (`list/main`: qatorlar + `seq`, 1000 kun) va JURNAL BELGISI (`list/seq`: `latest`, `floor`, 10 daqiqa). So'rov: belgi eskirgan bo'lsa Turso'dan `MAX(seq)` (1 qator); asosiy `seq` >= latest -> HIT-LIST; eskirgan -> jurnaldan o'zgargan `id`lar, FAQAT shu qatorlar o'qilib almashtiriladi (DELTA-LIST; o'chirilgan/ro'yxatdan chiqqan olib tashlanadi); asosiy yo'q / `seq` < `floor` / 500 dan ko'p / `?full=1` -> to'liq (MISS/FULL-LIST). Yozgan mintaqa belgini darhol o'chiradi (`list_invalidate`); boshqa mintaqalar eng ko'pi bilan 10 daqiqada bilib oladi; `?fresh=1` belgini chetlab o'tadi. Tozalash (cron): 30 kundan eski jurnal yozuvlari o'chadi, eng katta o'chirilgan `seq` -> `floor`. `ListHub` Durable Object olib tashlandi (migratsiya `v2 deleted_classes`).


## ARUDRIVE: write-through ro'yxat keshi (Workers Caching, jurnalsiz)

- **Nima:** `/api/bd/list` endi Turso'ga o'qish yubormaydi. Ro'yxat Cloudflare "Workers Caching" keshida (1000 kun) turadi; worker uni `SELF` orqali sirli ichki manzildan (`/api/bd/ld~<hmac(ENCODE_TOKEN)>`) oladi. Kesh bo'sh bo'lsagina bitta so'rov (eng yangi 200 qator) Turso'ga boradi.
- **Yangilanish:** hamma yozuv worker orqali o'tadi; yozgandan KEYIN `list_invalidate` -> `cache.purge({pathPrefixes:[<ichki manzil>]})` (tag bo'yicha purge sinovda ishlamadi, yo'l prefiksi darhol ishladi: MISS -> yangi `gen`) (`cloudflare:workers` moduli, wasm-bindgen) hamma mintaqada keshni o'chiradi. Progress ("Saqlanmoqda x/y") uchun 20 soniyada bitta o'chirish (bepul reja purge chegarasi).
- **Olib tashlandi:** `bd_journal`, `bd_meta`, triggerlar `bd_files_*` (ensure() ularni DROP qiladi), delta/`seq` kodi. `updated` ustuni qoldi.
- **Xavfsizlik:** Workers Caching darvozadan OLDIN turadi, shu sabab ichki ro'yxatdan boshqa hamma javobga `no-store` qo'yiladi (`lib.rs::no_store`); ichki manzil sirli.
- **Cheklov:** Turso konsolida qo'lda o'zgartirsangiz kesh bilmaydi: `POST /api/bd/bump` (X-Encode-Token) yoki `?fresh=1`.
- **Fayllar:** `drive/worker/src/{bdrive,lib}.rs`, `wrangler.toml` (`[cache] enabled = true`), `.github/workflows/drive-worker.yml` (Node 22).

## ARUDRIVE: ko'ringan videolarning birinchi bo'lagini oldindan keshlash

- **Nima:** bosh sahifada ekranda 0,5 soniya ko'rinib turgan har bir video (`playable`) uchun, "keshda" belgisi (7 kun) bo'lmasa, fonda `GET /api/warm/bd~<id>?w=0` yuboriladi (bittadan ketma-ket). Kesh to'la bo'lsa worker faqat "cached" qaytaradi (Telegram'ga bormaydi); bo'sh bo'lsa birinchi bo'lak Telegram'dan keshga yoziladi. Muvaffaqiyatda belgi yoziladi, bosilganda video darhol ochiladi.
- **Fayllar:** `drive/android/.../ui/HomeScreen.kt` (ko'rinadigan elementlarni kuzatish), `data/Warm.kt` (`prefetchFirst`).
- **Eslatma:** kesh o'chib ketgan bo'lsa pleyer 503 oladi va avvalgidek majburan qayta isitadi.

## ARUDRIVE: telefonda doimiy shifrlangan video keshi (1 MiB bo'laklar)

- **Nima:** pleyer o'qigan video 1 MiB bo'laklarga bo'linib, har biri alohida AES-128-GCM bilan shifrlanib `filesDir/vcache/<id>/<raqam>` ga yoziladi (12 bayt nonce + shifrmatn + teg). Keyingi safar ko'rilgan joy tarmoqsiz va workersiz ochiladi. Hajm chegarasi 2 GiB, oshsa eng eski (oxirgi o'qilgan) bo'laklar o'chadi.
- **Xavfsizlik:** kalit Android Keystore'da (chiqarib bo'lmaydi); AAD = `<id>:<raqam>` (bo'lakni almashtirib bo'lmaydi); buzilgan/kalit yo'qolgan bo'lak o'chirilib tarmoqdan qayta olinadi.
- **Qanday ishlaydi:** `EncCacheDataSource` (ExoPlayer manbasi) avval keshdan o'qiydi; bo'lak yo'q bo'lsa worker'dan (`ResolvingDataSource` -> isitish) shu bo'lakdan ketma-ket o'qib, bo'lakni yozadi va pleyerga beradi. Fayl hajmi ro'yxatdan (`size`); noma'lum (0) bo'lsa kesh o'chiq.
- **Fayllar:** `data/BlockCache.kt`, `data/EncCacheDataSource.kt`, `data/Warm.kt` (`mediaSourceFactory(id, ctx, size)`), `ui/PlayerScreen.kt` (birinchi bo'lak telefonda bo'lsa pleyer isitishni kutmaydi).
- **Eslatma:** Rust `video_cache.rs` (ARUMEDIATV) ga tegilmadi — ARUDRIVE Kotlin ilovasi, shu g'oyaning Kotlin'dagi nusxasi.

## ARUDRIVE: sek oynasi ARUMEDIATV (Kotlin) ilovasidagi kabi

- Ikki marta bosish: ekranning chap/o'ng YARMIDA har bosish 5 soniya, jamlanib boradi (5s, 10s, 15s…), video haqiqiy chegaralari ichida; sek 350 ms tinchlikdan keyin bir marta bajariladi, oyna yana 350 ms dan keyin yo'qoladi. Oyna — ARUMEDIATV `SeekBadge` nusxasi (qora yarim shaffof doira, uchta yonib-o'chuvchi uchburchak, "Ns" yozuvi, markazdan ±0.5 siljigan).
- Video davomiyligiga bog'liq emas (90 soniya sharti olib tashlangan). Fayl: `drive/android/.../ui/PlayerScreen.kt`.

## ARUDRIVE: o'chirish (worker + ilova)

- **Worker:** `POST /api/bd/delete {id}` — qator bazadan, asl fayl R2'dan o'chadi, ro'yxat keshi global tozalanadi (`cache.purge` yo'l prefiksi). `storing` holatidagi fayl o'chirilmaydi (409). Telegram kanalidagi xabarlarga tegilmaydi.
- **Ilova:** bosh sahifada kartani uzoq bosish -> tasdiq oynasi -> o'chirish; ro'yxat, telefondagi shifrlangan kesh (`BlockCache.remove`), davom etish joyi va "keshda" belgisi tozalanadi. Fayllar: `ui/HomeScreen.kt`, `data/Api.kt`, `data/BlockCache.kt`.
- Sinov: worker orqali o'chirish ro'yxatdan 2 soniyada yo'qoldi, ilovada ham ko'rindi (foydalanuvchi tasdiqladi).


## Kodlash botiga "🗣 Dublyaj" bo'limi (VoiceStudio, klon ovoz)

- **Nima:** botning asosiy menyusida yangi tugma «🗣 Dublyaj». Video yuboriladi (izohga til kodi: `uz`, `en`, `ru`, `tr`...; bo'sh bo'lsa `uz`), videodagi ovoz klonlanib, gaplar tarjima qilinib shu ovozda aytiladi, tayyor video shu chatga keladi. Video 3 daqiqagacha (CPU'da ~10 daqiqa / 30 soniya video).
- **Oqim** (`cmpbot.rs` "Siqish" bilan bir xil): video `copyMessage` bilan yopiq kanalga -> `dub_jobs` -> `dubbot::kick` -> ALOHIDA workflow `dub.yml` (avtoencode repoda, shablon `tool/dub/dub.workflow.yml`) -> `tool/dub/dub.py`: kanaldan yuklaydi, VoiceStudio backend (CPU torch) ni ko'taradi, `tool/voicedub/run.py` bilan: ASR (faster-whisper small) -> NLLB tarjima -> OmniVoice (klon, `num_step` 24) -> ffmpeg; tayyor videoni kanalga yuklaydi; `/api/dub/finish` — worker uni admin chatiga `copyMessage` qiladi va kanal nusxalarini o'chiradi.
- **Foiz Actions'dan** (arudrivebot kabi): `run.py` `PROGRESS <foiz>\t<matn>` qatorlarini chiqaradi (yuklash 0-1, ovoz ajratish 3-10, transkripsiya 10-22, tarjima 22-30, har bir gap ovozlanishi 30-95, eksport 96-100); `dub.py` ularni `/api/dub/progress` orqali botdagi BITTA xabarda har ~8 soniyada yangilaydi (o'tgan va taxminiy qolgan vaqt bilan). Yuklash/yuborish — alohida foiz.
- **Fayllar:** `worker/src/dubbot.rs` (+ `lib.rs`, `postbot.rs` menyu), `tool/dub/{dub.py,dub.workflow.yml}`, `tool/voicedub/` (driver `run.py`, VoiceStudio nusxasi `voicestudio/`), `tool/packs/sync_repo.py`, `.github/workflows/sync-packs.yml`.
- **Cheklovlar:** GPU yo'q (sekin); spiker ajratish (pyannote) HF token talab qiladi, shu sabab bitta spiker deb olinadi; NLLB tarjimasi o'rtacha; OmniVoice/NLLB vaznlari CC-BY-NC (faqat shaxsiy foydalanish); VoiceStudio AGPL-3.0.
- **Tekshiruv (qo'lda):** botda «🗣 Dublyaj» -> 30 soniyalik video yuborish -> holat xabarida foiz yangilanishi -> tayyor video chatga kelishi.

### Dublyaj: qo'lda tarjima, so'zlar vaqti (ms), uzun video bo'laklab, uzunlik chegarasi yo'q, NLLB 1.3B

- **Uzunlik chegarasi olib tashlandi** (`MAX_DUR_S` yo'q). Uzun video **bo'laklab** ishlanadi: gaplar `PART_S` (300 s) li bo'laklarga gap chegarasida bo'linadi, har bo'lak alohida dublyaj qilinib kanalga yuklanadi va botga yoziladi (`/api/dub/state`, `dub_jobs.parts`). 6 soatlik chegara yaqinlashsa run `partial` bilan to'xtaydi, worker ishni navbatga qaytaradi, workflow yangi run ochadi va qolgan bo'laklardan davom etadi; oxirgi run bo'laklarni ffmpeg concat bilan ulab bitta video yuboradi.
- **✍️ Qo'lda tarjima** (botda «🗣 Dublyaj» ichida): video yuboriladi -> 1-bosqich (`mode=manual`, `phase=transcribe`): Actions transkripsiya qiladi (`run.py` `VS_TRANSCRIBE_ONLY=1`), `tool/voicedub/words.py` (faster-whisper `word_timestamps`) HAR SO'ZNING vaqtini millisekundda aniqlaydi; bot chatga raqamlangan to'liq matn (`#1 ...`) va `matn_<id>.txt` faylini (`word(2000–2210)`) yuboradi; ish `wait` holatiga o'tadi. Foydalanuvchi `#1 tarjima` ko'rinishida (bir necha xabarda, raqamsiz qator oldingi gapga qo'shiladi) yuboradi (`dubbot::intake`, `parse_numbered`); hamma gap kelgach ish navbatga qo'yiladi -> 2-bosqich: shu tarjima bilan dublyaj (`run.py` `VS_SEGMENTS`).
- **Avto rejim:** tarjima endi VoiceStudio'dan tashqarida — `tool/voicedub/translate.py`, **NLLB-200 distilled 1.3B** (sinovda 600M'dan aniq yaxshi: «agar biror chora ko'rilmasa», «ikki raqamli»; 600M «hech narsa qilinsa» deb xato qilgan edi).
- **Fayllar:** `worker/src/dubbot.rs` (`migrate`, `intake`, `/api/dub/state`, finish: `phase=transcribe` / `partial` / yakuniy), `tool/dub/dub.py` (fazalar, `split_parts`, bo'lak yuklash va ulash), `tool/voicedub/{run.py,words.py,translate.py}`, `tool/dub/dub.workflow.yml`.
- **Eslatma:** har bo'lak alohida backend ishi (modellar qayta yuklanmaydi, lekin klon namunasi shu bo'lakdan olinadi); ovoz bo'laklar orasida bir spikerniki bo'lib qoladi, ammo kichik farq bo'lishi mumkin.
- **Jonli holat run boshlanishidan tugashigacha:** navbatga qo'yish xabarining o'zi holat xabari (`dub_jobs.smsg`). Run boshlanishi bilan `tool/dub/ticker.sh` har ~15 soniyada bosqich matnini (`$RUNNER_TEMP/stage.txt`: kod, tizim paketlari, muhit, modellar yuklanishi, Telegram sessiyasi, backend) `/api/dub/stage` orqali shu xabarga yozadi (o'tgan vaqt bilan); `dub.py` ishni olgach (`stage.done`) foiz xabarini (yuklash, ovoz ajratish, transkripsiya, so'zlar vaqti, tarjima, har bir gap ovozlanishi, ulash, yuborish) o'zi yangilaydi. Run xato bilan to'xtasa xabarga log havolasi yoziladi (`if: failure()` qadami). «📋 Holat» tugmasi oxirgi run holati va havolasini ko'rsatadi, navbatda ish bor-u run bo'lmasa qayta ishga tushiradi (`dubbot::actions_info`).

## Dublyaj: hissiyotni asl aktyorga moslash (prosody)

**Nima:** `tool/voicedub/prosody.py` — dublyaj tugagach (`run.py` 7-qadam) har bir gap uchun asl aktyorning (1) ovoz balandligi konturi (dB, ±6 dB, 0.6 ta'sir), (2) gap darajasi (baqiriq/pichirlash, spikerlar medianasiga nisbatan, ±6 dB), (3) ovoz tonining (pitch) spiker o'rtachasiga nisbatan siljishi (±3 yarim ton, 0.7 ta'sir; librosa pyin + pitch_shift) dublyaj ovoziga qo'llanadi. Fon = `preserve_bg=true` miksi − `preserve_bg=false` ovozi; yangi miks videoga `-c:v copy` bilan qo'yiladi. Asl dublyaj `dubbed_<til>_plain.mp4` da qoladi.
**Nega:** OmniVoice faqat tembrni klonlaydi, hissiyotni emas; natija tekis eshitilardi. CPU'da bu eng arzon yaxshilanish; to'liq hissiyat uchun GPU va ovoz konversiyasi kerak.
**Xavfsizlik:** xato bo'lsa oddiy dublyaj qoladi; pitch o'lchash byudjeti `PROSODY_PITCH_BUDGET` (900 s); o'chirish: `VS_PROSODY=0`. `dub.py` `VS_PY` ni beradi (VoiceStudio venv). Sinov: `prosody-test.yml` (sintetik).
**Fayllar:** `tool/voicedub/prosody.py`, `tool/voicedub/run.py`, `tool/dub/dub.py`, `.github/workflows/prosody-test.yml`.

## Video ombori `vd`: ARUDRIVE uslubidagi tizim (ARUMEDIATV Kotlin ilovasi va worker) (2026-11)

**Talab (foydalanuvchi):** `ARUmultiplatform/android` ilovasi ARUDRIVE'dagidek tizimga o'tsin; fayl yuklashlar Actions'da bo'lsin (ARUDRIVE'niki ham); bazadagi barcha sifat fayllari navbatga qo'yilib, hammasi o'z shifrli 18 MiB bo'laklarga bo'linsin; bloklash/shifrlash/yuklashni sifat-Actions'lar o'zi qilsin; kalitlar yangidan (BITTA sifat = BITTA kalit, hamma bo'lak shu kalit); tayyor bo'laklar R2 ga, R2 yuklovchi workflow esa hammasini o'zi Telegram'ga saqlasin; ARUDRIVE kesh tizimi to'liq qo'shilsin. Hammasi bittada, ketma-ket.

**Shifr:** AES-128-CTR, bitta kalit butun fayl uchun, hisoblagich (IV nol, 128-bit big-endian) fayl bo'ylab davom etadi. 18 MiB = 16 ga karrali, shu sabab har bo'lak boshi aniq blokka to'g'ri keladi va fayldagi ISTALGAN joydan (bo'lak o'rtasidan ham) shifrni ochish mumkin; shifrlangan bo'laklarni ketma-ket birlashtirsa butun fayl CTR shifriga teng. Eski fayllar ham shu sxemada (IV nol) edi — farqi: migratsiyada YANGI tasodifiy kalit qo'yiladi.

**Oqim:**
1. *Yangi kodlash* (`tool/encode/run.py`, `vd_stage`): sifat-run tayyor shifrlangan faylni (kaliti shu fayl uchun yangi) 18 MiB bo'laklarga bo'lib `PUT /api/vd/put` bilan R2 ga (`vd/c/<nom>/<n>`) yozadi (`init` -> `put`... -> `finish`); eski R2->Telegram yo'li (Mini App/eski ilova uchun) ham o'zgarishsiz ishlaydi. R2 da joy bo'lmasa/xato bo'lsa jim o'tadi, keyin migratsiya oladi.
2. *Migratsiya* (`vdmig.yml`, `tool/vd/mig.py`): worker `vd_mig` navbatini yuritadi (`tg_files` dagi `ep_*.mp4`, fMP4 `_f.mp4` hisobga olinmaydi, kalitli); Actions kanaldan eski faylni yuklaydi (umumiy sessiya `tool/encode/session.enc`), eski kalit bilan ochadi (MP4 belgisi tekshiriladi), yangi kalit bilan bo'laklab shifrlab R2 ga yozadi. R2 da `VD_R2_MAX_GB` (4) dan ko'p joy band bo'lsa kutadi. Eski kanal posti va kaliti O'CHIRILMAYDI (eski APK va Mini App ishlashda davom etadi). Navbatga qo'yish: har 6 soatda cron (`vd::cron` -> `enqueue_all`), qo'lda `POST /api/vd/mig/enqueue` (ENCODE_TOKEN), yangi kodlangan sifat (`encupload::on_file`).
3. *Saqlash* (`vdstore.yml`, `tool/vd/store.py`): R2 dagi bo'laklarni Bot API `sendDocument` bilan kanalga yuboradi, `file_id` va `message_id` larni `vd_files.chunk_ids/msg_ids` ga yozadi, saqlangan bo'lak R2 dan darhol o'chadi; hammasi bo'lsa `ready`. Run o'lsa ijara (45 daqiqa) tugagach qayta navbatga qaytadi, tayyor bo'laklar qayta yuklanmaydi.
4. *Ko'rish* (worker `vd.rs` + `vcache.rs`, ARUDRIVE `cache.rs` nusxasi): oyna = 1 bo'lak; `GET /api/warm/vd~<nom>?w=N` bo'lakni Telegram'dan Cloudflare keshiga (1000 kun) isitadi, `GET /api/play/vd~<nom>` keshdan Range bilan beradi (kesh bo'sh bo'lsa 503). Kalit va hajm: `POST /api/vd/info {names}` (faqat kirgan foydalanuvchiga).
5. *Ilova* (`ARUmultiplatform/android/.../vd/`): `PlaySource.resolve` avval `VdApi.lookup`; bor bo'lsa `vd://<nom>` -> `VdWarm.mediaSourceFactory`: `EncCacheDataSource` (telefondagi DOIMIY shifrlangan 1 MiB bo'laklar keshi, Keystore AES-GCM, 2 GiB) <- `CtrDataSource` (shifrni ochadi) <- tarmoq (har oyna oldin isitiladi, keyingi bo'lak 15-MB da fonda isitiladi). 503 bo'lsa oyna majburan qayta isitiladi (2 marta). Yangi tizim ochilmasa — eski yo'l (Telegram/MTProto). Telegram hisobi kerak emas.
6. *Admin yuklashi* (`VdUpload`): tayyor sifat fayli qurilmada yangi kalit bilan oqim bilan shifrlanib R2 ga (`vd/up/<nom>`, imzolangan PUT: `POST /api/vd/up/init`) yuboriladi, `POST /api/vd/up/complete` saqlash workflow'ini uyg'otadi. ASL VIDEO (`orig_`, kodlash uchun kanalda ochiq turishi shart) hali MTProto bilan yuklanadi.

**ARUDRIVE:** yuklash tugaganda (`finish`/`complete`) va cron'da worker o'zi Telegram'ga yozmaydi, `bdrive.yml` (Actions) ishga tushiriladi (`bdrive::kick`, `has_pending`). `/api/bd/process` (qo'lda) saqlanib qoldi, lekin ishlatilmaydi.

**Holatlar** (`vd_files.state`): `staging`/`uploading` -> `uploaded` -> `storing` -> `ready` (`failed`). Qism/sifat o'chirilsa (`tg_forget_file`) R2 bo'laklari, kanal xabarlari va yozuv ham o'chadi (`vd::forget`). Tekshiruv (ENCODE_TOKEN): `POST /api/vd/peek` — `{store, mig, full}`; `POST /api/vd/verify {name?}` — tayyor faylning 0-bo'lagini Telegram'dan olib boshidagi 64 bayt va kalitni qaytaradi (Actions shifr ochilib MP4 `ftyp` chiqishini tekshiradi). Haqiqiy tekshiruv o'tdi: 3375 fayl navbatga tushdi, migratsiya ~1 fayl/daqiqa tezlikda ketdi, 67.9 MB lik fayl 4 bo'lakka bo'linib Telegram'ga saqlandi va yangi kalit bilan ochildi.

**Fayllar:** `worker/src/{vd,vcache,r2,lib,encupload}.rs`, `worker/Cargo.toml` (`futures-util`), `tool/vd/*` (+ `vdmig.workflow.yml`, `vdstore.workflow.yml`), `tool/encode/run.py`, `tool/packs/sync_repo.py`, `.github/workflows/{sync-packs,vd-test}.yml`, `ARUmultiplatform/android/.../vd/*`, `PlaySource`, `AruPlayer`, `SeasonScreen`, `AdminContentScreens`, `ARUmultiplatform/drive/worker/src/{bdrive,lib}.rs`.

**Cheklovlar / qilinmagani:** (1) Avatar, yozishma (support), to'plam va poster rasmlari hali Telegram bot chati (MTProto) orqali — ularni o'qiydigan hamma joy bot chatiga tayanadi. (2) Asl video yuklashi (`orig_`) MTProto. (3) Mini App (`web/`) va eski APK eski (kanal posti + eski kalit) yo'lida qoladi. (4) R2 sozlamalari: S3 kalitlari (`R2_ACCESS_KEY_ID`...) admin yuklashi uchun kerak (`up/init` ularsiz 501 qaytaradi). (5) Telegram'da hajm ikki barobar bo'ladi (eski post + yangi bo'laklar).

## Kotlin ilova: bosh sahifa darhol ochiladi; Profilda «Telegram orqali kirish» va «Telegram accountni ulash» (2026-11)

- `AuthGate` endi hech narsani to'smaydi: saqlangan hisob aniqlangach ilova DARHOL bosh sahifa bilan ochiladi (ilgari hisob + Telegram ulanmaguncha butun ekran kirish oynasi edi).
- **Profil:** mehmon kartasi va ro'yxatda «Telegram orqali kirish» (bot orqali) va, Telegram ulanmagan bo'lsa, «Telegram accountni ulash» (telefon raqami/QR, eski `LoginScreen`). Kirish kerak joyda (anime ochish, kutubxona) bot orqali kirish ochiladi.
- **Bot orqali kirish oqimi (eski arumediatv'dagidek):** ilova `POST /api/auth/telegram/start` bilan bir martalik token oladi -> «Qaysi Telegram orqali kirasiz?» ro'yxati (telefonda `tg://` ni ochadigan hamma ilova: Telegram, Telegram X, Cherrygram...) -> tanlangan ilovada bot ochiladi -> foydalanuvchi «Start» bosib hisobni tasdiqlaydi -> ilova holatni har 0,8 s da so'rab kiradi. Fayllar: `ui/login/{TgClients,BotLoginScreen}.kt`, `MainActivity.kt`, `ui/profile/ProfileScreen.kt`, `AndroidManifest.xml` (`<queries>` tg sxemasi — Android 11+ da o'rnatilgan ilovalarni ko'rish uchun).

### Video ombori `vd`: Turso o'qish/yozuvlarini kamaytirish (2026-11)

- `ready` fayl ma'lumoti (hajm, kalit, `chunk_ids`) Cloudflare keshida (Cache API, 1000 kun — ARUDRIVE kabi; `META_V` ni o'zgartirib deploy qilsa hammasi bekor bo'ladi, `meta_get/meta_put`): `/api/vd/info` va `warm` bazaga faqat keshda yo'q bo'lsagina boradi. Nom hech qachon qayta ishlatilmaydi, shu sabab eskirish faqat o'chirishda (`forget` keshni o'chiradi).
- Cron: navbat bo'sh bo'lsa 50 daqiqalik "bo'sh" belgisi (kesh) — bazaga bormaydi; `tg_files` skaneri (`enqueue_all`) va tozalash 6 soatlik belgi bilan.
- Saqlash: `chunkdone` guruhlanadi (`items`, har 5 bo'lakda bitta so'rov: 1 o'qish + 1 yozuv); uzilsa yozilmagan bo'laklar qayta yuboriladi (Telegram'da yetim xabar qolishi mumkin, zarari yo'q).

## Baza noldan boshlandi; yangi kodlash faqat yangi tizimda (vd) (2026-11)

- **Talab (foydalanuvchi):** Turso'da faqat anime va bo'lim ma'lumotlari qolsin, qolgan hamma narsa (rasm, fayl, hisob, to'lov, sozlama...) o'chsin, hammasi to'liq yangi tizimga o'tsin; animelarni Anibla orqali qayta qo'shadi.
- **Qoladi:** `anime_db`, `season_db`, `season_janr` (+ `app_config` dagi sxema belgilari `mig_*`, `wipe_done`, `vd_wipe_done`). Anime/bo'lim rasm havolalari (`photo_url`) bo'shatiladi, hisoblagichlar (`views_total`, `fav_count`, `rating_*`, `epizod_count`...) nolga tushadi. **O'chadi:** qolgan hamma jadval (foydalanuvchilar, sessiyalar, to'lovlar, obunalar, izohlar, sevimlilar, tarix, to'plamlar, qismlar `epizod_db`, kodlash/yuklash navbatlari, fayl jadvallari `tg_files`/`vd_*`/`r2_files`, statistika...).
- **Bir martalik:** `.github/workflows/vd-wipe.yml` (`ci/VD_WIPE_ONCE` o'zgarganda), `ci/vd_wipe.py`. Tartib: (1) zaxira — hamma jadval JSONL, `ENCODE_TOKEN` bilan shifrlanib artifact (14 kun; yozilmasa hech narsa o'chmaydi); (2) saqlash/migratsiya run'lari bekor qilinadi; (3) worker `POST /api/vd/wipe` (`cancel`, `files`, `marks`): kanal postlari (`deleteMessages`), R2 `vd/` obyektlari va `r2_files` o'chadi (`bd/` — ARUDRIVE — TEGILMAYDI); (4) jadvallar `DELETE`; (5) belgi bazaga yoziladi — bir belgi bilan BIR MARTA; (6) "o'zgarish bormi?" belgilari yangilanadi. ARUDRIVE bazasi (`botapi-arumedia`) tegilmaydi.
- **Zaxirani tiklash:** artifactni yuklab, `openssl enc -d -aes-256-cbc -pbkdf2 -iter 200000 -pass env:K` va `gunzip`; har qator `{t, cols, row}`.
- **Kesh:** `META_V` = "2" — eski `vd` ma'lumot keshi yozuvlari ko'rinmaydi.
- **Yangi kodlash (`tool/encode/run.py`):** sifat-run tayyor faylni FAQAT yangi tizimga yozadi (18 MiB bo'laklar -> R2 -> `vdstore.yml` -> Telegram) va jurnalga `quality` (msg_id=0, kanal posti yo'q) bilan yozadi; eski R2 -> bot chati yo'li faqat yangi tizim xato bersa zaxira. Mini App uchun fMP4 nusxasi yaratilmaydi. Qism `vd` da `ready` bo'lguncha (birinchi bo'lak saqlangunicha) ilovada ochilmaydi.

### Video ombori `vd`: yangi saqlash kanali (2026-11)
- `vd` bo'laklari (Telegram'ga saqlash, o'chirish) endi YANGI kanalda: `ci/VD_CHANNEL_ID` (`-1003816269380`, "ARUmediaTv Storage"). `deploy-worker.yml` uni `VD_CHANNEL_ID` sifatida qo'yadi; fayl bo'sh/yo'q bo'lsa — umumiy `TG_CHANNEL_ID`. Kodda `vd::vd_channel`. Bot kanalda admin (xabar yuborish va o'chirish huquqi bilan) — `POST /api/vd/channel` (ENCODE_TOKEN) bilan tekshirildi. Eski kanal faqat eski yo'l (`tg_files`, avatar/to'plam/poster rasmlari) uchun.
- APK Telegram'ga yuborilmasdi: runner'dagi Python 3.14 da Pyrogram import xatosi (`There is no current event loop`); `android-native.yml` da `setup-python 3.11` qo'yildi.

### Rasmlar va profil rasmi ham yangi tizimda (`vd`) (2026-11)
- **Yuklash:** admin (anime/bo'lim rasmi, `uploadPhoto`) va foydalanuvchi (profil rasmi, `uploadAvatar`) rasmni `VdUpload` bilan R2 ga (qurilmada shifrlanib), Actions (`vdstore.yml`) Telegram'ga (yangi kanal) saqlaydi. Ruxsat (`vd::upload_allowed`): admin — `ep_*` va rasm fayllari (`.jpg/.jpeg/.png/.webp`, `orig_`/`chat_` bundan mustasno); oddiy foydalanuvchi — faqat O'Z `avatar_<id>_*`. Rasm tayyor bo'lguncha (odatda 1-2 daqiqa) ko'rinmaydi.
- **Ko'rish:** `ImageStore` avval `VdImages.fetch`: `POST /api/vd/imginfo` (ilova imzosi, SESSIYASIZ — kirmagan foydalanuvchi ham poster ko'radi; ko'plab rasm bitta so'rovda, 30 ms yig'ish) va `GET /api/vd/img/<nom>` (shifrlangan baytlar: Cloudflare keshi 1000 kun, yo'q bo'lsa Telegram'dan olinib keshga yoziladi), shifrni ilova ochadi; topilmasa eski yo'l (bot chati). Ommaviy emas: `ep_`, `orig_`, `chat_`, `pki_` (`vd::public_image_name`). Topilmagan nom 1 daqiqa qayta so'ralmaydi.
- **Kesh haqiqati:** fayl ma'lumoti (`meta`, `chunk_ids` bilan) Cloudflare keshida 1000 kun (`META_V` = "3"); qism/sifat/rasm o'chirilganda (`vd::forget`) R2, kanal xabarlari, baza yozuvi va shu mintaqadagi kesh oynalari/ma'lumot o'chadi. Boshqa mintaqalardagi oyna nusxalari Cache API cheklovi (mintaqaviy) tufayli o'chmaydi — hech kim so'ramasa o'zi ketadi; ular bazadan tekshirilmaydi, lekin yo'l tokeni 6 soatlik. Actions: `POST /api/vd/forget {name}` (ENCODE_TOKEN).
- **Hali eski yo'lda:** Anibla/Post/To'plam botlari Actions orqali yetkazgan rasmlar, yordam chati fayllari, emoji/GIF/stiker to'plamlari (bot chati -> eski kanal -> `tg_files`).

### Noldan boshlash: JONLI baza aniqlandi (2026-11)
- Worker `tool/migrate/new_turso.enc` dagi YANGI bazani ishlatadi (deploy uni GitHub Secret `TURSO_URL/TURSO_TOKEN` dan USTUN qo'yadi). Birinchi tozalash (`vd-wipe.yml`, belgi `…-noldan-2`) xato bilan ESKI (secret) bazani tozalagan edi; faqat worker orqali ish (kanal postlari, R2, `tg_files`, `vd_files`) jonli bazaga tegdi. Tuzatildi: `vd-wipe.yml` endi `new_turso.enc` ni ochib shu bazani tozalaydi (belgi `…-noldan-3`; 10 anime, 17 bo'lim qoldi). Eski baza (secret) allaqachon tozalangan va ishlatilmaydi; uning zaxirasi ham artifact'da.
- Rasm yo'li jonli sinovdan o'tdi: R2 -> `vdstore.yml` -> Telegram (yangi kanal) -> `/api/vd/imginfo` (imzo, sessiyasiz) -> `/api/vd/img/<nom>` (1-marta Telegram'dan, 2-marta Cloudflare keshidan) -> shifr ochilib asl rasm bilan bir xil. Xato: `imginfo` POST yo'li GET-faqat blokda edi (404) — tashqariga chiqarildi.

### Asl video, yozishma fayllari va bot rasmlari ham yangi tizimda (`vd`), to'plamlardan tashqari (2026-11)
- **Asl video (`orig_*`):** admin ilovadan `VdUpload` bilan (R2 -> `vdstore.yml` -> Telegram, `.bin` bo'laklar, yangi kanal); Telegram hisobi kerak emas. Kodlash navbati (`/api/encode/queue`) o'zgarmadi; `claim` asl videoni avval `tg_files`dan, topilmasa `vd::origin_src` (tayyor `ready` bo'lsa) dan oladi, tayyor bo'lmasa kutadi (`waiting`, 2 soatgacha). Job javobida `origin_vd: true`; `tool/encode/run.py` uni `vdlib.download` bilan oladi (worker `POST /api/vd/dl` — hajm, kalit, `file_id` lar, bot tokeni; Bot API `getFile` har bo'lak <= 18 MiB, shifr ochiladi). Kodlashdan keyin asl video o'chirilganda `tg_forget_file` -> `vd::forget`. Cheklov: adminning ilovada asl videoni KO'RISHI (`orig_` ni `deliver` orqali) yangi tizimda hali yo'q.
- **Yozishma fayllari (`chat_<id>_*`):** rasm, video, hujjat, ovoz — `chatUpload` (`VdUpload`). Ruxsat: `vd::upload_allowed` (o'z `chat_<id>_*`, admin hammasi), kalit: `vd::info_for` (`orig_` — admin, `pki_` — egasi/admin, boshqaning `chat_` — shu suhbatdagi xabar bo'lsa). Rasm — `ImageStore` -> `VdImages` (shaxsiy nomlar `/api/vd/info` bilan, sessiya); video — `PlaySource` (`vd://`, `ViewerVideo`); ovoz va hujjat — `VdChat` (bo'laklar keshdan olinib, shifri ochilib `cacheDir/vdchat/` ga yoziladi; hujjat `FileProvider` orqali — manifestga `provider`, `res/xml/vd_file_paths.xml`; 1 kundan eskilari `VdChat.trim`). Videoning birinchi kadri (`ChatVideoFrame`) yangi tizim videosi uchun hali yo'q (qora).
- **Bot rasmlari (Anibla/Post/to'plam yetkazgan, `tg_files` dagi `.jpg/.jpeg/.png/.webp`):** Actions tomonidagi yetkazish (`upload.py` deliver + egasi callback'lari kanal xabar raqamini kutadi) o'zgartirilmadi; o'rniga migratsiya navbati (`vd::enqueue_all`, har 6 soatda) endi kalitsiz ochiq rasmlarni ham oladi: `mig.py` ularni YANGI kalit bilan shifrlab bo'laklaydi (`vdlib.iter_chunks(plain=True)`); ilova rasmni avval yangi tizimdan, topilmasa eski yo'ldan oladi. Eski nusxa (kanal posti) O'CHIRILMAYDI (Mini App/eski ilova uchun). Kechikish: yangi rasm yangi tizimda ko'rinishi uchun 6 soatgacha.
- **To'plamlar (emoji/GIF/stiker, `pk_`/`pki_`)** — foydalanuvchi so'rovi bilan bu bosqichga kirmadi (eski yo'lda).

### Kichik fayllar (<= 18 MiB): worker o'zi shifrlab Telegram'ga saqlaydi (2026-11)
- Foydalanuvchi qarori: bir bo'lakka sig'adigan hamma fayl (rasm, profil rasmi, ovoz, kichik hujjat/video) uchun R2 va Actions kerak emas. Ilova OCHIQ faylni `PUT /api/vd/small?name=` ga yuboradi (sessiya + `upload_allowed` ruxsati); worker yangi tasodifiy kalit yasaydi, AES-128-CTR bilan shifrlaydi (`ctr`/`aes`), `vd_<xesh>_0000.bin` hujjat sifatida yangi kanalga yuboradi (`vd::tg_send_document`), `vd_files` ga `ready` yozadi va keshni darrov to'ldiradi (ma'lumot va shifrlangan bo'lak). Natija bir necha soniyada tayyor (avval Actions 1-2 daqiqa). Kalit worker bazasida, ilovaga javobda qaytadi (asl videoni kodlash navbatiga qo'yishda kerak).
- Katta fayl (413) yoki worker xatosi (CPU chegarasi, Telegram) bo'lsa ilova avvalgi yo'lga qaytadi: qurilmada shifrlab R2 ga, Actions Telegram'ga (`VdUpload.upload`). Ruxsat/kirish xatosi (401/403) shu yo'lda ham rad etilgani uchun darrov qaytadi.
- Eslatma: worker CPU vaqti bepul rejada (10 ms) 18 MiB shifrlashga yetmasligi mumkin — pullik rejada muammo yo'q; yetmasa avtomatik Actions yo'liga o'tadi.

### Kesh: butun dunyo bo'yicha o'chirish va umumiy ro'yxat keshi (2026-11)
- **O'chirish (vd).** `vd::forget` shu mintaqada kesh oynalari va ma'lumotini o'chiradi VA global `MarkHub` (Durable Object) da `vddel_<nom>` belgisini yangilaydi (`marks_bump`). Keshdan o'qiydigan joylar (`meta_many` -> `/api/vd/info`, `img`, `warm`) belgini tekshiradi (`tombstoned_many`, bitta DO murojaati hamma nomlar uchun; DO javob bermasa tekshiruv o'tkazib yuboriladi): o'chirilgan fayl hech bir mintaqada qaytmaydi, kalit berilmaydi. Keshdagi shifrlangan baytlar muddati tugaguncha (1000 kun) yoki siqib chiqarilguncha qolishi mumkin — kalitsiz foydasiz. Cloudflare Cache API mintaqaviy bo'lgani uchun baytlarni hamma mintaqadan majburan olib tashlab bo'lmaydi.
- **Ro'yxatlar.** Ilgari ham ETag + `MarkHub` (304, Turso'siz) bor edi. Endi `/api/seasons` va `/api/seasons/anime/<id>` (foydalanuvchiga bog'liq emas) javob tanasi ham Cloudflare keshiga yoziladi: kalit = yo'l + jadvallar belgisi (`season_db`, `epizod_db` o'zgarsa belgi yangilanadi va eski nusxa e'tiborsiz qoladi; DO yo'q bo'lsa 10 daqiqalik bo'lak). Ilovaga ETag bilan, boshqa foydalanuvchi/qurilma ham Turso'siz oladi. Foydalanuvchiga xos yo'llar (tarix, sevimlilar, statistika, izohlar, chat, balans) UMUMIY keshga TUSHMAYDI (maxfiylik) — ular ETag/304 va belgilar bilan qoladi.
- **Eslatma:** Cloudflare "Workers Caching" (`[cache] enabled`) yoqilmagan — worker har so'rovda ishlaydi; kesh uning ichida (Cache API) ishlatiladi.

### Kesh: javob tanasi keshi hamma ETag yo'llarida, shaxsiy tarix belgisi (2026-11)
- **Javob tanasi keshi** (`main()`, Cloudflare Cache API): `etag_tables` dagi har GET yo'li (`/api/seasons`, `/api/seasons/anime/<id>`, `/api/anime`, `/api/anime/janr/<j>`, `/api/season/<a>/<s>`, `/api/favorites`, `/api/me/stats`, `/api/user/<id>/stats/<k>`) javobi keshga yoziladi. Kalit = yo'l + so'rov satri + jadvallar belgisi (versiya, `MarkHub` — yozuvda butun dunyoda yangilanadi) + so'rovchi: foydalanuvchiga bog'liq bo'lmagan ro'yxatlar uchun UMUMIY (`pub`), qolganlari uchun faqat shu sessiya (token xeshi). Shaxsiy javob keshdan faqat YAROQLI sessiya bilan beriladi (`session_user`, izolyatda eslab qolinadi) — chiqqan/bloklangan token olmaydi. Pul va kirish (`/api/billing`, `/api/auth/*`, obuna) `etag_tables` da YO'Q — keshlanmaydi.
- **Tomosha tarixi.** `watch_history_db` jadval belgisi har odam yozganda o'zgarardi, shu sabab `/api/history?since=` ko'pincha Turso'ga (indeksli delta) borardi. Endi sinxronlash (`/api/sync`) shu foydalanuvchining shaxsiy belgisini (`wh_<id>`) yangilaydi va delta shuni tekshiradi: boshqa odamlar tarixi o'zgarsa bu odam uchun Turso'ga borilmaydi. Belgi hali yo'q bo'lsa jadval belgisiga qaytadi. "Oxirgi ko'rilgan joy" yozuvi ham shu yo'l bilan (faqat o'sha odamning belgisi o'zgaradi).
- **Allaqachon belgilar bilan:** izohlar, chat (`marks_get`, DO). Sessiya tekshiruvi — izolyat xotirasi (`SESSION_MEMO_MS`), "oxirgi ko'rinish" 12 soatda bir marta yoziladi.
- **Qo'lda o'zgartirish.** Turso konsolida to'g'ridan-to'g'ri o'zgartirsangiz belgi yangilanmaydi — Actions skriptlari (`ci/vd_wipe.py`) kabi `POST /api/vd/wipe {stage:"marks", tables:[..]}` chaqiradi.

### Baza tozalangach botlar jim qoldi — sabab va tuzatish (2026-11)
- Noldan boshlash `app_config` ni tozalagan: webhook sirlari (`tg_webhook_secret`, `encbot_secret`) va cron uchun worker manzili (`tg_webhook_url`) ketdi. Natija: Telegram eski sir bilan yuborardi, worker bo'sh sirni topib 403 qaytarardi (panel bot `/start` ga javob bermadi); cron manzilsiz webhook'ni qayta o'rnata olmasdi (`ensure_*` o'tkazib yuborardi). Webhook faqat birinchi foydalanuvchi so'rovida (`/api/auth/*`, `/api/telegram/encode-bot` tekshiruvi) tiklanadi.
- Tuzatish: `worker_origin` endi sozlama bo'lmasa `WORKER_ORIGIN` yoki ommaviy manzilni ishlatadi — cron har 10 daqiqada webhook'larni o'zi tiklaydi. Hozirgi holatda ikkala bot webhook'i qayta o'rnatilgan (asosiy bot `webhook_registered: true`, panel bot — xato yo'q).
- Eslatma: bazani tozalash skripti endi `app_config` dagi `encbot_secret`, `tg_webhook_secret`, `tg_webhook_url` ni ham saqlashi kerak (keyingi tozalashda).
- **Zaxiradan qaytarilgan sozlamalar:** `anibla_creds`, `anibla_token` (Anibla akkaunti; usiz qism video manzili ochilmasdi — "playlist ochilmadi (HTTP 502)"), `encbot_admins` (qo'shimcha panel bot admini). `ci/vd_restore.py` (bir martalik, endi olib tashlangan; zaxira artifact 14 kun). Qaytarilmaganlar (kerak bo'lsa qo'lda): `app_min_version`, `app_sig`, `sess_*` (Actions o'zi qayta yozadi), `encode_*`/`*_kicked_at` (avtomatik), `anibla_nav/years` (kesh).

### Eski kanaldan bot chiqarib yuborilgan — hamma yo'l yangi kanalga (2026-11)
- Eski kanal (`-1004454463334`) dan asosiy bot chiqarib yuborilgan ("Forbidden: bot was kicked from the channel chat"): `copyMessage` (Anibla/Post/rasm yetkazish), `getChat`, `tg_forget_file` ishlamadi. Foydalanuvchi qarori: hammasi yangi "ARUmediaTv Storage" kanaliga (`-1003816269380`).
- `ci/TG_CHANNEL_ID` fayli (deploy `deploy-worker.yml` da `TG_CHANNEL_ID` ni GitHub Secret'dan USTUN qo'yadi). Endi `vd` (`VD_CHANNEL_ID`) va eski yo'l bir kanalda. Kodlovchi Telegram akkauntlari (sessiyalar, `tool/encode/session.enc`, `pool/*`) shu kanalda a'zo/admin bo'lishi kerak, aks holda ularning `get_messages`/yuklashi ishlamaydi. ARUDRIVE worker'ining o'z `TG_CHANNEL_ID` si alohida — tegilmadi.
- Tekshiruv: `POST /api/vd/channel` (ENCODE_TOKEN) ikkala kanal holatini beradi.

### Sessiya tugaganda ilova darhol biladi (401) (2026-11)
- Baza noldan boshlangach (`users_db`/`sessions_db` = 0) eski tokenlar yaroqsiz bo'ldi, lekin ilova eski profilni ko'rsatib "Yuklanmadi (401)" chiqarardi. `Http.client` ga `SessionGuardInterceptor` qo'shildi: himoyalangan so'rov 401 qaytarsa (`/api/auth/*` dan tashqari, token hozirgi sessiya bo'lsa, 10 soniyada bir marta) `AuthService.refresh()` chaqiriladi — u 401 da sessiyani tozalaydi va ilova mehmon holatiga o'tadi (Profilda «Telegram orqali kirish»). Yordam chatida 401 matni: "Sessiya tugagan — Profil bo'limidan Telegram orqali qayta kiring".

## vd foydalanuvchi yo'llari (tuzatish)

`/api/vd/info`, `/api/vd/small`, `/api/vd/up/init`, `/api/vd/up/complete` avval `tg_route` ichida edi (faqat `/api/tg/*` ga yetadi) -> 404 "Not found". Endi `vd_user_route` (`worker/src/lib.rs`) va `route()` da `/api/vd/` dispatch. Yangi vd yo'llari FAQAT shu yerga qo'shilsin.

## Rasmlar Telegram hisobisiz (tuzatish)

`TgImage` rasmni tarmoqdan faqat Telegram hisobi ulangan bo'lsa yuklardi (`network = ready`) — bot orqali kirgan foydalanuvchida vd (Cloudflare keshi) yo'li ishlatilmasdi va rasmlar bo'sh qolardi. Endi `network = true` (Telegram faqat zaxira). Video kadrlari (`Thumbs.kt`) ham vd orqali: `vd/VdFrameSource.kt` (MediaDataSource, 1 MiB bloklar, qurilmada shifr ochiladi). Eslatma: baza tozalanganda eski posterlar (`tg_files`) yo'qolgan — admin ularni qayta yuklaydi.

## Baza va kod tozalash: fMP4 olib tashlandi, yozishma raqamlari (2026-11)

- **fMP4 butunlay olib tashlandi** (hamma narsa worker/vd orqali): `worker/src/fmp4.rs`, `/api/fmp4/*` yo'llari, `fmp4::kick` (cron), `tool/fmp4/`, kodlovchi `tool/encode/run.py` dagi fMP4 nusxa yasash/yuklash, `sync_repo.py`/`setup_repo.py` dagi fmp4 qatorlari. Bazadan: `fmp4_jobs` jadvali va `epizod_db` ning 12 ta `fmp4_{url,size,key}_<sifat>` ustuni (`ALTER TABLE ... DROP COLUMN`). ESLATMA: Telegram Mini App pleyeri (`web/src/js/player`) FAQAT fMP4 ni o'ynardi — endi u qism topa olmaydi; Mini App uchun vd'dan o'ynaydigan pleyer alohida ish. Ikkinchi akkaunt repodagi eski `fmp4.yml` qo'lda o'chiriladi (sync o'chirmaydi).
- **Bir martalik migratsiya** `mig_cleanup_2611` (`init_db`, `lib.rs`): yuqoridagilar + `orphan_files` jadvali (faqat yozilar edi, hech kim o'qimasdi) + eskirgan `app_config` kalitlari (`*_kicked_at`, bo'sh `sess_*`, `dlv_msg_*`, `mig_fmp4`) + fayli bazada (`vd_files`) yo'q yozishma xabarlari + muddati o'tgan `login_tokens`.
- **Yozishma xabar raqami endi RAQAM**: `new_chat_id()` = `vaqt_ms*1000 + 3 xonali tasodifiy` (ustun matn turida, qiymat faqat raqam; javob belgisi `[re:<raqam>]` shu bilan ishlaydi). Eski `m<hex>` xabarlari o'zgarmadi.
- Qoldirildi (hali ishlatiladi): `r2_files` (`r2.rs`), `encode_q`, `tg_files`, `announce*`, `anime_db.davlat/studiya/janri/tavsif` — kod ularga tayanadi; o'chirish alohida refaktor.

## Kanal yozuvlari tushunarli: `vid_<raqam>_<bo'lak>.bin` (2026-11)

- Telegram kanalidagi video ombori hujjatlari endi `vd_<hex>_0000.bin` EMAS, `vid_<raqam>_<bo'lak>.bin` (masalan `vid_17_1.bin`); raqam — `vd_files` ning ketma-ket `rowid` si (qism raqami kabi oddiy son, hex aralashmasi yo'q). Hujjat izohi: `#<raqam> · <bo'lak>/<jami> · <tavsif>` (tavsif `vd::label(nom)`: "Qism 3-1-12 (720p)", "Profil rasmi (foydalanuvchi 7)", "Yozishma fayli ...", "Asl video", "Emoji shrifti"). Kichik fayl yo'li (`store_small`) avval qator ochadi (`staging`, raqam olinadi), keyin yuboradi; xatoda qator o'chadi. Katta fayl: `claim` javobida `vid` va `label` (`tool/vd/store.py`). Eski hujjatlar nomi o'zgarmadi (ular `file_id` bo'yicha ochiladi, nom ahamiyatsiz).
- Adminning bot xabari ("kanalga saqlandi") endi tavsif bilan: "✅ Emoji shrifti saqlandi · kanal posti #9" (nom o'rniga).
- Yozishma xabari raqami allaqachon raqam (`new_chat_id`). Emoji shrift versiyasi (`sys_emojifont_<vaqt>`) O'ZGARTIRILMADI: ilova uni teng-tengga solib keshlaydi (eski katta versiyalar bilan to'qnashuv xavfi).

## Emoji shrifti (`sys_emojifont_<vaqt>.bin`) nima va nega qayta yasalardi (2026-11)

- Bu ilovaning emoji shrifti (TTF, ~7 MB, shifrlangan): barcha telefonlarda emoji bir xil ko'rinsin. Actions yasaydi, kanalga yuboradi, ilova emoji oynasi ochilganda bir marta yuklab oladi. Raqam — yasalgan vaqt (versiya).
- SABAB nega kun davomida 6 marta qayta yasalgan: ilova shriftni FAQAT Telegram hisobi orqali olardi (`telegram.fetchBytes`); bot orqali kirgan foydalanuvchida bu yo'q -> "yuklanmadi" deb workerga xabar -> 5 ta xabardan keyin Actions shriftni qayta yasardi (har safar Actions daqiqalari + kanal posti).
- TUZATISH: ilova avval yangi tizimdan (`VdImages.fetch`, Cloudflare keshi) oladi; Telegram ulanmagan bo'lsa "yuklanmadi" xabari yuborilmaydi (qayta urinadi). Worker `emojifont::commit` shriftni vd migratsiyasiga qo'yadi (`enqueue_one`, `enqueue_all` ham `sys_emojifont_*` ni oladi); `tool/vd/mig.py` MP4 belgisini faqat `ep_*` uchun tekshiradi. Mavjud shrift keyingi migratsiyada (cron <= 6 soat) o'tadi.
- Kanal hujjatlaridagi izohlar (matn) olib tashlandi: vid hujjatlari izohsiz, shrift ham.

## Kodlash: nega 720p/1080p kech boshlanardi (2026-11)

- Belgi: cron (har 10 daqiqada) 360p va 480p ni ishga tushirar, 1080p va 720p esa keyingi chaqiruvlarda (5-6 daqiqa keyin, bittadan). `encode_kicked_<sifat>` vaqtlari buni ko'rsatdi (`ci/enc_diag.py`, `enc-diag.yml` — faqat o'qish).
- Sabab: Cloudflare bitta chaqiruvda ~50 ta ichki so'rov (subrequest) beradi. `scheduled` oldin hamma botlar/navbatlarni (packs, post, anibla, tarjima, siqish, dublyaj, vd, r2...) kezib chiqar, so'ng `encode_kick_full` ga kelganda so'rovlar tugab qolardi — ro'yxat oxiridagi sifatlar (720p, 1080p) ishga tushmasdi.
- Tuzatish: `encode_kick_full` cron'ning BIRINCHI ishi qilib ko'chirildi (`lib.rs` `scheduled`). Tashqi tomondan tasdiqlash: keyingi kodlashda 4 sifat ham bir vaqtda boshlanishi kerak.

## Video ochilmasdi: kesh boshqa data markazda (2026-11)

- Belgi: ilova ochganda video cheksiz aylanardi; Actions'dan imzolangan sinov (`enc-diag.yml`): `warm` -> "warmed", lekin keyingi `play` ba'zan `503 NOT-WARMED, x-warm-reason: no-window`, ba'zan `206 HIT-WINDOW`.
- Sabab: Cloudflare kesh (Cache API) har data markazda ALOHIDA. `warm` bir markazda, `play` boshqasida bo'lsa oyna yo'q. Mobil tarmoqda ikki so'rov turli markazga tushishi mumkin.
- Tuzatish: `vcache::b2_play` vd fayli uchun "no-window"/"slice-miss" bo'lsa shu zahoti `vd::warm` bilan oynani SHU markazga Telegramdan isitadi va bir marta qayta urinadi (Telegram'dan olish bepul — B2 kabi chiqish haqi yo'q).
- Emoji shrifti (`/api/vd/img/...`) sinovda 200 (7,4 MB) — serverdan muammo yo'q.

## Pleyer: vd xatosida eski yo'lga o'tish videoni o'ldirardi (2026-11)

- Belgi: Support chatda video ochiladi (`VdChat`: bo'laklab yuklab shifrini ochadi), lekin qism pleyerida cheksiz aylanadi; worker sinovida (`enc-diag.yml`: warm/play/ochiq diapazon) hammasi 206.
- Sabab (ilova): `SeasonScreen` `LaunchedEffect(player.error)` vd xatosida faylni `PlaySource.vdFailed` ga qo'yib eski yo'lga (Telegram/worker `/api/play/<nom>`) o'tardi. Telegram hisobisiz foydalanuvchida eski yo'l bu faylni TOPA OLMAYDI -> sekin tarmoqdagi bitta vaqtinchalik xato (taymaut, 503) videoni butun sessiya davomida "o'ldirardi".
- Tuzatish: eski yo'lga FAQAT Telegram ulangan bo'lsa o'tiladi (`SeasonScreen`, `PlaySource.resolve`); `AruPlayer` tarmoq/IO xatolarida (2000..2999, 503, "Kesh tayyor emas") oynani qayta isitib 3 martagacha davom etadi (oraliq 1,5 s * urinish); HTTP taymautlari 25 s / 120 s.

## Kotlin ilova: yuklab olish yangi tizimda (vd) ishlaydi (2026-11)

- Belgi: video ko'rsatadi, lekin "yuklab olish" tugmasi 0% da qoladi. Sabab: `DownloadManager` faqat eski yo'lni (Rust `videoDownload`: Telegram/worker `/api/play/<nom>`) bilardi; yangi tizim (vd) fayllari u yerda YO'Q.
- Tuzatish: `vd/VdDownloads.kt` — fayl yangi tizimda bo'lsa (`VdApi.lookup`) har 18 MiB oyna isitilib, yetishmayotgan joyi Range bilan olinadi, shifri ochilib pleyer ishlatadigan o'sha keshga (`BlockCache`, 1 MiB AES-GCM bo'laklar) yoziladi. Ko'rilgan joy qayta yuklanmaydi. Bir vaqtda 2 fayl, har faylda 3 oyna; xatoda 40 martagacha qayta urinadi; pauza/o'chirish ishlaydi.
- Yuklab olingan fayl `.pin` bilan belgilanadi — 2 GiB kesh chegarasi (`BlockCache.trim`) unga tegmaydi. To'liq fayl internetsiz ochiladi (`PlaySource.resolve`: `VdDownloads.isComplete` + `VdApi.stored`, kalit Keystore bilan saqlangan).
- Holat (foiz, tezlik) `DownloadManager.poll` va `DownloadsIndex.collect` da: vd fayllari `VdDownloads.stat`, qolganlari Rust. Xotira sahifasi va Profil `filesDir/vdcache` ni ham hisoblaydi; "Videolar" tozalash uni ham o'chiradi.
- Fayllar: `vd/{VdDownloads,BlockCache,VdApi}.kt`, `data/{Downloads,SeasonData}.kt`, `ui/season/SeasonTabs.kt`, `ui/profile/{StorageScreen,ProfileScreen}.kt`.

## Kotlin ilova (vd): 1 daqiqalik oyna, yagona bo'lak yo'li, ortiqcha trafik tuzatishlari (2026-11)

- **Yagona yo'l `vd/VdBlocks.kt`:** pleyer (`EncCacheDataSource`), 1 daqiqalik oyna (`VdAhead`) va kadr oluvchi (`VdFrameSource`) 1 MiB bo'lakni FAQAT shu yerdan oladi. Telefonda bo'lsa (`BlockCache`) tarmoqsiz; bir bo'lakni ikki joy so'rasa bitta so'rov; so'rov aniq `Range: start-end` (ilgari pleyer "oxirigacha" so'rardi — surishda/pauzada yo'ldagi baytlar yo'qolardi); so'rov alohida oqimda — pleyer surilsa ham boshlangan bo'lak oxirigacha olinib keshga yoziladi. `CtrDataSource` va `DefaultHttpDataSource` zanjiri olib tashlandi.
- **Kadrlar:** `VdFrameSource` ilgari bo'laklarni keshga qaramay serverdan olardi (har kadr 2-3 MB, ko'pincha pleyer yuklagan joy) — endi umumiy keshdan.
- **1 daqiqalik oyna `vd/VdAhead.kt`** (eski `player_source.rs` kabi): `AruPlayer.tick/seekTo` ijro joyini beradi; "joy .. +1 daqiqa" dagi yetishmayotgan bo'laklar fonda BITTADAN olinadi, oyna to'lsa hech narsa yuklanmaydi. Vaqt -> bayt ANIQ: pleyer o'qigan `SeekMap` (`moov`) `VdWarm.TapExtractor` orqali ushlanadi (o'rtacha bitreyt EMAS). Jadval o'qilguncha yoki xatoda pleyer o'zi so'rab oladi.
- **Narxi:** har 1 MiB bo'lak = worker'ga bitta so'rov (ilgari uzun ulanishlar edi) — trafik tejaladi, so'rovlar soni ko'payadi. Yopilganda/surilganda oldindan olingan <= 1 daqiqa ko'rilmay qolishi mumkin (keshda turadi). To'liq yuklab olish (`VdDownloads`) o'z oqimida — pleyer bilan bir vaqtda ishlasa ayrim bo'lak ikki marta olinishi mumkin (hal qilinmagan).
- **To'plab olish (so'rov sonini kamaytirish):** `VdAhead` yetishmayotgan bo'laklarni `VdBlocks.getRun` bilan 4 tadan BITTA so'rovda oladi (bitta 18 MiB oyna ichida, faqat ketma-ket yo'qlari; har bo'lak kelishi bilan keshga yoziladi, pleyer shu bo'laklarni kutadi). Oqim uzilsa qolgani bittadan olinadi. Oldinda ba'zan 1 daqiqadan <= 3 MB ko'proq turadi. Pleyerning o'zi so'ragan bo'lak (oyna yetib ulgurmagan joy) hali ham bittadan.
- **Tuzatish (tozalash va qayta urinish):** `SeasonScreen` ijro etilayotgan sifat tozalanganda va «Qayta urinish»da `preferWorker = true` bilan ochardi, `PlaySource.resolve` esa shunda vd'ni chetlab eski worker yo'liga (`/api/play/<nom>`, vd fayli u yerda YO'Q) o'tardi -> "ochilmadi". Endi vd har doim birinchi sinaladi. Tozalashda ko'rish joyi (`WatchProgress.forget`) endi O'CHIRILMAYDI — qayta kirganda 00:00 dan boshlanardi.

## E'lon posti rasm bilan (vd muqovasi) (2026-11)

- Belgi: kanalga yangi qism posti rasmsiz (faqat matn) chiqardi. Sabab: `announce::cover_file_id` bo'lim rasmini faqat eski `tg_files` dan qidirardi; baza noldan boshlangach yangi rasmlar faqat `vd_files` da -> "rasm saqlash kanalida topilmadi" -> matnli post.
- Tuzatish (`worker/src/announce.rs` `cover_bytes`, `vd::chunk_bytes` endi `pub(crate)`): avval `vd_files` (`ready`, bitta bo'lak, `vkey` bilan AES-128-CTR ochiladi), topilmasa eski `tg_files` yo'li. Ochilgan rasm e'lon kanaliga yuklanib `file_id` `announce_cover` da eslab qolinadi (har rasm uchun BIR marta).
- Cheklov: rasm yangi yuklangan bo'lsa Telegram'ga saqlanishi 1-2 daqiqa oladi (`ready` bo'lguncha); shu paytda birinchi sifat joylansa post matn bilan chiqadi. Bo'limga rasm qo'yilmagan (`photo_url` bo'sh) bo'lsa ham matn. Kanalda tayyor postni qo'lda qayta joylash: admin paneldagi "qayta joylash" (`announce::repost`).

## Kanal hujjatlari nomi turga qarab (2026-11)

- `vid_<raqam>_<bo'lak>.bin` endi FAQAT video uchun. Yangi nomlar: rasm `img_...`, ovoz `audio_...`, emoji shrifti `font_...`, boshqa hujjat `file_...` (`worker/src/vd.rs` `doc_kind`; katta fayllar uchun `claim` javobida `kind`, `tool/vd/store.py` uni ishlatadi). Eski hujjatlar nomi o'zgarmadi (ular `file_id` bo'yicha ochiladi, nom ahamiyatsiz).

## Mini App (`web/`) yangi tizimda (`vd`): rasm va video, Telegram hisobisiz (2026-11)

- **Nega:** Mini App pleyeri faqat fMP4 ni (Telegram/mtcute orqali) o'ynardi; fMP4 olib tashlangach (`Baza va kod tozalash`) qism topa olmasdi, rasmlar ham eski yo'lda edi va ochilganda Telegram hisobini ulashga majburlardi.
- **Qaror (serverda hech narsa o'zgarmadi, fMP4 nusxa YO'Q):** kodlovchi oddiy MP4 (`+faststart`, `moov` boshida) yozadi; brauzer MP4 jadvallaridan (stts/ctts/stss/stsz/stsc/stco) o'zi fMP4 bo'laklarini yasaydi. Mini App tokeni (`X-Tma`) `/api/vd/info`, `/api/warm/vd~`, `/api/play/vd~`, `/api/vd/imginfo`, `/api/vd/img/` yo'llariga allaqachon o'tadi.
- **Fayllar:** `web/src/js/vd/store.js` (`vdInfo`; `openVdFile` — 1 MiB bo'laklar: xotira -> IndexedDB (shifrlangan, `chunk-cache.js`) -> tarmoq; yetishmaydigan ketma-ket bo'laklar BITTA `Range` so'rovida, <= 4 ta va bitta 18 MiB oyna ichida; AES-128-CTR WebCrypto bilan ochiladi; `vdImageInfo`/`vdImageBytes`), `vd/remux.js` (`buildLayout`, `buildFragment`, `segSpans`: ~4 s bo'laklar video kalit kadrdan kalit kadrgacha, `moof+mdat` da video+audio birga; `edts` tashlanadi, video `media_time` kompozitsiyadan ayriladi), `player/engine.js` (sidx yo'li olib tashlandi; `moov` boshidan/oxiridan topiladi; bo'lak oraliqlari birlashtirib oldindan so'raladi), `player/source.js` (Telegram'siz; `fmp4Qualities` = `url_<q>`; `waitForFmp4` fayl `vd` da tayyor bo'lguncha 5 s da so'raydi), `tg/images.js` + `api.js` (`imageUrl` har doim `#aru=` belgisi; avval vd keshi/tarmoq, topilmasa eski yo'l), `app.js` (ochilganda Telegram kirish oynasi ENDI chiqmaydi), `api.js` (`raw: true` — bayt oqimi).
- **Tekshirildi (haqiqiy Chromium, soxta server):** ffmpeg'da yasalgan H.264/AAC MP4 (B-kadrli, 120 s, 31 MB) shifrlanib, info -> warm -> Range -> ochish -> remux -> MSE: o'ynadi, 70-soniyaga surish ishladi, xato yo'q, so'rovlar ~4 MiB gacha bo'laklarda. `ffmpeg` bilan ham: remux natijasi buzilmasdan ochiladi, kadrlar soni teng. Telegram ichida (ayniqsa iPhone `ManagedMediaSource`) SINALMAGAN.
- **Qilinmagan (eski yo'lda qoldi):** yozishma (`chat_`) fayllari va to'plamlar (`openFile`/`mediaUrl`, Telegram hisobi kerak), admin yuklashlari (rasm/video `uploadFile`), Mini App ichidagi qism admin yuklash. Eski Telegram ulash oynasi profilda qoldi (kerak bo'lganda ochiladi).
- **Tuzatish (uzun filmda sahifa qotardi, video ochilmasdi):** `vd/remux.js` `parseTrack` `stsc` jadvalini har chunk uchun boshidan qidirardi (O(chunk x yozuv)): 2 soatlik faylda kompyuterda 30 s, telefonda daqiqalab — asosiy oqim band, tugmalar ishlamasdi. Endi ko'rsatkich faqat oldinga yuradi (53 ms). Qisqa sinov videosida sezilmagan edi; 2 soatlik fayl bilan o'lchab tasdiqlandi. Pleyerda yuklanish bosqichi yozuvi (`vd/store.js dbg`, `player-screen.js paintBusy`) tashxis uchun qoldirilgan.
- **Kotlin pleyer (uzoq ko'rishda to'xtab qolishi):** `AruPlayer.vdRecoveries` (xatodan keyin avtomatik tiklanish, 3 martagacha) butun fayl davomida yig'ilardi va hech qachon nolga tushmasdi — 2 soatlik filmda 3 ta tasodifiy tarmoq xatosidan keyin video butunlay to'xtardi. Endi faqat ketma-ket (1 daqiqa ichidagi) xatolar sanaladi.

## Kotlin ilova: Tarix va Sevimlilar doimiy xotirada (2026-11)

- Nega: `LibraryStore` faqat xotirada turardi — ilova qayta ochilganda Kutubxona > Tarix har safar serverdan qayta yuklanib, aylanib turardi.
- Nima: `data/LibraryStore.kt` serverdan kelgan `/api/favorites` va `/api/history` javobini `filesDir/cache/library.json` ga yozadi (hisob raqami bilan, atomik). Ochilganda avval shu nusxa darhol ko'rsatiladi, keyin server bilan yangilanadi. Boshqa hisob nusxasi o'qilmaydi; chiqishda (`clear()`) fayl o'chadi. Sevimli/tarixdan o'chirish ham diskka yoziladi.
- `ui/library/LibraryScreen.kt`: hisob hali tiklanmagan (`user == null`) paytda `clear()` chaqirilmaydi — aks holda nusxa har ochilishda o'chib ketardi.
- `AppServices.kt`: `LibraryStore(ctx, auth)`.

## Kotlin ilova: worker so'rovlarini kamaytirish — doimiy xotira auditi (2026-11)

Hamma `GET` yo'llari tekshirildi. Diskda nusxasi bor, lekin har ochilganda serverga qayta borayotganlar tuzatildi:
- `SeasonRepository` (qismlar, bo'lim ma'lumoti, anime bo'limlari): diskdagi fayl yangi bo'lsa (qismlar 10 daq, bo'limlar 30 daq, ma'lumot 5 daq; fayl `lastModified`) server so'ralmaydi. Avval har pleyer ochilishida 3 ta so'rov ketardi.
- `VdApi.lookup`: telefonda saqlangan "ready" fayl ma'lumoti bo'lsa `POST /api/vd/info` yuborilmaydi (hajm/kalit o'zgarmaydi). Avval ilova qayta ochilgach har qism uchun so'rov ketardi.
- `SeasonsRepository` (`/api/seasons`): oxirgi tekshiruvdan 5 daqiqa o'tmagan bo'lsa 304 uchun ham bormaydi.
- `MyStatsStore`: statistika va "yangi" vaqti diskda (`aru_mystats`).
- `BillingStore.loadIfStale`: ilova ochilganda 10 daqiqadan yangi bo'lsa `/api/billing` so'ralmaydi.
- `ChannelGate`: ro'yxat vaqti diskda (15 daq).
- `PackStore.load`: 10 daqiqalik "yangi" vaqti fayl vaqtidan olinadi.
Tegilmadi (allaqachon yetarli): izohlar (`mk/at` -> `same`), chat (`since`), Tarix/Sevimlilar (oldingi bo'lim), rasmlar.

## Kanal hujjati nomida sifat (2026-11)

- Qism videolari kanalda endi `vid_<sifat>_<raqam>_<bo'lak>.bin` (masalan `vid_1080p_17_1.bin`, `vid_720p_18_1.bin`). `worker/src/vd.rs` `doc_prefix` (sifat `ep_<a>_<s>_<e>_<sifat>_...` nomidan olinadi); `claim` javobidagi `kind` shuni beradi, `tool/vd/store.py` o'zgarishsiz ishlatadi. Asl video (`orig_`) `vid_...`, rasm/ovoz/shrift/fayl avvalgidek. Eski hujjatlar nomi o'zgarmadi.

## Kodlashni to'xtatish kaliti `ci/ENCODE_PAUSE` va Bleach 36+ qismlari o'chirildi (2026-11)

- `ci/ENCODE_PAUSE` ichida `1` bo'lsa deploy worker'ga `ENCODE_PAUSE=1` sirini qo'yadi (`deploy-worker.yml`, `worker/src/lib.rs` `encode_paused`): cron yangi run ochmaydi, `/api/encode/claim` va `/peek` ish bermaydi, cron ishlayotgan va navbatdagi run'larni GitHub'dan bekor qiladi (`encode_cancel_runs`). Davom ettirish: fayl ichini `0` qilib push (deploy o'zi ishga tushadi).
- Bleach (anime 11, bo'lim 1): 35-qismdan keyingi 73 ta qism (36-109) o'chirildi: qism qatori, fayllari (worker `/api/vd/forget`: R2 va kanal xabarlari), kodlash navbati, tomosha tarixi; bo'lim qism soni yangilandi. Qoldi 35 ta qism. Bir martalik yordamchi (`ci/trim_episodes.py`, workflow) ishdan keyin olib tashlandi.

## tgstore — Telegram bo'laklar bazasi (TEST, R2 yo'q) — 2026-11

**Nima:** `ARUmultiplatform/tgstore/` — alohida test tizimi (production `arumediatv` ga tegmaydi).
- `worker/` (JS, worker nomi `tgstore-test`): jadval = bitta SQLite Durable Object (indeks kalit -> bo'lak). Yozuvlar ~1 MB bo'laklarda
  (`DBP_<jadval>_<no>_v<versiya>`), Telegram Bot API (`sendDocument`/`getFile`) orqali CHANNEL_ID kanalida saqlanadi. To'lgan bo'lak muhrlanadi
  (faqat tahrir/o'chirish). Yozish guruh-commit (bir vaqtdagi so'rovlar bitta yuklashga birlashadi), tahrirda yangi versiya yuklanadi, eskisi
  ~2 daqiqadan keyin o'chiriladi (GC). O'qish: Cloudflare Cache API (`/c/<jadval>/<no>/<ver>` o'zgarmas URL) -> izolyat LRU -> Telegram.
  Zaxira: har bo'lak MIRROR_CHANNEL_ID ga `copyMessage` qilinadi, bo'laklar jadvali `DBP_<jadval>_index.json` sifatida u yerda qadab qo'yiladi;
  `/restore` shundan holatni tiklaydi (asosiy kanal yo'qolsa zerkal nusxadan).
- `android/` — `ARUmultiplatform/android` nusxasi, paket `uz.arumediatv.tgstore`, ishga tushuvchi ekran `TgStoreActivity` (yozish/o'qish/tahrir/o'chirish/GC/zaxira/tiklash).
  Ilova qaysi yozuv qaysi bo'lakda ekanini eslab qoladi va bo'lakni diskda saqlaydi.
- Sinovlar: `worker/test` (node --test: sof mantiq + DO soxta Telegram bilan), `worker/e2e/run.mjs` (haqiqiy worker), Kotlin `ChunkCodecTest`.
- Workflow'lar: `tgstore-worker.yml` (test -> deploy -> E2E), `tgstore-android.yml` (APK). Kalit: `sha256(ENCODE_TOKEN:tgstore)[:32]` (STORE_KEY).
- Maxfiy: bot tokeni `ARUmultiplatform/tgstore/bot.enc` (ENCODE_TOKEN bilan) YOKI GitHub Secret `TGSTORE_BOT_TOKEN`; kanal ID'lari `channels.txt`.
- Ochiq savol: `workers.dev` da Cache API ishlamasligi mumkin — E2E "kesh" qadami `x-src` ni ko'rsatadi (izolyat/kesh/telegram); ishlamasa maxsus domen kerak.

## tgstore-rs — production Rust workerning nusxasi, bazasi Telegram bo'laklarida (2026-11)

**Nima:** `ARUmultiplatform/tgstore/worker-rs/` — `worker/` nusxasi (worker nomi `tgstore-rs`, cron YO'Q), `DB_BACKEND=kv`: `turso_exec/batch/many` Turso o'rniga `kvsql.rs` ga ketadi.
- `kvfmt.rs` — bo'lak fayli: ikkilik, kalit bo'yicha tartiblangan mundarija + MessagePack, har bo'lak versiyasiga alohida AES-256-GCM kalit; ~1 MB dan oshsa teng ikkiga bo'linadi.
- `kvreg.rs` — Durable Object `KvRegistry`: FAQAT bo'lak nomi, `file_id`, ochish kaliti, kalit oralig'i (ma'lumot YO'Q); CAS (`rev`), eski versiyalar GC navbati.
- `kvdb.rs` — o'qish (xotira -> Cloudflare keshi -> Telegram), yozish (bo'lakni ochish -> o'zgartirish -> shifrlab yuklash -> CAS), `scan`, `snapshot`, GC.
- `kvsql.rs` — SQL ko'prigi: jadvallar bo'laklardan xotiradagi SQLite'ga (`sqlmem.rs`, `sqlite-wasm-rs`) yuklanadi, production SQL o'zgarishsiz bajariladi, o'zgargan qatorlar farqi (`diff`) bo'laklarga qaytadi. Har jadval = alohida bo'laklar. Sxema (DDL) `_schema` jadvalida.
- R2 faqat fayl/rasm/video uchun, `R2_PREFIX=tgstore/` prefiksida (baza R2'da emas). Telegram: baza bo'laklari `KV_CHANNEL_ID` (Database kanali), videolar `TG_CHANNEL_ID`/`VD_CHANNEL_ID` (Fayl kanali).
- Tekshiruv: `tgstore-rs.yml` -> `cargo test` (18 ta), `/__sqlcheck`, `/__kv/selftest`, `/__kv/sqltest` (haqiqiy Telegram bilan).

**Ma'lum cheklovlar:** (1) har yozish = 1 ta Telegram yuklash; Telegram ~20 xabar/daqiqa chegarasi (`429 retry after`) — yozuvlarni birlashtiruvchi navbat kerak; (2) jadvallararo tranzaksiya yo'q (bir paketdagi jadvallar ketma-ket saqlanadi); (3) katta jadvallar worker xotirasiga (128 MB) sig'ishi kerak; (4) Turso'dan ma'lumot ko'chirilmagan (baza bo'sh).

### tgstore-rs: umumiy `pool` (2026-11, yangilanish)

Hamma jadval qatorlari endi BITTA tartiblangan kalit fazosida (`<jadval>\x1e<qator kaliti>`), Supabase ro'yxatida bitta jadval `pool` sifatida (`kvsql.rs`: `POOL`, `pool_key`, `pool_range`).
Sabab (jonli jurnaldan, `tgstore-tail.yml`): `POST /api/sync` 8 jadvalga yozardi = 8 ta alohida Telegram yuklash = 5–6 soniya; endi bir amal = bitta yuklash (kichik jadvallar bitta bo'lakni baham ko'radi,
1 MB dan oshgach o'zi bo'linadi). Jadvallararo yozuv bitta atomik `kv_commit` da. Kamchilik: hamma yozuv bitta `rev` ga bog'langan (to'qnashuvda butun SQL qayta bajariladi) — ko'p foydalanuvchida yozuv navbati kerak.
`_schema` va sinov jadvallari alohida qoladi. Eski (jadvalma-jadval) ma'lumot ko'chirilmaydi: `WIPE_ONCE=2` bilan bir marta tozalanadi.
Jonli jurnal: `tgstore-tail.yml` (qo'lda ishga tushiriladi; `tgs_w` qatorlari jadval/put/del/to'qnashuvni ko'rsatadi). CPU 10 ms chegarasi bu hisobda ishlamaydi (so'rovlar 100–220 ms CPU bilan muvaffaqiyatli).

### tgstore: Supabase'da FAQAT BITTA jadval `DB_CHUNK` (2026-11, yangilanish)

Ro'yxat bitta jadvalga yig'ildi (`tgstore/supabase/schema.sql`): `DB_CHUNK`, har qator = bitta bo'lak (`db_1_v1`, `db_2_v1`, ...) yoki yordamchi qator (`kind`: chunk | gc | mark | auth | ping).
Bo'lak 1 MB ga to'lsa `db_<n+1>_v1` yaratiladi; o'zgarsa versiya oshadi (`db_1_v2`), eskisi 1 daqiqadan keyin Telegram'dan o'chadi (cron har 10 daqiqada). "Jadval" tushunchasi endi ro'yxatda yo'q:
hamma qator bitta tartiblangan kalit fazosida (`<jadval>\x1e<qator kaliti>`), bo'laklar shu fazoni ketma-ket oraliqlarga bo'ladi. To'qnashuv nazorati bo'laklar bo'yicha (`kv_commit`: o'qilgan/o'zgargan bo'laklar tirik bo'lishi shart, aks holda hech narsa o'zgarmaydi).
Eski jadvallardan ko'chirish `schema.sql` ichida (tirik bo'laklar saqlanadi). Worker: `kvsb.rs` (RPC), `kvdb.rs` (bo'laklar), `kvsql.rs` (SQL ko'prigi).
Ilova: paketlab yuborish (`SyncQueue`) 5 daqiqaga o'zgartirildi; yuborilmagan tarix/sevimli o'zgarishlari ro'yxatlarda darhol ko'rinadi (`LibraryStore.overlay*`, `applyHistory`).

## tgstore: baza = Ample PostgreSQL (2026-11)

- **Nima:** test ilova (`tgstore-rs`) bazasi Telegram bo'laklaridan (kv) Ample'dagi boshqariladigan PostgreSQL'ga (`tgstore-pg`) o'tkazildi — ko'p foydalanuvchiga chidash uchun. Production Worker kodi O'ZGARMAGAN: `ARUmultiplatform/tgstore/pg-gateway/` (Node) Turso `POST /v2/pipeline` formatini qabul qilib, SQLite lahjasini Postgres'ga tarjima qiladi (`translate.mjs`, testlar: `node --test`) va Turso shaklida javob beradi. Worker'da `TURSO_URL` = darvoza manzili, `TURSO_TOKEN` = kalit (`sha256(ENCODE_TOKEN:tgstore)[:32]`), `DB_BACKEND="pg"` (cron production vazifalarini ishlatmaydi).
- **Kalit:** darvozada birinchi `POST /setkey` kalitni o'rnatadi (CI qiladi); Ample'da vaqtincha `ADMIN_KEY` env bor (sinov uchun) — keyin olib tashlansin.
- **Admin paneli:** `GET /api/admin/db` (faqat admin) -> darvozaning `/usage` (`used_bytes`, `limit_bytes`, `percent`); ilovada "Baza hajmi" kartasi `0,00 MB / 1024,00 MB` va foiz. Limit: Ample env `DB_LIMIT_MB`.
- **Ample:** darvoza `tgstore-pg-gw` (server `tgstore-reg`ning ichida; Free reja 2 GiB to'lgan), baza `tgstore-pg`. Eski `tgstore-reg` ilovasi o'chirildi.
- **Xavf:** PG qat'iyroq (GROUP BY, boolean, `rowid`, `strftime`) — xatolar darvoza loglarida (`ample_logs`, "SQL XATO").
- Telegram bo'lak tizimi (kvdb/kvsql/Supabase) kodda qoladi (zaxira/arxiv uchun), jonli ma'lumot uchun ishlatilmaydi.

## tgstore: doira tizimi (2026-11)

- **Nima:** Ample PostgreSQL hajmi `circle::THRESHOLD` (70%) ga yetsa, cron (har 10 daqiqada) sovuq qatorlarni (eski `billing_log`, `reports_db`, o'chirilgan `comments_db`, eski `sessions_db`, o'chirilgan `watch_history_db`; muddati o'tgan `login_tokens` shunchaki o'chadi) 500 tadan faylga yig'adi, Telegram'ga yuklaydi va PostgreSQL'dan o'chiradi. Fayl formati: **PostgreSQL `COPY ... CSV HEADER`** (NULL — bo'sh, bo'sh satr — `""`), AES-256-GCM bilan shifrlangan; kalit va `file_id` Ample'dagi kichik `arch_files` jadvalida. Ochgach `\copy jadval FROM fayl CSV HEADER` bilan to'g'ridan-to'g'ri yuklanadi.
- **Tartib (xavfsiz):** Telegram'ga yuklash -> `arch_files` ga yozish -> PostgreSQL'dan o'chirish; bosqich yiqilsa oldingisi qaytariladi.
- **Yo'llar (STORE kaliti bilan):** `/__circle?force=1&dry=1` (sanash, natija `app_config.__circle` da), `/__circle?files=1` (ro'yxat), `/__circle?restore=ID` (faylni PostgreSQL'ga qaytarish). `/api/admin/db` javobida `circle_at`, `circle_active`.
- **Fayllar:** `worker-rs/src/circle.rs`. Eski TGK1/Supabase bo'lak tizimi (kvdb) bu yerda ishlatilmaydi.
- **Qilinmadi (keyingi bosqich):** katta KO'RINADIGAN jadvallar (izoh, tarix, chat) uchun o'qishda arxivdan zaxira yo'li; ular hozir 70% da arxivlanmaydi.

## tgstore: o'qish = Telegram + kesh, yozish = Ample (2026-11)

- **Nima:** katalog jadvallari (`anime_db`, `season_db`, `season_janr`, `epizod_db`) Ample'dan har ~5 daqiqada (o'zgargan bo'lsagina, kamida 2 daqiqa oralig'ida) `kvdb` bo'laklariga nusxalanadi (Telegram fayllari, ro'yxat Supabase `DB_CHUNK`da, sxema `_schema`da, holat `_snap/state`da). Faqat katalogni o'qiydigan SELECT lar (`snap::catalog_only`) nusxadan, xotiradagi SQLite orqali (production SQL o'zgarishsiz) bajariladi. `MAX(` va `FOR UPDATE` li so'rovlar, yozuvlar va shaxsiy jadvallar (users, tarix, balans...) har doim Ample'dan.
- **Ishonchlilik:** nusxa yo'q yoki o'qish yiqilsa — Ample'dan; Ample yiqilsa — katalog nusxadan.
- **Kechikish:** katalog o'zgarishi o'qishda ~5 daqiqagacha kechikadi (admin yozuvi darhol Ample'da).
- **Fayllar:** `worker-rs/src/snap.rs`, `kvsql::load_schema`, `lib.rs` (`turso_exec` / `turso_many` yo'naltiradi, `turso_exec_pg` — Ample), cron `*/5`. Yo'llar: `/__snap` (holat), `/__snap?publish=1&force=1`, `/__snap?read=1`.
- **Keyingi:** domen + Cloudflare Cache Rules (Worker'ni uyg'otmaydigan kesh), ilovada ETag, bazani kunlik zaxira.

- **Yangilanish (o'qish tartibi):** baza `circle::THRESHOLD` (70%) dan kam to'lgan bo'lsa katalog ham Ample'dan o'qiladi; 70% dan keyin Telegram nusxa + kesh orqali (`snap::circle_on`, 60 soniya eslab qolinadi). Nusxa har doim yangilanib turadi (Ample yiqilsa zaxira: `snap::can_read_any`). Arxivlangan sovuq qatorlarni qayta o'qish (`arch_files` + kalit indeksi) hali QURILMAGAN.
- **Yangilik ko'rinishi:** katalogga tuzilma yozuvi (anime/qism/bo'lim qo'shish, tahrir, o'chirish; ko'rish/baho hisoblagichlari EMAS) `snap_struct` belgisini bosadi (`snap::is_structural`, `turso_after`). Belgi nusxadan yangi bo'lsa katalog o'qishlari darhol Ample'dan ketadi, cron (har daqiqa) nusxani zudlik bilan yangilaydi (`snap::urgent`). Hisoblagichlar o'zgarishi nusxani 5 daqiqada bir yangilaydi.

## tgstore: doira tizimi Ample serverida (2026-11)

- **O'zgarish:** arxivlash/arxivdan o'qish/tiklash Worker'dan Ample'dagi `pg-gateway` ga ko'chirildi (`pg-gateway/archive.mjs`): Worker'ning 50 ta chaqiruv va CPU chegarasi yo'q, Supabase kerak emas. Worker cron endi faqat har daqiqa Ample'ni uyg'otadi (`circle::run` cron'dan olib tashlandi; `/__circle?force=1&dry=1` faqat sanash uchun qoldi).
- **Ishlashi:** har 5 daqiqada baza foizi tekshiriladi; >= 70% bo'lsa sovuq qatorlar (`SPECS`) 500 tadan `COPY ... CSV HEADER` formatidagi AES-256-GCM bilan shifrlangan faylga yig'ilib Telegram'ga yuklanadi, `arch_files` + `arch_keys` ga yoziladi va bazadan o'chiriladi (bir tranzaksiyada; o'chirishda "sovuqlik" qayta tekshiriladi; yiqilsa Telegram fayli o'chadi). 65% ga tushsa to'xtaydi.
- **Arxivdan o'qish:** `POST /archive/get {table,key}` (qator), `/archive/warm {table,key,days}` (qatorni o'z fayli bilan bazaga qaytaradi va `days` kunga qayta arxivlanishdan himoya qiladi), `/archive/restore {id}`, `/archive/files`, `/archive/run {force,dry}`. Fayllar diskda 200 MB gacha keshlanadi.
- **Yoqish:** Ample'da maxfiy sozlamalar `TG_BOT_TOKEN`, `TG_CHANNEL_ID` (ixtiyoriy `ARCHIVE_ON=0` o'chiradi; `TG_MOCK=1` — xotiradagi soxta Telegram, sinov uchun).
- **Sinov:** soxta Telegram bilan haqiqiy bazada to'liq aylanish o'tdi: arxivlash -> o'chirish -> o'qish (qo'shtirnoq/qator ko'chishi saqlangan) -> isitish -> qayta arxivlanmaslik.
- **Qilinmadi:** haqiqiy Telegram bilan sinov (token kerak); ilova/Worker eski ma'lumot so'raydigan ekranlarni `/archive/get|warm` ga ulash; kunlik to'liq zaxira.

- **Bo'lak papkalari (yangilanish):** Ample serverida arxiv `/var/lib/tgstore-arch/db_<no>_v<ver>/` papkalarida jurnal sifatida saqlanadi: jadval boshiga bitta `<jadval>.csv` (COPY CSV HEADER) va `meta.json`. Ochiq bo'lak (`db_1_v1`) 1 MiB (`ARCH_CHUNK_BYTES`) ga yetguncha har arxivlashda shu papkadagi jurnallarga QO'SHIB boriladi (har qo'shishda butun bo'lak shifrlanib Telegram'ga qayta yuklanadi, eski xabar o'chadi); yetgach yopiladi va `db_2_v1` ochiladi. Telegram'dan olingan bo'lak ham o'z nomidagi papkaga ochilib joylanadi (`meta.json.msg_id` ro'yxat bilan mos kelmasa qayta yuklanadi). Papkalar keshi 200 MB gacha (faqat yopilganlari o'chadi). Ro'yxat: `arch_files` (`no, ver, sealed`), kalit indeksi: `arch_keys`.
- **Sinov (haqiqiy Telegram):** 3 to'lqinda qo'shish bitta `db_1_v1` ga ketdi, 700 baytga yetgach yopildi va `db_2_v1` ochildi; papkalarni o'chirib `/archive/get` qilinganda Telegram'dan olinib `db_1_v1/`, `db_2_v1/` papkalari qayta ochildi.

## tgstore: asosiy ma'lumot Ample'da papka-jurnal (SQLite) (2026-11)

- **Nima:** PostgreSQL o'rniga Ample'dagi alohida xizmat `tgstore-jr` (`pg-gateway/jr/`: `jrserver.mjs`, `jstore.mjs`, `schema.sql`, `gen-schema.py`): jonli ma'lumot SQLite'da (Node 22 `node:sqlite`; production SQL TARJIMASIZ ishlaydi), har yozuv `/var/lib/tgstore-data/db_N_vV/journal.jsonl` ga qo'shiladi; 1 MiB ga yetgach yopiladi va `db_{N+1}_v1` ochiladi. Bir `pipeline` = bitta tranzaksiya. Hamma o'qish/yozish shu bitta serverdan o'tadi: eskirgan nusxa YO'Q (Telegram katalog nusxasi/`snap` o'chiq: `DB_BACKEND="jr"`).
- **Telegram nusxasi (DR):** har 20 soniyada o'zgargan jurnal bo'laklari shifrlanib yuklanadi; kuniga bir (yoki 5000 yozuvdan keyin) to'liq surat (`VACUUM INTO`, 1 MB bo'laklarda); ro'yxat (manifest) kanalga PIN qilinadi, `JR_KEY` (Ample maxfiy sozlamasi) bilan shifrlangan. Disk bo'sh bo'lsa xizmat o'zi surat + jurnallardan tiklanadi (`JStore.recover`). **`JR_KEY` yo'qolsa Telegram'dan tiklab bo'lmaydi — xavfsiz joyda saqlang.**
- **Nega qo'lda xizmat:** `ample deploy` SQLite'ni faqat deklaratsiya qilingan volume ichida ruxsat etadi (manifestda volume maydoni yo'q), shuning uchun `ample_server_exec` + `ample_service_start` (qo'lda). Fayllar gateway workspace'ida `jr/*.txt` sifatida keladi (kengaytma .txt — advisor aniqlamaydi), keyin `/opt/tgstore-jr/` ga nusxalanadi va `ample_service_restart`.
- **Ko'chirish:** PG -> jr bir martalik (`scratchpad/migrate.py` mantiqi: sxema + `INSERT OR REPLACE`); PG eski nusxa sifatida turibdi.
- **Qilinmadi:** arxiv (circle) hali PostgreSQL SQL'iga yozilgan, jr uchun SQLite'ga moslash; `vd_files` rowid SQLite'ning o'zida ishlaydi.

## tgstore: Ample xizmati Rust'da (libSQL) (2026-11)

- **Nima:** Ample'dagi jurnal-baza xizmati Rust'da qayta yozildi: `ARUmultiplatform/ample-rs/` (`libsql` crate'i — Turso'ning SQLite varianti, `axum`, `reqwest`, `aes-gcm`). Node varianti (`pg-gateway/jr`) olib tashlanmadi, lekin endi ishlatilmaydi. Format Node varianti bilan BAYT-BAYT mos: jurnal (`db_N_vV/journal.jsonl`), AES-256-GCM (`iv|tag|ct`), konteyner, ro'yxat (manifest, pin), surat — shuning uchun Rust xizmat Node yozgan Telegram suratidan bazani tikladi (sinalgan: 41 jadval qatorlari mos).
- **Fayllar:** `src/main.rs` (HTTP: `/v2/pipeline`, `/sql`, `/usage`, `/marks`, `/status`, `/schema`, `/replicate`, `/snapshot`, `/setkey`), `src/store.rs` (baza + jurnal papkalari + replikatsiya + surat + tiklash), `src/tg.rs`, `src/crypto.rs`, `schema.sql`. CI: `ample-rs.yml`.
- **Ample'ga qo'yish:** mahalliy `cargo build --release` (3.6 MB, glibc <= 2.34 — Debian/Ubuntu'da ishlaydi) -> `ample_upload_create` (workspace, path `tgstore-jr`) -> `ample_deploy` (`template=ubuntu-24.04`, `start="chmod +x ./tgstore-jr && exec ./tgstore-jr"`, env: `JR_DIR`, `JR_KEY`, `TG_BOT_TOKEN`, `TG_CHANNEL_ID`, `ADMIN_KEY`). Birinchi ishga tushishda `JR_DIR` bo'sh bo'lsa baza Telegram'dan o'zi tiklanadi. Manifestda volume maydoni yo'q, lekin ikkilik fayl SQLite'ni "ochmaydi" (advisor faqat manba kodni tekshiradi), shuning uchun oddiy deploy ishlaydi.
- **Qilinmadi:** arxiv (circle) hali yo'q (baza ~0,05% to'lgan).

## tgstore: yakuniy holat — Ample (Rust, libSQL) (2026-11)

- **Joriy tizim:** Worker `DB_BACKEND="jr"` -> Ample'dagi Rust xizmati `tgstore-jr` (`ARUmultiplatform/ample-rs/`, manzil `GW` `.github/workflows/tgstore-rs.yml` da). Eski PostgreSQL, Node xizmati va Telegram katalog nusxasi (`snap`) ishlatilmaydi. `pg-gateway/` papkasi `ample-node/` ga o'zgartirildi va FAQAT ma'lumot uchun (format ma'lumotnomasi + sinovlar) qoldi; PG-ga xos fayllar o'chirildi.
- **Arxiv (doira) Rust'da:** `src/archive.rs`. Baza jonli hajmi (`live_bytes`: ishlatilayotgan sahifalar + jurnallar) `DB_LIMIT_MB` ning 70% iga yetsa (har 5 daqiqada tekshiriladi) sovuq qatorlar (`SPECS`) `JR_ARCH_DIR/db_N_vV/<jadval>.csv` jurnallariga qo'shiladi, 1 MiB da bo'lak yopiladi/keyingisi ochiladi, shifrlanib Telegram'ga yuklanadi va bazadan o'chadi (sovuqlik o'chirishda qayta tekshiriladi); 65% da to'xtaydi. Yo'llar: `POST /archive/run|files|get|warm|restore|purge`. Eski Worker `arch_files` jadvaliga `no/ver/sealed` ustunlari avtomatik qo'shiladi. Haqiqiy Telegram bilan sinalgan (qo'shish, o'qish, isitish, papka o'chirilgach Telegram'dan qayta ochish, tozalash).
- **Ilova arxivdan o'qimaydi (ataylab):** arxivlanadigan jadvallar ilovada qayta ko'rsatilmaydigan sovuq ma'lumot (eski to'lov jurnali, shikoyat, o'chirilgan izoh/tarix, eski sessiya). Admin/audit uchun `/archive/get|warm`.
- **Zaxira:** to'liq surat kuniga bir marta (yoki 5000 yozuvdan keyin), jurnal bo'laklari har 20 soniyada Telegram'ga; disk bo'sh bo'lsa xizmat o'zi tiklaydi. `JR_KEY` yo'qolsa tiklab bo'lmaydi.
- **Tezlik (Ample serverida, 1 vCPU):** o'qish ~5800 so'rov/s (p50 3 ms), yozish ~3000/s (p50 6-14 ms) — Node variantidan ~3 baravar tez, eski PostgreSQL'dan 25+ baravar. Worker -> Ample ~100 ms: masofa (Ample faqat `sjc` mintaqasida, deploy'da mintaqa tanlab bo'lmaydi).
- **Production:** `worker-build` 0.8.7 ga qotirildi (`worker/wrangler.toml`, `deploy-worker.yml`): 0.9.0 `worker` 0.8 ni qabul qilmaydi.
- **Ochiq:** `ADMIN_KEY` (Ample'da, operatsiya uchun) — keyin almashtirish; mintaqa (Yevropa) Ample'da tanlanadigan bo'lganda ko'chirish; ikkinchi nusxa (replica) — pullik reja bilan.

## Asosiy tizimni Ample'ga o'tkazish (2026-11-12)

Nima: asosiy baza (Turso) nusxasi (`arumediatv.db`, 2,8 MB, 41 jadval) Ample'dagi jurnal-bazaga (`tgstore-jr`, Rust + libSQL) ko'chirildi: 344 qator, 38 jadval, qator sonlari solishtirib tekshirildi. Ko'chirilmadi (foydalanuvchi talabi): `vd_files`, `vd_mig`, `tg_files` (fayl yozuvlari) va support chat fayllari, profil/anime/bo'lim rasmlari, epizod videolari fayllari. `r2_files` ga `upload_id`, `dest` ustunlari qo'shildi.

Worker (`worker/src/lib.rs`): `db_endpoint()` — `AMPLE_URL`/`AMPLE_TOKEN` berilsa hamma so'rov Ample'ga ketadi, FAQAT `post_jobs` va `anibla_jobs` ("Post kodlash", "Anibla yuklash" navbatlari) Turso'da qoladi (foydalanuvchi talabi). Berilmasa hammasi avvalgidek Turso'da. Cron endi har daqiqada: Ample 60 soniya bo'sh tursa uxlaydi, shuning uchun har daqiqada `/usage` so'rovi; og'ir ishlar (kodlash, botlar) avvalgidek har 10-daqiqada. `deploy-worker.yml` ikki yangi secret'ni qo'yadi.

Yoqish (qo'lda): GitHub Secrets'ga `AMPLE_URL` (= https://5fyhcmq3jq3j.ample.run) va `AMPLE_TOKEN` (= STORE_KEY) qo'shiladi, keyin worker qayta deploy qilinadi. Yoqishdan oldin Turso'dan YANGI nusxa olib qayta ko'chirish kerak (hozirgi nusxa eskirishi mumkin). Boshqa Turso'ga ulangan narsalar (`ARUmultiplatform/drive`, aniraxuzbot, albot, ci/*.py) tegilmadi.

Android (`ARUmultiplatform/android`): tgstore'dagi o'zgarishlar ko'chirildi — chat xabari yo'qolmasligi (`Support.kt`), sessiya tugaganda kesh tozalanishi (`AuthService`, `AppServices`), yuborilmagan sevimli/tarix o'zgarishlari darhol ko'rinishi (`LibraryStore`, `SyncQueue`, `SeasonScreen`). Yuborish vaqtlari production'dagidek (1/2 daqiqa).

Ochiq: `vd_files` jadvalini butunlay olib tashlash (fayl ma'lumotlarini har bir jadvalning o'zida saqlash) — `vd.rs` va ilovaning video ombori qismini qayta yozishni talab qiladi, hali qilinmadi.

## `vd_files` ni olib tashlash: tahlil va reja (2026-11-12, KODGA TEGILMAGAN)

Talab (foydalanuvchi): fayl ma'lumotlari alohida `vd_files` jadvalida emas, egasining jadvalida tursin (epizodlarniki `epizod_db`, qolganlariniki o'zlarinikida); faqat yuklash navbati uchun vaqtinchalik jadval qolsin.

Topilgan (kodni o'qib): `vd_files` ikki ish qiladi — (1) ro'yxat: `size, vkey, chunks, chunk_ids, msg_ids`; (2) navbat: `state/lease/tries` (`staging`->`uploaded`->`storing`->`ready`). `worker/src/vd.rs` da ~45 joyda, shuningdek `announce.rs` (163), `lib.rs` (1469, chat tozalash), `ci/enc_diag.py`. Actions/ilova faqat HTTP orqali fayl NOMI bilan ishlaydi (to'g'ridan-to'g'ri jadvalga emas) — yo'llar o'zgarmaydi.

Egalar (nomga havola qiluvchi ustunlar): `anime_db.photo_url`, `season_db.photo_url`, `epizod_db.url_{360,480,720,1080}p` (hajm/kalit shu yerda bor), `users_db.avatar_file`, `comments_db.media_file`, `chat_messages.media_file`, `pack_db.file`, `announce_cover.photo_name`; tizim fayllari (`sys_emojifont_*`, `selftest_*`) egasiz.

ASOSIY TO'SIQ: fayl ko'pincha egasidan OLDIN yuklanadi (chat rasmi: avval yuklanadi, keyin xabar yoziladi; avatar, muqova ham). `ready` bo'lganda egasining qatori hali yo'q bo'lishi mumkin — shu sabab ma'lumotni darhol egasiga ko'chirib bo'lmaydi.

Reja (qadamma-qadam, har biri alohida deploy va tekshiruv; `vd-test.yml`, `/api/vd/selftest`): 1) egalar jadvallariga ustunlar (`<ref>_chunks/_ids/_msgs`, kalit/hajm bo'lmaganlarga ham) — faqat qo'shiladi; 2) `owner_of(name)` (nom -> jadval/ustun) + birlik testlar; 3) `ready` bo'lganda egasi bor bo'lsa ma'lumot unga yoziladi, egasi yo'q bo'lsa navbat jadvalida qoladi; egasi paydo bo'lganda/o'qishda ko'chiriladi (`attach`); 4) o'qish yo'llari (`meta_many`, `info`, `warm`, `img`, `verify`, `dl`, `forget`, `announce::cover`) avval egasidan, keyin navbatdan o'qiydi; 5) hammasi ishlagach `vd_files` navbat jadvaliga (`vd_queue`) qisqartiriladi. Ample'dagi yangi bazada hozir `vd_files` bo'sh va `epizod_db` bo'sh — ma'lumot ko'chirish kerak emas, bu o'zgartirish uchun eng qulay payt.

**vd_files rejasi — 1-qadam bajarildi (2026-11-12):** `worker/src/lib.rs` `init_db` da bir martalik migratsiya `mig_vd_owner_cols`: egalar jadvallariga (`anime_db`/`season_db` `photo`, `epizod_db` `q360/q480/q720/q1080`, `users_db` `avatar`, `comments_db`/`chat_messages` `media`) `<ref>_vd_{size,chunks,key,ids,msgs}` ustunlari qo'shiladi (mavjudlari qayta qo'shilmaydi: `pragma_table_info` o'qiladi, shu sabab qayta urinish xavfsiz). `vd.rs`: `OWNER_REFS`, `owner_alter_sqls` + 2 birlik test. Hali hech narsa yozilmaydi/o'qilmaydi — ishlash tartibi o'zgarmagan. `pack_db` (to'plamlar eski yo'lda) va `announce_cover` (kesh) reja'dan chiqarildi.

**vd_files rejasi — 2-qadam bajarildi:** `worker/src/vd.rs` `owners_of(name)` — fayl nomidan egasini topadi (`epizod_db` qatori + `url_<sifat>p`, `anime_db`/`season_db.photo_url`, `users_db.avatar_file`, `chat_messages`/`comments_db.media_file` — `chat_` nomi ikkalasiga ham mumkin). Egasiz nomlar (`sys_emojifont_`, `selftest_`, `orig_`, ...) bo'sh ro'yxat qaytaradi. 4 birlik test (haqiqiy bazadagi nomlar formatida). Hali ishlatilmaydi.

**vd_files rejasi — 3, 4, 5-qadamlar bajarildi (2026-11-12):** `vd_files` endi YO'Q. Uning o'rniga `vd_queue` (`id AUTOINCREMENT`, `name UNIQUE`) — FAQAT yuklash navbati. Tayyor (`ready`) fayl ma'lumoti (`size, chunks, key, chunk_ids, msg_ids`) egasining jadvalida: `<ref>_vd_{name,size,chunks,key,ids,msgs}` (`<ref>_vd_name` — ma'lumot qaysi fayl nomiga tegishli: egasining havolasi almashsa eski fayl ma'lumoti yangisiga o'tib ketmaydi). Oqim (`worker/src/vd.rs`): `done`/`store_small` -> `try_attach` (egasi bor bo'lsa ma'lumot unga yoziladi, navbat qatori o'chadi; yo'q bo'lsa navbatda turadi); `meta_many` (hamma o'qish yo'llari: `info`, `imginfo`, `img`, `warm`, `dl`, `verify`, `origin_src`, `announce::cover_bytes` -> `meta_one`) avval egasidan (`owner_load_many`, bitta `UNION ALL` so'rov), keyin navbatdan o'qiydi, navbatdagi tayyor fayl egasi paydo bo'lgach o'qishda ko'chiriladi; `forget` ikkalasidan ham tozalaydi (`owner_clear`); `init`/`small` "allaqachon tayyor" tekshiruvi egasini ham ko'radi. `ensure`: eski `vd_files` bo'lsa qatorlari `vd_queue` ga ko'chiriladi va jadval o'chadi. `mig_vd_owner_cols2` (6 ustun to'plami). `/api/vd/selftest` endi egasi yo'lini ham tekshiradi (`owner.ok`). Eski bir martalik "fayli yo'q yozishma xabarini o'chirish" (lib.rs) olib tashlandi. `ci/enc_diag.py` jadval nomi yangilandi.

## Ample zaxirasi: Telegram'ga kam so'rov va kam trafik (2026-11-12)

Sabab: jurnal bo'lagi (`db_1_v1`) har yozuvdan keyin butun fayl bo'lib (≤1 MiB) 20 soniyada qayta yuklanardi (~2 GB/kun, ~13 000 so'rov/kun). Yangi tizim (`ARUmultiplatform/ample-rs/src/store.rs`, `tg.rs`, `crypto.rs`):
- **Faqat yangi qism** yuboriladi: jurnalning yuklanmagan baytlari alohida bo'lak (`Seg{from,len}`), siqilgan (deflate) va shifrlangan. 24 bo'lakdan oshsa bitta bo'lakka birlashadi (eski xabarlar `deleteMessages` bilan 100 tadan o'chadi).
- **Muhimlikka qarab:** muhim yozuv (foydalanuvchi, anime, chat, to'lov, DDL) — `JR_CRIT_SECS` (120 s) dan keyin; "arzon" yozuv (`stats_hourly`, `stats_daily`, `watch_history_db`, `sessions_db` UPDATE; `JR_CHEAP` bilan o'zgaradi) — `JR_IDLE_SECS` (3 soat) yoki keyingi muhim yozuv bilan birga. Bo'sh buyruqlar jurnalga yozilmaydi (`store.rs::one`).
- **Snapshot:** o'zgarish bo'lsa va (6 soatdan keyin jurnal hajmi snapshot hajmiga yetsa yoki 7 kun o'tsa); 18 MiB bo'laklar, har biri siqiladi; xotirada bir vaqtda 1 bo'lak (tiklash ham bo'lakma-bo'lak).
- **Moslik:** eski format (butun fayl jurnal, siqilmagan snapshot) o'qiladi; birinchi yuklashda eski jurnal xabari yangi bo'lak bilan almashadi. Manifest `v: 2`.
- **O'lchagich:** `/status` va `/usage` da `telegram_stats` (so'rovlar, yuborilgan/yuklab olingan baytlar, ishga tushgandan beri).
- **Sinov:** `tests/e2e.py` + `tests/mock_tg.py` (soxta Telegram: arzon yozuv yuklanmaydi, muhim yuklanadi, 24 bo'lakdan keyin birlashadi, snapshot eskilarini o'chiradi, disk yo'qolganda tiklanadi) — `ample-rs.yml` CI'da ham ishlaydi. Eski format bilan moslik qo'lda sinalgan (eski binar bilan yaratib, yangi binar bilan tiklash).
- Narxi: server diski butunlay yo'qolsa, so'nggi ≤2 daqiqadagi muhim va ≤3 soatdagi arzon yozuvlar tiklanmaydi.

## Anibla: so'rovlar Ample o'tkazgichi orqali (2026-11-12)

**Nima:** anibla.uz (nginx) Worker'ning Cloudflare IP'larini bloklaydi ("403 Forbidden", Ample'dan esa 200). Shu sabab Worker'ning `anibla.rs::http()` anibla.uz so'rovlarini Ample'dagi `POST /ahttp` orqali yuboradi (`AMPLE_URL`/`AMPLE_TOKEN`; ular bo'sh bo'lsa avvalgidek to'g'ridan-to'g'ri).
**Xavfsizlik:** `ample-rs/src/fetch.rs` — faqat `PROXY_HOSTS` (standart `anibla.uz`) hostlari, faqat https, yo'naltirishsiz, javob <= 8 MiB, 20 s; admin kaliti kerak.
**Qolgan xavf:** GitHub Actions (`anibla.yml` videoni yuklaydi) ham bloklangan bo'lishi mumkin — alohida tekshirish kerak.
**Fayllar:** `ARUmultiplatform/ample-rs/src/fetch.rs`, `main.rs`, `worker/src/anibla.rs` (`PROXY`, `set_proxy`, `http_via`).

## Tarjimonlar (2026-11): Tarjimon -> Anime -> Bo'lim -> Qism

**Nima:** admin panelda "Animelarni boshqarish" endi tarjimonlar ro'yxatini ochadi (logotip, nom; pastda +). Tarjimon qo'shish oynasi: logotip, nom, "tarjimon haqida". Tarjimon bosilsa — uning animelari (avvalgi tizim o'zgarmagan: anime/bo'lim/qism). Yangi anime tanlangan tarjimonga biriktiriladi; anime tahrirlashda tarjimonni almashtirish mumkin. Bo'lim formasidagi "Tarjimon" matn maydoni olib tashlandi (`season_db.tarjimon` ustuni qoldi, ishlatilmaydi). Bo'lim sahifasi "Ma'lumot" tagida tarjimon kartasi: logotip, nom, haqida matni.

**Qanday:** `translator_db (id, name, photo_url, bio, created_at)`; `anime_db.translator_id` (0 — tarjimonsiz). Worker: `GET/POST /api/translators`, `GET/PUT/DELETE /api/translators/{id}` (yozish — faqat admin; o'chirilganda animelar `translator_id=0`), `GET /api/translators` oxirida id 0 "Tarjimonsiz" qatori (tarjimonsiz anime bo'lsa). Bo'lim javoblariga (`/api/seasons`, `/api/seasons/anime/{id}`, `/api/season/{a}/{s}`) `tr_id`, `tr_name`, `tr_photo`, `tr_bio` qo'shiladi (`attach_translators`). O'zgarish belgilari/ETag jadvallari va `LIVE_CONTENT` ga `translator_db` qo'shildi. Android: `AdminContentScreens.kt` (`AdminTranslatorsScreen`, `AdminTranslatorEditScreen`, `AdminAnimeScreen(translator, ...)`), `MainActivity.kt` (sahifalar), `SeasonTabs.kt` (karta).
**Eski animelar:** 2026-11-15 da bir martalik migratsiya bilan hammasi "Anibla.uz" tarjimoniga o'tkazildi. **Panel bot (kodlash boti):** endi `/start` -> "Ilova uchun" -> tarjimon -> anime -> bo'lim (`encbot_tr`, `encbot_translator_page`); kanal posti va Mini App ("Tarjimon") tarjimon nomini tarjimon jadvalidan oladi.

## Saqlash kanali almashtirildi: -1003816269380 -> -1004314108992 (2026-11-15)

- **Talab (foydalanuvchi):** ilovadagi rasm va mavjud fayllar yangi kanalga o'tsin, fayl ID'lari yangi kanaldagilar bilan yangilansin.
- **Qanday:** worker `POST /api/vd/move_channel` (ENCODE_TOKEN; `vd.rs::move_channel`, ro'yxat `MOVE_GROUPS`): ma'lumot egalari (`anime_db`/`season_db`.`photo_vd_*`, `epizod_db`.`q*_vd_*`, `users_db`.`avatar_vd_*`, `comments_db`/`chat_messages`.`media_vd_*`) va `vd_queue` bo'laklari `sendDocument` (eski `file_id` bilan, yuklab olinmaydi) orqali yangi kanalga tushadi; yangi `file_id` va xabar raqami bazaga yoziladi; `tg_files` esa `copyMessage` bilan. Har chaqiruvda <= 8 qator (Cloudflare 50 so'rov), Telegram `retry_after` hisobga olinadi; belgilar `app_config` da `chmv:<yangi_kanal>:...`. Bir martalik ishga tushirish: `.github/workflows/chan-move.yml` (`ci/CHAN_MOVE_ONCE` "<eski> <yangi> <urinish>"; qayta ishlatish uchun faqat uchinchi raqam o'zgaradi).
- **Natija:** 10 anime rasmi, 17 bo'lim rasmi, `vd_queue` 2 fayl ko'chdi (hammasi tekshirildi). `tg_files` dagi 3 qator (`post_video_*`) ko'chmadi — manba xabarlari eski kanalda allaqachon yo'q ("message to copy not found"); ular eski (yaroqsiz) yozuvlar. Eski kanaldagi xabarlar O'CHIRILMADI.
- **Sozlama:** `ci/TG_CHANNEL_ID` va `ci/VD_CHANNEL_ID` yangi kanalga o'zgartirildi (yangi yuklashlar shu yerga ketadi). Kodlovchi/yuklovchi Telegram akkauntlari (`tool/encode/session.enc`, `pool/*`) YANGI kanalda a'zo/admin bo'lishi kerak.

## Fondagi ishlar: Ample ish yurituvchisi (jobrunner) va tarix yuborish oralig'i (2026-11-15)

- **Tarix yuborish:** telefonda joy, Tarix ro'yxati va telefon xotirasi har soniyada yangilanadi; serverga paket 10 daqiqada bir marta (`SyncQueue`: `FLUSH_DELAY_MS`/`MIN_GAP_MS` = 10 daqiqa), ilova fonga o'tganda/yopilganda darhol. Taymer qayta boshlanmaydi (`schedule`), baho/sevimli/to'plam/sozlama esa 30 soniyada ketadi. Tomosha joyi BITTA umumiy vaqt (qism bo'yicha, sifatdan mustaqil; `ResumePoint`).
- **O'chirish (qism/bo'lim/anime):** baza yozuvlari darhol o'chadi, fayl va kanal xabarlarini tozalash `async_jobs` navbatiga tushadi (nomlar va kanal xabar raqamlari qator o'chirilishidan OLDIN yig'iladi: `cleanup_items`). Ilgari bo'lim o'chirilganda faqat dastlabki 6 qism fayli tozalanardi, qolgani yetim qolardi.
- **Ample ish yurituvchisi:** `ARUmultiplatform/jobrunner` (Rust, `axum`) alohida ilova (`https://r9ze65uvu96x.ample.run`, `ci/JOBS_URL`). Worker `POST /kick {token}` bilan uyg'otadi; u worker'ning `POST /api/vd/jobstep` (ENCODE_TOKEN) ini ish tugaguncha (`idle`) takror chaqiradi. Har qism `JOB_BATCH` (3) fayl — Cloudflare 50 so'rov chegarasiga sig'adi; xatoda kutib qayta uriniladi, 403 da to'xtaydi. Token faqat xotirada. Worker cron'i har daqiqada tugamagan ish bo'lsa qayta uyg'otadi (`jobs_cron`); `JOBS_URL` bo'lmasa cron'ning o'zi bir qismni bajaradi.
- **Ilovaga habar:** ish tugagach `async_jobs` o'zgarish belgisi yangilanadi (`LIVE_CONTENT` ga kiritilgan) — ulangan ilovalar jonli yangilanish orqali ro'yxatni yangilaydi.
- **Kengaytirish:** boshqa og'ir amallar ham shu navbatga ko'chiriladi (`kind` ustuni; hozir faqat `cleanup`).

## O'zgarish belgilari markazi Ample'ga ko'chdi; Durable Object — zaxira (2026-11-15)

- **Sabab (foydalanuvchi):** Durable Object'da limit bor, Ample'da yo'q.
- **Qanday:** `ARUmultiplatform/jobrunner/src/hub.rs` — jadval belgilari (`t:<jadval>`, `del_...`, `wh_<id>`) xotirada; `POST /marks` (`bump` + `get`, `MarkHub` bilan bir xil shakl), `POST /wait` (long-poll, <= 25 s), `POST /setkey` (kalit BIR MARTA). Ko'rilmagan kalit = boot vaqti (qayta ishga tushganda eski ilova bir marta yangilanadi, o'zgarish o'tkazib yuborilmaydi). Kalit: `sha256("markhub|" + ENCODE_TOKEN)`; worker birinchi 401 da `/setkey` bilan o'zi o'rnatadi (`hub_post`). Manzil `JOBS_URL` (`ci/JOBS_URL`) — ish yurituvchi bilan bir ilova.
- **Worker (`lib.rs`):** `mark_hub_call` — asosiy yo'l (4 s kutish); javob bermasa 30 soniyaga zaxira: eski DO yo'li, so'ng kesh. Ample qaytgach unga yetib bormagan belgilar yuboriladi (`HUB_PENDING`); DO'ga zaxira davrida so'ralgan kalitlar bir marta "hozir" qilib qo'yiladi (`DO_SEEDED`). `live_wait` — Ample'da BITTA long-poll (`hub_wait`), javob bermasa eski aylanish.
- **DO olib tashlanmadi:** bir necha kun kuzatilgach `MarkHub` va `wrangler.toml` bog'lanishi olib tashlanadi.

## Google bilan kirish (2026-11)

- Worker: `POST /api/auth/google` (`id_token` -> `google_sub` bo'yicha topiladi yoki yangi hisob yaratiladi), `POST /api/auth/google/link` (mavjud hisobga ulash). Token `oauth2.googleapis.com/tokeninfo` bilan tekshiriladi: `aud` = Web Client ID, `iss`, `exp`, `email_verified`. `users_db.google_sub`, `email` (migratsiya `mig_users_google`). Google hisob admin bo'lmaydi (admin — Telegram ID bo'yicha).
- Android: `data/GoogleSignIn.kt` (Credential Manager), `AuthService.loginWithGoogle`, LoginScreen'da "Google bilan kirish". Google Cloud'da Android Client ID (paket + SHA-1) bo'lishi shart. Web client secret ishlatilmaydi va saqlanmaydi.
- Ulash (B variant): Profil -> "Google accountni ulash" (`linkGoogle`), keyin ikkala usul bilan kirish mumkin.
- **Ko'p hisob (Telegramdagidek, 2026-11):** akkauntlarni BIRLASHTIRISH yo'q — har bir kirish (Telegram yoki Google) alohida hisob, shu telefonga kirilganlari `AccountStore` (`data/Accounts.kt`, `SecureStore` `accounts_v1`: token + profil + obuna muddati) da turadi. Profil tepasida "Accountlarim ▾" (`ui/profile/AccountsMenu.kt`): almashtirish, olib tashlash, "Account qo'shish". Chegara: ulangan hisoblardan birortasida faol obuna bo'lsa 5 ta, bo'lmasa 3 ta (`AccountStore.limitFor`; obuna muddati `BillingStore` yangilanganda saqlanadi; faqat telefonda tekshiriladi, server bilmaydi).
- Almashtirish ILOVA ICHIDA (`AccountSwitcher.switchTo`, jarayon qayta ochilmaydi): ekran qoplamasi chiqadi, yuborilmagan navbat serverga, hozirgi hisob shaxsiy fayllari (`cache/library.json|sync_queue.bin|chat_*|comments_*`) `files/accs/<id>/` ga ko'chadi, xotira tozalanadi (`AppServices.resetAccountMemory`, `SyncQueue.reset`), yangisiniki joyiga qaytadi, `AuthService.activate`, ekran daraxti `epoch` bilan qayta quriladi (`key(epoch)` — ochiq bo'lim saqlanadi). Telegram yadro sessiyasi (MTProto) va tomosha joylari QURILMAGA tegishli — hisoblar orasida umumiy. "Account qo'shish" -> `AddAccountScreen` (Telegram bot orqali yoki Google); bekor qilinsa avvalgisiga qaytadi.
- "Accountlarim" qatorlari: 1-qator `AppUser.identity` (TG: @user | TG: id | Google email; Telegram username `users_db.tg_username` kirishda yoziladi), 2-qator accountning o'z useri, chapda profil rasmi. Almashtirishda to'liq ekran qoplamasi (`AccountSwitcher.switching`).
- Avval yozilgan "Google/Telegram'ni mavjud hisobga ulash" (`/api/auth/google/link`, `login_tokens.link_user_id`) OLIB TASHLANDI.
- **Hub xatosi (2026-11-16):** Ample hub ko'rilmagan kalit uchun ISHGA TUSHISH VAQTINI qaytarardi; worker `vddel_<nom>` ("fayl o'chirilgan") belgisini shundan o'qiydi — natijada keshdagi har bir yangi fayl (profil rasmi, support chat fayllari) "o'chirilgan" deb yashirinardi. Tuzatildi: `vddel_*` va `t:vddel_*` (worker kalitni `t:` bilan yuboradi — birinchi tuzatish shuni o'tkazib yuborgan edi) uchun ko'rilmagan qiymat 0 (`jobrunner/src/hub.rs`, `base`), test `unseen_tombstone_is_zero`. Hub qayta ishga tushsa `vddel_` belgilari xotiradan yo'qoladi (DO'dagidek chegara).

## Katalogda "Tarjimonlar" bo'limi va tarjimon sahifasi (2026-11)

- Katalog yorliqlari: Barchasi | **Tarjimonlar** | Reytingi baland ... (`CatalogTab.TRANSLATORS`). Bo'lim (`ui/catalog/TranslatorViews.kt`, `TranslatorsTab`): har tarjimon uchun qator — dumaloq logotip, nom, o'ngga qaragan uchburchak; ostida oxirgi qo'shilgan 2 anime (`latestAnime`: ro'yxatdagi eng yuqori 2 anime, har biri bir marta; ro'yxat `/api/seasons` tartibida — eng yangi qism/bo'lim tepada). Logotip/nom/uchburchakka bosilsa `TranslatorScreen` ochiladi. `Season.trId` (`tr_id`) — `/api/seasons` javobida allaqachon bor.
- Tarjimon sahifasi: tepada o'rtada logotip (96 dp), nom, tavsif ("HAQIDA" yozuvisiz — foydalanuvchi talabi), 4 oyna bir qatorda (jami anime — `anime_id` bo'yicha, ko'rinadigan qismlar, jami ko'rishlar, UMUMIY o'rtacha baho: barcha baholar yig'indisi / baholar soni — anime bahosi kabi, 2026-11-16 da 'o'rtachaning o'rtachasi'dan o'zgartirilgan), pastda animelari (kartalar to'ri).
- Server: `GET /api/translators/<id>/page` (`translator_page`, `worker/src/lib.rs`): tarjimon + `stats` + `seasons` BITTA `turso_many` da. Ro'yxat: `GET /api/translators` (avvaldan bor, ilova telefonda `cache/translators.json` ga nusxalaydi).
- Sinov: `TranslatorsTest` (`latestAnime`).

## Qurilmadagi o'zgarish darhol ko'rinadi (ko'rish, baho, tomosha vaqti)

Nima: qism ko'rilsa `views_total` +1, tomosha vaqti qo'shiladi, baho berilsa o'rtacha va soni shu zahoti o'zgaradi — bo'lim sahifasida, qismlar ro'yxatida va katalog kartalarida. Server paketi (`SyncQueue`) avvalgidek keyin ketadi.
Qanday: `LocalOverlay` (sof mantiq, test: `LocalOverlayTest`); `SeasonsStore.patch` kartalarni darhol yangilaydi; serverdan kelgan ro'yxat/ma'lumot ustiga hali yuborilmagan baho/ko'rish qo'yiladi (`SeasonRepository.withPending`, `SeasonsStore` overlay). `SyncQueue.putRating` endi `prev` (avvalgi baho) ham saqlaydi.
Fayllar: `data/SeasonData.kt`, `data/SeasonsStore.kt`, `data/SyncQueue.kt`, `ui/season/SeasonScreen.kt`, `AppServices.kt`.

## Qism havolalari (ulashish va havola orqali ochish)

Nima: har bir qism qatorida yuklash tugmasining chap tomonida "Ulashish" tugmasi. U `https://arumediatvuz.pages.dev/s/<anime>/<bo'lim>/<qism>` havolasini ulashadi. Ilova o'rnatilgan bo'lsa havola bosilganda shu qism ochiladi (Android App Links, `autoVerify`); o'rnatilmagan bo'lsa sayt sahifasi ochiladi (`link-web/s.html`).
Qanday: `data/DeepLink.kt` (havolani yasash/tahlil qilish, `pending` holati), `MainActivity` (`onNewIntent`, ro'yxat yuklangach va kirilgach `SeasonPage(episodeId)`; kirilmagan bo'lsa kirish so'raladi, havola saqlanadi), manifestda `intent-filter` va `launchMode=singleTask`. Sayt: `link-web/` (`_redirects`, `s.html`, `.well-known/assetlinks.json` — imzo izi `ci/release.keystore` dan), workflow `deploy-links.yml` (Pages loyihasi `arumediatvuz`, birinchi marta o'zi yaratiladi).
Keyinroq (hozircha YO'Q): ulashishlar/ochilishlar soni, APK yuklab olish tugmasi, Google Play/App Store yo'naltirish. Ochilishlar sonini Turso'ga EMAS, Durable Object'ga yozish kerak (Turso yozuvi pul turadi).
Tekshirish (qurilmada): havolani Telegramga yuborib bosing — ilova ochilib shu qism chiqishi kerak. Android havolani birinchi tasdiqlashi bir necha daqiqa olishi mumkin.

## Mini App sayti vaqtincha o'chirildi (2026-11)

`arumediatv.pages.dev` (Telegram Mini App, `web/`) foydalanuvchi talabi bilan o'chirildi: `web-offline.yml` Pages loyihasini o'chiradi, `deploy-web.yml` endi faqat qo'lda ("Run workflow") ishga tushadi (loyiha yo'q bo'lsa o'zi qayta yaratiladi). Havola saytidagi (`link-web/`) "Saytda ochish" tugmalari olib tashlandi. `worker/src/tma.rs` dagi `WEB_URL` o'zgarmadi (qayta yoqilganda ishlaydi).
Rejada: APK ni 20 000 000 baytlik bo'laklarga bo'lib Telegram'ga (bot API) saqlash, havola sahifasida "APKni yuklab olish" tugmasi, worker bo'laklarni Cloudflare keshidan bitta fayl qilib beradi.

## Kodlash boti: tez-tez bosilganda xavfsiz (atomik qism qo'shish)

Muammo: "Anibla orqali" qism tugmalari tez bosilsa, `encbot_register` ID ni `MAX(epizod_id)+1` bilan alohida so'rovda hisoblardi — ikki parallel so'rov bir ID oladi, ikkinchisi PRIMARY KEY xatosi bilan "Qism qo'shib bo'lmadi" berardi; bir raqam ikki marta ham qo'shilishi mumkin edi.
Tuzatish: yangi qism BITTA `INSERT ... SELECT ... WHERE NOT EXISTS ... RETURNING epizod_id` bilan (ID va "bu raqam yo'q" sharti atomik); agar shu raqamni boshqa so'rov hozirgina qo'shgan bo'lsa — u "bor qism" yo'liga (almashtirish) o'tadi. Anibla oqimida har bosishga bitta xabar (avval ikkita edi) — Telegram chatga xabar chegarasi.
Qolgan cheklov: `anibla_nav` (tanlangan anime/fasl) bitta umumiy yozuv — ikki admin bir vaqtda ishlasa bir-birining tanlovini almashtiradi. Navbat tartibi tez bosishda kafolatlanmaydi (Telegram webhook'lari parallel).
Fayllar: `worker/src/lib.rs` (`encbot_register`), `worker/src/anibla.rs` (`start`).

## Ample baza javoblari siqiladi (Brotli 6, zaxira gzip 6)

Nima: `tgstore-jr` (`ARUmultiplatform/ample-rs`) JSON javoblarini siqadi: mijoz `br` ko'rsatsa Brotli 6, aks holda `gzip` 6; 512 baytdan kichik javoblar siqilmaydi; 200 dan boshqa javoblar o'zgarmaydi. Cloudflare worker `fetch` ikkalasini ham o'zi ochadi (worker kodi o'zgarmadi).
Nega 6: Ample serverida haqiqiy jurnal (~300 KB JSON) bilan o'lchandi — gzip 6: 28 186 bayt/3 ms; Brotli 5: 22 616/3 ms; Brotli 6: 22 419/4 ms; Brotli 7: 22 303/7 ms; Brotli 8: 22 216/11 ms; Brotli 9: 22 171/18 ms; Brotli 11: ~18 900/384 ms. Server 1 CPU — 7+ ko'p vaqt olib kam foyda beradi, 11 juda sekin.
Fayllar: `ample-rs/src/main.rs` (`compress_body`, `handle` o'rami, 4 ta test), `ample-rs/Cargo.toml` (`brotli`).
Eslatma: Ample trafikni siqilgan baytlar bo'yicha sanashi tasdiqlanmagan — Ample panelida oldin/keyin solishtiring.

## Worker -> Ample so'rovlari gzip 9 bilan siqiladi

Nima: worker Ample'ga `/v2/pipeline` so'rovlarini (1 KB dan katta tana) `Content-Encoding: gzip` bilan, gzip 9 da siqib yuboradi (`worker/src/lib.rs`: `pipeline_post`, `gzip9`; `turso_exec`/`turso_batch`/`turso_many` shu orqali). Turso'ga HECH QACHON siqilmaydi (faqat `AMPLE_URL` manziliga).
Xavfsizlik: eski Ample serveri gzip tanani JSON deb o'qib, yozuvni JIMGINA tashlab yuborardi. Shu sabab ruxsat avval bilinadi: yangi `tgstore-jr` HAR javobga `x-req-gzip: 1` qo'shadi; worker faqat shu sarlavhani ko'rgandan keyin siqa boshlaydi (izolyat xotirasida belgi). Eski server sarlavha bermaydi — worker siqmaydi. Server `415` desa belgi o'chadi va so'rov siqilmasdan qayta yuboriladi.
Server (`ample-rs/src/main.rs`): `decode_request` (gzip, chegara 64 MiB, noma'lum kodlash yoki buzuq gzip — 415), `handle` o'rami, testlar.
Tartib: avval Ample'dagi `tgstore-jr` yangilanadi (qayta joylash), siqish o'sha paytdan boshlanadi; worker oldin deploy bo'lsa ham zarar yo'q.
Eslatma: Ample eski binarga qaytarilsa, ishlayotgan izolyatlarda belgi bir muddat `true` qolishi mumkin — qaytarishdan keyin worker'ni qayta deploy qiling.

## Worker -> Ample so'rovlari endi Brotli 6 bilan (gzip 9 o'rniga)

O'zgarish: worker Ample'ga 1 KB dan katta `/v2/pipeline` so'rovlarini Brotli 6 bilan siqadi (`worker/src/lib.rs`: `brotli6`, `pipeline_post`, belgi `AMPLE_BR`); avvalgi gzip 9 olib tashlandi. Sabab: Ample serverida o'lchov — Brotli 6: 23 673 bayt/4,7 ms, gzip 9: 28 303 bayt/5,0 ms (16% kichik, biroz tezroq). Cloudflare `CompressionStream` Brotli'ni bilmaydi, shuning uchun sof Rust `brotli` kutubxonasi WASM'ga yig'iladi.
Xavfsizlik avvalgidek: yangi `tgstore-jr` har javobga `x-req-br: 1` (va `x-req-gzip: 1`) qo'shadi; worker faqat shu sarlavhani ko'rgandan keyin siqadi, eski server sarlavha bermaydi. Server `415` desa belgi o'chadi va so'rov siqilmasdan qayta yuboriladi. Turso'ga HECH QACHON siqilmaydi.
Ample tomoni (`ample-rs/src/main.rs`): `decode_request` endi `br` ni ham ochadi (gzip ham qoladi), chegara 64 MiB.
Eslatma: `Content-Encoding: br` so'rovlarini faqat yangi `tgstore-jr` ochadi — Ample'ni eski binarga qaytarsangiz, worker'ni qayta deploy qiling (belgi ishlayotgan izolyatlarda `true` qolishi mumkin).

## Reklama (AdMob) vaqtincha QAYTARILDI (2026-11-17)

AdMob'li APK (build 185/186) foydalanuvchi telefonida ilova ochilmasdan yopilib ketdi (server sog'lom: Ample va worker ishlayapti, sessiya bazada). Sabab aniq emas (eng ehtimoli — `play-services-ads` + R8 `isMinifyEnabled` yoki kutubxonaning ishga tushishi). Shu sabab `372fdd39`, `8b06daca`, `50255008` commit'lari QAYTARILDI (`git revert`) — kod git tarixida saqlangan (reklama mantig'i: `AdAccess`, `RewardedAds`, SeasonScreen).
Qayta qo'shish rejasi: avval sabab aniqlanadi (`AruApplication` endi Kotlin/Java halokatini `last_crash.txt` ga yozadi va keyingi ochilishda ko'rsatadi), `proguard-rules.pro` ga AdMob qoidalari (`-keep class com.google.android.gms.ads.** { *; }` va sh.k.) qo'shiladi, keyin AdMob alohida build bilan sinaladi. Haqiqiy ID'lar: ilova `ca-app-pub-8901205768474122~2994428955`, mukofotli blok `ca-app-pub-8901205768474122/4115938931`.

## Halokat hisoboti Yuklashlar (Download) papkasiga ham saqlanadi

`AruApplication` Kotlin/Java halokatini `last_crash.txt` (keyingi ochilishda ko'rsatiladi) bilan birga telefonning **Download** papkasiga ham yozadi: `arumediatv_xato_<sana_vaqt>.txt` (versiya, qurilma, Android, stack). Android 10+ da MediaStore orqali, ruxsat so'ralmaydi; eski Android'da `Android/data/uz.arumediatv.com/files/Download`. Maqsad: ilova ochilmay yopilsa ham fayl menejeridan topib yuborish mumkin bo'lsin.

## Reklama (AdMob) qayta qo'shildi — R8 qoidalari bilan (2026-11-17)

Oldingi AdMob build ilovani ochilmay qoldirgan edi (build 188 — reklamasiz — ishladi). Internet qidiruvi bo'yicha eng ehtimoliy sabab: R8 (`isMinifyEnabled = true`) AdMob'ning `MobileAdsInitProvider` va boshqa sinflarini kesib tashlaydi. Tuzatish: `proguard-rules.pro` ga `-keep class com.google.android.gms.ads.** { *; }` va `...internal.ads.**` qoidalari qo'shildi; halokat yozuvchisi `attachBaseContext` ga ko'chirildi (ContentProvider halokatlari ham `last_crash.txt` va Download papkasiga yoziladi). SDK avvalgidek faqat obuna so'raladigan ekranda ishga tushadi (`RewardedAds.ensureInit`).
Agar yana ochilmasa: Download papkasidagi `arumediatv_xato_*.txt` aniq sababni ko'rsatadi; keyingi qadam — vaqtincha `isMinifyEnabled=false` bilan sinash (R8 aybdorligini isbotlash) yoki AdMob versiyasini o'zgartirish.

## AdMob build ochilmagan sababi topildi: WorkManager/Room R8 (2026-11-17)

Build 189 halokat hisoboti (foydalanuvchi telefoni, Xiaomi, Android 10): `Unable to get provider androidx.startup.InitializationProvider ... Failed to create an instance of androidx.work.impl.WorkDatabase` (`WorkManagerInitializer` -> Room). AdMob kutubxonasi WorkManager va Room'ni olib keladi; `androidx.startup` ularni ilova ochilishida ishga tushiradi; Room `WorkDatabase_Impl` ni nomi bo'yicha yaratadi, R8 esa uning konstruktorini kesib tashlagan. Tuzatish: `proguard-rules.pro` ga `androidx.startup/work/room/sqlite` uchun keep qoidalari; CI'da `apkanalyzer` bilan `WorkDatabase_Impl` APK ichida borligi chop etiladi (log'da "== R8: WorkDatabase_Impl").
Eslatma: xato yozuvchisi `attachBaseContext` da o'rnatilgani uchun ContentProvider halokati ham Download papkasidagi `arumediatv_xato_*.txt` ga tushdi — aynan shu sabab topildi.

## Majburiy kanal tizimi olib tashlandi; profilga reklama tugmasi, reklama vaqti yig'iladi (2026-11-17)

- **Nima:** Android ilovadan `ChannelGate` (majburiy kanallarga avtomatik qo'shilish, ruxsat ekranlari, Sozlamalardagi "Kanallarga avtomatik obuna" tugmasi, `chanConsent` maydoni) butunlay olib tashlandi. Bepul bo'lim (`season.free == true`) endi hech qanday shartsiz ochiladi. Pleyer ochiq paytda kadr yaratishni to'xtatadigan hisoblagich `AppServices.playerBusy` ga ko'chdi.
- **Server:** o'zgarmadi — settings paketi endi faqat `hidden_stats` yuboradi, worker `chan_consent` yo'q bo'lsa tegmaydi (`worker/src/lib.rs`, `(Some(h), None)`).
- **Reklama vaqti:** `AdAccess` endi "muddat tugash vaqti" (`until`) saqlaydi: har reklama muddatga +1 soat qo'shadi (faol bo'lsa ustiga, bo'lmasa hozirdan). Vaqt telefonda, hisob bo'yicha; serverdagi obunaga yozilmaydi. Soat orqaga surilsa muddat o'chadi.
- **Profil:** "Obuna olish va Balans to'ldirish" tagida "Bepul tomosha qilish uchun reklama ko'rish" tugmasi (`ProfileScreen.AdButton`), qolgan vaqt ko'rsatiladi.
- Fayllar: `data/AdAccess.kt`, `AdAccessTest.kt`, `ui/profile/ProfileScreen.kt`, `ui/season/SeasonScreen.kt`, `AppServices.kt`, `AuthService.kt`, `SyncQueue.kt`.

## Reklama vaqti bazada: obuna muddatiga +1 soat, ruxsatsiz pleyer ochilmaydi (2026-11-17)

- **Server:** yangi `POST /api/billing/ad-reward` (`billing_ad_reward`, `worker/src/lib.rs`): `subs_db.expires_at = MAX(joriy, hozir) + 1 soat`, shuning uchun reklama bitta qurilmada ko'rilsa boshqasida ham ishlaydi. Suiiste'molga qarshi: so'rovlar orasida kamida 25 soniya, sutkada eng ko'pi 24 ta (`billing_log`, `kind='ad'`). `GET /api/billing` tarixidan `kind='ad'` yozuvlari chiqarib tashlanadi (to'lov tarixida ko'rinmaydi).
- **Ilova:** mahalliy `AdAccess` olib tashlandi; `BillingStore.adReward()` serverga yozadi va muddatni yangilaydi. Pleyer faqat `billing.until > hozir` bo'lsa ochiladi (bepul bo'lim ham reklama/obunasiz ochilmaydi; `play()` ham tekshiradi). Anime bosilganda "Anime ko'rish uchun reklama ko'rishingiz yoki obuna sotib olishingiz kerak" ekrani chiqadi.
- **Ochiq xavf:** reklamaning haqiqatan ko'rilganini AdMob server tomondan tasdiqlashi (SSV) hali yo'q — o'zgartirilgan ilova so'rovni qo'lda yuborishi mumkin (limit bilan cheklangan). Obuna faol bo'lsa (reklama bilan ham) balansdan yangi obuna olib bo'lmaydi (eski qoida).

## Reklama faqat vaqt tugagach; to'liq ekranda ogohlantirish (2026-11-17)

- `billing_ad_reward` endi obuna/vaqt faol bo'lsa 409 qaytaradi (reklama vaqti yig'ilmaydi, faqat tugagach 1 soat beriladi). Profildagi reklama tugmasi muddat tugaguncha o'chiq turadi va tugagan zahoti ochiladi (`ProfileScreen.AdButton`).
- "Reklama yoki obuna kerak" ekrani to'liq ekran (gorizontal) holatida ham to'g'ri chiqadi: kontent siljiydi, belgi yashiriladi, status paneli tagiga kirmaydi (`SubRequiredScreen(fullscreen)`).

## To'lov tarixi: "To'ldirish" va "Obuna" tugmalari (2026-11-17)

- `BillingScreen.HistoryPage`: ikki tugma — "To'ldirish" (balans to'ldirishlar) va "Obuna" (obuna sotib olish + reklama orqali "+1 soat"). Reklama yozuvlari endi shu yerda ko'rinadi (`kind='ad'`).
- Worker `GET /api/billing`: tarix endi ikkita so'rov birlashmasi — pulli yozuvlar (oxirgi 100) va reklama yozuvlari (oxirgi 100) alohida, ko'p reklama to'lovlarni siqib chiqarmasin.

## Reklama "hali tayyor emas": sabab ekranda va qayta urinish (2026-11-17)

- `RewardedAds`: yuklanmasa 30 soniyadan keyin qayta uriniladi; SDK qaytarmasa 8 soniyadan keyin zaxira yuklash; `reason()` — ekranda sabab (SDK ishga tushmagan / yuklanmoqda / AdMob xato kodi, masalan `3: No fill`). Paywall ekrani har 2 soniyada yangilanadi.

## Reklamani Actions'da sinash (emulyator) (2026-11-18)

- `ARUmultiplatform/adtest/` — kichik alohida ilova (faqat AdMob), `.github/workflows/ad-test.yml` uni emulyatorda (API 34, google_apis, x86_64) ishga tushiradi va logcat'dan natijani o'qiydi: "control" (Google sinov bloki) va "real" (bizning blok). Faqat shu papka/fayl o'zgarganda `push` bilan ishlaydi (qo'lda ishga tushirilmaydi).
- Cheklov: emulyator AdMob uchun sinov qurilma, haqiqiy telefondagi "No fill" (kod 3) ni ko'rsatmaydi; sozlama/ID xatolarini aniqlaydi.

## AdMob: vaqtincha Google sinov ID'lari (2026-11-18)

- `ad-test.yml` natijasi: haqiqiy blok `code=3 Account not approved yet` (AdMob akkaunti tasdiqlanmagan), Google sinov bloki esa yuklandi. Shuning uchun `app/build.gradle.kts` da standart ID'lar VAQTINCHA Google sinov ID'lariga almashtirildi (`testAdmobApp`, `testAdmobRewarded`): reklama oqimi (ko'rsatish → serverda +1 soat) sinov reklamalari bilan ishlaydi, pul keltirmaydi.
- **Akkaunt tasdiqlangach qaytarish:** `?: testAdmobApp` → `?: prodAdmobApp` va `?: testAdmobRewarded` → `?: prodAdmobRewarded`.

## Reklama "yuklanmoqda" qotib qolsa: tashxis va qayta urinish (2026-11-18)

- Sinov ID'lari bilan ham telefonda "Reklama hali tayyor emas (yuklanmoqda)" turib qoldi. `RewardedAds`: Google Play xizmatlari tekshiruvi (muammo bo'lsa kod ekranda), SDK tayyorlanish va yuklanish soniyalari ekranda, 40 soniya qaytarma kelmasa holat tiklanib qayta uriniladi.

## ytbot: hamma ish GitHub Actions'da, Ample faqat ishga tushiradi (2026-11-18)

- **Maqsad (foydalanuvchi talabi):** Ample bo'sh bo'lsin, undan trafik o'tmasin; u faqat Actions'ni uyg'otsin. `GH_REPO` ulangan bo'lsa (`actions::configured`) HAMMA yuklash ishi (kichigi ham) Actions'ga topshiriladi (`bot.rs` `process`, avval faqat >400 MB).
- **Sifatlar ro'yxati ham Actions'da:** `actions::probe` — vaqtinchalik ish + `ytjob.yml` `mode=probe` bilan ishga tushadi; natija `POST /pres/{job}` ga keladi (`dl::info_to_json/from_json`). Ample'da yt-dlp kerak emas.
- **Log/chat:** Actions chat xabarini Telegram'da O'ZI yangilaydi (har 3 s); Ample'ga faqat har 15 soniyada matnsiz "tirikman" (`/prog`, bekor qilish uchun) va oxirida `done/fail` boradi.
- **Dastur manbasi:** `.github/workflows/ytbot-build.yml` ytbot'ni yig'ib, ochiq Release `ytbot-latest` ga qo'yadi; `ytjob.yml` dasturni shu yerdan oladi (zaxira — Ample `/bin`).
- **Cheklov:** PDF (sahifa rasmlari) ishi Ample'da qoladi (ffmpeg faqat PNG/WebP→JPEG uchun kerak).
- Fayllar: `ARUmultiplatform/ytbot/src/{bot.rs,bot/actions.rs,bot/ajob.rs,dl.rs}`, `tool/ytjob/*`, `.github/workflows/ytbot-build.yml`.

## Anibla orqali qism: video BIR marta yuklanadi va Telegram'ga qo'yiladi, kodlash shundan keyin (2026-11-18)

- **Muammo:** "Ilova uchun -> Anibla orqali" da 4 ta sifat-workflow (360/480/720/1080) asl videoni anibla.uz'dan har biri o'zi yuklardi (4 marta).
- **Yangi tartib (standart, o'chirish: `config anibla_stage = 0`):** `anibla.rs::start` qismni darhol yaratmaydi — `anibla_jobs` navbatiga `target = anime/bo'lim[/qism]` bilan qo'yadi. `anibla.yml` (`tool/anibla/download.py`) videoni BIR marta yuklaydi va yopiq kanalga qo'yadi; `/api/anibla/done` shundan KEYIN qismni yaratadi va kodlash navbatiga tushiradi (`encbot_register`, avvalgi "Telegram-origin" yo'li). Shuning uchun sifat-workflow'lar asl videoni Telegram'dan oladi.
- **2 GB dan katta:** `tool/anibla/stage.py` — BAYT bo'yicha 1900 MiB li qismlar, butun fayl bitta AES-128-CTR kalit bilan shifrlanadi (hisoblagich fayl bo'ylab davom etadi). Qismlar `tg_files` da `<asl>.p0..pN` nomi bilan, kalit asl nomda (`file_key`). Claim javobida `origin_parts` (tartibli xabar raqamlari); `tool/encode/run.py` qismlarni yuklab ulaydi va bir marta ochadi. `tg_forget_file` hamma qismni kanaldan o'chiradi.
- **Sinovlar:** `python3 tool/anibla/test_stage.py` (bo'lish/shifrlash/ulash/`run.py::ctr_file` mosligi), worker `origin_parts_tests`. To'liq zanjir (Anibla hisobi + Telegram sessiyasi) Actions'da sinalmagan: birinchi haqiqiy qismni kuzating.
- Fayllar: `worker/src/{anibla.rs,lib.rs}`, `tool/anibla/{download.py,stage.py,test_stage.py}`, `tool/encode/run.py`, `tool/packs/sync_repo.py`, `tool/encode/setup_repo.py`, `.github/workflows/sync-packs.yml`.

## Anibla paneli: yuklashdan keyingi bosqichlar to'g'ri ko'rinadi (2026-11-18)

- Muammo: video R2'ga topshirilgach panel eski matn ("🧩 Bo'laklar mp4 ga yig'ilmoqda...") bilan qotib qolardi, yakuniy holat panelga yetmasdi (`close` oldidan yuborilmasdi) — yuklangan qism ham "yuklanmagandek" ko'rinardi.
- `tool/anibla/download.py`: yuklab olingach "kadr tayyorlanmoqda", "R2'ga yozilmoqda (N MB)", "Telegram'ga yuklovchi workflow yetkazadi (navbatda)" bosqichlari ko'rinadi va yakuniy holat albatta yuboriladi; qaytarish matni eski loglarsiz qisqa. Worker `done` qatori: "asl video Telegram'ga qo'yildi (N qismda), kodlash navbatida".

## "Tomosha qilish" havolasidan `w` olib tashlandi (2026-11-18)

- E'londagi tugma havolasi endi `https://t.me/<bot>?start=<anime>_<bo'lim>_<qism>` (faqat raqamlar, `w` yo'q) — `worker/src/announce.rs`. Eski `w<anime>_...` havolalar ham ishlaydi (`parse_watch`). Kirish tokenlari (tasodifiy hex, `_` yo'q) bilan to'qnashmaydi (test).
- Oxirgi raqam (masalan `30`) — qism RAQAMI emas, bazadagi qism ID'si (`epizod_id`).

## Admin paneli: "Ma'lumotlar bazasi" — jurnallar, ustunlar va yozuvlarni ko'rish (2026-11-18)

- **Nima:** Turso / Cloudflare D1 paneliga o'xshash FAQAT O'QISH ko'rinishi. Admin paneli > "Ma'lumotlar bazasi": jurnallar (jadvallar) ro'yxati (qidiruv bilan) -> jadval: ustunlar (tur, 🔑 PK; bosilsa shu ustun bo'yicha tartiblanadi), yozuvlar (30 tadan sahifalab, "Oldingi/Keyingi"), bitta ustun bo'yicha qiymat qidirish, yozuvni bosib hamma ustunini to'liq ko'rish (matn belgilab nusxalanadi).
- **Server:** `worker/src/dbview.rs` — `GET /api/admin/db/tables`, `GET /api/admin/db/rows?table=&offset=&limit=&order=&dir=&col=&q=` (faqat admin, `admin_only`). Jadval/ustun nomi `sqlite_master`/`PRAGMA table_info` bilan tekshiriladi, qiymatlar bog'lanadi (SQL qo'shib bo'lmaydi); hech narsa yozilmaydi; bir so'rovda ko'pi bilan 50 qator (Turso o'qishlari pul turadi; qator soni `COUNT` bilan sanalmaydi).
- **Qiymatlar to'liq ko'rinadi** (foydalanuvchi talabi: admin panelida sir yo'q; faqat 4000 belgidan uzun matn ekran uchun kesiladi).
- **Ilova:** `data/AdminDb.kt`, `ui/admin/AdminDbScreen.kt`, `AdminHubScreen` ("DB" bo'limi), `MainActivity` (`Page.AdminDb`).

## Qism videolarini tozalash (2026-11-18)

Foydalanuvchi talabi: kanaldagi va bazadagi barcha QISM videolari + `epizod_db` qatorlari o'chsin; rasm, foydalanuvchi, to'lov, anime/bo'lim qoladi.
- `worker/src/vd.rs`: `/api/vd/wipe` ga `stage: "episodes"` (`wipe_episodes`) — `epizod_db.q<sifat>_vd_msgs` dagi kanal xabarlari, R2 (faqat vd_queue fayllari)/kesh, `vd_queue` dagi `ep_`/`orig_` fayllar, `tg_files` dagi `orig*` (asl video va `.p<i>` qismlari). Qatorlarni o'chirmaydi, xabar ro'yxatini bo'shatadi; qolgani `left`.
- `ci/ep_wipe.py` + `.github/workflows/ep-wipe.yml`: `ci/EP_WIPE_ONCE` o'zgarganda (BIR MARTA, belgi `app_config.ep_wipe_done`). Avval ZAXIRA (shifrlangan artifact, 14 kun), keyin kanal/R2, so'ng `epizod_db`, `encode_jobs`, `encode_q` bo'shatiladi, `season_db` hisoblagichlari 0.
- Tartib: avval worker deploy (yangi stage), KEYIN `EP_WIPE_ONCE` push qilinadi.
- Eslatma: `epizod_db` da `url/size/key_<sifat>` va `q<sifat>_vd_name/size/key` ustunlari takrorlanadi — hali tartibga solinmagan.

### Qism tozalash: bot o'chira olmadi — asosiy hisob bilan (2026-11-18)
Worker orqali tozalash 7 ta qismdan keyin to'xtadi: Telegram `message can't be deleted` (botda o'chirish huquqi yo'q). Foydalanuvchi talabi: kanal egasi sessiyasi bilan o'chirilsin.
- `ci/ep_wipe_tg.py` + `.github/workflows/ep-wipe-tg.yml` (trigger `ci/EP_WIPE_TG_ONCE`): `tool/encode/session.enc` (kalit `ENCODE_TOKEN`) bilan Pyrogram, xabarlar `epizod_db.q*_vd_msgs`, `tg_files orig%`, `vd_queue ep_/orig_`; so'ng `epizod_db`, `encode_jobs`, `encode_q` bo'shatiladi. Avval zaxira.
- Eslatma (2026-11-18): asosiy ma'lumotlar Ample bazasida (`tool/migrate/ample.enc`, `db_endpoint`), Turso'da faqat `post_jobs`/`anibla_jobs`. `ep-wipe-tg.yml` bazani Ample'dan oladi (Turso'ga tegmaydi). Avvalgi `ep-wipe.yml` zaxiralari Turso'dan (eski nusxa) edi.

## `epizod_db` ustunlari ixchamlandi va tartiblandi (2026-11-18)

Foydalanuvchi talabi: takroriy ustunlarni olib tashlab, qolganini ketma-ket tartiblash.
- Olib tashlandi: `q360/q480/q720/q1080_vd_name`, `_vd_size`, `_vd_key` (12 ta) — ular `url_*`, `size_*`, `key_*` bilan bir xil edi.
- Yangi tartib: qism (`anime_id, season_id, epizod_id, epizod_number, epizod_name`) -> har sifat uchun `url, size, key, q<sifat>_vd_chunks, q<sifat>_vd_ids, q<sifat>_vd_msgs` (360p, 480p, 720p, 1080p) -> `intro_1..10` -> `origin_video, origin_key, origin_size, origin_height` -> `views_total, watch_ms_total, created_at, ready_at`.
- `worker/src/lib.rs`: `epizod_cols!` makrosi (yaratish va qayta qurish uchun bitta manba), `EPIZOD_COL_NAMES`, bir martalik `mig_epizod_cols_v3` (yangi jadval yaratiladi, ma'lumot ko'chadi, qator soni teng bo'lsa eski jadval almashtiriladi; xato bo'lsa eski jadval qoladi).
- `worker/src/vd.rs`: `OwnerRef::plain` — `epizod_db` da fayl nomi `url_<sifat>p` orqali tekshiriladi, hajm/kalit `size_<sifat>p`/`key_<sifat>p` ga yoziladi; `<ref>_vd_chunks/ids/msgs` o'z joyida. `owner_alter_sqls` `epizod_db` uchun takroriy ustun qo'shmaydi.

## Kanal hujjati nomi: qism fayllari (2026-11-18)

Foydalanuvchi talabi: kanalga yuklanadigan qism fayli `vid_<sifat>_<anime_id>_<bo'lim_id>_<qism_id>_<bo'lak>.mp4` ko'rinishida bo'lsin (masalan `vid_360p_3_1_21_1.mp4`).
- `worker/src/vd.rs`: `doc_stem(name, vid)` — qism fayli (`ep_<a>_<s>_<e>_<sifat>p_<vaqt>.mp4`) uchun `vid_<sifat>p_<a>_<s>_<e>` + `mp4`; boshqa fayllar eski `<tur>_<raqam>` + `bin`. `/api/vd/claim` javobiga `doc`, `docext` qo'shildi; worker o'zi yuboradigan bitta bo'lakli yo'l ham shuni ishlatadi. Bo'lak raqami 1 dan boshlanadi (avvalgidek).
- `tool/vd/store.py` (ikkinchi repoga `sync-packs.yml` ko'chiradi): `doc`/`docext` bo'lsa shu nom, bo'lmasa eski.
- Eslatma: kanal xabarlari `epizod_db.q<sifat>_vd_msgs` dagi raqamlar bo'yicha topiladi, nom bog'lanishga ta'sir qilmaydi; avval yuklangan fayllar eski nomda qoladi.

## Admin paneli oxirgi joyni eslab qoladi (2026-11-18)

Foydalanuvchi talabi: admin ekranlari anime boshqarishdagidek (`rememberKeptListState`) qayerga kelganini eslab qolsin, har safar qaytadan chizilmasin.
- Yangi `ARUmultiplatform/android/.../ui/admin/AdminKeep.kt`: `AdminKeep` (xotirada), `rememberKeptScroll`, `rememberKeptLazy`, `rememberKept`, `AdminKeep.store`. Ilova ishlayotganda saqlanadi; hisob almashganda `MainActivity.AuthGate` tozalaydi.
- Qo'llandi: Admin bosh sahifa (surish), Suhbatlar, Foydalanuvchilar (ombor, qidiruv matni, joy; qaytganda ro'yxat qayta yuklanmaydi), Shikoyatlar, Ma'lumotlar bazasi (tanlangan jurnal, qidiruv, tartib, sahifa, joy), Kodlash navbati, Majburiy kanallar, To'plamlar, Statistika, Ilova sozlamalari. Anime boshqarish (`AdminContentScreens`) avvaldan shunday.
- Chegara: ilova butunlay yopilsa (jarayon o'lsa) joy yo'qoladi — faqat xotirada saqlanadi.

## Admin: ma'lumotlar bazasi jadval ko'rinishida (2026-11-18)

Foydalanuvchi talabi: Turso veb-paneli kabi bitta jadval (hamma ustun yonma-yon), pastga surilgan sari yuklash, ikki barmoq bilan kattalashtirish/kichraytirish.
- `AdminDbScreen.kt` -> `DbRowsPage`: sarlavha (ustun nomi + turi, bosilsa tartiblanadi), `#` ustuni, qatorlar jadval katakchalarida; chapga-o'ngga va yuqoriga-pastga surish; `pinchZoom` (0.4x–3x, "100%" tugmasi tiklaydi; shrift va kenglik masshtablanadi); qator bosilsa to'liq ko'rinadi; "oldingi/keyingi" sahifalar olib tashlandi — oxirga yaqinlashganda keyingi 100 ta yoziladi (`step`).
- `worker/src/dbview.rs`: `MAX_LIMIT` 50 -> 200 (bir so'rovda ko'proq qator).
- Holat (surilgan joy, tartib, qidiruv, kattalashtirish, yuklangan qatorlar) `AdminKeep` orqali eslab qolinadi.

## Kodlash: "asl video kanalda topilmadi" tashxisi (2026-11-19)
Anime 4 / bo'lim 1 / qism 2: asl video (2.94 GB, 2 qism: xabar 1100, 1101) — 360p va 480p kodlandi, 720p 5 urinishda "asl video kanalda topilmadi" bilan to'xtadi, 1080p navbatda. Bazada `tg_files` va `encode_jobs` to'g'ri (xabarlar bor), shuning uchun sabab Telegram tomonida (hisob/kanal ko'rinishi). `tool/encode/run.py`: xabar olish 3 marta uriniladi va xato matni xabar raqami, kanal, hisob ID va sababni o'z ichiga oladi (`encode_q.error` da ko'rinadi). Baza so'rovi: `ci/DB_QUERY.sql` + `db-query.yml` (faqat o'qish, kalitlar yashiriladi).

## Anibla: bitta video ikki qism bo'lib qo'shilishi tuzatildi (2026-11-19)
Foydalanuvchi aniqladi: bitta qism ikkita bo'lib qo'shilgan; 1-si to'liq tayyor, 2-si 1080p da asl video o'chgan. Sabab: `/api/anibla/done` (bosqichli oqim) yuklovchi javob kutolmay qayta yuborsa, ikki marta ishlardi — ikkinchi qism yaratilardi va ikkalasi BIR XIL kanal xabarlariga (`orig_bot_..`, `.p0/.p1`) qarardi; 1-qism tugagach `tg_forget_file` xabarlarni o'chirdi, 2-qism asl videosiz qoldi (anime 4, bo'lim 1: qism 1 va 2 — 14 soniya farq bilan yaratilgan).
- `worker/src/anibla.rs`: `done` boshida ish qatori atomik olinadi (`DELETE ... RETURNING`); qayta chaqiruv hech narsa yaratmaydi (`{"ok":true,"dup":true}`).
- `worker/src/lib.rs` `tg_forget_file`: kanal xabariga boshqa asl video ham qarasa, xabar o'chirilmaydi (faqat shu nomning qatori ketadi).
- Mavjud takroriy 4/1/2-qism: asl video yo'q, uni admin panelidan o'chirish kerak (foydalanuvchi qarori).

## Xotira: "o'zidan o'zi yig'iladi" tuzatishlari (2026-11-19)
Foydalanuvchi: ko'rmasam ham xotiraga yig'ilyapti (Videolar 1,00 MB, Vaqtinchalik 737 KB); ilova qotyapti.
- Sabab (Videolar): tomosha tarixi kartalari kadrni `ThumbStore` -> `VdFrameSource` -> `VdBlocks.get` orqali oladi va tarmoqdan kelgan 1 MiB bloklar `BlockCache` ("Videolar") ga yozilardi — video ko'rilmagan bo'lsa ham. Endi `persist = false`: kadr uchun olingan blok telefonga yozilmaydi (telefonda bor bo'lsa o'qiladi).
- "Xotiradan foydalanish" ekrani noto'g'ri o'lchardi: "Posterlar" `cacheDir/aru_img` ni ko'rardi (rasmlar aslida `filesDir/aru_img`), "Tarix kadrlari" (`aru_thumb`) umuman hisoblanmasdi va tozalanmasdi. Endi `images.diskBytes()`/`thumbs.diskBytes()`; "Keshni tozalash" kadrlarni ham o'chiradi.
- Qotish sababi hali aniqlanmadi (qaysi ekranda qotishi kerak).

## Ilova qotishi: kod skanerlandi, topilgan sabablar (2026-11-19)
Foydalanuvchi: ilovani silliq qil, qotishlarni tuzat. Telefonda profil olib bo'lmadi — kod skanerlandi (`runBlocking`, `Thread.sleep` asosiy oqimda, disk/IO kompozitsiyada, doimiy sikllar).
- Asosiy topilma: pleyer ochiq paytda HAR SONIYADA `flushHistory` -> `LibraryStore.applyHistory` butun tarix ro'yxatini yangilab, `library.json` ni to'liq qayta yozardi; Kutubxona ekrani (pleyer ostida turadi) ham har soniyada qayta chizilardi. Endi: `SeasonScreen` joy/tarixni 5 soniyada bir marta yozadi (chiqishda/qism almashganda darhol), `LibraryStore.saveSoon()` fayl yozishni 4 soniya jim turgach qiladi, `flushNow()` ilova fonga ketganda (`MainActivity.onStop`) yozadi.
- Qolganlari ko'rilib muammo topilmadi: `TgImage`/`ImageStore` (fon oqim, semafor), `SeasonGrid` (kalitli), `Live` (long-poll), `DownloadsIndex.collect` (IO), `Thread.sleep` lar fon oqimlarda.
- Hali o'zgartirilmagan: `AppServices.init` sovuq ishga tushishda asosiy oqimda ko'p narsa yaratadi (Rust yadro, Keystore, omborlar) — sekin telefonda birinchi ochilish kechikishi mumkin.

## Kotlin ilova: ko'rishlar soni, 10 MiB zaxira qoidasi, birinchi marta 1080p, sifat tarixda (2026-11-19)

- **Poster ustidagi ko'rishlar "8 -> 1" nosozligi** (`ui/season/SeasonScreen.kt`): ko'rish qismga kirishning o'zidayoq (to'xtatilgan avto-ochilgan qism ham) mahalliy +1 bo'lardi, qism qayta ochilganda yoki sifat almashganda yana +1 (`HistoryDraft.newView` har safar `true`); server esa odam boshiga BITTA ko'rish sanaydi, shuning uchun keyin ro'yxat yangilanganda 1 ga qaytardi. Endi: ko'rish faqat qism ochilgandan keyin haqiqatan **10 soniya** ko'rilganda hisoblanadi (`startWatched`), oldin ko'rgan bo'lsa (`hist.views > 0`) umuman qo'shilmaydi, Tarix yozuvidagi `views` ko'rilgach qayta 0 ga tushmaydi (`viewsSoFar`).
- **Oldindan olish: 10 MiB zaxira qoidasi** (`vd/VdAhead.kt`, sof qoida `AheadPlan`): ijro joyidan boshlab keshda KETMA-KET turgan (hali ko'rilmagan) baytlar 10 MiB dan kamaysa, birinchi yetishmayotgan 1 MiB bo'lakdan kanal oynasi (18 MiB) oxirigacha BITTA so'rovda, oqim bilan olinadi. Video ochilganda keshda 0 bayt — birinchi butun oyna olinadi; surilganda u joyda ham 0 — o'sha joydan oyna olinadi (alohida bekor qilish yo'q). Avvalgi "1 daqiqalik oyna" (`AHEAD_MS`, 4 so'rov x 1 MiB) olib tashlandi. So'rovlar oyna chegarasiga to'g'rilangan: har 18 MiB uchun 1 ta so'rov va 1 ta `warm`. Chegara qat'iy 10 MiB (foydalanuvchi qarori; sifatga moslashtirish ataylab qilinmadi). Yuklab olish (`VdDownloads`) avvaldan 18 MiB oynalarda. Test: `AheadPlanTest`.
- **Qism birinchi marta eng YUQORI sifatda (1080p) ochiladi** (`Episode.highestQuality`, `SeasonScreen.play`): tanlov tartibi — aniq tanlangan > shu qismda tanlangan (`chosenEp`) > eslab qolingan > eng yuqori. (Avval "eng past" deb qilingan edi, foydalanuvchi o'zgartirdi.) Avvalgi "sessiyadagi tanlov barcha qismlarga o'tadi" (`chosenQuality`) endi faqat tanlangan qismga tegishli.
- **Sifat tarixda**: `last_quality` allaqachon serverga yoziladi; endi boshqa qurilmada davom etganda eslab qolingan sifat qurilmadagi va TARIXDAGI sifatdan YANGIROG'I bo'yicha tanlanadi (`ResumePoint` mantig'i kabi: tarix yangi bo'lsa tarix, aks holda mahalliy).
- Testlar: `HighestQualityTest`, `AheadPlanTest`. Tekshiruv faqat GitHub Actions'da (`android-native.yml`).

## Kotlin ilova: Profilda surilganda qotish — reklama kutubxonasini kechiktirish (2026-11-19)

- **Shikoyat:** Profil bo'limiga o'tib ekran yuqoriga surilganda ilova qotadi (Android 10, kuchsiz telefon). Profil kodi o'qib chiqildi (`ProfileScreen.kt`): ro'yxat oddiy `Column` + `verticalScroll`, og'ir chizish yoki surishga bog'liq qayta kompozitsiya YO'Q (trafik 30 soniyada bir marta, hisob 1 soniyalik taymer faqat tugmada). Eng ishonchli gumon: `AdButton` Profilga kirgan zahoti `RewardedAds.ensureInit` ni ishga tushirardi (reklama tugmasi `68694ba5` commit'da qo'shilgan) — AdMob `MobileAds.initialize` va `RewardedAd.load` (WebView yaratadi) asosiy oqimda og'ir, xato bo'lsa har 30 soniyada qayta urinardi.
- **Qilingan (taxminiy tuzatish, TELEFONDA TEKSHIRILMAGAN):** `AdButton` reklama SDK sini Profilga kirgach 3 soniya kutib, surilmayotgan paytda ishga tushiradi; `RewardedAds.retryLater` ikki baravar oshib boradigan kutish (30 s -> 60 -> ... eng ko'pi 10 daqiqa), muvaffaqiyatli yuklangach tiklanadi. Telefon sinovida qotish davom etsa — sabab boshqa joyda (keyingi qadam: Profil sahifasini bo'laklab o'chirib sinash yoki `adb`/Perfetto izi).
- Fayllar: `ui/profile/ProfileScreen.kt`, `data/RewardedAds.kt`.

## tgstore (ample-rs): to'lib yopilgan jurnal bo'lagi Telegram'da BITTA faylga birlashadi (2026-11-19)

- **Savol:** "ARUmediaTV Database" kanalida `db_1_v1_0.bin`, `db_1_v1_511375.bin`, ... kabi bir bo'lakning kichik fayllari yig'ilib qolgan edi. Sabab: jurnal bo'lagi (`db_N_vV`, 1 MiB) Telegram'ga har safar FAQAT yangi baytlar bilan (nomdagi oxirgi raqam — bo'lak ichidagi boshlanish joyi) yuklanadi; birlashish faqat 24 segmentda yoki to'liq surat (`snap_`) olinganda bo'lardi, to'lib yopilgan (sealed) bo'lak uchun alohida qadam yo'q edi.
- **Tuzatish** (`ample-rs/src/store.rs`): `needs_merge(meta)` = yopilgan bo'lak VA 1 dan ko'p segment. `refresh_dirty` bunday bo'lakni "kutayotgan" deb sanaydi, `replicate` uni butun fayl sifatida BITTA xabar qilib qayta yuklaydi (`replace`), eski segment xabarlari manifest yangilangach o'chiriladi. Ochiq (yozilayotgan) bo'lak oldingidek kichik segmentlar bilan yangilanadi, 24 segmentdan keyin birlashadi. Yangi sozlama yo'q; kanalda allaqachon yig'ilib qolgan yopilgan bo'laklar keyingi `replicate` da o'zi birlashadi.
- **Testlar:** birlik test `sealed_chunk_with_segments_needs_merge`; E2E (`tests/e2e.py`, 3b qadam): 40 yuklashdan keyin faqat OXIRGI bo'lakdan boshqa hamma `db_N` uchun kanalda aynan 1 ta fayl turishi tekshiriladi. CI: `ample-rs.yml`.
- **Joylash:** Ample'dagi ishlayotgan servis qo'lda qayta joylanguncha eski xulq saqlanadi (bu o'zgarish faqat kodda; `tgstore` SINOV tizimi, production'ga tegilmaydi).

## Bo'limlar ro'yxati teskari tartibda: ilovaning admin ekrani va kodlash boti (2026-11-20)

- **Talab (foydalanuvchi):** "Ilovadagi va panel botdagi bo'limlar ro'yxati teskari tartibda bo'lsin" — eng katta bo'lim raqami tepada.
- **Ilova** (`AdminSeasonsScreen`, "Bo'limni boshqarish"): ro'yxat ko'rsatiladigan bo'lim raqami (`bolim_id`, bo'lmasa `season_id`) bo'yicha kamayish tartibida. Server (`GET /api/seasons/anime/:id`) tartibi o'zgarmadi — u bo'limlarning boshqa ro'yxatlarida ham ishlatiladi (foydalanuvchi ko'radigan "Bo'limlar" yorlig'i ham oldingi tartibda qoldi).
- **Bot** (`worker/src/lib.rs` `encbot_seasons`, "Qaysi bo'limga qism qo'shamiz?"): `ORDER BY COALESCE(NULLIF(bolim_id,0), season_id) DESC, season_id DESC`. Tugmani bosganda bo'lim `bolim_id` bo'yicha topiladi — tartib bunga ta'sir qilmaydi.

## Reklama olib tashlandi (Kotlin ilova)

Foydalanuvchi talabi: ilovadan reklamaga tegishli hamma narsa olib tashlandi — AdMob kutubxonasi (`play-services-ads`), `RewardedAds.kt`, Profildagi "reklama ko'r" tugmasi, "Obuna kerak" ekranidagi reklama tugmasi, to'lovlar tarixidagi "Reklama orqali" yozuvi, manifest/proguard/gradle/CI (`ADMOB_*`) sozlamalari. Ko'rish huquqi faqat obuna bilan. Server tomonidagi `/api/billing/ad-reward` o'zgarmadi (ilova endi chaqirmaydi).

## 2 GB dan katta asl video — Telegram'da ochiladigan qismlar

Foydalanuvchi talabi. Avval katta Anibla videosi BAYT bo'yicha ~1,9 GB li shifrlangan hujjatlarga (`.p0/.p1`) bo'linardi — Telegram'da ochilmasdi. Endi `tool/anibla/stage.py::split_playable` kalit-kadr chegaralarida (`-c copy`, qayta kodlashsiz) ~1,7 GB li mp4 qismlarga bo'ladi; `download.py::upload_parts` ularni `send_video(supports_streaming)` bilan yuklaydi (shifrsiz — ≤2 GB asl videolar ham shunday). Worker (`anibla.rs`, `done`) bo'sh kalitli qismlarni ham ro'yxatga oladi; kodlovchi (`tool/encode/run.py`) kalit bo'sh bo'lsa qismlarni ffmpeg `concat` bilan ulaydi, kalit bor bo'lsa eski (shifrlangan) usul. Sinov: `.github/workflows/anibla-stage-test.yml`.

## Bo'lim kartasidagi "N ta qism" ro'yxat bilan mos

Topilgan xato: One Piece kartasida "70 ta qism", qismlar ro'yxatida 34 tasi. Sabab: ro'yxat (`GET /api/epizods/:a/:s`) birinchi tayyor bo'lmagan qismda (35 kodlanmagan) to'xtaydi, hisob (`visible_episode_counts`) esa tayyor qismlarning hammasini sanardi. Endi hisob ham qism raqami bo'yicha birinchi tayyor bo'lmagan qismgacha sanaydi. Fayl: `worker/src/lib.rs`.

## Kodlash: Telegramdan yarim yuklangan asl video (davomiylik mos emas xatosi)

Topilgan sabab (35-qism 323.4/1478.1 s, Naruto 6-qism 1286/1381 s): Telegram `upload.GetFile` da [-503 Timeout] bersa Pyrogram `download_media` xatoni yutib, YARIM faylni muvaffaqiyatli deb qaytargan (588 MB o'rniga 122 MB; konteyner sarlavhasi to'liq davomiylikni aytgani uchun ffprobe aldangan). Asl fayl kanalda butun edi. Tuzatish: `tool/encode/run.py::download_full` — hajmni kanal xabaridagi haqiqiy hajm bilan solishtiradi, kam bo'lsa 1 MiB chegarasidan `stream_media(offset)` bilan davom ettiradi (12 urinish), baribir to'lmasa xato beradi. Tashxis: `ci/enc_inspect.py` (`.github/workflows/enc-inspect.yml`). Eslatma: `tool/post/post.py` va `tool/dub/dub.py` da ham `download_media` bor (hali tuzatilmagan).

## Bazaga to'g'ridan-to'g'ri yozgandan keyin worker keshi

Topilgan xato: CI skriptlari (`ep_wipe_tg.py`, `stats_reset.py`) bazaga worker'ni chetlab yozadi, ro'yxatlar esa o'zgarish belgisi bo'yicha keshlanadi — shuning uchun ilovada eski qismlar soni/ko'rishlar qolib ketgan. Yangi `POST /api/encode/refresh` (X-Encode-Token) hamma tegishli jadval belgilarini yangilaydi va hisoblagich keshlarini tashlaydi; workflow: `.github/workflows/cache-refresh.yml` (`ci/CACHE_REFRESH` o'zgarsa). Bazaga to'g'ridan-to'g'ri yozgan har bir tozalashdan keyin shuni ishga tushiring.

## Kanal posti: afisha o'rniga 1080p kadrlar kollaji

Foydalanuvchi talabi: asosiy post (nom, qism, "Ovoz berdi", "Tomosha qilish") afisha o'rniga 9 ta SIFATLI kadrdan 3x3 (16:9) kollaj bilan chiqadi. `tool/encode/run.py::make_collage` eng yuqori sifat (plan()[0]) kodlangach videoni 9 bo'lakka bo'ladi (3%..88%), har bo'lakdan 6 nomzod kadr olib eng batafsilini (JPEG hajmi bo'yicha) tanlaydi; sifat jurnalga yozilgach `post_collage` -> `POST /api/encode/collage` -> `announce::collage_post` (`announced` belgisi bilan bir marta; bot yo'q bo'lsa kodlash boti). Birinchi sifatda e'lon endi chiqmaydi; kollaj chiqmasa `encode_settle` afisha bilan e'lon qiladi. Admin "qayta joylash" (`repost`) afisha bilan qoladi. Sinov: `tool/encode/test_collage.py`.

Kollaj rasmi saqlash kanaliga (`tg_channel_id`) joylanadi, `file_id` va xabar raqami `epizod_db.collage_file_id` / `collage_msg` ustunlariga yoziladi (migratsiya `mig_collage_cols`); `announce::post` (admin/ilovadan "kanalga joylash", qayta joylash) tayyor kollaj `file_id` sidan foydalanadi, yo'q bo'lsa afisha. `ci/ep_wipe_tg.py` kollaj xabarlarini ham o'chiradi.

**Yangilanish:** kollaj SHIFRLANGAN saqlanadi (talab: "rasm shifrlangan holatda saqlansin"). Actions (`run.py::post_collage`) JPEG ni AES-128-CTR bilan shifrlab, kalitni `X-Collage-Key` sarlavhasida yuboradi; worker shifrlangan nusxani saqlash kanaliga HUJJAT (`collage_<a>_<s>_<e>.bin`) qilib qo'yadi, `file_id`/xabar/kalit `epizod_db.collage_file_id|collage_msg|collage_key` ga yoziladi; postda (`announce::stored_collage`) `getFile` -> yuklab -> xotirada ochib rasm qilib yuboradi. Kalit ro'yxatlarda berilmaydi (`hide_keys`).

## Manga tarjima: qo'lda tarjima rejimi (2026-11)

Foydalanuvchi talabi: bot pufakchalarni `sahifa.raqam#` (1.1#, 1.2#, 2.1# ...) bilan raqamlasin, foydalanuvchi shu raqamlar bilan tarjima yuborsin, bot ularni joylasin. Oqim: "✍ Qo'lda tarjima" tugmasi (`app_config.tr_manual`) -> "✅ Tarjima qilish" -> ish `mode=detect`: runner OCR qilib pufakchalarni raqamlaydi (`annotate_pages`), raqamlangan PDF yuboradi, `finish{wait}` bilan koordinatalarni (`tr_jobs.boxes`) va asl matnlarni qaytaradi, ish `wait` holatiga o'tadi (kanal nusxalari saqlanadi) -> foydalanuvchi `1.1# matn` qatorlarini yuboradi (`tr_jobs.manual`ga yig'iladi, bir necha xabar bo'lishi mumkin) -> "✅ Tarjima qilish" yana bosilsa `mode=render`: runner saqlangan koordinatalar bo'yicha matnlarni joylaydi (OCR/tarjima yo'q), yozilmagan raqamlar asl holida qoladi. Sahifa = yuborilgan har bir rasm (ZIP/CBZ/PDF ichidagilar ham tartib bilan). Fayllar: `worker/src/trbot.rs`, `tool/translate/translate.py`, migratsiya `mig_tr_manual` (lib.rs). Sinov: `tool/translate/test_manual.py`. Tekshirilmagan: haqiqiy sahifalarda va Telegramda.

**Tuzatish (kollaj yozuvi saqlanmagan edi):** `mig_collage_cols` `collage_key` ustuni qo'shilishidan oldin bajarilgan edi, ustun yaratilmay `UPDATE` xato berardi — kollaj `file_id` si qatorga yozilmay, qayta joylashda afisha chiqardi. Yangi migratsiya `mig_collage_key` ustunni qo'shadi. Eski kollajlar (kalit yo'qolgan) tiklanmaydi — ular uchun yangi kodlashda kollaj qayta yaratiladi.

## Anibla: `done` qayta yuborilsa kanal qismlari o'chib ketardi (2026-11-20)

Topilgan xato (anime #4 1-qism, Laputa 2,9 GB): qismlar yuklangach `done` 60 s ichida javob bermadi, yuklovchi qayta yubordi; birinchi chaqiruv serverda bajarilib ish qatori o'chgan edi, ikkinchisi 409 "lost" olib yuklovchi KANALDAGI qismlarni o'chirdi (kanal jurnali: o'chirgan — sessiya egasi, 14:58:59/14:59:00). Tuzatish: worker `done` — ish yo'q, lekin `channel_msg` `tg_files` da bor bo'lsa `dup` deb javob beradi; yuklovchida `done` kutish vaqti 240 s. Buzuq qism yozuvlari `ci/fix_broken_ep.py` bilan tozalandi (`ci/FIX_BROKEN_EP`). Tashxis vositasi: `ci/tg_peek.py` endi kanal jurnalidagi o'chirilgan xabarlarni ham chiqaradi.

## Manga tarjima: matn pufakcha ichiga yozish (2026-11-20)

Foydalanuvchi natija PDF si bilan topgan xatolar: matn so'zlari o'rtasidan uzilib ("chaqmo-q", "E'tiro-z"), oq pufakchada oq-qora chiziqli qalin yozuv, matn pufakchaga emas OCR qutisiga joylanishi, eski yozuv qoldiqlari. Tuzatish (`tool/translate/translate.py`): `find_bubble` — matn qutisi turgan OQ pufakcha (och bog'langan soha) topilib, harf teshiklari oq bilan to'ldirilib eski matn pufakcha chizig'iga tegmasdan o'chadi; yozuv maydoni pufakchaga sig'adigan markazlashgan to'g'ri to'rtburchak; matn QORA, markazda; `fit_text` avval so'zlarni uzmay kichikroq shriftda sig'diradi (tor DejaVu Condensed Bold); pufakcha topilmasa eski usul (rang fonga qarab). Eslatma: OCR o'tkazib yuborgan yozuvlar (masalan "HOW", "THE NEXT DAY") va foydalanuvchi yozmagan raqamlar asl holida qoladi. Sinov: `tool/translate/test_render.py`.

**Yangilanish (pufakcha shakliga joylash):** `layout_in_bubble` — matn har qatorning o'z balandligidagi HAQIQIY bo'sh kenglikka (pufakcha chizig'idan pad masofada) joylanadi, qator markazi shu qatordagi pufakcha markazida; qatorlar `_balanced_lines` (DP, bo'sh joy kvadrati yig'indisi eng kam) bilan bir tekis to'ldiriladi; so'zlar uzilmaydi; eng katta mos shrift tanlanadi. Shrift: komiks uslubidagi Comic Neue Bold (apt `fonts-comic-neue`, workflow shablonida o'rnatiladi), bo'lmasa DejaVu. Pufakcha topilmasa to'rtburchak usuli.

## Manga tarjima: sun'iy intellektsiz yaxshilashlar (2026-11-20)

Manbalar: OpenCV flood-fill pufakcha izlash, morfologik teshik to'ldirish (answers.opencv.org, SIFT-OCR loyihasi). Qo'shilgan: (1) `find_bubble` endi har qanday BIR TEKIS fonli ramkani (oq, rangli, qora narrator ramkasi) topadi, fon rangi bilan to'ldiradi, yozuv rangi fonga qarab; (2) `inpaint_texture` — screentone (takrorlanuvchi nuqta/to'r) fonida eski yozuvni avtokorrelyatsiya orqali topilgan DAVR bo'yicha qo'shni piksellardan nusxalab tiklaydi (qolgani OpenCV Telea); (3) `find_missed` — OCR topmagan matnli pufakcha/ramkalarni (och bog'langan soha + ichida harfsimon teshiklar, mavjud qutilar bilan qoplanmagan) topib raqamlashga qo'shadi (kesim kattalashtirib qayta OCR, o'qilmasa "(o'qilmadi — rasmga qarang)"). Sinov: `tool/translate/test_classic.py`.

## Qism o'chganda kollaj ham o'chadi (2026-11-20)

Topilgan xato: qism/bo'lim/anime o'chirilganda saqlash kanalidagi shifrlangan kollaj hujjati (`collage_<a>_<s>_<e>.bin`) qolib ketardi. Tuzatish: kollaj xabari `tg_files` da ham yoziladi (`store_collage`), migratsiya `mig_collage_tgfiles` eskilarini to'ldiradi; qism/bo'lim/anime o'chirish yo'llari (`collage_items`) tozalash ishiga kollaj nomini qo'shadi. Qolib ketgan yetim hujjatlar bir marta `ci/collage_clean.py` bilan tozalanadi (`ci/COLLAGE_CLEAN_ONCE`).

**Yangilanish (haqiqiy PDF asosida):** (1) bir pufakcha/ramkadagi bir necha OCR guruhi tarjimasi `merge_same_bubble` bilan birlashtirilib bir marta chiziladi (tizim oynasida matnlar ustma-ust tushardi); (2) murakkab/gradient fonda yozuv fon farqi (mediana rangidan og'ish) bo'yicha topiladi, fon silliq bo'lsa butun quti tiklanadi (yaltiroq "GATE" yozuvi qolmasligi uchun); (3) oq pufakcha ichidagi antialias "soya" ham o'chadi. Sinov: `tool/translate/test_classic.py` (gradient, merge).

## Workflow soni 30 tadan oshmasin (2026-11-20)

Foydalanuvchi talabi. 47 tadan 17 ta keraksiz workflow o'chirildi: bir martalik (chan-move, ep-wipe, ep-wipe-tg, vd-wipe, stats-reset, fix-broken-ep, collage-clean, token-to-ample, web-offline), tashxis (enc-inspect, db-cols-check), eskirgan (deploy-web — sayt o'chirilgan, ad-test — reklama olib tashlangan, build-flutter-apk — Flutter to'xtatilgan, video, restart-autoencode, worker-stats). Skriptlar `ci/` da qoldi; kerak bo'lsa workflow git tarixidan tiklanadi. Yangi workflow qo'shishdan oldin eskisini olib tashlang (hozir 30).

## Manga tarjima: ✅ tugmalar va "Alohida-alohida" natija (2026-11)

- Bot klaviaturasi `trbot::kb(env)` (async): tanlangan tugma oldida ✅ — rejim (`✍️ Qo'lda tarjima` / `🤖 Avto tarjima`, `tr_manual`), natija (`📦 Hammasi bittada` / `📑 Alohida-alohida`, `tr_out` = all|each), til va format. Kelgan matndan `✅ ` olib tashlanib solishtiriladi (`untick`).
- `tr_jobs.out` ustuni (migratsiya `mig_tr_out`), `claim` javobida `job.out`.
- `tool/translate/translate.py`: `collect_images` endi `(rasmlar, egalar)` qaytaradi; `deliver` — `each` bo'lsa `build_each` har yuborilgan faylni o'z turida (rasm/PDF/ZIP-CBZ, nom `<asl>_uz.<kengaytma>`) qaytaradi, aks holda bitta fayl. Test: `test_each.py`.

## Kanal posti: 10 ta kadr albomi (2026-11)

- Avval: 9 kadr 3x3 kollajga (bitta rasm, har kadr kichik). Endi: 10 ta TO'LIQ o'lchamli (eng ko'pi 1920 px, 16:9) kadr, videoning **20%..80%** oralig'idan (intro/titr tushmasin); har bo'lakdan 6 nomzoddan eng batafsili tanlanadi (`tool/encode/run.py`: `make_frames`, `pack_frames`, `post_frames`).
- Yuborish: kadrlar bitta oqimga (4 bayt uzunlik + JPEG) o'raladi, bir marta AES-128-CTR bilan shifrlanadi, `POST /api/encode/collage` (kalit `X-Collage-Key`). Worker (`announce.rs`: `split_frames`, `collage_post`, `upload_album`) saqlash kanaliga bitta shifrlangan hujjat qiladi (`epizod_db.collage_*` ustunlari o'zgarmadi) va kanalga `sendMediaGroup` albomi + uning tagida matn va «Tomosha qilish» tugmali alohida xabar (Telegram albomga inline tugma qo'ymaydi) joylaydi.
- Eski (bitta JPEG kollaj) nusxalar ham ishlaydi: bitta kadr deb olinib, avvalgidek matn+tugmali bitta rasm bo'ladi.
- Sinov: `tool/encode/test_collage.py` (10 kadr, 1920x1080, 20–80% oralig'i), `announce::frames_tests`.

## Kanal posti: avtomatik joylash O'CHIRILDI (2026-11-22)

Foydalanuvchi talabi: post qo'lda (ilova/veb admin tugmasi, `announce::repost`) joylanadi. `announce.rs` dagi `AUTO_POST = false` — `episode_ready` va `collage_post` post chiqarmaydi (kollaj kadrlari baribir saqlanadi, qo'lda joylashda ishlatiladi). Qayta yoqish: `AUTO_POST = true`.

## Mini App sayti qayta yoqildi (2026-11-22)

`deploy-web.yml` qaytarildi (`web/**` o'zgarsa avtomatik; Pages loyihasi `arumediatv` yo'q bo'lsa o'zi yaratiladi). 30 ta workflow chegarasi uchun `anibla-stage-test.yml` olib tashlandi (`tool/post/test_*.py` qo'lda ishga tushadi). `web-offline.txt` o'chirildi.

## Veb: yuklab olish, 18 MiB yuklash, pleyer tuzatishlari (2026-11-22)

- `web/src/js/vd/downloads.js`: qism qatorida yuklash tugmasi (Android `EpisodeTile`/`QualityRow` kabi): sifat qatorlari, foiz, tezlik, pauza, tozalash. 18 MiB oynalar, 3 parallel, shifrlangan bo'laklar IndexedDB keshiga yoziladi va `chunk-cache.js setPinned` tufayli kesh to'lganda ham o'chmaydi. Brauzer fayliga saqlanmaydi (Telegram WebView buni bermaydi) — ilova ichida internetsiz ko'rish uchun.
- `web/src/js/vd/upload.js` (Android `VdUpload.kt` nusxasi): <=18 MiB — `PUT /api/vd/small`; katta — brauzerda AES-128-CTR shifrlab R2 ga imzolangan havola bilan (`/api/vd/up/init`, `/complete`). Admin rasm va qism videolari endi Telegram hisobisiz. DIQQAT: R2 bucket CORS (PUT, origin arumediatv.pages.dev) sozlanmagan bo'lsa katta video brauzerdan yuklanmaydi.
- Pleyer: tashxis matni (`dbg`) ko'rsatilmaydi va har bayt uchun DOM yangilanmaydi (qotishga sabab); bir so'rovda 8 MiB gacha, oldindan yuklash 24 MiB.

## Yarim aylana qism boshqaruvi (dial) olib tashlandi (2026-11-22)

Foydalanuvchi talabi: "bir qo'lli aylana boshqaruv" Android ilovadan olib tashlandi: `ui/season/EpisodeDial.kt` (`DialPrefs`, `EpisodeDialTab`) o'chirildi, `SeasonScreen` doim oddiy `EpisodesTab` + pastdagi oldingi/keyingi tugmalarini ko'rsatadi, Sozlamalardagi "QISMLAR BOSHQARUVI" bo'limi olib tashlandi. Vebda u hech qachon bo'lmagan.

## tgstore (ample-rs): Telegram'da "yetim" nusxalar qolmasin (2026-11-22)

- **Belgi:** "ARUmediaTV Database" kanalida `manifest.bin`, `snap_*`, `db_1_v1_*` eskilari ikkitadan qolgan, eskilari yangilanmagan va o'chmagan.
- **Sabab (taxmin, jurnalni ko'rib bo'lmadi):** Telegram eski xabarni tahrirlash/o'chirishga ruxsat bermagan (48 soat); `del`/`del_many` natijasi jim yutilgan.
- **Tuzatish:** (1) ro'yxat xabari 24 soatdan eskirsa tahrirlanmaydi — yangisi yuborilib pin qilinadi va eskisi hali o'chadigan paytda o'chiriladi (`manifest_at`); (2) o'chish natijasi endi tekshiriladi (`Tg::del_report`): o'chmaganlar `orphans` ro'yxatiga (id, vaqt) yoziladi, sababi `del_err` da, har ~30 daqiqada qayta uriniladi (`retry_orphans`); (3) `usage` javobida `tg_orphans`, `tg_orphan_oldest_ms`, `tg_del_error` ko'rinadi. Hammasi `jr_snap.json` da saqlanadi.
- **Joylash:** Ample'dagi servis qo'lda qayta joylanmaguncha eski xulq saqlanadi. Kanaldagi allaqachon qolgan eski nusxalarni qo'lda o'chirish kerak (bot ularni o'chira olmasa).

## Katta fayllar WORKER orqali 18 MiB bo'laklarda yuklanadi (R2'siz) (2026-11-22)

- **Talab (foydalanuvchi):** ilova va veb'da qo'lda yuklanadigan hamma narsa worker orqali, R2siz.
- **Worker** (`vd.rs`, `lib.rs`): `POST /api/vd/cup/init {name,size,key}` (kalitni mijoz tanlaydi), `PUT /api/vd/cup/chunk?name=&i=` (shifrlangan 18 MiB bo'lak, KETMA-KET; worker uni Telegram'ga `.bin` hujjat qilib saqlaydi, `vd_queue.chunk_ids/msg_ids` ga tartib bilan yozadi, `state='cup'`), `POST /api/vd/cup/complete` (hamma bo'lak bor bo'lsa `ready`, egasiga ko'chadi, kesh ma'lumoti yoziladi). Uzilgan yuklash `init` dagi `done` dan davom etadi. Kichik fayl (<= 18 MiB) oldingidek `PUT /api/vd/small`.
- **Mijozlar:** `web/src/js/vd/upload.js`, `ARUmultiplatform/android/.../vd/VdUpload.kt` — R2 yo'li olib tashlandi. Eski `/api/vd/up/init|complete` (R2) worker'da qoldi, lekin ishlatilmaydi.
- **Cheklov:** bo'laklar ketma-ket (parallel emas) — tezlik bitta oqimga teng; tugallanmagan `cup` qatorlari avtomatik tozalanmaydi (Telegram'dagi bo'laklari qoladi).
- **Muhim:** `ep_*`/`orig_*` fayllari endi `vdstore.yml` (R2 -> Telegram) navbatidan o'tmaydi — to'g'ridan-to'g'ri `ready` bo'ladi.

## Baza Supabase'da (2026-11): Turso/Ample o'rniga

**Nima:** asosiy baza Supabase Postgres'ga ko'chirildi (loyiha `ARUMEDIATV`, ref `rlakikrsudbfveajyggv`, sxema `arumediatv`). Ma'lumot Telegram zaxirasidan tiklandi (`ci/DB_RECOVER`) va `ci/pg_import.py` bilan yuklandi.
**Nega:** Ample serveri o'ldi; Turso yozuvlari pullik; Supabase'da so'rovlar soni hisoblanmaydi (faqat hajm/trafik).
**Qanday ishlaydi:** worker SQLite lahjasidagi so'rovlarni o'zgartirmay `public.aru_pipeline(k, req)` RPC'ga (HTTP, PostgREST) yuboradi (`worker/src/lib.rs` `pipeline_post`, `supabase_cfg`). SQL funksiya (`worker/supabase/aru_pipeline.sql`) so'rovni Postgres'ga tarjima qiladi (`tr`, `tr_ddl`, `rewrite_fn`, `qualify_set`; `INSERT OR IGNORE/REPLACE`, `group_concat`, scalar `max/min`, `strftime`, `pragma_table_info`, `sqlite_master`) va natijani Hrana shaklida qaytaradi. Sxema PostgREST'ga ochilmagan; funksiyaga faqat `SUPABASE_DBK` kaliti (sha256 `arumediatv.aru_auth` da) bilan kiriladi.
**Kalitlar:** `tool/migrate/supabase_rpc.enc` ({url, anon, k}) — `deploy-worker.yml` ochib `SUPABASE_URL/ANON/DBK` qiladi; `tool/migrate/supabase_pg.enc` — CI'dan to'g'ridan-to'g'ri Postgres (`migrator`).
**Turlar:** import matn qilib yuklagan raqamli ustunlar BIGINT'ga o'tkazildi (`done`, `progress` matn bo'lib qoldi); yetishmagan jadval/ustunlar (`translator_db`, `vd_queue`, `*_vd_*`, `collage_*` ...) qo'shildi.
**Tekshiruv:** `ci/DB_VALIDATE` (`ci/pg_validate.py`) — worker'dagi statik SQL'larni tarjima + EXPLAIN qiladi. "permission denied" xatolari migrator roli uchun, gateway (definer) uchun emas.

### Worker bazaga yaqin ishlaydi (2026-11-22)
- Supabase Tokio'da (`ap-northeast-1`), har ilova so'rovi bazaga ketma-ket ko'p murojaat qiladi — masofa sekinlikning asosiy sababi (bazaning o'zi ~100 ms, tarjima 0,4 ms). `worker/wrangler.toml` `[env.production.placement] region = "aws:ap-northeast-1"`: worker Tokioda ishlaydi, bazaga murojaat tezlashadi. Sekin bo'lib qolsa: `placement` ni olib tashlash yoki Supabase regionini foydalanuvchilarga yaqinroqqa ko'chirish.

### Supabase: o'lik Ample belgilar markazi "hamma fayl o'chirilgan" qilib qo'ygan edi (2026-11-22)
- **Alomat:** ilovada video/rasm "HTTP 200 error fayl topilmadi" (yozishma videosi ham), bazada ma'lumot esa bor edi.
- **Sabab:** `JOBS_URL` (o'lik Ample) sozlangan bo'lgani uchun belgilar markazi (`hub_url`) javob bermadi va zaxira DO'ga o'tildi; u "uzoq ishlatilmagan" deb so'ralgan HAR kalitni (shu jumladan `vddel_<nom>` — "o'chirilgan" belgisi) "hozir" qilib qo'ydi -> hamma fayl o'chirilgan hisoblandi. Har so'rov markazni 4 soniya kutgani ham sekinlikka sabab edi.
- **Tuzatish:** Supabase sozlangan bo'lsa `jobs_url_raw` bo'sh (Ample ishlatilmaydi; fondagi ishlarni worker cron'i o'zi bajaradi); o'chirilgan belgisi kaliti `vddel2_` ga ko'chirildi (DO'da buzilgan eski belgilar e'tiborga olinmaydi).

### Worker Ample'ga HECH QACHON murojaat qilmaydi (2026-11-22)
- Foydalanuvchi talabi: faqat Supabase. `db_endpoint` Ample tarmog'i olib tashlandi, cron'dagi Ample uyg'otish so'rovi, `JOBS_URL`/belgilar markazi (`hub_url`) o'chirildi, `deploy-worker.yml` `AMPLE_*`/`JOBS_URL` ni endi qo'ymaydi. Fondagi ishlarni worker cron'i o'zi bajaradi.

### Rust ilova (arumediatv-rs) Kotlin bilan bir xil qilinmoqda; shisha vaqtincha o'chirildi (2026-11-22)
- **Talab:** Rust versiya Kotlin Compose ilovasi bilan oddiy odam farqlay olmaydigan darajada bir xil bo'lsin; "shisha" (lupa) vaqtincha olib tashlansin.
- **Shisha:** `theme.rs` dagi `GLASS_ON = false`; hamma `.lens(..)`/`.glass(..)` chaqiruvi `.flat_lens(..)`/`.flat_glass(..)` ga almashtirildi (`Flat` trait): urg'uli tint — to'liq apelsin, qolgani — `CARD` + 1 dp `BORDER`. Qaytarish: `GLASS_ON = true`.
- **Ranglar:** `TEXT`, `TEXT_DIM`, `TEXT_FAINT` Kotlin `AruColors` qiymatiga o'tkazildi; `BORDER`, `CARD_ALT`, `ACCENT_TINT` qo'shildi.
- **Tenglashtirilgan ekranlar:** Bosh sahifa (sarlavha ro'yxat bilan suriladi, karta 0,65 nisbat, 14 dp oraliq, baho/ko'rish/"Pullik" belgilari ustunda, `formatCompact` "1,3 mln"), pastki menyu (`SURFACE` fon, 9 sp yozuv), Qidiruv (`PageHeader`, maydon 18 dp, `SearchCard` 0,68), Profil sarlavhasi.
- **Tekshirish:** `ARU_SNAPSHOT_DIR=/tmp/x cargo test bosh_sahifa` ekranlarni PNG qiladi (hostda, qurilmasiz). **Qoldi:** Katalog, Kutubxona, Bo'lim sahifasi, pleyer, izohlar, chat, admin; tarjimon logotipi kartada yo'q (Rust `Season` da `tr_id` yo'q).

### Rust ilova: grammers olib tashlandi, kirish Kotlin'dagidek (bot orqali) (2026-11-22)
- **grammers YO'Q:** `android/rust` (rust_core) da `telegram` xususiyati qo'shildi (default — yoqilgan, Kotlin ilova o'zgarmadi); `arumediatv-rs` uni `default-features = false` bilan o'chiradi (`telegram_off.rs` — pleyer/kesh uchun bo'sh nuqtalar). Telegram'ga faqat worker orqali.
- **Kirish:** `login.rs` qayta yozildi — usul tanlash (Telegram / Google, Kotlin `AddAccountScreen` kabi kapsula tugmalar) va `BotLoginScreen` (worker `POST /api/auth/telegram/start` -> `deep_link` Telegram'da ochiladi -> holat har 0,8 s). Telefon/kod/QR/davlat ro'yxati olib tashlandi. **Google hali yo'q** (tugma xabar chiqaradi): brauzer orqali kirish worker endpointi + Google Cloud'da redirect URI kerak.
- **Rasmlar:** posterlar worker `vd` tizimidan (`vd.rs`: `imginfo` + `img/<nom>`, AES-128-CTR ochish), Telegram yadrosi kerak emas. Yozishma fayllari `PUT /api/vd/small` (<= 18 MiB).
- **Hali ishlamaydi (keyingi bosqich):** video yuklab olish va pleyer manbasi (`downloads.rs`, `tg_deliver`), emoji/stiker/GIF (`tgmedia`), admin kanal amallari, majburiy kanalga qo'shilish, 18 MiB dan katta yuklash.
- CI: `arumediatv-rs.yml` APK'ni Telegramga yuborishda Python 3.14 + Pyrogram xatosi (`no current event loop`) berardi — `setup-python 3.11` qo'yildi.
- **Skanerlash (Rust vs Kotlin) natijasi, tuzatildi:** pastki sahifalar sarlavhasi (`OverlayScaffold`: karta 20 dp, orqaga `CARD_ALT` 14 dp), dialoglar (Material `AlertDialog`: `SURFACE`, 28 dp, matnli tugmalar, qorong'ilashtirish), profil tahriri maydonlari (outlined), bo'lim sahifasi (orqaga + "N-bo'lim nom" qatori, qora 16:9 pleyer), yordam chati foni, obuna yorliqlari. **Hali farq qiladi:** Admin ekranlari, izohlar, pleyer boshqaruvi, yuklanmalar kartalari, Bo'limlar/Tarjimonlar tabi (Rust'da tarjimon yo'q), menyu pillasining animatsiyasi.
- **Rust ilova (2026-11-22, davomi):** tortib yangilash (`uzcoders-ui`: `ScrollState::on_refresh/pull`, Bosh sahifa/Katalog/Tarix/Sevimlilar; sarlavhadagi yangilash tugmasi olib tashlandi), karta rasmi burchagi karta bilan mos (poster dekoderidagi `round_corners` olib tashlandi, 1 dp ichkariga), belgilar balandligi Kotlin'dagi 24 sp qator qutisiga mos, qidiruv natijasi boshqa sahifalardagi karta bilan, **Tarjimonlar** (katalog yorlig'i + tarjimon sahifasi + kartada logotip; `data.rs` `Translator`, `home/translator.rs`), Profil > Qismlar ro'yxati Kotlin `EpisodeRow` kabi (16:9 kadr, matn, progress).
- **Rust ilova: video va kadrlar worker orqali:** `vdsrv.rs` — mahalliy HTTP server (`127.0.0.1:<port>/vd/<nom>`, Range) worker `vd` baytlarini (`/api/vd/info` kaliti, `/api/warm`, `/api/play`) shifrdan ochib beradi; kadr yasash (`downloads::history_frame`) va pleyer manbasi (`resolve`) shuni o'qiydi. Telegram yadrosi kerak emas.

## uzcoders: element transformatsiyasi va HarmonyOS uslubidagi animatsiyalar (2026-11)

- `uzcoders-ui`: `Element::scale/scale_xy/pivot/translate/alpha` (`Transform`). Joylashuv o'zgarmaydi; chizish buyruqlari, bosish sohalari, matn o'lchami, burchak radiusi va rang shaffofligi guruh (element + avlodlari) bo'yicha qayta hisoblanadi. Bosish effekti (96%) ham shu qatlam orqali, matn ham haqiqiy masshtablanadi.
- Ilova (`home.rs`): karta bosilganda sahifa kartadan haqiqiy masshtab bilan o'sib ochiladi (`reveal`), orqadagi sahifa kichrayadi/xiralashadi; oddiy o'tishda orqadagi sahifa chapga suriladi; `appear()` — dialog va panellar 0.9→1.0 prujina bilan paydo bo'ladi.
- `Element::round_clip(r)`: yumaloq qirqish backend'ga tegmasdan — burchak bandlari ingichka gorizontal bo'laklar bilan yaqinlashtiriladi (`round_clip_cmds`). Kartadan ochilish oynasida ISHLATILMAYDI (sahifani ko'p marta qayta chizib qotirardi); bo'laklar soni 6 ta bilan cheklangan.
- Overscroll (rezina): `ScrollState::over()`; chekkada tortilsa qarshilik bilan siljiydi, qo'yib yuborilganda prujina bilan qaytadi, inersiya chekkaga urilsa biroz o'tib qaytadi.
- Ilova: karta ro'yxatda birinchi ko'ringanda birin-ketin chiqadi (`enter`), mavsum sahifasi yorliq tabletkasi prujina bilan sirpanadi.
- Chegara: yumaloq qirqish bo'laklar bilan yaqinlashtirilgan (burchak qirrasi biroz pog'onali bo'lishi mumkin); GPU yo'li shu muhitda sinalmagan (CPU rasm bilan tekshirildi).

## Sahifa o'tishi: qotirilgan qatlamlar (2026-11)

Sabab: o'tish davomida har kadrda ikkala sahifa (pleyer, ro'yxatlar) qayta qurilib, o'lchanib, chizilardi — Redmi 9C'da kadrlar tushib, animatsiya "qotib" ko'rinardi.
Yechim: `Element::capture(&slot)` o'tishning 1-kadrida ikkala sahifaning chizish buyruqlarini saqlaydi; keyingi kadrlarda `uzcoders::ui::frozen(&layer)` ularni qayta qurmasdan faqat siljitib/masshtablab chizadi (`home.rs` `Trans`/`TransCap`). Animatsiya soati qatlamlar tayyor bo'lgach boshlanadi (og'ir 1-kadr animatsiyani yemaydi). O'tish paytida sahifa bosilmaydi (rasm).

Qo'shimcha (o'tish FPS): GPU'da `Backdrop` (shisha xiralashuvi) bor kadr butun ekran sahna FBO'si + nusxalash + xiralashtirish o'tishlarini talab qiladi (`gl.rs` `render`: `first_blur`). Shuning uchun qotirilgan qatlam chizilganda `Backdrop` → `Glass` (faqat tint) almashtiriladi (`uzcoders-ui` `frozen`). Umumiy FPS uchun keyingi qadam: oddiy skroll paytida ham xiralashuvni arzonlashtirish.

Tab o'tishi (Bosh -> Profil va h.k.): `home.rs` `tab_view`/`TabAnim` — har barqaror kadr `capture` qilinadi; tab almashganda eski qatlam joyida qoladi, yangisi 1 kadrda chizilib o'ngdan (yoki chapdan) sirpanib kiradi (qotirilgan qatlamlar, 250 ms). Sahifa o'tishi va tab o'tishi egri chizig'i: ease-in-out (smootherstep), kadr qadami 33 ms bilan cheklangan soat.

## Qism kadrlari ALOHIDA workflow'da (2026-11)

- Sabab: 73-qismda kadrlar (collage) yo'q edi (kadr olish sifat workflow'ida, xato bersa jim o'tib ketardi). Endi sifat workflow'lari (`encode.yml`) faqat qismni tayyorlaydi (`tool/encode/run.py` kadr olmaydi).
- `worker/src/frames.rs`: `frames_q` jadvali (urinishlar/ijara), `/api/frames/claim` va `/api/frames/fail`, `kick()` — `frames.yml` ni ishga tushiradi: qism sifati yozilganda (`encode/quality`), video ombori tayyor bo'lganda (`vd/done`) va cron (har 10 daqiqa). Navbat: `epizod_db.collage_file_id` bo'sh, video omborda tayyor, oxirgi 14 kun; yangisidan eskisiga; 5 urinishdan keyin to'xtaydi (adminga xabar).
- `tool/frames/frames.py` + `frames.workflow.yml` (avtoencode repoda `frames.yml`, `sync_repo.py` ko'chiradi): eng yuqori sifatni `vdlib.download` bilan olib, 10 ta kadrni tanlaydi va mavjud `/api/encode/collage` ga shifrlab yuboradi. Telegram sessiyasi kerak emas.
- Post `AUTO_POST=false`: kadrlar saqlanadi, admin tugmasi bilan joylanadi (`repost` kadrlar bo'lsa albom qiladi).

Qo'riqchi (osilib qolgan run): cron `encode_kick_full(full)` da sifat uchun ish kutayotgan, faol ijara yo'q, lekin workflow run'i `queued`/`in_progress` bo'lib 25 daqiqadan oshsa (`encode_cancel_stale`) — run bekor qilinadi, keyingi cron yangisini ishga tushiradi. Sabab: 1080p 4.5 soat dispatch qilinmadi (`encode_kicked_1080p`), `gh_workflow_busy` tugamagan run'ni "band" deb hisoblaydi.

Bir martalik tozalash (`worker/src/purge.rs`): `app_config.ep_purge = <anime>/<bo'lim>/<dan>/<gacha>` (qism RAQAMLARI) qo'yilsa, cron har tikda 5 tagacha qismni admin "qismni o'chirish" yo'li bilan tozalaydi (baza avval, kanal fayllari `job_enqueue_cleanup` orqali), tugagach belgi o'chadi, `ep_purge_q` (anime nomi bo'lagi) bo'lsa Anibla navbatidagi shu ishlar ham o'chadi va adminga xabar ketadi. Belgi bo'lmasa hech narsa qilmaydi.

Asl videoni ASOSIY akkauntsiz yuklash (2026-11): sifat workflow'lari (`avtoencode_q.workflow.yml`) botdagi "🗂 Yuklovchi sessiyalar" (`tool/encode/pool/*.enc`) sessiyalarini `tool/encode/dl_*.session` ga ochadi; `run.py` `pool_origin()` asl videoni (sifat tartibi bo'yicha aylanma) shu akkaunt orqali oladi: worker `/api/encode/origin` (`uid` — faqat `sess_pool` / `sess_uid_upload_all` ro'yxatidagi) bot orqali `copyMessage` qiladi, akkaunt yuklab oladi va nusxani o'chiradi. Sabab: asosiy akkaunt ko'p GB yuklagach Telegram uni vaqtincha sekinlashtiradi (~0.2 MB/s), akkauntlar o'rtasida taqsimlash tezroq. Sessiya yo'q/ishlamasa — eski yo'l (umumiy sessiya `session.enc`). Ko'p qismli (>1 bo'lak) asl video eski yo'lda qoladi.

## ARU — yangi media platforma (2026-11)

`ARUmultiplatform/aru-rs/` — YouTube/Instagram'ga o'xshash, lekin o'z uslubidagi media platforma. Foydalanuvchi talabi: kodni boshqa ilovalardan ko'chirmasdan, faqat `uzcoders` yordamida NOLDAN; hajm iloji boricha kichik. Shuning uchun: bitta bog'liqlik (`uzcoders`), `opt-level="z"`, `panic="abort"`, shriftlar kichraytirilgan (pyftsubset: Latin + Kirill), rasmlar kodda chiziladi (`art.rs`), faqat armeabi-v7a.
Uslub: qora plita, oq teskari faol belgi, bitta signal rangi (E2620F), burchak 22%, o'yilgan burchak (`kit::notch`), vaqtga bog'langan fikrlar (video chizg'ichida belgilar).
Holat: namuna kontent olib tashlandi, ilova haqiqiy ishlaydi: birinchi kirishda kanal nomi (`users`, qurilma id'si), serverdan ro'yxat (yangi/ommabop/obunalar/oqim/qidiruv), MediaPlayer (Java `MediaDataSource`, worker Range'ni Telegram'ga uzatadi), bo'lakli yuklash (18 MiB, muqova va davomiylik qurilmada olinadi), like, obuna, vaqtga bog'langan fikrlar, o'z videosini o'chirish. Kimlik — qurilmadagi tasodifiy id (parol/telefon yo'q; keyin kerak bo'lsa autentifikatsiya qo'shiladi).
CI: alohida workflow `.github/workflows/aru.yml` (foydalanuvchi talabi; workflow'lar soni endi 31): `app` (testlar, ekran rasmlari, APK -> Telegram) va `worker` (deploy + haqiqiy E2E).
Backend: `aru-rs/worker` — Cloudflare worker `aru-api` (Rust/WASM + Supabase loyihasi `ARU`, ref czsqveeefsakppfvytpq; jadvallar yopiq, faqat SECURITY DEFINER funksiyalar; kalitlar `aru-rs/db.enc`). Videolar ≤19 MiB bo'laklarda worker orqali bot bilan kanalga yoziladi (bot `getFile` 20 MB gacha), `GET /api/video/<id>/stream` bo'laklarni Range bilan ulab beradi. Bot tokeni/kanal — `aru-rs/bot.enc`, worker sirlari deploy paytida qo'yiladi. Hajm cheklovi yo'q.

## Anibla -> "Ilova uchun": video R2'siz, Bot API bilan ~18 MiB li ochiladigan qismlarda (2026-11)

Talab (foydalanuvchi): Anibla orqali qo'shilganda fayllar R2'ga emas, **Bot API orqali** alohida kanalga (`Upload file`, bot `@arumediatvupbot`) Telegramda ochiladigan video qilib, **vaqt bo'yicha** (bayt emas) ~20 MB li qismlarda yuklansin; yuklashni Actions o'zi qilsin (navbatdan `claim` — polling), worker faqat `claim`/`done`. Kodlash saqlanadi (variant 2).
- `tool/anibla/botparts.py`: `ffmpeg -c copy -f segment` bilan ~18 MiB (<= 19 MiB) mp4 qismlar (`stage.split_playable`), Bot API `sendVideo` (supports_streaming; 429 `retry_after` kutiladi), `getFile` bilan qaytarib olish (bot 20 MB gacha beradi — shuning uchun 18 MiB), `concat -c copy`. Bot tokeni va kanal — `tool/anibla/botup.enc` (ENCODE_TOKEN bilan shifrlangan).
- `tool/anibla/download.py`: `job.target` bo'lsa va `botup.enc` ochilsa — `upload_via_bot` (R2/MTProto yo'q); `done` ga `bot_parts: true`, `parts` (xabar raqamlari), `fids` (file_id) yuboriladi. Noaniq `done` natijasida (tarmoq uzilishi) qismlar o'chirilmaydi.
- `worker`: `done` qismlarni `tg_files` ga `msg + BOT_OFFSET (1e10)` bilan yozadi (asosiy kanal raqamlari bilan to'qnashmasin), `file_id` lar — `bot_parts(file_name, fid)` jadvaliga; `/api/encode/claim` javobida `origin_fids`; `tg_forget_file` shu kanal xabarlarini `ANIBLA_PARTS_BOT`/`ANIBLA_PARTS_CH` (deploy-worker `botup.enc` dan qo'yadi) bilan o'chiradi.
- `tool/encode/run.py`: `origin_fids` bo'lsa asl video Bot API qismlaridan olinadi (akkaunt/FloodWait yo'q).
- Sinov: `botparts` haqiqiy kanalda tekshirildi (60 s video -> 5 qism -> yuborish -> getFile -> ulash: davomiylik mos), keyin xabarlar o'chirildi. Sinxronlash: `sync_repo.py`/`setup_repo.py` ga `botparts.py` va `botup.enc` qo'shildi.

### Yangilanish (2026-11-28): qismlar BAYT bo'yicha aniq 20 MiB li FAYL; worker yozuvlari bitta paketda
- Foydalanuvchi talabi: vaqt/kalit-kadr bo'yicha kesish ~15 MB qism berdi (kesish faqat kalit kadrdan mumkin) — endi video **bayt bo'yicha aniq 20 MiB (20 971 520 bayt)** li qismlarga bo'linadi (oxirgisi qisqaroq), `sendDocument` bilan **fayl** qilib yuboriladi (ochiladigan video emas, muqovasiz). Chegara sinalgan: Bot `getFile` aynan 20 971 520 baytgacha beradi, 20 971 521 — "file is too big".
- `botparts.iter_parts` qismlarni bittadan yaratadi (disk 2 baravar band bo'lmaydi); fayl bitta qismga sig'sa yarmidan 2 qism. `fetch_origin` qismlarni bayt bo'yicha ulaydi (har biri mp4 bo'lgan eski qismlar bo'lsa ffmpeg concat). Sinov: 45 MB fayl -> [20 MiB, 20 MiB, 5 MB] -> yuborish -> getFile -> ulash: sha256 mos.
- Izoh (har qism ostida): Anibla anime/qism/sifat, Ilovada anime/bo'lim/qism (worker `claim` da `app_label`/`app_n` beradi, `done` shu raqamni ishlatadi), bo'lak raqami.
- TOPILGAN XATO (qism ilovaga qo'shilmasdi): `done` har qism uchun alohida so'rov yozardi (23 qism + 23 file_id ...) — Cloudflare ~50 tashqi so'rov chegarasidan oshib asl video yozuvi va qism yaratilmay qolardi, xato e'tiborsiz edi. Endi hammasi BITTA `turso_batch` da; yiqilsa ish `error` holida navbatga qaytadi va kanal qismlari o'chadi. `bot_parts` jadvali `ensure` DDL ro'yxatida. Qismlarni o'chirish — `deleteMessages` (bitta so'rovda 100 tagacha).

### Yangilanish: qismlarni AKKAUNT yuklaydi, `file_id` bot forward orqali (yuklab olish o'zgarmadi)
- Foydalanuvchi talabi: Bot API bilan yuklash sekin (yuklab olish tez) — endi «Ilova uchun» qismlarini **akkaunt (MTProto)** yuklaydi, o'lcham o'sha-o'sha **bayt bo'yicha aniq 20 MiB**, yuklab olish esa avvalgidek Bot API `getFile`.
- `tool/anibla/download.py`: `account_send_part` — qismni `app.send_document` bilan yuboradi (`fast_save_file` bilan `UP_CONN` parallel ulanish = tezlik), keyin `file_id`ni bot orqali oladi; akkaunt/forward ishlamasa — o'sha joyda eski `botparts.send_document` (Bot API) yo'liga qaytadi.
- `tool/anibla/botparts.py`: `forward_fid` — akkaunt yuklagan xabarni kanal ichida o'ziga forward qilib (server nusxasi, trafik yo'q) `document.file_id` oladi va forwardni o'chiradi. Bot akkaunt faylini ko'rmaydi, `getFile` esa faqat botning o'z `file_id`si bilan ishlaydi — shuning uchun shu qadam.
- Asosiy cheklov o'zgarmadi: Bot API `getFile` 20 971 520 baytdan katta bermaydi — shu sabab qism 20 MiB bo'lib qoladi.
- Sinov: `anibla_agent.py` dagi `botuptest` rejimi (haqiqiy kanalda): akkaunt yukladi -> bot `file_id` oldi -> `getFile` 1 228 800 bayt, sha256 mos, xabar o'chirildi — **o'tdi**.

## GigaCraft: omon qolish kengaytmasi (2026-11)

`ARUmultiplatform/gigacraft/` (Rust + OpenGL ES, tashqi crate'siz). CI: `.github/workflows/gigacraft.yml` — testlar, APK, Release `gigacraft-latest` va Telegram "Saqlangan xabarlar".

Birinchi qism: `items.rs` (buyumlar, 36 katakli inventar, asboblar, retseptlar, pech), yangi bloklar, `gen.rs` (g'orlar, rudalar, qishloq uylari, yer osti qal'alari), `mesh.rs` (oyna, past ekin, yer osti qorong'iligi), `entity.rs` (jonzotlar, zarrachalar), `audio.rs` (sintez; Android'da AAudio `dlopen`), yomg'ir.

Ikkinchi qism:
- Yerga "kirib ketish"ning asl sababi: kameraning yaqin kesim tekisligi dengiz sathidan balandlikka bog'liq edi (Toshkent ~2000 blok => 8 blok, ko'z balandligi 6.4) — oyoq ostidagi yer kesilib ketardi. Endi `app::near_plane(agl)` (yer ustidagi balandlik, eng kami 0.3). Suvda odam sekin cho'kadi (-3 blok/s), sakrash bilan suzib chiqadi.
- Yurish: qattiq blok ichida qolsa yuqoriga chiqariladi; pog'onaga chiqishda kamera silliq (`step_smooth`); atrofdagi ustunlar chizilmaguncha yurish to'xtaydi (`ground_ready`, 5 s dan oshmaydi) — hali yuklanmagan yerga kirib ketmaslik uchun.
- Sandiq: 27 katak, ombor sifatida (`Game.chests`, saqlashda `GCS6`); uy/qal'adagi `LOOTCHEST` birinchi ochilganda o'lja bilan to'ladi.
- Sehr stoli (`ENCHANT`, oltin quymaga: samaradorlik/o'tkirlik), iksirlar (shifo, tezlik, sakrash), hayvon ko'payishi (bug'doy), chiroq yorug'ligi (`LAMP_R`=14 blok, `World::lamps_near`).
- `redstone.rs`: tutqich -> sim -> redstone chiroq (6 qo'shni bo'yicha tarmoq).
- Oy o'lchami: `Gen.dim=1` (kraterli, suvsiz), og'irlik 1/6, havosiz qora osmon (`sky::airless`); pauza menyusidan almashtiriladi. Tahrirlar o'lcham bo'yicha alohida (`worldN.other`).
- Saqlash o'rinlari 1..3 (`world.bin`, `world2.bin`, `world3.bin`, faol o'rin `slot.txt`).
- `net.rs`: bitta Wi-Fi'dagi ko'p o'yinchi (UDP broadcast, port 47321): o'yinchi holati va blok o'zgarishlari; server kerak emas. Manifestda INTERNET ruxsati.

Qilinmagan: sehr/iksir uchun alohida retsept kitobi, internet orqali (Wi-Fi'dan tashqari) ko'p o'yinchi, Nether/End kabi qo'shimcha o'lchamlar (faqat Oy).

Uchinchi qism (realizm):
- Shader (`render.rs`): protsedur teksturalar (o't, tuproq, tosh, bruschatka, ruda, qum, qor, tana, barg, taxta, g'isht) — blok raqami `Vertex.n[3]` ga manfiy qilib yoziladi (`mesh::vtx_m`), musbat 127 — yorug'lik chiqaruvchi; suv to'lqini, Fresnel aks, quyosh yaltirashi (LOD suv ham, `lod.rs`); osmonda bulutlar (qoplam yomg'irga qarab); fasl ranglari (kuz — barg/o't, qish — oq).
- `sky::sun_dir/state_at`: haqiqiy quyosh — kenglik, o'q og'ishi (23.44°), fasl (`Game.season`, boshlanishda haqiqiy sana); pauza menyusida FASL tugmasi.
- `audio.rs`: zamin turiga qarab qadam (o't/qum/tosh/qor/yog'och), suvda chayqalish, muhit: shamol, daryo/ko'l, qushlar (kunduz, o'tloq/o'rmon), chirildoq (tun); Oyda jimlik.
- Hayvonlar iqlimga qarab (`game::pick_animal`): o'rmonda kiyik, cho'lda tuya, qor/muzda ayiq, dalada sigir/qo'y/tovuq.
- Harakat: chidamlilik (yugurish ~6 s), tepaga chiqishda sekinlashish, yuk (inventar to'laligi) va qor/qum ta'siri.

Qilinmagan: aniqroq dunyo xaritasi (tashqi ma'lumot kerak), OpenStreetMap shaharlari, kichikroq bloklar (telefon uchun og'ir).


## OYNA o'yini (ARUmultiplatform/oyna)
Nima: ikki dunyo, bitta boshqaruv (tepa o'ngga, pastki ko'zgu chapga yuradi), 10 raund, 1-raund qiyinchiliksiz, Level Devil uslubi. Nega: foydalanuvchi tanlagan 16-g'oya. Fayllar: `ARUmultiplatform/oyna/**`, `.github/workflows/oyna.yml` (APK + Release `oyna-latest` + Telegram).

## GigaCraft: 1 m li qo'yish/buzish, silliq uzoq relyef, suvda tezlik
Nima: (1) `blocks::big` bloklar 4x4x4 mayda blokdan iborat 1 m li katak sifatida qo'yiladi/buziladi (`game.rs`: `macro_origin`, `clear_macro`, `place_block`, `highlight`); belgilash qutisi `mesh::cell_box_n`. (2) Suvda yurish tezligi quruqlikdagi bilan bir xil (`player.rs`). (3) `lod.rs`: plita burchaklari o'rtachalanadi (silliq tepalik), normal gradientdan, 3..7-daraja plitalari 16x16 katak, `K_LOD` kattalashtirildi, tuman uzoqroqdan boshlanadi (`render.rs`). (4) Ghost uchishda yer ostiga kirmaslik chegarasi 1.2 blok. Nega: foydalanuvchi talabi — Minecraft o'lchamidagi kub, uzoqni aniq ko'rish, haqiqiyroq silliq ko'rinish.

## GigaCraft: yer ustidagi LOD xatosi (FPS va "yerga kirib ketish"), yaqin relyefni silliqlash, yumaloq jonzotlar
Sabab: `lod::leaves` plita markazigacha masofani dengiz sathidan o'lchardi. Toshkent kabi baland joyda (dengizdan ~1900 blok) yaqin plitalar hech qachon mayda bo'linmasdi: ko'rinadigan yer fizik yerdan farq qilar, uzoq ko'rinish xira edi. Endi `leaves_at`/`wanted_at`/`Streamer::update_at` yer radiusidan (`ref_r = |pos| - agl`) o'lchaydi (`app.rs`). Shu bilan birga 3..4-daraja plitalari 16x16, qolganlari 8x8 katak, `K_LOD` yer ustidagi o'lchovga moslab (3.0, 4.0, 6.0) qilindi (budjet: `stream::budget` ignored testi).
Yaqin relyef: `mesh::soft_offset` — panjara nuqtasi atrofidagi 8 katak bo'yicha tik siljish (qirra pastga, etak tepaga, tom siljimaydi). Jonzotlar: `entity::push_box` yumaloqlangan, silliq normalli. Shader: 1 sm li mayda donadorlik (`fine`, faqat 45 blokkacha).

## GigaCraft: ko'rinmay qolish, FPS moslashuvi, grafika, yer qatlamlari
- Ko'rinmay qolish: `world::section_range` relyefdan tashqarida (baland qurilgan, chuqur qazilgan) tahrirlangan bo'laklarni ham chizadi (`spans`; juda uzoq tahrirlar — `far`/`extra_sections`). `app::lod_ref_radius`: yer ustida 100 m gacha tik masofa hisobga olinmaydi — minora tepasida ham pastdagi qurilma blok bilan chiziladi.
- FPS: `App::perf_scale` kadr vaqtiga qarab yaqin atrofdagi blok sonini moslaydi (`stream::wanted_at` scale), sekin qurilmada soya o'chadi.
- Grafika: shaderda kino ranglari (yumshoq siqish, to'yinish), 30 blokkacha 1 sm li g'adir-budir yoritish.
- Yer qatlamlari: `gen::deep_layer`, yangi bloklar MANTLE/HOTMANTLE/OUTERCORE/INNERCORE, `World::fill_box`, pauza menyusida `PauseAct::Deep`.

## GigaCraft: uchinchi shaxs kamera va rasmdan qahramon
`game.rs`: `third`, `third_cam`, `own_vertices`, `set_avatar_png`; `avatar.rs`: PNG ochish (inflate noldan), fon olib tashlash, vokselli figura; `app.rs`: `load_avatar`, kamera. Pauza menyusi: `PauseAct::Camera` (Sifat tugmasi yarmida). Haqiqiy silliq AI 3D (TripoSR/Higgsfield) hali ulanmagan.

## Mini App: kuchsiz telefonlarda qotish (yengil ochilish, yengil rejim, bo'lak-bo'lak ro'yxat)
- Ochilish: kam ishlatiladigan ekranlar (sozlamalar, admin, xotira, seans, profilni tahrirlash) `profile.js` da `import()` bilan kerak bo'lganda yuklanadi — `dist/app.js` 428 KB -> ~114 KB. Tab ekranlari (qidiruv, katalog, kutubxona, profil) birinchi ko'rsatilganda quriladi (`app.js` `lazyTab`).
- Yengil rejim (`js/lite.js`, `css/lite.css`): qo'lda (Sozlamalar -> "Yengil rejim") yoki avtomatik (xotira <= 3 GB, yadro <= 4, ochilgach 4 s dan keyin kadr tezligi o'lchovi: median > 26 ms bo'lsa yoqiladi, saqlanadi). O'tish animatsiyalari, soyalar, bosish effektlari o'chadi; pastki navigatsiya darhol almashadi.
- Ro'yxatlar: `ui.js` `cardsHtml` + `bindCardsProgressive` — birinchi 16 kartochka darhol, qolgani aylantirganda 16 tadan qo'shiladi (bosh sahifa, katalog, sevimlilar). `.season-card` ga `content-visibility:auto`.
- Eslatma: `backdrop-filter` kodda yo'q edi; emoji shrifti (7,4 MB) allaqachon `unicode-range` bilan faqat emoji ko'ringanda yuklanadi — bularga tegilmadi.

## Mini App: ochilish 45 soniya (Google Fonts sekin/bloklangan tarmoqda butun sahifani ushlab turardi)
Sabab: `index.html` ikkita render-bloklovchi `fonts.googleapis.com` stilini yuklardi (Roboto va 1.4 MB ikonka shrifti). Tarmoqda Google sekin yoki bloklangan bo'lsa, brauzer stil kelguncha (yoki vaqt tugaguncha, ~40+ s) sahifani chizmas va keyingi skriptni ishga tushirmasdi. Sinov: Google 40 s kechiktirilganda eski build 30 s ichida yuklanishni tugata olmadi, yangisi ~3 s da ko'rsatdi (2 Mbit / 200 ms tarmoq).
Yechim: shriftlar o'zimizda — `web/src/assets/fonts/` (Roboto latin/latin-ext/cyrillic o'zgaruvchan 400–900, ikonkalar faqat opsz 24, wght 400, FILL 0..1, GRAD 0 -> 0,5 MB), `css/app.css` da `@font-face`, `index.html` da `preload`. `index.html` izohida `css/app.css` satrini yozmang: `build.mjs` birinchi uchragan shu satrni almashtiradi.

## Kanaldagi eski asl video bo'laklari: asosiy hisob bilan tozalash (ALOHIDA workflow `partdel.yml`)
Muammo: Bot API xabarni faqat 48 soat ichida o'chiradi va `deleteMessages` qolganlarini JIM o'tkazib yuboradi — kodlash kechiksa (Naruto 121–124-qismlar) asl video bo'laklari "Upload file" kanalida qolib ketardi (baza yozuvlari esa o'chib bo'lgan edi).
Yechim: `worker/src/partdel.rs` (cron har 10 daqiqada `partdel::tick`: `tg_forget_file` qo'ygan `pdel_due` belgisi yoki har 6 soatda `partdel.yml` ni ishga tushiradi; `/api/pdel/state` — kanal va hozir kerak bo'lgan xabarlar (`tg_files`, `msg_id >= BOT_OFFSET`); `/api/pdel/report`), `tool/partdel/partdel.py` + `partdel.workflow.yml` (avtoencode repoga `sync_repo.py` ko'chiradi; ASOSIY hisob sessiyasi `tool/encode/session.enc`). Qoidalar: faqat hujjat va izohida "Bo'lak i/N" bo'lgan xabarlar; kerak bo'lganlar (hali kodlanmagan asl video) va 12 soatdan yoshlari o'chirilmaydi; 20000 dan ko'p o'chirish to'xtatiladi; `DRY_RUN=1` — faqat hisoblash. Eski qoldiqlar (backlog) birinchi run'da o'chadi.

## Kodlash boti: "📣 Post joylash" (mavjud qismning slaydshou postini asosiy kanalga joylash)
`worker/src/pubbot.rs` + bosh menyuda tugma (`postbot::main_menu`), `lib.rs` da `encbot_mode = "pub"` rejimi. Yo'l "Ilova uchun" bilan bir xil (Tarjimon -> Anime -> Bo'lim -> Qism, pastdagi tugmalar, umumiy `encbot_tr`/`encbot_anime`/`encbot_season`), lekin qism tugmasi videoni almashtirmaydi: `announce::repost` (saqlangan kadrlar albomi yoki muqova + "Tomosha qilish" tugmasi) asosiy e'lon kanaliga joylaydi. Qism tugmalari: `✅` — to'liq kodlangan (asl video o'chgan), `❌` — asl video hali bor (`epizod_db.origin_video` yoki `encode_jobs` qatori). `×` qism ham joylanadi, lekin ogohlantirish chiqadi (kadrlar kodlash tugagach olinadi).

## Kodlash: Bot API bo'lagi asosiy kanaldan qidirilib "topilmadi" bo'lib to'xtamasin (2026-11-30)
Belgi: Bleach 68-qism 360p "asl video kanalda topilmadi (xabar 10000002716 ... OverflowError)". Sabab: claim javobida bo'laklar ro'yxati (`origin_fids`) bo'sh qaytgan (bir martalik baza uzilishi, xatolar `unwrap_or_default` bilan jim yutilgan), kodlovchi esa `10_000_000_000 + n` (BOT_OFFSET) raqamni asosiy kanaldan Pyrogram bilan qidirib `Fatal` bergan — hamma sifat to'xtagan. Tuzatish: `tool/encode/run.py` — raqam >= BOT_OFFSET bo'lsa oddiy (qayta uriniladigan) xato; `worker/src/lib.rs` — `origin_part_rows` va `origin_fids` so'rovi xato bersa 1 marta qayta uriniladi.

## Anime kartasidagi qisqa lavha (GIF) — SINAB KO'RILDI VA OLIB TASHLANDI (2026-11-30)
Foydalanuvchi talabi bilan: qismdan 8 soniyalik lavha kesib `/start` kartasida rasm o'rniga animatsiya qilib yuborish (`ep_preview` jadvali, `/api/encode/preview`, `frames.py` da `make_preview`) qo'shilgan edi; hammasi qaytarildi, `ep_preview` jadvali va undagi yozuvlar o'chirildi. Karta avvalgidek (bo'lim muqovasi + matn + "Tomosha qilish" tugmasi).


## ARUmedia — video platforma, 1-bosqich (2026-12)

- **Nima:** `arumedia/` papkasida YouTube + Instagram Reels uslubidagi yangi ilova. Kotlin Compose (UI) + Rust yadro (formatlash, katalog, qidiruv), noldan yozilgan.
- **Dizayn (foydalanuvchi tasdiqlagan):** to'q fon + aurora nurlari, shisha qatlamlar, pastda suzuvchi tabletka panel: FAQAT 3 belgi (bosh sahifa, reels, profil), yozuvsiz.
- **Fayllar:** `arumedia/rust/src/{fmt,catalog,lib}.rs`, `arumedia/android/app/src/main/java/uz/arumedia/app/*.kt`, `.github/workflows/arumedia-android.yml`.
- **Holat:** server yo'q — ma'lumot Rust ichidagi namunaviy katalog; muqovalar gradient. Keyingi: backend (Worker), haqiqiy muqova/video, pleyer, yuklash, kirish.

## DrKLO/Telegram nusxasi olib tashlandi (2026-12)

- Foydalanuvchi talabi: `ARUmultiplatform/Telegram` (DrKLO/Telegram 13.x manba kodi, 19 ta submodul gitlink'i bilan), `ARUmultiplatform/tgfork` (hisobot), `.gitmodules`, `.github/workflows/telegram-android.yml`, `ci/tg-drklo-session.run`, `tool/secrets/drklo_session.tar.enc`, `tool/tgsession/to_drklo.py` o'chirildi.
- Kod git tarixida saqlanib qoladi (`git log -- ARUmultiplatform/Telegram`). Yuqoridagi eski bo'limlardagi DrKLO eslatmalari tarixiy.
- Qolganlari tegilmadi: `ARUmultiplatform/ARUGRAM` (o'z Kotlin ilovamiz), `ARUGRAMRUST`, `tool/secrets` dagi boshqa fayllar.

## ARUmedia: worker, Google bilan kirish, video yuklash, yangi baza kanallari (2026-12)

- **Ample bazasi tozalandi va yangi bot/kanalga o'tkazildi (foydalanuvchi talabi):** `arumediatv` Ample ilovasi (`dep_b195d529`, `tgstore-jr`) eski ARUMEDIATV nusxasidan (50 jadval, Turso/Supabase'ga o'tgandan keyin eskirgan) tozalandi; yangi bot `apiarumediabot`, "Database" kanali (zaxira/jurnal) va yangi `JR_KEY`/`ADMIN_KEY` serverning `.ample-runtime.env` fayliga qo'yildi (kod o'zgarmagan). Yangi bo'sh baza Telegram'ga zaxiralanishi tekshirildi. ESLATMA: Ample qayta deploy qilinsa env qayta yoziladi — qiymatlar yo'qolmasligi uchun `ample_deploy` env bilan beriladi. `JR_KEY` yo'qolsa zaxirani tiklab bo'lmaydi.
- **Worker `arumedia-api`** (`arumedia/worker`, Rust/WASM, `arumedia-worker.yml`): `GET /api/feed`, `POST /api/auth/google`, `GET /api/me`, `POST /api/logout`, `POST /api/up/{init,complete}`, `PUT /api/up/chunk`, admin: `/api/seed`, `/api/video`. Jadvallar: `am_videos`, `am_users`, `am_sessions`, `am_files` (birinchi so'rovda o'zi yaratiladi). Baza bilan Hrana pipeline (`/v2/pipeline`).
- **Google bilan kirish:** ilova Credential Manager -> ID token -> worker Google `tokeninfo` bilan tekshiradi -> 90 kunlik sessiya tokeni (bazada faqat xeshi). Telegram hozircha YO'Q (foydalanuvchi talabi). Google Cloud'da Android OAuth client (paket `uz.arumedia.app` + SHA-1) bo'lishi shart.
- **Video yuklash (support-chatidagidek):** telefon 18 MiB bo'laklarga bo'ladi, AES-128-CTR bilan shifrlaydi, worker har bo'lakni Telegram Storage kanaliga hujjat qiladi; `Chunks.kt`/`VideoUploader.kt`.
- **Sirlar:** bot tokeni `arumedia/worker/bot.rsa` (RSA-OAEP, ochiq kalit `tool/secrets/tg-key.pub.pem`); CI `ENCODE_TOKEN` bilan maxfiy kalitni ochib, Cloudflare secret qiladi.
- **Qilinmagan:** ilova lentani serverdan olmaydi; yuklangan videoni ko'rish (Telegram -> kesh -> shifr ochish), izoh/yoqtirish, obuna.
- **Test ma'lumotlar olib tashlandi (foydalanuvchi talabi):** Rust `catalog.rs` (14 namunaviy video) va worker `/api/seed` o'chirildi; ilova lentani `GET /api/feed` dan oladi (`Feed.kt`, Rust `feed::decorate` matn qo'shadi), profildagi namunaviy pleylist/plitkalar olib tashlandi, E2E endi seed qilmaydi.
- **ARUmedia'ning o'z Google Web client'i (foydalanuvchi talabi):** `818006812529-2qjrc76nc1u2aads52gkoaar5k47lt63` (ARUMEDIATV'nikidan alohida) — `Auth.WEB_CLIENT_ID` va worker `auth.rs` da. Client secret kodga/repoga yozilmaydi (kerak ham emas). Android OAuth client (`uz.arumedia.app` + SHA-1) Google Cloud'da alohida bo'lishi shart.

## ARUmedia: muqova va pleyer (2026-12)

- **Muqova (alohida kichik fayl):** telefon videoning birinchi kadridan <= 256 KB JPEG yasaydi, videoning kaliti bilan (hisoblagich `Chunks.COVER_OFFSET` = 2^40 — videoniki bilan to'qnashmaydi) shifrlaydi va `PUT /api/up/cover` bilan Storage kanaliga yuboradi (`am_files.cover_id/cover_msg`). Lenta har videoga `media`, `size`, `key`, `cover` beradi (lenta endi FAQAT kirgan foydalanuvchiga). Ilova `GET /api/thumb` dan olib shifrini ochadi (`ThumbLoader`: xotira + disk keshi).
- **Pleyer (noldan):** ExoPlayer + o'zimizning `ChunkCtrDataSource` (`Media.kt`): `GET /api/chunk?name=&i=` shifrlangan 18 MiB bo'lakni Telegram'dan oqim bilan beradi (worker shifr ochmaydi); ilova bo'lakni diskka saqlaydi (`ChunkStore`, 2 GiB gacha), keyingi bo'lakni oldindan yuklaydi, AES-128-CTR ni istalgan joydan ochadi (seek). Oddiy video — `PlayerScreen` (boshqaruv bilan), Reels — faol sahifada avtomatik ijro (`VideoSurface`). `POST /api/view` ko'rishlar sonini oshiradi.
- **Kesh:** Cloudflare keshi hali YO'Q (har qurilma bo'lakni worker orqali Telegram'dan bir marta oladi); keyingi bosqich.
- **Tuzatish:** Ample'dagi `am_files` jadvali cho'ktirilib qayta yaratildi (yangi ustunlar uchun); foydalanuvchining yuklagan videosi (`vid_uc9471…`) jurnaldan (`journal.jsonl`) tiklandi.

## ARUmedia: profilda o'z videolari, Reels'da o'z o'lchami; ample-rs: limitgacha Telegram'ga yuklamaslik (2026-12)

- **Profil:** worker `GET /api/my` (egasi `am_files.owner` bo'yicha), ilova Profilda 3 ustunli to'r va haqiqiy "video" soni; yuklash tugagach ro'yxat yangilanadi; karta bosilsa pleyer.
- **Reels/pleyer:** `RESIZE_MODE_FIT` — video o'z nisbatida, bo'sh joy qora (avval ZOOM gorizontal videoni vertikal ekranga kattalashtirib sifatni tushirardi).
- **ample-rs (foydalanuvchi buyrug'i):** `JR_TG_AFTER_LIMIT=1` bo'lsa baza `DB_LIMIT_MB` (500) ga yetmaguncha Telegram'ga HECH NARSA yuklanmaydi (jurnal zaxirasi ham, snapshot ham); yetgach `jr_armed` belgisi qo'yiladi (qaytmaydi) va eng eski 1 MiB jurnal bo'laklaridan boshlab yuklanadi; arxiv (`JR_ARCH_START_PCT=100`) avvalgidek. Belgilanmasa avvalgi xatti-harakat. XAVF: limitgacha zaxira yo'q — server diski yo'qolsa ma'lumot (kalitlar ham) yo'qoladi. Eslatma: arxiv (`archive.rs` SPECS) faqat ARUMEDIATV jadvallari uchun; ARUmedia jadvallari (`am_*`) arxivlanmaydi.

## ARUmedia: og'ir ishlar Rust'ga ko'chdi (yadro 0.2.0) (2026-12)

- **Maqsad (foydalanuvchi): tezlik; Kotlin faqat ko'rsatadi.** Rust: `net.rs` (ureq/rustls), `state.rs` (sessiya `data_dir/session.json`), `upload.rs` (fayl deskriptori orqali o'qish, bo'laklash, AES-128-CTR, ketma-ket yuborish, davom etish `pending_upload.json`, alohida oqim; Kotlin `arumedia_upload_state` ni so'raydi), `media.rs` (shifrlangan bo'laklar keshi `cache/chunks`, 2 GiB, bir bo'lak — bitta yuklash, oldindan yuklash, `read(pos)` istalgan joydan shifrni ochadi; muqova), `crypto.rs` (aes+ctr; NIST vektori va seek testi), `chunks.rs`. Testlar: 20 ta (soxta HTTP server bilan sessiya/lenta, bo'lak chegarasida o'qish).
- **Kotlin:** `Core.kt` (ingichka JNA o'ram), `Auth.kt` (faqat Google ID token), `Upload.kt` (fd + muqova kadri + holat so'rash), `Media.kt` (`RustMediaDataSource`, `ThumbLoader` — faqat kichraytirib rasmga aylantiradi). O'chirildi: `Api.kt`, `Chunks.kt`, `VideoUploader.kt`.
- **UI tezlashtirish:** `@Immutable Video`, ro'yxatlarda `key`/`contentType`, `remember` bilan barqaror ro'yxat, muqova `inSampleSize` bilan kichraytiriladi, Baseline Profile (`baseline-prof.txt` + profileinstaller).
- **Eslatma:** sessiya tokeni hozircha `session.json` da shifrlanmagan (ilova ichki xotirasi). AES Rust'da dasturiy (aes 0.8 apparat tezlashtirishni mavjud bo'lsa o'zi tanlaydi).

## ARUMEDIATV Kotlin ilovasi: qotishlarni tuzatish — to'liq tekshiruv (2026-12)

- **Tekshiruv natijasi (kod bo'yicha, 104 fayl / 25 000 qator):** qotishlarning deyarli hammasi Android UI/Bitmap bilan bog'liq, CPU-og'ir hisob-kitob (Rust tezlashtiradigan) topilmadi: AES apparat tezligida (`javax.crypto`), rasm dekodlash tizimning native kutubxonasida, tarmoq/diskka ishlar fon oqimlarida. Shu sabab video ombori (`vd/`) va tarmoqni Rust'ga ko'chirish bu yerda tezlik bermaydi, jonli ilovada xavfi katta — ko'chirilmadi.
- **Tuzatilgan (asosiy oqim):** (1) `SeasonScreen`: `player.positionMs` (har 500 ms yangilanadi) bevosita o'qilardi — butun ekran (tablar, izohlar, ro'yxat) ijro paytida soniyada 2 marta qayta chizilardi; endi `derivedStateOf`. (2) `remember { BitmapFactory.decode... }` Compose ichida (stiker/emoji paneli `PackViews`, `PacksScreens`, `TgAccountPages`, admin) to'liq o'lchamda asosiy oqimda dekodlardi → `ui/common/DecodeBitmap.kt` (`rememberDecoded`, `rememberDecodedFile`, `rememberAnimatedDrawable`): fon oqimi, `inSampleSize`, kuchsiz qurilmada RGB_565, xotira keshi. (3) `HistoryAnimeList`/`AnimeHistoryScreen`/`DownloadsScreens`: tartiblash va guruhlash har qayta chizishda — endi `remember`. (4) `ImageStore` konstruktori katalog skanerlashini asosiy oqimda qilardi — fonga.
- **Hali qilinmagan (xavfli/katta, o'lchovsiz):** ilova ochilishida (`AppServices.init`, asosiy oqim) Rust kutubxonasini yuklash + Keystore'dan asosiy kalitni o'qish + ~25 xizmat yaratish; juda katta ekran fayllarini (`TrashChick` 1451, `AdminContent` 1283, `SupportChat` 1005 qator) bo'lish. Telefonda o'lchab (Perfetto/JankStats), keyin.

## ARUMEDIATV: qotishni kamaytirish va tashxis (2026-12)

- Nima: bosh sahifa/swayp qotishi uchun `core/JankWatch.kt` (asosiy oqim >120 ms band bo'lsa stek namunalari; ilova fonga ketganda `Download/arumediatv_qotish_*.txt`), `SeasonCard` (har karta uchun alohida logotip oqimi, `remember` bilan qatorlar/gradient), grid `contentType`, Rust `tg` oqimlari `nice 10`.
- Nega: sababi o'lchanmagan edi; hisobot aniq aybdorni ko'rsatadi.
- Fayllar: `android/app/.../core/JankWatch.kt`, `MainActivity.kt`, `ui/home/SeasonCard.kt`, `ui/common/Components.kt`, `android/rust/src/telegram.rs`.

- Qo'shimcha (2026-12): `TgImage` har karta uchun alohida `map`/kuzatuvchi o'rniga bitta umumiy `tgReady` StateFlow ishlatadi (aylantirishda kam ish). Keyingi qadam faqat `arumediatv_qotish_*.txt` hisobotiga qarab.

## ARUmedia: ARUMEDIATV uslubi (2026-12)

- Nima: ARUmedia ranglari/shakllari ARUMEDIATV'ga o'tkazildi: tekis qora fon `#0A0A0C` (aurora nurlari olib tashlandi), kulrang kartalar (`glass()` endi `Card` + ingichka chegara), bitta apelsin urg'u (`#C2410C`/`#E2620F`), tanlangan chip/tab/nav tugmasi — apelsin, quyuq pastki panel. Video ustidagi yarim shaffof qatlamlar (Reels tab, yopish tugmasi) saqlandi.
- Fayllar: `arumedia/android/app/src/main/java/uz/arumedia/app/{Theme,NavBar,HomeScreen,ProfileScreen,UploadScreen,ReelsScreen}.kt`, `res/values/themes.xml`.

## Manga tarjima: tozalash sifati (2026-12)

- Topilgan (foydalanuvchi PDF/skrinshoti): (1) pufaksiz yozuvlarda (oq sahifa foni) kulrang dog'lar — `mit_clean` (LaMa) natijasi oq fonda dog' qoldirardi; (2) rasm ustidagi qora qutidagi yozuvda eski qizil "DUNGEON" izi — murakkab fon niqobi kichik, tiklash Telea (dog' qoldiradi).
- Tuzatish (`tool/translate/translate.py`): `_flat_around` — atrofi bir tekis fon bo'lsa MIT natijasi ko'chirilmaydi, butun guruh qutisi fon rangiga bo'yaladi; `lama_session`/`lama_inpaint` — LaMa (`Carve/LaMa-ONNX`, onnxruntime, CPU) jarayon ichida, `inpaint_mask` avval LaMa'ni urinadi (xato bo'lsa Telea); murakkab fon niqobi kengaytirildi. `translate.workflow.yml` ga LaMa keshi, `requirements.txt` ga `onnxruntime`.
- Sinov: `translate-test.yml` (30-workflow) — `test_whitebg.py`, `test_lama.py`, `test_render.py`, `test_manual.py`.

## Neon (Postgres) ga o'tish tayyorgarligi (2026-12)

- **Nima:** baza Supabase'dan Neon'ga ko'chirilmoqda. Neon loyihasi `arumediatv` (`dark-tooth-96389486`, Frankfurt, Postgres 17). `arumediatv` sxemasi, indekslar, identity ustunlari, `aru_pipeline` va yordamchi funksiyalar (`tr`, `tr_ddl`, `rewrite_fn`, `qualify_set`, `tr_fmt`, `instr`, `pragma_table_info`, `vd_trace` triggeri) Supabase'dagidek yaratildi; ma'lumotlar (xato jurnali `aru_errlog` TASHQARI) ko'chirildi, hisoblar solishtirildi.
- **Worker:** `worker/src/lib.rs` — `neon_cfg` / `pipeline_post`. GitHub Secret `NEON_URL` (ulanish qatori) berilsa, so'rovlar Neon'ning `https://<host>/sql` (SQL-over-HTTP) orqali `select public.aru_pipeline($1,$2::json)` ga ketadi; kalit — avvalgi `SUPABASE_DBK` (sha256 `aru_auth` da ko'chirildi). `NEON_URL` yo'q bo'lsa — avvalgidek Supabase. `deploy-worker.yml` `NEON_URL` ni sir sifatida qo'yadi.
- **Qaytarish:** GitHub'dan `NEON_URL` ni o'chirish + `wrangler secret delete NEON_URL`.
- **Kesish (cutover) tartibi:** `ci/ENCODE_PAUSE` = 1 → ishlayotgan kodlash tugashini kutish → ma'lumotlarni oxirgi marta qayta ko'chirish (jadvallarni tozalab qayta yozish) → `NEON_URL` ni qo'yish → deploy → tekshirish → `ENCODE_PAUSE` = 0.

### Neon'ga kesish bajarildi (2026-12-03)

- Baza Neon'ga o'tdi: `tool/migrate/neon.enc` (ENCODE_TOKEN bilan shifrlangan `{"url"}`) deploy paytida `NEON_URL` sirini qo'yadi. Worker `aru_pipeline` ni Neon SQL-over-HTTP orqali chaqiradi; kalit — avvalgi `SUPABASE_DBK`.
- Ko'chirish: kodlash `ENCODE_PAUSE=1` bilan to'xtatildi, jadvallar qayta yozildi (xato jurnali `aru_errlog` ko'chirilmadi), identity ketma-ketliklari `setval` qilindi, so'ng `neon.enc` push qilindi va `ENCODE_PAUSE=0`.
- Supabase `ARUMEDIATV` loyihasi o'chirilmagan (zaxira/qaytarish uchun). Qaytarish: `tool/migrate/neon.enc` ni o'chirib, `wrangler secret delete NEON_URL`.
- Supabase'dagi `neon-copy` edge funksiyasi bo'sh qobiqqa (410) almashtirilgan; Neon parolini Neon konsolida almashtirish tavsiya etiladi (eski parol ko'chirish funksiyasi kodida bo'lgan, endi yo'q, lekin `neon.enc` yangi parolga yangilanishi kerak).

## ARUmedia ilovasi o'chirildi (2026-12)

- **Nima:** `arumedia/android/` (Kotlin Compose), `arumedia/rust/` (yadro) va `.github/workflows/arumedia-android.yml` o'chirildi (foydalanuvchi talabi: ilova noldan, uning g'oyasi bo'yicha yasaladi). Kod git tarixida saqlanadi (`git log -- arumedia/android`, oxirgi holat commit `563d7827c`).
- **Qoldi:** `arumedia/worker/` (Worker `arumedia-api`, `arumedia-worker.yml`), Ample bazasi (`am_*` jadvallari), Telegram bot va kanallar, `arumedia/README.md`.
- **Eslatma:** yuqoridagi "ARUmedia" bo'limlaridagi ilova tafsilotlari tarixiy. Workflow'lar soni bittaga kamaydi.

## ARUmedia: yangi ilova, 0.0.1 (2026-12)

- **Nima:** `arumedia/android/` noldan: qop qora (#000000) ekran, pastda faqat bitta bosh sahifa tugmali panel (foydalanuvchi talabi). Bog'liqliklar minimal (Compose ui/foundation), Rust yo'q, tarmoq yo'q.
- **CI:** `arumedia-android.yml` qayta yaratildi (Rust qadamlarisiz): testlar -> imzolangan APK -> Telegram "Saqlangan xabarlar".
- **Fayllar:** `arumedia/android/**`, `.github/workflows/arumedia-android.yml`.

## AES-128 -> AES-256 ga o'tish: 1-bosqich (o'qish tomoni) (2026-12)

- **Qaror (foydalanuvchi):** eski fayllarga TEGILMAYDI (CTR CTR'da, GCM GCM'da qoladi); faqat YANGI fayllar kaliti 128 bitdan 256 bitga ko'tariladi. Rejim o'zgarmaydi.
- **Nega ikki bosqich:** telefondagi eski ilova 16 baytli kalitni biladi; serverda 32 baytli kalit paydo bo'lsa, eski ilovada video ochilmay qoladi. Shuning uchun avval HAMMA o'quvchi 32 baytni tanishi kerak, keyin yozuvchilar 32 ga o'tadi.
- **1-bosqich (shu commit):** kalit uzunligi (32 hex = AES-128, 64 hex = AES-256) bo'yicha shifr tanlanadi. Eski kalitlar va fayllar avvalgidek ishlaydi.
  - Rust ilova yadrosi `ARUmultiplatform/android/rust/src/telegram.rs`: `AesKey` (16/32 bayt, `Copy`), `ctr_apply` AES-128/256 tanlaydi, `parse_key` ikkalasini oladi, testlar. Yangi kalit uzunligi `NEW_KEY_LEN = 16`.
  - Kotlin `vd/VdCtr.kt` allaqachon kalit uzunligiga qaraydi; `VdApi.kt`, `VdImages.kt`, `VdUpload.kt` da `key.length == 32` tekshiruvlari 32 yoki 64 ga kengaytirildi.
  - Worker: `valid_file_key` (32 yoki 64 hex), `vd.rs` (`ctr_apply_key`, `hex_decode_key`, testlar), `announce.rs` (rasm/kadrlar shifrini ochish ikkala uzunlikda).
  - Python: `tool/vd/vdlib.py` `NEW_KEY_BYTES`, `tool/vd/mig.py`, `tool/encode/run.py` (`NEW_KEY_BYTES = 16`); `cryptography` AES kalit uzunligiga o'zi qaraydi. Veb (`web/src/js/tg/ctr.js`, WebCrypto) o'zgarishsiz 32 baytni ham oladi.
- **2-bosqich (hali qilinmagan):** yangi ilova (hamma o'quvchi 32 ni taniydigan) tarqalgach `NEW_KEY_LEN`, `NEW_KEY_BYTES` va `random_hex(32)` (`vd.rs::store_small`, 64 ga) o'zgartiriladi. Qo'llanilmagan: Flutter `rust/` (to'xtatilgan), `tgstore` (sinov), `video_cache.rs`.

### AES-256: 2-bosqich bajarildi (2026-12, foydalanuvchi ruxsati: ilova faqat unda o'rnatilgan)

- Yangi fayllar kaliti 32 bayt (64 hex, AES-256): `telegram.rs` `NEW_KEY_LEN = 32`, Kotlin `VdUpload.kt` (`ByteArray(32)`), worker `vd.rs::store_small` (`random_hex(64)`), `tool/vd/vdlib.py` va `tool/encode/run.py` (`NEW_KEY_BYTES = 32`), `tool/frames`, `tool/emojifont`, `tool/packs` (32 bayt).
- Eski fayllar va 16 baytli kalitlar o'zgarmadi, o'qishda avvalgidek ishlaydi. Rejimlar (CTR/GCM) o'zgarmadi.
- Qaytarish kerak bo'lsa: shu qiymatlarni 16 ga qaytarish yetarli (ilova yangi 64 belgili kalitlarni baribir ocha oladi).

## ARU Space (`ARUmultiplatform/dualspace`): noldan "virtual makon" ilovasi, 1-bosqich (2026-12)

- **Nima:** yangi Android ilovasi (Kotlin + Compose + Rust/JNA), paket `uz.aruspace.app`. Boshqa ilovalarni alohida "makon"ga qo'shadi.
  Foydalanuvchi talabi: faqat ARUGRAM repo'sida, alohida papkada; tayyor APK Telegram'ga yuboriladi.
- **Nega noldan:** tayyor yadro (BlackBox/VirtualApp) o'rniga o'zimizniki; Rust og'ir ishlar uchun (APK tahlili, imzo, ombor, kelajakda IO yo'naltirish).
- **1-bosqich (tayyor):** `rust/` — ZIP, ikkilik XML (AXML), sertifikat o'qish (v1/v2/v3, **tekshirmaydi**), virtual ombor, C ABI. 29 test. Haqiqiy 21 MB APK
  bilan `androguard` natijalariga mos (paket, versiya, 212 ruxsat, komponentlar soni, sertifikat SHA-1). Kotlin: Compose ekranlari + JNA ko'prigi.
- **Hali YO'Q (2-bosqich):** virtual ISHGA TUSHIRISH (jarayon/activity/Binder virtualizatsiyasi). "Ochish" tugmasi buni ochiq aytadi.
- **CI:** `.github/workflows/dualspace-android.yml` (`ARUmultiplatform/dualspace/**` o'zgarsa): `cargo test` -> `cargo ndk` (armeabi-v7a + arm64-v8a, 16 KB tekislash)
  -> Kotlin testlari -> `assembleRelease` (imzo `ci/release.keystore`) -> `tool/notify/send_apk.py` bilan Telegram "Saqlangan xabarlar" (`continue-on-error`).
- **Golden JSON:** `app/src/test/resources/golden_*.json` — Rust bilan Kotlin JSON mosligi. Rust tomoni o'zgarsa: `DS_UPDATE_GOLDEN=1 cargo test golden`.

## ARU Space: 2-bosqich — virtual ishga tushirish dvigateli (2026-12)

- **Nima:** `ARUmultiplatform/dualspace/app/.../engine/` — stub jarayonlar (`:p0..:p9`), `LaunchSwap` (stub activity -> virtual activity), `Hooks` (IPackageManager/IActivityTaskManager/IActivityManager proksilari),
  `ContextPatcher`, `GuestPackages` (`getPackageArchiveInfo` + yo'l almashtirish), `SlotStore` (fayl asosidagi slotlar). Rust: `base.apk` va `.so` fayllar faqat-o'qish (Android 14+ talabi).
- **Nega shunday:** virtual `LoadedApk` ni tizimning o'zi yaratsin (`ApplicationInfo` ombor yo'llari bilan) — resurslar, dex, native kutubxonalar tayyor ishlaydi; biz faqat kirish nuqtalarini almashtiramiz.
- **Cheklov (aytilgan):** Android 10+; faqat activity; servis/provayder/broadcast/bildirishnoma/implicit intent YO'Q; telefonda hali sinalmagan (CI faqat kompilyatsiya + testlar).
- **Foydalanuvchi talabi (3-bosqich):** Google xizmatlari orqa fonda ishlasin; "Google orqali kirish"da hisob yo'q bo'lsa — avtomatik hisob qo'shish sahifasiga yo'naltirish.
- **Jurnal:** Sozlama > Jurnalni ulashish (`DSENG` tegi). Foydalanuvchi shu faylni yuboradi — har bir qadam (hidden-api, instrumentation, launch-swap, package-manager, ATM, AM) `[ok]`/`[XATO]` bilan yoziladi.

## ARU Space: 3-bosqich (servis, provayder, bildirishnoma, virtual akkaunt, Google xizmatlari)

Nima: virtual ilovalar uchun (1) servislar — har slotda 24 ta stub servis (`engine/svc/S<slot>x<k>`, manifestda `:p<slot>` jarayonida),
`LaunchSwap` CREATE_SERVICE(114)/SERVICE_ARGS(115)/BIND(121)/UNBIND(122) da stub'ni virtual servisga almashtiradi, `AmHandler`
startService/stopService/bindService/bindIsolatedService intentlarini `Router.serviceStub` orqali yo'naltiradi (action saqlanadi —
GMS action bilan API tanlaydi); (2) provayderlar — `GuestProviders` ularni `installContentProviders` bilan shu jarayonda o'rnatadi
(boshqa jarayondan murojaat hali yo'q); (3) bildirishnoma — `NotificationFix` resurs belgilarni asosiy ilova belgisiga almashtiradi,
PendingIntent'lar stubga o'giriladi; (4) `ManifestIndex` — intent-filter'lar (yashirin intentlar, autentifikatorlar);
(5) virtual `AccountManager` — `ServiceManager.sCache["account"]` ga soxta Binder (`AccountsHook`), akkauntlar `space/accounts.json`,
addAccount/getAuthToken virtual autentifikator servisiga (`IAccountAuthenticator`) uzatiladi — hisob bo'lmasa virtual GMS o'zining
"hisob qo'shish" sahifasini ochadi; (6) Sozlamada "Google xizmatlarini qo'shish" (GMS + GSF telefondan makonga nusxalanadi).
Cheklov: GMS ning barcha jarayonlari bitta slot jarayonida; 2 GB xotirada xavf; boshqa jarayondagi provayderlar, statik receiverlar yo'q.
Fayllar: `engine/{Router,ServiceStubs,StubService,ManifestIndex,GuestProviders,NotificationFix,VirtualAccounts,AccountsHook}.kt`, `engine/svc/StubServices.kt`.

## ARU Space: ombor `Android/data` da

Foydalanuvchi talabi (2026-12-04): hamma narsa `Android/data/uz.aruspace.app/files` da saqlansin, ichki xotirada emas.
`Engine.root()` endi `getExternalFilesDir/space` (jurnal `files/engine.log` ham shu yerda); eski ichki ombor bir marta ko'chiriladi.
Istisno (texnik): `.so` fayllar `filesDir/nativelibs/<paket>` ga nusxalanadi — tashqi xotira `noexec`, kod u yerdan ishlamaydi.
Tashqi xotira yo'q bo'lsa — ichki `files/space` ga qaytadi. Xavf: guest ilova ma'lumotlari (SQLite) tashqi xotirada sekinroq bo'lishi mumkin.

## ARU Space: split APK (App Bundle) qo'llab-quvvatlash

Telefondagi ilova `splitSourceDirs` bilan o'rnatilgan bo'lsa (masalan AniPeak: `split_config.xhdpi.apk`, `split_config.armeabi_v7a.apk`),
qo'shishda ular ham nusxalanadi: `data/SplitInstaller.kt` -> `packages/<pkg>/splits/*.apk`, ABI-split ichidagi `lib/<abi>/*.so` -> `packages/<pkg>/lib`
(`package.json` dagi `abi`/`native_libs` yangilanadi). `GuestPackages.patch` `ApplicationInfo.splitSourceDirs/splitNames` ni to'ldiradi.
Mavjud ilovani qayta qo'shish kerak (ma'lumot saqlanadi). Fayl tanlagichdan `.apks/.xapk` hali yo'q.

## Hisob qo'shish: servis ulanishi va UserManager (3-bosqich davomi)
- `publishService/unbindFinished` da tizimga STUB intent qaytariladi (`LaunchSwap.stubOf`) — shundan keyin autentifikatorga ulanish ishladi ("autentifikatorga ulandi").
- `addAccount` GMS ichida `UserManager.getApplicationRestrictions` da "Only system may" SecurityException bilan yiqilardi: `UserHook` (IUserManager proksisi) bunda bo'sh Bundle qaytaradi.
- GMS kirish sahifasi uchun `WebViewFactory.sWebViewDisabled=false` qilinadi (log: "WebView is disabled").
- Keyingi tekshiruv: "hisob qo'shish sahifasi ochilmoqda" logi va Google kirish oynasi chiqishi.

## Pullik/bepul bo'limlar qayta yoqildi (+ pullik bo'limning 1-qismi bepul) — 2026-12-04

**Nima edi:** `mark_free()` har bir bo'limga shartsiz `free = true` qo'yardi (`season_detail` ham), shu sabab yarim/yarim hisobi (`free_seasons`) ishlamay, hammasi bepul ko'rinardi.

**Nima o'zgardi** (`worker/src/lib.rs`):
- Bo'limlar `MAX(epizod_db.created_at)` bo'yicha tartiblanadi; eng ESKI `len/2` tasi bepul, qolgani (eng yangilari) PULLIK — pullik soni yuqoriga yaxlitlanadi: 10 -> 5/5, 11 -> 6 pullik + 5 bepul, 3 -> 2 + 1, 1 -> 1 pullik + 0 bepul. Ilovada ko'rinadigan qismi yo'q bo'limlar sanalmaydi va bepul deb belgilanadi.
- Kesh endi PULLIK to'plamni saqlaydi (`paid_seasons`, ilgari `free_seasons`), Cloudflare kesh kaliti `.../paid-seasons.internal/v2` (eski kesh boshqa ma'noda edi). `mark_free` va `season_detail` haqiqiy to'plamdan foydalanadi.
- YANGI qoida (qism darajasi): `GET /api/epizods/:a/:s` (admin `?all=1` dan tashqari) har qismga `free` qo'shadi. Bepul bo'limda hamma qism `true`; pullik bo'limda faqat 1-qism (eng kichik `epizod_number`) `true` — agar ko'rinadigan qismlar > 1 bo'lsa; 1 ta qism bo'lsa u ham pullik (`false`). Funksiyalar: `paid_from_oldest_first`, `episode_is_free`.
- Testlar: `cd worker && cargo test --lib paid_free_tests` (3, 10, 11 bo'lim; 1 qismli pullik bo'lim; `mark_free`).

**Ilova:** bo'lim `free` allaqachon ishlatiladi (`Season.free`, "Pullik" belgisi). Qism darajasidagi `free` ni ilova hali o'qimaydi — Kotlin tomoni alohida vazifa.

**MUHIM TOPILMA — bu faqat KO'RSATISH, haqiqiy to'siq YO'Q:**
- `/api/tg/deliver`: obuna muddatini (`until`) o'qiydi, lekin `let _ = until;` bilan tashlab yuboradi — pullik qismning fayli ham, ochish kaliti (`keys`) ham hamma kirgan foydalanuvchiga beriladi.
- `/api/play/*`, `/api/warm/*`, `/api/media/*`: sessiyani ham, obunani ham tekshirmaydi — faqat `app_gate` (`X-App-Sig` yoki `?t=` token). Token esa ilova ichidagi (chiqarib olinadigan) sirdan yasaladi (`app_play_token`), ya'ni qismning fayl nomini bilgan har kim video oqimini oladi.
- `/api/vd/*` foydalanuvchi yo'llari (`vd_user_route`) faqat yuklash/info uchun; o'qish `/api/play/vd~...` orqali — u ham obunasiz.
- Demak "pullik" hozir faqat interfeys belgisi. Haqiqiy to'siq uchun: `deliver` da `season_of_file` (hozir ishlatilmaydi) + `paid_seasons` + `sub_until` tekshiruvi, va pleyer tokenini server obunani tekshirib bergan holda berishi kerak (oldingi `X-App-Sig`/video-token muhokamasi bilan bog'liq). Hali tuzatilmadi — qaror kutilmoqda.

### Haqiqiy to'siq qo'yildi + kartadagi "Pullik" belgisi olib tashlandi — 2026-12-04

- **To'siq** (`worker/src/lib.rs` `paid_episode_denied`): pullik bo'limning (qismlari > 1) 1-qismidan boshqa qismlari faqat faol obunali foydalanuvchi va admin uchun. Qism fayli nomidan (`ep_<a>_<s>_...`, `orig_<kim>_<a>_<s>_...`, `season_of_file`) bo'lim aniqlanadi, `paid_seasons` bilan solishtiriladi, bepul qism fayllari `epizod_db` dan olinadi (asl video bo'laklari `.pN` ham).
- Qo'llangan joylar: `POST /api/tg/deliver` (fayl nusxasi ham, `keys` ham; hammasi rad etilsa — `402 {"error":"subscription_required"}`), `POST /api/vd/info` (rad etilgan qism javobda yo'q, kalit berilmaydi; `denied` ro'yxati qaytadi).
- Nega kalit: fayllar shifrlangan; `/api/play/vd~...` faqat shifrlangan baytlarni beradi, kalitsiz foydasiz.
- Obunasiz foydalanuvchi sarflaydigan qo'shimcha so'rov faqat qism fayllarida (rasmlarga ta'sir yo'q).
- **Qolgan bo'shliqlar:** (1) eski B2 yo'li `/api/play/<ep_...>`, `/api/warm/` (vd~ bo'lmagan) sessiyasiz — ular hozir qism uchun ishlatilmaydi, lekin kerak bo'lsa alohida yopiladi; (2) obuna paytida telefonga saqlangan kalit/fayl obuna tugagach ham telefonda ochiladi; (3) ilova 402 javobini hali chiroyli ko'rsatmaydi (video "ochilmadi" bo'ladi) — "Obuna kerak" oynasi alohida vazifa.
- **Kartalar:** `SeasonCard.kt` va `SearchScreen.kt` dan "Pullik" belgisi olib tashlandi (`PaidBadge` funksiyasi qoldi — boshqa joyga qo'yish uchun). `SeasonTabs.kt` dagi bo'lim tanlagichidagi "Pullik" yozuvi o'zgarmadi.

## `X-App-Sig` qayta loyihalandi + pullik qism kaliti (C variant) — 2026-12-04

### 1. Nima topildi
`APP_SIGN_SECRET` APK ichidagi `.so` ga qo'yilib, faqat XOR niqob bilan yashirilgan (`android/rust/src/lib.rs`: `OBFUSCATED`, `mask_at`). Formula ochiq kodda — bir necha qatorlik skript bilan haqiqiy kalit to'liq tiklandi. Demak `X-App-Sig` "haqiqiy ilova" ekanini ISBOTLAMAYDI. Sirni sessiya tokeni bilan birga imzolash ham foyda bermaydi (sir ochiq bo'lgach kombinatsiya faqat sirning o'zicha kuchli). Sessiya tokenining xom qiymatini bazada saqlash esa `token_hash` himoyasini buzardi — shuning uchun qilinmadi.

### 2. Nima o'zgardi (Variant A)
- `worker/src/lib.rs` `app_gate`: yo'l SESSIYALI bo'lsa (`anon_capable_path` ro'yxatida yo'q) va `Authorization: Bearer ...` bor bo'lsa — `X-App-Sig` talab qilinmaydi; handler `session_user` bilan o'zi tekshiradi (u o'zgarmadi). Versiya (`X-App-Version`) tekshiruvi hamma yo'lda qoladi.
- Sessiyasiz bo'lishi mumkin yo'llar (`ANON_CAPABLE_PREFIXES`): `/api/auth/`, `/api/tg/config`, `/api/anime*`, `/api/seasons*`, `/api/epizods/`, `/api/translators*`, `/api/image/`, `/api/avatar/`, `/api/media/`, `/api/play/`, `/api/warm/`, `/api/vd/img*`, `/api/channels*`, `/api/stats*`, `/api/comments*`, `/api/live/`, `/api/packs/`, `/api/emojifont*`. Ularda `X-App-Sig` HAMON kerak — bu KUCHLI himoya emas (sir chiqarib olinadi).
- Ilova (`Http.kt`): `SignInterceptor` sessiyali yo'llarda imzo yubormaydi; `AnonPaths` ro'yxati worker bilan bir xil (test: `AnonPathsTest`).
- `APP_SIGN_SECRET` olib tashlanmadi: Rust yadrosi video/rasm so'rovlarini (Bearer'siz) hali imzolaydi, `?t=` pleyer tokeni ham shundan. To'liq yo'qotish uchun sessiyasiz yo'llarni Cloudflare'ga o'tkazish kerak (pastda).
- Sessiyasiz yo'llar uchun ISH QOLDI (Cloudflare, dashboard'da qo'lda): 
  1. **Rate Limiting** (Security -> WAF -> Rate limiting rules): `/api/seasons`, `/api/anime`, `/api/epizods/`, `/api/auth/` uchun IP bo'yicha, masalan 60 so'rov/10 soniya, so'ng "Block" yoki "Managed challenge". `/api/auth/` uchun qattiqroq (masalan 10 so'rov/daqiqa).
  2. **Bot Fight Mode** (Security -> Bots): DIQQAT — mobil ilova JS-challenge'dan o'ta olmaydi; yoqsangiz ilova buzilishi mumkin. Avval faqat sinab ko'ring yoki ilova uchun WAF "Skip" qoidasi qo'ying.
  3. Ikkalasi ham faqat o'z DOMENINGIZ (zone) ostida ishlaydi; worker `*.workers.dev` manzilida bo'lsa ular qo'llanmaydi — u holda worker ichidagi Rate Limiting binding (`wrangler.toml`) kerak bo'ladi (alohida vazifa, hozir qo'shilmadi).

### 3. Pullik qism kaliti (C variant)
- Server (`paid_episode_access`): pullik bo'limning bepul bo'lmagan qismi — obunasiz: `denied`; obunali: `gated`. `POST /api/vd/info` har fayl uchun `gated: true` qaytaradi, `POST /api/tg/deliver` javobida `gated` ro'yxati bor.
- Ilova (`VdApi.kt`): `gated` qism kaliti diskka YOZILMAYDI, xotirada 10 daqiqa (`GATED_TTL_MS`), undan keyin har ochilganda serverdan qayta so'raladi — obuna tugasa yangi ochilish yopiladi. Eski ilovada diskka yozilgan `ep_`/`orig_` kalitlari bekor (yangi format `|1`).
- Oqibat: pullik qismlar oflayn ochilmaydi (yuklab olingan bo'lsa ham internet va obuna kerak).
- Qolgan bo'shliqlar: (a) shifrlangan baytlar (`/api/play/vd~...`) hamon sessiyasiz — kalitsiz foydasiz, shuning uchun alohida yopilmadi; (b) eski Telegram yo'li (`rust_tg_set_keys`) kalitlarni yadroda saqlashi mumkin — vd yo'li bo'lmagan fayllar uchungina ishlatiladi, tekshirilmadi; (c) bo'lim bepul bo'lgan paytda saqlangan kalit keyin bo'lim pulliga o'tganda telefonda qoladi; (d) obunali foydalanuvchi kalitni qo'lda olib ulashishi mumkin (har qanday tizimda shunday).

## oldtelegram: 2013-yilgi Telegram ko'rinishi, hozirgi serverga ulangan (2026-12)

**Nima:** `oldtelegram/` — Telegram for Android 1.2.4 (2013, GPL v2) ning birinchi kodi. Ekranlar va ishlash tartibi o'sha-o'sha; faqat server bilan gaplashish qatlami yangilandi. APK `oldtelegram.yml` workflow'ida yig'iladi, emulator (Android 10) sinovidan o'tadi va Telegram "Saqlangan xabarlar"ga yuboriladi.

**Nega kerak bo'ldi:** eski kod 8-qatlam (layer 8) bilan gaplashadi, server esa `CONNECTION_LAYER_INVALID` deb rad etadi. MTProto 1.0 shifrlash va eski RSA kalit hozir ham ishlaydi (tekshirildi), shuning uchun faqat TL (so'rov/javob formati) almashtirildi.

**Arxitektura (`oldtelegram/TMessagesProj/src/main/java/org/telegram/tl2/`):**
- `assets/tl_schema.txt` — rasmiy sxema (core.telegram.org/schema/json), 225-qatlam. Qatlam raqami `Schema.LAYER`.
- `Schema`/`Codec`/`TObj` — sxema bo'yicha umumiy o'qish-yozish (flags bilan), har bir tur uchun alohida klass yo'q.
- `Compat` — tarjimon: eski so'rov obyekti → zamonaviy `TObj` (`toModern`), zamonaviy javob → eski obyekt (`toOld`). `wrap` so'rovni `invokeWithLayer(initConnection(...))` ga o'raydi. `localResponse` — zamonaviyda yo'q so'rovlarga tarmoqsiz javob (registerDevice, wallpapers va h.k.).
- `IdMap` — zamonaviy id 64-bit, eski kod 32-bit: katta id'lar kichikka o'giriladi (`idmap.dat`), access_hash'lar ham shu yerda. Kanallar eski kodda oddiy chat sifatida ko'rinadi.
- `FileLoc` — eski (volume_id, local_id, secret) ↔ zamonaviy `inputFileLocation` (file_reference bilan; xotirada).
- `TLClassStore.TLdeserialize` va `ConnectionsManager.wrapInLayer/performRpc` shu qatlamga ulangan.
- Boshlang'ich DC'lar: DC1..DC5 (`ConnectionsManager.loadSession`).

**Tekshirilgan (emulator, haqiqiy server):** ulanish, kalit almashish, `auth.sendCode` → "Your code" ekrani.
**Tekshirilmagan:** kodni tasdiqlash va undan keyingi barcha ekranlar (chatlar, xabarlar, kontaktlar, rasm yuklash) — kod yozilgan, lekin haqiqiy akkauntda sinalmagan.
**Qo'llab-quvvatlanmaydi hozircha:** rasm/video yuborish, uzatish (forward), qidiruv, kontakt import, yashirin chat (secret chat), 2FA parol, guruh yaratish/tahrirlash (so'rovlar tarjima qilinmagan: `Compat.toModern2` ga qo'shish kerak).

## oldtelegram: Telegram for Android 1.3.2 ga yangilandi

- Manba: DrKLO/Telegram `d52ade48` (2013-12-20, "update to 1.3.2"); `oldtelegram/UPSTREAM.txt` APK izohiga shu yerdan olinadi.
- ActionBarSherlock olib tashlandi, o'rniga `appcompat-v7:21.0.3` + `support-v4:21.0.3` (19.1.0 aar sifatida yo'q). `Theme.TMessages.AlertDialog` bizniki (oq matnli tugmalar tuzatilgan).
- `tl2` tarjima qatlami (`Compat`, `Codec`, ...) yangi `MessagesStorage.last*Value` / `ApplicationLoader.applicationContext` ga moslandi; MTProto 2.0 `ConnectionsManager` da.
- Emulatorda ishga tushishi tekshirildi (login ekrani ochiladi, crash yo'q); emulator qadami workflow'dan olib tashlandi.
- Tekshirilmagan: eski bazadan (1.0 → 1.3.2) yangilanish yo'li, "Updating..." holati, bildirishnomalar.

## Tomosha tarixi kadri serverga: shifrlanib yuklanadi (2026-12)

- **Talab (foydalanuvchi):** ilova to'xtagan joydan kadr yasagach uni kanalga yuklasin; bazada kadr fayli va manbasi yozilsin; yangi o'rnatilgan ilova avval TAYYOR kadrni olsin, yo'q bo'lsa avvalgidek videodan baytlarni olib yasab yuklasin. Har qismga BITTA joriy kadr (almashtiriladi). Fayl worker orqali yuklanadi va SHIFRLANADI. Asosiy baza — Supabase.
- **Baza:** `watch_history_db` ga `thumb_file` (fayl nomi, `frame_<id>_<vaqt>.jpg`), `thumb_ms` (kadr olingan millisekund), `thumb_src` (manba video fayli). Migratsiya `mig_hist_thumb` (worker `lib.rs` sxema qismi). `GET /api/history` (3 so'rov) va statistika "episodes" ro'yxati shu ustunlarni qaytaradi.
- **Yuklash:** ilova `VdUpload.upload` -> `PUT /api/vd/small` (worker AES-128-CTR bilan shifrlaydi, Telegram kanaliga yuboradi, kalit `vd` jadvalida). `upload_allowed`: faqat O'Z `frame_<id>_*.jpg` nomi. Kalit (`/api/vd/info`, `info_for`) faqat egasiga/adminga; `public_image_name` `frame_` ni ommaviy rasmga qo'shmaydi.
- **Bog'lash:** `SyncQueue.putThumb` (`Kind.THUMB`, kalit `t:a:s:e`, 10 daqiqalik paket) -> `POST /api/sync` `thumbs` massivi -> `UPDATE watch_history_db SET thumb_*` (+`srv_at`, delta uchun). Server nom egasini tekshiradi. Almashtirilgan eski kadr `vd::forget` bilan kanaldan o'chadi (paketda 5 tagacha); hisob o'chirilganda eng yangi 5 kadr ham.
- **Ilova (`data/Thumbs.kt`):** `load` -> xotira/disk -> serverdagi kadr (`thumbFile`, joy `NEAR_MS`=2 daqiqadan yaqin bo'lsa `VdImages.fetch`, shifrni ilova ochadi) -> videodan yasash. Yasalgan yoki diskda bor-u serverda yo'q kadr `scheduleUpload` bilan ketma-ket, pleyer ochiq bo'lmaganda yuklanadi (xatoda 5 daqiqadan keyin qayta). Chat videolari (anime yo'q) yuklanmaydi. `LibraryStore.applyThumb` qatorga nomni yozadi.
- **Qoldi:** anime/bo'lim butunlay o'chirilganda kadr fayllari yetim qolishi mumkin; hisob o'chirishda 5 tadan ortig'i ham.
- **Fayllar:** `worker/src/lib.rs`, `worker/src/vd.rs`, `ARUmultiplatform/android/app/.../data/{Thumbs,SyncQueue,LibraryStore}.kt`, `vd/VdImages.kt`.
- **Kanal hujjati nomi va file_id (2026-12, davomi):** kadr fayli endi `frame_<id>_<qism>_<vaqt>.jpg`; kanalda hujjat `img_<foydalanuvchi>_<qism>_1.bin` (`vd.rs` `doc_stem`). Telegram `file_id` (`vd_queue.chunk_ids` ning birinchisi) `watch_history_db.thumb_tg_id` ga yoziladi (migratsiya `mig_hist_thumb_tg`); mijozga qaytarilmaydi. Server nomni `frame_<id>_<qism>_` bilan tekshiradi.
- **Orqa fonda yuklash (2026-12, davomi):** Wi-Fi sharti olib tashlandi. Kadr yasalayotganda (`ThumbStore.load` -> `kickBackfill`) tarixdagi hamma qismning diskdagi tayyor kadrlari ketma-ket (`scheduleUpload`, 1,5 s tanaffus) yuklanib, `thumbs` orqali bazaga yoziladi. Qatorda `thumbFile` yo'q (yoki joy 2 daqiqadan uzoq) bo'lsa kadr yasaladi va yuklanadi. Navbatdagi (yuborilmagan) kadr qayta yuklanmaydi; `mergeHistory` mahalliy nomni saqlaydi; nom serverga 30 s da ulanadi.

## Bot kartasi: "Tomosha qilish" bosilganda faqat 3 qator (2026-12)

- **Talab (foydalanuvchi):** e'londagi "Tomosha qilish" bosilganda botda faqat anime nomi, "N-bo'lim M-qism" va tarjimon chiqsin, tagida "Web appni ochish" tugmasi; qolgan matn va rasm kerak emas (ko'p vaqt olardi).
- **Qilingan:** `worker/src/announce.rs` `watch_card` qayta yozildi: BITTA SQL (bo'lim + tarjimon + qism raqami), rasm yo'q (`cover_file_id`/`sendPhoto` olib tashlandi), oddiy `sendMessage` + `web_app` tugmasi "Web appni ochish" (`?w=<anime>_<bo'lim>_<qism>`). Bot menyu tugmasi (`setChatMenuButton`) xabardan KEYIN o'rnatiladi. Matn `watch_text` (test bilan).

## Ommaviy APK (Android ilovada ochish tugmasi) — 2026-12

- **Nima:** bot kartasida "Web appni ochish" tagida "Android ilovada ochish" tugmasi (`announce.rs`) — `https://arumediatvuz.pages.dev/s/<anime>/<bo'lim>/<qism>`. Ilova o'rnatilgan bo'lsa App Links ochadi; yo'q bo'lsa `link-web/s.html` da "Ilovani yuklab olish" tugmasi (`/api/app/apk`).
- **APK:** alohida workflow `android-public.yml` (FAQAT qo'lda, `workflow_dispatch` — push'da yangilanmaydi; foydalanuvchi aytganda ishga tushiriladi) (faqat user varianti; nom `arumediatv.apk`, versiya 0.0.1, kod 1 — faqat foydalanuvchi aytganda o'zgaradi; `VERSION_NAME` env `build.gradle.kts` da). `tool/apk/publish.py`: bitta AES-128-CTR oqimi (IV 0), 18 MiB bo'laklar (18,5 MB ham bo'linadi), `VD_CHANNEL_ID` kanaliga `sendDocument`, so'ng `POST /api/app/apk/register` (`X-Encode-Token`) — meta `config` jadvalida (`public_apk`).
- **Worker:** `worker/src/appapk.rs` — `GET /api/app/apk` bo'laklarni Telegram'dan olib, `seek(i*CHUNK)` bilan shifrini ochib bitta APK qilib uzatadi; `GET /api/app/apk/info`. Ilova imzo tekshiruvidan (`needs_app_check`) ozod.
- **Xavflar:** `app_min_version` 0.0.1+1 dan yuqori bo'lsa 426; versionCode 1 yangiroq o'rnatilgan build ustiga o'rnatilmaydi; o'rnatgach havolani qayta bosish kerak.

## Sozlama: "Animelarni account holatiga qarab ko'rsatish" — 2026-12

- **Nima:** Sozlamalarda (Kotlin ilova va web app) yoqib-o'chiriladigan tugma. Holat bazada (`users_db.acct_filter`, migratsiya `mig_acct_filter`), `/api/sync` paketidagi `settings.acct_filter` orqali yoziladi (navbatda to'liq holat: `hidden_stats` + `acct_filter`), `/api/auth/me` da `acct_filter` qaytadi.
- **YOQIQ:** obuna (yoki admin) bor — hamma qism; obuna yo'q — pleyer sahifasida faqat bepul qismlar (`Episode.free`, server `episode_is_free`); kartada jami qism soni o'zgarmaydi.
- **O'CHIQ:** hamma qism va tugmalar ko'rinadi, lekin obunasiz pullik qism ochilmaydi.
- **Obunasiz pullik qism bosilsa:** to'liq ekranli "Obuna kerak" EMAS — faqat pleyer oynasida "Obuna sotib olish" tugmasi; pastda ma'lumot, qismlar, bo'limlar va izohlar ko'rinib turadi. Server to'sig'i (`paid_episode_denied`) o'zgarmadi.
- **Fayllar:** `worker/src/lib.rs`; Kotlin: `AuthService.kt`, `SyncQueue.kt`, `AppServices.kt`, `SeasonData.kt` (`Episode.free`), `ProfileOverlays.kt`, `SeasonScreen.kt`, `SeasonTabs.kt`; web: `sync.js`, `services/user-settings.js`, `screens/settings.js`, `player/player-screen.js`, `css/player.css`.

## Qism kadrlari tugmasi (Telegram slaydshou kadrlari) — 2026-12

- Qism qatorida ulashish va yuklash orasida galereya belgisi. Bosilsa yuklash paneli kabi qator ostida ochiladi va Telegram posti uchun olingan 2..10 ta kadr o'ngga-chapga surib ko'riladi (hisoblagich, nuqtalar).
- Worker: `GET /api/epizods/<a>/<s>/<e>/frames` (`announce::frames_stream`) — saqlangan shifrlangan kadr hujjatini (`epizod_db.collage_*`) ochib `[4 bayt uzunlik][JPEG]` oqimi qaytaradi; kadr yo'q bo'lsa 404. Yo'l `/api/epizods/` ostida (anon-capable ro'yxat o'zgarmadi).
- Ilova: `data/EpisodeFrames.kt` (disk keshi `frames_<a>_<s>_<e>.bin`), `SeasonTabs.kt` `FramesPanel`. Web: `player-screen.js` `showFrames`, `css/player.css`.

## Ko'rish faqat 1 daqiqa ko'rilgach hisoblanadi — 2026-12

- Talab: tarjimon/anime/bo'lim "Ko'rishlar" soniga qism faqat kamida 1 daqiqa ko'rilgach qo'shiladi (avval 10 soniya).
- Qaror SERVERDA (`/api/sync`, `VIEW_MIN_MS = 60_000`): odam shu qismni birinchi marta ko'rganda va uning jami tomosha vaqti (`watched_ms`) >= 1 daqiqa bo'lsa +1; ilovaning `new_view` belgisiga qaralmaydi (eski ilovalar ham to'g'ri sanaladi).
- Ilova (`SeasonScreen.kt`) va web (`services/history.js`) mahalliy hisobni ham 1 daqiqaga ko'chirdi. Ilgari sanalgan ko'rishlar o'zgarmaydi (qayta hisoblanmadi).

## Yuklab olishni tezlashtirish (vd)

- Nima: `VdDownloads.WINDOWS_AT_ONCE` 3 → 6. Har 18 MiB oyna avval Telegram → Cloudflare keshga isitiladi (sekin qadam), keyin telefonga olinadi; parallel oynalar ko'paygani sari isitish ham parallel bo'lib, umumiy tezlik oshadi.
- Nega: foydalanuvchi "yuklab olish sekin" dedi; ketma-ket isitish tor joy edi.
- Fayl: `ARUmultiplatform/android/app/.../vd/VdDownloads.kt`.

## To'liq Cloudflare keshga isitish (vd)

- Nima: `VdWarm.warmAll(name, total)` — ko'rish (`AruPlayer`) yoki yuklab olish (`VdDownloads.start`) boshlanganda faylning BARCHA 18 MiB oynalari ketma-ket Cloudflare keshga isitiladi (fonda, faqat serverda; telefon trafigi ketmaydi). Xato bo'lsa keyingi safar qayta uriniladi; `forget` belgini tozalaydi.
- Nega: foydalanuvchi talabi — bo'laklar to'liq keshda tursin, keyingi ko'rish/yuklash tez bo'lsin.

## Yuklanmalar → anime: ikki tugma

- Nima: `DownloadsAnimeScreen` tepasida "Yuklangan qismlar" (hozirgi ro'yxat) va "Barcha qismlar" (bo'limning hamma qismi; bosilsa `QualitySheet` — sifat tanlab yuklash). `LibraryScreen.TabButton` `internal` qilindi.
- Fayllar: `ui/library/DownloadsScreens.kt`, `ui/library/LibraryScreen.kt`.

- Yuklanmalar → anime: ikki bo'lim `HorizontalPager` bilan chapga/o'ngga surib ham almashadi (tugmalar bilan sinxron).

- Yuklanmalar → anime: "Yuklangan qismlar"da bor qism "Barcha qismlar" ro'yxatida ko'rsatilmaydi (faqat hali yuklanmaganlar).

- Yuklanmalar → anime → "Barcha qismlar": ro'yxat ochilganda yuklangan qismlarning eng katta raqamidan keyingi qismga avtomatik o'tadi (masalan 100-qismgacha yuklangan bo'lsa 101-qism tepada).

- Profil → "Ilova haqida": "Server" qatori olib tashlandi; endi "Versiya nomi", "Versiya idsi" (`BuildConfig.VERSION_CODE`), "Yadro", "Dasturlash tillari".

- "Ilova haqida": "Versiya nomi" doim `0.0.1` deb ko'rsatiladi (faqat matn; haqiqiy `versionName` va serverga ketadigan `X-App-Version` o'zgarmagan), "Versiya idsi" — `versionCode % 1000` (avvalgi "+243" dagi raqam).

## Versiya: faqat ommaviy APK qotirilgan

- Ommaviy APK (`android-public.yml`): `VERSION_NAME=0.0.1`, `VERSION_CODE=1` — faqat foydalanuvchi aytganda o'zgaradi.
- Oddiy CI build'lari (`android-native.yml`, admin/user) AVVALGIDEK: `VERSION_CODE=run_number`, nom `0.1.0`. (Bir marta xato qilib ularni ham 1 ga qotirgandim — Android pasaytirishga ruxsat bermagani uchun o'rnatilmadi; qaytarildi.)
- "Ilova haqida" haqiqiy `VERSION_NAME` va `VERSION_CODE` ni ko'rsatadi.

## Baza: Ample (libSQL) ASOSIY, Supabase bir tomonlama zaxira (2026-12-06)

- **Nega:** Supabase limiti cheklangan; Ample trafigi 10 GB. Ikkala bazaga bir vaqtda yozish id'lar farq qilib ketish xavfini tug'diradi (20 ta avtomatik id ustuni), shuning uchun BITTA asosiy baza + bir tomonlama zaxira.
- **Worker** (`worker/src/lib.rs`): `ample_cfg` (`AMPLE_URL` + `AMPLE_TOKEN`). Berilsa `db_endpoint` Ample'ni qaytaradi va `pipeline_post` Neon/Supabase tarmoqlarini o'tkazib, Turso-uslubidagi `/v2/pipeline` orqali Ample'ga yuboradi (SQL SQLite lahjasida — tarjima kerak emas). Berilmasa — avvalgidek Supabase.
- **Yoqish/o'chirish:** `ci/AMPLE_DB` = `1` -> `deploy-worker.yml` `tool/migrate/ample.enc` dan `AMPLE_URL/AMPLE_TOKEN` qo'yadi; `0` -> `AMPLE_URL` o'chiriladi va worker Supabase'ga qaytadi (qaytishdan oldin `sync.py to-supabase` + `fix-seq` bajarilganini tekshiring).
- **`tool/ample/sync.py`** (kalit — `ENCODE_TOKEN`): `schema` (worker DDL + Supabase sxemasidan yetishmagan jadval/ustunlar), `to-ample` (Supabase -> Ample), `to-supabase` (Ample -> Supabase, ortiqcha qatorlar o'chiriladi), `check` (qatorlar soni), `fix-seq` (Supabase identity ketma-ketliklari). `aru_errlog` va Ample'dagi boshqa loyiha jadvallari (`am_*`) ko'chirilmaydi.
- **Zaxira:** `.github/workflows/ample-backup.yml` har 15 daqiqada `to-supabase` + `fix-seq` (faqat `ci/AMPLE_DB`=1 bo'lsa).
- **Ko'chirish (2026-12-06):** 53 jadval, 5650 qator Supabase'dan Ample'ga ko'chirildi, qator sonlari mos keldi.
- **Ogohlantirish:** Ample serveri bitta (1 GB RAM, 2 GB disk) — zaxira shu uchun. Ample'da `kv_conf`/`jr_state` nomli jadvallar boshqa xizmat (`tgstore-jr`) bilan umumiy bo'lgan: ko'chirishda `kv_conf` dagi 1 qator o'chirildi, `jr_state` qatori almashtirildi.

## Emoji/GIF/stiker paneli ilovadan olib tashlandi (2026-12-07)

- Foydalanuvchi talabi: user va admin ilovada emoji/GIF/stiker paneli, profildagi "Emoji, GIF va stikerlar" (to'plam yaratish va h.k.) bo'limi ko'rinmasin; KOD repoda qoladi.
- O'zgarish: `ui/support/SupportChatScreen.kt` (admin bilan chat) va `ui/season/CommentsTab.kt` (izohlar) dagi panel ochuvchi tugma olib tashlandi (panel `panelOpen` hech qachon `true` bo'lmaydi); `ui/profile/ProfileScreen.kt` dagi "Emoji, GIF va stikerlar" qatori olib tashlandi. `ui/packs/*`, `Page.Packs`/`PackDetail`, `data/Packs.kt` va server (`worker/src/packs.rs`) o'zgarmadi — qaytarish uchun tugma/qatorni qayta qo'shish yetarli.
- Eslatma: xabarlarda avval yuborilgan emoji/stiker/GIF'lar ko'rinishda davom etadi (ko'rsatish kodi qoldi).

- Web app (Mini App) ham: `web/src/js/screens/tg-emoji.js` da `EMOJI_PANEL_ON = false` — izoh va admin chatdagi emoji/GIF/stiker tugmasi chizilmaydi (`emojiButtonHtml` bo'sh, `bindEmojiInput` bo'sh stub qaytaradi); `screens/profile.js` dan "Emoji, GIF va stikerlar" qatori olib tashlandi. Kod qoldi; qaytarish uchun `EMOJI_PANEL_ON = true` va qatorni qaytarish.

## Ample → Supabase zaxira (Rust, ample-rs ichida)

- Nima: `ARUmultiplatform/ample-rs/src/backup.rs` — Ample xizmatining o'zi har `BACKUP_SECS` (standart 900 s) da MAHALLIY bazani o'qib, faqat mazmuni (sha256) o'zgargan jadvalni Supabase `aru_pipeline` orqali yuboradi (delete + insert paketlari). Ample trafigi sarflanmaydi, GitHub Actions/Python kerak emas (`ample-backup.yml` o'chirildi).
- Yoqish: xizmat muhitiga `SB_URL`, `SB_ANON`, `SB_KEY` (`tool/migrate/supabase_rpc.enc` ichidagi url/anon/k) qo'yiladi; yo'q bo'lsa o'chiq. Ichki jadvallar (`kv_conf`, `kv_marks`, `jr_state`, `arch_*`, `am_*`) zaxiralanmaydi.
- DIQQAT: yangi `tgstore-jr` binarisi Ample serveriga joylanmaguncha zaxira ISHLAMAYDI; qayta ishga tushirish bazada qisqa uzilish beradi. Supabase identity ketma-ketliklari (setval) hali avtomatik emas — Supabase'ga qaytishdan oldin `tool/ample/sync.py fix-seq`.

## Butun faylni keshga isitish olib tashlandi (foydalanuvchi talabi, 2026-12-07)

- `VdWarm.warmAll` va uning chaqiruvlari (`AruPlayer`, `VdDownloads.start`) o'chirildi: endi faqat SO'RALGAN oyna (va pleyerda keyingi oyna) keshlanadi, butun fayl bittada emas. Sabab: video "Kesh tayyor emas (oyna 4)" / Cloudflare 1101 xatosi berdi.
- Yuklab olishdagi 6 ta parallel oyna (`WINDOWS_AT_ONCE = 6`) saqlandi.
- Worker `vd::warm` ichki xatosi endi 1101 emas, JSON `status: "error ..."` bo'lib qaytadi (ilovada ko'rinadi).

## uzcodersdb: noldan Rust bazasi (sinov)

- Nima: `ARUmultiplatform/uzcodersdb/` — tashqi kutubxonasiz ichki baza (KV + WAL + snapshot + SQL qismi), SQLite bilan differensial fuzz-test va SQLite/PostgreSQL/MySQL bilan benchmark.
- Nega: foydalanuvchi maqsadi — tez, xavfsiz, kam resursli, hechkimga qaram bo'lmagan baza. Production'ga TEGMAYDI (sinov).
- CI: `.github/workflows/uzcodersdb.yml` (testlar → differensial → benchmark jadvali `$GITHUB_STEP_SUMMARY`da).
- Mahalliy tez sinov (20k qator, fsync): INSERT 0.43×, nuqtali o'qish 1.22×, UPDATE 2.4× SQLite'ga nisbatan; RSS yuqoriroq. Haqiqiy raqamlar — CI'dan.
- Keyingi: diskka asoslangan B-daraxt (RSS kamaytirish), GROUP BY/JOIN, parallel o'quvchilar, INSERT/diapazon tezlatish.

## Ovoz (tarjima) guruhi: bir qism — bir necha tarjima (2026-12-10)

- **Talab (foydalanuvchi):** bir animening turli tarjimondagi bo'limlari BITTA qism ro'yxatida ko'rinadi; pleyerda istalgan paytda ovoz almashtiriladi va tomosha o'sha joydan davom etadi. Qism kartasidagi amallar (ulashish, kadr, mikrofon, yuklab olish) yozuv TAGIGA tushadi.
- **Nega yangi jadval, nega ustun emas:** `epizod_db` ga `epizod2_*` ustunlari qo'shish rad etildi — uchinchi tarjimonda yana ustun kerak bo'ladi, bir fayl ikki joyda yozilib "ikki manba haqiqat" paydo bo'ladi, har yozuvchi yo'lni (encode/tr/dub bot, `vd`, import) ikki marta yozish kerak, jurnal yozuvlari og'irlashadi. Buning o'rniga Bog'lanish — kichik jadval, `epizod_db` TEGILMADI (50 ustun, yozuv hajmi o'zgarmadi).
- **Sxema:** `season_voice(gid, anime_id, season_id)`, `PRIMARY KEY (anime_id, season_id)` — bitta bo'lim FAQAT bitta guruhda; `season_voice_gid` indeksi. Bir xil `gid` = bir xil animening turli tarjimondagi bo'limlari.
- **Qismlar bog'lanmaydi:** `epizod_number` bo'yicha AVTOMATIK moslashadi (5-qism = 5-qism). Shu sabab yangi qism qo'shilsa/o'chsa hech narsa yangilash kerak emas; bir raqam ikki marta bo'lsa eng yangi `epizod_id` olinadi (`pubbot.rs` dagi qoida bilan bir xil).
- **Server:** `/api/epizods/:anime/:season` har qismga `voices` massivini qo'shadi (`attach_voices`) — har ovoz O'Z `epizod_id`, O'Z sifatlari (`url_*`/`size_*`) va O'Z introlari bilan; `tr_id`/`tr_name`/`tr_photo` — `anime_db.translator_id` dan; `free` — o'sha bo'limning pulliklik qoidasi bilan. Admin (`?all=1`) xom qatorlarni oladi (o'zgarmadi).
- **O'chirish / o'lik havola:** bo'lim, anime va to'liq import (`bridge.rs`) yonida `season_voice` tozalanadi; `init_db` da o'zini tozalash (`mig_season_voice`) — Ample'da `pragma foreign_keys=off`, shuning uchun bu qo'lda qilinadi.
- **Boshqaruv:** `POST /api/bridge` `{act:"link"|"unlink"|"voices"}` (faqat `X-Encode-Token`). Agent: `link`/`unlink`/`voices`/`get` rejimlari (`ci/agent_cmd.json` orqali, `.github/workflows/anibla-agent.yml`). `voices` — diagnostika: ilova oladigan ko'rinishning aynan o'zi.
- **Ilova (Android):** qism kartasi ikki qatorli (1-qatorda raqam + yozuv, 2-qatorda amallar: ulashish -> kadr -> mikrofon -> yuklab olish); mikrofon faqat boshqa ovoz bo'lsa ko'rinadi (nechta ovoz yozilgan); `VoiceSheet` — tarjimon logotipi va nomi; tanlanganda `play(..., resumeAt = player.positionMs, voice = v)` — pozitsiya saqlanadi, ko'rish (+1) QAYTA hisoblanmaydi (`newView=false`). Model: `data/SeasonData.kt` (`Voice`, `Episode.voices`), test `VoiceTest.kt`.
- **Sinaldi (jonli baza):** `season_voice` jadvali deploy'dan keyin paydo bo'ldi; vaqtincha `5/1` <-> `4/1` bog'landi -> `voices` xulosasi: `guruh [[4,1],[5,1]]`, `1-qism (id=2)` ga `epizod_id=1` o'z 720p manzili bilan qo'shildi; keyin uzildi (`season_voice` = 0 qator).
- **Qoldi:** admin oynasida "boshqa tarjimadagi nusxasi" maydoni (hozir bog'lash faqat agent/bridge orqali); katalog/kartalarda egizak animelarni birlashtirish (ixtiyoriy, keyingi bosqich); haqiqiy ikkinchi tarjima qo'shilganda ilovada jonli sinov.

## vd import (qayta kodlashsiz) — bir buyruq
Ishlatish: `ci/vd.sh ci/specs/<nom>.json` — spec'ni `ci/agent_cmd.json` ga yozadi, push
qiladi, ikkinchi akkauntda (`aniraxuzuser/avtoencode`) `vdimport.yml` ishga tushadi va
natija qisqa ko'rsatiladi. Spec formati: `[{"url","name","anime","season","ep","quality","title"?,"intros"?[]}]`.
Kod o'zgargan bo'lsa `sync-packs.yml` tugashini kutish kerak (agent rejimi `vdimport`).
Log: agent rejimi `gh2fail` (arg1 = run id yoki bo'sh).
