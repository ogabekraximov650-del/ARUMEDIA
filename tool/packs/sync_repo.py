#!/usr/bin/env python3
"""`tool/packs/` fayllarini (va `tool/encode/run.py`, `tool/post/`, `tool/anibla/` ni) avtoencode reposiga (boshqa akkaunt) yangilaydi.

MUHIM: to'plam Actions'i (`packs.yml`) BOSHQA akkauntdagi repoda ishlaydi va
uning kodi o'sha yerga NUSXA qilib qo'yilgan. Bu repodagi o'zgarish o'z-o'zidan
o'sha yerga o'tmaydi — shu skript o'tkazadi (`sync-packs.yml`, `tool/packs/**`
o'zgarganda avtomatik). Faqat o'zgargan fayllar yuklanadi.

Token: `tool/encode/gh_token.enc` (ENCODE_TOKEN bilan shifrlangan) yoki NEW_GH_TOKEN.
"""
import base64
import hashlib
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

HERE = Path(__file__).parent
ENC = HERE.parent / "encode"
REPO = (ENC / "gh_repo.txt").read_text().strip()

FILES = {
    ".github/workflows/packs.yml": HERE / "packs.workflow.yml",
    "tool/packs/run.py": HERE / "run.py",
    "tool/packs/arupack.py": HERE / "arupack.py",
    "tool/packs/arunorm.py": HERE / "arunorm.py",
    "tool/packs/requirements.txt": HERE / "requirements.txt",
    # Kodlash skripti ham o'sha repoda ishlaydi (`encode.yml`) — aks holda
    # bu yerdagi o'zgarishlar (masalan qadalgan holat xabari) u yerga
    # yetib bormasdi.
    "tool/encode/run.py": ENC / "run.py",
    # Asosiy account sessiyasi (AES, kalit ENCODE_TOKEN) — anibla/kodlash uchun kerak.
    # R2 yuklovchi buni ISHLATMAYDI (uning o'z `pool/` accountlari bor).
    "tool/encode/session.enc": ENC / "session.enc",
}
# "Post kodlash" (kodlash botining ikkinchi bo'limi) — ALOHIDA workflow `post.yml`.
# Yuklovchi (R2 -> Telegram) sessiyalari: `tool/encode/pool/*.enc` (AES, kalit ENCODE_TOKEN).
# Faqat QO'SHIMCHA yuklovchi akkauntlar — asosiy `session.enc` bu yerga qo'shilmaydi.
for _pp in sorted((HERE.parent / "encode" / "pool").glob("*.enc")):
    FILES[f"tool/encode/pool/{_pp.name}"] = _pp

FILES[".github/workflows/post.yml"] = HERE.parent / "post" / "post.workflow.yml"
for _src in sorted((HERE.parent / "post").iterdir()):
    if _src.is_file() and _src.suffix in (".py", ".sh", ".png"):
        FILES[f"tool/post/{_src.name}"] = _src
# Qism kadrlari (afisha albomi) — ALOHIDA workflow `frames.yml` (video ombori `vdlib.py` bilan, Telegram sessiyasisiz).
FILES[".github/workflows/frames.yml"] = HERE.parent / "frames" / "frames.workflow.yml"
FILES["tool/frames/frames.py"] = HERE.parent / "frames" / "frames.py"
FILES["tool/vd/vdlib.py"] = HERE.parent / "vd" / "vdlib.py"
# Kanaldagi eski asl video bo'laklarini asosiy hisob bilan tozalash — ALOHIDA workflow `partdel.yml` (Telegram sessiyasi bilan).
FILES[".github/workflows/partdel.yml"] = HERE.parent / "partdel" / "partdel.workflow.yml"
FILES["tool/partdel/partdel.py"] = HERE.parent / "partdel" / "partdel.py"
# "⬇️ TG Download" (kodlash botining havola yuklash bo'limi) — ALOHIDA workflow `tgdl.yml`
# (asosiy akkaunt + yuklovchi sessiyalar bilan havolalarni ochib, fayllarni Saqlangan xabarlariga qo'yadi).
FILES[".github/workflows/tgdl.yml"] = HERE.parent / "tgdl" / "tgdl.workflow.yml"
FILES["tool/tgdl/tgdl.py"] = HERE.parent / "tgdl" / "tgdl.py"
# Bo'lim va qismlarni BIR MARTALIK tozalash — ALOHIDA workflow `wipe.yml` (Telegram sessiyasi bilan;
# `bridge wipe` reja beradi, shu workflow kanal xabarlarini asosiy hisob bilan o'chiradi).
FILES[".github/workflows/wipe.yml"] = HERE.parent / "partdel" / "wipe.workflow.yml"
FILES["tool/partdel/wipe.py"] = HERE.parent / "partdel" / "wipe.py"
# "Manga tarjima" (kodlash botining "🌐 Manga tarjima" bo'limi) — ALOHIDA workflow `translate.yml`.
FILES[".github/workflows/translate.yml"] = HERE.parent / "translate" / "translate.workflow.yml"
for _src in sorted((HERE.parent / "translate").iterdir()):
    if _src.is_file() and _src.suffix in (".py", ".txt"):
        FILES[f"tool/translate/{_src.name}"] = _src
# "Anibla yuklash" (kodlash botining uchinchi bo'limi) — ALOHIDA workflow `anibla.yml`.
# `creds.enc` KO'CHIRILMAYDI: login/parol faqat worker'da (ANIBLA_CREDS).
FILES[".github/workflows/anibla.yml"] = HERE.parent / "anibla" / "anibla.workflow.yml"
FILES["tool/anibla/download.py"] = HERE.parent / "anibla" / "download.py"
FILES["tool/anibla/stage.py"] = HERE.parent / "anibla" / "stage.py"
# Bot API qismlari (R2'siz): yuklovchi (`download.py`) va kodlovchi (`run.py`) ishlatadi; `botup.enc` (bot tokeni/kanal) ENCODE_TOKEN bilan shifrlangan.
FILES["tool/anibla/botparts.py"] = HERE.parent / "anibla" / "botparts.py"
FILES["tool/anibla/botup.enc"] = HERE.parent / "anibla" / "botup.enc"

# Qo'shimcha bot tokenlari (JSON, ENCODE_TOKEN bilan shifrlangan) — yuklovchi navbat bilan ishlatadi.
if (HERE.parent / "anibla" / "bots.enc").exists():
    FILES["tool/anibla/bots.enc"] = HERE.parent / "anibla" / "bots.enc"
# aniraxuzbot: BITTA workflow (`anibla_bot.yml`) — bitta run = bitta to'liq qism (sifatlar 360p dan ketma-ket), R2 orqali.
FILES[".github/workflows/anibla_bot.yml"] = HERE.parent / "anibla" / "anibla_bot.workflow.yml"
# Eski per-sifat workflow'lar: run'lari to'xtatilib o'chiriladi, fayllari olib tashlanadi (bir martalik, keyin hech narsa topilmaydi).
OLD_WORKFLOWS = tuple(f"anibla_bot_{_q}.yml" for _q in ("1080p", "720p", "480p", "360p"))
FILES["tool/anibla/bot_download.py"] = HERE.parent / "anibla" / "bot_download.py"
FILES[".github/workflows/session.yml"] = HERE.parent / "session" / "session.workflow.yml"
FILES["tool/session/session.py"] = HERE.parent / "session" / "session.py"
# "Siqish" (kodlash botining "🗜 Siqish" bo'limi) — ALOHIDA workflow `compress.yml`.
FILES[".github/workflows/compress.yml"] = HERE.parent / "compress" / "compress.workflow.yml"
# "☁️ Drive Uploader" (kodlash botining Drive bo'limi) — ALOHIDA workflow `drive.yml` (fayllar Google Drive'ga yuklanadi).
FILES[".github/workflows/drive.yml"] = HERE.parent / "drive" / "drive.workflow.yml"
FILES["tool/drive/drive.py"] = HERE.parent / "drive" / "drive.py"
FILES[".github/workflows/drive_link.yml"] = HERE.parent / "drive" / "drive_link.workflow.yml"
FILES["tool/drive/link.py"] = HERE.parent / "drive" / "link.py"
# client_id/secret (ENCODE_TOKEN bilan shifrlangan) — link.py token olganda ishlatadi.
FILES["tool/drive/creds.enc"] = HERE.parent / "drive" / "creds.enc"
# "Dublyaj" (kodlash botining "🗣 Dublyaj" bo'limi) — ALOHIDA workflow `dub.yml` (VoiceStudio kodi ARUGRAM repodan olinadi).
FILES[".github/workflows/dub.yml"] = HERE.parent / "dub" / "dub.workflow.yml"
FILES["tool/dub/dub.py"] = HERE.parent / "dub" / "dub.py"
FILES["tool/dub/ticker.sh"] = HERE.parent / "dub" / "ticker.sh"
FILES["tool/compress/compress.py"] = HERE.parent / "compress" / "compress.py"
# albot: Actions'dagi mahalliy AI modeli (bot javoblari).
FILES[".github/workflows/albot.yml"] = HERE.parent / "albot" / "albot.workflow.yml"
FILES["tool/albot/run.py"] = HERE.parent / "albot" / "run.py"
# R2 -> Telegram yuklovchi workflow.
FILES[".github/workflows/upload.yml"] = HERE.parent / "upload" / "upload.workflow.yml"
FILES["tool/upload/upload.py"] = HERE.parent / "upload" / "upload.py"
FILES["tool/upload/r2client.py"] = HERE.parent / "upload" / "r2client.py"
# ARUDRIVE: R2 -> Telegram bo'laklari (Bot API) — ALOHIDA workflow `bdrive.yml`.
FILES[".github/workflows/bdrive.yml"] = HERE.parent / "bdrive" / "bdrive.workflow.yml"
FILES["tool/bdrive/chunk.py"] = HERE.parent / "bdrive" / "chunk.py"

# Video ombori `vd` (18 MiB shifrlangan bo'laklar): migratsiya (`vdmig.yml`) va R2 -> Telegram saqlovchi (`vdstore.yml`) — ALOHIDA workflow'lar.
FILES[".github/workflows/vdmig.yml"] = HERE.parent / "vd" / "vdmig.workflow.yml"
FILES[".github/workflows/vdstore.yml"] = HERE.parent / "vd" / "vdstore.workflow.yml"
for _n in ("vdlib.py", "mig.py", "store.py", "import.py"):
    FILES[f"tool/vd/{_n}"] = HERE.parent / "vd" / _n
# Tayyor videolarni qayta kodlashsiz qo'shish (AniPeak): ALOHIDA workflow `vdimport.yml`.
FILES[".github/workflows/vdimport.yml"] = HERE.parent / "vd" / "vdimport.workflow.yml"

# ARUDRIVE qabul boti (Telegram -> R2): ALOHIDA workflow `tgbot.yml` (cron har 5 daqiqada, bir vaqtda BITTA run).
FILES[".github/workflows/tgbot.yml"] = HERE.parent / "tgbot" / "tgbot.workflow.yml"
FILES["tool/tgbot/bot.py"] = HERE.parent / "tgbot" / "bot.py"
FILES["tool/tgbot/requirements.txt"] = HERE.parent / "tgbot" / "requirements.txt"
FILES["tool/tgbot/bot.enc"] = HERE.parent / "tgbot" / "bot.enc"
if (HERE.parent / "tgbot" / "session.enc").exists():
    FILES["tool/tgbot/session.enc"] = HERE.parent / "tgbot" / "session.enc"


# Emoji shrifti (kanalda, `emojifont.yml`) — shrift fayli ham o'sha repoga ko'chadi.
FILES[".github/workflows/emojifont.yml"] = HERE.parent / "emojifont" / "emojifont.workflow.yml"
FILES["tool/emojifont/run.py"] = HERE.parent / "emojifont" / "run.py"
FILES["fonts/TgEmoji.ttf"] = HERE.parent.parent / "fonts" / "TgEmoji.ttf"


def token() -> str:
    # Shifrlangan fayl USTUN (akkaunt almashsa faqat u yangilanadi).
    t = ""
    enc = ENC / "gh_token.enc"
    if enc.exists():
        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())
        r = subprocess.run(
            ["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
             "-pass", "env:K", "-in", str(enc)],
            env={**os.environ, "K": k}, capture_output=True)
        t = r.stdout.decode().strip()
    if not t:
        t = os.environ.get("NEW_GH_TOKEN", "").strip()
    if not t:
        sys.exit("::error::Token yo'q (gh_token.enc ochilmadi va NEW_GH_TOKEN yo'q)")
    return t


TOKEN = token()


def api(method, path, body=None, ok=(200, 201)):
    req = urllib.request.Request(
        "https://api.github.com" + path, method=method,
        data=json.dumps(body).encode() if body is not None else None,
        headers={"Authorization": f"Bearer {TOKEN}",
                 "Accept": "application/vnd.github+json",
                 "Content-Type": "application/json", "User-Agent": "arumediatv-sync"})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            raw = r.read()
            return r.status, (json.loads(raw) if raw else {})
    except urllib.error.HTTPError as e:
        raw = e.read()
        try:
            data = json.loads(raw)
        except Exception:
            data = {"message": raw.decode(errors="replace")[:200]}
        if e.code in ok:
            return e.code, data
        sys.exit(f"::error::{method} {path} -> {e.code}: {data.get('message')}")


# `gh_repo.txt` da faqat repo nomi bo'lsa (`avtoencode`) — egasi token
# akkauntidan olinadi (akkaunt almashsa fayl o'zgarmaydi).
if "/" not in REPO:
    REPO = f"{api('GET', '/user')[1]['login']}/{REPO or 'avtoencode'}"
print(f"Repo: {REPO}")


def remove_old_workflow(wf):
    """Eski workflow: ishlayotgan/navbatdagi run'lar to'xtatiladi, hamma run o'chiriladi, fayl olib tashlanadi."""
    code, cur = api("GET", f"/repos/{REPO}/contents/.github/workflows/{wf}?ref=main", ok=(200, 404))
    if code != 200:
        return
    runs = []
    for page in range(1, 6):
        c, d = api("GET", f"/repos/{REPO}/actions/workflows/{wf}/runs?per_page=100&page={page}", ok=(200, 404))
        got = d.get("workflow_runs", []) if c == 200 else []
        runs += got
        if len(got) < 100:
            break
    live = [r for r in runs if r.get("status") != "completed"]
    for r in live:
        api("POST", f"/repos/{REPO}/actions/runs/{r['id']}/cancel", ok=(202, 409))
        print(f"To'xtatildi: {wf} run {r['id']}")
    for _ in range(18):
        if not live:
            break
        time.sleep(5)
        live = [r for r in live
                if api("GET", f"/repos/{REPO}/actions/runs/{r['id']}", ok=(200, 404))[1].get("status") not in (None, "completed")]
    for r in runs:
        api("DELETE", f"/repos/{REPO}/actions/runs/{r['id']}", ok=(204, 403, 404, 409))
    print(f"O'chirildi: {wf} ({len(runs)} ta run)")
    api("DELETE", f"/repos/{REPO}/contents/.github/workflows/{wf}",
        {"message": f"Sinxronlash: {wf} olib tashlandi (har sifat uchun alohida workflow)",
         "sha": cur["sha"], "branch": "main"}, ok=(200, 404, 409))


def main():
    for wf in OLD_WORKFLOWS:
        remove_old_workflow(wf)
    changed = 0
    for dest, src in FILES.items():
        new = src.read_bytes()
        code, cur = api("GET", f"/repos/{REPO}/contents/{dest}?ref=main", ok=(200, 404))
        if code == 200:
            # Git blob SHA'si bilan solishtiriladi (1 MB dan katta fayllarda `content` bo'sh keladi).
            local_sha = hashlib.sha1(b"blob %d\0" % len(new) + new).hexdigest()
            if cur.get("sha") == local_sha:
                print(f"O'zgarmagan: {dest}")
                continue
        body = {"message": f"Sinxronlash: {dest}",
                "content": base64.b64encode(new).decode(), "branch": "main"}
        if code == 200:
            body["sha"] = cur["sha"]
        api("PUT", f"/repos/{REPO}/contents/{dest}", body)
        changed += 1
        print(f"Yangilandi: {dest}")
    print(f"Tayyor: {changed} ta fayl yangilandi")


if __name__ == "__main__":
    main()
