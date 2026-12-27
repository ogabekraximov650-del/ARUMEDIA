# AniBla agent (vaqtincha kod yordamchisi tizimi)

Bu tizim kod yordamchisiga (agent) ARUMEDIA TV ilovasini **GitHub Actions orqali** boshqarish imkonini beradi. Runner'da tarmoq ochiq, shuning uchun AniBla API'si va worker bridge'iga so'rovlar shu yerdan ketadi.

## Ishga tushirish

`ci/agent_cmd.json` faylini tahrirlab **main** branchga push qilish kifoya:

```json
{"mode": "posterfix", "arg1": "13", "arg2": "1", "ts": 63}
```

- `mode` — buyruq rejimi (quyida ro'yxati)
- `arg1`, `arg2`, `arg3` — rejim argumentlari
- `ts` — **har safar oshirilishi shart** (eski buyruq qayta ishga tushmasin)
- `workflow_dispatch` orqali ham qo'lda ishga tushirish mumkin (mode/arg1/arg2/arg3 inputlari)

Workflow: `.github/workflows/anibla-agent.yml` (push `ci/agent_cmd.json` o'zgarganda ishlaydi).

## Rejimlar (tool/agent/anibla_agent.py)

| Rejim | Vazifasi |
|---|---|
| `probe` | Token ulash + qidiruv sinovi |
| `show <slug> [fasl]` | AniBla fasllari/qismlari + har qismning video manzili |
| `epq <slug> <fasl> [oraliq]` | Qismlarni navbatga qo'yish (bitta fasl) |
| `batch <slug> <oraliq> <a/s/n>` | Qismlar oraliqini maqsadli bo'limga navbatga qo'yish |
| `movie <slug> <a/s/n>` | Filmni navbatga qo'yish |
| `addanime <q> <yil> [yosh]` | AniBla filmini to'liq qo'shish: rasmlar vd omborga yuklanadi (anime faqat nom+poster, bo'limda to'liq ma'lumot) → bo'lim → navbat |
| `addbolim <q> <anime_id[/yil]> [dry]` | Mavjud animega AniBla filmini **faqat bo'lim** qilib qo'shish (poster + maydonlar, `turi=Film`); film/qism navbatga qo'yilmaydi. `dry` — faqat tekshiruv |
| `addanimeonly <q> <yil> [dry]` | Yangi anime (**faqat nom + poster**) va bitta bo'lim (poster + to'liq ma'lumot, `turi=Film`) qo'shadi; film/qism navbatga qo'yilmaydi. `dry` — faqat tekshiruv |
| `posterfix <anime_id> <tarjimon_id>` | Posterni yuklab olib **vd omborga** (Telegram kanal) yuklash + photo_url, tarjimon, maydonlarni tuzatish |
| `meta <q>` | AniBla to'liq ma'lumot (ITEM/SLUG/KEYS/UZ/MOVIE/MFIELDS) |
| `checkdur <slug> <fasl>` | Har qismning real davomiyligi (filler aniqlash) |
| `unqueue "a/s/oraliq"` | Navbatdan olib tashlash |
| `clean <oraliq>` | Qismlarni to'liq tozalash (navbat + baza + kanal) |
| `purge <oraliq> <anime>` | Qismlarni bazadan o'chirish |
| `tgclean` | Junk fayllarni Telegram sessiya bilan o'chirish |
| `sql <query>` | Bitta SELECT/UPDATE (`sqlq` akti) |
| `sqlall <JSON massiv>` | So'rovlalar ro'yxati ketma-ket |
| `imgtest <nom>` | vd rasm berish yo'lini tekshirish (vdinfo + vdbin) |
| `jobs`, `stat`, `epstat`, `queue`, `unstick`, `kick`, `info` | Navbat/holat buyruqlari |
| `peakq`, `peakspeed` | AniPeak qismlarini navbatga qo'yish |

`addanime` ish tartibi (masalan, «Laputa samoviy saroy»): AniBla qidiruvi → detail (movies/ yoki series/, JWT bilan) → poster vd omborga (`vdsmall`, `anime_<ms>.jpg`, `ready` tekshiriladi) → anime (faqat nom+poster, bare nom) → bo'lim 1 «Film» (to'liq ma'lumot: yil, studiya, rejissyor, janrlar, davlat, holati, yosh, tarjimon Anibla.uz, tavsif; nomi anime nomi bilan bir xil; posteri ham shu vd nomi) → film video manzili → `queue`.

## Bridge (POST `/api/bridge`, sarlavha `X-Encode-Token`)

Worker'dagi boshqaruv nuqtasi — aktlar: `anime`, `season`, `queue`, `status`, `token`, `peak_*`, `anime_list`, `empty`, `epstat`, `unqueue`, `jobs`, `purge_run`, `tgfiles`, `anime_upd`, `sqlq`, **`vdsmall`**, **`vdinfo`**, **`vdbin`.

- `sqlq` — faqat SELECT (LIMIT majburiy) va UPDATE; `;`, `--`, `/*` bloklangan
- `vdsmall {name, b64}` — rasmni (≤18 MiB, `.jpg/.png/.webp`, ommaviy nom) worker **o'zi shifrlab** vd kanaliga (Telegram) yuklaydi, `vd_queue` → `ready`
- `vdinfo {names}` / `vdbin {name}` — rasmlar holatini va baytlarini tekshirish

## Rasmlar saqlash tizimi (vd)

Posterslar/profil rasmlari **shifrlangan holda Telegram kanalida** turadi:

1. Rasm `anime_<ms>.jpg` nomi bilan `vdsmall` orqali yuklanadi
2. `vd_queue` jadvalida `state='ready'`, kalit 64-hex (AES-256-CTR)
3. Ilova rasmni `/api/vd/imginfo` → `/api/vd/img/<nom>` orqali oladi (sessiya yoki ilova imzosi bilan)
4. `anime_db.photo_url` / `season_db.photo_url` — **bare nom** saqlanadi

## Maxfiylik

- `X-Encode-Token` — repo secret (ENCODE_TOKEN), kodda yozilmaydi
- AniBla JWT: `tool/agent/jwt.enc` (AES-256-CBC, kalit — ENCODE_TOKEN)
- Ikkinchi GitHub akkaunt tokeni: `tool/agent/gh2.enc`
- Telegram sessiya: `tool/encode/session.enc` (tgclean uchun)
- Run oxirida barcha ochilgan fayllar o'chiriladi

## Anime 13 — «Soniyasiga 5 santimetr» (2007, film)

- Poster: `anime_1796817554056.jpg` — vd kanalida, `ready` (93 578 bayt)
- Tarjimon: id=1 «Anibla.uz Birinchi uz Fandub!»
- Anime yozuvi: faqat nom + poster (davlat/janr/tavsif bo'sh)
- Bo'lim 1: nomi «Soniyasiga 5 santimetr», studiya Comix Wave Films, rejissyor Makoto Shinkai, janr Drama/Romantika, yil 2007, turi Film, holati Tugallangan, to'liq o'zbekcha tavsif
- Film qismi: navbatda yuklangan (AniBla `movies/<slug>` manzili)

## VAQTINCHA

- Bu fayl, agent workflow, `jwt.enc`, `gh2.enc` va bridge agent-aktlari keyinroq (xavfsizlik uchun) o'chirilishi mumkin — foydalanuvchi aytganda
- AniBla JWT muddati: exp 1796925598 (eskirsa yangilash kerak)
