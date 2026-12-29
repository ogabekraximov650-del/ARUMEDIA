#!/usr/bin/env python3
"""anibla.uz videolarini yuklab olish — kodlash botining "Anibla yuklash" bo'limi
(`worker/src/anibla.rs`).

ALOHIDA workflow (`avtoencode` repoda `.github/workflows/anibla.yml`, shablon —
`tool/anibla/anibla.workflow.yml`). Sifat tugmasi bosilganda video bazadagi
navbatga (`anibla_jobs`) tushadi va worker shu workflow'ni ishga tushiradi.
Run navbat bo'shaguncha videolarni KETMA-KET oladi (`/api/anibla/claim`).

Bitta video:
  1. ffmpeg HLS bo'laklarini qayta kodlamasdan (`-c copy`) bitta mp4 ga yig'adi;
  2. Telegram sessiyasi bilan yopiq kanalga video bo'lib yuklanadi;
  3. `/api/anibla/done` — kodlash boti videoni BOT CHATIGA ko'chiradi va
     kanal postini o'chiradi, navbat yozuvi o'chadi.
Jarayon botdagi holat xabarida jonli ko'rinadi (`/api/anibla/progress`).
"""

import asyncio
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from collections import deque
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

# R2 oraliq ombori: Telegram'ga yuklanadigan fayl R2 orqali o'tadi (`tool/upload/r2client.py`, `upload.yml` yetkazadi).
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "upload"))
try:
    import r2client
except Exception:  # noqa: BLE001 — modul yo'q bo'lsa eski usul
    r2client = None

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import stage  # noqa: E402 — 2 GB dan katta videoni qismlab shifrlash (toza yordamchilar)
import botparts  # noqa: E402 — Bot API orqali ~18 MiB li ochiladigan qismlar (R2'siz)

WORK = Path(os.environ.get("RUNNER_TEMP", "/tmp")) / "anibla"
SESSION = str(HERE / "pyro_session")
UA = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36"
# Telegram oddiy akkaunt uchun fayl chegarasi — 2 GB.
MAX_BYTES = 2000 * 1048576
RUNNER = f"{os.environ.get('GITHUB_RUN_ID', 'local')}-{os.environ.get('GITHUB_RUN_ATTEMPT', '1')}"
# Shu vaqtdan keyin yangi video olinmaydi (Actions limiti 6 soat).
START_BUDGET = int(os.environ.get("START_BUDGET_MIN", "280")) * 60
T0 = time.time()
CURRENT = None
# Botdagi holat xabari shuncha soniyada bir tahrirlanadi (foydalanuvchi talabi:
# "har 5 soniyada"). Telegram cheklasa — worker aytgan vaqtcha kutiladi.
LIVE_SEC = float(os.environ.get("LIVE_SEC", "5"))
# Holat xabarida ko'rinadigan oxirgi log qatorlari.
LOG_LINES = int(os.environ.get("LOG_LINES", "4"))
LIVE = None
# Saytdan bir vaqtda yuklanadigan HLS bo'laklari soni (foydalanuvchi: sayt
# 10+ MB/s bera oladi, bitta oqim ~2 MB/s).
PARALLEL = int(os.environ.get("PARALLEL", "12"))
# `external-hls` (alohida o'zbekcha ovozli qismlar) bo'laklari sayt orqali
# boshqa serverdan olinadi: har biri ~2.3 s kutadi, tezlik oqimlar soniga
# to'g'ri proporsional. Sinov: 12 oqim — 2.5 MB/s, 32 — 6.5, 48 — 8.1, 64 — 8.0.
PARALLEL_EXT = int(os.environ.get("PARALLEL_EXT", "48"))


class Lost(Exception):
    """Video navbatdan olib tashlandi yoki boshqa run'ga o'tdi."""


class Fatal(Exception):
    """Qayta urinishdan foyda yo'q."""


class Job:
    def __init__(self, r):
        j = r["job"]
        self.id = int(j["id"])
        self.url = str(j.get("url") or "").strip()
        self.caption = str(j.get("caption") or "").strip()
        name = re.sub(r'[\\/:*?"<>|]', "", str(j.get("file_name") or "")).strip()[:90]
        self.file_name = name or f"video_{self.id}"
        self.status = int(j.get("status_msg") or 0)
        self.chat = int(j.get("chat") or 0)
        self.attempt = int(j.get("attempt") or 1)
        self.channel = int(r.get("channel") or 0)
        # "Ilova uchun -> Anibla orqali": `anime/bo'lim[/qism]`. Bo'sh bo'lmasa video Telegram'ga qo'yiladi va kodlash navbati `done` da yaratiladi.
        self.target = str(j.get("target") or "").strip()
        # Ilovada qaysi anime/bo'lim/nechanchi qism bo'lib qo'shilishi (worker `claim` da hisoblaydi) — har qism izohida ko'rsatiladi.
        self.app_label = str(j.get("app_label") or "").strip()
        self.app_n = int(j.get("app_n") or 0)

    def ident(self):
        return {"runner": RUNNER, "id": self.id, "status_msg": self.status, "chat": self.chat}


def log(*a):
    line = " ".join(str(x) for x in a)
    print(time.strftime("%H:%M:%S"), line, flush=True)
    if LIVE:
        LIVE.add_log(line)


def api(path, body):
    base = os.environ["API_BASE"].rstrip("/")
    data = json.dumps(body).encode()
    err = None
    for attempt in range(4):
        req = urllib.request.Request(
            f"{base}/api/anibla/{path}", data=data, method="POST",
            headers={"X-Encode-Token": os.environ["ENCODE_TOKEN"],
                     "Content-Type": "application/json", "User-Agent": "arumediatv-anibla"})
        try:
            with urllib.request.urlopen(req, timeout=240 if path == "done" else 60) as r:  # `done` uzoq (qism yozish) — 60 s da uzilib qayta yuborilmasin
                return json.loads(r.read() or b"{}")
        except urllib.error.HTTPError as e:
            if e.code == 409:
                raise Lost()
            if e.code in (400, 401, 403, 404):
                raise RuntimeError(f"anibla/{path}: HTTP {e.code}")
            err = e
        except Exception as e:  # tarmoq
            err = e
        time.sleep(3 * (attempt + 1))
    raise RuntimeError(f"anibla/{path}: {err}")


def hms(sec):
    sec = max(0, int(sec))
    h, m, s = sec // 3600, sec % 3600 // 60, sec % 60
    return f"{h}:{m:02}:{s:02}" if h else f"{m:02}:{s:02}"


def bar(pct, width=12):
    full = int(round(max(0.0, min(100.0, pct)) / 100 * width))
    return "▓" * full + "░" * (width - full)


class Live:
    """Botdagi holat xabari: bosqich, foiz, tezlik, hajm, qolgan vaqt va
    oxirgi log qatorlari. Alohida oqim har `LIVE_SEC` soniyada yuboradi —
    yuklash va Telegram'ga yuklash to'xtab qolmaydi. Xatosi ishga tegmaydi."""

    def __init__(self, job):
        global LIVE
        self.job = job
        self.head2 = f"(urinish {job.attempt})" if job.attempt > 1 else ""
        self.steps = []
        self.logs = deque(maxlen=LOG_LINES)
        self.line = "\u23F3 boshlanmoqda..."
        self.t0 = time.time()
        self.sent = ""
        self.pause_until = 0.0
        self.lock = threading.Lock()
        self.stop = threading.Event()
        LIVE = self
        if job.status:
            threading.Thread(target=self._loop, daemon=True).start()

    def text(self, line=None):
        with self.lock:
            # Sarlavhani ("⬇️ Yuklash #4: Nomi") worker qo'yadi — "Post kodlash"
            # holati bilan bir xil ko'rinish.
            parts = ([self.head2] if self.head2 else []) + self.steps + [self.line if line is None else line]
            if self.logs:
                parts += ["", "\U0001F4DC Log:"] + list(self.logs)
        parts += ["", f"\u23F1 jami: {hms(time.time() - self.t0)}"]
        return "\n".join(parts)[-3500:]

    def add_log(self, line):
        line = line.strip()
        if line:
            with self.lock:
                self.logs.append(f"{time.strftime('%H:%M:%S')} {line[:160]}")

    def done(self, line):
        with self.lock:
            self.steps.append("\u2705 " + line)

    def send(self, line, force=False):
        with self.lock:
            self.line = line
        if force:
            self._push()

    def _push(self):
        if not self.job.status or time.time() < self.pause_until:
            return
        text = self.text()
        if text == self.sent:
            return
        try:
            r = api("progress", {**self.job.ident(), "text": text})
            wait = int(r.get("retry_after") or 0)
            if wait:
                self.pause_until = time.time() + wait
            else:
                self.sent = text
        except Exception as e:  # noqa: BLE001
            print("progress:", e, flush=True)

    def _loop(self):
        while not self.stop.wait(LIVE_SEC):
            self._push()

    def close(self):
        global LIVE
        self.stop.set()
        if LIVE is self:
            LIVE = None

    def transfer(self, kind):
        t0 = time.time()
        state = {"log": 0.0}

        def cb(cur, total):
            now = time.time()
            pct = cur * 100 / total if total else 0
            sp = cur / max(now - t0, 0.1) / 1048576
            eta = (total - cur) / 1048576 / sp if sp > 0 and total else 0
            self.send(f"{kind}\n{bar(pct)} {pct:.1f}%\n"
                      f"tezlik {sp:.2f} MB/s\n"
                      f"hajm {cur / 1048576:.1f} / {total / 1048576:.1f} MB\n"
                      f"o'tdi {hms(now - t0)} \u00B7 qoldi ~{hms(eta)}")
            if now - state["log"] >= 10 or cur >= total:
                state["log"] = now
                log(f"Telegram'ga {pct:.1f}% \u00B7 {cur / 1048576:.1f}/{total / 1048576:.1f} MB \u00B7 {sp:.2f} MB/s")
        return cb


def best_variant(text, base):
    """MASTER playlist matnidan eng baland variant manzili (topilmasa "").

    UZ: AniBla `?format=api` MASTER playlist beradi — ichida `#EXTINF` yo'q,
    faqat `#EXT-X-STREAM-INF` va variant playlistlarga havola. Davomiylikni
    bilish uchun avval variantga o'tish kerak.
    EN: highest-resolution variant URL out of a master playlist.
    """
    lines = text.splitlines()
    best = None
    for i, ln in enumerate(lines):
        if not ln.startswith("#EXT-X-STREAM-INF:"):
            continue
        uri = lines[i + 1].strip() if i + 1 < len(lines) else ""
        if not uri or uri.startswith("#"):
            continue
        h = re.search(r"RESOLUTION=\d+x(\d+)", ln)
        bw = re.search(r"BANDWIDTH=(\d+)", ln)
        key = (int(h.group(1)) if h else 0, int(bw.group(1)) if bw else 0)
        if best is None or key > best[0]:
            best = (key, urllib.parse.urljoin(base, uri))
    return best[1] if best else ""


def playlist_info(url, depth=0):
    """(davomiylik soniya, playlistmi). Master bo'lsa variantga o'tib o'qiydi.

    UZ: master playlist'da `#EXTINF` bo'lmagani uchun davomiylik 0 chiqardi —
    holat xabarida foiz hisoblanmasdi. Endi master bo'lsa variant playlist
    o'qiladi (panel botdagi `worker/src/anibla.rs::variants()` kabi).
    EN: probe only the head; follow master -> variant so duration is known.
    """
    try:
        head = head_text(url)
        if b"#EXTM3U" not in head[:64]:
            return 0.0, False
        text = (head.decode(errors="replace") if len(head) < 8192
                else fetch(url).decode(errors="replace"))
        if "#EXTINF:" not in text and "#EXT-X-STREAM-INF" in text and depth < 3:
            var = best_variant(text, url)
            if var:
                return playlist_info(var, depth + 1)
        return sum(float(m) for m in re.findall(r"#EXTINF:([\d.]+)", text)), True
    except Exception as e:  # noqa: BLE001
        log("playlist:", e)
        return 0.0, False


def playlist_duration(url):
    """Playlist bo'laklarining umumiy uzunligi (soniya); playlist bo'lmasa 0."""
    return playlist_info(url)[0]


def ffprobe(path, entry, stream=None):
    """Bitta qiymat (kenglik/balandlik/davomiylik, butun son) yoki None. JSON chiqishi: ffmpeg 8.x da CSV chiqishi yon ma'lumotli (ICC profil) videolarda
    buzilardi (w/h o'qilmay, Telegram'ga video 320x320 deb yozilardi)."""
    cmd = ["ffprobe", "-v", "error"]
    if stream:
        cmd += ["-select_streams", stream, "-show_entries", f"stream={entry}"]
    else:
        cmd += ["-show_entries", f"format={entry}"]
    cmd += ["-of", "json", str(path)]
    try:
        j = json.loads(subprocess.check_output(cmd, stderr=subprocess.DEVNULL).decode() or "{}")
        v = j["streams"][0][entry] if stream else j["format"][entry]
        n = int(float(v))
        return n if n > 0 else None
    except Exception:
        return None


def fetch(url, timeout=60):
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.read()


def fetch_retry(url, tries=4):
    """Playlist yuklash: vaqtinchalik xatoda (timeout) 4 martagacha qayta uriniladi."""
    err = None
    for i in range(tries):
        try:
            return fetch(url)
        except Exception as e:  # noqa: BLE001
            err = e
            time.sleep(2 * (i + 1))
    raise err


def head_text(url, limit=8192):
    """Manzilning FAQAT boshidagi `limit` bayt.

    UZ: AniPeak to'g'ridan-to'g'ri MP4 beradi — avval `fetch()` butun videoni
    xotiraga o'qib olardi (progresssiz, fayl ikki marta yuklanardi va foiz
    0.0% da qotardi). Endi bosh qism o'qiladi, qolganini ffmpeg o'zi oladi.
    EN: read only the first `limit` bytes so a direct MP4 is never pulled into memory.
    """
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read(limit)


def head_size(url):
    """Fayl hajmi (bayt) — foizni HAJMDAN hisoblash uchun. Aniqlanmasa 0.

    UZ: playlist bo'lmasa (to'g'ridan-to'g'ri MP4) foiz vaqt emas, hajm bo'yicha
    hisoblanadi — aks holda holat xabari abadiy "0.0%" ko'rsatardi.
    EN: content length for direct files (HEAD, then one-byte Range fallback).
    """
    try:
        req = urllib.request.Request(url, headers={"User-Agent": UA}, method="HEAD")
        with urllib.request.urlopen(req, timeout=30) as r:
            n = int(r.headers.get("Content-Length") or 0)
            if n > 0:
                return n
    except Exception as e:  # noqa: BLE001
        log("HEAD:", e)
    try:
        req = urllib.request.Request(url, headers={"User-Agent": UA, "Range": "bytes=0-0"})
        with urllib.request.urlopen(req, timeout=30) as r:
            cr = r.headers.get("Content-Range") or ""
            n = int(cr.rsplit("/", 1)[1]) if "/" in cr and cr.rsplit("/", 1)[1].isdigit() else 0
            if n > 0:
                return n
    except Exception as e:  # noqa: BLE001
        log("Range:", e)
    return 0


def segments(url):
    """Variant playlist'idagi bo'laklar: [(to'liq manzil, uzunlik)].
    Shifrlangan (EXT-X-KEY), fMP4 (EXT-X-MAP) yoki bayt oralig'i bo'lsa — None
    (unda ffmpeg o'zi yuklaydi). Playlist EMAS (to'g'ridan-to'g'ri MP4) bo'lsa —
    ham None, lekin butun fayl o'qilmaydi (faqat bosh qism tekshiriladi)."""
    try:
        head = head_text(url)
    except Exception as e:  # noqa: BLE001
        log("playlist:", e)
        return None
    if b"#EXTM3U" not in head[:64]:
        log(f"  playlist emas (to'g'ridan-to'g'ri fayl): {url.split('?')[0][-60:]}")
        return None
    text = fetch_retry(url).decode(errors="replace")
    if any(t in text for t in ("#EXT-X-KEY", "#EXT-X-MAP", "#EXT-X-BYTERANGE", "#EXT-X-STREAM-INF")):
        return None
    segs, dur = [], 0.0
    for ln in text.splitlines():
        ln = ln.strip()
        if ln.startswith("#EXTINF:"):
            try:
                dur = float(ln[8:].split(",")[0])
            except ValueError:
                dur = 0.0
        elif ln and not ln.startswith("#"):
            segs.append((urllib.parse.urljoin(url, ln), dur))
            dur = 0.0
    return segs or None


def download(url, out, live):
    """HLS -> mp4. Bo'laklar `PARALLEL` tadan bir vaqtda yuklanadi, ketma-ket
    bitta .ts ga qo'shiladi va ffmpeg qayta kodlamasdan mp4 ga o'tkazadi.

    `url` — `video` yoki `video\naudio`: ba'zi qismlarda o'zbekcha ovoz ALOHIDA
    playlist (worker `#EXT-X-MEDIA` dan tanlaydi), video bo'laklari ichidagi
    ovoz esa boshqa til (ruscha). Shunda video faqat videosi bilan, ovoz esa
    alohida playlistdan olinadi.
    Playlist g'ayrioddiy bo'lsa yoki manzil to'g'ridan-to'g'ri fayl (AniPeak
    MP4) bo'lsa — ffmpeg o'zi yuklaydi; foiz HAJMDAN hisoblanadi."""
    vurl, _, aurl = url.partition("\n")
    vurl, aurl = vurl.strip(), aurl.strip()
    try:
        vsegs = segments(vurl)
        asegs = segments(aurl) if aurl else []
    except Exception as e:  # noqa: BLE001
        log("playlist:", e)
        vsegs = asegs = None
    if not vsegs or asegs is None:
        log("parallel yuklab bo'lmaydi — ffmpeg o'zi yuklaydi")
        # To'g'ridan-to'g'ri fayl (MP4) bo'lsa hajm oldindan olinadi: holat
        # xabaridagi foiz hajmdan hisoblanadi (davomiylik noma'lum bo'lsa ham).
        # UZ: hajm faqat TO'G'RIDAN-TO'G'RI fayl uchun ma'lum (Content-Length).
        # Playlist (m3u8) matnining hajmi (~yuz bayt) umumiy hajm EMAS — aks
        # holda foiz darhol 100% bo'lib, "X MB / 0.0 MB" ko'rinardi.
        try:
            _dur, _is_pl = playlist_info(vurl)
        except Exception:  # noqa: BLE001
            _dur, _is_pl = 0.0, False
        size_total = 0 if (_is_pl or _dur) else head_size(vurl)
        if size_total:
            log(f"  fayl hajmi: {size_total / 1048576:.1f} MB")
        # Ulanish vaqtinchalik uzilsa (timeout) 3 martagacha qayta uriniladi.
        for i in range(3):
            try:
                return download_ffmpeg(vurl, out, live, aurl, size_total)
            except RuntimeError as e:
                if i == 2:
                    raise
                log(f"  ffmpeg {i + 1}/3 muvaffaqiyatsiz: {e} — qayta uriniladi")
                time.sleep(10 * (i + 1))
    if aurl:
        log(f"  alohida ovoz yo'li: {len(asegs)} bo'lak (video ichidagi ovoz tashlanadi)")
    par = PARALLEL_EXT if "external-hls" in vurl else PARALLEL
    jobs = [("v", k, u, d) for k, (u, d) in enumerate(vsegs)] + [("a", k, u, d) for k, (u, d) in enumerate(asegs)]
    total = sum(d for _, _, _, d in jobs)
    n = len(jobs)
    log(f"  yuklanmoqda: {n} bo'lak, {hms(sum(d for _, d in vsegs))}, {par} tadan parallel")
    parts = WORK / "parts"
    parts.mkdir(parents=True, exist_ok=True)
    t0 = time.time()
    lock = threading.Lock()
    st = {"bytes": 0, "done": 0, "dur": 0.0, "log": 0.0}

    def one(job):
        kind, idx, seg_url, d = job
        dest = parts / f"{kind}{idx:06d}.ts"
        err = None
        for attempt in range(6):
            try:
                data = fetch(seg_url, timeout=90)
                if not data:
                    raise RuntimeError("bo'sh javob")
                dest.write_bytes(data)
                with lock:
                    st["bytes"] += len(data)
                    st["done"] += 1
                    st["dur"] += d
                return
            except Exception as e:  # noqa: BLE001
                err = e
                time.sleep(min(2 * (attempt + 1), 10))
        raise RuntimeError(f"{'ovoz' if kind == 'a' else 'video'} {idx + 1}-bo'lagi yuklanmadi: {err}")

    with ThreadPoolExecutor(max_workers=par) as ex:
        pending = {ex.submit(one, jb) for jb in jobs}
        while pending:
            done_now = {f for f in pending if f.done()}
            for f in done_now:
                f.result()  # xato bo'lsa — shu yerda chiqadi
            pending -= done_now
            with lock:
                b, c, dsec = st["bytes"], st["done"], st["dur"]
            el = time.time() - t0
            pct = dsec * 100 / total if total else c * 100 / n
            sp = b / max(el, 0.1) / 1048576
            eta = el * (100 - pct) / pct if pct > 0.5 else 0
            est = f" (~{b / 1048576 * 100 / pct:.0f} MB bo'ladi)" if pct > 3 else ""
            live.send(f"\u2B07\uFE0F Saytdan yuklanmoqda ({par} oqim)\n{bar(pct)} {pct:.1f}%\n"
                      f"tezlik {sp:.2f} MB/s \u00B7 bo'lak {c}/{n}\n"
                      f"hajm {b / 1048576:.1f} MB{est}\n"
                      f"o'tdi {hms(el)} \u00B7 qoldi ~{hms(eta)}")
            if time.time() - st["log"] >= 10:
                st["log"] = time.time()
                log(f"saytdan {pct:.1f}% \u00B7 {b / 1048576:.1f} MB \u00B7 {sp:.2f} MB/s \u00B7 bo'lak {c}/{n}")
            if pending:
                time.sleep(0.5)
    el = time.time() - t0
    log(f"  bo'laklar tayyor: {st['bytes'] / 1048576:.1f} MB, {hms(el)}, "
        f"o'rtacha {st['bytes'] / max(el, 0.1) / 1048576:.2f} MB/s")

    # Bo'laklar ketma-ket bitta .ts ga (MPEG-TS bo'laklarini shunday qo'shish to'g'ri).
    def join(kind, count):
        dst = WORK / f"{kind}.ts"
        with open(dst, "wb") as w:
            for k in range(count):
                f = parts / f"{kind}{k:06d}.ts"
                with open(f, "rb") as r:
                    shutil.copyfileobj(r, w, 4 * 1048576)
                f.unlink()
        return dst
    vts = join("v", len(vsegs))
    ats = join("a", len(asegs)) if asegs else None
    live.send("\U0001F9E9 Bo'laklar mp4 ga yig'ilmoqda...")
    log("  mp4 ga yig'ilmoqda (qayta kodlamasdan)" + (", o'zbekcha ovoz bilan" if ats else "") + "...")
    cmd = ["ffmpeg", "-nostdin", "-y", "-hide_banner", "-loglevel", "error", "-i", str(vts)]
    if ats:
        cmd += ["-i", str(ats), "-map", "0:v:0", "-map", "1:a:0"]
    else:
        cmd += ["-map", "0:v:0?", "-map", "0:a?"]
    cmd += ["-c", "copy", "-bsf:a", "aac_adtstoasc", "-movflags", "+faststart", str(out)]
    r = subprocess.run(cmd, capture_output=True, text=True)
    vts.unlink(missing_ok=True)
    if ats:
        ats.unlink(missing_ok=True)
    if r.returncode != 0 or not out.exists() or out.stat().st_size == 0:
        raise RuntimeError("mp4 ga yig'ib bo'lmadi: " + ((r.stderr or "").strip().splitlines() or ["?"])[-1][:200])
    return time.time() - t0


def probe_host(url):
    """Xato sababini aniq ko'rsatish uchun: video serveriga (host:port) bevosita ulanib ko'riladi.
    Qaytadi: xato matniga qo'shiladigan qisqa izoh (ulanish bo'lsa bo'sh)."""
    import socket
    try:
        u = urllib.parse.urlsplit(url)
        host, port = u.hostname, u.port or (443 if u.scheme == "https" else 80)
        if not host:
            return ""
        t0 = time.time()
        with socket.create_connection((host, port), timeout=10):
            pass
        return f" [server {host}:{port} ga ulanish bor ({time.time() - t0:.1f} s) — xato keyinroq]"
    except Exception as e:  # noqa: BLE001
        return f" [server {host}:{port} ga GitHub serveridan ulanib bo'lmadi: {e}]"


def download_ffmpeg(url, out, live, audio="", size_total=0):
    """HLS -> mp4 (qayta kodlamasdan). ffmpeg `-progress` dan foiz.

    `audio` — alohida ovoz playlisti (bo'lsa, videoning ichki ovozi o'rniga).
    `size_total` — fayl hajmi (to'g'ridan-to'g'ri MP4 uchun): davomiylik
    noma'lum bo'lsa foiz shundan hisoblanadi, aks holda xabar "0.0%" da qotardi."""
    total, is_playlist = playlist_info(url)
    if is_playlist:
        size_total = 0
    elif not total:
        size_total = size_total or head_size(url)
    dur = hms(total) if total else "davomiyligi noma'lum (to'g'ridan-to'g'ri fayl)"
    log(f"  yuklanmoqda: {url} ({dur})")
    cmd = ["ffmpeg", "-nostdin", "-y", "-hide_banner", "-loglevel", "warning", "-progress", "pipe:1",
           "-user_agent", UA, "-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "10", "-rw_timeout", "30000000",
           "-i", url] + (["-user_agent", UA, "-i", audio, "-map", "0:v:0", "-map", "1:a:0"] if audio
                         else ["-map", "0:v:0?", "-map", "0:a?"]) + ["-c", "copy",
           "-bsf:a", "aac_adtstoasc", "-movflags", "+faststart", str(out)]
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, bufsize=1)
    errs = deque(maxlen=20)

    def read_err():
        for ln in p.stderr:
            ln = ln.strip()
            if ln:
                errs.append(ln)
                log("ffmpeg:", ln)
    reader = threading.Thread(target=read_err, daemon=True)
    reader.start()
    t0 = time.time()
    last_log = 0.0
    cur_t = size = 0
    last_prog_t = time.time()  # oxirgi haqiqiy taraqqiyot (watchdog)
    last_size_t = time.time()  # oxirgi marta bayt kelgan vaqt (0 bayt tekshiruvi)
    STALL = float(os.environ.get("DL_STALL", "300"))  # 5 daqiqa o'zgarmasa — qotgan
    # Manzil umuman javob bermasa (o'lgan/eski AniPeak havolasi): bayt kelmaydi —
    # 5 daqiqa kutmasdan tezroq to'xtatamiz, navbat behuda band bo'lmasin.
    NOSTART = float(os.environ.get("DL_NOSTART", "90"))
    for line in p.stdout:
        k, _, v = line.strip().partition("=")
        if k == "out_time_us" and v.isdigit():
            if int(v) / 1e6 > cur_t:
                last_prog_t = time.time()
            cur_t = int(v) / 1e6
        elif k == "total_size" and v.isdigit():
            if int(v) > size:
                last_prog_t = last_size_t = time.time()
            size = int(v)
        elif k == "progress":
            now = time.time()
            el = now - t0
            if now - last_prog_t > STALL:
                p.kill()
                raise RuntimeError(f"yuklash qotdi — {STALL:.0f} s davomida taraqqiyot yo'q (havola javob bermayapti)")
            if size == 0 and now - last_size_t > NOSTART:
                p.kill()
                raise RuntimeError(f"manzildan {NOSTART:.0f} s ichida bir bayt ham kelmadi — havola o'lgan bo'lishi mumkin"
                                   + probe_host(url))
            sp = size / max(el, 0.1) / 1048576
            # Foiz: playlist davomiyligi bo'lsa vaqtdan, aks holda (to'g'ridan-to'g'ri
            # MP4) hajmdan. Ikkalasi ham noma'lum bo'lsa — foizsiz ko'rsatamiz.
            pct = -1.0
            if total > 0:
                pct = cur_t * 100 / total
            elif size_total > 0:
                pct = size * 100 / size_total
            if pct >= 0:
                pct = min(pct, 100.0)
                eta = el * (100 - pct) / pct if pct > 0.5 else 0
                if total > 0:
                    est = f" (~{size / 1048576 * 100 / pct:.0f} MB bo'ladi)" if pct > 3 else ""
                    body = f"{size / 1048576:.1f} MB{est} · {sp:.2f} MB/s"
                else:
                    body = f"{size / 1048576:.1f} / {size_total / 1048576:.1f} MB · {sp:.2f} MB/s"
                live.send(f"⬇️ Saytdan yuklab olinmoqda\n{bar(pct)} {pct:.1f}%\n"
                          f"{body}\n"
                          f"o'tdi {hms(el)} · qoldi ~{hms(eta)}")
                logline = f"saytdan {pct:.1f}% · {size / 1048576:.1f} MB · {sp:.2f} MB/s"
            else:
                live.send(f"⬇️ Saytdan yuklab olinmoqda\n{size / 1048576:.1f} MB · {sp:.2f} MB/s\n"
                          f"o'tdi {hms(el)}")
                logline = f"saytdan {size / 1048576:.1f} MB · {sp:.2f} MB/s"
            if now - last_log >= 10:
                last_log = now
                log(logline + (f" · {hms(cur_t)}/{hms(total)}" if total else ""))
    code = p.wait()
    reader.join(timeout=5)
    if code != 0 or not out.exists() or out.stat().st_size == 0:
        raise RuntimeError("ffmpeg xatosi: " + (list(errs) or ["?"])[-1][:200] + probe_host(url))
    return time.time() - t0


# TELEGRAM'GA TEZ YUKLASH (foydalanuvchi talabi). Pyrogram katta faylni BITTA
# ulanishda (4 ta so'rov navbatda) yuboradi. Bu yerda bo'laklar (512 KB) `UP_CONN`
# ta alohida ulanish x `UP_WORKERS` ta so'rov bilan parallel yuboriladi. Har
# bo'lak xato/FloodWait bo'lsa qayta yuboriladi (Pyrogram'niki xatoni yutib
# yuborardi). Biror sabab bilan ishlamasa — Pyrogram'ning o'z usuli.
UP_CONN = int(os.environ.get("UP_CONN", "4"))
UP_WORKERS = int(os.environ.get("UP_WORKERS", "4"))
PART = 512 * 1024


async def fast_save_file(app, orig, path, progress=None, progress_args=(), file_id=None, file_part=0):
    import math
    from pyrogram import raw
    from pyrogram.errors import FloodWait
    from pyrogram.session import Session
    size = os.path.getsize(path) if isinstance(path, (str, Path)) else 0
    # Kichik fayl (rasm), qayta yuborish (`file_id`) yoki fayl yo'li emas — asl usul.
    if file_id is not None or size <= 10 * 1048576 or UP_CONN <= 1:
        return await orig(path, progress=progress, progress_args=progress_args, file_id=file_id, file_part=file_part)
    total = int(math.ceil(size / PART))
    fid = app.rnd_id()
    dc, key, test = await app.storage.dc_id(), await app.storage.auth_key(), await app.storage.test_mode()
    sessions = [Session(app, dc, key, test, is_media=True) for _ in range(UP_CONN)]
    queue = asyncio.Queue()
    for i in range(total):
        queue.put_nowait(i)
    sent = [0]

    async def worker(sess):
        with open(path, "rb") as f:
            while True:
                try:
                    i = queue.get_nowait()
                except asyncio.QueueEmpty:
                    return
                f.seek(i * PART)
                chunk = f.read(PART)
                for attempt in range(8):
                    try:
                        await sess.invoke(raw.functions.upload.SaveBigFilePart(
                            file_id=fid, file_part=i, file_total_parts=total, bytes=chunk))
                        break
                    except FloodWait as e:
                        log(f"Telegram FloodWait {e.value} s")
                        await asyncio.sleep(int(e.value) + 1)
                    except Exception as e:  # noqa: BLE001
                        if attempt == 7:
                            raise RuntimeError(f"{i}-bo'lak Telegram'ga yuborilmadi: {e}")
                        await asyncio.sleep(2 * (attempt + 1))
                sent[0] += len(chunk)
                if progress:
                    progress(min(sent[0], size), size, *progress_args)

    started = []
    try:
        for sess in sessions:
            await sess.start()
            started.append(sess)
        log(f"Telegram'ga {UP_CONN} ulanish x {UP_WORKERS} so'rov bilan yuklanmoqda ({total} bo'lak)")
        await asyncio.gather(*[worker(sess) for sess in started for _ in range(UP_WORKERS)])
    finally:
        for sess in started:
            try:
                await sess.stop()
            except Exception:  # noqa: BLE001
                pass
    return raw.types.InputFileBig(id=fid, parts=total, name=os.path.basename(str(path)))


async def upload(app, job, out, thumb, live):
    extra = {}
    for k, v in (("duration", ffprobe(out, "duration")),
                 ("width", ffprobe(out, "width", "v:0")),
                 ("height", ffprobe(out, "height", "v:0"))):
        if v:
            extra[k] = v
    if thumb.exists() and thumb.stat().st_size > 0:
        extra["thumb"] = str(thumb)
    orig = app.save_file

    async def patched(path, progress=None, progress_args=(), file_id=None, file_part=0):
        return await fast_save_file(app, orig, path, progress, progress_args, file_id, file_part)

    def send():
        return app.send_video(
            job.channel, str(out), caption=job.caption[:1024], file_name=f"{job.file_name}.mp4",
            supports_streaming=True, disable_notification=True,
            progress=live.transfer("⬆️ Telegram'ga yuklanmoqda"), **extra)

    app.save_file = patched
    try:
        m = await send()
    except Exception as e:  # noqa: BLE001
        log(f"tez yuklash ishlamadi ({e}) — oddiy usulda qayta urinilmoqda")
        app.save_file = orig
        m = await send()
    finally:
        app.save_file = orig
    if not m:
        raise RuntimeError("Telegram'ga yuklanmadi")
    return m.id


async def upload_doc(app, job, path, caption, name, live, label):
    """Faylni yopiq kanalga HUJJAT qilib yuklaydi (tez usul, bo'lmasa oddiy); qaytadi: xabar raqami."""
    orig = app.save_file

    async def patched(p, progress=None, progress_args=(), file_id=None, file_part=0):
        return await fast_save_file(app, orig, p, progress, progress_args, file_id, file_part)

    def send():
        return app.send_document(job.channel, str(path), caption=caption[:1024], file_name=name, force_document=True,
                                 disable_notification=True, progress=live.transfer(label))

    app.save_file = patched
    try:
        m = await send()
    except Exception as e:  # noqa: BLE001
        log(f"tez yuklash ishlamadi ({e}) — oddiy usulda qayta urinilmoqda")
        app.save_file = orig
        m = await send()
    finally:
        app.save_file = orig
    if not m:
        raise RuntimeError("Telegram'ga yuklanmadi")
    return m.id


async def upload_video_part(app, job, path, name, caption, live, label):
    """Bo'lakni Telegram'da OCHILADIGAN video (`supports_streaming`) qilib yuklaydi; qaytadi: xabar raqami."""
    extra = {}
    for k, v in (("duration", ffprobe(path, "duration")), ("width", ffprobe(path, "width", "v:0")), ("height", ffprobe(path, "height", "v:0"))):
        if v:
            extra[k] = v
    th = Path(str(path) + ".jpg")
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-ss", "3", "-i", str(path), "-frames:v", "1", "-vf", "scale='min(320,iw)':-2", "-q:v", "5", str(th)])
    if th.exists() and 0 < th.stat().st_size < 200_000:
        extra["thumb"] = str(th)
    orig = app.save_file

    async def patched(p, progress=None, progress_args=(), file_id=None, file_part=0):
        return await fast_save_file(app, orig, p, progress, progress_args, file_id, file_part)

    def send():
        return app.send_video(job.channel, str(path), caption=caption[:1024], file_name=name, supports_streaming=True,
                              disable_notification=True, progress=live.transfer(label), **extra)

    app.save_file = patched
    try:
        m = await send()
    except Exception as e:  # noqa: BLE001
        log(f"tez yuklash ishlamadi ({e}) — oddiy usulda qayta urinilmoqda")
        app.save_file = orig
        m = await send()
    finally:
        app.save_file = orig
        th.unlink(missing_ok=True)
    if not m:
        raise RuntimeError("Telegram'ga yuklanmadi")
    return m.id


def part_caption(job, i, n):
    """Har qism ostidagi izoh: Anibla'dagi anime/qism, Ilovada qo'shiladigan anime/bo'lim/qism va bo'lak raqami."""
    lines = [ln.strip() for ln in job.caption.splitlines() if ln.strip()]
    anibla = " · ".join(ln for ln in lines if not ln.startswith("\U0001F4F1"))
    app = job.app_label or next((ln.split(":", 1)[1].strip() for ln in lines if ln.startswith("\U0001F4F1") and ":" in ln), "")
    out = [f"\U0001F39E Anibla: {anibla}" if anibla else "", f"\U0001F4F1 Ilovada: {app}" if app else "", f"\U0001F4E6 Bo'lak {i}/{n}"]
    return "\n".join(x for x in out if x)[:1024]


def _ambiguous(ex) -> bool:
    """Xato "yuborildi yoki yuborilmadi" ekanini bildiradimi (timeout/tarmoq uzilishi).

    UZ: bunday xatoda qayta yuborish kanalda TAKROR qism yaratishi mumkin — shuning
    uchun avval kanal tekshiriladi. Aniq javob (4xx: bot admin emas, chat topilmadi)
    esa noaniq emas: uni darhol keyingi botga uzatish xavfsiz.
    """
    m = f"{type(ex).__name__}: {ex}".lower()
    return any(k in m for k in ("timeout", "timed out", "urlerror", "connection reset",
                                "remote disconnected", "connection aborted", "incompleteread",
                                "badstatusline", "broken pipe", "connection refused"))


async def upload_via_bot(app, job, out, size, w, h, dur, live, bot):
    """\"Ilova uchun\": video R2'SIZ va worker orqali o'tmasdan, Bot API bilan ALOHIDA kanalga BAYT bo'yicha aniq 20 MiB li FAYL qismlarida yuklanadi.
    Qismlar Bot API `getFile` (aynan 20 MiB gacha) bilan qaytarib olinadi. `done` da `bot_parts` va `fids` yuboriladi."""
    token, chat = bot
    bots = [token] + botparts.extra_bots(os.environ.get("ENCODE_TOKEN", ""))
    n_total = max(2, -(-size // botparts.PART))
    live.send(f"✂️ {size / 1048576:.0f} MB — bayt bo'yicha 20 MiB li qismlarga bo'linadi (~{n_total} qism)", force=True)
    ids, fids = [], []
    t_up = time.time()
    done_sent = False
    base = re.sub(r"\s+", " ", job.file_name).strip() or f"video_{job.id}"
    cool = {}
    # Bitta urinishning chegarasi. Ilgari `_call` ichida 8 urinish x 300 s bor edi —
    # bot qotib qolsa IKKINCHI botga o'tish umuman boshlanmasdi (foydalanuvchi:
    # "1-qism yuklandi, 2-qism 5 daqiqadan beri kelmayapti"). Endi urinish qisqa,
    # xatoni `push()` o'zi hal qiladi va keyingi botga o'tadi.
    up_timeout = int(os.environ.get("UP_TIMEOUT", "120"))
    bot_cool = int(os.environ.get("BOT_COOL", "60"))

    class Ambiguous(Exception):
        """Yuborilgan bo'lishi HAM, bo'lmagan bo'lishi HAM mumkin (tarmoq uzildi).

        Bunday holatda darhol qayta yuborilsa kanalda TAKROR qism paydo bo'ladi,
        shuning uchun avval kanal tekshiriladi (`landed`)."""

        def __init__(self, bot_i: int, fname: str, err: str):
            self.bot = bot_i
            self.fname = fname
            super().__init__(err)

    def push(i, pth, fname, cap):
        """Qismni yuklaydi — AVVAL 1-bot.

        UZ: botlarga ham akkauntdagidek cheklov (429) qo'yiladi. Shuning uchun bu yerda
        parallel emas, TARTIB bilan yuklanadi: 1-bot yuklaydi; u cheklov bersa — o'sha
        cheklov muddatida chetlab o'tiladi va 2-bot yuklaydi; muddat tugagach yana 1-bot.
        """
        fails = []
        attempts = 0
        wait_until = time.time() + 900  # hamma bot cheklangan bo'lsa shu qadar kutamiz
        while attempts < len(bots) + 2:
            now = time.time()
            ready = [b for b in range(len(bots)) if cool.get(b, 0) <= now]
            if not ready:
                if now > wait_until:
                    break
                time.sleep(max(0.5, min(min(cool.values()) - now, 120)))
                continue
            b = ready[0]
            attempts += 1
            log(f"  qism {i + 1}: {b + 1}-bot yuklaydi ({fname})")
            try:
                m, f = botparts.send_document(bots[b], chat, pth, fname, cap, raise_flood=True,
                                              tries=1, timeout=up_timeout)
                return m, f
            except botparts.Flood as e:
                cool[b] = time.time() + e.retry_after
                fails.append(f"{b + 1}-bot: cheklov {e.retry_after}s")
            except Exception as e:  # noqa: BLE001
                cool[b] = time.time() + bot_cool
                fails.append(f"{b + 1}-bot: {e}")
                if _ambiguous(e):
                    raise Ambiguous(b, fname, str(e)) from e
        raise RuntimeError("qism hech bir bot bilan yuklanmadi — " + " · ".join(fails))

    # Qismlar KETMA-KET yuboriladi: kanaldagi xabarlar tartibi ham 1,2,3... bo'lishi kerak
    # (parallel yuborilsa qaysi biri tez tugasa, o'sha oldin paydo bo'lardi: 2,1,4,3...).
    # Tezlik uchun `UP_PARTS` ni oshirish mumkin, lekin tartib buziladi.
    conc = max(1, int(os.environ.get("UP_PARTS", "1")))

    async def landed(fname):
        """Kanalda shu nomli qism paydo bo'lganmi — `message_id` (aks holda `None`).

        UZ: akkaunt jurnalga emas, faqat KANALGA qaraydi: yuborilgan bo'lsa qayta
        yubormaymiz (kanalda takror 20 MiB qism paydo bo'lmasin)."""
        for wait in (0, 5):
            if wait:
                await asyncio.sleep(wait)
            try:
                async for m in app.get_chat_history(chat, limit=6):
                    d = getattr(m, "document", None)
                    if d is not None and (d.file_name or "") == fname:
                        return int(m.id)
            except Exception as e:  # noqa: BLE001
                log("kanal tekshiruvi:", e)
                return None
        return None

    async def one(i, pth, fname, cap):
        """Bitta qism: yuklaydi; tarmoq uzilgan bo'lsa — kanalni tekshirib, takrorlamaydi."""
        try:
            return await asyncio.to_thread(push, i, pth, fname, cap)
        except Ambiguous as a:
            mid = await landed(a.fname)
            if mid:
                fid = await asyncio.to_thread(botparts.forward_fid, bots[a.bot], chat, mid)
                log(f"  ⚠️ qism {i + 1}: {a} — aslida yuborilgan (xabar {mid}), takror yuborilmadi")
                return mid, fid
            return await asyncio.to_thread(push, i, pth, fname, cap)

    async def flush(batch):
        """Bir yo'la `conc` ta qismni yuboradi; tartib saqlanadi."""
        res = await asyncio.gather(*[one(i, pth, fn, cp) for i, _n, pth, fn, cp in batch])
        for (i, _n, pth, _fn, _cp), (mid, fid) in zip(batch, res):
            pth.unlink(missing_ok=True)
            ids.append(mid)
            fids.append(fid)

    try:
        gen = botparts.iter_parts(out, WORK / "bparts")
        batch = []
        while True:
            nxt = await asyncio.to_thread(next, gen, None)
            if nxt is None:
                if batch:
                    await flush(batch)
                break
            i, n, part = nxt
            cap = part_caption(job, i + 1, n)
            live.send(f"⬆️ Telegram'ga yuklanmoqda: qism {i + 1}/{n} ({part.stat().st_size / 1048576:.1f} MB)")
            batch.append((i, n, part, f"{base}.part{i + 1:03d}", cap))
            if len(batch) >= conc:
                await flush(batch)
                batch = []
        live.done(f"Telegram'ga {len(ids)} qismda yuklandi · {hms(time.time() - t_up)}")
        live.close()
        done_sent = True
        api("done", {**job.ident(), "ok": True, "channel_msg": ids[0], "parts": ids, "fids": fids, "bot_parts": True, "key": "", "app_n": job.app_n,
                     "size": size, "height": int(h or 0), "text": live.text(f"✅ Tayyor ({size / 1048576:.0f} MB, {len(ids)} qism)")})
    except BaseException as e:  # noqa: BLE001
        # Qisman yuklangan qismlar kanalda qolmasin. `done` natijasi noaniq bo'lsa (tarmoq uzildi) — qismlar TEGILMAYDI (server qabul qilgan bo'lishi mumkin).
        if not done_sent or isinstance(e, Lost):
            for m in ids:
                botparts.delete_message(token, chat, m)
        raise
    log(f"  ✅ #{job.id} {len(ids)} qismda Telegram'ga qo'yildi")


async def upload_parts(app, job, out, size, live, duration):
    """2 GB dan katta video: kalit-kadr chegaralarida (qayta kodlashsiz) ~1,7 GB li OCHILADIGAN mp4 qismlarga bo'linadi (Telegram'da to'g'ridan-to'g'ri
    ko'riladi, shifrsiz), har qism ketma-ket kanalga video qilib yuklanadi (yuklangach diskdan o'chadi). Qaytadi: xabar raqamlari."""
    parts = await asyncio.to_thread(stage.split_playable, out, WORK / "segs", float(duration or 0), size)
    ids = []
    for i, part in enumerate(parts):
        log(f"  qism {i + 1}/{len(parts)}: {part.stat().st_size / 1048576:.0f} MB Telegram'ga yuklanmoqda")
        try:
            mid = await upload_video_part(app, job, part, f"{job.file_name}_p{i + 1}.mp4", f"ARUSTAGE {job.file_name} {i + 1}/{len(parts)}",
                                          live, f"⬆️ Telegram'ga yuklanmoqda (qism {i + 1}/{len(parts)})")
        finally:
            part.unlink(missing_ok=True)
        ids.append(mid)
    return ids


def session_api_id():
    """Sessiya faylidagi api_id (sessiya qaysi ilova bilan yaratilgan bo'lsa)."""
    try:
        import sqlite3
        c = sqlite3.connect(f"file:{SESSION}.session?mode=ro", uri=True)
        return int(c.execute("SELECT api_id FROM sessions").fetchone()[0] or 0)
    except Exception:
        return 0


def claim():
    """Navbatdagi video (yo'q bo'lsa — None)."""
    try:
        r = api("claim", {"runner": RUNNER})
    except Exception as e:  # noqa: BLE001
        log("claim:", e)
        return None
    return Job(r) if r.get("job") else None


def start_heartbeat(job_id):
    """Har 5 daqiqada ijara (lease) yangilanadi — uzoq yuklashda job boshqa
    run tomonidan qayta claim bo'lib ketmasin. Ijara hozir 20 daqiqa."""
    def beat():
        while True:
            time.sleep(300)
            try:
                api("lease", {"runner": RUNNER, "id": job_id})
            except Exception:
                pass  # vaqtinchalik tarmoq xatosi — keyingi urinishda
    threading.Thread(target=beat, daemon=True).start()


async def process(app, job):
    live = Live(job)
    shutil.rmtree(WORK, ignore_errors=True)
    WORK.mkdir(parents=True)
    out = WORK / "video.mp4"
    thumb = WORK / "thumb.jpg"
    log(f"#{job.id}: {job.caption.replace(chr(10), ' | ')} (urinish {job.attempt}, run {RUNNER})")
    start_heartbeat(job.id)
    try:
        if not job.channel:
            raise Fatal("yopiq kanal (TG_CHANNEL_ID) worker'da sozlanmagan")
        if not job.url:
            raise Fatal("video manzili yo'q")
        live.send("⏳ boshlanmoqda...", force=True)
        el = await asyncio.to_thread(download, job.url, out, live)
        size = out.stat().st_size
        w, h, dur = ffprobe(out, "width", "v:0"), ffprobe(out, "height", "v:0"), ffprobe(out, "duration")
        live.done(f"Yuklab olindi: {size / 1048576:.1f} MB · {w or '?'}x{h or '?'} · {hms(dur or 0)} · {hms(el)} da")
        # Eski bosqich matni ("🧩 Bo'laklar mp4 ga yig'ilmoqda...") panelda qolib ketmasin.
        live.send("\U0001F5BC kadr tayyorlanmoqda...", force=True)
        log(f"  yuklab olindi: {size / 1048576:.1f} MB")
        # "Ilova uchun": R2'siz, Bot API bilan ALOHIDA kanalga vaqt bo'yicha ~18 MiB li qismlarda (hajm cheklovi yo'q).
        bot = botparts.creds(os.environ.get("ENCODE_TOKEN", "")) if job.target else None
        if bot:
            await upload_via_bot(app, job, out, size, w, h, dur, live, bot)
            return
        if size > MAX_BYTES:
            if not job.target:
                raise Fatal(f"fayl {size / 1048576:.0f} MB — Telegram chegarasi 2 GB. Pastroq sifatni tanlang.")
            # Ilova uchun: katta video Telegram'da ochiladigan mp4 qismlarga bo'linib qo'yiladi; qismlar kodlovchilarga `origin_parts` bo'lib beriladi.
            live.send(f"✂️ {size / 1048576:.0f} MB — 2 GB dan katta: ochiladigan qismlarga bo'lib Telegram'ga yuklanadi", force=True)
            t_up = time.time()
            ids = await upload_parts(app, job, out, size, live, dur)
            live.done(f"Telegram'ga {len(ids)} qismda yuklandi · {hms(time.time() - t_up)}")
            live.close()
            try:
                api("done", {**job.ident(), "ok": True, "channel_msg": ids[0], "parts": ids, "key": "",
                             "size": size, "height": int(h or 0), "text": live.text(f"✅ Tayyor ({size / 1048576:.0f} MB, {len(ids)} qism)")})
            except Lost:
                for mid in ids:
                    try:
                        await app.delete_messages(job.channel, mid)
                    except Exception:  # noqa: BLE001
                        pass
                raise
            log(f"  ✅ #{job.id} {len(ids)} qismda Telegram'ga qo'yildi")
            return
        subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-ss", "10", "-i", str(out), "-frames:v", "1",
                        "-vf", "scale='min(320,iw)':-2", "-q:v", "5", str(thumb)])
        # Telegram'ga yuklanadigan fayl avval R2'ga yoziladi; yuklovchi workflow kanalga yuboradi va `done` ni o'zi chaqiradi.
        if r2client is not None:
            import base64
            ex = {k: v for k, v in (("duration", ffprobe(out, "duration")), ("width", w), ("height", h)) if v}
            live.send(f"\U0001F4E6 R2'ga yozilmoqda ({size / 1048576:.0f} MB)...", force=True)
            # Qaytarish (`done`) matni: yuklab olish bosqichlari qisqa; eski log qatorlari (R2/Telegram'dan oldingi) qo'shilmaydi.
            steps_txt = "\n".join(live.steps)
            dest = {"mode": "video", "to": int(job.channel), "caption": job.caption[:1024], "file_name": f"{job.file_name}.mp4",
                    "supports_streaming": True, "disable_notification": True, "lease": {"t": "anibla_jobs", "id": int(job.id)},
                    "callback": {"path": "/api/anibla/done", "on_lost_delete": True,
                                 "body": {**job.ident(), "ok": True, "channel_msg": "$MSG_ID", "size": size,
                                          "height": int(h or 0), "text": f"{steps_txt}\n\u2705 R2 \u2192 Telegram'ga yetkazildi ({size / 1048576:.1f} MB)".strip()}},
                    **ex}
            if thumb.exists() and 0 < thumb.stat().st_size < 200_000:
                dest["thumb_b64"] = base64.b64encode(thumb.read_bytes()).decode()
            ok_r2 = await asyncio.to_thread(r2client.deliver, os.environ["API_BASE"], os.environ["ENCODE_TOKEN"], out,
                                           f"anibla_{job.id}_{int(time.time())}.mp4", dest, log, "arumediatv-anibla")
            if ok_r2:
                live.done("R2'ga yozildi")
                # Yakuniy holat panelga ALBATTA yetsin (avval `close` undan oldin yuborilmasdi) — yetkazish yuklovchi workflow'da, shu panelni u tugagach worker yangilaydi.
                live.send("\U0001F4E4 Telegram'ga yuklovchi workflow yetkazadi (navbatda). Tayyor bo'lgach shu xabar yangilanadi.", force=True)
                live._push()
                live.close()
                log(f"  #{job.id} R2'ga topshirildi")
                return
        log("Telegram'ga yuklanmoqda (yopiq kanal orqali)...")
        live.send("⬆️ Telegram'ga yuklanmoqda...", force=True)
        t_up = time.time()
        msg = await upload(app, job, out, thumb, live)
        live.done(f"Telegram'ga yuklandi · {hms(time.time() - t_up)}")
        log(f"  kanalga yuklandi: xabar {msg}")
        live.close()
        try:
            api("done", {**job.ident(), "ok": True, "channel_msg": msg,
                         "size": size, "height": int(h or 0),
                         "text": live.text(f"✅ Tayyor ({size / 1048576:.1f} MB)")})
        except Lost:
            # Shu orada navbatdan olib tashlangan — kanaldagi nusxa ham kerak emas.
            await app.delete_messages(job.channel, msg)
            raise
        log(f"  ✅ #{job.id} yuborildi")
    except Lost:
        log(f"  #{job.id} navbatdan olib tashlandi yoki boshqa run'ga o'tdi")
    except Exception as ex:  # noqa: BLE001
        log(f"  #{job.id} XATO: {ex}")
        live.close()
        try:
            api("done", {**job.ident(), "ok": False, "fatal": isinstance(ex, Fatal),
                         "error": str(ex)[:300], "text": live.text("")})
        except Exception:
            pass
    finally:
        live.close()
        shutil.rmtree(WORK, ignore_errors=True)


def on_cancel(signum, frame):
    """Run bekor qilindi — yuklanayotgan video navbatga qaytadi."""
    if CURRENT:
        try:
            api("done", {**CURRENT.ident(), "ok": False, "cancelled": True})
        except Exception:
            pass
        print("Run bekor qilindi — video navbatga qaytarildi", flush=True)
    os._exit(0)


def watchdog():
    """QATTIQ chegara: qadam (va demak run) belgilangan daqiqadan oshmaydi.

    UZ: Yuklash 5 daqiqada tugab, run 1,5 soat "ishlab" turgan holat shu bilan
    yopiladi — bitta tarmoq chaqiruvi qotib qolsa ham run o'zi tugaydi, video
    navbatga qaytadi va keyingi run uni qaytadan oladi.
    """
    hard = int(os.environ.get("HARD_MIN", "200")) * 60
    if hard <= 0:
        return
    time.sleep(hard)
    print(f"Qattiq chegara ({hard // 60} daq) — run to'xtatiladi", flush=True)
    on_cancel(0, None)


# ONE=1 — bitta run FAQAT BITTA video yuklaydi (encode workflowlari kabi);
# navbatda yana ish bo'lsa workflow "Davom ettirish" qadami o'zi yangi run ochadi.
ONE = os.environ.get("ONE", "") == "1"

async def main():
    global CURRENT
    import pyrogram.utils
    from pyrogram import Client
    # Pyrogram 2.0.106: yangi kanallar raqami eski chegaradan kichik ("Peer id invalid").
    pyrogram.utils.MIN_CHANNEL_ID = -1009999999999
    api_id = session_api_id() or int(os.environ["TG_API_ID"])
    app = Client(SESSION, api_id=api_id, api_hash=os.environ["TG_API_HASH"], no_updates=True)
    done = 0
    async with app:
        # Kanal Pyrogram peer keshida bo'lsin.
        async for _ in app.get_dialogs():
            pass
        while time.time() - T0 < START_BUDGET and not (ONE and done >= 1):
            job = claim()
            if not job:
                break
            CURRENT = job
            try:
                await process(app, job)
                done += 1
            finally:
                CURRENT = None
    log(f"Run tugadi: {done} ta video.")
    # Workflow'ga ish bajarilganini bildirish ("Davom ettirish" qadami uchun).
    out = os.environ.get("GITHUB_OUTPUT")
    if out:
        with open(out, "a") as fh:
            fh.write(f"worked={'1' if done else '0'}\n")


if __name__ == "__main__":
    import signal
    signal.signal(signal.SIGINT, on_cancel)
    signal.signal(signal.SIGTERM, on_cancel)
    threading.Thread(target=watchdog, daemon=True).start()
    asyncio.run(main())
    # QAT'IY: jarayon DARHOL tugaydi. `sys.exit()` yashirin (daemon bo'lmagan) oqimlarni
    # kutadi — tarmoqda qotib qolgan bitta chaqiruv qadamni soatlab "ishlayotgan" qilib
    # ko'rsatardi (foydalanuvchi: "yuklash 5 daqiqada tugadi, run 1,5 soat o'chmadi").
    print("Run tugadi — jarayon yopilmoqda", flush=True)
    sys.stdout.flush()
    sys.stderr.flush()
    os._exit(0)
