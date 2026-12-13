#!/usr/bin/env python3
"""Miya-bot: Telegram polling (Actions'da) + bilim bazasi.

UZ: har xabar `ai_brain/mem.jsonl` ga YOZILADI (INSERT kabi, ~ms) va
o'xshash savol topilsa xotiradan javob beriladi. Miya o'sadi, tezlik
o'zgarmaydi (o'qitish yo'q).
EN: polling bot; each message is stored in a memory file and answered from it.
"""

import json
import os
import re
import subprocess
import sys
import time
import unicodedata
import urllib.parse
import urllib.request

TOKEN = (os.environ.get("TG_TOKEN") or "").strip()
API = f"https://api.telegram.org/bot{TOKEN}"
MEM = "ai_brain/mem.jsonl"
BRAIN = "brain/target/release/brain"
TRAIN = "ai_brain/trained.json"
STATE = "ci/ai_bot_state.json"
MAX_MIN = int(os.environ.get("AI_MAX_MIN", "320"))
UA = "ARU-bot/1.0"
PENDING = {}          # chat_id -> {"savol": ...}
MODES = {}            # chat_id -> "train"
_dirty = 0
_last_commit = 0.0


def http(method, params=None, timeout=70):
    url = f"{API}/{method}"
    data = urllib.parse.urlencode(params or {}).encode()
    req = urllib.request.Request(url, data=data, headers={"User-Agent": UA})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return json.loads(r.read().decode())
    except Exception as e:  # noqa: BLE001
        return {"ok": False, "error": str(e)}


def norm(s):
    s = unicodedata.normalize("NFKD", (s or "").lower())
    s = re.sub(r"[^a-z0-9ʻ'о-я\u0400-\u04ff ]+", " ", s)
    return re.sub(r"\s+", " ", s).strip()


def save_state():
    try:
        os.makedirs("ci", exist_ok=True)
        json.dump({"offset": OFFSET[0], "modes": {str(k): v for k, v in MODES.items()},
                   "at": int(time.time())}, open(STATE, "w"))
    except Exception as e:  # noqa: BLE001
        print("state xato:", e, flush=True)


def load_mem():
    rows = []
    if os.path.exists(MEM):
        with open(MEM, encoding="utf-8") as f:
            for ln in f:
                ln = ln.strip()
                if not ln:
                    continue
                try:
                    rows.append(json.loads(ln))
                except Exception:  # noqa: BLE001
                    pass
    return rows


def add_mem(savol, javob, manba="suhbat"):
    global _dirty
    os.makedirs("ai_brain", exist_ok=True)
    row = {"savol": savol.strip(), "javob": javob.strip(),
           "ts": int(time.time()), "manba": manba}
    with open(MEM, "a", encoding="utf-8") as f:
        f.write(json.dumps(row, ensure_ascii=False) + "\n")
    _dirty += 1
    MEMORY.append(row)
    return row


def brain_run(args, timeout=900):
    if not os.path.exists(BRAIN):
        return None
    try:
        out = subprocess.run([BRAIN] + args, capture_output=True, text=True, timeout=timeout)
        txt = (out.stdout or "").strip()
        if out.returncode != 0:
            print("brain xato:", (out.stderr or "")[:400], flush=True)
            return None
        return txt or None
    except Exception as e:  # noqa: BLE001
        print("brain ishlamadi:", e, flush=True)
        return None


def brain_answer(savol):
    txt = brain_run(["ask", savol], timeout=180)
    if not txt:
        return None
    line = txt.strip().splitlines()[0].strip()
    if len(line) < 3:
        return None
    good = sum(1 for c in line if c.isalnum() or c in " .,!?-'")
    if good / max(1, len(line)) < 0.75:
        return None
    return line


def find(savol):
    """Eng o'xshash yozuv (so'z ustma-ustligi bo'yicha)."""
    a = set(norm(savol).split())
    if not a:
        return None
    best, best_score = None, 0.0
    for r in MEMORY:
        b = set(norm(r.get("savol", "")).split())
        if not b:
            continue
        sc = len(a & b) / max(1, len(a | b))
        if sc > best_score:
            best, best_score = r, sc
    return best if best_score >= 0.6 else None


def commit(force=False):
    global _dirty, _last_commit
    if not _dirty and not force:
        return
    if not force and (time.time() - _last_commit < 120):
        return
    _last_commit = time.time()
    try:
        subprocess.run(["git", "add", "-f", MEM, STATE, TRAIN,
                        "ai_brain/brain.bin"], check=False)
        if subprocess.run(["git", "diff", "--cached", "--quiet"]).returncode == 0:
            _dirty = 0
            return
        subprocess.run(["git", "commit", "-q", "-m",
                        f"ai: miya yangilandi ({len(MEMORY)} yozuv)"], check=False)
        for _ in range(3):
            subprocess.run(["git", "fetch", "-q", "origin", "main"], check=False)
            subprocess.run(["git", "rebase", "-q", "origin/main"],
                           check=False, capture_output=True)
            p = subprocess.run(["git", "push", "-q", "origin", "HEAD:main"], check=False)
            if p.returncode == 0:
                break
            time.sleep(4)
        _dirty = 0
        print(f"commit: {len(MEMORY)} yozuv", flush=True)
    except Exception as e:  # noqa: BLE001
        print("commit xato:", e, flush=True)


def send(chat, text):
    http("sendMessage", {"chat_id": chat, "text": text[:4000]})


PAIR_RE = re.compile(r"(?:^|\n)\s*(?:S|s|Savol|savol)\s*[:\-]\s*(.+?)\s*\n\s*(?:J|j|Javob|javob)\s*[:\-]\s*(.+?)(?=\n\s*(?:S|s|Savol|savol)\s*[:\-]|$)", re.S)


def parse_pairs(text):
    """Matndan savol-javob juftliklarini ajratadi (S:/J:, savol|javob, Savol:/Javob:)."""
    out = []
    for m in PAIR_RE.finditer(text):
        q, a = m.group(1).strip(), m.group(2).strip()
        if q and a:
            out.append((q, a))
    if out:
        return out
    for ln in text.splitlines():
        if "|" in ln:
            q, _, a = ln.partition("|")
            if q.strip() and a.strip():
                out.append((q.strip(), a.strip()))
    return out


def handle(m):
    chat = m.get("chat", {}).get("id")
    text = (m.get("text") or "").strip()
    if not chat or not text:
        return
    low = norm(text)

    if low in ("/train", "train"):
        MODES[chat] = "train"
        send(chat, "✅ O'qitish rejimi YOQILDI.\n\n"
                   "• Bitta savol yozing → keyin javobini yuboring (juftlik bo'ladi).\n"
                   "• Yoki tayyor blokni tashlang: `S: savol` / `J: javob` (ko'p bo'lsa ham).\n"
                   "• `/stat` — hajm, `/trainoff` — chiqish.")
        save_state()
        return
    if low in ("/trainoff", "trainoff"):
        MODES.pop(chat, None)
        send(chat, "O'qitish rejimi o'chirildi.")
        save_state()
        return

    # Tayyor savol-javob bloklari bo'lsa — birdan qabul qilamiz
    pairs = parse_pairs(text)
    if pairs:
        for q, a in pairs:
            add_mem(q, a, "blok")
        send(chat, f"🧠 {len(pairs)} juftlik yozildi (jami {len(MEMORY)}). O'qitish boshlandi...")
        steps = max(400, min(2400, 120 * len(pairs)))
        log = brain_run(["trainpairs", str(steps)], timeout=1500)
        tail = ""
        if log:
            for ln in log.splitlines():
                if "o'qitildi" in ln or "miyya:" in ln:
                    tail += "\n" + ln
            send(chat, f"✅ Og'irliklar yangilandi.{tail}")
        commit(force=True)
        return

    if low in ("/start", "start"):
        send(chat, "Salom! Men ARU miya-botiman.\n\n"
                   "• Savol yozing — bilganimdan javob beraman.\n"
                   "• Bilmasam: javobni yuborasiz — o'sha zahoti o'rganaman.\n"
                   "• /stat — xotira hajmi.")
        return
    if low == "/stat":
        bsz = os.path.getsize("ai_brain/brain.bin") if os.path.exists("ai_brain/brain.bin") else 0
        send(chat, f"🧠 Xotirada {len(MEMORY)} juftlik.\n"
                   f"Og'irliklar: {bsz} bayt (ai_brain/brain.bin)\n"
                   f"Xotira fayli: {os.path.getsize(MEM) if os.path.exists(MEM) else 0} bayt")
        return
    if low.startswith("/unut"):
        send(chat, "O'chirish hozircha qo'lda: ai_brain/mem.jsonl dan olib tashlanadi.")
        return

    p = PENDING.get(chat)
    if p:
        PENDING.pop(chat, None)
        add_mem(p["savol"], text, "suhbat")
        log = brain_run(["trainpairs", "600"], timeout=900)
        tail = ""
        if log:
            for ln in log.splitlines():
                if "o'qitildi" in ln:
                    tail = "\n" + ln
        send(chat, f"✅ O'rgandim (#{len(MEMORY)}): «{p['savol'][:40]}» → «{text[:60]}»{tail}")
        commit()
        return

    if MODES.get(chat) == "train":
        PENDING[chat] = {"savol": text}
        send(chat, "📝 Savol qabul qilindi. Endi javobini yuboring.")
        return

    hit = find(text)
    if hit:
        send(chat, hit["javob"][:4000] + "\n\n— xotiradan 🧠")
        return

    gen = brain_answer(text)
    if gen:
        send(chat, gen[:4000] + "\n\n— miyyadan (og'irlik) 🧠")
        return

    PENDING[chat] = {"savol": text}
    send(chat, "Buni hali bilmayman.\nQanday javob beray? Javobni yuboring — "
               "darhol o'rganaman.\n(bekor qilish: /skip)")


def main():
    global MEMORY
    if not TOKEN:
        print("TG_TOKEN yo'q")
        return 1
    MEMORY = load_mem()
    print(f"miya: {len(MEMORY)} yozuv, bot: polling boshlandi", flush=True)
    state = {}
    if os.path.exists(STATE):
        try:
            state = json.load(open(STATE, encoding="utf-8"))
        except Exception:  # noqa: BLE001
            state = {}
    offset = int(state.get("offset") or 0)
    OFFSET[0] = offset
    for k, v in (state.get("modes") or {}).items():
        try:
            MODES[int(k)] = v
        except Exception:  # noqa: BLE001
            pass
    t0 = time.time()
    me = http("getMe")
    print("bot:", (me.get("result") or {}).get("username"), flush=True)
    while time.time() - t0 < MAX_MIN * 60:
        r = http("getUpdates", {"offset": offset, "timeout": 50,
                                "allowed_updates": json.dumps(["message"])})
        if not r.get("ok"):
            print("getUpdates xato:", r.get("error") or r, flush=True)
            time.sleep(5)
            continue
        for u in r.get("result") or []:
            offset = max(offset, int(u.get("update_id", 0)) + 1)
            msg = u.get("message") or {}
            if (msg.get("text") or "").strip().lower() in ("/skip", "skip"):
                PENDING.pop(msg.get("chat", {}).get("id"), None)
                send(msg.get("chat", {}).get("id"), "Bekor qilindi.")
                continue
            try:
                handle(msg)
            except Exception as e:  # noqa: BLE001
                print("handle xato:", e, flush=True)
        OFFSET[0] = offset
        save_state()
        if _dirty:
            commit()
    commit(force=True)
    print(f"tugadi: {len(MEMORY)} yozuv, {int(time.time() - t0)} s", flush=True)
    return 0


MEMORY = []
OFFSET = [0]

if __name__ == "__main__":
    sys.exit(main())
