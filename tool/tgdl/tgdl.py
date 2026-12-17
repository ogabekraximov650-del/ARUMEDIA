#!/usr/bin/env python3
"""UZ: Telegram havolalarini yuklab, ASOSIY akkauntning "Saqlangan xabarlar"iga o'tkazadi.

Panel botidagi "⬇️ TG Download" bo'limi: admin havola(lar) yuboradi — worker ularni `tgdl_q` navbatiga
qo'yadi va shu workflow'ni ishga tushiradi (`tgdl.yml`, ikkinchi akkaunt repoda ishlaydi). Bu skript:
  1. `/api/tgdl/claim` bilan navbatdan BITTA havola oladi (bo'sh — tamom);
  2. havolani ochishni AVVAL asosiy akkaunt (session.enc -> pyro_session) bilan, so'ng har bir
     yuklovchi sessiya (pool/*.enc -> dl_*.session) bilan KETMA-KET urinib ko'radi;
  3. havola qaysi akkauntda ochilsa, O'SHA akkaunt KONTEKSTIDA yuklab olinadi va yuboriladi:
     asosiy akkaunt ochgan bo'lsa — to'g'ridan-to'g'ri "me" (Saqlangan xabarlar)ga; yuklovchi akkaunt
     ochgan bo'lsa — u faylni asosiy akkauntga yuboradi, asosiy sessiya esa uni "me" ga o'tkazadi;
  4. natija `/api/tgdl/report` bilan adminga boradi; skript navbat bo'shaguncha davom etadi.

Holatlar (try_account): "ok" — muvaffaqiyat; "no" — bu akkaunt ocholmadi (keyingisi sinaladi);
"open" — ochdi-yu yukladi, lekin yuborishda xato (keyingi akkaunt ham sinalmaydi, chunki fayl allaqachon bor);
"big" — hajm 2 GB chegarasidan oshdi."""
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
from pyrogram.enums import MessageMediaType

API = os.environ["API_BASE"].rstrip("/")
TOKEN = "".join(os.environ["ENCODE_TOKEN"].split())
HERE = Path(__file__).resolve().parent
MAIN = "pyro_session"  # asosiy akkaunt sessiyasi (session.enc dan ochiladi)
WORK = HERE / "work"
MAX_MB = int(os.environ.get("MAX_MB", "1900"))  # DM orqali yuborish chegarasi (2 GB cheklovi)
PART_RE = re.compile(r"(?:https?://(?:t|telegram)\.me|t\.me)/([\w@./-]+)/(\d+)")


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def call(path, body=None):
    req = urllib.request.Request(f"{API}{path}", data=json.dumps(body or {}).encode(), method="POST",
                                 headers={"X-Encode-Token": TOKEN, "Content-Type": "application/json",
                                          "User-Agent": "arumediatv-tgdl"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read() or b"{}")


def session_field(session_file: str, col: str) -> int:
    try:
        c = sqlite3.connect(f"file:{session_file}?mode=ro", uri=True)
        return int(c.execute(f"SELECT {col} FROM sessions").fetchone()[0] or 0)
    except Exception:  # noqa: BLE001
        return 0


def api_id_of(base: str) -> int:
    return session_field(f"{HERE / base}.session", "api_id")


def main_uid_of() -> int:
    return session_field(f"{HERE / MAIN}.session", "user_id")


def pool_files():
    # dl_*.session — "Yuklovchi sessiyalar" (tool/encode/pool/*.enc shifrdan ochilgan akkauntlar).
    return sorted(HERE.glob("dl_*.session"))


def parse_link(link: str):
    """Havola -> (chat, msg_id). t.me/c/<id>/<msg> -> -100<id>; t.me/<username>/<msg>."""
    m = PART_RE.search(link)
    if not m:
        return None, None
    chat, msg = m.group(1), int(m.group(2))
    if chat.startswith("c/"):
        raw = chat[2:].strip("/")
        if not raw.isdigit():
            return None, None
        return int(f"-100{raw}"), msg
    if chat.startswith("+") or "/" in chat or not chat:
        return None, None
    return chat, msg


def why(ex) -> str:
    return str(ex).replace("\n", " ")[:180]


async def try_account(name, base, api_id, api_hash, chat_id, msg_id, link, main_uid):
    """Bitta akkaunt: ochish -> yuklash -> Saqlangan xabarlariga o'tkazish.
    Qaytaradi: (holat, main_uid). holat: ok | no | open (xato matni ko'rsatiladi) | big."""
    cl = Client(base, api_id=api_id_of(base) or api_id, api_hash=api_hash, no_updates=True)
    try:
        async with cl:
            me = await cl.get_me()
            is_main = base == MAIN
            if is_main:
                main_uid = me.id
            try:
                msgs = await cl.get_messages(chat_id, msg_id)
            except Exception as ex:  # noqa: BLE001
                log(f"  {name}: ocholmadi ({why(ex)})")
                return "no", main_uid
            if not msgs or msgs.empty or not msgs.media or msgs.media is MessageMediaType.WEB_PAGE:
                log(f"  {name}: havolada media yo'q")
                return "no", main_uid
            # Havola OCHILDI — endi shu akkaunt kontekstida yuklab, yuboramiz.
            try:
                got = await msgs.download(file_name=str(WORK / f"dl_{msg_id}"))
                if not got:
                    raise RuntimeError("yuklab olinmadi")
                size_mb = Path(got).stat().st_size / 1024 / 1024
                log(f"  {name}: yuklandi ({size_mb:.0f} MB)")
                if size_mb > MAX_MB:
                    call("/api/tgdl/report", {"text":
                          f"\u26A0\uFE0F Fayl {size_mb:.0f} MB — yuborib bo'lmaydi (2 GB chegara): {link}\n"
                          f"  Yuklab olgan akkaunt: {me.id}"})
                    return "big", main_uid
                marker = f"tgdl#{int(time.time())}"
                cap = f"{marker} {link}"[:1024]
                if is_main:
                    # Asosiy akkauntning o'zi ochgan — to'g'ridan-to'g'ri "me" (Saqlangan xabarlar).
                    await cl.send_document("me", document=str(got), caption=cap)
                else:
                    # Yuklovchi akkaunt: faylni asosiy akkauntga yuboradi...
                    if not main_uid:
                        mcl0 = Client(MAIN, api_id=api_id, api_hash=api_hash, no_updates=True)
                        async with mcl0:
                            main_uid = (await mcl0.get_me()).id
                    await cl.send_document(main_uid, document=str(got), caption=cap)
                    # ...asosiy sessiya esa uni "me" ga o'tkazadi.
                    mcl = Client(MAIN, api_id=api_id, api_hash=api_hash, no_updates=True)
                    async with mcl:
                        async for _ in mcl.get_dialogs():
                            pass  # yuklovchi akkaunt peer keshida bo'lsin
                        found = None
                        async for m in mcl.get_chat_history(me.id, limit=10):
                            if (m.caption or "").startswith(marker) and (m.document or m.video):
                                found = m
                                break
                        if found is None:
                            raise RuntimeError("asosiy akkaunt yuklovchidan faylni topmadi")
                        await mcl.copy_message("me", me.id, found.id)
                call("/api/tgdl/report", {"text":
                      f"\u2705 Saqlangan xabarlariga qo'yildi ({size_mb:.0f} MB): {link}\n"
                      f"  Yuklagan akkaunt: {me.id}"})
                log("  saqlangan xabarlarga yuborildi")
                return "ok", main_uid
            except Exception as ex:  # noqa: BLE001  (ochdi, lekin yuklash/yuborishda xato)
                w = why(ex)
                log(f"  {name}: ochdi, lekin xato ({w})")
                call("/api/tgdl/report", {"text":
                      f"\u274C Fayl yuklanmadi/yuborilmadi ({w}): {link}\n"
                      f"  Ochgan akkaunt: {me.id}"})
                return "open", main_uid
    except Exception as ex:  # noqa: BLE001  (sessiya ochilmadi, akkaunt band/bloklangan)
        log(f"  {name}: sessiya ishlamadi ({why(ex)})")
        return "no", main_uid


async def main() -> int:
    WORK.mkdir(exist_ok=True)
    pyrogram.utils.MIN_CHANNEL_ID = -1009999999999
    api_id = int(os.environ["TG_API_ID"])
    api_hash = os.environ["TG_API_HASH"]
    pool = pool_files()
    main_uid = main_uid_of()
    log(f"asosiy akkaunt: {'bor' if (HERE / f'{MAIN}.session').exists() else 'YOQ'}, "
        f"yuklovchi sessiyalar: {len(pool)} ta")

    while True:
        st = call("/api/tgdl/claim")
        link = (st or {}).get("link") or ""
        if not link:
            log("navbat bo'sh — tamom")
            return 0
        log(f"havola: {link}")
        chat_id, msg_id = parse_link(link)
        if chat_id is None:
            call("/api/tgdl/report", {"text": f"\u274C Havola o'qilmadi: {link}"})
            continue

        attempts = []
        order = [("asosiy", MAIN)] + [(f.stem, str(f.with_suffix(""))) for f in pool]
        for name, base in order:
            if not Path(f"{base}.session").exists():
                attempts.append(f"{name}: sessiya yo'q")
                continue
            state, main_uid = await try_account(name, base, api_id, api_hash, chat_id, msg_id, link, main_uid)
            if state == "ok":
                attempts = None
                break
            if state in ("open", "big"):
                attempts = None
                break  # havola ochilgan edi — boshqa akkauntni sinashning ma'nosi yo'q
            attempts.append(f"{name}: ocholmadi")
        if attempts is not None:
            call("/api/tgdl/report", {"text":
                  f"\u274C Hech bir akkaunt havolani ocholmadi: {link}\n" +
                  "\n".join(f"  \u2022 {a}" for a in attempts)})
        try:
            for f in WORK.glob(f"dl_{msg_id}*"):
                f.unlink()
        except OSError:
            pass
    return 0


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
