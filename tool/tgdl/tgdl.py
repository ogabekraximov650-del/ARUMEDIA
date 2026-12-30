#!/usr/bin/env python3
"""UZ: Telegram havolalaridagi xabarlarni YUKLAB OLIB, ASL KO'RINISHIDA havola yuborilgan
BOT CHATIGA yuboradi. BOT USERNAME rejimi: tanlangan akkaunt o'sha bot chatidagi BARCHA fayllarni yuklaydi.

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
import base64
import http.client
import json
import os
import re
import sqlite3
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from urllib.parse import urlsplit

import pyrogram
from pyrogram import Client
from pyrogram.enums import MessageMediaType
from pyrogram.errors import FloodWait

API = os.environ["API_BASE"].rstrip("/")
TOKEN = "".join(os.environ["ENCODE_TOKEN"].split())
HERE = Path(__file__).resolve().parent
MAIN = str(HERE / "pyro_session")  # asosiy akkaunt sessiyasi (session.enc dan ochiladi) — mutlaq yo'l
WORK = HERE / "work"
MAX_MB = int(os.environ.get("MAX_MB", "1900"))  # botga yuborish chegarasi (2 GB Telegram cheklovi)
PART_RE = re.compile(r"(?:https?://(?:t|telegram)\.me|t\.me)/([\w@./-]+)/(\d+)")


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def _call_raw(path, body=None):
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


def report(text: str) -> None:
    """Adminga natija yozish. Xato bo'lsa ham ishni TO'XTATMAYDI (avval run shu yerda yiqilardi)."""
    try:
        call("/api/tgdl/report", {"text": text})
    except Exception as ex:  # noqa: BLE001
        log(f"report yuborilmadi: {why(ex)}")


_prog_at = {"t": 0.0}
_prog_last = {"t": 0.0, "done": 0}


def prog(stage: str, done: int, total: int, tag: str = "") -> None:
    """Jarayonni (yuklab olish / yuklash foizini) worker'ga yozadi — 3 soniyada bir marta.
    Panel botidagi "Holat" tugmasi shu qiymatdan progress-bar chiqaradi."""
    if total <= 0:
        return
    now = time.time()
    pct = int(done * 100 / total)
    if now - _prog_at["t"] < 3 and pct < 100:
        return
    _prog_at["t"] = now
    mb = 1048576.0
    # Tezlik: oldingi o'lchovdan beri o'tgan hajm / vaqt (MB/s).
    speed = 0.0
    dt = now - _prog_last["t"]
    if total > 1048576 and dt > 0.5 and done >= _prog_last["done"]:
        speed = (done - _prog_last["done"]) / dt / mb
    _prog_last["t"] = now
    _prog_last["done"] = int(done)
    arrow = "\u2b07\ufe0f" if stage == "download" else "\u2b06\ufe0f"
    what = "yuklab olinmoqda" if stage == "download" else "yuklanmoqda"
    # GITHUB LOG: foiz va tezlik Actions run logida ham ko'rinsin (foydalanuvchi talabi).
    log(f"{arrow} {what}: {pct}% ({done / mb:.0f}/{total / mb:.0f} MB) \u00b7 {speed:.1f} MB/s")
    try:
        _call_raw("/api/tgdl/progress", {"stage": stage, "pct": pct, "done": int(done),
                                         "total": int(total), "tag": tag,
                                         "speed": round(speed, 2)})
    except Exception:  # noqa: BLE001
        pass


def prog_cb(stage: str, tag: str):
    """Pyrogram `progress` callback'i: (current, total)."""
    def cb(current: int, total: int) -> None:
        prog(stage, current, total, tag)
    return cb


def r2_put(url: str, path: str, tag: str) -> int:
    """Faylni R2'ga imzolangan PUT havolasi bilan yozadi; 8 MB bo'laklab, jarayonni yozib boradi."""
    u = urlsplit(url)
    total = Path(path).stat().st_size
    conn = http.client.HTTPSConnection(u.netloc, timeout=3600)
    target = u.path + (("?" + u.query) if u.query else "")
    conn.putrequest("PUT", target)
    conn.putheader("Content-Length", str(total))
    conn.putheader("Content-Type", "application/octet-stream")
    conn.endheaders()
    sent = 0
    with open(path, "rb") as f:
        while True:
            chunk = f.read(8 * 1024 * 1024)
            if not chunk:
                break
            conn.send(chunk)
            sent += len(chunk)
            prog("upload", sent, total, tag)
    resp = conn.getresponse()
    resp.read()
    code = resp.status
    conn.close()
    return code


async def r2_deliver(path: str, m, chat: int, chan: int, link: str, thumb: str | None) -> bool:
    """Faylni R2'ga qo'yadi; "R2 -> Telegram yuklovchi" uni kanalga yetkazadi, bot esa kanaldan
    havola yuborilgan chatga nusxalaydi (thumbnail `thumb_b64` bilan saqlanadi)."""
    if chan == 0:
        return False
    size = Path(path).stat().st_size
    raw = Path(path).name
    name = re.sub(r"[^A-Za-z0-9._-]", "_", f"tgd_{int(time.time() * 1000)}_{raw}")[:120]
    dest = {"to": chan, "caption": (m.caption or "")[:1024], "supports_streaming": True,
            "tgd_chat": chat, "mode": "video"}
    if m.video:
        dest["file_name"] = m.video.file_name or raw
        for k, v in (("width", m.video.width), ("height", m.video.height), ("duration", m.video.duration)):
            if v:
                dest[k] = int(v)
    else:
        dest["mode"] = "document"
        dest["file_name"] = (getattr(m.document, "file_name", None) or raw) if m.document else raw
    if thumb:
        try:
            dest["thumb_b64"] = base64.b64encode(Path(thumb).read_bytes()).decode()
        except OSError:
            pass
    d = call("/api/r2/put", {"file": name, "size": size, "dest": dest})
    if not d.get("ok"):
        log(f"  R2: qator ochilmadi ({json.dumps(d, ensure_ascii=False)[:120]})")
        return False
    url = d.get("url") or ""
    if not url:
        log("  R2: multipart rejimi qo'llanmaydi — to'g'ridan-to'g'ri yuboriladi")
        return False
    code = r2_put(url, path, link)
    if code not in (200, 201):
        log(f"  R2: yuklash xatosi (HTTP {code})")
        return False
    r = call("/api/r2/ready", {"file": name, "size": size, "parts": []})
    if not r.get("ok"):
        log(f"  R2: tayyor deb belgilanmadi ({json.dumps(r, ensure_ascii=False)[:120]})")
        return False
    log("  R2'ga yuborildi — yuklovchi kanalga yetkazadi")
    return True


THUMB_MAX = 200 * 1024  # Telegram `thumb` chegarasi: 200 KB


def call(path, body=None):
    """`_call_raw` ustidagi qobiq: `report` yuborilmasa RUN YIQILMAYDI (avval shu joyda
    to'xtab qolardi — foydalanuvchi esa sababni ko'rmasdi), boshqa xatolar yuqoriga uzatiladi."""
    try:
        return _call_raw(path, body)
    except Exception as ex:  # noqa: BLE001
        if "/api/tgdl/report" in path:
            log(f"report yuborilmadi: {str(ex).replace(chr(10), ' ')[:150]}")
            return {}
        raise


async def thumb_of(cl, msgs, tag: str = "") -> str | None:
    """Xabarning thumbnailini yuklab oladi (video/animatsiya/fayl/audio).

    TOPILGAN XATO: bu yerda `.thumbnail` o'qilardi — Pyrogram 2.x da bunday maydon YO'Q
    (thumbnail'lar `.thumbs` RO'YXATIDA), shu sabab thumb har doim `None` bo'lib, video
    thumbnail'siz yuborilardi. Endi ro'yxatdan eng kattasi olinadi va fayl haqiqatan
    yuklanganiga ishonch hosil qilinadi.
    """
    media = msgs.video or msgs.animation or msgs.document or msgs.audio
    if not media:
        return None
    thumbs = list(getattr(media, "thumbs", None) or [])
    if not thumbs:
        one = getattr(media, "thumbnail", None)  # eski Pyrogram uchun zaxira
        if one:
            thumbs = [one]
    if not thumbs:
        return None

    def area(t) -> int:
        return (getattr(t, "width", 0) or 0) * (getattr(t, "height", 0) or 0)

    thumbs.sort(key=area, reverse=True)
    for i, t in enumerate(thumbs[:3]):
        fid = getattr(t, "file_id", "") or ""
        if not fid:
            continue
        name = WORK / f"th_{tag or 'x'}_{int(time.time() * 1000)}_{i}.jpg"
        try:
            got = await cl.download_media(fid, file_name=str(name))
            if not got:
                continue
            path = Path(str(got))
            size = path.stat().st_size if path.exists() else 0
            if size <= 0:
                continue
            if size > THUMB_MAX:
                log(f"  thumbnail {size // 1024} KB — 200 KB dan katta, tashlab yuboriladi")
                try:
                    path.unlink()
                except OSError:
                    pass
                continue
            return str(path)
        except Exception as ex:  # noqa: BLE001
            log(f"  thumbnail yuklanmadi: {why(ex)}")
            continue
    return None


async def send_as_original(cl, to: str, path: str, msgs, thumb, progress=None):
    """Yuklab olingan faylni ASL XABAR kabi yuboradi: o'sha turi, o'lchamlari, THUMBNAIL va ASL IZoHI bilan.
    `progress` — yuklash foizini yozish uchun callback. Qaytaradi: yuborilgan xabar (yoki None)."""
    cap = msgs.caption or ""
    if msgs.video:
        return await cl.send_video(to, video=path, caption=cap,
                                   width=msgs.video.width or 0, height=msgs.video.height or 0,
                                   duration=msgs.video.duration or 0, supports_streaming=True,
                                   file_name=msgs.video.file_name or Path(path).name,
                                   thumb=thumb, progress=progress)
    if msgs.animation:
        return await cl.send_animation(to, animation=path, caption=cap, thumb=thumb,
                                       width=msgs.animation.width or 0, height=msgs.animation.height or 0,
                                       duration=msgs.animation.duration or 0, progress=progress)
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
                                      file_name=msgs.document.file_name or Path(path).name,
                                      progress=progress)
    return await cl.send_document(to, document=path, caption=cap, progress=progress)


async def try_account(name, base, api_id, api_hash, chat_id, msg_id, link, bot, chan: int = 0, panel: int = 0):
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
                via_r2 = 0
                total_mb = 0.0
                for i, m in enumerate(group):
                    if not m or m.empty or not m.media or m.media is MessageMediaType.WEB_PAGE:
                        continue
                    got = await m.download(file_name=str(WORK / f"dl_{msg_id}_{i}"),
                                           progress=prog_cb("download", link))
                    if not got:
                        raise RuntimeError(f"yuklab olinmadi ({i + 1}-fayl)")
                    size_mb = Path(got).stat().st_size / 1024 / 1024
                    total_mb += size_mb
                    log(f"  {name}: yuklandi ({i + 1}/{len(group)}, {size_mb:.0f} MB)")
                    if size_mb > MAX_MB:
                        call("/api/tgdl/report", {"text":
                              f"\u26A0\uFE0F {i + 1}-fayl {size_mb:.0f} MB — yuborib bo'lmaydi (2 GB chegara), o'tkazib yuborildi: {link}"})
                        continue
                    thumb = await thumb_of(cl, m, tag=f"{msg_id}_{i}")
                    # A) R2 yo'li: fayl R2'ga ketadi, "R2 → Telegram" yuklovchi kanalga yetkazadi,
                    # bot esa kanaldan havola yuborilgan chatga nusxalaydi (thumbnail bilan).
                    if chan and await r2_deliver(str(got), m, panel, chan, link, thumb):
                        via_r2 += 1
                        continue
                    try:
                        sent = await send_as_original(cl, bot, str(got), m, thumb,
                                                      progress=prog_cb("upload", link))
                    except FloodWait as fw:
                        # Telegram "juda ko'p so'rov" — kutib, BIR marta qayta yuboramiz.
                        wait = int(getattr(fw, "value", 30) or 30) + 5
                        log(f"  {name}: FloodWait {wait}s — kutamiz")
                        await asyncio.sleep(wait)
                        sent = await send_as_original(cl, bot, str(got), m, thumb,
                                                      progress=prog_cb("upload", link))
                    if not sent:
                        raise RuntimeError(f"botga yuborilmadi ({i + 1}-fayl)")
                    sent_ids.append(sent.id)
                if not sent_ids and via_r2:
                    prog("done", 1, 1, link)
                    report(f"\u2705 R2'ga yuborildi ({via_r2} ta fayl, {total_mb:.0f} MB) \u2014 "
                           f"'R2 \u2192 Telegram' yuklovchi kanalga yetkazadi, bot havola yuborilgan chatga nusxalaydi: {link}")
                    log("  R2'ga topshirildi")
                    return "ok", ""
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
                prog("done", 1, 1, link)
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


async def collect_accounts(api_id: int, api_hash: str):
    """Barcha sessiyalar (asosiy + pool) ma'lumotini yig'ib worker'ga yuboradi
    (id, username, ism) — panelda akkaunt tanlash tugmalari shundan chiqadi."""
    accs = []
    order = [("asosiy", MAIN)] + [(f.stem, str(f.with_suffix(""))) for f in pool_files()]
    for name, base in order:
        if not Path(f"{base}.session").exists():
            continue
        try:
            cl = Client(base, api_id=api_id_of(base) or api_id, api_hash=api_hash, no_updates=True)
            async with cl:
                me = await cl.get_me()
                accs.append({"uid": me.id,
                             "username": me.username or "",
                             "name": " ".join(x for x in (me.first_name or "", me.last_name or "") if x) or str(me.id)})
                log(f"  akkaunt {me.id} @{me.username or '-'} ({me.first_name or ''})")
        except Exception as ex:  # noqa: BLE001
            log(f"  {name}: get_me ishlamadi ({why(ex)})")
    try:
        call("/api/tgdl/accounts", {"accounts": accs})
    except Exception as ex:  # noqa: BLE001
        log(f"accounts yuborilmadi: {why(ex)}")


async def botdump(base, api_id, api_hash, target_bot, panel_bot, uid):
    """Tanlangan akkaunt bilan bot chatidagi BARCHA fayllarni yuklab, xuddi o'zidek
    panel botiga yuboradi; worker ularni adminga ko'chiradi."""
    cl = Client(base, api_id=api_id_of(base) or api_id, api_hash=api_hash, no_updates=True)
    async with cl:
        me = await cl.get_me()
        if uid and me.id != uid:
            log(f"  tanlangan akkaunt {uid} emas, bizniki {me.id} — baribir davom etamiz")
        try:
            chat = await cl.get_chat(target_bot)
            title = chat.title or chat.first_name or target_bot
        except Exception:  # noqa: BLE001
            title = target_bot
        msgs = []
        async for m in cl.get_chat_history(target_bot, limit=500):
            if m and not m.empty and m.media and m.media is not MessageMediaType.WEB_PAGE:
                msgs.append(m)
        msgs.reverse()  # eski -> yangi tartibda yuboramiz
        if not msgs:
            call("/api/tgdl/report", {"text":
                  f"\U0001f916 @{target_bot} chatida fayl topilmadi (yoki akkaunt o'sha botga kira olmadi)."})
            return
        if len(msgs) > 100:
            log(f"  {len(msgs)} ta fayl — oxirgi 100 tasi olinadi")
            msgs = msgs[-100:]
        log(f"  @{target_bot}: {len(msgs)} ta fayl yuklanadi")
        sent_ids = []
        total_mb = 0.0
        for i, m in enumerate(msgs):
            try:
                got = await m.download(file_name=str(WORK / f"bd_{i}"),
                                       progress=prog_cb("download", f"@{target_bot}"))
                if not got:
                    continue
                size_mb = Path(got).stat().st_size / 1024 / 1024
                total_mb += size_mb
                log(f"  {i + 1}/{len(msgs)}: yuklandi ({size_mb:.0f} MB)")
                if size_mb > MAX_MB:
                    call("/api/tgdl/report", {"text":
                          f"\u26a0\ufe0f {i + 1}-fayl {size_mb:.0f} MB — 2 GB chegaradan oshdi, o'tkazib yuborildi"})
                    continue
                thumb = await thumb_of(cl, m, tag=f"bd_{i}")
                try:
                    sent = await send_as_original(cl, panel_bot, str(got), m, thumb,
                                               progress=prog_cb("upload", f"@{target_bot}"))
                except FloodWait as fw:
                    wait = int(getattr(fw, "value", 30) or 30) + 5
                    log(f"  FloodWait {wait}s — kutamiz")
                    await asyncio.sleep(wait)
                    sent = await send_as_original(cl, panel_bot, str(got), m, thumb,
                                               progress=prog_cb("upload", f"@{target_bot}"))
                if sent:
                    sent_ids.append(sent.id)
            except Exception as ex:  # noqa: BLE001
                log(f"  {i + 1}-faylda xato: {why(ex)}")
            try:
                for f in WORK.glob(f"bd_{i}*"):
                    f.unlink()
            except OSError:
                pass
        if not sent_ids:
            call("/api/tgdl/report", {"text":
                  f"\u274c @{target_bot} chatidan fayl yuborilmadi."})
            return
        d = call("/api/tgdl/deliver", {"from": me.id, "msgs": sent_ids})
        if not d.get("ok"):
            raise RuntimeError(f"adminga ko'chirilmadi: {json.dumps(d, ensure_ascii=False)[:120]}")
        call("/api/tgdl/report", {"text":
              f"\u2705 @{target_bot} ({title}) chatidagi {len(sent_ids)} ta fayl yuklab yuborildi "
              f"(jami {total_mb:.0f} MB, asl ko'rinishida).\n  Yuklagan akkaunt: {me.id}"})
        log("  adminga yetkazildi")


async def main() -> int:
    WORK.mkdir(exist_ok=True)
    pyrogram.utils.MIN_CHANNEL_ID = -1009999999999
    api_id = int(os.environ["TG_API_ID"])
    api_hash = os.environ["TG_API_HASH"]
    pool = pool_files()
    log(f"asosiy akkaunt: {'bor' if Path(f'{MAIN}.session').exists() else 'YOQ'}, "
        f"yuklovchi sessiyalar: {len(pool)} ta")

    # Akkauntlar ro'yxati — panelda tanlash tugmalari uchun (har run boshida yangilanadi).
    await collect_accounts(api_id, api_hash)

    # Run 3 soatdan ortiq ishlamaydi: shu muddatdan keyin xushmuomala chiqamiz (navbat saqlanadi,
    # keyingi run davom ettiradi). GitHub tomonda ham `timeout-minutes: 180`.
    deadline = time.time() + int(os.environ.get("MAX_MINUTES", "170")) * 60
    # HAR RUN — BITTA navbat ishi (foydalanuvchi talabi): bitta ish bajarilib, run tugaydi;
    # keyingi ishni worker darhol yangi run bilan boshlaydi (cron ham zaxira).
    for _ in range(1):
        if time.time() > deadline:
            log("vaqt chegarasi (MAX_MINUTES) tugadi — navbat keyingi run'da davom etadi")
            report("\u23F1 TG Download run'i vaqt chegarasiga yetdi — qolgan ishlar keyingi run'da davom etadi.")
            return 0
        st = call("/api/tgdl/claim")
        kind = (st or {}).get("kind") or ""
        link = (st or {}).get("link") or ""
        bot = (st or {}).get("bot") or ""
        target = (st or {}).get("bot_target") or ""
        uid = int((st or {}).get("uid") or 0)
        if kind == "accounts":
            log("akkauntlar ro'yxati ishi — allaqachon yuborildi")
            continue
        if not kind or kind == "none":
            log("navbat bo'sh — tamom")
            return 0
        chan = int((st or {}).get("channel") or 0)
        panel = int((st or {}).get("chat") or 0)
        if not bot:
            call("/api/tgdl/report", {"text": "\u274c Panel bot username'i olinmadi — yuborib bo'lmadi."})
            continue

        # BOT DUMP: tanlangan akkaunt bot chatidagi barcha fayllarni yuklaydi.
        if kind == "botdump":
            log(f"botdump: @{target} (akkaunt {uid})")
            bases = [("asosiy", MAIN)] + [(f.stem, str(f.with_suffix(""))) for f in pool]
            base = None
            for name, b in bases:
                if Path(f"{b}.session").exists():
                    base = b
                    break  # hozircha: mavjud birinchi sessiya; aniq uid tanlovi pastda
            # uid bo'yicha aniq tanlash
            for name, b in bases:
                if not Path(f"{b}.session").exists():
                    continue
                try:
                    if session_field(f"{b}.session", "user_id") == uid:
                        base = b
                        break
                except Exception:  # noqa: BLE001
                    pass
            if base is None:
                call("/api/tgdl/report", {"text":
                      f"\u274c Akkaunt {uid} topilmadi — sessiyalar orasida yo'q."})
                continue
            try:
                await botdump(base, api_id, api_hash, target, bot, uid)
            except Exception as ex:  # noqa: BLE001
                w = why(ex)
                log(f"botdump xato: {w}")
                call("/api/tgdl/report", {"text":
                      f"\u274c @{target} yuklanmadi ({w})."})
            continue

        # ODDIY HAVOLA.
        log(f"havola: {link} (bot: {bot})")
        chat_id, msg_id = parse_link(link)
        if chat_id is None:
            call("/api/tgdl/report", {"text": f"\u274c Havola o'qilmadi: {link}"})
            continue

        attempts = []
        order = [("asosiy", MAIN)] + [(f.stem, str(f.with_suffix(""))) for f in pool]
        for name, base in order:
            if not Path(f"{base}.session").exists():
                attempts.append(f"{name}: sessiya yo'q")
                continue
            state, reason = await try_account(name, base, api_id, api_hash, chat_id, msg_id, link, bot, chan, panel)
            if state in ("ok", "big", "err"):
                attempts = None
                break  # havola ochilgan edi — boshqa akkauntni sinashning ma'nosi yo'q
            attempts.append(f"{name} ({reason})")
        if attempts is not None:
            call("/api/tgdl/report", {"text":
                  f"\u274c Hech bir akkaunt havolani ocholmadi: {link}\n" +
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
    # KUTILMAGAN XATO bo'lsa ham worker'ga xabar boradi (navbat zanjiri uzilmaydi) —
    # aks holda keyingi run 10 daqiqalik cron'ni kutardi.
    try:
        sys.exit(asyncio.run(main()))
    except SystemExit:
        raise
    except Exception as ex:  # noqa: BLE001
        log(f"run xato bilan tugadi: {why(ex)}")
        report(f"\u274c TG Download run'i xato bilan tugadi: {why(ex)}")
        sys.exit(1)
