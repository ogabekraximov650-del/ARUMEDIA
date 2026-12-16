#!/usr/bin/env python3
"""UZ: Bot API kanalidagi (`ANIBLA_PARTS_CH`) kerak bo'lmay qolgan asl video bo'laklarini ASOSIY Telegram hisobi bilan o'chiradi.
Bot API xabarni faqat 48 soat ichida o'chiradi, asosiy hisob esa istalgan yoshdagini. Qoidalar (xavfsizlik uchun qat'iy):
  * faqat HUJJAT va izohida "Bo'lak i/N" bo'lgan xabarlar ko'rib chiqiladi (kanaldagi boshqa narsaga tegilmaydi);
  * worker (`/api/pdel/state`) bergan ro'yxatdagi xabarlar — hali kodlanmagan asl videoning bo'laklari — O'CHIRILMAYDI;
  * MIN_AGE_H (12 soat) dan yosh xabarlar O'CHIRILMAYDI (hozir yuklanayotgan, hali yozuvga olinmagan bo'laklar);
  * `DRY_RUN=1` — faqat hisoblaydi, o'chirmaydi.
EN: Deletes part messages of the Bot-API channel that are no longer referenced (by `tg_files`) and older than MIN_AGE_H, using the MAIN account
    (the Bot API cannot delete messages older than 48 h). Only documents whose caption has "Bo'lak i/N" are touched."""
import asyncio
import json
import os
import re
import sqlite3
import sys
import time
import urllib.request
from pathlib import Path

import pyrogram
from pyrogram import Client

API = os.environ["API_BASE"].rstrip("/")
TOKEN = "".join(os.environ["ENCODE_TOKEN"].split())
SESSION = str(Path(__file__).resolve().parent / "pyro_session")
MIN_AGE_S = int(float(os.environ.get("MIN_AGE_H", "12")) * 3600)
DRY = os.environ.get("DRY_RUN", "").strip().lower() in ("1", "true", "yes", "y")
MAX_DELETE = 20000
PART_RE = re.compile(r"Bo['’ʼ]?lak\s+\d+\s*/\s*\d+")


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def call(path: str, body=None) -> dict:
    req = urllib.request.Request(f"{API}{path}", data=json.dumps(body or {}).encode(), method="POST",
                                 headers={"X-Encode-Token": TOKEN, "Content-Type": "application/json", "User-Agent": "arumediatv-partdel"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read() or b"{}")


def session_api_id() -> int:
    try:
        c = sqlite3.connect(f"file:{SESSION}.session?mode=ro", uri=True)
        return int(c.execute("SELECT api_id FROM sessions").fetchone()[0] or 0)
    except Exception:  # noqa: BLE001
        return 0


def is_part(m) -> bool:
    cap = (m.caption or "") + " " + (m.text or "")
    return bool(m.document) and bool(PART_RE.search(cap))


async def sweep_previews(app, announce_channel: int) -> int:
    """Olib tashlangan "qism lavhasi" funksiyasidan e'lon kanalida qolgan `preview.mp4` animatsiyalarini o'chiradi (faqat shu nomli animatsiya/hujjat;
    boshqa xabarga tegilmaydi). Worker lavhani yuklagach xabarni o'zi o'chirardi — bu faqat qolib ketganlar uchun tekshiruv."""
    if not announce_channel:
        return 0
    ids = []
    async for m in app.get_chat_history(announce_channel):
        media = m.animation or m.document or m.video
        if media is not None and (getattr(media, "file_name", "") or "") == "preview.mp4":
            ids.append(m.id)
    log(f"e'lon kanalida preview.mp4: {len(ids)} ta")
    n = 0
    if ids and not DRY:
        for i in range(0, len(ids), 100):
            await app.delete_messages(announce_channel, ids[i:i + 100])
            n += len(ids[i:i + 100])
            await asyncio.sleep(1.5)
    return n


async def main() -> int:
    st = call("/api/pdel/state")
    chan = int(st["channel"])
    active = {int(x) for x in st.get("active", [])}
    log(f"kanal {chan}; hozir kerak bo'lgan bo'laklar: {len(active)}")
    # Xavfsizlik to'xtatuvi: kodlash navbatida asl videoning bazadagi yozuvlari yo'q (bo'laklar
    # manzili noma'lum). Bu holatda o'chirish "keraksiz" bo'laklar ORASIDA navbatda turgan videoning
    # bo'laklari bo'lishi mumkin — hech narsa o'chirmaymiz, keyingi run yana urinadi.
    unsafe = bool(st.get("unsafe"))
    if unsafe:
        log("XAVFSIZLIK: navbatdagi asl videoning tg_files yozuvi yo'q — bu safar bo'laklar o'chirilmadi")
    pyrogram.utils.MIN_CHANNEL_ID = -1009999999999
    api_id = session_api_id() or int(os.environ["TG_API_ID"])
    app = Client(SESSION, api_id=api_id, api_hash=os.environ["TG_API_HASH"], no_updates=True)
    stats = {"scanned": 0, "other": 0, "keep": 0, "young": 0}
    victims = []
    async with app:
        async for _ in app.get_dialogs():  # kanal peer keshida bo'lsin
            pass
        now = time.time()
        async for m in app.get_chat_history(chan):
            stats["scanned"] += 1
            if not is_part(m):
                stats["other"] += 1
            elif m.id in active:
                stats["keep"] += 1
            elif now - m.date.timestamp() < MIN_AGE_S:
                stats["young"] += 1
            else:
                victims.append(m.id)
        log(f"ko'rildi {stats['scanned']}: boshqa {stats['other']}, kerak {stats['keep']}, yangi {stats['young']}, o'chiriladigan {len(victims)}")
        if len(victims) > MAX_DELETE:
            log(f"XATO: o'chiriladigan juda ko'p ({len(victims)}) — to'xtadim (xavfsizlik chegarasi {MAX_DELETE})")
            return 1
        deleted = 0
        try:
            deleted += await sweep_previews(app, int(st.get("announce_channel") or 0))
        except Exception as ex:  # noqa: BLE001  (e'lon kanalini ko'ra olmasa ham asosiy tozalash ishlayveradi)
            log("preview.mp4 tozalash o'tkazib yuborildi:", ex)
        if victims and unsafe:
            log("o'chirish to'xtatildi (unsafe) — hech narsa o'chirilmadi")
        elif victims and not DRY:
            for i in range(0, len(victims), 100):
                part = victims[i:i + 100]
                n = await app.delete_messages(chan, part)
                deleted += n if isinstance(n, int) and n > 0 else 0
                log(f"  o'chirildi: {deleted}/{len(victims)}")
                await asyncio.sleep(1.5)
        elif victims:
            log("DRY_RUN — hech narsa o'chirilmadi")
    try:
        call("/api/pdel/report", {"deleted": deleted, "scanned": stats["scanned"]})
    except Exception as ex:  # noqa: BLE001
        log("hisobot yuborilmadi:", ex)
    log("tayyor")
    return 0


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
