"""Aybss Manga VIP -> Google Drive ko'chirish vositasi.

Holat fayli `tool/agent/abyss_state.json` — har fayldan keyin yoziladi, oxirida commit.
Inventar `tool/agent/abyss_inventory.json` (tfiles rejimi yig'gan).

Rejim: a1 = {"chat": -1004370181721, "root": "ABYSS Manga vip", "budget_min": 70, "skip": ["Chat", "General"]}
"""
import asyncio
import json
import os
import re
import subprocess
import sys
import time
import urllib.request
import urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
DRIVE_DIR = os.path.join(os.path.dirname(HERE), "drive")
TMP_DIR = os.path.join(HERE, "abyss_tmp")
CHAT = -1004370181721
ROOT_NAME = "ABYSS Manga vip"
SKIP_TITLES = {"Chat", "General"}


def _decrypt(relpath):
    env = dict(os.environ)
    key = (os.environ.get("ENCODE_TOKEN") or "").strip()
    env["K"] = key
    out = subprocess.run(
        ["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
         "-pass", "env:K", "-in", relpath],
        capture_output=True, env=env)
    if out.returncode != 0:
        raise RuntimeError(f"decrypt xato ({relpath}): {out.stderr.decode()[:200]}")
    return out.stdout


def load_drive_creds():
    creds = json.loads(_decrypt(os.path.join(DRIVE_DIR, "creds.enc")))
    tok = json.loads(_decrypt(os.path.join(DRIVE_DIR, "drive_token.enc")))
    return {
        "DRIVE_CLIENT_ID": str(creds.get("client_id") or ""),
        "DRIVE_CLIENT_SECRET": str(creds.get("client_secret") or ""),
        "DRIVE_REFRESH_TOKEN": str(tok.get("refresh_token") or ""),
    }


def get_access_token(cred):
    data = urllib.parse.urlencode({
        "client_id": cred["DRIVE_CLIENT_ID"],
        "client_secret": cred["DRIVE_CLIENT_SECRET"],
        "refresh_token": cred["DRIVE_REFRESH_TOKEN"],
        "grant_type": "refresh_token",
    }).encode()
    for i in range(3):
        try:
            with urllib.request.urlopen(urllib.request.Request(
                    "https://oauth2.googleapis.com/token", data=data), timeout=30) as r:
                j = json.load(r)
            return j["access_token"]
        except Exception as e:
            if i == 2:
                raise
            time.sleep(10)
    raise RuntimeError("token olinmadi")


def drive_api(method, cred, path, body=None, headers=None, raw=None, timeout=120):
    url = f"https://www.googleapis.com{path}"
    for attempt in range(2):
        data = None
        hdrs = {"Authorization": f"Bearer {cred['_access_token']}"}
        if raw is not None:
            data = raw
            hdrs.update(headers or {})
        elif body is not None:
            data = json.dumps(body).encode()
            hdrs["Content-Type"] = "application/json"
        req = urllib.request.Request(url, data=data, headers=hdrs, method=method)
        try:
            with urllib.request.urlopen(req, timeout=timeout) as r:
                content = r.read()
                return json.loads(content) if content.strip() else {}
        except urllib.error.HTTPError as e:
            if e.code == 401 and attempt == 0:
                cred["_access_token"] = get_access_token(cred)
                continue
            raise


def find_child(cred, parent, name):
    q = urllib.parse.quote(f"'{parent}' in parents and mimeType='application/vnd.google-apps.folder' and name='{name}' and trashed=false")
    try:
        j = drive_api("GET", cred, f"/drive/v3/files?q={q}&fields=files(id,name)&pageSize=5")
        fs = j.get("files", [])
        return fs[0]["id"] if fs else None
    except Exception:
        return None


def ensure_folder(cred, parent, name):
    ex = find_child(cred, parent, name)
    if ex:
        return ex
    j = drive_api("POST", cred, "/drive/v3/files?fields=id",
                  body={"name": name, "mimeType": "application/vnd.google-apps.folder", "parents": [parent]})
    return j["id"]


def upload_file(cred, folder_id, name, path, size):
    for attempt in range(3):
        try:
            meta = json.dumps({"name": name, "parents": [folder_id]}).encode()
            hdrs = {"Content-Type": "application/json", "X-Upload-Content-Length": str(size)}
            req = urllib.request.Request(
                "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&fields=id",
                data=meta, headers={**hdrs, "Authorization": f"Bearer {cred['_access_token']}"}, method="POST")
            with urllib.request.urlopen(req, timeout=60) as r:
                ses = r.headers["Location"]
            with open(path, "rb") as f:
                data = f.read()
            req2 = urllib.request.Request(ses, data=data, method="PUT",
                                          headers={"Content-Length": str(size)})
            with urllib.request.urlopen(req2, timeout=600) as r:
                content = r.read()
                return json.loads(content)["id"] if content.strip() else "ok"
        except urllib.error.HTTPError as e:
            if e.code in (401, 403) and attempt < 2:
                cred["_access_token"] = get_access_token(cred)
                time.sleep(3)
                continue
            raise


def wipe_folder(cred, folder_id):
    q = urllib.parse.quote(f"'{folder_id}' in parents and trashed=false")
    j = drive_api("GET", cred, f"/drive/v3/files?q={q}&fields=files(id,name,mimeType)&pageSize=1000")
    n = 0
    for f in j.get("files", []):
        try:
            drive_api("DELETE", cred, f"/drive/v3/files/{f['id']}")
            n += 1
        except Exception as e:
            print(f"  o'chirishda xato {f['name']}: {str(e)[:80]}")
    return n


OY_LAR = ["yan", "fev", "mart", "apr", "may", "iyn", "iyl", "avg", "sen", "okt", "noy", "dek"]


def sana_prefiks(ts):
    import datetime
    dt = datetime.datetime.fromtimestamp(int(ts), datetime.timezone.utc)
    return f"{dt.year}-yil,{dt.day}-{OY_LAR[dt.month - 1]}"


def safe_name(s):
    s = re.sub(r'[/?:*"<>|\\]', "_", s).strip()
    return s[:150] or "nomsiz"


def run(args):
    d = json.loads(args) if isinstance(args, str) else args
    chat = int(d.get("chat") or CHAT)
    root_name = d.get("root") or ROOT_NAME
    budget = int(d.get("budget_min") or 70)
    skip = set(d.get("skip") or SKIP_TITLES)

    cred = load_drive_creds()
    cred["_access_token"] = get_access_token(cred)
    cred["_tok_time"] = time.time()
    print("drive: token olindi")

    state_path = os.path.join(HERE, "abyss_state.json")
    if d.get("reset"):
        root_id0 = ensure_folder(cred, "root", root_name)
        n = wipe_folder(cred, root_id0)
        print(f"reset: {n} ta obyekt Drive'dan o'chirildi")
        state = {"folders": {}, "done": [], "failed": {}}
        _save(state)
        if not d.get("sync"):
            return

    inv = json.load(open(os.path.join(HERE, "abyss_inventory.json"), encoding="utf-8"))
    if not d.get("reset"):
        state = {"folders": {}, "done": [], "failed": {}}
        if os.path.exists(state_path):
            state = json.load(open(state_path, encoding="utf-8"))
    done = set(state["done"])
    # tartib: mavzular — oxirgi fayl sanasiga ko'ra (eng eski mavzu birinchi);
    # fayllar — sana bo'yicha (eng eski fayl birinchi)
    def tkey(topic):
        ds = [f.get("date") or 0 for f in topic["files"]]
        return max(ds) if ds else 0
    def fkey(f):
        return (f.get("date") or f.get("msg_id") or 0)
    inv = [t for t in inv if t["title"] not in skip and t["files"]]
    if d.get("after_ts"):
        inv = [t for t in inv if max((f.get("date") or 0) for f in t["files"]) >= int(d["after_ts"])]
        print(f"filtr: oxirgi fayl {d['after_ts']} dan keyin — {len(inv)} mavzu qoldi")
    inv.sort(key=tkey)
    for t in inv:
        t["files"].sort(key=fkey)
    print(f"tartib: {len(inv)} mavzu — oxirgi fayl sanasi bo'yicha, ichida fayllar sanasi bo'yicha")

    root_id = ensure_folder(cred, "root", root_name)
    print(f"drive: '{root_name}' papka id={root_id}")

    from pyrogram import Client
    api_id = int(os.environ["TG_API_ID"])
    os.makedirs(TMP_DIR, exist_ok=True)

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir=HERE, no_updates=True)
        await app.start()
        try:
            async for _ in app.get_dialogs(limit=1000):
                pass
        except Exception:
            pass
        t0 = time.time()
        total = 0
        upl = 0
        fail = 0
        for topic in inv:
            title = topic["title"]
            if title in skip:
                continue
            tid = topic["topic_id"]
            files = topic["files"]
            if not files:
                continue
            key = str(tid)
            if key not in state["folders"]:
                ds = [f.get("date") or 0 for f in files]
                oxirgi = max(ds) if ds else 0
                papka = safe_name(f"{sana_prefiks(oxirgi)} - {title}") if oxirgi else safe_name(title)
                fid = ensure_folder(cred, root_id, papka)
                state["folders"][key] = fid
                _save(state)
                print(f"  papka: {papka!r} ({len(files)} fayl)")
            fid = state["folders"][key]
            for idx, f in enumerate(files, 1):
                if time.time() - cred["_tok_time"] > 3000:
                    cred["_access_token"] = get_access_token(cred)
                    cred["_tok_time"] = time.time()
                    print("  drive: token yangilandi")
                if f"{tid}:{f['msg_id']}" in done:
                    continue
                if time.time() - t0 > budget * 60:
                    print(f"budget ({budget} min) tugadi — to'xtatildi")
                    _save(state)
                    await app.stop()
                    print(f"YIG'INDI: yuklandi={upl}, xato={fail}, qoldi (holatda)")
                    return
                try:
                    msgs = await app.get_messages(chat, f["msg_id"])
                    if not isinstance(msgs, list):
                        msgs = [msgs]
                    m = None
                    for mm in msgs:
                        if getattr(mm, "id", 0) == f["msg_id"]:
                            m = mm
                    if m is None or (m.document is None and m.photo is None and m.video is None):
                        state["failed"][f"{tid}:{f['msg_id']}"] = "topilmadi"
                        fail += 1
                        continue
                    name = safe_name(f["name"]) or f"msg-{f['msg_id']}"
                    dl = await app.download_media(m, file_name=os.path.join(TMP_DIR, f"{tid}_{f['msg_id']}"))
                    size = os.path.getsize(dl)
                    upload_file(cred, fid, f"{idx:03d} - {name}", dl, size)
                    os.remove(dl)
                    done.add(f"{tid}:{f['msg_id']}")
                    state["done"] = sorted(done)
                    _save(state)
                    upl += 1
                    total += size
                    print(f"  OK {title!r}: {name} ({size/1e6:.1f} MB)")
                except Exception as e:
                    en = type(e).__name__
                    if "FloodWait" in en:
                        wait = int(getattr(e, "value", 0) or 0) or 30
                        print(f"  flood {wait}s — kutish")
                        await asyncio.sleep(wait + 5)
                        continue
                    state["failed"][f"{tid}:{f['msg_id']}"] = str(e)[:150]
                    fail += 1
                    print(f"  XATO {title!r} msg={f['msg_id']}: {str(e)[:100]}")
        _save(state)
        await app.stop()
        print(f"YIG'INDI: yuklandi={upl}, xato={fail}, jami {total/1e6:.1f} MB")
        if state["failed"]:
            print("XATOLAR (qayta uriniladi keyingi run):")
            for k, v in list(state["failed"].items())[:20]:
                print(f"  {k}: {v}")

    asyncio.run(main())


def _save(state):
    with open(os.path.join(HERE, "abyss_state.json"), "w", encoding="utf-8") as fh:
        json.dump(state, fh, ensure_ascii=False)


if __name__ == "__main__":
    run(sys.argv[1] if len(sys.argv) > 1 else "{}")
