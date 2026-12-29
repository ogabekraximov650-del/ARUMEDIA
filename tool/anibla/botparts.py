"""Anibla videosini BOT API orqali kanalga BAYT bo'yicha ANIQ 20 MiB li FAYL qismlarida yuklash va qaytarib olish.

UZ: Actions ishchisi worker'siz, o'zi (polling: navbatdan `claim`) videoni yuklab, bayt bo'yicha 20 MiB (20 971 520 bayt) li qismlarga bo'ladi (oxirgisi qisqaroq)
    va har birini Bot API `sendDocument` bilan kanalga fayl qilib yuboradi. Bot `getFile` aynan 20 MiB gacha beradi (20 971 521 bayt — "file is too big"; sinalgan),
    shuning uchun qism 20 MiB dan kam ham, ko'p ham emas. Kodlovchi qismlarni Bot API bilan (akkaunt/FloodWait'siz) olib bayt bo'yicha ulaydi.
    Bot tokeni va kanal — `botup.enc` (kalit — ENCODE_TOKEN).
EN: the Actions runner (polling the queue itself) splits the video by BYTES into exact 20 MiB file parts and sends each via Bot API `sendDocument`;
    the encoder fetches them with `getFile` (limit is exactly 20 MiB) and joins them byte-wise. Bot token + channel live in `botup.enc`.
RU: ranner Actions rezhet video po BAJTAM rovno na 20 MiB i shlet kazhduyu chast cherez sendDocument; kodirovshchik skachivaet getFile i skleivaet po bajtam.
"""
import json
import os
import shutil
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from pathlib import Path

import stage

HERE = Path(__file__).resolve().parent
# Bot `getFile` AYNAN 20 MiB (20 971 520 bayt) gacha beradi (sinalgan: 20 971 521 -> "file is too big"). Qism shu hajmda, oxirgisi qisqaroq.
PART = 20 * 1048576
# `tg_files` da bot qismlarining xabar raqami shu qadar siljitiladi: asosiy kanal xabarlari bilan to'qnashmasin (worker `BOT_OFFSET` bilan bir xil).
OFFSET = 10_000_000_000
API = "https://api.telegram.org"


def creds(key: str, path=None):
    """`botup.enc` dan (token, kanal) — AES-256-CBC + PBKDF2, kalit ENCODE_TOKEN. Fayl yo'q yoki ochilmasa `None`."""
    p = Path(path) if path else HERE / "botup.enc"
    if not p.exists():
        return None
    k = "".join(str(key).split())
    r = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000", "-pass", "env:K", "-in", str(p)],
                       env={**os.environ, "K": k}, capture_output=True)
    if r.returncode != 0:
        return None
    lines = r.stdout.decode().split("\n")
    tok, ch = lines[0].strip(), (lines[1].strip() if len(lines) > 1 else "")
    return (tok, int(ch)) if tok and ch.lstrip("-").isdigit() else None


def extra_bots(key: str, path=None):
    """`bots.enc` dan QO'SHIMCHA bot tokenlari (JSON `{"tokens": [...]}`).

    UZ: yuklovchi ularni navbat bilan ishlatadi — bittasi sekinlashsa yoki cheklov
    (429/5xx) bersa, keyingisiga o'tadi. Fayl yo'q yoki ochilmasa — bo'sh ro'yxat
    (yuklash avvalgidek bitta bot bilan ketadi).
    """
    p = Path(path) if path else HERE / "bots.enc"
    if not p.exists():
        return []
    k = "".join(str(key).split())
    r = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                        "-pass", "env:K", "-in", str(p)],
                       env={**os.environ, "K": k}, capture_output=True)
    if r.returncode != 0:
        return []
    try:
        return [str(t) for t in (json.loads(r.stdout.decode() or "{}") or {}).get("tokens") or [] if t]
    except Exception:  # noqa: BLE001
        return []


def iter_parts(src, outdir, part: int = PART):
    """Faylni bayt bo'yicha `part` li qismlarga bo'ladi (bittadan yaratadi: `(raqam, jami, yo'l)`; yuborilgach chaqiruvchi o'chiradi — disk ikki baravar band bo'lmaydi).
    Fayl bitta qismga sig'sa ham worker >=2 qism kutadi — yarmidan bo'linadi."""
    src = Path(src)
    size = src.stat().st_size
    if size <= 0:
        raise RuntimeError("fayl bo'sh")
    if size <= part:
        part = (size + 1) // 2
    n = -(-size // part)
    outdir = Path(outdir)
    outdir.mkdir(parents=True, exist_ok=True)
    with open(src, "rb") as f:
        for i in range(n):
            p = outdir / f"part{i:04d}.bin"
            left = min(part, size - i * part)
            with open(p, "wb") as o:
                while left > 0:
                    chunk = f.read(min(8 * 1048576, left))
                    if not chunk:
                        raise RuntimeError("fayl o'qishda uzildi")
                    o.write(chunk)
                    left -= len(chunk)
            yield i, n, p


class Flood(Exception):
    """Bot 429 (cheklov) berdi. `retry_after` — necha soniyadan keyin yana mumkin.

    UZ: yuklovchi bu cheklovni KUTMAYDI — darhol keyingi botga o'tadi (`download.py`),
    cheklangan bot esa shu vaqt davomida chetlab o'tiladi.
    """

    def __init__(self, retry_after: int, msg: str = ""):
        self.retry_after = max(1, int(retry_after or 5))
        super().__init__(msg or f"Telegram cheklovi: {self.retry_after} s")


def _multipart(fields: dict, files):
    """`files` — [(maydon, yo'l, fayl nomi)]."""
    b = "----aru" + uuid.uuid4().hex
    out = bytearray()
    for k, v in fields.items():
        out += f'--{b}\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n'.encode()
    for field, path, filename in files:
        out += (f'--{b}\r\nContent-Disposition: form-data; name="{field}"; filename="{filename}"\r\n'
                f"Content-Type: application/octet-stream\r\n\r\n").encode()
        out += Path(path).read_bytes()
        out += b"\r\n"
    out += f"--{b}--\r\n".encode()
    return bytes(out), f"multipart/form-data; boundary={b}"


def _call(token: str, method: str, data: bytes, ctype: str, tries: int = 8, timeout: int = 300, raise_flood: bool = False):
    """Bot API chaqiruvi: 429 (`retry_after`) va vaqtincha xatolarda qayta uriniladi. Qaytadi: `result`.

    `raise_flood=True` — 429 da KUTMAYDI, `Flood` ko'taradi (chaqiruvchi keyingi botga o'tadi).
    """
    err = ""
    for t in range(tries):
        req = urllib.request.Request(f"{API}/bot{token}/{method}", data=data, headers={"Content-Type": ctype})
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                d = json.loads(r.read() or b"{}")
            if d.get("ok"):
                return d["result"]
            err = str(d.get("description"))
        except urllib.error.HTTPError as e:
            try:
                d = json.loads(e.read() or b"{}")
            except Exception:  # noqa: BLE001
                d = {}
            err = f"HTTP {e.code} {d.get('description', '')}"
            if e.code == 429:
                ra = int((d.get("parameters") or {}).get("retry_after", 5))
                if raise_flood:
                    raise Flood(ra, f"Telegram cheklovi: {ra} s")
                time.sleep(min(ra + 1, 120))
                continue
            if 400 <= e.code < 500:
                raise RuntimeError(f"Telegram: {err}")
        except Exception as e:  # noqa: BLE001 — tarmoq uzilishi
            err = f"{type(e).__name__}: {e}"
        time.sleep(min(2 ** t, 30))
    raise RuntimeError(f"Telegram: {err}")


def send_document(token: str, chat: int, path, filename: str, caption: str = "", raise_flood: bool = False,
                  tries: int = 8, timeout: int = 300):
    """Qismni kanalga FAYL qilib yuboradi. Qaytadi: (xabar raqami, file_id).

    `raise_flood=True` — bot cheklov bersa `Flood` ko'tariladi (kutmasdan keyingi botga o'tish uchun).
    `tries`/`timeout` — chaqiruvchi o'zi qayta urinadigan bo'lsa, ularni QISQA qilib beradi
    (uzun ichki qayta urinish boshqa botga o'tishga yo'l qo'ymaydi).
    """
    f = {"chat_id": chat, "disable_notification": "true", "disable_content_type_detection": "true"}
    if caption:
        f["caption"] = caption[:1024]
    body, ctype = _multipart(f, [("document", path, filename)])
    m = _call(token, "sendDocument", body, ctype, tries=tries, timeout=timeout, raise_flood=raise_flood)
    doc = m.get("document") or {}
    if not doc.get("file_id"):
        raise RuntimeError("Telegram file_id bermadi")
    return int(m["message_id"]), str(doc["file_id"])


def forward_fid(token: str, chat: int, msg: int) -> str:
    """Kanalga AKKAUNT yuklagan xabarning `file_id`sini bot uchun oladi.

    UZ: akkaunt yuklagan faylni bot ko'rmaydi, ammo `getFile` faqat botning
    o'z `file_id`si bilan ishlaydi. Shu sabab xabar kanal ichida o'ziga
    forward qilinadi (Telegram serverida nusxa — trafik ketmaydi), javobdan
    `document.file_id` olinadi, forward darhol o'chiriladi.
    EN: the bot cannot see files uploaded by a user account, but `getFile` needs
    the bot's own `file_id` — the message is forwarded within the channel
    (server-side copy), the `file_id` is read from the reply, and the forward is deleted.
    RU: bot ne vidit fayl, zagruzhennyy akkauntom, poetomu soobshchenie
    peresylaetsya vnutri kanala i `file_id` beretsya iz otveta.
    """
    body, ctype = _multipart({"chat_id": str(chat), "from_chat_id": str(chat), "message_id": str(msg)}, [])
    r = _call(token, "forwardMessage", body, ctype)
    res = r if isinstance(r, dict) else {}
    fid = ((res.get("document") or {}).get("file_id") or (res.get("video") or {}).get("file_id")
           or (res.get("audio") or {}).get("file_id") or "")
    fwd_mid = res.get("message_id")
    if fwd_mid:
        delete_message(token, chat, int(fwd_mid))
    if not fid:
        raise RuntimeError("forward javobida file_id yo'q")
    return str(fid)


def delete_message(token: str, chat: int, msg: int):
    try:
        _call(token, "deleteMessage", json.dumps({"chat_id": chat, "message_id": msg}).encode(), "application/json", tries=3, timeout=30)
    except Exception:  # noqa: BLE001 — o'chmasa ham jarayon to'xtamaydi
        pass


def get_file(token: str, fid: str, dst) -> int:
    """`file_id` bo'yicha faylni `dst` ga yuklaydi (<= 20 MB). Qaytadi: bayt."""
    r = _call(token, "getFile", json.dumps({"file_id": fid}).encode(), "application/json", tries=6, timeout=60)
    url = f"{API}/file/bot{token}/{r['file_path']}"
    err = ""
    for t in range(6):
        try:
            with urllib.request.urlopen(url, timeout=120) as resp:
                data = resp.read()
            if data:
                Path(dst).write_bytes(data)
                return len(data)
            err = "bo'sh javob"
        except Exception as e:  # noqa: BLE001
            err = f"{type(e).__name__}: {e}"
        time.sleep(min(2 ** t, 20))
    raise RuntimeError(f"Telegram fayl yuklanmadi: {err}")


def _is_mp4(p) -> bool:
    with open(p, "rb") as f:
        return f.read(12)[4:8] == b"ftyp"


def fetch_origin(key: str, fids, dst, workdir, log=print, parts=None):
    """Qismlarni Bot API bilan olib bitta fayl (`dst`) ga ulaydi.

    UZ: `file_id` — tez yo'l, lekin u HAR BIR BOTGA xos. Shuning uchun:
      1. avval `file_id` bilan urinamiz (eslab qolingan bot tokeni bilan);
      2. xato bo'lsa — `parts` (xabar raqami) bo'yicha forward qilib **o'sha botning
         o'z `file_id`si** olinadi va shu bilan qayta uriniladi (Telegram serverida
         nusxa — trafik ketmaydi);
      3. u ham bo'lmasa — keyingi bot tokeni.
    Qismlar `DL_CONC` tadan parallel olinadi. `parts` berilmasa — faqat 1-qadam.
    """
    c = creds(key)
    if not c:
        raise RuntimeError("botup.enc ochilmadi (ENCODE_TOKEN noto'g'ri yoki fayl yo'q)")
    token, chat = c
    tokens = [token] + extra_bots(key)
    parts = list(parts or [])
    wd = Path(workdir)
    wd.mkdir(parents=True, exist_ok=True)
    best = [0]

    def one(i, fid):
        errs = []
        for k in range(len(tokens)):
            t = (best[0] + k) % len(tokens)
            tok = tokens[t]
            try:
                n = get_file(tok, fid, wd / f"bpart{i:04d}.bin")
                best[0] = t
                return n
            except Exception as e:  # noqa: BLE001 — boshqa bot yuklagan yoki fid eskirgan
                errs.append(f"bot{t + 1}: {e}")
            if i < len(parts) and parts[i] > 0:
                try:
                    nf = forward_fid(tok, chat, parts[i])
                    n = get_file(tok, nf, wd / f"bpart{i:04d}.bin")
                    best[0] = t
                    log(f"  qism {i + 1}: xabar raqamidan yangi file_id olindi ({t + 1}-bot)")
                    return n
                except Exception as e:  # noqa: BLE001
                    errs.append(f"bot{t + 1} forward: {e}")
        raise RuntimeError(f"qism {i + 1} olinmadi — " + " · ".join(errs))

    conc = max(1, int(os.environ.get("DL_CONC", "3")))
    paths = [wd / f"bpart{i:04d}.bin" for i in range(len(fids))]
    from concurrent.futures import ThreadPoolExecutor
    with ThreadPoolExecutor(max_workers=conc) as pool:
        for i, n in enumerate(pool.map(lambda a: one(a[0], a[1]), list(enumerate(fids)))):
            log(f"  asl video qismi {i + 1}/{len(fids)} yuklandi ({n / 1048576:.1f} MB)")
    if len(paths) > 1 and all(_is_mp4(p) for p in paths):
        stage.concat_parts(paths, dst)
    else:
        with open(dst, "wb") as out:
            for p in paths:
                with open(p, "rb") as f:
                    shutil.copyfileobj(f, out, 8 * 1048576)
    for p in paths:
        p.unlink(missing_ok=True)
