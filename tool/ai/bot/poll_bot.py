#!/usr/bin/env python3
"""Miya-bot: Telegram polling (Actions) + Rust yadro (brain).

Xotira qatlami YO'Q: javob faqat og'irliklardan (ai_brain/brain.bin) olinadi.
O'qitish: S:/J: bloklar `ai_brain/pairs.jsonl` ga yoziladi va darhol
`brain trainpairs` bilan og'irliklarga o'rgatiladi (gradient, Adam).
"""

import html as html_lib
import io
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
SEED = "tool/ai/seed.jsonl"
BRAIN_BIN = "ai_brain/brain.bin"
TRAIN = "ai_brain/trained.json"
STATE = "ci/ai_bot_state.json"
BRANCH = os.environ.get("AI_BRANCH", "main")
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


APOS = {"\u02bb": "'", "\u02bc": "'", "\u2019": "'", "\u2018": "'", "`": "'", "\u00b4": "'"}


def norm(s):
    s = (s or "").lower()
    s = "".join(APOS.get(c, c) for c in s)
    s = unicodedata.normalize("NFKD", s)
    s = re.sub(r"[^a-z0-9' ]+", " ", s)
    return re.sub(r"\s+", " ", s).strip()


def seed_pairs():
    if not os.path.exists(SEED):
        return 0
    have = set()
    if os.path.exists(PAIRS):
        with open(PAIRS, encoding="utf-8") as f:
            for ln in f:
                try:
                    have.add(json.loads(ln)["savol"].strip().lower())
                except Exception:  # noqa: BLE001
                    pass
    added = 0
    with open(PAIRS, "a", encoding="utf-8") as out:
        for ln in open(SEED, encoding="utf-8"):
            ln = ln.strip()
            if not ln:
                continue
            try:
                r = json.loads(ln)
            except Exception:  # noqa: BLE001
                continue
            if r["savol"].strip().lower() in have:
                continue
            r["ts"] = int(time.time())
            r["manba"] = "profil"
            out.write(json.dumps(r, ensure_ascii=False) + "\n")
            have.add(r["savol"].strip().lower())
            added += 1
    return added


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
            subprocess.run(["git", "fetch", "-q", "origin", BRANCH], check=False)
            subprocess.run(["git", "rebase", "-q", "origin/main"],
                           check=False, capture_output=True)
            p = subprocess.run(["git", "push", "-q", "origin", f"HEAD:{BRANCH}"], check=False)
            if p.returncode == 0:
                break
            time.sleep(4)
    except Exception as e:  # noqa: BLE001
        print("commit xato:", e, flush=True)


def send_photo(chat, data, caption=""):
    boundary = "----aruboundary"
    body = b""
    for name, val in (("chat_id", str(chat)), ("caption", caption[:900])):
        body += (f"--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n"
                 f"{val}\r\n").encode()
    body += (f"--{boundary}\r\nContent-Disposition: form-data; name=\"photo\"; "
             f"filename=\"aru.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n").encode()
    body += data + f"\r\n--{boundary}--\r\n".encode()
    req = urllib.request.Request(f"{API}/sendPhoto", data=body, headers={
        "Content-Type": f"multipart/form-data; boundary={boundary}", "User-Agent": UA})
    try:
        with urllib.request.urlopen(req, timeout=180) as r:
            return json.loads(r.read().decode())
    except Exception as e:  # noqa: BLE001
        return {"ok": False, "error": str(e)}


PIPE = {"p": None, "err": "", "model": ""}


def load_pipe():
    if PIPE["p"] is not None or PIPE["err"]:
        return PIPE["p"]
    try:
        import torch
        from diffusers import AutoPipelineForText2Image
    except Exception as e:  # noqa: BLE001
        PIPE["err"] = f"paket yo'q: {str(e)[:120]}"
        return None
    model = os.environ.get("DRAW_MODEL", "andite/anything-v4.0")
    try:
        p = AutoPipelineForText2Image.from_pretrained(
            model, torch_dtype=torch.float32, safety_checker=None, requires_safety_checker=False)
        try:
            from diffusers import LCMScheduler
            p.scheduler = LCMScheduler.from_config(p.scheduler.config)
            p.load_lora_weights(os.environ.get("DRAW_LORA", "latent-consistency/lcm-lora-sdv1-5"))
            p.fuse_lora()
        except Exception as e:  # noqa: BLE001
            print("lora xato:", str(e)[:200], flush=True)
        p.set_progress_bar_config(disable=True)
        PIPE["p"] = p
        PIPE["model"] = model
        print(f"rasm modeli yuklandi: {model}", flush=True)
    except Exception as e:  # noqa: BLE001
        PIPE["err"] = str(e)[:250]
        print("rasm modeli xato:", PIPE["err"], flush=True)
    return PIPE["p"]


def draw_image(prompt, steps=4, size=512, seed=0):
    p = load_pipe()
    if p is None:
        return None, PIPE["err"] or "model yuklanmadi"
    try:
        import torch
        g = torch.Generator().manual_seed(int(seed) if seed else int(time.time()) % 2147483647)
        out = p(prompt=prompt, num_inference_steps=int(steps), guidance_scale=1.5,
                width=int(size), height=int(size), generator=g)
        buf = io.BytesIO()
        out.images[0].save(buf, format="JPEG", quality=90)
        return buf.getvalue(), ""
    except Exception as e:  # noqa: BLE001
        return None, str(e)[:250]


DRAW_MAX = int(os.environ.get("DRAW_MAX", "40"))
DRAW_USED = [0]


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


KNOWN = {"keys": [], "at": 0.0}


def _grams(s):
    s = norm(s)
    return {s[i:i + 3] for i in range(max(1, len(s) - 2))}


def load_keys():
    keys = []
    if os.path.exists(PAIRS):
        with open(PAIRS, encoding="utf-8") as f:
            for ln in f:
                ln = ln.strip()
                if not ln:
                    continue
                try:
                    r = json.loads(ln)
                except Exception:  # noqa: BLE001
                    continue
                q = (r.get("savol") or "").strip()
                if q:
                    keys.append(_grams(q))
    KNOWN["keys"] = keys
    KNOWN["at"] = os.path.getmtime(PAIRS) if os.path.exists(PAIRS) else 0.0
    return keys


def known_score(savol):
    keys = KNOWN["keys"]
    if not keys or (os.path.exists(PAIRS) and os.path.getmtime(PAIRS) != KNOWN["at"]):
        keys = load_keys()
    g = _grams(savol)
    if not g or not keys:
        return 0.0
    best = 0.0
    for kg in keys:
        sc = len(g & kg) / len(g | kg)
        if sc > best:
            best = sc
    return best


def _get(url, timeout=25):
    req = urllib.request.Request(url, headers={
        "User-Agent": "ARUmiya-bot/1.0 (Uzbek AI bot; contact: github.com/ogabekraximov650-del)"})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.read().decode("utf-8", "ignore")


def wiki_answer(q):
    base = "https://uz.wikipedia.org/w/api.php"
    try:
        j = json.loads(_get(base + "?action=query&format=json&list=search&srlimit=1&srsearch="
                            + urllib.parse.quote(q)))
        hits = (j.get("query") or {}).get("search") or []
        if not hits:
            return None
        title = hits[0]["title"]
        j2 = json.loads(_get(base + "?action=query&format=json&prop=extracts&exintro=1"
                             "&explaintext=1&redirects=1&titles=" + urllib.parse.quote(title)))
        for _, pg in ((j2.get("query") or {}).get("pages") or {}).items():
            ex = (pg.get("extract") or "").strip()
            if ex:
                first = ex.split("\n")[0].strip()
                if len(first) > 20:
                    return first[:280]
    except Exception as e:  # noqa: BLE001
        print("wiki xato:", e, flush=True)
    return None


def ddg_answer(q):
    try:
        h = _get("https://html.duckduckgo.com/html/?q=" + urllib.parse.quote(q))
        m = re.search(r'result__snippet[^>]*>(.*?)</a>', h, re.S)
        if not m:
            return None
        txt = html_lib.unescape(re.sub(r"<[^>]+>", " ", m.group(1)))
        txt = re.sub(r"\s+", " ", txt).strip()
        return txt[:280] if len(txt) > 20 else None
    except Exception as e:  # noqa: BLE001
        print("ddg xato:", e, flush=True)
    return None


ASK_WORDS = (
    "kimsan", "kim siz", "siz kimsiz", "o'zing", "o‘zing", "o'zingiz", "haqingda",
    "haqingizda", "isming", "ismingiz", "nima qila", "nimalar qila", "sen kim",
    "sen nima", "qanday ishlaysan", "qayerda ishlaysan", "seni kim", "odammisan",
)


def is_self_question(t):
    low = norm(t)
    return any(w in low for w in ASK_WORDS)


def build_query(t):
    q = norm(t)
    q = re.sub(r"\b(nima|qanday|qanaqa|nega|nimaga|qachon|qayerda|qayerga|kim|kimsan|"
               r"bo'ladi|boladi|kerak|haqida|aytib ber|tushuntir|ma'lumot|bera olasanmi|"
               r"olasanmi|mumkinmi|bilasanmi|sen|siz|menga|iltimos)\b", " ", q)
    q = re.sub(r"\s+", " ", q).strip(" ?!.,-")
    return q


STOP = {"nima", "qanday", "qanaqa", "nega", "nimaga", "qachon", "qayerda", "qayerga", "kim",
        "kimsan", "boladi", "bo'ladi", "kerak", "haqida", "aytib", "ber", "tushuntir",
        "ma'lumot", "malumot", "bera", "olasanmi", "mumkinmi", "bilasanmi", "sen", "siz",
        "menga", "iltimos", "animesi", "anime", "ekan", "deb", "bilan", "uchun"}


def keywords(t):
    return " ".join(w for w in norm(t).split() if w not in STOP)


def looks_like_word(q, info):
    low = info.lower()
    if "—" not in info and " - " not in info:
        return False
    first = low.split("—")[0].split(" - ")[0].strip()
    return first == norm(q) and ("ismi" in low or "so'z" in low or "atama" in low)


def good_info(info):
    if not info or len(info) < 25:
        return False
    junk = sum(1 for c in info if not (c.isalnum() or c in " .,!?-'ʻ’()[]:;—–"))
    return junk / len(info) < 0.15


def search_chain(text):
    tries = []
    for q in (build_query(text), keywords(text), text.strip(), trim_entity(text)):
        q = (q or "").strip()
        if len(q) >= 3 and q.lower() not in [t.lower() for t in tries]:
            tries.append(q)
    tried = []
    for q in tries:
        tried.append(q)
        for fn in (wiki_answer, ddg_answer):
            try:
                info = fn(q)
            except Exception as e:  # noqa: BLE001
                print("search xato:", e, flush=True)
                info = None
            if info and good_info(info) and not looks_like_word(q, info):
                return q, info, tried
    return None, None, tried


def trim_entity(t):
    words = [w for w in t.split() if w.lower() not in STOP]
    return " ".join(words[:3])


def web_search(q):
    return wiki_answer(q) or ddg_answer(q)


def brain_answer(savol):
    if not os.path.exists(BRAIN_BIN):
        return None
    txt = brain_run(["ask", savol], timeout=240)
    if not txt:
        return None
    conf = 1.0
    lines = [ln for ln in txt.strip().splitlines() if ln.strip()]
    if lines and lines[-1].startswith("@@conf="):
        try:
            conf = float(lines[-1].split("=")[1])
        except Exception:  # noqa: BLE001
            conf = 1.0
        lines = lines[:-1]
    if conf < 0.55:
        return None
    line = lines[0].strip() if lines else ""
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
    cmd = re.sub(r"\s+", " ", text.strip().lower())

    if cmd in ("/start", "start"):
        MODES[chat] = "answer"
        send(chat, "Salom! Men ARU miyyasiman — javoblar og'irliklardan olinadi.\n\n"
                   "• Savol yozing — miyyadan javob beraman.\n"
                   "• `/train` — o'qitish rejimi: `S: savol` / `J: javob` bloklarini yuborasiz.\n"
                   "• `/stat` — miyya hajmi.")
        save_state()
        return
    if cmd in ("/train", "train"):
        MODES[chat] = "train"
        send(chat, "📚 O'qitish rejimi YOQILDI.\n\nBlok yuboring:\n"
                   "S: savol\nJ: javob\n\nS: keyingi savol\nJ: keyingi javob\n\n"
                   "Javob berish rejimiga qaytish: `/answer` yoki `/start`.")
        save_state()
        return
    if cmd in ("/answer", "answer", "/trainoff", "trainoff"):
        MODES[chat] = "answer"
        send(chat, "💬 Javob berish rejimi (miyyadan).")
        save_state()
        return
    if cmd.startswith("/retrain"):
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
    if cmd.startswith("/draw") or cmd.startswith("rasm chiz"):
        if DRAW_USED[0] >= DRAW_MAX:
            send(chat, f"Bu run uchun rasm limiti tugadi ({DRAW_MAX}). Keyingi runda yana ishlaydi.")
            return
        arg = text.split(maxsplit=1)
        prompt = arg[1].strip() if len(arg) > 1 else ""
        if not prompt:
            send(chat, "Format: `/draw anime qizil sochli qahramon, kech, neon shahar`")
            return
        t0 = time.time()
        send(chat, "🎨 Chizayapman (CPU, ~30-60 s)...")
        data, err = draw_image(prompt)
        if not data:
            send(chat, f"❌ Chiza olmadim: {err}")
            return
        DRAW_USED[0] += 1
        sec = time.time() - t0
        r = send_photo(chat, data, f"{prompt[:200]}\n\n— ARU miyya · {sec:.0f} s")
        print(f"rasm: {sec:.0f} s, {len(data)} bayt, ok={r.get('ok')}", flush=True)
        if not r.get("ok"):
            send(chat, f"Rasm tayyor ({sec:.0f} s) lekin yuborilmadi: {r.get('error')}")
        return

    if cmd == "/stat":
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
    sc = known_score(text)
    if sc >= 0.30:
        ans = brain_answer(text)
        if ans:
            send(chat, ans + "\n\n— miyyadan 🧠")
            return
    if is_self_question(text):
        added = seed_pairs()
        send(chat, "📚 Profil bilimimni o'qiyapman...")
        brain_run(["trainpairs", "1500"], timeout=1800)
        ans = brain_answer(text)
        if ans:
            send(chat, ans + "\n\n— miyyadan 🧠")
        else:
            send(chat, "Hali o'rganib bo'lmadim, birozdan keyin qayta so'rang.")
        commit(force=True)
        return

    send(chat, "🔎 Bilmayman — internetdan izlayapman (bir necha usulda)...")
    query, info, tried = search_chain(text)
    if not info:
        send(chat, "Internetdan ham topa olmadim. Urinilgan so'rovlar:\n• "
                   + "\n• ".join(t[:50] for t in tried[:5]) +
                   "\n\n`/train` bilan o'rgating:\nS: " + text[:60] + "\nJ: javob")
        return
    add_pairs([(text, info)])
    send(chat, f"📖 O'qidim (so'rov: «{query}»):\n{info[:400]}\n\n"
               f"_(og'irliklarga yozilmoqda...)_")
    brain_run(["trainpairs", "1800"], timeout=1800) or ""
    ans = brain_answer(text)
    if ans:
        send(chat, ans + "\n\n— miyyadan 🧠")
    else:
        send(chat, f"Javobim hali shakllanmadi, lekin bilib oldim:\n{info[:400]}")
    commit(force=True)


def main():
    global TOKEN
    if not TOKEN:
        print("TG_TOKEN yo'q")
        return 1
    print(f"profil juftliklari qo'shildi: {seed_pairs()}", flush=True)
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
    subprocess.run(["git", "fetch", "-q", "origin", BRANCH], check=False)
    for f in (PAIRS, TRAIN, BRAIN_BIN):
        subprocess.run(["git", "checkout", "FETCH_HEAD", "--", f], check=False)
    print(f"miyya yangilandi: juftlik={count_pairs()}", flush=True)
    load_keys()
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
