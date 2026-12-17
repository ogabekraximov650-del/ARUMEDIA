#!/usr/bin/env python3
"""UZ: Telegram havolalaridagi xabarlarni YUKLAB OLIB, ASL KO'RINISHIDA havola yuborilgan
BOT CHATIGA yuboradi.

Panel botidagi "⬇️ TG Download" bo'limi: admin havola(lar) yuboradi — worker ularni `tgdl_q` navbatiga
qo'yadi va shu workflow'ni ishga tushiradi (`tgdl.yml`, ikkinchi akkaunt repoda ishlaydi). Bu skript:
  1. `/api/tgdl/claim` bilan navbatdan BITTA havola oladi (bo'sh — tamom) + bot username'i;
  2. havolani ochishni AVVAL asosiy akkaunt (session.enc -> pyro_session) bilan, so'ng har bir
     yuklovchi sessiya (pool/*.enc -> dl_*.session) bilan KETMA-KET urinib ko'radi;
  3. havola qaysi akkauntda ochilsa, o'sha YUKLAB OLADI va XUDDI O'ZIDEK — o'sha turi, o'lchamlari,
     THUMBNAIL va ASL IZoHI bilan — kodlash BOTI chatiga yuboradi;
  4. `/api/tgdl/deliver` orqali worker bot nusxani AYNAN HAVOLA YUBORILGAN admin chatiga ko'chiradi va
     bot chatidagi asl xabarni o'chiradi (fayl faqat adminning bot chatida ko'rinadi);
  5. natija `/api/tgdl/report` bilan adminga boradi; skript navbat bo'shaguncha davom etadi."""
import asyncio
import json
import os
import re
import sqlite3
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

import pyrogram
from pyrogram import Client
from pyrogram.enums import MessageMediaType

API = os.environ["API_BASE"].rstrip("/")
TOKEN = "".join(os.environ["ENCODE_TOKEN"].split())
HERE = Path(__file__).resolve().parent
MAIN = str(HERE / "pyro_session")  # asosiy akkaunt sessiyasi (session.enc dan ochiladi) — mutlaq yo'l
WORK = HERE / "work"
MAX_MB = int(os.environ.get("MAX_MB", "1900"))  # botga yuborish chegarasi (2 GB Telegram cheklovi)
PART_RE = re.compile(r"(?:https?://(?:t|telegram)\.me|t\.me)/([\w@./-]+)/(\d+)")


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def call(path, body=None):
    req = urllib.request.Request(f"{API}{path}", data=json.dumps(body or {}).encode(), method="POST",
                                 headers={"X-Encode-Token": TOKEN, "Content-Type": "application/json",
                                          "User-Agent": "arumediatv-tgdl"})
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            return json.loads(r.read() or b"{}")
    except urllib.error.HTTPError as ex:
        # Xato TANASINI ham ko'rsatamiz — aks holda haqiqiy sabab (masalan Telegram
        # copyMessage xatosi) ko'rinmay, faqat "HTTP Error 500" deyiladi.
        detail = ""
        try:
            detail = ex.read().decode(errors="replace").strip()[:200]
        except Exception:  # noqa: BLE001
            pass
        raise RuntimeError(f"worker {ex.code}: {detail or ex}") from ex


def session_field(session_file: str, col: str) -> int:
    try:
        c = sqlite3.connect(f"file:{session_file}?mode=ro", uri=True)
        return int(c.execute(f"SELECT {col} FROM sessions").fetchone()[0] or 0)
    except Exception:  # noqa: BLE001
        return 0


def api_id_of(base: str) -> int:
    return session_field(f"{base}.session", "api_id")


def pool_files():
    # dl_*.session — "Yuklovchi sessiyalar" (tool/encode/pool/*.enc shifrdan ochilgan akkauntlar).
    return sorted(HERE.glob("dl_*.session"))


def parse_link(link: str):
    """Havola -> (chat, msg_id). Turli shakllar:
    t.me/c/<id>/<msg> | t.me/c/<id>/<top>/<msg> (albom, ?single bilan) -> -100<id>, oxirgi msg;
    t.me/<username>/<msg> | t.me/<username>/<top>/<msg> -> username, oxirgi msg."""
    m = re.search(r"(?:https?://(?:t|telegram)\.me|t\.me)/(.+)", link)
    if not m:
        return None, None
    rest = m.group(1).split("?")[0].split("#")[0].strip("/")
    parts = [p for p in rest.split("/") if p]
    if len(parts) < 2 or not parts[-1].isdigit():
        return None, None
    msg = int(parts[-1])
    if parts[0] == "c":
        # Yopiq kanal: c/<chat_id>[/top]/<msg>
        if len(parts) < 3 or not parts[1].isdigit():
            return None, None
        return int(f"-100{parts[1]}"), msg
    if parts[0].startswith("+") or "/" in parts[0]:
        return None, None
    # Ochiq kanal/username: <username>[/top]/<msg>
    return parts[0], msg


def why(ex) -> str:
    return str(ex).replace("\n", " ")[:180]


async def thumb_of(cl, msgs) -> str | None:
    """Xabarning thumbnailini yuklab olish (video/fayl uchun). Bo'lmasa/olmasa — None."""
    try:
        t = getattr(msgs.video or msgs.document or msgs.animation, "thumbnail", None)
        if not t or not getattr(t, "file_id", ""):
            return None
        p = await cl.download(file_id=t.file_id, file_name=str(WORK / f"th_{int(time.time())}"))
        return str(p) if p else None
    except Exception:  # noqa: BLE001
        return None


async def send_as_original(cl, to: str, path: str, msgs, thumb):
    """Yuklab olingan faylni ASL XABAR kabi yuboradi: o'sha turi, o'lchamlari, THUMBNAIL va ASL IZoHI bilan.
    Qaytaradi: yuborilgan xabar (yoki None)."""
    cap = msgs.caption or ""
    if msgs.video:
        return await cl.send_video(to, video=path, caption=cap,
                                   width=msgs.video.width or 0, height=msgs.video.height or 0,
                                   duration=msgs.video.duration or 0, supports_streaming=True,
                                   file_name=msgs.video.file_name or Path(path).name,
                                   thumb=thumb)
    if msgs.animation:
        return await cl.send_animation(to, animation=path, caption=cap, thumb=thumb,
                                       width=msgs.animation.width or 0, height=msgs.animation.height or 0,
                                       duration=msgs.animation.duration or 0)
    if msgs.photo:
        return await cl.send_photo(to, photo=path, caption=cap)
    if msgs.audio:
        return await cl.send_audio(to, audio=path, caption=cap,
                                   duration=msgs.audio.duration or 0,
                                   title=msgs.audio.title or None,
                                   performer=msgs.audio.performer or None,
                                   file_name=msgs.audio.file_name or Path(path).name,
                                   thumb=thumb)
    if msgs.voice:
        return await cl.send_voice(to, voice=path, caption=cap,
                                   duration=msgs.voice.duration or 0)
    if msgs.document:
        return await cl.send_document(to, document=path, caption=cap, thumb=thumb,
                                      file_name=msgs.document.file_name or Path(path).name)
    return await cl.send_document(to, document=path, caption=cap)


async def try_account(name, base, api_id, api_hash, chat_id, msg_id, link, bot):
    """Bitta akkaunt: havolani ochish -> YUKLASH -> asl ko'rinishida BOTGA yuborish -> adminga yetkazish.
    Qaytaradi: (holat, sabab). holat: ok | no | big | err."""
    cl = Client(base, api_id=api_id_of(base) or api_id, api_hash=api_hash, no_updates=True)
    try:
        async with cl:
            me = await cl.get_me()
            log(f"  {name}: akkaunt {me.id}")
            try:
                msgs = await cl.get_messages(chat_id, msg_id)
            except Exception as ex:  # noqa: BLE001
                w = why(ex)
                log(f"  {name}: ocholmadi ({w})")
                return "no", w
            if not msgs or msgs.empty:
                log(f"  {name}: xabar topilmadi")
                return "no", "xabar topilmadi (havola eski/o'chirilgan bo'lishi mumkin)"
            if not msgs.media or msgs.media is MessageMediaType.WEB_PAGE:
                log(f"  {name}: havolada media yo'q")
                return "no", "havolada media yo'q (matn xabar)"
            # Havola OCHILDI. ALBOM bo'lsa (bir postda 4-5 fayl) — HAMMASINI olamiz.
            try:
                group = [msgs]
                if getattr(msgs, "media_group_id", None):
                    try:
                        group = await cl.get_media_group(chat_id, msg_id) or [msgs]
                    except Exception:  # noqa: BLE001  (albom olinmasa — kamida o'sha bitta fayl)
                        group = [msgs]
                sent_ids = []
                total_mb = 0.0
                for i, m in enumerate(group):
                    if not m or m.empty or not m.media or m.media is MessageMediaType.WEB_PAGE:
                        continue
                    got = await m.download(file_name=str(WORK / f"dl_{msg_id}_{i}"))
                    if not got:
                        raise RuntimeError(f"yuklab olinmadi ({i + 1}-fayl)")
                    size_mb = Path(got).stat().st_size / 1024 / 1024
                    total_mb += size_mb
                    log(f"  {name}: yuklandi ({i + 1}/{len(group)}, {size_mb:.0f} MB)")
                    if size_mb > MAX_MB:
                        call("/api/tgdl/report", {"text":
                              f"\u26A0\uFE0F {i + 1}-fayl {size_mb:.0f} MB — yuborib bo'lmaydi (2 GB chegara), o'tkazib yuborildi: {link}"})
                        continue
                    thumb = await thumb_of(cl, m)
                    sent = await send_as_original(cl, bot, str(got), m, thumb)
                    if not sent:
                        raise RuntimeError(f"botga yuborilmadi ({i + 1}-fayl)")
                    sent_ids.append(sent.id)
                if not sent_ids:
                    raise RuntimeError("yuboriladigan fayl yo'q")
                # Bot chatidagi xabarlarni adminga (havola yuborilgan chatga) ko'chirish.
                d = call("/api/tgdl/deliver", {"from": me.id, "msgs": sent_ids})
                if not d.get("ok"):
                    raise RuntimeError(f"adminga ko'chirilmadi: {json.dumps(d, ensure_ascii=False)[:120]}")
                call("/api/tgdl/report", {"text":
                      f"\u2705 Yuklab yuborildi ({len(sent_ids)} ta fayl, jami {total_mb:.0f} MB, asl ko'rinishida): {link}\n"
                      f"  Yuklagan akkaunt: {me.id}"})
                log("  adminga yetkazildi")
                return "ok", ""
            except Exception as ex:  # noqa: BLE001
                w = why(ex)
                log(f"  {name}: ochdi, lekin yuborishda xato ({w})")
                call("/api/tgdl/report", {"text":
                      f"\u274C Fayl yuborilmadi ({w}): {link}\n"
                      f"  Ochgan akkaunt: {me.id}"})
                return "err", w
    except Exception as ex:  # noqa: BLE001  (sessiya ochilmadi, akkaunt band/bloklangan)
        w = why(ex)
        log(f"  {name}: sessiya ishlamadi ({w})")
        return "no", f"sessiya ishlamadi: {w}"


async def main() -> int:
    WORK.mkdir(exist_ok=True)
    pyrogram.utils.MIN_CHANNEL_ID = -1009999999999
    api_id = int(os.environ["TG_API_ID"])
    api_hash = os.environ["TG_API_HASH"]
    pool = pool_files()
    log(f"asosiy akkaunt: {'bor' if Path(f'{MAIN}.session').exists() else 'YOQ'}, "
        f"yuklovchi sessiyalar: {len(pool)} ta")

    while True:
        st = call("/api/tgdl/claim")
        link = (st or {}).get("link") or ""
        bot = (st or {}).get("bot") or ""
        if not link:
            log("navbat bo'sh — tamom")
            return 0
        if not bot:
            call("/api/tgdl/report", {"text": f"\u274C Bot username'i olinmadi — yuborib bo'lmadi: {link}"})
            continue
        log(f"havola: {link} (bot: {bot})")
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
            state, reason = await try_account(name, base, api_id, api_hash, chat_id, msg_id, link, bot)
            if state in ("ok", "big", "err"):
                attempts = None
                break  # havola ochilgan edi — boshqa akkauntni sinashning ma'nosi yo'q
            attempts.append(f"{name} ({reason})")
        if attempts is not None:
            call("/api/tgdl/report", {"text":
                  f"\u274C Hech bir akkaunt havolani ocholmadi: {link}\n" +
                  "\n".join(f"  \u2022 {a}" for a in attempts)})
        try:
            for f in WORK.glob(f"dl_{msg_id}*"):
                f.unlink()
            for f in WORK.glob("th_*"):
                f.unlink()
        except OSError:
            pass
    return 0


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
