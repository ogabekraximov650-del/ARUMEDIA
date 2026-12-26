#!/usr/bin/env python3
"""Drive Uploader — kodlash botining "☁️ Drive Uploader" bo'limi (`worker/src/drivebot.rs`).

ALOHIDA workflow (`avtoencode` repoda `.github/workflows/drive.yml`, shablon — `tool/drive/drive.workflow.yml`).
Worker navbatda ish bo'lsa uni o'zi ishga tushiradi. Bitta run — bitta fayl.

Bitta ish:
  1. fayl yopiq kanaldan yuklab olinadi (bot ko'chirgan nusxa), asosiy akkaunt (pyrogram sessiyasi) bilan;
  2. Google Drive: refresh token (`DRIVE_REFRESH_TOKEN`) dan access token olinadi (`DRIVE_CLIENT_ID`/`DRIVE_CLIENT_SECRET`),
     izohda yozilgan papka yo'li ochiladi (yo'q bo'lsa yaratiladi);
  3. fayl resumable yuklash bilan Drive'ga qo'yiladi (8 MiB bo'laklar, jarayon botda jonli ko'rinadi);
  4. `/api/drive/finish` — worker havolani botga yuboradi, kanal nusxasini va ish yozuvini o'chiradi.
"""

import asyncio
import json
import os
import shutil
import signal
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
WORK = Path(os.environ.get("WORK_ROOT", os.environ.get("RUNNER_TEMP", "/tmp"))) / "arumediatv_drive"
CHUNK = 8 * 1024 * 1024   # resumable yuklash bo'lagi
# Butun ish (yuklab olish + Drive'ga yuklash) uchun maksimal vaqt.
JOB_MAX_MIN = float(os.environ.get("JOB_MAX_MIN", "200"))


class Lost(Exception):
    """Ish o'chirildi yoki boshqa run'ga o'tdi."""


class Fatal(Exception):
    """Qayta urinishdan foyda yo'q."""


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


# ── Worker bilan aloqa ───────────────────────────────────────

def _post(path, body, timeout=60, tries=5):
    base = os.environ["API_BASE"].rstrip("/")
    data = json.dumps(body).encode()
    err = None
    for attempt in range(tries):
        req = urllib.request.Request(
            f"{base}{path}", data=data, method="POST",
            headers={"X-Encode-Token": os.environ["ENCODE_TOKEN"],
                     "Content-Type": "application/json", "User-Agent": "arumediatv-drive"})
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return json.loads(r.read() or b"{}")
        except urllib.error.HTTPError as e:
            if e.code == 409:
                raise Lost()
            if e.code in (400, 401, 403, 404):
                raise RuntimeError(f"{path}: HTTP {e.code}")
            err = e
        except Exception as e:  # tarmoq
            err = e
        time.sleep(3 * (attempt + 1))
    raise RuntimeError(f"{path}: {err}")


def api(path, body):
    return _post(f"/api/drive/{path}", body)


def claim(runner):
    try:
        r = api("claim", {"runner": runner})
    except Exception as e:  # noqa: BLE001
        print("drive/claim:", e, flush=True)
        return None
    return r if r.get("job") and r.get("channel") else None


# ── Jonli holat ──────────────────────────────────────────────

def hms(sec):
    sec = max(0, int(sec))
    h, m, s = sec // 3600, sec % 3600 // 60, sec % 60
    return f"{h}:{m:02}:{s:02}" if h else f"{m:02}:{s:02}"


def bar(pct, width=12):
    full = int(round(max(0.0, min(100.0, pct)) / 100 * width))
    return "▓" * full + "░" * (width - full)


def mb(n):
    return f"{n / 1048576:.1f} MB"


class Live:
    """Botdagi jonli holat xabari (`/api/drive/progress`). Har 10 soniyada bittadan ko'p yuborilmaydi."""

    def __init__(self, r):
        job = r["job"]
        self.base = {"id": int(job["id"]), "name": str(job.get("name") or ""), "chat": int(job["chat"]),
                     "attempt": int(job.get("attempt") or 1), "status_msg": int(r.get("status_msg") or 0)}
        self.steps = []
        self.last = 0.0
        self.t0 = time.time()

    def done(self, line):
        self.steps.append("✅ " + line)

    def send(self, line, force=False):
        now = time.time()
        if not self.base["status_msg"] or (not force and now - self.last < 10):
            return
        self.last = now
        text = "\n".join(self.steps + [line, "", f"⏱ jami: {hms(now - self.t0)}"])
        try:
            api("progress", {**self.base, "text": text})
        except Exception as e:  # noqa: BLE001
            print("drive/progress:", e, flush=True)


# ── Google Drive ─────────────────────────────────────────────

TOKEN_URL = "https://oauth2.googleapis.com/token"
FOLDER_MIME = "application/vnd.google-apps.folder"
_access = {"at": 0.0, "token": ""}


# Kalitlar REPO FAYLLARIDA (session.enc naqshi): `tool/drive/creds.enc` (client_id/secret) va
# `tool/drive/drive_token.enc` (bot orqali ulangan refresh token) — ikkalasi ham ENCODE_TOKEN bilan shifrlangan.
CREDENTIALS = {}


def _decrypt(path: Path) -> bytes:
    et = (os.environ.get("ENCODE_TOKEN") or "").strip()
    print(f"DBG {path.name}: mavjud={path.exists()} token_uzunligi={len(et)}")
    p = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                        "-pass", "env:K", "-in", str(path)],
                       capture_output=True,
                       env={**os.environ, "K": et})
    if p.returncode != 0 or not p.stdout:
        print(f"DBG {path.name}: rc={p.returncode} stdout={len(p.stdout)} stderr={p.stderr.decode(errors='replace')[:200]}")
        raise Fatal(f"{path.name} ochilmadi (ENCODE_TOKEN noto'g'ri yoki fayl yo'q)")
    return p.stdout


def load_credentials():
    if CREDENTIALS:
        return
    creds = json.loads(_decrypt(HERE / "creds.enc"))
    CREDENTIALS["DRIVE_CLIENT_ID"] = str(creds.get("client_id") or "")
    CREDENTIALS["DRIVE_CLIENT_SECRET"] = str(creds.get("client_secret") or "")
    try:
        tok = json.loads(_decrypt(HERE / "drive_token.enc"))
        CREDENTIALS["DRIVE_REFRESH_TOKEN"] = str(tok.get("refresh_token") or "")
    except (Fatal, FileNotFoundError):
        CREDENTIALS["DRIVE_REFRESH_TOKEN"] = ""
    for v in CREDENTIALS.values():
        if v:
            print("::add-mask::" + v)


def drive_secret(name):
    load_credentials()
    v = (CREDENTIALS.get(name) or os.environ.get(name) or "").strip()
    if v:
        print("::add-mask::" + v)
    if not v:
        raise Fatal("Drive ulanmagan — botda \"🔑 Drive'ni ulash\" tugmasini bosing")
    return v


def access_token():
    now = time.time()
    if _access["token"] and now - _access["at"] < 3000:
        return _access["token"]
    body = json.dumps({
        "client_id": drive_secret("DRIVE_CLIENT_ID"),
        "client_secret": drive_secret("DRIVE_CLIENT_SECRET"),
        "refresh_token": drive_secret("DRIVE_REFRESH_TOKEN"),
        "grant_type": "refresh_token",
    }).encode()
    req = urllib.request.Request(TOKEN_URL, data=body, method="POST",
                                 headers={"Content-Type": "application/json", "User-Agent": "arumediatv-drive"})
    with urllib.request.urlopen(req, timeout=60) as r:
        j = json.loads(r.read())
    tok = j.get("access_token")
    if not tok:
        raise Fatal("Drive access token olinmadi (refresh token yaroqsiz?)")
    _access.update(at=now, token=tok)
    return tok


def drive_req(url, body=None, method="GET", ctype="application/json", raw=None, timeout=120):
    """Drive API so'rovi (access token bilan)."""
    data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    req = urllib.request.Request(url, data=data, method=method,
                                 headers={"Authorization": f"Bearer {access_token()}",
                                          "Content-Type": ctype, "User-Agent": "arumediatv-drive"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        t = r.read()
        h = dict(r.headers)
    try:
        return json.loads(t), h
    except Exception:  # noqa: BLE001
        return {}, h


def folder_id(path: str) -> str:
    """Papka yo'lini ochadi (yo'q bo'lsa yaratadi) va oxirgi papkaning Drive ID sini qaytaradi."""
    parent = "root"
    for part in [p.strip() for p in path.split("/") if p.strip()]:
        q = urllib.parse.quote(f"name = '{part}' and mimeType = '{FOLDER_MIME}' and '{parent}' in parents and trashed = false")
        j, _ = drive_req(f"https://www.googleapis.com/drive/v3/files?q={q}&fields=files(id)&pageSize=5")
        files = j.get("files") or []
        if files:
            parent = files[0]["id"]
            continue
        j, _ = drive_req("https://www.googleapis.com/drive/v3/files",
                         {"name": part, "mimeType": FOLDER_MIME, "parents": [parent] if parent != "root" else []},
                         method="POST")
        parent = j.get("id") or ""
        if not parent:
            raise Fatal(f"papka yaratilmadi: {part}")
    return parent


def bump_folder_version(fid: str):
    """Papkani versiya prefiksi bilan qayta nomlaydi: V1 nom -> V2 nom; versiyasiz -> V1 nom.
    Har yuklashdan keyin chaqiriladi — papka Drive ro'yxatida tepaga chiqadi."""
    import re
    try:
        j, _ = drive_req(f"https://www.googleapis.com/drive/v3/files/{fid}?fields=id,name")
        name = (j.get("name") or "").strip()
        if not name:
            return
        m = re.match(r"^V(\d+)\s+(.*)$", name)
        if m:
            new_name = f"V{int(m.group(1)) + 1} {m.group(2)}"
        else:
            new_name = f"V1 {name}"
        drive_req(f"https://www.googleapis.com/drive/v3/files/{fid}", {"name": new_name}, method="PATCH")
        log(f"  papka nomi yangilandi: {name!r} -> {new_name!r}")
    except Exception as ex:  # noqa: BLE001
        log(f"  papka nomini yangilashda xato (yuklashga ta'sir qilmaydi): {ex}")


def safe_name(s: str) -> str:
    out = "".join(c if c not in '\\/:*?"<>|' else "_" for c in s).strip()
    return out[:150] or "fayl"


def upload(path: Path, name: str, parent: str, live: Live):
    """Resumable yuklash: sessiya ochiladi, 8 MiB bo'laklar bilan qo'yiladi. Qaytadi: (file_id, link)."""
    size = path.stat().st_size
    meta = {"name": safe_name(name)}
    if parent and parent != "root":
        meta["parents"] = [parent]
    j, h = drive_req("https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&fields=id",
                     meta, method="POST")
    sess = h.get("Location") or h.get("location")
    if not sess:
        raise Fatal(f"Drive yuklash sessiyasi ochilmadi ({h})")
    t0 = time.time()

    def put_chunk(off, data):
        req = urllib.request.Request(sess, data=data, method="PUT",
                                     headers={"Content-Range": f"bytes {off}-{off + len(data) - 1}/{size}",
                                              "User-Agent": "arumediatv-drive"})
        last = None
        for attempt in range(5):
            try:
                with urllib.request.urlopen(req, timeout=600) as r:
                    return r.read()
            except Exception as e:  # noqa: BLE001
                last = e
                # Sessiya holati so'raladi: qaysi baytdan davom etish kerak.
                try:
                    st = urllib.request.Request(sess, method="PUT", headers={"Content-Range": f"bytes */{size}",
                                                                             "User-Agent": "arumediatv-drive"})
                    with urllib.request.urlopen(st, timeout=60) as r:
                        pass
                except urllib.error.HTTPError as e2:
                    if e2.code == 308:
                        rng = e2.headers.get("Range") or ""
                        if rng.startswith("bytes=0-"):
                            return int(rng.split("-")[1]) + 1  # qayta boshlanishi kerak
                time.sleep(5 * (attempt + 1))
        raise RuntimeError(f"Drive bo'lagi yuklanmadi: {last}")

    with open(path, "rb") as f:
        off = 0
        while off < size:
            data = f.read(CHUNK)
            res = put_chunk(off, data)
            if isinstance(res, int):     # server bu bo'lakni allaqachon olgan — davomi shu yerdan
                off = res
                continue
            off += len(data)
            pct = off * 100 / max(size, 1)
            el = time.time() - t0
            live.send(f"☁️ Drive'ga yuklanmoqda\n{bar(pct)} {pct:.0f}%\n{mb(off)} / {mb(size)} · o'tdi {hms(el)}")
    body = res if isinstance(res, (bytes, bytearray)) else b"{}"
    fid = ""
    try:
        fid = json.loads(body).get("id") or ""
    except Exception:  # noqa: BLE001
        pass
    if not fid:
        j, _ = drive_req(f"https://www.googleapis.com/drive/v3/files?q=name='{urllib.parse.quote(safe_name(name))}'"
                         f"&fields=files(id)&pageSize=1")
        fid = (j.get("files") or [{}])[0].get("id", "")
    if not fid:
        raise Fatal("yuklandi, lekin fayl ID si olinmadi")
    return fid, f"https://drive.google.com/file/d/{fid}/view"


# ── Ish ──────────────────────────────────────────────────────

async def process(app, r, runner):
    import urllib.parse
    channel = int(r["channel"])
    job = r["job"]
    jid, name = int(job["id"]), str(job.get("name") or "fayl")
    folder = str(job.get("folder") or "")
    live = Live(r)
    ident = {"runner": runner, "id": jid, "status_msg": live.base["status_msg"]}
    shutil.rmtree(WORK, ignore_errors=True)
    WORK.mkdir(parents=True)
    try:
        log(f"☁️ Drive #{jid}: {name} → {folder or '(ildiz)'} (urinish {job.get('attempt')})")
        live.send("⬇️ Fayl yuklab olinmoqda...", force=True)
        msg = await app.get_messages(channel, int(job["ch_msg"]))
        if not msg or msg.empty or not (msg.video or msg.document or msg.photo or msg.audio or msg.animation):
            raise Fatal("fayl kanalda topilmadi")
        t0 = time.time()

        def dl_cb(cur, total):
            live.send(f"⬇️ Telegram'dan olinmoqda\n{bar(cur * 100 / max(total, 1))} {mb(cur)} / {mb(total)}")

        src = await app.download_media(msg, file_name=str(WORK / "src.bin"), progress=dl_cb)
        if not src or Path(src).stat().st_size == 0:
            raise RuntimeError("fayl yuklab olinmadi")
        src = Path(src)
        src_size = src.stat().st_size
        live.done(f"Yuklab olindi: {mb(src_size)} ({hms(time.time() - t0)})")
        log(f"  manba: {mb(src_size)}")

        # Drive nomi: kanal nusxasidagi haqiqiy fayl nomi (bo'lmasa izohdagi nom).
        tg_name = ""
        media = msg.video or msg.document or msg.audio or msg.animation
        if media and getattr(media, "file_name", None):
            tg_name = media.file_name
        drive_name = tg_name or name

        live.send("🔑 Drive ulanmoqda...", force=True)
        parent = "root"
        if folder:
            parent = folder_id(folder)
            live.done(f"Papka tayyor: {folder}")
        api("check", ident)   # admin shu orada o'chirgan bo'lsa — yuklanmaydi
        fid, link = upload(src, drive_name, parent, live)
        live.done(f"Drive'ga qo'yildi: {link}")
        if folder and parent != "root":
            bump_folder_version(parent)
        api("finish", {**ident, "ok": True, "link": link, "size": src_size, "src_size": src_size})
        log(f"  ✅ Drive #{jid} yuklandi: {link}")
    except Lost:
        log(f"  Drive #{jid} o'chirildi yoki boshqa run'ga o'tdi — yuklanmadi")
    except Fatal as ex:
        log(f"  Drive #{jid} XATO (qayta urinilmaydi): {ex}")
        try:
            api("finish", {**ident, "ok": False, "fatal": True, "error": str(ex)})
        except Exception:  # noqa: BLE001
            pass
    except Exception as ex:  # noqa: BLE001
        log(f"  Drive #{jid} XATO: {type(ex).__name__}: {ex}")
        try:
            api("finish", {**ident, "ok": False, "error": f"{type(ex).__name__}: {ex}"[:300]})
        except Exception:  # noqa: BLE001
            pass
    finally:
        shutil.rmtree(WORK, ignore_errors=True)


SESSION = str(HERE / "pyro_session")
RUNNER = f"{os.environ.get('GITHUB_RUN_ID', 'local')}-{os.environ.get('GITHUB_RUN_ATTEMPT', '1')}"
CURRENT = None


def session_api_id():
    try:
        import sqlite3
        c = sqlite3.connect(f"file:{SESSION}.session?mode=ro", uri=True)
        return int(c.execute("SELECT api_id FROM sessions").fetchone()[0] or 0)
    except Exception:  # noqa: BLE001
        return 0


def on_cancel(signum, frame):
    """Run bekor qilindi — ish navbatga qaytadi."""
    if CURRENT:
        try:
            api("finish", {"runner": RUNNER, "id": CURRENT, "ok": False, "cancelled": True})
        except Exception:  # noqa: BLE001
            pass
        print("Run bekor qilindi — ish navbatga qaytarildi", flush=True)
    os._exit(0)


async def main():
    global CURRENT
    import pyrogram.utils
    from pyrogram import Client
    pyrogram.utils.MIN_CHANNEL_ID = -1009999999999
    api_id = session_api_id() or int(os.environ["TG_API_ID"])
    app = Client(SESSION, api_id=api_id, api_hash=os.environ["TG_API_HASH"], no_updates=True)
    done = 0
    async with app:
        async for _ in app.get_dialogs():  # kanal peer keshida bo'lsin
            pass
        r = claim(RUNNER)
        if r:
            CURRENT = int(r["job"]["id"])
            try:
                await process(app, r, RUNNER)
                done += 1
            finally:
                CURRENT = None
    log(f"Run tugadi: {done} ta ish.")
    out = os.environ.get("GITHUB_OUTPUT")
    if out and done:
        with open(out, "a") as f:
            f.write("worked=1\n")


if __name__ == "__main__":
    signal.signal(signal.SIGINT, on_cancel)
    signal.signal(signal.SIGTERM, on_cancel)
    asyncio.run(main())
    sys.exit(0)
