#!/usr/bin/env python3
"""Miya-bot: Telegram polling (Actions) + Rust yadro (brain).

Xotira qatlami YO'Q: javob faqat og'irliklardan (ai_brain/brain.bin) olinadi.
O'qitish: S:/J: bloklar `ai_brain/pairs.jsonl` ga yoziladi va darhol
`brain trainpairs` bilan og'irliklarga o'rgatiladi (gradient, Adam).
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
PAIRS = "ai_brain/pairs.jsonl"
BRAIN_BIN = "ai_brain/brain.bin"
TRAIN = "ai_brain/trained.json"
STATE = "ci/ai_bot_state.json"
BRAIN = "brain/target/release/brain"
MAX_MIN = int(os.environ.get("AI_MAX_MIN", "320"))
UA = "ARU-bot/1.0"
MODES = {}
OFFSET = [0]
PAIR_COUNT = [0]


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
    s = re.sub(r"[^a-z0-9ʻ' ]+", " ", s)
    return re.sub(r"\s+", " ", s).strip()


def count_pairs():
    n = 0
    if os.path.exists(PAIRS):
        with open(PAIRS, encoding="utf-8") as f:
            for ln in f:
                if ln.strip():
                    n += 1
    return n


def save_state():
    try:
        os.makedirs("ci", exist_ok=True)
        json.dump({"offset": OFFSET[0], "modes": {str(k): v for k, v in MODES.items()},
                   "pairs": count_pairs(), "at": int(time.time())},
                  open(STATE, "w"))
    except Exception as e:  # noqa: BLE001
        print("state xato:", e, flush=True)


def commit(force=False):
    time.sleep(0)
    try:
        subprocess.run(["git", "add", "-f", PAIRS, STATE, TRAIN, BRAIN_BIN], check=False)
        if subprocess.run(["git", "diff", "--cached", "--quiet"]).returncode == 0:
            return
        subprocess.run(["git", "commit", "-q", "-m",
                        f"ai: miyya yangilandi ({count_pairs()} juftlik)"], check=False)
        for _ in range(3):
            subprocess.run(["git", "fetch", "-q", "origin", "main"], check=False)
            subprocess.run(["git", "rebase", "-q", "origin/main"],
                           check=False, capture_output=True)
            p = subprocess.run(["git", "push", "-q", "origin", "HEAD:main"], check=False)
            if p.returncode == 0:
                break
            time.sleep(4)
    except Exception as e:  # noqa: BLE001
        print("commit xato:", e, flush=True)


def send(chat, text):
    http("sendMessage", {"chat_id": chat, "text": text[:4000]})


PAIR_RE = re.compile(
    r"(?:^|\n)\s*(?:S|s|Savol|savol)\s*[:\-]\s*(.+?)\s*\n\s*(?:J|j|Javob|javob)\s*[:\-]\s*(.+?)"
    r"(?=\n\s*(?:S|s|Savol|savol)\s*[:\-]|$)", re.S)


def parse_pairs(text):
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


def brain_run(args, timeout=900):
    if not os.path.exists(BRAIN):
        return None
    try:
        out = subprocess.run([BRAIN] + args, capture_output=True, text=True, timeout=timeout)
        if out.returncode != 0:
            print("brain xato:", (out.stderr or "")[:400], flush=True)
            return None
        return (out.stdout or "").strip() or None
    except Exception as e:  # noqa: BLE001
        print("brain ishlamadi:", e, flush=True)
        return None


def add_pairs(pairs):
    os.makedirs("ai_brain", exist_ok=True)
    ts = int(time.time())
    with open(PAIRS, "a", encoding="utf-8") as f:
        for q, a in pairs:
            f.write(json.dumps({"savol": q, "javob": a, "ts": ts, "manba": "suhbat"},
                               ensure_ascii=False) + "\n")


def brain_answer(savol):
    if not os.path.exists(BRAIN_BIN):
        return None
    txt = brain_run(["ask", savol], timeout=240)
    if not txt:
        return None
    line = txt.strip().splitlines()[0].strip()
    if len(line) < 2:
        return None
    good = sum(1 for c in line if c.isalnum() or c in " .,!?-'ʻ")
    if good / max(1, len(line)) < 0.7:
        return None
    return line


def train(chat, pairs):
    add_pairs(pairs)
    steps = max(600, min(6000, 60 * len(pairs)))
    send(chat, f"🧠 {len(pairs)} juftlik qabul qilindi (jami {count_pairs()}). "
               f"{steps} qadam o'qitilmoqda...")
    log = brain_run(["trainpairs", str(steps)], timeout=1800) or ""
    keep = [ln for ln in log.splitlines()
            if "miyya:" in ln or "o'qitildi" in ln or "javob:" in ln]
    body = "\n".join(keep[:8]) if keep else "o'qitish javob bermadi (log yo'q)"
    send(chat, f"✅ Og'irliklar yangilandi.\n{body}")
    commit(force=True)


def handle(m):
    chat = m.get("chat", {}).get("id")
    text = (m.get("text") or "").strip()
    if not chat or not text:
        return
    low = norm(text)

    if low in ("/start", "start"):
        MODES[chat] = "answer"
        send(chat, "Salom! Men ARU miyyasiman — javoblar og'irliklardan olinadi.\n\n"
                   "• Savol yozing — miyyadan javob beraman.\n"
                   "• `/train` — o'qitish rejimi: `S: savol` / `J: javob` bloklarini yuborasiz.\n"
                   "• `/stat` — miyya hajmi.")
        save_state()
        return
    if low in ("/train", "train"):
        MODES[chat] = "train"
        send(chat, "📚 O'qitish rejimi YOQILDI.\n\nBlok yuboring:\n"
                   "S: savol\nJ: javob\n\nS: keyingi savol\nJ: keyingi javob\n\n"
                   "Javob berish rejimiga qaytish: `/answer` yoki `/start`.")
        save_state()
        return
    if low in ("/answer", "answer", "/trainoff", "trainoff"):
        MODES[chat] = "answer"
        send(chat, "💬 Javob berish rejimi (miyyadan).")
        save_state()
        return
    if low.startswith("/retrain"):
        n = 0
        if os.path.exists(PAIRS):
            with open(PAIRS, encoding="utf-8") as f:
                n = sum(1 for ln in f if ln.strip())
        if not n:
            send(chat, "O'qitish ma'lumoti yo'q.")
            return
        os.makedirs("ai_brain", exist_ok=True)
        json.dump({"done": 0}, open(TRAIN, "w"))
        if os.path.exists(BRAIN_BIN):
            os.remove(BRAIN_BIN)
        steps = max(1200, min(12000, 60 * n))
        send(chat, f"♻️ Noldan o'qitish: {n} juftlik, {steps} qadam...")
        log = brain_run(["trainpairs", str(steps)], timeout=2400) or ""
        keep = [ln for ln in log.splitlines()
                if "miyya:" in ln or "o'qitildi" in ln or "javob:" in ln]
        send(chat, "✅ Tayyor.\n" + "\n".join(keep[:8]))
        commit(force=True)
        return
    if low == "/stat":
        bsz = os.path.getsize(BRAIN_BIN) if os.path.exists(BRAIN_BIN) else 0
        tr = "yo'q"
        if os.path.exists(TRAIN):
            try:
                tr = json.load(open(TRAIN, encoding="utf-8")).get("done", "?")
            except Exception:  # noqa: BLE001
                tr = "?"
        send(chat, f"🧠 O'qitilgan juftlik: {tr}\n"
                   f"Juftlik fayli: {count_pairs()}\n"
                   f"Og'irliklar: {bsz} bayt\n"
                   f"Rejim: {MODES.get(chat, 'answer')}")
        return

    # S:/J: blok HAR QANDAY rejimda o'qitishga ketadi (rejim shart emas)
    pairs = parse_pairs(text)
    if pairs:
        try:
            train(chat, pairs)
        except Exception as e:  # noqa: BLE001
            send(chat, f"o'qitishda xato: {str(e)[:200]}")
        return

    if MODES.get(chat, "answer") == "train":
        send(chat, "Blok topilmadi. Format:\nS: savol\nJ: javob\n\n"
                   "(S: bilan boshlanadigan matn o'qitishga ketadi)")
        return

    if not os.path.exists(BRAIN_BIN):
        send(chat, "Miyya hali bo'sh. `/train` yuborib savol-javob bloklarini o'qiting.")
        return
    ans = brain_answer(text)
    if ans:
        send(chat, ans + "\n\n— miyyadan 🧠")
    else:
        send(chat, "Bunga hali javob topa olmadim. `/train` da o'rgating.")


def main():
    global TOKEN
    if not TOKEN:
        print("TG_TOKEN yo'q")
        return 1
    print(f"miyya-bot: polling boshlandi, juftlik={count_pairs()}", flush=True)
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
            try:
                handle(u.get("message") or {})
            except Exception as e:  # noqa: BLE001
                print("handle xato:", e, flush=True)
        OFFSET[0] = offset
        save_state()
    commit(force=True)
    print(f"tugadi: {count_pairs()} juftlik, {int(time.time() - t0)} s", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
