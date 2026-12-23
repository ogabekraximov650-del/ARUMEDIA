#!/usr/bin/env python3
"""Drive ulash — token oluvchi (`drive_link.yml`, avtoencode repoda ishlaydi).

Worker «🔑 Drive'ni ulash» havolasidan qaytgan Google kodini SHIFRLAB (AES-128-CTR,
kalit `ENCODE_TOKEN`dan, naqsh — `anibla.rs`) shu workflow'ga `d` kiritmasi bilan yuboradi.
Bu skript:
  1. shifrni ochadi (kod, chat, redirect);
  2. `tool/drive/creds.enc` (client_id/secret, ENCODE_TOKEN bilan shifrlangan) ochiladi;
  3. kod refresh token'ga almashtiriladi (Google token endpoint);
  4. token `tool/drive/drive_token.enc` qilib SHIFRLANADI va repoga commit qilinadi
     (`session.enc` naqshi — barcha workflow shu fayldan o'qiydi);
  5. `/api/drive/linked` — worker bayroqni yoqadi va botga «✅ Drive ulandi» yuboradi.
"""

import hashlib
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE / "drive_token.enc"


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def seal_key() -> str:
    """Worker `drive_seal` bilan bir xil kalit: SHA256(\"drive-link|\"+ENCODE_TOKEN)[:16] hex."""
    et = os.environ["ENCODE_TOKEN"].strip()
    return hashlib.sha256(b"drive-link|" + et.encode()).digest()[:16].hex()


def open_seal(d: str) -> dict:
    iv_hex, ct_hex = d.split(":", 1)
    p = subprocess.run(["openssl", "enc", "-d", "-aes-128-ctr", "-K", seal_key(), "-iv", iv_hex],
                       input=bytes.fromhex(ct_hex), capture_output=True, check=True)
    return json.loads(p.stdout.decode())


def open_creds() -> dict:
    """`tool/drive/creds.enc` — AES-256-CBC (pbkdf2), kalit ENCODE_TOKEN."""
    et = os.environ["ENCODE_TOKEN"].strip()
    p = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                        "-pass", "env:K", "-in", str(HERE / "creds.enc")],
                       capture_output=True, check=True,
                       env={**os.environ, "K": et})
    creds = json.loads(p.stdout.decode())
    for v in creds.values():
        print("::add-mask::" + v)
    return creds


def seal_token(refresh_token: str):
    et = os.environ["ENCODE_TOKEN"].strip()
    payload = json.dumps({"refresh_token": refresh_token}).encode()
    subprocess.run(["openssl", "enc", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                    "-pass", "env:K", "-in", "/dev/stdin", "-out", str(OUT)],
                   input=payload, check=True,
                   env={**os.environ, "K": et})


def exchange(creds: dict, code: str, redirect: str) -> str:
    body = json.dumps({
        "code": code, "client_id": creds["client_id"], "client_secret": creds["client_secret"],
        "redirect_uri": redirect, "grant_type": "authorization_code",
    }).encode()
    req = urllib.request.Request("https://oauth2.googleapis.com/token", data=body, method="POST",
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        j = json.loads(r.read())
    rt = j.get("refresh_token") or ""
    if not rt:
        raise RuntimeError(f"refresh_token kelmadi: {j.get('error') or j.get('error_description') or '?'}")
    print("::add-mask::" + rt)
    return rt


def notify(chat: int, ok: bool, error: str = ""):
    base = os.environ["API_BASE"].rstrip("/")
    data = json.dumps({"chat": chat, "ok": ok, "error": error[:300]}).encode()
    req = urllib.request.Request(f"{base}/api/drive/linked", data=data, method="POST",
                                 headers={"X-Encode-Token": os.environ["ENCODE_TOKEN"].strip(),
                                          "Content-Type": "application/json", "User-Agent": "arumediatv-drive"})
    with urllib.request.urlopen(req, timeout=60) as r:
        r.read()


def commit():
    def run(cmd, **kw):
        subprocess.run(cmd, check=True, capture_output=True, text=True, **kw)
    run(["git", "config", "user.name", "arumediatv-drive"])
    run(["git", "config", "user.email", "drive@users.noreply.github.com"])
    run(["git", "add", str(OUT)])
    p = subprocess.run(["git", "commit", "-m", "Drive token (bot orqali ulangan)"], capture_output=True, text=True)
    for attempt in range(4):
        p = subprocess.run(["git", "push", "origin", "HEAD:main"], capture_output=True, text=True)
        if p.returncode == 0:
            return
        subprocess.run(["git", "pull", "--rebase", "origin", "main"], capture_output=True, text=True)
        time.sleep(2 + attempt * 2)
    raise RuntimeError("repoga yozib bo'lmadi: " + (p.stderr or "")[-200:])


def main():
    d = (os.environ.get("DRIVE_D") or os.environ.get("INPUT_D") or "").strip()
    if not d:
        log("::error::d (shifrlangan kod) kelmadi")
        sys.exit(1)
    info = open_seal(d)
    chat = int(info.get("chat") or 0)
    try:
        creds = open_creds()
        rt = exchange(creds, info["code"], info.get("redirect") or "")
        seal_token(rt)
        commit()
        notify(chat, True)
        log("✅ Drive token saqlandi (drive_token.enc)")
    except Exception as e:  # noqa: BLE001
        log(f"XATO: {type(e).__name__}: {e}")
        try:
            notify(chat, False, f"{type(e).__name__}: {e}")
        except Exception:  # noqa: BLE001
            pass
        sys.exit(1)


if __name__ == "__main__":
    main()
