"""Vaqtincha agent: AniBla qismlarini tekshirish va navbatga qo'yish (Actions'dan).

Tarmoqfaqat Actions runner'da ochiq, shu sabab bridge va anibla.uz
so'rovlari shu skript orqali ketadi:

  probe  — token ulash + "Avatar" qidiruvi (AniBla) + bizning ilovadagi mos animelar
  show   — slug -> fasllar/qismlar + har qismning video master m3u8 manzili
  queue  — ro'yxatdagi qismlarni bridge `queue` bilan navbatga qo'yish

Token (eyJ...) workflow inputida beriladi — bridge'ga yoziladi (shifrlangan).
"""
import base64
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

SITE = "https://anibla.uz"
API = SITE + "/api/backend/api/v1"
API_BASE = os.environ.get("API_BASE") or "https://arumediatv.uzcom.workers.dev"
BRIDGE = API_BASE.rstrip("/") + "/api/bridge"
ET = os.environ["ENCODE_TOKEN"]


def http(url, method="GET", body=None, headers=None):
    h = {"User-Agent": "Mozilla/5.0 (arumediatv-agent)"}
    if headers:
        h.update(headers)
    data = None
    if body is not None:
        data = json.dumps(body).encode()
        h["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=h, method=method)
    try:
        with urllib.request.urlopen(req, timeout=90) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        t = e.read().decode(errors="replace")
        print(f"HTTP {e.code} {url[:120]}\n{t[:1500]}")
        raise



def _job_log(H, url):
    """GitHub job log: 302 -> Azure. `Authorization` sarlavhasini Azure'ga YUBORMASLIK kerak
    (401 beradi). Shuning uchun redirect qo'lda olinadi, keyin sarlavhasiz yuklanadi."""
    import urllib.request
    class NR(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            return None
    op = urllib.request.build_opener(NR)
    req = urllib.request.Request(url, headers=H)
    try:
        with op.open(req, timeout=90) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        loc = e.headers.get("Location")
        if not loc:
            return e.code, b""
        with urllib.request.urlopen(loc, timeout=120) as r2:
            return r2.status, r2.read()

def bridge(act, payload):
    c, t = http(BRIDGE, "POST", {"act": act, **payload}, {"X-Encode-Token": ET})
    print(f"== bridge {act} -> HTTP {c}")
    try:
        return json.loads(t)
    except ValueError:
        print(t[:2000])
        return {}


def anibla(path, token=None):
    h = {}
    if token:
        h["Cookie"] = "access_token=" + token
    c, t = http(API + "/" + path, headers=h)
    if c != 200:
        raise SystemExit(f"anibla HTTP {c}: {t[:300]}")
    return json.loads(t)


def enc(s):
    return urllib.parse.quote(s, safe="-_.~")


def cmd_probe(jwt, arg):
    # Sayt ANIQ ko'rsatiladi: AniBla JWT'ida ham `user_id` bor — avtodeteksiya noto'g'ri aniqlaydi.
    d = bridge("token", {"token": jwt, "site": "anibla"})
    print("token:", json.dumps(d, ensure_ascii=False))
    q = arg or "avatar"
    m = anibla(f"media/mobile?search={enc(q)}&limit=30&page=1")
    rows = m.get("data") if isinstance(m.get("data"), list) else m.get("data", {}).get("rows", [])
    if not rows and isinstance(m.get("data"), dict):
        rows = m["data"].get("data", [])
    print(f"== AniBla qidiruv '{q}': {len(rows)} natija")
    for it in rows:
        print(json.dumps({
            "name": it.get("name") or it.get("title"),
            "orig": it.get("original_name"),
            "year": it.get("year") or (it.get("date") or "")[:4],
            "kind": it.get("kind") or it.get("type"),
            "slug": it.get("slug"),
        }, ensure_ascii=False))
    d2 = bridge("anime_list", {"q": q})
    print("== Bizning ilova:", json.dumps(d2, ensure_ascii=False)[:4000])


def cmd_vidtest(jwt, q):
    """Bir nechta filmning video maydonini tekshirish (ulanish sinovi).

    a1 = "qidiruv so'rovi" — topilgan filmlar (kind=movie) bo'yicha movies/<slug>
    olinadi va video maydoni chop etiladi.
    """
    import datetime
    exp = _jwt_exp(jwt)
    now = time.time()
    if exp:
        try:
            print(f"JWT exp={exp}, hozir={int(now)} -> "
                  f"{'YAROQLI' if float(exp) > now else 'ESKIRGAN'}")
        except Exception:
            print("JWT exp o'qilmadi")
    else:
        print("JWT exp maydoni yo'q")
    d = anibla(f"media/mobile?search={enc(q)}&limit=30&page=1")
    rows = d.get("data", [])
    if isinstance(rows, dict):
        rows = rows.get("rows", rows.get("data", []))
    n = 0
    for it in rows:
        kind = str(it.get("kind") or it.get("type") or "")
        if "movie" not in kind.lower() and "film" not in kind.lower():
            continue
        slug = it.get("slug") or ""
        if not slug:
            continue
        n += 1
        if n > 6:
            break
        try:
            det = (anibla(f"movies/{enc(slug)}", jwt).get("data") or {})
        except SystemExit as e:
            print(f"{slug}: XATO {e}")
            continue
        v = det.get("video")
        vs = "YO'Q (null)" if not v else f"BOR ({str(v)[:80]})"
        print(f"{slug}: video = {vs}")


def cmd_moviekeys(jwt, slug):
    """AniBla film/serial detailidagi video maydonlarini ko'rsatish (diagnostika).

    UZ: film video manzili qaysi maydonda turganini aniqlash uchun — yozuvga tegmaydi.
    """
    out = {}
    for path in (f"movies/{enc(slug)}", f"series/{enc(slug)}"):
        try:
            d = (anibla(path, jwt).get("data") or {})
        except SystemExit as x:
            print(f"{path}: xato {x}")
            continue
        if not d:
            print(f"{path}: bo'sh")
            continue
        print(f"{path}: kalitlar = {sorted(d.keys())}")
        for k, v in d.items():
            kl = k.lower()
            if any(w in kl for w in ("vid", "file", "link", "url", "stream", "episod", "part")):
                out[f"{path}:{k}"] = v
    for k, v in out.items():
        print(f"  {k} = {json.dumps(v, ensure_ascii=False)[:300]}")
    try:
        ep = anibla(f"episodes/{enc(slug)}", jwt)
        print("episodes:", json.dumps(ep, ensure_ascii=False)[:800])
    except SystemExit as x:
        print("episodes:", x)


def _m3u_attr(line, key):
    m = re.search(r'(?:^|[,:])\s*' + re.escape(key) + r'=("[^"]*"|[^,]*)', line)
    return (m.group(1).strip('"') if m else "").strip()


def _variant(master, text):
    """MASTER playlist -> eng baland variant manzili (+ o'zbekcha ovoz yo'li).

    UZ: `?format=api` MASTER playlist beradi (`#EXT-X-STREAM-INF`, `#EXTINF`
    yo'q). Uni to'g'ridan navbatga qo'ysa yuklovchi davomiylikni bilmaydi:
    foiz "100.0%" da qotib, hajm "0.0 MB" ko'rinadi. Panel bot
    (`worker/src/anibla.rs::variants()`) variant tanlaydi — shu yerda ham.
    """
    lines = text.splitlines()
    audio = {}
    for ln in lines:
        if not ln.startswith("#EXT-X-MEDIA:"):
            continue
        if _m3u_attr(ln, "TYPE") != "AUDIO":
            continue
        uri = _m3u_attr(ln, "URI")
        if not uri:
            continue
        gid = _m3u_attr(ln, "GROUP-ID")
        rank = 0 if _m3u_attr(ln, "LANGUAGE").lower().startswith("uz") else 1
        if gid not in audio or rank < audio[gid][0]:
            audio[gid] = (rank, urllib.parse.urljoin(master, uri))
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
            au = audio.get(_m3u_attr(ln, "AUDIO"), (1, ""))[1] if _m3u_attr(ln, "AUDIO") else ""
            best = (key, urllib.parse.urljoin(master, uri), au)
    if not best:
        return master
    print(f"variant: {best[0][0]}p, {best[0][1] // 1000} kbit/s"
          + (f", alohida ovoz: {best[2].split('/')[-1][:30]}" if best[2] else ""))
    return best[1] + ("\n" + best[2] if best[2] else "")


def _master(video):
    """video -> variant playlist (master bo'lsa eng baland sifat tanlanadi)."""
    if not video:
        return ""
    sep = "&" if "?" in video else "?"
    c, t = http(video + sep + "format=api")
    f = (json.loads(t).get("file") or "")
    if not f:
        return ""
    master = urllib.parse.urljoin(video, f)
    try:
        c2, raw = http(master)
        text = raw.decode(errors="replace")
        if "#EXT-X-STREAM-INF" in text:
            return _variant(master, text)
        if "#EXTINF:" in text:
            return master
    except Exception as e:  # noqa: BLE001
        print("variant xato:", e)
    return master


def cmd_batch(jwt, slug, rng, target):
    # Diapazon: "146-195"; target: "9/5" (anime/bo'lim). Qismlarni AniBla'dan olib navbatga qo'yadi.
    start, end = (int(x) for x in rng.split("-"))
    a, s = target.split("/")
    ss = anibla(f"seasons/{enc(slug)}")
    seasons = ss.get("data", [])
    if isinstance(seasons, dict):
        seasons = seasons.get("rows", [])
    # Faslni topamiz: 146 va 195 ikkalasi bir faslda bo'lishi kerak.
    by_num = {}
    used = ""
    for so in seasons:
        sl = so.get("slug")
        eps = anibla(f"episodes/{enc(slug)}/{enc(sl)}?view=compact")
        epr = eps.get("data", [])
        if isinstance(epr, dict):
            epr = epr.get("rows", [])
        m = {}
        for e in epr:
            n = e.get("number") or e.get("episode_number")
            if n is None:
                try:
                    n = int(str(e.get("slug", "")).strip("-epq"))
                except ValueError:
                    continue
            m[int(n)] = e.get("slug")
        if start in m and end in m:
            by_num = m
            used = sl
            break
    if not by_num:
        raise SystemExit(f"{start}-{end} bitta faslda topilmadi (fasllar: {[x.get('slug') for x in seasons]})")
    print(f"fasl '{used}': {len(by_num)} qism, {start}-{end} qo'shiladi")
    ok_n = 0
    for n in range(start, end + 1):
        es = by_num.get(n)
        if not es:
            print(f"#{n}: AniBla'da YO'Q — o'tkazib yuborildi")
            continue
        try:
            det = anibla(f"episodes/{enc(slug)}/{enc(used)}/{enc(es)}", jwt)
            master = _master((det.get("data") or {}).get("video", ""))
        except Exception as x:  # noqa: BLE001
            print(f"#{n}: xato {x!r}")
            continue
        if not master:
            print(f"#{n}: video yo'q")
            continue
        d = bridge("queue", {"target": f"{a}/{s}/{n}", "url": master})
        if d.get("ok"):
            ok_n += 1
            print(f"#{n}: navbatga qo'yildi (dup={d.get('dup', False)})")
        else:
            print(f"#{n}: XATO {json.dumps(d, ensure_ascii=False)[:200]}")
    print(f"TAYYOR: {ok_n}/{end - start + 1}")


def _ep_map(slug, season_slug):
    """fasl -> {raqam: qism-slug}"""
    eps = anibla(f"episodes/{enc(slug)}/{enc(season_slug)}?view=compact")
    epr = eps.get("data", [])
    if isinstance(epr, dict):
        epr = epr.get("rows", [])
    m = {}
    for e in epr:
        n = e.get("number") or e.get("episode_number")
        if n is None:
            try:
                n = int(str(e.get("slug", "")).strip("-epq"))
            except ValueError:
                continue
        m[int(n)] = e.get("slug")
    return m


def _sum_extinf(text):
    tot = 0.0
    for ln in text.splitlines():
        ln = ln.strip()
        if ln.startswith("#EXTINF:"):
            try:
                tot += float(ln.split(":", 1)[1].split(",")[0])
            except ValueError:
                pass
    return tot


def _playlist_dur(master):
    """HLS davomiyligi (sek): variant playlist bo'lsa to'g'ridan, master bo'lsa
    birinchi variantga o'tib o'qiladi."""
    c, t = http(master)
    if c != 200:
        return -1.0
    text = t.decode(errors="replace")
    if "#EXTINF:" in text:
        return _sum_extinf(text)
    variant = ""
    for ln in text.splitlines():
        ln = ln.strip()
        if ln and not ln.startswith("#"):
            variant = ln
            break
    if not variant:
        return -1.0
    vurl = urllib.parse.urljoin(master, variant)
    c2, t2 = http(vurl)
    if c2 != 200:
        return -1.0
    tot = 0.0
    for ln in t2.decode(errors="replace").splitlines():
        ln = ln.strip()
        if ln.startswith("#EXTINF:"):
            try:
                tot += float(ln.split(":", 1)[1].split(",")[0])
            except ValueError:
                pass
    return tot


def cmd_checkdur(jwt, slug, rng):
    """Diapazondagi har qism: URL va haqiqiy davomiylik (30s filler aniqlash)."""
    start, end = (int(x) for x in rng.split("-"))
    ss = anibla(f"seasons/{enc(slug)}")
    seasons = ss.get("data", [])
    if isinstance(seasons, dict):
        seasons = seasons.get("rows", [])
    by_num, used = {}, ""
    for so in seasons:
        m = _ep_map(slug, so.get("slug"))
        if start in m and end in m:
            by_num, used = m, so.get("slug")
            break
    if not by_num:
        raise SystemExit(f"{start}-{end} topilmadi")
    print(f"fasl '{used}'")
    urls = {}
    for n in range(start, end + 1):
        es = by_num.get(n)
        if not es:
            print(f"#{n}: YO'Q")
            continue
        try:
            det = anibla(f"episodes/{enc(slug)}/{enc(used)}/{enc(es)}", jwt)
            master = _master((det.get("data") or {}).get("video", ""))
        except Exception as x:  # noqa: BLE001
            print(f"#{n}: xato {x!r}")
            continue
        if not master:
            print(f"#{n}: video yo'q")
            continue
        d = _playlist_dur(master)
        urls.setdefault(master, []).append(n)
        tail = master.split("/")[-1][:40]
        print(f"#{n}: {d:.0f}s  {tail}")
    print("== bir xil URL guruhlari:")
    for u, ns in urls.items():
        if len(ns) > 1:
            print(f"  {len(ns)} qism bir xil: {ns[:15]}... -> {u[:80]}")


def cmd_unqueue(ranges):
    # "9/5/146-195,9/7/196-215" -> targets ro'yxati -> bridge unqueue (navbatdan o'chirish).
    targets = []
    for part in ranges.split(","):
        part = part.strip()
        if not part:
            continue
        if "-" in part.split("/")[-1]:
            pre, rng = part.rsplit("/", 1)
            a, b2 = (int(x) for x in rng.split("-"))
            targets.extend(f"{pre}/{n}" for n in range(a, b2 + 1))
        else:
            targets.append(part)
    d = bridge("unqueue", {"targets": targets})
    print(json.dumps(d, ensure_ascii=False)[:2000])


def cmd_jobkill(ids_arg):
    """Anibla ishini (yuklash navbati) id bo'yicha BAZADAN o'chirish.

    UZ: `unqueue` faqat `queued` yozuvlarni o'chiradi. Run qo'lda to'xtatilgan
    bo'lsa yozuv `running` holicha qoladi va ijara tugagach QAYTA olinadi
    (claim `running` + `lease_until<=now` ni ham oladi) — yuklash o'z-o'zidan
    qaytadan boshlanardi. Shu sabab avval `queued` ga o'tkaziladi (runner va
    ijara tozalanadi), keyin o'chiriladi. a1 = "3885" yoki "3885,3886".
    """
    ids = [int(x) for x in (ids_arg or "").replace(",", " ").split() if x.strip().isdigit()]
    if not ids:
        raise SystemExit("a1: ish id(lar)i kerak (masalan 3885)")
    for i in ids:
        d = bridge("sqlq", {"q": f"UPDATE anibla_jobs SET state='queued', runner='', lease_until=0, error='bekor qilindi' WHERE id={i}"})
        print(f"queued {i}:", json.dumps(d, ensure_ascii=False)[:200])
    d = bridge("unqueue", {"ids": ids})
    print("unqueue:", json.dumps(d, ensure_ascii=False)[:600])
    marks = ",".join(str(i) for i in ids)
    d = bridge("sqlq", {"q": f"SELECT id,state,target FROM anibla_jobs WHERE id IN ({marks}) LIMIT 20"})
    print("qoldiq (anibla_jobs):", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
    d = bridge("sqlq", {"q": "SELECT anime_id,season_id,epizod_id,epizod_number FROM epizod_db WHERE anime_id=11 LIMIT 20"})
    print("qismlar (anime 11):", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
    d = bridge("sqlq", {"q": "SELECT file_name,msg_id FROM tg_files WHERE file_name LIKE '%antimetr%' LIMIT 20"})
    print("tg_files:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
    d = bridge("sqlq", {"q": "SELECT file_name,fid FROM bot_parts WHERE file_name LIKE '%antimetr%' LIMIT 20"})
    print("bot_parts:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])


def cmd_clean(ranges):
    # "9/5/146-195,9/6/1-1,9/7/196-220": navbatni bo'shatish -> tg_files yig'ish ->
    # har diapazonni purge_run bilan tozalash (bazadan + kanal fayllari navbatiga).
    rs = []
    for part in ranges.split(","):
        part = part.strip()
        if not part:
            continue
        pre, rng = part.rsplit("/", 1)
        lo, hi = (int(x) for x in rng.split("-"))
        rs.append((pre, lo, hi))
    # 1) navbatdagi ishlarni o'chirish (bo'lim prefix bo'yicha)
    for pre, lo, hi in rs:
        d = bridge("unqueue", {"like": pre + "/%"})
        print(f"unqueue {pre}: {json.dumps(d, ensure_ascii=False)[:300]}")
    # 2) tg_files yozuvlarini OLDINDAN yig'ish (purge o'chirib tashlaydi) — sessiya tozalashi uchun
    collected = []
    chan = 0
    d = bridge("tgfiles", {"like": "%naruto%", "limit": 1000})
    chan = d.get("channel", 0)
    for r in d.get("rows", []):
        if r.get("msg_id", 0) > 0:
            collected.append(r["msg_id"])
    print(f"tg_files: {len(collected)} ta xabar yig'ildi (kanal {chan})")
    # 3) navbat bo'shguncha kutamiz (running ishlar tugasin)
    for i in range(20):
        d = bridge("jobs", {"like": "%naruto%", "limit": 50})
        rows = d.get("rows", [])
        if not rows:
            print("navbat bo'sh")
            break
        print(f"navbatda {len(rows)} ish, 30s kutilyapti...")
        time.sleep(30)
    # 4) har diapazonni purge_run bilan tozalash
    for pre, lo, hi in rs:
        a, s = (int(x) for x in pre.split("/"))
        total = 0
        for i in range(60):
            d = bridge("purge_run", {"anime": a, "season": s, "from": lo, "to": hi, "limit": 8})
            n = d.get("deleted", 0)
            total += n
            if n == 0:
                break
            time.sleep(2)
        print(f"purge {pre} {lo}-{hi}: {total} ta qism o'chirildi")
    # 5) sessiya tozalashi uchun ro'yxatni faylga yozamiz (tgclean bosqichi o'qiydi)
    if chan and collected:
        with open("tool/agent/tgclean_ids.json", "w") as f:
            json.dump({"channel": chan, "ids": sorted(set(collected))}, f)
        print(f"tgclean_ids.json: {len(set(collected))} ta xabar (kanal {chan})")
    else:
        print("sessiya tozalashi kerak emas (tg_files bo'sh)")
    d = bridge("epstat", {"anime_id": 9})
    rows = d.get("qismlar", [])
    bad = [r["n"] for r in rows if 146 <= r["n"] <= 220 and not any(r.get("q", []))]
    print(f"Naruto 146-220 sifatsiz qoldi: {bad}")


def cmd_meta(jwt, q):
    # Qidiruv -> to'liq item (nom, thumbnail, yil, turi) + fasllar + qismlar.
    d = anibla(f"media/mobile?search={enc(q)}&limit=10&page=1")
    items = d.get("data", [])
    if isinstance(items, dict):
        items = items.get("rows", items.get("data", []))
    if not items:
        raise SystemExit(f"'{q}' topilmadi")
    for it in items:
        print("ITEM:", json.dumps(it, ensure_ascii=False)[:800])
    it = items[0]
    slug = it.get("slug")
    print("SLUG:", slug)
    print("KEYS:", json.dumps({k: it.get(k) for k in ("slug", "thumbnail", "year", "kind", "kind_uz", "genres", "studio", "davlat", "country", "rejissyor", "yosh", "holati", "turi")}, ensure_ascii=False))
    print("UZ:", json.dumps(it.get("uz", {}), ensure_ascii=False)[:1500])
    # Film bo'lsa — movies/<slug> (JWT bilan)
    try:
        mv = anibla(f"movies/{enc(slug)}", jwt)
        print("MOVIE:", json.dumps(mv.get("data", {}), ensure_ascii=False)[:1200])
        md = dict(mv.get("data") or {})
        for k in list(md):
            if k in ("uz", "ru", "en") and isinstance(md[k], dict):
                md[k] = {kk: (vv[:80] + "..." if isinstance(vv, str) and len(vv) > 80 else vv) for kk, vv in md[k].items()}
        print("MFIELDS:", json.dumps(md, ensure_ascii=False)[:2500])
    except SystemExit as x:
        print("MOVIE topilmadi:", x)
    ss = anibla(f"seasons/{enc(slug)}")
    seasons = ss.get("data", [])
    if isinstance(seasons, dict):
        seasons = seasons.get("rows", [])
    print("== Fasllar:", json.dumps([{k: s.get(k) for k in ('slug', 'name', 'title')} for s in seasons], ensure_ascii=False))
    for s in seasons:
        eps = anibla(f"episodes/{enc(slug)}/{enc(s.get('slug'))}?view=compact")
        epr = eps.get("data", [])
        if isinstance(epr, dict):
            epr = epr.get("rows", [])
        print(f"== Fasl '{s.get('slug')}': {len(epr)} qism:", json.dumps(
            [{k: e.get(k) for k in ('number', 'episode_number', 'slug', 'name')} for e in epr[:60]], ensure_ascii=False)[:3000])


IMG_BASE = "https://amediatv.up-it.uz"


def _vd_poster(url, prefix):
    # Rasmni yuklab olib vd omborga (shifrlangan holda Telegram kanaliga)
    # yuklaydi, 'ready' bo'lguncha kutadi va bare nom qaytaradi.
    import base64
    if not url:
        raise SystemExit("poster manzili bo'sh")
    if not url.startswith("http"):
        url = urllib.parse.urljoin(IMG_BASE + "/", url.lstrip("/"))
    c, data = http(url)
    if c != 200 or len(data) < 1000:
        raise SystemExit(f"poster yuklab olinmadi: HTTP {c}, {len(data)} bayt")
    name = f"{prefix}_{int(time.time() * 1000)}.jpg"
    d = bridge("vdsmall", {"name": name, "b64": base64.b64encode(data).decode()})
    print(f"vdsmall {name} ({len(data)} bayt):", json.dumps(d, ensure_ascii=False)[:300])
    if not d.get("ok"):
        raise SystemExit("vd omborga yuklanmadi")
    key = d.get("key") or ""
    for _ in range(6):
        d = bridge("sqlq", {"q": f"SELECT state FROM vd_queue WHERE name='{name}' LIMIT 1"})
        st = ((d.get("rows") or [{}])[0].get("state") or "")
        if st == "ready":
            print("vd_queue: ready")
            back = _vd_read(name, key)
            if back != data:
                raise SystemExit(f"ombordagi nusxa buzilgan ({len(back)} != {len(data)} bayt)")
            print("ombor: bayt-bayt to'g'ri")
            return name
        if st in ("error", "failed"):
            raise SystemExit(f"vd_queue holati: {st}")
        time.sleep(4)
    raise SystemExit("vd_queue 'ready' bo'lmadi")


def _detail_fields(det):
    # AniBla detail (movies/ yoki series/) maydonlarini bir xil ko'rinishga keltiradi.
    uz = det.get("uz") or {}
    def _n(v):
        if isinstance(v, dict):
            v = (v.get("name") or {})
            if isinstance(v, dict):
                v = v.get("uz") or v.get("ru") or v.get("name") or ""
        return (str(v) if v else "").strip()
    janrlar = [j for j in (_n(g) for g in (det.get("genres") or [])) if j]
    return {
        "nomi": (uz.get("title") or "").strip(),
        "tavsif": (uz.get("description") or "").strip(),
        "davlat": _n(det.get("country") or det.get("davlat")),
        "studiya": _n(det.get("studio") or det.get("studiya")),
        "rejissyor": _n(det.get("director") or det.get("rejissyor")),
        "janrlar": ", ".join(janrlar),
        "yili": str(det.get("year") or uz.get("year") or "").strip(),
        "holati": _n(det.get("holati") or det.get("status")) or "Tugallangan",
        "yosh": str(det.get("yosh") or uz.get("yosh") or det.get("age") or "").strip(),
        "thumb": (det.get("thumbnail") or det.get("poster") or "").strip(),
    }


def cmd_addanime(jwt, q, year, yosh=""):
    # AniBla filmini to'liq qo'shish: rasmlar vd omborga (kanalga) yuklanadi,
    # anime faqat nom+poster, to'liq ma'lumot bo'limda, film navbatga.
    year = (year or "").strip()
    # UZ: bir nechta qidiruv varianti berilsa ("A|B|C") — birinchi topilgani
    # olinadi, run behuda ketmasin.
    items = []
    for cand in [x.strip() for x in (q or "").split("|") if x.strip()]:
        d = anibla(f"media/mobile?search={enc(cand)}&limit=10&page=1")
        got = d.get("data", [])
        if isinstance(got, dict):
            got = got.get("rows", got.get("data", []))
        print(f"qidiruv '{cand}': {len(got)} natija")
        if got:
            items, q = got, cand
            break
    if not items:
        raise SystemExit(f"'{q}' topilmadi")
    it = items[0]
    slug = it.get("slug")
    uz = it.get("uz", {}) or {}
    name = (uz.get("title") or slug).strip()
    print(f"anime: {name} | slug: {slug}")
    # 1) to'liq ma'lumot: movies/ yoki series/ detail (JWT bilan)
    f = None
    mv_video = ""
    for path in (f"movies/{enc(slug)}", f"series/{enc(slug)}"):
        try:
            det = (anibla(path, jwt).get("data") or {})
        except SystemExit:
            det = {}
        if det:
            f = _detail_fields(det)
            mv_video = (det.get("video") or "")
            print(path, "->", json.dumps({k: (v[:60] if isinstance(v, str) else v) for k, v in f.items()}, ensure_ascii=False)[:800])
            if mv_video:
                break
    if f is None:
        f = _detail_fields({"uz": uz, "thumbnail": it.get("thumbnail"), "year": it.get("year")})
    if year:
        f["yili"] = year
    if yosh:
        f["yosh"] = yosh
    # 2) poster -> vd ombori (bare nom)
    pname = _vd_poster(f["thumb"], "anime")
    # 3) anime: faqat nom + poster + Anibla tarjimoni (translator_db'dan mos)
    tr_id = 0
    d = bridge("sqlq", {"q": "SELECT id,name FROM translator_db LIMIT 50"})
    for r in d.get("rows", []):
        if "anibla" in (r.get("name") or "").lower():
            tr_id = int(r["id"])
            break
    d = bridge("anime", {"name": name, "photo_url": pname, "translator_id": tr_id})
    print("anime:", json.dumps(d, ensure_ascii=False)[:300])
    if not d.get("ok"):
        return
    aid = d["anime_id"]
    if tr_id:
        bridge("sqlq", {"q": f"UPDATE anime_db SET translator_id={tr_id} WHERE id={aid}"})
        print("translator_id:", tr_id)
    # 4) tarjimon (anibla bilan mos)
    tr = "Anibla.uz"
    d = bridge("sqlq", {"q": "SELECT id,name FROM translator_db LIMIT 50"})
    for r in d.get("rows", []):
        if "anibla" in (r.get("name") or "").lower():
            tr = r["name"]
            break
    print("tarjimon:", tr)
    # 5) bo'lim: to'liq ma'lumot, nomi anime nomi bilan bir xil, posteri ham vd ombordan
    d = bridge("season", {"anime_id": aid, "bolim_id": 1, "nomi": name, "photo_url": pname,
                          "yili": f["yili"], "turi": "Film", "holati": f["holati"],
                          "janri": f["janrlar"], "tavsif": f["tavsif"], "yosh": f["yosh"],
                          "davlat": f["davlat"], "studio": f["studiya"],
                          "rejissyor": f["rejissyor"], "tarjimon": tr})
    print("season:", json.dumps(d, ensure_ascii=False)[:400])
    if not d.get("ok"):
        return
    sid = d["season_id"]
    # 6) tasdiqlash
    d = bridge("sqlq", {"q": f"SELECT id,name,photo_url FROM anime_db WHERE id={aid} LIMIT 1"})
    print("anime_db:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
    d = bridge("sqlq", {"q": f"SELECT anime_id,season_id,bolim_id,nomi,studio,yili,janri,turi,holati,yosh,davlat,rejissyor,LENGTH(tavsif) AS tavsif_len,photo_url,tarjimon FROM season_db WHERE anime_id={aid} AND season_id={sid} LIMIT 1"})
    print("TASDIQ:", json.dumps(d.get("rows"), ensure_ascii=False)[:2000])
    # 7) film -> navbat
    if not mv_video:
        det = (anibla(f"movies/{enc(slug)}", jwt).get("data") or {})
        mv_video = (det.get("video") or "")
    master = _master(mv_video)
    if not master:
        raise SystemExit("film video manzili topilmadi")
    d = bridge("queue", {"target": f"{aid}/{sid}/1", "url": master})
    print("queue:", json.dumps(d, ensure_ascii=False)[:400])


def cmd_addseries(jwt, q, year, count):
    """AniBla SERIALini to'liq qo'shish: anime + TV bo'lim + poster + qismlar navbatga.

    UZ: film uchun `addanime` bor; serialda bo'lim `turi=TV` va qismlar bitta
    AniBla faslida tugamaydi (One Piece kabi). Shu sabab qism raqamlari BARCHA
    fasllar bo'yicha yig'iladi. Argumentlar: arg1 (qidiruv, "A|B|C"),
    arg2 (yil), arg3 (nechta qism, masalan 328).
    """
    year = (year or "").strip()
    total_want = int(count or 0)
    items = []
    for cand in [x.strip() for x in (q or "").split("|") if x.strip()]:
        d = anibla(f"media/mobile?search={enc(cand)}&limit=10&page=1")
        got = d.get("data", [])
        if isinstance(got, dict):
            got = got.get("rows", got.get("data", []))
        print(f"qidiruv '{cand}': {len(got)} natija")
        if got:
            items, q = got, cand
            break
    if not items:
        raise SystemExit(f"'{q}' topilmadi")
    # UZ: qidiruv film ham, serial ham qaytaradi — SERIALni tanlaymiz (One Piece
    # kabi nom bilan bir nechta yozuv bo'ladi).
    for x in items[:10]:
        print(f"  nomzod: {x.get('name') or x.get('title')} | {(x.get('kind') or x.get('type') or '?')} | "
              f"{x.get('year') or (x.get('date') or '')[:4]} | {x.get('slug')}")
    def _iy(x):
        y = x.get("year") or (x.get("date") or "")[:4] or ""
        return str(y)[:4]

    want = (year or "")[:4]
    want_slug = re.sub(r"[^a-z0-9]+", "-", ((q or "").lower())).strip("-")
    it = next((x for x in items if (x.get("slug") or "") == want_slug), None)
    if it is None and want:
        it = next((x for x in items if _iy(x) == want), None)
    if it is None:
        series = [x for x in items
                  if str(x.get("kind") or x.get("type") or "").lower().startswith(("series", "serial", "tv"))] or items
        it = sorted(series, key=lambda x: len(x.get("slug") or ""))[0]
        print(f"OGOHLANTIRISH: aniq moslik yo'q, eng qisqa slug olindi: {it.get('slug')}"
              + (f" (siz so'radingiz: {want_slug})" if want_slug else ""))
    print(f"tanlandi: {it.get('name') or it.get('title')} | {_iy(it)} | {it.get('slug')}")
    slug = it.get("slug")
    det = (anibla(f"series/{enc(slug)}", jwt).get("data") or {})
    if not det:
        raise SystemExit("series detail bo'sh")
    f = _detail_fields(det)
    if year:
        f["yili"] = year
    print(f"serial: {f['nomi']} | slug: {slug}")
    print("F:", json.dumps({k: (v[:70] if isinstance(v, str) else v) for k, v in f.items()},
                           ensure_ascii=False)[:700])
    pname = _vd_poster(f["thumb"], "anime")
    tr = "Anibla.uz"
    tr_id = 0
    d = bridge("sqlq", {"q": "SELECT id,name FROM translator_db LIMIT 50"})
    for r in d.get("rows", []):
        if "anibla" in (r.get("name") or "").lower():
            tr, tr_id = r.get("name") or tr, int(r.get("id") or 0)
            break
    d = bridge("anime", {"name": f["nomi"], "photo_url": pname, "translator_id": tr_id})
    print("anime:", json.dumps(d, ensure_ascii=False)[:300])
    if not d.get("ok"):
        return
    aid = int(d["anime_id"])
    d = bridge("season", {"anime_id": aid, "bolim_id": 1, "nomi": f["nomi"], "photo_url": pname,
                          "yili": f["yili"], "turi": "TV", "holati": f["holati"],
                          "janri": f["janrlar"], "tavsif": f["tavsif"], "yosh": f["yosh"],
                          "davlat": f["davlat"], "studio": f["studiya"],
                          "rejissyor": f["rejissyor"], "tarjimon": tr})
    print("season:", json.dumps(d, ensure_ascii=False)[:400])
    if not d.get("ok"):
        return
    sid = int(d["season_id"])
    print(f"anime #{aid}, bo'lim #{sid} yaratildi — qismlar yig'ilmoqda")

    # Qism raqamlari BARCHA AniBla fasllari bo'yicha: raqam -> (fasl slugi, qism slugi)
    ss = anibla(f"seasons/{enc(slug)}")
    seasons = ss.get("data", [])
    if isinstance(seasons, dict):
        seasons = seasons.get("rows", [])
    num_map = {}
    for so in seasons:
        sl = so.get("slug")
        if not sl:
            continue
        eps = anibla(f"episodes/{enc(slug)}/{enc(sl)}?view=compact")
        epr = eps.get("data", [])
        if isinstance(epr, dict):
            epr = epr.get("rows", [])
        got = 0
        for e in epr:
            n = e.get("number") or e.get("episode_number")
            if n is None:
                try:
                    n = int(str(e.get("slug", "")).strip("-epq"))
                except ValueError:
                    continue
            n = int(n)
            if n not in num_map:
                num_map[n] = (sl, e.get("slug"))
                got += 1
        print(f"  fasl '{sl}': {len(epr)} qism (yangi {got})")
    if not num_map:
        raise SystemExit("AniBla'da qism topilmadi")
    nums = sorted(num_map)
    print(f"jami {len(nums)} qism, 1..{nums[-1]}")
    if total_want:
        nums = [n for n in nums if n <= total_want]
    ok_n = 0
    t0 = time.time()
    for i, n in enumerate(nums, 1):
        if time.time() - t0 > 4200:
            print(f"VAQT TUGADI — {n}-qismdan davom ettirish kerak ({ok_n} qo'yildi)")
            break
        sl, es = num_map[n]
        try:
            ep = anibla(f"episodes/{enc(slug)}/{enc(sl)}/{enc(es)}", jwt)
            master = _master((ep.get("data") or {}).get("video", ""))
        except Exception as x:  # noqa: BLE001
            print(f"#{n}: xato {x!r}")
            continue
        if not master:
            print(f"#{n}: video yo'q")
            continue
        d = bridge("queue", {"target": f"{aid}/{sid}/{n}", "url": master})
        if d.get("ok"):
            ok_n += 1
            if ok_n % 25 == 0 or i == len(nums):
                print(f"  ... {ok_n} qism navbatga ({n}-qism, {int(time.time() - t0)} s)")
        else:
            print(f"#{n}: XATO {json.dumps(d, ensure_ascii=False)[:160]}")
    print(f"TAYYOR: {ok_n} qism navbatga qo'yildi")
    d = bridge("sqlq", {"q": f"SELECT anime_id,season_id,bolim_id,nomi,turi,yili,studio,rejissyor,yosh,davlat,janri,LENGTH(tavsif) AS tavsif_len,photo_url,tarjimon FROM season_db WHERE anime_id={aid} LIMIT 1"})
    print("TASDIQ:", json.dumps(d.get("rows"), ensure_ascii=False)[:900])
    d = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM anibla_jobs WHERE target LIKE '{aid}/{sid}/%' LIMIT 1"})
    print("navbatdagi qismlar:", json.dumps(d.get("rows"), ensure_ascii=False)[:200])


def cmd_filmadd(jwt, q, target):
    # MAVJUD animega (target: "aid" yoki "aid/yil") AniBla FILMIni qo'shadi:
    # poster (anime_ + season_ vd omborga), bo'lim (turi Film), film navbatga.
    # Yangi anime YARATMAYDI — photo_url va bo'lim shu aidga yoziladi.
    parts = (target or "").split("/")
    aid = int(parts[0])
    yil = parts[1].strip() if len(parts) > 1 else ""
    force_new = len(parts) > 2 and parts[2].strip().lower() == "new"
    d = anibla(f"media/mobile?search={enc(q)}&limit=10&page=1")
    items = d.get("data", [])
    if isinstance(items, dict):
        items = items.get("rows", items.get("data", []))
    if not items:
        raise SystemExit(f"'{q}' topilmadi")
    for x in items[:8]:
        uz = x.get("uz") or {}
        print(f"  nomzod: slug={x.get('slug')} | nom={uz.get('title') or x.get('name')}")
    want_slug = re.sub(r"[^a-z0-9]+", "-", (q or "").lower()).strip("-")
    it = next((x for x in items if (x.get("slug") or "") == want_slug), None)
    if it is None and want_slug:
        it = next((x for x in items if (x.get("slug") or "").endswith(want_slug)), None)
    if it is None:
        it = items[0]
        print(f"OGOHLANTIRISH: slug aniq mos emas ('{want_slug}'), olindi: {it.get('slug')}")
    print(f"tanlandi: {it.get('slug')}")
    slug = it.get("slug")
    det = (anibla(f"movies/{enc(slug)}", jwt).get("data") or {})
    if not det:
        raise SystemExit("movies detail bo'sh")
    f = _detail_fields(det)
    if yil:
        f["yili"] = yil
    nomi = (f["nomi"] or "").replace("'", "''")
    print("F:", json.dumps({k: (v[:70] if isinstance(v, str) else v) for k, v in f.items()}, ensure_ascii=False)[:800])
    # mavjud bo'lim bormi?
    d = bridge("sqlq", {"q": f"SELECT season_id,bolim_id FROM season_db WHERE anime_id={aid} ORDER BY season_id DESC LIMIT 1"})
    rows = d.get("rows", [])
    # 1) posterlar: anime uchun anime_<ms>.jpg, bo'lim uchun season_<ms>.jpg (har biri o'z prefiksig tegishli)
    pname = _vd_poster(f["thumb"], "anime")
    sname = _vd_poster(f["thumb"], "season")
    # 2) anime photo_url (yangi bo'lim qo'shilganda asosiy poster TEGILMAYDI)
    if not force_new:
        d = bridge("sqlq", {"q": f"UPDATE anime_db SET photo_url='{pname}' WHERE id={aid}"})
        print("anime_upd:", json.dumps(d, ensure_ascii=False)[:200])
    # 3) bo'lim
    tr = "Anibla.uz"
    d = bridge("sqlq", {"q": "SELECT id,name FROM translator_db LIMIT 50"})
    for r in d.get("rows", []):
        if "anibla" in (r.get("name") or "").lower():
            tr = r["name"]
            break
    if rows and not force_new:
        sid = int(rows[0].get("season_id") or 0)
        d = bridge("sqlq", {"q": f"UPDATE season_db SET photo_url='{sname}', nomi='{nomi}', turi='Film', holati='{f['holati'].replace(chr(39), chr(39)+chr(39))}', janri='{f['janrlar'].replace(chr(39), chr(39)+chr(39))}', tavsif='{f['tavsif'].replace(chr(39), chr(39)+chr(39))}', yosh='{f['yosh']}', davlat='{f['davlat'].replace(chr(39), chr(39)+chr(39))}', studiya='{f['studiya'].replace(chr(39), chr(39)+chr(39))}', yili='{f['yili']}', tarjimon='{tr.replace(chr(39), chr(39)+chr(39))}' WHERE anime_id={aid} AND season_id={sid}"})
        print("season_upd:", json.dumps(d, ensure_ascii=False)[:200])
    else:
        nb = 1
        dm = bridge("sqlq", {"q": f"SELECT MAX(bolim_id) AS m FROM season_db WHERE anime_id={aid} LIMIT 1"})
        try:
            nb = int((dm.get("rows") or [{}])[0].get("m") or 0) + 1
        except Exception:  # noqa: BLE001
            nb = 1
        print(f"yangi bo'lim: bolim_id={nb}")
        d = bridge("season", {"anime_id": aid, "bolim_id": nb, "nomi": nomi.replace("''", "'"), "photo_url": sname,
                              "yili": f["yili"], "turi": "Film", "holati": f["holati"],
                              "janri": f["janrlar"], "tavsif": f["tavsif"], "yosh": f["yosh"],
                              "davlat": f["davlat"], "studio": f["studiya"],
                              "rejissyor": f["rejissyor"], "tarjimon": tr})
        print("season:", json.dumps(d, ensure_ascii=False)[:400])
        if not d.get("ok"):
            return
        sid = int(d["season_id"])
    # 4) film -> navbat
    video = (det.get("video") or "")
    master = _master(video)
    if not master:
        raise SystemExit("film video manzili topilmadi")
    d = bridge("queue", {"target": f"{aid}/{sid}/1", "url": master})
    print("queue:", json.dumps(d, ensure_ascii=False)[:400])
    # 5) tasdiqlash
    d = bridge("sqlq", {"q": f"SELECT id,name,photo_url,translator_id FROM anime_db WHERE id={aid} LIMIT 1"})
    print("anime_db:", json.dumps(d.get("rows"), ensure_ascii=False)[:300])
    d = bridge("sqlq", {"q": f"SELECT season_id,bolim_id,nomi,turi,yili,substr(photo_url,1,36) AS photo,LENGTH(tavsif) AS tavsif_len,studio,davlat,janri FROM season_db WHERE anime_id={aid} AND season_id={sid} LIMIT 1"})
    print("TASDIQ:", json.dumps(d.get("rows"), ensure_ascii=False)[:1000])
    d = bridge("sqlq", {"q": f"SELECT id,target,state FROM anibla_jobs ORDER BY id DESC LIMIT 3"})
    print("jobs:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])


def cmd_addanimeonly(jwt, q, year, flag=""):
    """Yangi anime va bitta bo'lim qo'shadi; film/qism navbatga QO'YILMAYDI.

    UZ: `addanime` dan farqi — oxirgi `queue` qadami yo'q: bazaga faqat
    `anime_db` yozuvi va bitta `season_db` bo'limi (`turi=Film`) tushadi.
    Argumentlar: arg1 (AniBla qidiruv, "A|B" ko'rinishida ham), arg2 (yil),
    arg3 (\"dry\" — faqat tekshiruv, baza tegmaydi).
    """
    year = (year or "").strip()
    dry = (flag or "").strip().lower() == "dry"
    items = []
    for cand in [x.strip() for x in (q or "").split("|") if x.strip()]:
        d = anibla(f"media/mobile?search={enc(cand)}&limit=10&page=1")
        got = d.get("data", [])
        if isinstance(got, dict):
            got = got.get("rows", got.get("data", []))
        print(f"qidiruv '{cand}': {len(got)} natija")
        if got:
            items, q = got, cand
            break
    if not items:
        raise SystemExit(f"'{q}' topilmadi")
    for x in items[:8]:
        uz = x.get("uz") or {}
        print(f"  nomzod: slug={x.get('slug')} | nom={uz.get('title') or x.get('name')} | yil={x.get('year')}")
    want_slug = re.sub(r"[^a-z0-9]+", "-", (q or "").lower()).strip("-")
    it = next((x for x in items if (x.get("slug") or "") == want_slug), None)
    if it is None and want_slug:
        it = next((x for x in items if (x.get("slug") or "").endswith(want_slug)), None)
    if it is None:
        it = items[0]
        print(f"OGOHLANTIRISH: slug aniq mos emas ('{want_slug}'), olindi: {it.get('slug')}")
    slug = it.get("slug") or ""
    uz = it.get("uz", {}) or {}
    name = (uz.get("title") or slug).strip()
    print(f"anime: {name} | slug: {slug}")
    esc = name.replace("'", "''")
    d = bridge("sqlq", {"q": f"SELECT id,name FROM anime_db WHERE LOWER(name)=LOWER('{esc}') LIMIT 5"})
    same = d.get("rows") or []
    print("bir xil nomli anime:", json.dumps(same, ensure_ascii=False)[:400])
    if same:
        raise SystemExit("shu nomli anime allaqachon bor — bo'lim kerak bo'lsa `addbolim` ishlatiladi")
    word = max(re.findall(r"[A-Za-z]+", name) or [""], key=len)
    if len(word) >= 4:
        d = bridge("sqlq", {"q": f"SELECT id,name FROM anime_db WHERE name LIKE '%{word}%' LIMIT 5"})
        near = d.get("rows") or []
        print(f"o'xshash nomli anime ('{word}'):", json.dumps(near, ensure_ascii=False)[:400])
        if near:
            raise SystemExit("o'xshash nomli anime bor — tekshirib ko'ring (bo'lim kerak bo'lsa `addbolim`)")
    f = None
    turi = "Film"
    for path in (f"movies/{enc(slug)}", f"series/{enc(slug)}"):
        try:
            det = (anibla(path, jwt).get("data") or {})
        except SystemExit:
            det = {}
        if det:
            f = _detail_fields(det)
            turi = "TV" if path.startswith("series/") else "Film"
            print(path, "->", json.dumps({k: (v[:60] if isinstance(v, str) else v) for k, v in f.items()}, ensure_ascii=False)[:800])
            break
    if f is None:
        f = _detail_fields({"uz": uz, "thumbnail": it.get("thumbnail"), "year": it.get("year")})
    if year:
        f["yili"] = year
    if not f["nomi"]:
        f["nomi"] = name
    print("bo'lim turi:", turi)
    if dry:
        print("DRY: anime va bo'lim YARATILMADI (tekshiruv rejimi)")
        return
    try:
        pname = _vd_poster(f["thumb"], "anime")
    except (SystemExit, Exception) as x:
        print(f"poster olinmadi ({x}) — anime postersiz ochiladi")
        pname = ""
    tr_id = 0
    tr = "Anibla.uz"
    d = bridge("sqlq", {"q": "SELECT id,name FROM translator_db LIMIT 50"})
    for r in d.get("rows", []):
        if "anibla" in (r.get("name") or "").lower():
            tr_id = int(r["id"])
            tr = r["name"]
            break
    print("tarjimon:", tr, tr_id)
    d = bridge("anime", {"name": name, "photo_url": pname, "translator_id": tr_id})
    print("anime:", json.dumps(d, ensure_ascii=False)[:300])
    if not d.get("ok"):
        raise SystemExit("anime yaratilmadi")
    aid = int(d["anime_id"])
    d = bridge("season", {"anime_id": aid, "bolim_id": 1, "nomi": name, "photo_url": pname,
                          "yili": f["yili"], "turi": turi, "holati": f["holati"],
                          "janri": f["janrlar"], "tavsif": f["tavsif"], "yosh": f["yosh"],
                          "davlat": f["davlat"], "studio": f["studiya"],
                          "rejissyor": f["rejissyor"], "tarjimon": tr})
    print("season:", json.dumps(d, ensure_ascii=False)[:400])
    if not d.get("ok"):
        raise SystemExit("bo'lim yaratilmadi")
    sid = int(d["season_id"])
    d = bridge("sqlq", {"q": f"SELECT id,name,photo_url,translator_id FROM anime_db WHERE id={aid} LIMIT 1"})
    print("anime_db:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
    d = bridge("sqlq", {"q": f"SELECT anime_id,season_id,bolim_id,nomi,turi,yili,studio,davlat,janri,yosh,holati,LENGTH(tavsif) AS tavsif_len,photo_url,tarjimon FROM season_db WHERE anime_id={aid} AND season_id={sid} LIMIT 1"})
    print("TASDIQ:", json.dumps(d.get("rows"), ensure_ascii=False)[:1500])
    d = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id={aid} LIMIT 1"})
    print("qismlar soni:", json.dumps(d.get("rows"), ensure_ascii=False)[:200])
    d = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM anibla_jobs WHERE target LIKE '{aid}/%' LIMIT 1"})
    print("navbatda:", json.dumps(d.get("rows"), ensure_ascii=False)[:200])


def cmd_addbolim(jwt, q, target, flag=""):
    """Mavjud animega AniBla FILMini FAQAT bo'lim sifatida qo'shadi.

    UZ: `filmadd` dan farqi — film video manzili navbatga QO'YILMAYDI va
    qism yaratilmaydi; bazaga faqat bitta yangi `season_db` yozuvi (poster,
    nom, yil, janr, tavsif; turi manbaga qarab: serial=TV, film=Film) tushadi. Argumentlar: arg1 (AniBla
    qidiruv, masalan \"Naruto 3: Katta to'polon\"), arg2 (\"anime_id\" yoki
    \"anime_id/yil\"), arg3 (\"dry\" — faqat tekshiruv, baza tegmaydi).
    """
    parts = [p.strip() for p in (target or "").split("/")]
    if not parts or not parts[0].isdigit():
        raise SystemExit("arg2 'anime_id' yoki 'anime_id/yil' ko'rinishida kerak")
    aid = int(parts[0])
    yil = parts[1] if len(parts) > 1 else ""
    dry = (flag or "").strip().lower() == "dry"
    d = bridge("sqlq", {"q": f"SELECT id,name FROM anime_db WHERE id={aid} LIMIT 1"})
    rows = d.get("rows") or []
    if not rows:
        raise SystemExit(f"anime_id={aid} bazada yo'q")
    print("anime_db:", json.dumps(rows, ensure_ascii=False)[:300])
    d = bridge("sqlq", {"q": f"SELECT season_id,bolim_id,nomi,turi,yili FROM season_db WHERE anime_id={aid} ORDER BY bolim_id LIMIT 50"})
    have = d.get("rows") or []
    print("mavjud bo'limlar:", json.dumps(have, ensure_ascii=False)[:2000])
    nb = max([int(r.get("bolim_id") or 0) for r in have] or [0]) + 1
    print(f"yangi bo'lim: bolim_id={nb}")
    d = anibla(f"media/mobile?search={enc(q)}&limit=10&page=1")
    items = d.get("data", [])
    if isinstance(items, dict):
        items = items.get("rows", items.get("data", []))
    if not items:
        raise SystemExit(f"'{q}' topilmadi")
    for x in items[:8]:
        uz = x.get("uz") or {}
        print(f"  nomzod: slug={x.get('slug')} | nom={uz.get('title') or x.get('name')} | yil={x.get('year')}")
    want_slug = re.sub(r"[^a-z0-9]+", "-", (q or "").lower()).strip("-")
    it = next((x for x in items if (x.get("slug") or "") == want_slug), None)
    if it is None and want_slug:
        it = next((x for x in items if (x.get("slug") or "").endswith(want_slug)), None)
    if it is None:
        it = items[0]
        print(f"OGOHLANTIRISH: slug aniq mos emas ('{want_slug}'), olindi: {it.get('slug')}")
    slug = it.get("slug") or ""
    print("tanlandi:", slug)
    det, turi = {}, "Film"
    for path in (f"movies/{enc(slug)}", f"series/{enc(slug)}"):
        det = (anibla(path, jwt).get("data") or {})
        if det:
            turi = "TV" if path.startswith("series/") else "Film"
            print("manba:", path)
            break
    if not det:
        raise SystemExit("movies/series detail bo'sh")
    f = _detail_fields(det)
    if yil:
        f["yili"] = yil
    print("F:", json.dumps({k: (v[:70] if isinstance(v, str) else v) for k, v in f.items()}, ensure_ascii=False)[:800])
    if not f["nomi"]:
        raise SystemExit("nomi bo'sh")
    if any((r.get("nomi") or "").strip().lower() == f["nomi"].strip().lower() for r in have):
        raise SystemExit(f"«{f['nomi']}» nomli bo'lim allaqachon bor")
    print("bo'lim turi:", turi)
    if dry:
        print("DRY: bo'lim YARATILMADI (tekshiruv rejimi)")
        return
    try:
        sname = _vd_poster(f["thumb"], "season")
    except (SystemExit, Exception) as x:
        print(f"poster olinmadi ({x}) — bo'lim postersiz ochiladi")
        sname = ""
    tr = "Anibla.uz"
    d = bridge("sqlq", {"q": "SELECT id,name FROM translator_db LIMIT 50"})
    for r in d.get("rows", []):
        if "anibla" in (r.get("name") or "").lower():
            tr = r["name"]
            break
    print("tarjimon:", tr)
    d = bridge("season", {"anime_id": aid, "bolim_id": nb, "nomi": f["nomi"], "photo_url": sname,
                          "yili": f["yili"], "turi": turi, "holati": f["holati"],
                          "janri": f["janrlar"], "tavsif": f["tavsif"], "yosh": f["yosh"],
                          "davlat": f["davlat"], "studio": f["studiya"],
                          "rejissyor": f["rejissyor"], "tarjimon": tr})
    print("season:", json.dumps(d, ensure_ascii=False)[:400])
    if not d.get("ok"):
        raise SystemExit("bo'lim yaratilmadi")
    sid = int(d["season_id"])
    d = bridge("sqlq", {"q": f"SELECT anime_id,season_id,bolim_id,nomi,turi,yili,studio,davlat,janri,yosh,holati,LENGTH(tavsif) AS tavsif_len,photo_url,tarjimon FROM season_db WHERE anime_id={aid} AND season_id={sid} LIMIT 1"})
    print("TASDIQ:", json.dumps(d.get("rows"), ensure_ascii=False)[:1500])
    d = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id={aid} AND season_id={sid} LIMIT 1"})
    print("qismlar soni:", json.dumps(d.get("rows"), ensure_ascii=False)[:200])
    d = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM anibla_jobs WHERE target LIKE '{aid}/{sid}/%' LIMIT 1"})
    print("navbatda:", json.dumps(d.get("rows"), ensure_ascii=False)[:200])


def cmd_botuptest(_arg=""):
    """«Ilova uchun» yuklash zanjirini sinash: akkaunt -> kanal -> bot `file_id` -> `getFile`.

    UZ: kichik sinov fayli akkaunt (MTProto) bilan qismlar kanaliga yuklanadi,
    bot uni forward qilib `file_id` oladi, Bot API `getFile` bilan qaytarib
    olinadi va baytlar solishtiriladi; oxirida xabar o'chiriladi. Ishlab
    chiqarish oqimiga tegmaydi (navbatga hech narsa qo'yilmaydi).
    """
    import asyncio
    import hashlib
    import sqlite3
    import sys as _sys
    _sys.path.insert(0, "tool/anibla")
    import botparts
    from pyrogram import Client
    creds = botparts.creds(os.environ.get("ENCODE_TOKEN", ""))
    if not creds:
        raise SystemExit("botup.enc ochilmadi (ENCODE_TOKEN yo'q yoki kalit xato)")
    token, chat = creds
    tokens = [token] + botparts.extra_bots(os.environ.get("ENCODE_TOKEN", ""))
    print(f"qismlar kanali: {chat} | botlar: {len(tokens)}")
    api_id = 0
    try:
        c = sqlite3.connect("file:tool/agent/tg_session.session?mode=ro", uri=True)
        api_id = int(c.execute("SELECT api_id FROM sessions").fetchone()[0] or 0)
        c.close()
    except Exception:  # noqa: BLE001
        pass
    api_id = api_id or int(os.environ["TG_API_ID"])
    payload = os.urandom(1200 * 1024)
    src, dst = "/tmp/botuptest.bin", "/tmp/botuptest_back.bin"
    with open(src, "wb") as f:
        f.write(payload)

    async def run():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"],
                     workdir="tool/agent", no_updates=True)
        await app.start()
        try:
            n = 0
            async for _ in app.get_dialogs(limit=200):
                n += 1
            print(f"dialoglar: {n} (peer kesh isitildi)")
        except Exception as x:  # noqa: BLE001
            print(f"dialoglar xato: {x!r}")
        # Har bir bot alohida sinaladi: akkaunt yuklagan xabarni forward qilib o'z `file_id`sini
        # oladi va `getFile` bilan qaytarib o'qiydi (ishlab chiqarishdagi yo'lning aynan o'zi).
        bad = []
        for bi, tok in enumerate(tokens):
            m = await app.send_document(chat, src, caption=f"aru botuptest {bi + 1}", file_name="botuptest.bin",
                                        force_document=True, disable_notification=True)
            mid = int(m.id)
            try:
                fid = await asyncio.to_thread(botparts.forward_fid, tok, int(chat), mid)
                size = await asyncio.to_thread(botparts.get_file, tok, fid, dst)
                with open(dst, "rb") as f:
                    back = f.read()
                same = hashlib.sha256(back).hexdigest() == hashlib.sha256(payload).hexdigest()
                print(f"{bi + 1}-bot: msg={mid} fid={fid[:24]}... getFile={size} bayt mos={same}")
                if not same:
                    bad.append(bi + 1)
            finally:
                try:
                    await app.delete_messages(chat, mid)
                except Exception as x:  # noqa: BLE001
                    print(f"   {bi + 1}-bot: o'chirish xato: {x!r}")
        if bad:
            raise SystemExit(f"BAYT-BAYT MOS EMAS: {bad}")

    asyncio.run(run())


def cmd_animeupd(aid, fields):
    # Anime yozuvini tahrirlash: fields — JSON (masalan '{"janri":"","tavsif":""}').
    d = bridge("anime_upd", {"anime_id": int(aid), **json.loads(fields)})
    print(json.dumps(d, ensure_ascii=False)[:300])


def cmd_wfoff(repo, wf):
    # Ikkinchi akkaunt (GH2) tokenni ishlatib Actions workflow'ini o'chiradi.
    tok = os.environ.get("GH2", "")
    if not tok:
        raise SystemExit("GH2 token yo'q")
    h = {"Authorization": f"Bearer {tok}", "Accept": "application/vnd.github+json"}
    c, t = http(f"https://api.github.com/repos/{repo}/actions/workflows/{wf}/disable", "PUT", None, h)
    print("disable -> HTTP", c, t[:200])
    c, t = http(f"https://api.github.com/repos/{repo}/actions/workflows/{wf}", headers=h)
    print("holat:", json.loads(t).get("state"))


def cmd_reposter(aid):
    # Eski kanal o'chirilgach poster qayta yuklanadi: AniBla qidiruvi (anime nomi)
    # -> vdsmall (yangi kanal) -> anime_db va season_db photo_url yangilanadi.
    aid = int(aid)
    d = bridge("sqlq", {"q": f"SELECT name,photo_url FROM anime_db WHERE id={aid} LIMIT 1"})
    rows = d.get("rows", [])
    if not rows:
        raise SystemExit("anime topilmadi")
    name = (rows[0].get("name") or "").strip()
    print("anime:", name)
    d = anibla(f"media/mobile?search={enc(name)}&limit=10&page=1")
    items = d.get("data", [])
    if isinstance(items, dict):
        items = items.get("rows", items.get("data", []))
    thumb = ""
    for it in items:
        t = (it.get("thumbnail") or "").strip()
        if t:
            thumb = t
            break
    if not thumb:
        raise SystemExit("AniBla'da poster topilmadi")
    pname = _vd_poster(thumb, "anime")
    for q in [f"UPDATE anime_db SET photo_url='{pname}' WHERE id={aid}",
              f"UPDATE season_db SET photo_url='{pname}' WHERE anime_id={aid}"]:
        print("UPD:", json.dumps(bridge("sqlq", {"q": q}), ensure_ascii=False)[:200])
    d = bridge("sqlq", {"q": f"SELECT id,name,photo_url FROM anime_db WHERE id={aid} LIMIT 1"})
    print("anime_db:", json.dumps(d.get("rows"), ensure_ascii=False)[:300])
    d = bridge("sqlq", {"q": f"SELECT anime_id,season_id,nomi,photo_url FROM season_db WHERE anime_id={aid} LIMIT 3"})
    print("season_db:", json.dumps(d.get("rows"), ensure_ascii=False)[:500])


def cmd_imgprobe(name):
    # Ilova brauzeri qiladigan aniq so'rovlar: vd imginfo + vd img baytlari,
    # ikkala domenda (worker va pages). Rasm ko'rinmasa qaysi bo'g'in uzilgani aniq bo'ladi.
    name = name.strip()
    for base in (API_BASE.rstrip("/"), "https://uz.arumediatv.com"):
        print(f"== {base}")
        try:
            c, t = http(f"{base}/api/vd/imginfo", "POST", {"names": [name]})
            print("imginfo:", c, t[:400])
        except Exception as e:
            print("imginfo XATO:", e)
        try:
            req = urllib.request.Request(f"{base}/api/vd/img/{enc(name)}",
                                         headers={"User-Agent": "Mozilla/5.0"})
            with urllib.request.urlopen(req, timeout=60) as r:
                b = r.read()
                print(f"img: HTTP {r.status}, {len(b)} bayt, boshi={b[:8].hex()}")
        except urllib.error.HTTPError as e:
            print(f"img XATO: HTTP {e.code}", e.read()[:200])
        except Exception as e:
            print("img XATO:", e)


def cmd_sessprobe(name):
    # Haqiqiy sessiya bilan ilova so'rovlarini aynan takrorlaydi:
    # telegram/start -> foydalanuvchi sessiyasi bilan botga /start <token> ->
    # status (session) -> /api/anime, /api/vd/imginfo, /api/vd/img/<nom>
    # (worker va pages domeni). Qaysi bo'g'in uzilgani aniq ko'rinadi.
    import asyncio
    import sqlite3
    name = name.strip()
    base = API_BASE.rstrip("/")
    c, t = http(f"{base}/api/auth/telegram/start", "POST",
                {"device": "agent-probe", "platform": "web", "app_version": "probe"})
    st = json.loads(t)
    tok, bot = st.get("token", ""), st.get("bot", "")
    print("start:", c, "bot:", bot)
    if not tok or not bot:
        print(json.dumps(st)[:400])
        return
    from pyrogram import Client
    sess = "tool/agent/tg_session"
    api_id = 0
    try:
        cc = sqlite3.connect(f"file:{sess}.session?mode=ro", uri=True)
        api_id = int(cc.execute("SELECT api_id FROM sessions").fetchone()[0] or 0)
    except Exception:
        pass
    api_id = api_id or int(os.environ["TG_API_ID"])

    async def send_start():
        async with Client(sess, api_id=api_id, api_hash=os.environ["TG_API_HASH"]) as app:
            await app.send_message(bot, f"/start {tok}")

    asyncio.get_event_loop().run_until_complete(send_start())
    print("/start yuborildi, status kutilmoqda...")
    sess_tok = ""
    for _ in range(15):
        time.sleep(4)
        c, t = http(f"{base}/api/auth/telegram/status?token={enc(tok)}")
        d = json.loads(t)
        print("status:", d.get("status"))
        if d.get("status") == "ok":
            sess_tok = d.get("session", "")
            break
        if d.get("status") in ("expired", "banned"):
            break
    if not sess_tok:
        raise SystemExit("sessiya olinmadi")
    print(f"session: OK ({len(sess_tok)} belgi)")
    H = {"Authorization": "Bearer " + sess_tok}
    for b2 in (base, "https://arumediatv.pages.dev"):
        print(f"== {b2}")
        try:
            c, t = http(f"{b2}/api/anime", headers=H)
            rows = json.loads(t)
            items = rows if isinstance(rows, list) else rows.get("animes") or rows.get("data") or []
            print("anime:", c, json.dumps([{"id": a.get("id"), "photo_url": a.get("photo_url")} for a in items][:6], ensure_ascii=False)[:700])
        except Exception as e:
            print("anime XATO:", repr(e)[:200])
        try:
            c, t = http(f"{b2}/api/vd/imginfo", "POST", {"names": [name]}, H)
            print("imginfo:", c, t[:400])
        except Exception as e:
            print("imginfo XATO:", repr(e)[:200])
        try:
            req = urllib.request.Request(f"{b2}/api/vd/img/{enc(name)}", headers={**H, "User-Agent": "Mozilla/5.0"})
            with urllib.request.urlopen(req, timeout=60) as r:
                bb = r.read()
                print(f"img: HTTP {r.status}, {len(bb)} bayt, boshi={bb[:8].hex()}")
        except urllib.error.HTTPError as e:
            print(f"img XATO: HTTP {e.code}", e.read()[:200])
        except Exception as e:
            print("img XATO:", repr(e)[:200])


def cmd_tmaprobe(name):
    # WEB ILOVA (TMA) zanjirini aynan takrorlaydi (`web/src/js/vd/images.ts` +
    # `store.ts` + `tg/ctr.ts` dagi ketma-ketlik):
    #
    #   1. main_bot tokenidan initData imzolash (HMAC-SHA256, "WebAppData").
    #   2. POST /api/tma/auth {init_data, session:true} -> X-Tma tokeni.
    #   3. GET /api/anime (X-Tma) -> ro'yxatdagi photo_url'lar.
    #   4. POST /api/vd/imginfo {names:[nom]} -> {size, key(hex), state}.
    #   5. GET /api/vd/img/<nom> (X-Tma) -> AES-128-CTR baytlari, deshifrlash,
    #      magic bytes (JPEG/PNG/WebP) tekshiriladi.
    #   6. vd'dan chiqmasa — ilova o'zini qilganidek /api/image/<nom>?tma=
    #      (oddiy fallback) chaqiriladi.
    #
    # Qaysi bo'g'in uzilsa — o'sha qadamda aniq ko'rinadi.
    import hashlib
    import hmac
    import subprocess
    name = (name or "").strip()
    base = API_BASE.rstrip("/")

    bot = ""
    if os.path.exists("tool/bot/main_bot.enc") and os.environ.get("ENCODE_TOKEN"):
        env2 = {**os.environ, "K": os.environ["ENCODE_TOKEN"].strip()}
        r = subprocess.run(
            ["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
             "-pass", "env:K", "-in", "tool/bot/main_bot.enc"],
            capture_output=True, env=env2)
        if r.returncode == 0:
            bot = r.stdout.decode(errors="replace").strip()
    if not bot:
        raise SystemExit("bot tokeni ochilmadi (tool/bot/main_bot.enc + ENCODE_TOKEN)")

    uid = 6805215964  # asosiy admin (worker/src/lib.rs ADMIN_TELEGRAM_ID)
    udata = json.dumps({"id": uid, "first_name": "ARUprobe", "username": "aruprobe"},
                       separators=(",", ":"), ensure_ascii=False)
    auth_date = str(int(time.time()))
    secret = hmac.new(b"WebAppData", bot.encode(), hashlib.sha256).digest()
    dcs = f"auth_date={auth_date}\nuser={udata}"
    hsh = hmac.new(secret, dcs.encode(), hashlib.sha256).hexdigest()
    init = ("auth_date=" + urllib.parse.quote(auth_date, safe="")
            + "&user=" + urllib.parse.quote(udata, safe="")
            + "&hash=" + hsh)

    c, t = http(f"{base}/api/tma/auth", "POST", {"init_data": init, "session": True})
    print("tma/auth:", c, t[:200] if isinstance(t, str) else t[:200].decode(errors="replace"))
    try:
        tk = json.loads(t).get("token", "")
    except Exception:
        return
    if not tk:
        print("XATO: tma tokeni yo'q")
        return
    H = {"X-Tma": tk}

    # 1) Anime ro'yxati — photo_url'lar qanday ko'rinishda?
    try:
        c, t = http(f"{base}/api/anime", headers=H)
        rows = json.loads(t)
        items = rows if isinstance(rows, list) else rows.get("animes") or rows.get("data") or []
        print(f"anime: HTTP {c}, {len(items)} ta")
        for a in items[:6]:
            print(f"  - {a.get('name', a.get('nomi', '?'))[:40]} | photo_url={a.get('photo_url', a.get('poster', ''))}")
        if not name:
            # arg1 bo'sh — Laputa posteri o'z-o'zidan olinadi
            for a in items:
                nm = a.get("name", a.get("nomi", ""))
                if "aputa" in nm:
                    name = (a.get("photo_url", a.get("poster", "")) or "").split("/")[-1].split("?")[0]
                    name = urllib.parse.unquote(name)
                    break
    except Exception as e:
        print("anime XATO:", repr(e)[:200])
    if not name:
        raise SystemExit("poster nomi topilmadi (arg1 ga nom bering)")
    print("PROBE nomi:", repr(name))

    def magic(b):
        if b[:3] == b"\xff\xd8\xff": return "JPEG OK"
        if b[:8] == b"\x89PNG\r\n\x1a\n": return "PNG OK"
        if b[:4] == b"RIFF" and b[8:12] == b"WEBP": return "WEBP OK"
        return f"TANIB OLINMADI: {b[:12].hex()}"

    # 2) imginfo
    try:
        c, t = http(f"{base}/api/vd/imginfo", "POST", {"names": [name]}, H)
        d = json.loads(t)
        f = (d.get("files") or {}).get(name)
        print("imginfo:", json.dumps(f, ensure_ascii=False)[:300])
    except Exception as e:
        print("imginfo XATO:", repr(e)[:200])
        f = None

    # 3) img baytlari + deshifrlash (ilovadagi AES-128-CTR, counter=0)
    ok = False
    if f and f.get("key"):
        try:
            req = urllib.request.Request(f"{base}/api/vd/img/{enc(name)}", headers={**H, "User-Agent": "Mozilla/5.0"})
            with urllib.request.urlopen(req, timeout=90) as r:
                eb = r.read()
            print(f"img: HTTP 200, {len(eb)} bayt (size={f.get('size')})")
            if f.get("size") and len(eb) != int(f["size"]):
                print(f"  XATO: o'lcham mos emas ({len(eb)} != {f['size']})")
            # Kalit uzunligi bo'yicha shifr: 32 hex = AES-128, 64 hex = AES-256
            # (brauzerdagi ctr.ts: crypto.subtle AES-CTR, kalit o'zi uzunligini aniqlaydi).
            kh = f.get("key", "")
            cipher = "-aes-256-ctr" if len(kh) == 64 else "-aes-128-ctr"
            r2 = subprocess.run(
                ["openssl", "enc", "-d", cipher, "-K", kh, "-iv", "0"],
                input=eb, capture_output=True)
            if r2.returncode == 0:
                print("  deshifrlash:", magic(r2.stdout))
                ok = r2.stdout[:3] == b"\xff\xd8\xff" or r2.stdout[:4] == b"\x89PNG\r\n\x1a\n"
            else:
                print("  deshifrlash XATO:", r2.stderr.decode(errors="replace")[:200])
        except urllib.error.HTTPError as e:
            print(f"img XATO: HTTP {e.code}", e.read()[:200])
        except Exception as e:
            print("img XATO:", repr(e)[:200])
    else:
        print("  vd tizimida fayl YO'Q (imginfo bo'sh/null) — ilova fallback'ga o'tadi")

    # 4) Fallback: /api/image/<nom>?tma= (oddiy bayt)
    for b2 in (base, "https://uz.arumediatv.com"):
        try:
            req = urllib.request.Request(f"{b2}/api/image/{enc(name)}?tma={tk}", headers={"User-Agent": "Mozilla/5.0"})
            with urllib.request.urlopen(req, timeout=90) as r:
                bb = r.read()
            print(f"fallback {b2}: HTTP 200, {len(bb)} bayt —", magic(bb))
        except urllib.error.HTTPError as e:
            print(f"fallback {b2} XATO: HTTP {e.code}", e.read()[:150])
        except Exception as e:
            print(f"fallback {b2} XATO:", repr(e)[:150])

    print("XULOSA:", "vd zanjiri ISHLAYDI" if ok else "vd zanjiri UZILDI — yuqoridagi qadamlardan birida")


def cmd_qeps(jwt, target, slug):
    """AniBla'dan aniq qism(lar)ni qayta navbatga qo'yadi: "aid/sid/n1,n2" + slug."""
    parts = (target or "").split("/")
    aid, sid = int(parts[0]), int(parts[1])
    nums = [int(x) for x in parts[2].replace(",", " ").split()] if len(parts) > 2 else []
    ss = anibla(f"seasons/{enc(slug)}")
    seasons = ss.get("data", [])
    if isinstance(seasons, dict):
        seasons = seasons.get("rows", [])
    num_map = {}
    for so in seasons or []:
        sl = so.get("slug")
        eps = anibla(f"episodes/{enc(slug)}/{enc(sl)}?view=compact")
        epr = eps.get("data", [])
        if isinstance(epr, dict):
            epr = epr.get("rows", [])
        for e in epr:
            n = e.get("number") or e.get("episode_number")
            if n is None:
                continue
            n = int(n)
            if n not in num_map:
                num_map[n] = (sl, e.get("slug"))
    print(f"AniBla'da {len(num_map)} qism topildi")
    ok = 0
    for n in nums:
        if n not in num_map:
            print(f"#{n}: AniBla'da yo'q")
            continue
        sl, es = num_map[n]
        ep = anibla(f"episodes/{enc(slug)}/{enc(sl)}/{enc(es)}", jwt)
        master = _master((ep.get("data") or {}).get("video", ""))
        if not master:
            print(f"#{n}: video manzili yo'q")
            continue
        d = bridge("queue", {"target": f"{aid}/{sid}/{n}", "url": master})
        print(f"#{n}: {json.dumps(d, ensure_ascii=False)[:160]}")
        if d.get("ok"):
            ok += 1
    print(f"TAYYOR: {ok}/{len(nums)} qism qayta navbatga qo'yildi")


WIPE_TABLES = ["comment_likes", "comments_db", "favorites_db", "ratings_db", "watch_history_db",
               "frames_q", "encode_q", "encode_jobs", "epizod_db", "season_janr", "season_voice",
               "season_db", "anime_db", "anibla_jobs",
               "origin_src", "bot_parts", "tg_files", "r2_files", "vd_queue"]


def cmd_wipaanime(_dummy=""):
    """Barcha animelarni `delanime` bilan tozalash (qism, bo'lim, sevimli, baho, tarix, navbat)."""
    d = bridge("sqlq", {"q": "SELECT id, name FROM anime_db ORDER BY id LIMIT 100"})
    rows = d.get("rows") or []
    print("animelar:", json.dumps(rows, ensure_ascii=False)[:400])
    for r in rows:
        aid = int(r["id"])
        res = bridge("delanime", {"anime_id": aid})
        print(f"  delanime {aid} ({r.get('name')}): {json.dumps(res, ensure_ascii=False)[:120]}")
    print("== keyin ==")
    for t in WIPE_TABLES:
        dq = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM {t} LIMIT 1"})
        print(f"  {t}: {(dq.get('rows') or [{}])[0].get('n')}")


def cmd_wipeall(_dummy=""):
    """Baza: anime/bo'lim/qism/sevimli/baho/tarix + navbatlar, keyin fayl xaritalari."""
    print("== 1) wipe dbonly ==")
    last = None
    for i in range(60):
        d = bridge("wipe", {"confirm": "WIPE", "dbonly": True})
        s = json.dumps(d, ensure_ascii=False)[:200]
        ph = d.get("phase", "")
        print(f"  [{i + 1}] {s}")
        if ph == "done":
            break
        if s == last:
            print("  o'zgarish yo'q — to'xtadi")
            break
        last = s
        time.sleep(1)
    print("== 2) mapwipe ==")
    d = bridge("mapwipe", {"confirm": "WIPE"})
    print("  ", json.dumps(d, ensure_ascii=False)[:400])
    print("== 2b) wipe files (Telegramda fayli bor hamma yozuv: profil rasmi, support chat, to'plamlar) ==")
    d = bridge("wipe", {"confirm": "WIPE", "files": True})
    print("  ", json.dumps(d, ensure_ascii=False)[:600])
    print("== 3) keyin ==")
    for t in WIPE_TABLES:
        dq = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM {t} LIMIT 1"})
        print(f"  {t}: {(dq.get('rows') or [{}])[0].get('n')}")


def cmd_wipeanime(_dummy=""):
    """Animega tegishli BARCHA jadvallarni tozalash (fayl xaritalari tegilmaydi)."""
    print("== OLDIN ==")
    for t in WIPE_TABLES:
        d = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM {t} LIMIT 1"})
        print(f"  {t}: {(d.get('rows') or [{}])[0].get('n')}")
    print("== O'CHIRISH ==")
    for t in WIPE_TABLES:
        r = bridge("sqlq", {"q": f"DELETE FROM {t}"})
        print(f"  DELETE {t}: {json.dumps(r, ensure_ascii=False)[:120]}")
    print("== KEYIN ==")
    for t in WIPE_TABLES:
        d = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM {t} LIMIT 1"})
        print(f"  {t}: {(d.get('rows') or [{}])[0].get('n')}")


def cmd_g2all(repo):
    """Ikkinchi akkaunt repo'sidagi BARCHA workflow runlari (nomidan qat'i nazar)."""
    tok = os.environ.get("GH2", "")
    if not tok:
        raise SystemExit("GH2 token yo'q")
    repo = repo or os.environ.get("GH2_REPO", "aniraxuzuser/avtoencode")
    h = {"Authorization": f"Bearer {tok}", "Accept": "application/vnd.github+json",
         "User-Agent": "aru-agent"}
    c, t = http(f"https://api.github.com/repos/{repo}/actions/runs?per_page=12", headers=h)
    print(f"{repo} runlari -> HTTP {c}")
    try:
        d = json.loads(t)
    except Exception:  # noqa: BLE001
        print(str(t)[:300])
        return
    for r in (d.get("workflow_runs") or [])[:12]:
        print(f"  {r.get('name')} | {r.get('status')}/{r.get('conclusion')} | {r.get('created_at')}")
    c2, t2 = http(f"https://api.github.com/repos/{repo}/actions/workflows", headers=h)
    try:
        for w in (json.loads(t2).get("workflows") or []):
            print(f"  WF: {w.get('name')} ({w.get('path')}) {w.get('state')}")
    except Exception:  # noqa: BLE001
        print("  workflows:", str(t2)[:200])


def cmd_g2dispatch(repo, wf):
    """Ikkinchi akkaunt (GH2) repo'sida workflow'ni QO'LDA ishga tushirish."""
    tok = os.environ.get("GH2", "")
    if not tok:
        raise SystemExit("GH2 token yo'q")
    repo = repo or os.environ.get("GH2_REPO", "aniraxuzuser/avtoencode")
    wf = wf or "encode.yml"
    h = {"Authorization": f"Bearer {tok}", "Accept": "application/vnd.github+json",
         "User-Agent": "aru-agent", "X-GitHub-Api-Version": "2022-11-28"}
    c, t = http(f"https://api.github.com/repos/{repo}/actions/workflows/{wf}/dispatches",
                "POST", {"ref": "main"}, h)
    print(f"dispatch {repo}/{wf} -> HTTP {c} {str(t)[:200]}")
    c2, t2 = http(f"https://api.github.com/repos/{repo}/actions/workflows/{wf}/runs?per_page=3",
                  headers=h)
    try:
        for r in (json.loads(t2).get("workflow_runs") or [])[:3]:
            print(f"  {r.get('id')} {r.get('status')}/{r.get('conclusion')} {r.get('created_at')}")
    except Exception:  # noqa: BLE001
        print("  runlar:", str(t2)[:200])


def cmd_g2runs(repo, wf):
    """Ikkinchi akkaunt (GH2) repo'sidagi workflow runlari holati."""
    tok = os.environ.get("GH2", "")
    if not tok:
        raise SystemExit("GH2 token yo'q")
    repo = repo or os.environ.get("GH2_REPO", "aniraxuzuser/avtoencode")
    wf = wf or "encode.yml"
    h = {"Authorization": f"Bearer {tok}", "Accept": "application/vnd.github+json",
         "User-Agent": "aru-agent"}
    c, t = http(f"https://api.github.com/repos/{repo}/actions/workflows/{wf}/runs?per_page=5",
                headers=h)
    print(f"{repo}/{wf} -> HTTP {c}")
    try:
        d = json.loads(t)
    except Exception:  # noqa: BLE001
        print(t[:300])
        return
    for r in (d.get("workflow_runs") or [])[:5]:
        print(f"  {r.get('id')} {r.get('status')}/{r.get('conclusion')} {r.get('created_at')} {str(r.get('display_title'))[:60]}")
    if not (d.get("workflow_runs") or []):
        print("  runlar yo'q / javob:", json.dumps(d, ensure_ascii=False)[:300])


def cmd_first(jwt, spec, slug):
    """Bitta qismni yuklash VA kodlash navbatining ENG BOSHIGA qo'yadi (7/1/110)."""
    a, s, n = (int(x) for x in spec.split("/")[:3])
    target = f"{a}/{s}/{n}"
    now = int(time.time() * 1000)
    print(f"== birinchi o'ringa: {target}")
    d = bridge("sqlq", {"q": f"SELECT id,state,queued_at FROM anibla_jobs WHERE target='{target}' LIMIT 5"})
    rows = d.get("rows") or []
    print("yuklash qatorlari:", json.dumps(rows, ensure_ascii=False)[:300])
    if not any(r.get("state") in ("queued", "running") for r in rows):
        # Asl video allaqachon mavjud bo'lsa QAYTA YUKLAMAYMIZ: yangi yuklama qismni almashtirib,
        # tayyor sifatlarini o'chirib yuboradi (encbot_register almashtirish yo'li).
        dh = bridge("sqlq", {"q": f"SELECT j.origin FROM encode_jobs j JOIN epizod_db e "
                                 f"ON e.anime_id=j.anime_id AND e.season_id=j.season_id AND e.epizod_id=j.epizod_id "
                                 f"WHERE j.anime_id={a} AND j.season_id={s} AND e.epizod_number={n} "
                                 f"AND COALESCE(j.origin,'')<>'' LIMIT 1"})
        if (dh.get("rows") or []):
            print("asl video mavjud — qayta yuklamasdan faqat navbat boshiga ko'chiramiz")
        elif slug:
            print("navbatda YO'Q — AniBla'dan qo'shiladi")
            cmd_qeps(jwt, spec, slug)
        else:
            print("slug berilmadi (arg2) — qo'sha olmadim")
    dm = bridge("sqlq", {"q": "SELECT MIN(queued_at) AS m FROM anibla_jobs WHERE state='queued' LIMIT 1"})
    m = int((dm.get("rows") or [{}])[0].get("m") or 0)
    first = (m if m > 0 else now) - 60000
    d1 = bridge("sqlq", {"q": f"UPDATE anibla_jobs SET queued_at={first}, state='queued', lease_until=0, runner='' "
                               f"WHERE target='{target}' AND state<>'running'"})
    print("yuklash -> birinchi:", json.dumps(d1, ensure_ascii=False)[:200])
    de = bridge("sqlq", {"q": f"SELECT epizod_id FROM epizod_db WHERE anime_id={a} AND season_id={s} "
                               f"AND epizod_number={n} LIMIT 3"})
    eids = [int(r["epizod_id"]) for r in (de.get("rows") or []) if r.get("epizod_id")]
    print("epizod_id:", eids)
    dem = bridge("sqlq", {"q": "SELECT MIN(queued_at) AS m FROM encode_jobs WHERE state='queued' LIMIT 1"})
    em = int((dem.get("rows") or [{}])[0].get("m") or 0)
    efirst = (em if em > 0 else now) - 60000
    print("encode navbatining eng kichigi:", em, "-> yangi:", efirst)
    for eid in eids:
        dq = bridge("sqlq", {"q": f"SELECT queued_at,state,done FROM encode_jobs WHERE anime_id={a} "
                                   f"AND season_id={s} AND epizod_id={eid} LIMIT 2"})
        print("encode qatori:", json.dumps(dq.get("rows"), ensure_ascii=False)[:200])
        d2 = bridge("sqlq", {"q": f"UPDATE encode_jobs SET queued_at={efirst}, state='queued', runner='', lease_until=0 "
                                   f"WHERE anime_id={a} AND season_id={s} AND epizod_id={eid}"})
        print("encode -> birinchi:", json.dumps(d2, ensure_ascii=False)[:200])
    for q in ("SELECT target,queued_at FROM anibla_jobs WHERE state='queued' "
              "ORDER BY (target IS NULL OR target='') DESC, queued_at ASC LIMIT 3",
              "SELECT anime_id,season_id,epizod_id,queued_at FROM encode_jobs "
              "WHERE state='queued' ORDER BY queued_at ASC LIMIT 3"):
        dd = bridge("sqlq", {"q": q})
        print("navbat boshi:", json.dumps(dd.get("rows"), ensure_ascii=False)[:300])
    print("navbat boshiga qo'yildi")


def cmd_wipeseason(aid, sid):
    """Bitta bo'limni TO'LIQ tozalash: navbat -> baza qatorlari -> kanal fayllari.

    Faqat berilgan anime/bo'limga tegadi (boshqa anime, kanal xabarlari — tegilmaydi).
    """
    aid, sid = int(aid), int(sid)
    pr = f"{aid}/{sid}"
    print(f"== tozalash: anime={aid} season={sid}")
    d = bridge("unqueue", {"like": pr + "/%"})
    print("unqueue:", json.dumps(d, ensure_ascii=False)[:300])
    for i in range(60):
        dj = bridge("jobs", {"like": pr + "/%", "limit": 50})
        rows = dj.get("rows", [])
        if not rows:
            print("navbat bo'sh")
            break
        print(f"navbatda {len(rows)} ish — 20s kutamiz ({i + 1})")
        time.sleep(20)
    total = 0
    for i in range(500):
        d = bridge("purge_run", {"anime": aid, "season": sid, "from": 1, "to": 9999, "limit": 20})
        n = int(d.get("deleted", 0) or 0)
        total += n
        if n == 0:
            break
        if (i + 1) % 5 == 0:
            print(f"  ... {total} qism o'chirildi")
        time.sleep(1)
    print("purge jami o'chirildi:", total)
    dq = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id={aid} AND season_id={sid} LIMIT 1"})
    print("qolgan qism qatorlari:", json.dumps(dq.get("rows"), ensure_ascii=False)[:200])
    dj = bridge("jobs", {"like": pr + "/%", "limit": 50})
    print("qolgan ishlar:", len(dj.get("rows", [])))


def cmd_prior(targets):
    """Qism(lar)ni KODLASH navbatining boshiga qo'yadi: "a/s/e" yoki bir nechtasi
    (vergul/bosish joy bilan: "7/1/124,5/1/551"). Har biri uchun worker /api/encode/prioritize
    chaqiriladi — queued_at eng kichikidan ham kichik qilinadi, SHUNING UCHUN oxirgi chaqiruv
    eng oldinga tushadi: ro'yxatni TESKARI tartibda bering."""
    items = [t.strip() for t in (targets or "").replace(",", " ").split() if t.strip()]
    if not items:
        raise SystemExit("format: a/s/e yoki a/s/e,a/s/e (masalan 7/1/124,5/1/551)")
    for it in items:
        parts = it.split("/")
        if len(parts) != 3 or not all(p.strip().isdigit() for p in parts):
            print(f"o'tkazib yuborildi (format xato): {it}")
            continue
        c, t = http(f"{API_BASE.rstrip('/')}/api/encode/prioritize", "POST",
                    {"a": int(parts[0]), "s": int(parts[1]), "e": int(parts[2])},
                    {"X-Encode-Token": ET})
        m = t if isinstance(t, str) else t.decode(errors="replace")
        print(f"prioritize {it}: HTTP {c} {m[:300]}")


def cmd_requeue(jid):
    # Navbatdan QAYTA ishga qo'yish (panel botdagi `zr:<id>` bilan bir xil):
    # holatini ko'radi -> state='error' bo'lsa queued qiladi -> runner kick.
    jid = str(jid).strip()
    if not jid.isdigit():
        raise SystemExit("ish raqami kerak (masalan: requeue 238)")
    d = bridge("sqlq", {"q": f"SELECT id,state,attempts,substr(error,1,120) AS err FROM anibla_jobs WHERE id={jid} LIMIT 1"})
    rows = d.get("rows") or d.get("result", {}).get("rows") or []
    print("holat:", json.dumps(rows, ensure_ascii=False)[:300])
    st = rows[0]["state"] if rows else ""
    if st == "running":
        raise SystemExit("ish hozir yuklanmoqda — tegilmadi")
    if not rows:
        raise SystemExit(f"#{jid} topilmadi")
    d2 = bridge("sqlq", {"q": f"UPDATE anibla_jobs SET state='queued', attempts=0, error='', runner='', lease_until=0 WHERE id={jid} AND state<>'running' RETURNING id,state"})
    print("yangilash:", json.dumps(d2, ensure_ascii=False)[:200])
    # Runner'ni uyg'otish (deploy-worker'dagi kick bilan bir xil)
    try:
        c, t = http(f"{API_BASE.rstrip('/')}/api/anibla/kick", "POST", {}, {"X-Encode-Token": ET})
        m = t if isinstance(t, str) else t.decode(errors='replace')
        try: msg = json.loads(m).get('msg', '')
        except Exception: msg = m[:300]
        print(f"kick: HTTP {c} {msg}")
        try:
            lt = json.loads(m).get('log_tail') or ''
            if lt: print("LOG_TAIL:", lt[-1200:])
        except Exception: pass
    except Exception as e:
        print("kick XATO:", repr(e)[:200])


def cmd_sql(q):
    d = bridge("sqlq", {"q": q})
    print(json.dumps(d, ensure_ascii=False)[:4000])


def cmd_search(q):
    """AniBla qidiruvi — HECH NARSA qo'shmaydi, faqat nomzodlarni ko'rsatadi."""
    for cand in [x.strip() for x in (q or "").split("|") if x.strip()]:
        d = anibla(f"media/mobile?search={enc(cand)}&limit=15&page=1")
        got = d.get("data", [])
        if isinstance(got, dict):
            got = got.get("rows", got.get("data", []))
        print(f"== qidiruv '{cand}': {len(got)} natija")
        for x in got:
            uz = x.get("uz") or {}
            nm = uz.get("title") or x.get("name") or x.get("title") or "?"
            yr = x.get("year") or (x.get("date") or "")[:4] or "?"
            kind = x.get("kind") or x.get("type") or "?"
            print(f"  slug={x.get('slug')} | nom={nm} | yil={yr} | tur={kind} | id={x.get('id')}")


def cmd_sqlall(raw):
    # So'rovlalar ro'yxati (JSON massiv) — ketma-ket bajariladi; har biri alohida sqlq (sqlq ';' ni rad etadi).
    # sqlq LIMIT talab qiladi: LIMIT bo'lmasa avtomatik qo'shiladi (HTTP 400 bo'lmasin).
    for i, q in enumerate(json.loads(raw)):
        q = q.strip().rstrip(";")
        # UZ: LIMIT faqat SELECT uchun majburiy (sqlq talabi); UPDATE'ga LIMIT
        # qo'shilsa SQLite "near LIMIT: syntax error" beradi.
        if q.lower().startswith("select") and "limit" not in q.lower():
            q += " LIMIT 100"
        d = bridge("sqlq", {"q": q})
        print(f"[{i}] {json.dumps(d, ensure_ascii=False)[:8000]}")


def cmd_fixanime(aid):
    # Anime 13: tarjimon + poster tashxisi va tuzatish.
    aid = int(aid)
    for q in [f"SELECT id,name,photo_url,translator_id,davlat,janri FROM anime_db WHERE id={aid} LIMIT 1",
              f"SELECT season_id,bolim_id,photo_url,nomi,yili,turi FROM season_db WHERE anime_id={aid} LIMIT 10",
              "SELECT id,name FROM translator_db LIMIT 20"]:
        print("Q:", json.dumps(bridge("sqlq", {"q": q}), ensure_ascii=False)[:1500])
    # poster URL holati
    d = bridge("sqlq", {"q": f"SELECT photo_url FROM anime_db WHERE id={aid} LIMIT 1"})
    rows = d.get("rows", [])
    if rows:
        pu = (rows[0].get("photo_url") or "").strip()
        if pu:
            try:
                c, t = http(pu)
                print(f"POSTER {pu[:80]} -> HTTP {c} ({len(t)} bayt)")
            except urllib.error.HTTPError as e:
                print(f"POSTER {pu[:80]} -> HTTP {e.code} (XATO)")


def cmd_posterfix(aid, tr):
    # Poster tashqi URL'dan yuklab olinib ilova omboriga (vd — shifrlangan
    # hujjat Telegram kanalida, boshqa barcha rasmlar kabi) yuklanadi,
    # photo_url bare nomga almashtiriladi; tarjimon bo'sh bo'lsa to'ldiriladi.
    import base64
    aid = int(aid)
    tr = int(tr or 0)
    d = bridge("sqlq", {"q": f"SELECT name,photo_url FROM anime_db WHERE id={aid} LIMIT 1"})
    rows = d.get("rows", [])
    if not rows:
        raise SystemExit("anime topilmadi")
    aname = (rows[0].get("name") or "").strip().replace("'", "''")
    pu = (rows[0].get("photo_url") or "").strip()
    if not pu:
        raise SystemExit("photo_url bo'sh")
    if pu.startswith("http"):
        try:
            c, data = http(pu)
        except urllib.error.HTTPError as e:
            raise SystemExit(f"poster yuklab olinmadi: HTTP {e.code}")
        if c != 200 or len(data) < 1000:
            raise SystemExit(f"poster yuklab olinmadi: HTTP {c}, {len(data)} bayt")
        name = f"anime_{int(time.time() * 1000)}.jpg"
        d = bridge("vdsmall", {"name": name, "b64": base64.b64encode(data).decode()})
        print("vdsmall:", json.dumps(d, ensure_ascii=False)[:300])
        if not d.get("ok"):
            raise SystemExit("vd omborga yuklanmadi")
        # Baza holati: 'ready' bo'lishi shart
        d = bridge("sqlq", {"q": f"SELECT state,size FROM vd_queue WHERE name='{name}' LIMIT 1"})
        print("vd_queue:", json.dumps(d.get("rows"), ensure_ascii=False)[:200])
    else:
        name = pu.rsplit("/", 1)[-1]
        print(f"photo_url allaqachon bare nom: {name}")
    upd = [f"UPDATE anime_db SET photo_url='{name}' WHERE id={aid}"]
    if tr > 0:
        upd.append(f"UPDATE anime_db SET translator_id={tr} WHERE id={aid}")
    # Anime faqat nom+poster (davlat/janr/tavsif bo'limda qoladi)
    upd.append(f"UPDATE anime_db SET davlat='', studiya='', janri='', tavsif='' WHERE id={aid}")
    # Bo'lim nomi ham anime nomi bo'lsin, ma'lumotlari saqlanadi
    upd.append(f"UPDATE season_db SET photo_url='{name}', nomi='{aname}' WHERE anime_id={aid}")
    for q in upd:
        print("UPD:", json.dumps(bridge("sqlq", {"q": q}), ensure_ascii=False)[:200])
    print("Q:", json.dumps(bridge("sqlq", {"q": f"SELECT id,name,photo_url,translator_id,davlat,janri FROM anime_db WHERE id={aid} LIMIT 1"}), ensure_ascii=False)[:600])
    print("Q:", json.dumps(bridge("sqlq", {"q": f"SELECT season_id,nomi,photo_url,turi,yili FROM season_db WHERE anime_id={aid} LIMIT 5"}), ensure_ascii=False)[:600])


def cmd_imgtest(name):
    # vd rasmi haqiqatan ishlayaptimi: imginfo va baytlar (bridge orqali — imzosiz).
    d = bridge("vdinfo", {"names": [name]})
    print(f"vdinfo: {json.dumps(d, ensure_ascii=False)[:400]}")
    c, t = http(BRIDGE, "POST", {"act": "vdbin", "name": name}, {"X-Encode-Token": ET})
    print(f"vdbin -> HTTP {c}, {len(t)} bayt, boshi={t[:16]!r}")


def _jwt_exp(tok):
    # JWT'ning `exp` maydoni (kalitsiz) — token eskirganini aniqlash uchun.
    import base64
    try:
        p = tok.split(".")[1]
        p += "=" * (-len(p) % 4)
        raw = base64.urlsafe_b64decode(p)
        return json.loads(raw).get("exp")
    except Exception:  # noqa: BLE001
        return None


def _ctr_decrypt(key_hex, data):
    # vd fayli AES-CTR bilan shifrlangan (IV = 0): deshifrlash openssl bilan.
    import subprocess
    import tempfile
    key_hex = (key_hex or "").strip()
    if len(key_hex) not in (32, 64):
        print(f"kalit uzunligi noto'g'ri: {len(key_hex)} hex")
        return None
    bits = "aes-256-ctr" if len(key_hex) == 64 else "aes-128-ctr"
    with tempfile.TemporaryDirectory() as td:
        i = os.path.join(td, "i.bin")
        o = os.path.join(td, "o.bin")
        with open(i, "wb") as f:
            f.write(data)
        r = subprocess.run(["openssl", "enc", "-d", "-" + bits, "-K", key_hex,
                            "-iv", "0" * 32, "-in", i, "-out", o], capture_output=True)
        if r.returncode != 0:
            print("openssl xato:", r.stderr.decode(errors="replace")[:200])
            return None
        with open(o, "rb") as f:
            return f.read()


def _imgstat(label, data):
    # Rasm baytlari: tur, o'lcham va O'RTACHA yorqinlik (0 = qora).
    if not data:
        print(f"{label}: bayt yo'q")
        return
    magic = data[:16].hex()
    print(f"{label}: {len(data)} bayt, magic={magic}")
    try:
        import io
        from PIL import Image, ImageStat
        im = Image.open(io.BytesIO(data))
        print(f"{label}: PIL format={im.format} size={im.size} mode={im.mode}")
        stat = ImageStat.Stat(im.convert("RGB").resize((32, 32)))
        mean = tuple(round(v, 1) for v in stat.mean)
        print(f"{label}: o'rtacha RGB={mean} (0=qora, 255=oq)")
    except ImportError:
        print(f"{label}: PIL yo'q — bosh baytlar={data[:4]!r}")
    except Exception as e:  # noqa: BLE001
        print(f"{label}: PIL ocholmadi — {e}")


def cmd_posterurl(aid, url):
    # Poster ANIQ manzildan yuklanadi (ombor tekshiriladi) va baza shu nomga
    # o'tadi: anime_db + shu anime bo'limlari. AniBla tokeni kerak emas.
    aid = int(aid or 0)
    if not url:
        raise SystemExit("manzil kerak (arg2)")
    name = _vd_poster(url, "anime")
    print("UPD anime:", json.dumps(bridge("sqlq", {"q": f"UPDATE anime_db SET photo_url='{name}' WHERE id={aid}"}), ensure_ascii=False)[:200])
    print("UPD bo'lim:", json.dumps(bridge("sqlq", {"q": f"UPDATE season_db SET photo_url='{name}' WHERE anime_id={aid}"}), ensure_ascii=False)[:200])
    d = bridge("sqlq", {"q": f"SELECT id,name,photo_url FROM anime_db WHERE id={aid} LIMIT 1"})
    print("anime_db:", json.dumps(d.get("rows"), ensure_ascii=False)[:300])
    d = bridge("sqlq", {"q": f"SELECT season_id,nomi,photo_url FROM season_db WHERE anime_id={aid} LIMIT 3"})
    print("season_db:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])


def cmd_vdround(url):
    # vd omborining TO'LIQ aylanasini tekshirish: yuklash -> tayyor -> o'qish ->
    # deshifrlash -> bayt-bayt solishtirish. Posterdagi buzilish qayerdaligini
    # (yuklashmi, ombormi, o'qishmi) aniqlaydi.
    import base64
    import hashlib
    sizes = [16, 17, 100, 1000, 12345, 53303]
    for size in sizes:
        data = bytes([(i * 7 + 3) % 251 for i in range(size)])
        name = f"anime_t{size}_{int(time.time() * 1000)}.jpg"
        d = bridge("vdsmall", {"name": name, "b64": base64.b64encode(data).decode()})
        if not d.get("ok"):
            print(f"sinov {size}: yuklanmadi {json.dumps(d, ensure_ascii=False)[:200]}")
            continue
        t = _vd_read(name, d.get("key") or "")
        if not t:
            continue
        diff = [i for i in range(min(len(data), len(t))) if data[i] != t[i]]
        print(f"sinov {size}: yoz={len(data)} o'qi={len(t)} farq={len(diff)}"
              + (f" birinchi={diff[0]} oxirgi={diff[-1]}" if diff else " (toza)"))
    if not url:
        return
    c, src = http(url)
    print(f"manba: HTTP {c}, {len(src)} bayt")
    name = f"anime_{int(time.time() * 1000)}.jpg"
    d = bridge("vdsmall", {"name": name, "b64": base64.b64encode(src).decode()})
    print(f"yuklash {name}:", json.dumps(d, ensure_ascii=False)[:200])
    if not d.get("ok"):
        return
    t = _vd_read(name, d.get("key") or "")
    if not t:
        return
    diff = [i for i in range(min(len(src), len(t))) if src[i] != t[i]]
    print(f"manba solish: yoz={len(src)} o'qi={len(t)} farq={len(diff)}"
          + (f" birinchi={diff[0]} oxirgi={diff[-1]}" if diff else " (toza)"))
    print(f"YANGI NOM: {name} sha1={hashlib.sha1(t).hexdigest()[:16]} "
          f"manba_sha1={hashlib.sha1(src).hexdigest()[:16]}")


def _vd_read(name, key):
    # vd faylini o'qib deshifrlaydi; key berilmasa vdinfo'dan oladi.
    try:
        if not key:
            d = bridge("vdinfo", {"names": [name]})
            key = (((d.get("files") or {}).get(name) or {}).get("key") or "")
        c, t = http(BRIDGE, "POST", {"act": "vdbin", "name": name}, {"X-Encode-Token": ET})
    except urllib.error.HTTPError as e:
        print(f"o'qish {name}: HTTP {e.code}")
        return b""
    plain = _ctr_decrypt(key, t) if key else None
    return plain or b""


def _db_token():
    # Bazadagi AniBla tokeni (`app_config.anibla_token`) — yaroqli bo'lsa qaytadi.
    try:
        d = bridge("sqlq", {"q": "SELECT cfg_key,cfg_value FROM app_config WHERE cfg_key='anibla_token' LIMIT 1"})
    except Exception:  # noqa: BLE001
        return ""
    rows = d.get("rows") or []
    tok = ((rows[0].get("cfg_value") or "") if rows else "").strip()
    exp = _jwt_exp(tok) if tok else None
    if tok and exp and exp * 1000 > time.time() * 1000:
        return tok
    print(f"baza tokeni: yo'q (exp={exp or '-'})")
    return ""


def cmd_postdiag(jwt, slug, name):
    # Poster zanjirini boshdan-oxir tekshirish: AniBla manbasi -> vd ombor ->
    # deshifrlangan bayt -> baza (photo_url). Yozuvga TEGMAYDI.
    print(f"JWT: uzunlik={len(jwt or '')} exp={_jwt_exp(jwt) if jwt else '-'}")
    if jwt:
        try:
            print("token:", json.dumps(bridge("token", {"token": jwt, "site": "anibla"}),
                                       ensure_ascii=False)[:200])
        except urllib.error.HTTPError as e:
            print(f"token: HTTP {e.code} (sayt qabul qilmadi)")
    q = "SELECT id,name,photo_url,translator_id FROM anime_db WHERE id=1 LIMIT 1"
    print("anime_db:", json.dumps(bridge("sqlq", {"q": q}).get("rows"), ensure_ascii=False)[:400])
    q = "SELECT season_id,nomi,photo_url,turi,yili FROM season_db WHERE anime_id=1 LIMIT 5"
    print("season_db:", json.dumps(bridge("sqlq", {"q": q}).get("rows"), ensure_ascii=False)[:600])
    q = "SELECT name,state,size,created FROM vd_queue ORDER BY created DESC LIMIT 6"
    print("vd_queue:", json.dumps(bridge("sqlq", {"q": q}).get("rows"), ensure_ascii=False)[:900])

    thumb = ""
    for path in (f"movies/{enc(slug)}", f"series/{enc(slug)}"):
        try:
            det = anibla(path, jwt).get("data") or {}
        except (SystemExit, urllib.error.HTTPError) as x:
            print(f"{path}: xato {x}")
            continue
        if not det:
            print(f"{path}: bo'sh")
            continue
        for k in ("thumbnail", "poster", "cover", "image", "banner"):
            if det.get(k):
                print(f"{path}.{k} = {str(det.get(k))[:120]}")
        thumb = (det.get("thumbnail") or det.get("poster") or "").strip()
        picture = det.get("picture") or det.get("pictures") or det.get("images")
        if picture:
            print(f"{path}.picture = {json.dumps(picture, ensure_ascii=False)[:300]}")
        if thumb:
            break
    src = b""
    if thumb:
        url = thumb if thumb.startswith("http") else urllib.parse.urljoin(IMG_BASE + "/", thumb.lstrip("/"))
        try:
            c, src = http(url)
            print(f"manba: HTTP {c} {url[:100]}")
            _imgstat("manba", src)
        except urllib.error.HTTPError as e:
            src = b""
            print(f"manba: HTTP {e.code} {url[:100]}")
    else:
        print("manba: thumbnail bo'sh")

    if name:
        d = bridge("vdinfo", {"names": [name]})
        print("vdinfo:", json.dumps(d, ensure_ascii=False)[:400])
        key = (((d.get("files") or {}).get(name) or {}).get("key") or "")
        print(f"vdinfo kalit: {len(key)} hex")
        try:
            c, t = http(BRIDGE, "POST", {"act": "vdbin", "name": name}, {"X-Encode-Token": ET})
            print(f"vdbin: HTTP {c}, {len(t)} bayt")
            if c == 200 and t:
                plain = _ctr_decrypt(key, t) or b""
                _imgstat("ombor", plain)
                if src and plain:
                    import hashlib
                    print(f"solish: manba={len(src)} ombor={len(plain)}")
                    print(f"solish: sha1 manba={hashlib.sha1(src).hexdigest()[:16]} "
                          f"ombor={hashlib.sha1(plain).hexdigest()[:16]}")
                    n = min(len(src), len(plain))
                    diff = [i for i in range(n) if src[i] != plain[i]]
                    print(f"solish: farq={len(diff)} ta bayt"
                          + (f", birinchi={diff[0]}, oxirgi={diff[-1]}" if diff else ""))
                    print(f"solish: dum manba={src[-6:].hex()} ombor={plain[-6:].hex()}")
        except urllib.error.HTTPError as e:
            print(f"vdbin: HTTP {e.code}")


UA_BROWSER = ("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) "
              "Chrome/126.0 Safari/537.36")


def net_get(url):
    """Xom GET (kod 200 bo'lmasa ham javob qaytadi) — tashqi saytni tekshirish uchun."""
    req = urllib.request.Request(url, headers={
        "User-Agent": UA_BROWSER, "Accept": "*/*",
        "Accept-Language": "en-US,en;q=0.9",
    })
    try:
        with urllib.request.urlopen(req, timeout=45) as r:
            return r.status, r.geturl(), dict(r.headers), r.read()
    except urllib.error.HTTPError as e:
        return e.code, url, dict(e.headers), e.read()
    except Exception as e:  # noqa: BLE001
        return 0, url, {}, str(e).encode()


def net_dig(txt):
    """Matndan API izlari: hostlar, /api/ yo'llar, kalit so'zlar."""
    seen = {}
    for pat, name in [
        (r"""<script[^>]+src=["']([^"']+)["']""", "script"),
        (r"https?://[a-zA-Z0-9._-]+/api[a-zA-Z0-9._/-]*", "api-url"),
        (r"(/api/[a-zA-Z0-9._/-]{2,40})", "api-path"),
        (r"https?://(?:api|cdn|backend|gw|gate)[a-zA-Z0-9._-]{3,40}", "api-host"),
        (r"https?://[a-zA-Z0-9._-]+\.(?:workers\.dev|vercel\.app|netlify\.app|onrender\.com)", "host"),
    ]:
        found = list(dict.fromkeys(re.findall(pat, txt)))
        seen[name] = found[:12]
    for k in ("__NEXT_DATA__", "__NUXT__", "graphql", "supabase", "firebase", "tmdb",
              "anilist", "consumet", "anilist.co", "gogoanime", "zoro", "hianime"):
        if k.lower() in txt.lower():
            seen.setdefault("kw", []).append(k)
    for k, v in seen.items():
        print(f"{k}: {v}")


def cmd_browserprobe(url, test_download=False):
    """AniWaves player tarmoq so'rovlarini Chromium'da kuzatadi."""
    from playwright.sync_api import sync_playwright

    reqs = []
    resps = []
    player_resps = []
    with sync_playwright() as pw:
        browser = pw.chromium.launch(headless=True)
        page = browser.new_page(
            user_agent=("Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 "
                        "(KHTML, like Gecko) Chrome/125.0.0.0 Mobile Safari/537.36"),
            viewport={"width": 412, "height": 915},
            is_mobile=True,
            has_touch=True,
        )
        page.add_init_script("""
            (() => {
                const subtle = globalThis.crypto?.subtle;
                if (!subtle) return;
                window.__playerCrypto = [];
                const importKey = subtle.importKey.bind(subtle);
                subtle.importKey = async (format, keyData, algorithm, extractable, usages) => {
                    const key = await importKey(format, keyData, algorithm, extractable, usages);
                    if (algorithm && String(algorithm.name).startsWith("AES")) {
                        window.__playerCrypto.push({op: "import", alg: algorithm.name, bytes: keyData.byteLength});
                    }
                    return key;
                };
                const decrypt = subtle.decrypt.bind(subtle);
                subtle.decrypt = async (algorithm, key, data) => {
                    const plain = await decrypt(algorithm, key, data);
                    window.__playerCrypto.push({
                        op: "decrypt", alg: algorithm.name,
                        ivBytes: algorithm.iv?.byteLength || 0,
                        inputBytes: data.byteLength,
                        output: Array.from(new Uint8Array(plain))
                    });
                    return plain;
                };
            })();
        """)
        page.on("request", lambda r: reqs.append(r.url))
        def record_response(response):
            resps.append((response.status, response.url))
            parsed = urllib.parse.urlsplit(response.url)
            if parsed.netloc == "play.aniwaves.org" and "/get/" in parsed.path:
                player_resps.append(response)
        page.on("response", record_response)
        page.goto(url, wait_until="domcontentloaded", timeout=60_000)
        page.wait_for_timeout(8_000)

        def safe_url(raw):
            p = urllib.parse.urlsplit(raw)
            path = re.sub(r"(?<=/get/)[^/]+", "[token]", p.path)
            keys = sorted(urllib.parse.parse_qs(p.query).keys())
            suffix = f"?keys={','.join(keys)}" if keys else ""
            return f"{p.scheme}://{p.netloc}{path}{suffix}"

        def safe_snippet(raw):
            text = re.sub(r"(?<=/get/)[^/?#\s\"']+", "[token]", raw)
            text = re.sub(r"([?&][^=&#\s\"']+)=([^&#\s\"']*)", r"\1=[redacted]", text)
            return re.sub(r"\b[A-Za-z0-9_-]{24,}\b", "[redacted]", text)

        def safe_shape(value, field=""):
            if isinstance(value, dict):
                return {key: safe_shape(child, key) for key, child in value.items()}
            if isinstance(value, list):
                return [safe_shape(child) for child in value[:10]]
            if isinstance(value, str):
                if any(key in field.lower() for key in ("token", "secret", "auth")):
                    return {"type": "string", "length": len(value)}
                try:
                    return safe_shape(json.loads(value), field)
                except json.JSONDecodeError:
                    pass
                if "://" in value or value.startswith("/"):
                    return safe_url(urllib.parse.urljoin("https://play.aniwaves.org/", value))
                encoded = value + "=" * (-len(value) % 4)
                try:
                    decoded = base64.urlsafe_b64decode(encoded).decode("utf-8")
                except (ValueError, UnicodeDecodeError):
                    decoded = ""
                if decoded and all(c.isprintable() or c.isspace() for c in decoded):
                    return safe_shape(decoded, field)
                preview = re.sub(r"(?<=/get/)[^/?#\s]+", "[token]", value)
                preview = re.sub(r"([?&][^=&#\s]+)=([^&#\s]*)", r"\1=[redacted]", preview)
                preview = re.sub(r"\b[A-Za-z0-9_-]{24,}\b", "[redacted]", preview)
                return {"type": "string", "length": len(value), "preview": preview[:160]}
            return value if isinstance(value, (int, float, bool)) or value is None else type(value).__name__

        print("TITLE:", page.title())
        print("FINAL:", page.url)
        watch_links = page.eval_on_selector_all(
            "a[href*='/watch/']",
            "els => els.map(e => ({href:e.href, text:e.innerText.trim()})).filter(e => e.text).slice(0,20)"
        )
        print("watch links:", json.dumps(watch_links, ensure_ascii=False)[:5000])
        if not page.locator("a[data-num]").count():
            browser.close()
            return
        iframe_urls = page.eval_on_selector_all("iframe", "els => els.map(e => e.src)")
        print("iframes:", json.dumps([safe_url(x) for x in iframe_urls], ensure_ascii=False)[:5000])
        print("episodes:", json.dumps(page.eval_on_selector_all(
            "a[data-num]", "els => els.slice(-15).map(e => ({num:e.dataset.num, href:e.href, text:e.innerText.trim()}))"
        ), ensure_ascii=False)[:3000])
        print("languages:", json.dumps(page.eval_on_selector_all(
            ".lang-pill, [data-lang]", "els => els.map(e => ({text:e.innerText.trim(), lang:e.dataset.lang, cls:e.className}))"
        ), ensure_ascii=False)[:3000])
        print("inputs:", json.dumps(page.eval_on_selector_all(
            "input, form", "els => els.map(e => ({tag:e.tagName, name:e.name || '', id:e.id || '', "
            "placeholder:e.placeholder || '', action:e.action || '', method:e.method || ''}))"
        ), ensure_ascii=False)[:3000])

        try:
            page.locator("a[data-num='1']").first.click()
            page.wait_for_timeout(3_000)
        except Exception as e:
            print("episode click:", repr(e))
        try:
            page.locator("[data-lang='sub']").first.click()
            page.wait_for_timeout(5_000)
        except Exception as e:
            print("sub click:", repr(e))

        media = page.eval_on_selector_all(
            "#player iframe, #player video, #player source",
            "els => els.map(e => ({tag:e.tagName, src:e.src || '', type:e.type || ''}))"
        )
        print("player media:", json.dumps([
            {**x, "src": safe_url(x["src"])} for x in media
        ], ensure_ascii=False)[:3000])
        frames = []
        js_routes = []
        script_info = []
        crypto_info = []
        for frame in page.frames:
            scripts = frame.eval_on_selector_all("script[src]", "els => els.map(e => e.src)") if frame.url else []
            frames.append({
                "url": safe_url(frame.url),
                "scripts": [safe_url(src) for src in scripts[:20]],
            })
            events = frame.evaluate("window.__playerCrypto || []") if frame.url else []
            for event in events:
                record = {key: value for key, value in event.items() if key != "output"}
                if event.get("op") == "decrypt":
                    raw = bytes(event.get("output", []))
                    decoded = raw.decode("utf-8", errors="replace")
                    record["plain"] = safe_shape(decoded)
                crypto_info.append(record)
            inline = frame.eval_on_selector_all(
                "script:not([src])", "els => els.map(e => e.textContent || '')"
            ) if frame.url else []
            if urllib.parse.urlsplit(frame.url).netloc == "play.aniwaves.org":
                for source in inline:
                    script_info.append({
                        "length": len(source),
                        "features": {
                            key: key.lower() in source.lower()
                            for key in ("info", "mode", "embed", "crypto", "decrypt", "atob", "fetch")
                        },
                        "snippets": [
                            safe_snippet(source[max(0, i - 80):i + 180])
                            for i in [source.lower().find(key) for key in ("info", "mode", "crypto", "decrypt", "atob")]
                            if i >= 0
                        ][:8],
                    })
            for source in inline:
                for literal in re.findall(r"""["'`]([^"'`]{1,180})["'`]""", source):
                    if re.search(r"/(?:get|api|player|source|episode|search|filter)(?:/|[?#]|$)", literal, re.I):
                        absolute = literal if "://" in literal else urllib.parse.urljoin(
                            "https://aniwaves.org/", literal
                        )
                        js_routes.append(safe_url(absolute))
        print("frames:", json.dumps(frames, ensure_ascii=False)[:5000])
        print("js routes:", json.dumps(list(dict.fromkeys(js_routes))[:60], ensure_ascii=False)[:5000])
        print("player script info:", json.dumps(script_info, ensure_ascii=False)[:5000])
        print("player crypto:", json.dumps(crypto_info, ensure_ascii=False)[:5000])
        print("requests:", json.dumps(list(dict.fromkeys(safe_url(u) for u in reqs))[-120:], ensure_ascii=False)[:12000])
        print("responses:", json.dumps([
            (status, safe_url(u)) for status, u in resps[-120:]
        ], ensure_ascii=False)[:12000])
        body_info = []
        for response in player_resps[-3:]:
            body = response.text()
            paths = re.findall(r"""(?:(?:https?:)?//|/)[^"'`\s<>]{1,250}""", body)
            routes = []
            for path in paths:
                if any(k in path.lower() for k in ("get", "stream", "source", "player", "embed")):
                    absolute = path if "://" in path else urllib.parse.urljoin(
                        "https://play.aniwaves.org/", path
                    )
                    routes.append(safe_url(absolute))
            try:
                payload = json.loads(body)
            except json.JSONDecodeError:
                payload = None

            body_info.append({
                "status": response.status,
                "length": len(body),
                "routes": list(dict.fromkeys(routes))[:40],
                "shape": safe_shape(payload),
            })
        print("get responses:", json.dumps(body_info, ensure_ascii=False)[:5000])
        if test_download:
            master_urls = [
                u for u in reqs
                if ".m3u8" in urllib.parse.urlsplit(u).path
                and "/master.m3u8" in u
            ]
            if not master_urls:
                master_urls = [
                    u for u in reqs
                    if ".m3u8" in urllib.parse.urlsplit(u).path
                ]
            if not master_urls:
                print("download test: HLS playlist so'rovi topilmadi")
            else:
                master = master_urls[-1]
                out = "/tmp/aniwaves-download-test.mp4"
                try:
                    os.unlink(out)
                except FileNotFoundError:
                    pass
                cmd = [
                    "ffmpeg", "-nostdin", "-y", "-hide_banner", "-loglevel", "error",
                    "-t", "30", "-i", master,
                    "-map", "0:v:0?", "-map", "0:a?",
                    "-c", "copy", "-movflags", "+faststart", out,
                ]
                try:
                    result = subprocess.run(
                        cmd,
                        capture_output=True,
                        text=True,
                        timeout=180,
                        check=False,
                    )
                    if result.returncode == 0 and os.path.isfile(out) and os.path.getsize(out) > 0:
                        probe = subprocess.run(
                            ["ffprobe", "-v", "error", "-show_entries",
                             "format=duration,size", "-of", "json", out],
                            capture_output=True,
                            text=True,
                            timeout=30,
                            check=False,
                        )
                        try:
                            probe_json = json.loads(probe.stdout or "{}")
                        except json.JSONDecodeError:
                            probe_json = {}
                        print("download test:", json.dumps({
                            "success": True,
                            "playlist": safe_url(master),
                            "bytes": os.path.getsize(out),
                            "format": probe_json.get("format") or {},
                        }, ensure_ascii=False))
                    else:
                        print("download test:", json.dumps({
                            "success": False,
                            "playlist": safe_url(master),
                            "ffmpeg_code": result.returncode,
                            "error": safe_snippet(result.stderr[-1000:]),
                        }, ensure_ascii=False))
                except (OSError, subprocess.TimeoutExpired) as e:
                    print("download test:", json.dumps({
                        "success": False,
                        "playlist": safe_url(master),
                        "error": str(e)[:500],
                    }, ensure_ascii=False))
        browser.close()


def cmd_netprobe(url, deep=""):
    """Tashqi saytni tekshirish (tarmoq faqat Actions runner'da ochiq).

    UZ: sahifa javobi (kod/tur/hajm) + API izlari; `deep` berilsa — o'sha manzil
    (masalan JS bundle) ham tekshiriladi.
    """
    if url.strip().startswith("["):
        for u in json.loads(url)[:14]:
            c, f, h, b = net_get(u)
            ct = h.get("Content-Type", "?")
            txt = b.decode(errors="replace")
            print(f"\n--- {u}\n{c} {ct} {len(b)} bayt | {txt[:220]!r}")
            if c == 200 and len(b) > 300:
                net_dig(txt)
        return
    code, final, hdr, body = net_get(url)
    ct = hdr.get("Content-Type", "")
    print(f"URL: {url}\nFINAL: {final}\nHTTP {code}  {ct or '?'}  {len(body)} bayt")
    txt = body.decode(errors="replace")
    if deep.startswith("re:"):
        # deep = "re:[pattern, ...]" — javobdan mos qatorlarni chiqaradi (iz qidirish).
        pats = json.loads(deep[3:]) if deep[3:].strip().startswith("[") else [deep[3:]]
        for p in pats:
            try:
                ms = list(dict.fromkeys(re.findall(p, txt)))
            except re.error as e:
                print(f"RE {p} -> xato: {e}")
                continue
            print(f"RE {p} -> {len(ms)}")
            for m in ms[:18]:
                print("   ", m[:150])
        return
    if deep == "raw":
        # Xom javob: bosh va oxirgi bo'lak (sahifa tuzilishini ko'rish uchun).
        print("HEAD:", " ".join(txt[:1800].split()))
        print("TAIL:", " ".join(txt[-1800:].split()))
        return
    is_js = url.endswith(".js") or "javascript" in ct.lower()
    if "json" in ct.lower() or txt[:1] in "{[":
        print("JSON:", txt[:2500])
        return
    if is_js:
        print("JS:", txt[:400])
        net_dig(txt)
        return
    t = re.search(r"<title[^>]*>(.*?)</title>", txt, re.S | re.I)
    print("TITLE:", (t.group(1).strip()[:120] if t else ""))
    net_dig(txt)
    print("HTML:", " ".join(txt[:600].split()))
    if deep:
        c2, f2, h2, b2 = net_get(deep if deep.startswith("http") else urllib.parse.urljoin(final, deep))
        print(f"\nDEEP {deep} -> HTTP {c2} {h2.get('Content-Type', '?')} {len(b2)} bayt")
        net_dig(b2.decode(errors="replace"))


def cmd_apiget(path):
    # Ommaviy API yo'lini xom ko'rish (masalan /api/translators) — kesh/holat tashxisi.
    c, t = http(API_BASE.rstrip("/") + path)
    print(f"GET {path} -> HTTP {c}, {len(t)} bayt")
    print(t[:1200])


def cmd_sinfo(jwt, slug):
    # Serialning to'liq maydonlari: bir nechta detail endpointini sinab ko'ramiz.
    for ep in ("series", "medias", "media", "movies"):
        try:
            d = anibla(f"{ep}/{enc(slug)}", jwt)
        except SystemExit as x:
            print(f"{ep}: {x}")
            continue
        det = d.get("data") or {}
        if not det or det.get("slug") is None and not det.get("genres"):
            print(f"{ep}: bo'sh")
            continue
        md = dict(det)
        for k in list(md):
            if k in ("uz", "ru", "en") and isinstance(md[k], dict):
                md[k] = {kk: (vv[:60] + "..." if isinstance(vv, str) and len(vv) > 60 else vv) for kk, vv in md[k].items()}
        print(f"{ep.upper()} MFIELDS:", json.dumps(md, ensure_ascii=False)[:2500])
        print("GENRES:", json.dumps([g.get("name", {}).get("uz") for g in (det.get("genres") or [])], ensure_ascii=False))
        print("YEAR:", json.dumps(det.get("year") or det.get("yil") or det.get("createdAt")))
        print("THUMB:", json.dumps(det.get("thumbnail") or det.get("poster") or ""))
        uz = (det.get("uz") or {})
        print("UZDESC:", json.dumps(uz.get("description", ""), ensure_ascii=False)[:2000])
        return


def _queue_series(jwt, slug, aid, sid, total_want):
    """AniBla serial qismlarini MAVJUD bo'limga navbatga qo'yadi (anime yaratmaydi)."""
    ss = anibla(f"seasons/{enc(slug)}")
    seasons = ss.get("data", [])
    if isinstance(seasons, dict):
        seasons = seasons.get("rows", [])
    num_map = {}
    for so in seasons or []:
        sl = so.get("slug")
        eps = anibla(f"episodes/{enc(slug)}/{enc(sl)}?view=compact")
        epr = eps.get("data", [])
        if isinstance(epr, dict):
            epr = epr.get("rows", [])
        got = 0
        for e in epr:
            n = e.get("number") or e.get("episode_number")
            if n is None:
                try:
                    n = int(str(e.get("slug", "")).strip("-epq"))
                except ValueError:
                    continue
            n = int(n)
            if n not in num_map:
                num_map[n] = (sl, e.get("slug"))
                got += 1
        print(f"  fasl '{sl}': {len(epr)} qism (yangi {got})")
    if not num_map:
        raise SystemExit("AniBla'da qism topilmadi")
    nums = sorted(num_map)
    print(f"jami {len(nums)} qism, 1..{nums[-1]}")
    if total_want:
        nums = [n for n in nums if n <= total_want]
    ok_n = 0
    t0 = time.time()
    for i, n in enumerate(nums, 1):
        if time.time() - t0 > 4200:
            print(f"VAQT TUGADI — {n}-qismdan davom ettirish kerak ({ok_n} qo'yildi)")
            break
        sl, es = num_map[n]
        try:
            ep = anibla(f"episodes/{enc(slug)}/{enc(sl)}/{enc(es)}", jwt)
            master = _master((ep.get("data") or {}).get("video", ""))
        except Exception as x:  # noqa: BLE001
            print(f"#{n}: xato {x!r}")
            continue
        if not master:
            print(f"#{n}: video yo'q")
            continue
        d = bridge("queue", {"target": f"{aid}/{sid}/{n}", "url": master})
        if d.get("ok"):
            ok_n += 1
            if ok_n % 25 == 0 or i == len(nums):
                print(f"  ... {ok_n} qism navbatga ({n}-qism, {int(time.time() - t0)} s)")
        else:
            print(f"#{n}: XATO {json.dumps(d, ensure_ascii=False)[:160]}")
    print(f"TAYYOR: {ok_n} qism navbatga qo'yildi")
    d = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id={aid} LIMIT 1"})
    print("bazadagi qismlar:", json.dumps(d.get("rows"), ensure_ascii=False)[:200])


def cmd_addseason(jwt, slug, target):
    # Yangi bo'lim: AniBla serial detailidan ma'lumotlarni O'ZI oladi,
    # posterni yuklab vd omborga (season_<ms>.jpg) qo'yadi, bridge `season`
    # akti bilan yangi bo'lim yaratadi. target: "anime_id/bolim_id/yosh".
    import base64
    tparts = target.split("/")
    aid, bid, yosh = (int(x) for x in tparts[:3])
    want = int(tparts[3]) if len(tparts) > 3 and tparts[3].strip().isdigit() else 0
    det = (anibla(f"series/{enc(slug)}", jwt).get("data") or {})
    if not det:
        # Fallback: `series/` detail bo'sh qaytsa (masalan naruto-bo-ron-yilnomalari) —
        # fasllar ro'yxatidagi series_id ma'lumotidan olinadi.
        ss0 = anibla(f"seasons/{enc(slug)}")
        s0 = ss0.get("data") or []
        if isinstance(s0, dict):
            s0 = s0.get("rows", [])
        for so in s0:
            ser = so.get("series_id") or {}
            if ser:
                det = ser
                print("series/ detail bo'sh — fasllar ro'yxatidagi series ma'lumotidan foydalanildi")
                break
    if not det:
        raise SystemExit("serial detail bo'sh")
    uz = det.get("uz") or {}
    nomi = (uz.get("title") or "").strip()
    tavsif = (uz.get("description") or "").strip()
    davlat = (((det.get("country") or {}).get("name") or {}).get("uz") or "").strip()
    studio = ((det.get("studio") or {}).get("name") or "").strip()
    rejissyor = ((det.get("director") or {}).get("name") or "").strip()
    janrlar = [((g.get("name") or {}).get("uz") or "").strip() for g in (det.get("genres") or [])]
    janrlar = [j for j in janrlar if j]
    yili = det.get("year") or ""
    thumb = (det.get("thumbnail") or det.get("poster") or "").strip()
    print(json.dumps({"nomi": nomi, "yili": yili, "davlat": davlat, "studio": studio,
                      "rejissyor": rejissyor, "janrlar": janrlar, "yosh": yosh,
                      "thumb": thumb, "tavsif_len": len(tavsif)}, ensure_ascii=False))
    if not nomi:
        raise SystemExit("nomi bo'sh")
    # tarjimon: translator_db ichidan anibla bilan mosini olamiz
    tr = "Anibla.uz"
    d = bridge("sqlq", {"q": "SELECT id,name FROM translator_db LIMIT 50"})
    for r in d.get("rows", []):
        if "anibla" in (r.get("name") or "").lower():
            tr = r["name"]
            break
    print("tarjimon:", tr)
    # poster -> vd ombori (bo'lmasa yoki yuklanmasa — bo'lim postersiz ochiladi)
    pname = ""
    if thumb:
        if not thumb.startswith("http"):
            thumb = urllib.parse.urljoin(IMG_BASE + "/", thumb.lstrip("/"))
        try:
            c, data = http(thumb)
            if c == 200 and len(data) >= 1000:
                pname = f"season_{int(time.time() * 1000)}.jpg"
                d = bridge("vdsmall", {"name": pname, "b64": base64.b64encode(data).decode()})
                print(f"vdsmall ({len(data)} bayt):", json.dumps(d, ensure_ascii=False)[:300])
                if not d.get("ok"):
                    pname = ""
                else:
                    d = bridge("sqlq", {"q": f"SELECT state,size FROM vd_queue WHERE name='{pname}' LIMIT 1"})
                    print("vd_queue:", json.dumps(d.get("rows"), ensure_ascii=False)[:200])
            else:
                print(f"poster yuklab olinmadi: HTTP {c}, {len(data)} bayt — postersiz davom")
        except Exception as x:  # noqa: BLE001
            print(f"poster xatosi ({x!r}) — postersiz davom")
            pname = ""
    else:
        print("poster manzili yo'q — bo'lim postersiz ochiladi")
    # yangi bo'lim
    d = bridge("season", {"anime_id": aid, "bolim_id": bid, "nomi": nomi, "photo_url": pname,
                          "studio": studio, "tarjimon": tr, "yili": str(yili),
                          "janri": ", ".join(janrlar), "turi": "TV", "holati": "Tugallangan",
                          "tavsif": tavsif, "yosh": yosh, "davlat": davlat,
                          "rejissyor": rejissyor})
    print("season:", json.dumps(d, ensure_ascii=False)[:400])
    if not d.get("ok"):
        return
    sid = d["season_id"]
    # tasdiqlash
    d = bridge("sqlq", {"q": f"SELECT anime_id,season_id,bolim_id,nomi,studio,yili,janri,turi,holati,yosh,davlat,rejissyor,LENGTH(tavsif) AS tavsif_len,photo_url,tarjimon FROM season_db WHERE anime_id={aid} AND season_id={sid} LIMIT 1"})
    print("TASDIQ:", json.dumps(d.get("rows"), ensure_ascii=False)[:2000])
    # anime 13 (Soniyasiga 5 santimetr) yosh chegarasi
    d = bridge("sqlq", {"q": "UPDATE season_db SET yosh=13 WHERE anime_id=13"})
    print("yosh13:", json.dumps(d, ensure_ascii=False)[:200])
    d = bridge("sqlq", {"q": "SELECT anime_id,season_id,nomi,yosh FROM season_db WHERE anime_id=13 LIMIT 5"})
    print("anime13:", json.dumps(d.get("rows"), ensure_ascii=False)[:300])
    if want and os.environ.get("MODE", "") == "addseason":
        print(f"== qismlar navbatga: {slug} -> {aid}/{sid} (oxirgi {want})")
        _queue_series(jwt, slug, aid, int(sid), want)


def cmd_chk(aid, nums):
    # Tashxis: qism(lar) bazadagi sifat maydonlari va manzillar holati.
    # Masalan: chk 9 133,134 (ishlaydigan qism bilan solishtirish).
    ns = [int(x) for x in nums.split(",") if x.strip().isdigit()]
    for n in ns:
        d = bridge("sqlq", {"q": f"SELECT season_id,epizod_id,epizod_number,url_360p,q360_vd_chunks,url_480p,q480_vd_chunks,url_720p,q720_vd_chunks,url_1080p,q1080_vd_chunks,origin_video,origin_size FROM epizod_db WHERE anime_id={int(aid)} AND epizod_number={n} LIMIT 4"})
        print(f"== qism {n}:", json.dumps(d.get("rows"), ensure_ascii=False)[:3000])
        for r in d.get("rows", []):
            sid = r.get("season_id")
            eid = r.get("epizod_id")
            for q in ("360", "480", "720", "1080"):
                u = (r.get(f"url_{q}p") or "").strip()
                if not u:
                    continue
                label = u.split("?")[0].rsplit("/", 1)[-1][:60]
                try:
                    c, t = http(u, headers={"Range": "bytes=0-1023"})
                    print(f"  {q}p [{label}] -> HTTP {c}, {len(t)} bayt")
                except urllib.error.HTTPError as e:
                    print(f"  {q}p [{label}] -> HTTP {e.code} XATO")
                except Exception as x:  # noqa: BLE001
                    print(f"  {q}p [{label}] -> xato: {x!r}")
            # vd yo'li: ilova chunklarni /api/vd/ oynasidan oladi
            for q in ("360", "480", "720", "1080"):
                name = (r.get(f"url_{q}p") or "").strip().rsplit("/", 1)[-1].split("?")[0]
                if name and not name.startswith("http"):
                    try:
                        c, t = http(f"{API_BASE.rstrip('/')}/api/vd/{name}", headers={"Range": "bytes=0-1023"})
                        print(f"  vd {q}p [{name}] -> HTTP {c}, {len(t)} bayt")
                    except urllib.error.HTTPError as e:
                        print(f"  vd {q}p [{name}] -> HTTP {e.code} XATO")
                    except Exception as x:  # noqa: BLE001
                        print(f"  vd {q}p [{name}] -> xato: {x!r}")


def cmd_scan(arg):
    # Barcha qismlarni skanerlash: manzili bor, lekin vd bo'laklari yo'q
    # sifatlar (playback'da 503 beradi) va umuman sifatsiz qismlar.
    # arg: anime_id (bo'sh — barcha animelar).
    w = f" WHERE anime_id={int(arg)}" if (arg or "").isdigit() else ""
    agg = (
        "SELECT COUNT(*) AS jami, "
        "SUM(url_360p<>'') AS s360, SUM(url_360p<>'' AND COALESCE(q360_vd_chunks,0)=0) AS b360, "
        "SUM(url_480p<>'') AS s480, SUM(url_480p<>'' AND COALESCE(q480_vd_chunks,0)=0) AS b480, "
        "SUM(url_720p<>'') AS s720, SUM(url_720p<>'' AND COALESCE(q720_vd_chunks,0)=0) AS b720, "
        "SUM(url_1080p<>'') AS s1080, SUM(url_1080p<>'' AND COALESCE(q1080_vd_chunks,0)=0) AS b1080, "
        "SUM(url_360p='' AND url_480p='' AND url_720p='' AND url_1080p='') AS sifatsiz "
        f"FROM epizod_db{w} LIMIT 1"
    )
    d = bridge("sqlq", {"q": agg})
    print("JAMI:", json.dumps(d.get("rows"), ensure_ascii=False)[:600])
    cond = (
        "(url_360p<>'' AND COALESCE(q360_vd_chunks,0)=0) OR "
        "(url_480p<>'' AND COALESCE(q480_vd_chunks,0)=0) OR "
        "(url_720p<>'' AND COALESCE(q720_vd_chunks,0)=0) OR "
        "(url_1080p<>'' AND COALESCE(q1080_vd_chunks,0)=0)"
    )
    d = bridge("sqlq", {"q": f"SELECT anime_id,season_id,epizod_id,epizod_number,url_360p,q360_vd_chunks,url_480p,q480_vd_chunks,url_720p,q720_vd_chunks,url_1080p,q1080_vd_chunks FROM epizod_db WHERE {cond}{(' AND anime_id=' + str(int(arg)) if w else '')} LIMIT 300"})
    rows = d.get("rows", [])
    print(f"== BUZILGAN (manzil bor, bo'lak yo'q): {len(rows)} ta")
    for r in rows:
        br = [q for q in ("360", "480", "720", "1080") if (r.get(f"url_{q}p") or "") and not (r.get(f"q{q}_vd_chunks") or 0)]
        print(f"  anime={r['anime_id']} s={r['season_id']} ep={r['epizod_id']} n={r['epizod_number']} buzilgan={','.join(br)}")
    # sifatsiz (bo'sh) qismlar — anime bo'yicha faqat sanog'i
    d = bridge("sqlq", {"q": f"SELECT anime_id, COUNT(*) AS n FROM epizod_db WHERE url_360p='' AND url_480p='' AND url_720p='' AND url_1080p='' GROUP BY anime_id ORDER BY anime_id LIMIT 100"})
    print("SIFATSIZ (bo'sh) qismlar:", json.dumps(d.get("rows"), ensure_ascii=False)[:1200])


def cmd_purge(rng, aid):
    # "197-215" 9: qismlarni epstat'dan TOPADI (qaysi bo'limda bo'lsa) va purge_run bilan tozalaydi.
    lo, hi = (int(x) for x in rng.split("-"))
    aid = int(aid or 9)
    d = bridge("epstat", {"anime_id": aid})
    rows = d.get("qismlar", [])
    groups = {}
    for r in rows:
        if lo <= r["n"] <= hi:
            groups.setdefault(r.get("s", 0), []).append(r["n"])
    print("topildi:", {k: (len(v), min(v), max(v)) for k, v in groups.items()})
    for s, ns in groups.items():
        total = 0
        for _ in range(60):
            d2 = bridge("purge_run", {"anime": aid, "season": s, "from": min(ns), "to": max(ns), "limit": 8})
            n = d2.get("deleted", 0)
            total += n
            if n == 0:
                break
            time.sleep(2)
        print(f"purge anime {aid} season {s}: {total} o'chirildi")
    d = bridge("epstat", {"anime_id": aid})
    left = [r["n"] for r in d.get("qismlar", []) if lo <= r["n"] <= hi]
    print(f"qoldi: {left}")


def cmd_tgclean():
    # tool/agent/tgclean_ids.json dagi xabarlarni foydalanuvchi sessiyasi bilan kanaldan o'chiradi.
    import asyncio
    data = json.load(open("tool/agent/tgclean_ids.json"))
    chan, ids = data["channel"], data["ids"]
    if not chan or not ids:
        print("o'chadigan narsa yo'q")
        return
    from pyrogram import Client
    api_id = 0
    import sqlite3
    sess = "tg_session"
    try:
        c = sqlite3.connect("file:tool/agent/tg_session.session?mode=ro", uri=True)
        api_id = int(c.execute("SELECT api_id FROM sessions").fetchone()[0] or 0)
        c.close()
    except Exception:
        pass
    api_id = api_id or int(os.environ["TG_API_ID"])

    async def main():
        app = Client(sess, api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        # Peer keshini isitish: sessiya kanalni raqam bilan topishi uchun dialoglar yuklanadi.
        try:
            n = 0
            async for _ in app.get_dialogs(limit=200):
                n += 1
            print(f"dialoglar: {n}")
        except Exception as x:  # noqa: BLE001
            print(f"dialoglar xato: {x!r}")
        ok_n = 0
        for i in range(0, len(ids), 100):
            chunk = ids[i:i + 100]
            try:
                r = await app.delete_messages(chan, chunk)
                ok_n += len(r) if r is not None else len(chunk)
            except Exception as x:  # noqa: BLE001
                print(f"guruh {i}: xato {x!r} — birma-bir urinamiz")
                for m in chunk:
                    try:
                        await app.delete_messages(chan, m)
                        ok_n += 1
                    except Exception:
                        pass
        await app.stop()
        print(f"sessiya bilan o'chirildi: ~{ok_n}/{len(ids)}")

    asyncio.run(main())


def cmd_dialogs():
    # Asosiy akkaunt (tool/agent/tg_session.session) dialoglari: id, tur, nom, username.
    import asyncio

    from pyrogram import Client
    api_id = 0
    import sqlite3
    try:
        c = sqlite3.connect("file:tool/agent/tg_session.session?mode=ro", uri=True)
        api_id = int(c.execute("SELECT api_id FROM sessions").fetchone()[0] or 0)
        c.close()
    except Exception:
        pass
    api_id = api_id or int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        me = await app.get_me()
        print(f"hisob: {me.id} @{me.username or '-'} {me.first_name or ''}")
        n = 0
        async for d in app.get_dialogs(limit=500):
            n += 1
            c = d.chat
            uname = f"@{c.username}" if c.username else "-"
            print(f"{n:3}. [{c.type}] id={c.id} {uname} | {c.title or (c.first_name or '')}")
        print(f"jami: {n}")
        await app.stop()

    asyncio.run(main())


def _tg_client():
    # sessiya (session.enc) ustiga qurilgan Pyrogram client — dialogs/topics rejimlari uchun.
    import sqlite3

    from pyrogram import Client
    api_id = 0
    try:
        c = sqlite3.connect("file:tool/agent/tg_session.session?mode=ro", uri=True)
        api_id = int(c.execute("SELECT api_id FROM sessions").fetchone()[0] or 0)
        c.close()
    except Exception:
        pass
    api_id = api_id or int(os.environ["TG_API_ID"])
    return Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)


def cmd_topics(chat_id):
    # Guruh/kanal forum mavzulari (albom/bo'lingan mavzular) ro'yxati.
    # UZ: pyrogram 2.0.106 TL qatlami GetForumTopics'ni bilmaydi — kurigram fork'i
    # (shu `pyrogram` paketi nomi bilan o'rnatiladi) faqat shu rejimda qo'shiladi.
    import asyncio
    import subprocess as sp

    sp.check_call([sys.executable, "-m", "pip", "install", "-q", "--no-cache-dir", "kurigram==2.2.28"])

    async def main():
        app = _tg_client()
        await app.start()
        try:
            from pyrogram.raw import functions as rawf, types as rawt
            try:
                n = 0
                async for _ in app.get_dialogs(limit=500):
                    n += 1
                print(f"peer keshi isitildi: {n} dialog")
            except Exception as x:  # noqa: BLE001
                print(f"dialog keshi xato (davom etamiz): {x!r}")
            n = 0
            async for t in app.get_forum_topics(chat_id, limit=500):
                n += 1
                d = t if isinstance(t, dict) else vars(t)
                title = d.get("title") if isinstance(d, dict) else getattr(t, "title", None)
                tid = d.get("id") if isinstance(d, dict) else getattr(t, "id", None)
                if not title:
                    title = str({k: v for k, v in d.items() if k not in ("topic",)} if isinstance(d, dict) else "")[:200]
                print(f"{n:3}. id={tid} {title}")
            print(f"jami mavzu: {n}")
        except Exception as x:  # noqa: BLE001
            print(f"mavzular o'qilmadi: {x!r}")
        await app.stop()

    asyncio.run(main())


def cmd_mangascan(chat_id, topic_ids):
    # Mavzulardagi (forum topic) xabarlar katalogi: har mavzu uchun boblar/captionlar ro'yxati.
    import asyncio
    import subprocess as sp

    sp.check_call([sys.executable, "-m", "pip", "install", "-q", "--no-cache-dir", "kurigram==2.2.28"])

    async def main():
        app = _tg_client()
        await app.start()
        try:
            try:
                n = 0
                async for _ in app.get_dialogs(limit=500):
                    n += 1
                print(f"peer keshi isitildi: {n} dialog")
            except Exception as x:  # noqa: BLE001
                print(f"dialog keshi xato: {x!r}")
            buckets = {t: [] for t in topic_ids}
            async for m in app.get_chat_history(chat_id, limit=20000):
                if not m.reply_to_message_id:
                    continue
                t = m.reply_to_message_id
                if t not in buckets:
                    continue
                cap = (m.caption or m.text or "").strip().replace("\n", " ")
                media = "doc" if m.document else ("photo" if m.photo else "-")
                fname = ""
                if m.document and m.document.file_name:
                    fname = m.document.file_name
                sz = m.document.file_size if m.document else 0
                buckets[t].append((m.id, media, fname, sz, cap))
            for t in topic_ids:
                rows = sorted(buckets[t])
                print(f"== mavzu {t}: {len(rows)} xabar")
                for mid, media, fname, sz, cap in rows[:400]:
                    print(f"   msg={mid} {media} {fname} {sz} | {cap[:100]}")
        except Exception as x:  # noqa: BLE001
            print(f"skan xato: {x!r}")
        await app.stop()

    asyncio.run(main())


SS_FILE = Path("slaydshoupost.md")


def _ss_done():
    """`slaydshoupost.md` dagi allaqachon joylangan qismlar ("a/s/n")."""
    done = set()
    if SS_FILE.exists():
        for ln in SS_FILE.read_text(encoding="utf-8").splitlines():
            m = re.match(r"\s*-\s*(\d+/\d+/\d+)", ln)
            if m:
                done.add(m.group(1))
    return done


def _ss_add(line):
    if not SS_FILE.exists():
        SS_FILE.write_text(
            "# Slaydshou postlar\n\n"
            "Asosiy kanalga slaydshou post qilib joylangan qismlar (`anime/bo'lim/qism`).\n"
            "Agent shu faylga qarab takror joylamaydi — faqat yo'qlarini joylaydi.\n\n",
            encoding="utf-8")
    with SS_FILE.open("a", encoding="utf-8") as f:
        f.write(line + "\n")


def cmd_upost(spec):
    """Asosiy AKKAUNT bilan kanalga slaydshou-albom joylash.

    a1 = {"targets": "5/1/271,5/1/272,...", "channel": "@arumediatvuz", "delay": 25}
    Kadr oqimi: API_BASE/api/epizods/<a>/<s>/<e>/frames ([u32 uzunlik][JPEG]...).
    """
    import asyncio
    d = json.loads(spec) if isinstance(spec, str) else spec
    targets = d.get("targets") or ""
    channel = (d.get("channel") or "@arumediatvuz").strip()
    delay = int(d.get("delay") or 25)
    bot = (d.get("bot") or "arumediatvbot").strip().lstrip("@")
    from pyrogram import Client
    from pyrogram.types import InputMediaPhoto
    api_id = int(os.environ["TG_API_ID"])
    import base64

    def frames_of(a, s, e):
        d = bridge("frames", {"anime_id": a, "season_id": s, "epizod_id": e})
        if not d.get("ok") or not d.get("b64"):
            return None
        import base64 as _b64
        t = _b64.b64decode(d["b64"])
        out = []
        pos = 0
        while pos + 4 <= len(t):
            n = int.from_bytes(t[pos:pos + 4], "big")
            pos += 4
            if n < 3 or pos + n > len(t):
                break
            out.append(t[pos:pos + n])
            pos += n
        return out or None

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        ok_n = 0
        fail_n = 0
        for t in [x.strip() for x in targets.split(",") if x.strip()]:
            try:
                parts = t.split("/")
                a, s, n = (int(x) for x in parts[:3])
                r = bridge("sqlq", {"q": f"SELECT e.epizod_id, e.epizod_number FROM epizod_db e WHERE e.anime_id={a} AND e.season_id={s} AND e.epizod_number={n} ORDER BY e.epizod_id DESC LIMIT 1"})
                row = (r.get("rows") or [None])[0]
                if not row:
                    print(f"{t}: qism bazada topilmadi")
                    fail_n += 1
                    continue
                e = row["epizod_id"]
                r2 = bridge("sqlq", {"q": f"SELECT a.name AS anime, s2.nomi AS bolim, COALESCE(s2.tarjimon,'') AS tr FROM anime_db a, season_db s2 WHERE a.id={a} AND s2.anime_id={a} AND s2.season_id={s} LIMIT 1"})
                info = (r2.get("rows") or [{}])[0]
                fr = frames_of(a, s, e)
                if not fr:
                    print(f"{t}: kadrlar yo'q (epizod {e}) — o'tkazildi")
                    fail_n += 1
                    continue
                fr = fr[:10]
                import tempfile
                tmpd = tempfile.mkdtemp(prefix="upost_")
                paths = []
                for i, b in enumerate(fr):
                    fp = os.path.join(tmpd, f"f{i}.jpg")
                    open(fp, "wb").write(b)
                    paths.append(fp)
                caption = f"{info.get('anime') or ''}\n{info.get('bolim') or ''} — {n}-qism Joylandi"
                if info.get("tr"):
                    caption += f"\nTarjimon: {info['tr']}"
                caption += f"\n\U0001F4FA Tomosha qilish: https://t.me/{bot}?start={a}_{s}_{e}"
                if len(paths) == 1:
                    m = await app.send_photo(channel, paths[0], caption=caption)
                else:
                    media = [InputMediaPhoto(media=fp, caption=caption if i == 0 else None) for i, fp in enumerate(paths)]
                    msgs = await app.send_media_group(channel, media)
                    m = msgs[0]
                for fp in paths:
                    try:
                        os.remove(fp)
                    except Exception:
                        pass
                ok_n += 1
                _ss_add(f"- U {t} — account bilan albom ({len(fr)} kadr) — {time.strftime('%Y-%m-%d %H:%M', time.gmtime())} UTC")
                print(f"{t}: JOYLANDI (epizod {e}, {len(fr)} kadr)")
                await asyncio.sleep(delay)
            except Exception as x:
                fail_n += 1
                print(f"{t}: XATO {str(x)[:120]}")
                en = type(x).__name__
                if "FloodWait" in en:
                    await asyncio.sleep(int(getattr(x, "value", 0) or 30) + 10)
        await app.stop()
        print(f"TAYYOR: joylandi={ok_n}, xato={fail_n}")

    asyncio.run(main())


def cmd_ssbot(spec):
    """Actions'dan BOT bilan haqiqiy slaydshou (sendRichMessage: kadrlar + tugma).

    a1 = {"targets": "5/1/271,...", "channel": "@arumediatvuz", "delay": 300, "budget_min": 72}
    Token: tool/agent/ssbot_token.enc (ENCODE_TOKEN bilan shifrlangan).
    Faqat slaydshou — xato bo'lsa albom/poster tushirilmaydi.
    """
    import asyncio
    import subprocess
    d = json.loads(spec) if isinstance(spec, str) else spec
    targets = d.get("targets") or ""
    channel = (d.get("channel") or "@arumediatvuz").strip()
    delay = int(d.get("delay") or 300)
    budget = int(d.get("budget_min") or 72)
    bot = (d.get("bot") or "arumediatvbot").strip().lstrip("@")

    env = dict(os.environ)
    env["K"] = (os.environ.get("ENCODE_TOKEN") or "").strip()
    tok = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                          "-pass", "env:K", "-in", "tool/agent/ssbot_token.enc"],
                         capture_output=True, env=env)
    if tok.returncode != 0:
        raise SystemExit("ssbot tokeni ochilmadi")
    token = tok.stdout.decode().strip()
    api = f"https://api.telegram.org/bot{token}"

    def tg_rich(channel_id, frames, lines, url):
        import io
        import uuid
        bnd = uuid.uuid4().hex
        blocks = [{"type": "slideshow",
                   "blocks": [{"type": "photo", "photo": {"type": "photo", "media": f"attach://f{i}"}}
                              for i in range(len(frames))]}]
        for l in lines:
            blocks.append({"type": "paragraph", "text": l})
        blocks.append({"type": "buttons", "buttons": [{"text": "Tomosha qilish", "url": url, "style": "primary"}]})
        rich = json.dumps({"blocks": blocks}, ensure_ascii=False)
        parts = []
        def field(name, value):
            parts.append(f'--{bnd}\r\nContent-Disposition: form-data; name="{name}"\r\n\r\n{value}\r\n'.encode())
        field("chat_id", str(channel_id))
        field("rich_message", rich)
        for i, fr in enumerate(frames):
            parts.append(f'--{bnd}\r\nContent-Disposition: form-data; name="f{i}"; filename="frame{i}.jpg"\r\nContent-Type: image/jpeg\r\n\r\n'.encode())
            parts.append(fr)
            parts.append(b"\r\n")
        parts.append(f"--{bnd}--\r\n".encode())
        body = b"".join(parts)
        last_err = None
        for attempt in range(4):
            req = urllib.request.Request(api + "/sendRichMessage", data=body, method="POST",
                                         headers={"Content-Type": f"multipart/form-data; boundary={bnd}"})
            try:
                with urllib.request.urlopen(req, timeout=120) as r:
                    return json.load(r)
            except urllib.error.HTTPError as e:
                try:
                    return json.load(e)
                except Exception:
                    return {"ok": False, "description": f"HTTP {e.code}"}
            except Exception as ex:
                last_err = ex
                time.sleep(4)
        return {"ok": False, "description": f"tarmoq: {last_err}"}

    def get_chat_id():
        c, t = http(api + "/getMe")
        me = json.loads(t)
        print("bot:", me.get("result", {}).get("username"))
        c, t = http(api + f"/sendMessage?chat_id={urllib.parse.quote(channel)}&text=.&disable_notification=true")
        j = json.loads(t)
        if not j.get("ok"):
            return None, j
        mid = j["result"]["message_id"]
        http(api + f"/deleteMessage?chat_id={j['result']['chat']['id']}&message_id={mid}")
        return j["result"]["chat"]["id"], {"ok": True}

    done = set()
    if SS_FILE.exists():
        for ln in SS_FILE.read_text(encoding="utf-8").splitlines():
            m = re.match(r"\s*-\s*R\s+(\d+/\d+/\d+)", ln)
            if m:
                done.add(m.group(1))

    import base64

    def frames_of(a, s, e):
        f = bridge("frames", {"anime_id": a, "season_id": s, "epizod_id": e})
        if not f.get("ok") or not f.get("b64"):
            return None
        t = base64.b64decode(f["b64"])
        out = []
        pos = 0
        while pos + 4 <= len(t):
            n = int.from_bytes(t[pos:pos + 4], "big")
            pos += 4
            if n < 3 or pos + n > len(t):
                break
            out.append(t[pos:pos + n])
            pos += n
        return out or None

    chat_id, st = get_chat_id()
    if not chat_id:
        print(f"kanalga yozib bo'lmadi: {json.dumps(st, ensure_ascii=False)[:300]}")
        return
    print(f"kanal: {channel} ({chat_id}), {len(done)} ta allaqachon joylangan")
    t0 = time.time()
    ok_n = 0
    fail_n = 0
    for t in [x.strip() for x in targets.split(",") if x.strip()]:
        if t in done:
            continue
        if time.time() - t0 > budget * 60:
            print("budget tugadi — keyingi run davom ettiradi")
            break
        try:
            parts = t.split("/")
            a, s, n = (int(x) for x in parts[:3])
            r = bridge("sqlq", {"q": f"SELECT epizod_id FROM epizod_db WHERE anime_id={a} AND season_id={s} AND epizod_number={n} ORDER BY epizod_id DESC LIMIT 1"})
            row = (r.get("rows") or [None])[0]
            if not row:
                print(f"{t}: qism topilmadi")
                continue
            e = row["epizod_id"]
            r2 = bridge("sqlq", {"q": f"SELECT a.name AS anime, s2.nomi AS bolim, s2.bolim_id AS bid, COALESCE(s2.tarjimon,'') AS tr FROM anime_db a, season_db s2 WHERE a.id={a} AND s2.anime_id={a} AND s2.season_id={s} LIMIT 1"})
            info = (r2.get("rows") or [{}])[0]
            fr = frames_of(a, s, e)
            if not fr:
                print(f"{t}: kadrlar yo'q (epizod {e}) — SLAYDSXOU SIFATIDA JOYLANMADI")
                fail_n += 1
                continue
            fr = fr[:10]
            lines = [info.get("anime") or "",
                     f"{int(info.get('bid') or 1)}-bo'lim {n}-qism Joylandi"]
            if info.get("tr"):
                lines.append(f"Tarjimon: {info['tr']}")
            url = f"https://t.me/{bot}?start={a}_{s}_{e}"
            j = tg_rich(chat_id, fr, lines, url)
            if j.get("ok"):
                ok_n += 1
                _ss_add(f"- R {t} — ssbot slaydshou ({len(fr)} kadr) — {time.strftime('%Y-%m-%d %H:%M', time.gmtime())} UTC")
                print(f"{t}: SLAYDSXOU JOYLANDI ({len(fr)} kadr)")
                time.sleep(delay)
            else:
                fail_n += 1
                print(f"{t}: XATO {json.dumps(j, ensure_ascii=False)[:200]}")
                ra = (j.get("parameters") or {}).get("retry_after")
                if ra:
                    time.sleep(int(ra) + 5)
        except Exception as x:
            fail_n += 1
            print(f"{t}: XATO {str(x)[:150]}")
    print(f"TAYYOR: joylandi={ok_n}, xato/qoldi={fail_n}")


def cmd_ssfix(spec):
    """Kanaldagi bot postlarini ID oralig'i bilan o'chirish + kadrlar butunligini tekshirish.

    a1 = {"channel": "@arumediatvuz", "del_from": 3714, "del_to": 3742, "targets": "5/1/271,..."}
    """
    import asyncio
    d = json.loads(spec) if isinstance(spec, str) else spec
    channel = (d.get("channel") or "@arumediatvuz").strip()
    del_from = int(d.get("del_from") or 0)
    del_to = int(d.get("del_to") or 0)
    if del_from and del_to:
        from pyrogram import Client
        api_id = int(os.environ["TG_API_ID"])

        async def main():
            app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
            await app.start()
            ids = list(range(del_from, del_to + 1))
            for i in range(0, len(ids), 50):
                await app.delete_messages(channel, ids[i:i + 50])
            await app.stop()
            print(f"O'CHIRILDI: {len(ids)} ta ({del_from}-{del_to})")

        asyncio.run(main())
    targets = d.get("targets") or ""
    bad = []
    for t in [x.strip() for x in targets.split(",") if x.strip()]:
        parts = t.split("/")
        if len(parts) < 3:
            continue
        a, s, n = (int(x) for x in parts[:3])
        r = bridge("sqlq", {"q": f"SELECT epizod_id FROM epizod_db WHERE anime_id={a} AND season_id={s} AND epizod_number={n} ORDER BY epizod_id DESC LIMIT 1"})
        row = (r.get("rows") or [None])[0]
        if not row:
            print(f"{t}: qism topilmadi")
            bad.append(t)
            continue
        e = row["epizod_id"]
        f = bridge("frames", {"anime_id": a, "season_id": s, "epizod_id": e})
        if f.get("ok") and f.get("b64"):
            print(f"{t}: ok ({f.get('size', 0)} bayt)")
        else:
            print(f"{t}: BUZUK ({f.get('error') or 'ok emas'})")
            bad.append(t)
    print("BUZUKLAR: " + (",".join(bad) if bad else "yo'q"))


def cmd_frcheck(spec):
    """Qismlar kadrlari buzilganmi tekshirish. a1 = {"targets": "5/1/271,..."}"""
    d = json.loads(spec) if isinstance(spec, str) else spec
    targets = d.get("targets") or ""
    bad = []
    for t in [x.strip() for x in targets.split(",") if x.strip()]:
        parts = t.split("/")
        if len(parts) < 3:
            continue
        a, s, n = (int(x) for x in parts[:3])
        r = bridge("sqlq", {"q": f"SELECT epizod_id FROM epizod_db WHERE anime_id={a} AND season_id={s} AND epizod_number={n} ORDER BY epizod_id DESC LIMIT 1"})
        row = (r.get("rows") or [None])[0]
        if not row:
            print(f"{t}: qism topilmadi")
            continue
        e = row["epizod_id"]
        f = bridge("frames", {"anime_id": a, "season_id": s, "epizod_id": e})
        if f.get("ok") and f.get("b64"):
            print(f"{t}: ok ({f.get('size', 0)} bayt)")
        else:
            print(f"{t}: BUZUK ({f.get('error') or 'ok emas'})")
            bad.append(t)
    print("BUZUKLAR: " + (",".join(bad) if bad else "yo'q"))


def cmd_chrecent(spec):
    """Kanalning oxirgi postlari: kim, qachon, nima. a1 = {"channel": "@arumediatvuz", "limit": 40}"""
    import asyncio
    d = json.loads(spec) if isinstance(spec, str) else spec
    channel = (d.get("channel") or "@arumediatvuz").strip()
    limit = int(d.get("limit") or 40)
    from pyrogram import Client
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        n = 0
        async for m in app.get_chat_history(channel, limit=limit):
            n += 1
            fu = getattr(m, "from_user", None)
            sender = (getattr(fu, "username", None) or getattr(fu, "first_name", "") or "?") if fu else "(kanal)"
            isbot = getattr(fu, "is_bot", None) if fu else None
            cap = (getattr(m, "caption", None) or getattr(m, "text", "") or "")
            mg = getattr(m, "media_group_id", None)
            svc = getattr(m, "service", None)
            dt = getattr(m, "date", None)
            ts = dt.strftime("%H:%M:%S") if dt is not None else "?"
            print(f"  id={m.id} {ts} kim=@{sender} bot={isbot} albom={mg} servis={svc} matn={cap[:60]!r}")
        print(f"(jami {n})")
        await app.stop()

    asyncio.run(main())


def _drive_access():
    """Drive access token (creds.enc + drive_token.enc, ENCODE_TOKEN bilan ochiladi)."""
    import subprocess
    env = dict(os.environ)
    env["K"] = (os.environ.get("ENCODE_TOKEN") or "").strip()
    def dec(fn):
        r = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                            "-pass", "env:K", "-in", fn], capture_output=True, env=env)
        return json.loads(r.stdout.decode())
    creds = dec("tool/drive/creds.enc")
    tok = dec("tool/drive/drive_token.enc")
    body = urllib.parse.urlencode({
        "client_id": creds.get("client_id") or creds.get("DRIVE_CLIENT_ID"),
        "client_secret": creds.get("client_secret") or creds.get("DRIVE_CLIENT_SECRET"),
        "refresh_token": tok.get("refresh_token") or tok.get("DRIVE_REFRESH_TOKEN"),
        "grant_type": "refresh_token",
    }).encode()
    req = urllib.request.Request("https://oauth2.googleapis.com/token", data=body, method="POST",
                                 headers={"Content-Type": "application/x-www-form-urlencoded"})
    with urllib.request.urlopen(req, timeout=60) as r:
        j = json.load(r)
    return j["access_token"]


def drv_req(token, path, body=None, method="GET", ctype="application/json", raw=None, timeout=120):
    h = {"Authorization": f"Bearer {token}"}
    if raw is None:
        data = json.dumps(body).encode() if body is not None else None
    else:
        data = raw
    if data is not None:
        h["Content-Type"] = ctype
    req = urllib.request.Request(f"https://www.googleapis.com/drive/v3/{path}", data=data, method=method, headers=h)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return json.load(r), r.status
    except urllib.error.HTTPError as e:
        try:
            return json.load(e), e.code
        except Exception:
            return {"error": f"HTTP {e.code}"}, e.code


def cmd_drvls(spec):
    """Drive papkalarini ro'yxati. a1 = {"parent": "root", "prefix": ""}"""
    d = json.loads(spec) if isinstance(spec, str) else spec
    parent = d.get("parent") or "root"
    prefix = (d.get("prefix") or "").lower()
    token = _drive_access()
    print("token olindi")
    FOLDER = "application/vnd.google-apps.folder"
    q = urllib.parse.quote(f"mimeType = '{FOLDER}' and '{parent}' in parents and trashed = false")
    j, c = drv_req(token, f"files?q={q}&fields=files(id,name)&pageSize=200")
    if c != 200:
        print("XATO:", json.dumps(j)[:200])
        return
    for f in j.get("files", []):
        if prefix and prefix not in f["name"].lower():
            continue
        q2 = urllib.parse.quote(f"'{f['id']}' in parents and trashed = false")
        j2, _ = drv_req(token, f"files?q={q2}&fields=files(id)&pageSize=1000")
        print(f"  PAPKA {f['id']} {f['name']!r} — {len(j2.get('files', []))} fayl")


def cmd_abyssup(spec):
    """Abyss forumdan YANGI boblarni Drive'ga yuklash (faqat Drive'da yo'qlari).

    a1 = {"chat": -1004370181721, "root": "<Drive papka id>",
          "since": "2026-12-20", "dry": false}
    Papka nomlari: "2026-yil,<kun>-<oy> - <manga>". Yangi bob yuklanganda papka
    nomi oldiga V1 (keyingi safar V2, ...) qo'yiladi.
    """
    import asyncio
    import datetime
    d = json.loads(spec) if isinstance(spec, str) else spec
    chat = int(d["chat"])
    root = d["root"]
    dry = bool(d.get("dry"))
    since = d.get("since") or "2026-12-20"
    y, m, dd = (int(x) for x in since.split("-"))
    cutoff = int(datetime.datetime(y, m, dd, tzinfo=datetime.timezone.utc).timestamp())
    from pyrogram import Client
    from pyrogram.raw import functions
    api_id = int(os.environ["TG_API_ID"])
    FOLDER = "application/vnd.google-apps.folder"
    OY = {1: "yan", 2: "fev", 3: "mar", 4: "apr", 5: "may", 6: "iyn",
          7: "iyl", 8: "avg", 9: "sen", 10: "okt", 11: "noy", 12: "dek"}

    def drv_upload(token, path, name, parent):
        data = open(path, "rb").read()
        req = urllib.request.Request(
            "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable",
            data=json.dumps({"name": name, "parents": [parent]}).encode(), method="POST",
            headers={"Authorization": f"Bearer {token}",
                     "Content-Type": "application/json",
                     "X-Upload-Content-Type": "application/pdf",
                     "X-Upload-Content-Length": str(len(data))})
        try:
            with urllib.request.urlopen(req, timeout=120) as r:
                loc = r.headers.get("Location")
            if not loc:
                return None, "resumable sessiya ocha olmadi"
            req2 = urllib.request.Request(loc, data=data, method="PUT",
                                          headers={"Content-Type": "application/pdf"})
            for attempt in range(4):
                try:
                    with urllib.request.urlopen(req2, timeout=600) as r2:
                        res = json.load(r2)
                        return res.get("id"), res.get("webViewLink") or res.get("id")
                except Exception as ex:
                    if attempt == 3:
                        return None, str(ex)[:120]
                    time.sleep(5)
            return None, "yuklanmadi"
        except urllib.error.HTTPError as e:
            try:
                return None, json.dumps(json.load(e))[:150]
            except Exception:
                return None, f"HTTP {e.code}"

    def bump_name(token, fid, cur):
        m = re.match(r"^V(\d+)\s+(.*)$", cur)
        new = f"V{int(m.group(1)) + 1} {m.group(2)}" if m else f"V1 {cur}"
        j, c = drv_req(token, f"files/{fid}", {"name": new}, method="PATCH")
        return (c == 200), new

    async def main():
        token = _drive_access()
        print("drive token ok")
        # Drive'dagi mavjud papkalar (nom -> id, fayllar ro'yxati)
        q = urllib.parse.quote(f"mimeType = '{FOLDER}' and '{root}' in parents and trashed = false")
        j, _ = drv_req(token, f"files?q={q}&fields=files(id,name)&pageSize=200")
        drv_folders = {}
        for f in j.get("files", []):
            base = re.sub(r"^(V\d+\s+)?\d{4}-yil,\d+-\w+\s*-\s*", "", f["name"])
            drv_folders[base] = f
        print(f"drive: {len(drv_folders)} manga papka")
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        try:
            async for _ in app.get_dialogs(limit=1000):
                pass
        except Exception:
            pass
        peer = await app.resolve_peer(chat)
        topics = []
        offset = 0
        while True:
            r = await app.invoke(functions.channels.GetForumTopics(
                channel=peer, offset_date=0, offset_id=0, offset_topic=offset, limit=100))
            topics.extend(r.topics)
            if len(r.topics) < 100:
                break
            offset = r.topics[-1].id
        print(f"forum: {len(topics)} mavzu")
        _repl = getattr(functions.messages, "GetRepliesRequest", None) or getattr(functions.messages, "GetReplies", None)
        total_up = 0
        t_start = time.time()
        budget = int(d.get("budget_min") or 70) * 60
        for t in topics:
            if not getattr(t, "title", None):
                continue
            title = t.title.strip()
            if title.lower() in ("chat", "general", "voice chat", "voice chat 2"):
                continue
            await asyncio.sleep(2)
            new_files = []
            offset_id = 0
            for _page in range(6):
                try:
                    r2 = await app.invoke(_repl(peer=peer, msg_id=t.id, offset_id=offset_id, offset_date=0,
                                               add_offset=0, limit=100, max_id=0, min_id=0, hash=0))
                except Exception as fw:
                    if "FloodWait" in type(fw).__name__:
                        await asyncio.sleep(int(getattr(fw, "value", 0) or 30) + 5)
                        continue
                    break
                batch = list(getattr(r2, "messages", []) or [])
                if not batch:
                    break
                stop = False
                for mm in batch:
                    dt = getattr(mm, "date", None)
                    if dt is None:
                        ts = 0
                    elif isinstance(dt, int):
                        ts = dt
                    else:
                        ts = int(dt.timestamp())
                    if ts and ts < cutoff:
                        stop = True
                        continue
                    media = getattr(mm, "media", None)
                    doc = getattr(media, "document", None) if media is not None else None
                    if doc is None:
                        continue
                    name = ""
                    for att in getattr(doc, "attributes", []) or []:
                        if type(att).__name__ == "DocumentAttributeFilename":
                            name = (getattr(att, "file_name", "") or "").strip()
                    if name and name.lower().endswith((".pdf", ".cbz", ".zip", ".rar", ".epub")):
                        new_files.append({"msg_id": mm.id, "name": name, "size": getattr(doc, "size", 0) or 0, "ts": ts})
                ids = [getattr(mm, "id", 0) for mm in batch if getattr(mm, "id", 0) != t.id]
                if not ids or stop:
                    break
                offset_id = min(ids)
            if not new_files:
                continue
            new_files.sort(key=lambda f: f["msg_id"])
            fd = drv_folders.get(title)
            if fd:
                q2 = urllib.parse.quote(f"'{fd['id']}' in parents and trashed = false")
                j2, _ = drv_req(token, f"files?q={q2}&fields=files(name)&pageSize=500")
                have = {f["name"] for f in j2.get("files", [])}
                todo = [f for f in new_files if f["name"] not in have]
                fid, fname = fd["id"], fd["name"]
            else:
                todo = new_files
                today = datetime.datetime.now(datetime.timezone.utc)
                fname = f"2026-yil,{today.day}-{OY[today.month]} - {title}"
                j3, c3 = drv_req(token, "files", {"name": fname, "mimeType": FOLDER, "parents": [root]}, method="POST")
                if c3 != 200:
                    print(f"  !! {title}: papka yaratilmadi {json.dumps(j3)[:100]}")
                    continue
                fid = j3["id"]
                have = set()
            print(f"MAVZU {title!r}: yangi {len(new_files)}, yuklanadi {len(todo)}")
            for f in new_files[:6]:
                print(f"    {datetime.datetime.fromtimestamp(f['ts'], datetime.timezone.utc).strftime('%d-%k %H:%M')} {f['name'][:60]!r} {f['size'] // 1000000}MB")
            if dry or not todo:
                continue
            if time.time() - t_start > budget:
                print("byudjet tugadi — keyingi run davom ettiradi")
                break
            ok_n = 0
            for f in todo:
                try:
                    msg = await app.get_messages(chat, f["msg_id"])
                    if not msg or not getattr(msg, "document", None):
                        print(f"    !! msg {f['msg_id']} o'qilmadi")
                        continue
                    import tempfile
                    tmp = tempfile.mkdtemp(prefix="abyss_")
                    dst = os.path.join(tmp, f["name"].replace("/", "_")[:140])
                    srcf = await app.download_media(msg, file_name=dst)
                    if not srcf:
                        print(f"    !! yuklab olinmadi: {f['name'][:50]}")
                        continue
                    rid, res = drv_upload(token, srcf, f["name"].replace("/", "_")[:140], fid)
                    if rid:
                        ok_n += 1
                        total_up += 1
                        print(f"    YUKLANDI: {f['name'][:60]!r} -> {res}")
                    else:
                        print(f"    XATO {f['name'][:40]!r}: {res}")
                    try:
                        os.remove(srcf)
                    except Exception:
                        pass
                    await asyncio.sleep(3)
                except Exception as ex:
                    print(f"    XATO msg {f['msg_id']}: {str(ex)[:100]}")
            if ok_n:
                bok, newn = bump_name(token, fid, fname)
                print(f"    papka nomi: {fname!r} -> {newn!r} ({'ok' if bok else 'XATO'})")
        await app.stop()
        print(f"TAYYOR: jami yuklandi {total_up} fayl{' (sinov, yuklanmadi)' if dry else ''}")

    asyncio.run(main())


def cmd_abyssscan(spec):
    """Abyss (manga VIP) guruhini topib, mavzular va fayllarni ko'rsatish.

    a1 = {"q": "abyss", "topics": 25, "per_topic": 2}
    """
    import asyncio
    d = json.loads(spec) if isinstance(spec, str) else spec
    q = (d.get("q") or "abyss").lower()
    ntopics = int(d.get("topics") or 25)
    per = int(d.get("per_topic") or 2)
    from pyrogram import Client
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        from pyrogram.raw import functions
        found = []
        seen = set()
        for un in (d.get("usernames") or ["abyssvip", "abyss_vip", "abyssmanga", "abyss_manga_vip", "abyssmangavip"]):
            try:
                c = await app.get_chat(un)
                if c.id not in seen:
                    seen.add(c.id)
                    found.append(c)
                    print(f"resolve: @{un} -> id={c.id} {getattr(c, 'title', '')!r}")
            except Exception as ex:
                print(f"resolve @{un}: {str(ex)[:60]}")
        async for dl in app.get_dialogs(limit=1000):
            c = dl.chat
            t = ((getattr(c, "title", "") or "") + " " + (getattr(c, "username", "") or "")).lower()
            if q in t and getattr(c, "type", None) in ("supergroup", "channel") and c.id not in seen:
                seen.add(c.id)
                found.append(c)
        print(f"topilgan guruhlar: {len(found)}")
        for c in found:
            print(f"GURUH: id={c.id} title={getattr(c, 'title', '')!r} username=@{getattr(c, 'username', '')}")
        for c in found[:2]:
            try:
                peer = await app.resolve_peer(c.id)
                ch = [a for a in dir(functions.channels) if "opic" in a.lower()]
                ms = [a for a in dir(functions.messages) if "opic" in a.lower() or "orumb" in a.lower()]
                print(f"channel topic fn: {ch}")
                print(f"messages topic fn: {ms}")
                GetTopics = getattr(functions.channels, "GetForumTopics", None) \
                    or getattr(functions.messages, "GetForumTopics", None) \
                    or getattr(functions.channels, "GetTopicsRequest", None) \
                    or getattr(functions.channels, "GetTopics", None)
                if GetTopics is None:
                    print("mavzu funksiyasi topilmadi")
                    continue
                import inspect
                print("params:", list(inspect.signature(GetTopics.__init__).parameters)[1:])
                kw = {}
                for pn in ("offset_date", "offset_id", "offset_topic", "limit"):
                    if pn in inspect.signature(GetTopics.__init__).parameters:
                        kw[pn] = (ntopics if pn == "limit" else 0)
                if "channel" in inspect.signature(GetTopics.__init__).parameters:
                    kw["channel"] = peer
                elif "peer" in inspect.signature(GetTopics.__init__).parameters:
                    kw["peer"] = peer
                r = await app.invoke(GetTopics(**kw))
                topics = getattr(r, "topics", [])
                print(f"== {getattr(c, 'title', '')}: {len(topics)} mavzu")
                for t in topics:
                    if not hasattr(t, "title"):
                        continue
                    print(f"  MAVZU id={t.id} {t.title!r}")
                    try:
                        rp = await app.invoke(functions.messages.GetRepliesRequest(
                            peer=peer, msg_id=t.id, offset_date=0, offset_id=0, add_offset=0, limit=per, max_id=0, min_id=0, hash=0))
                        for m in getattr(rp, "messages", []):
                            media = getattr(m, "media", None)
                            doc = getattr(media, "document", None) if media else None
                            name = ""
                            for attr in (getattr(doc, "attributes", []) if doc else []):
                                if hasattr(attr, "file_name"):
                                    name = attr.file_name
                            kind = "hujjat" if doc else ("media" if media else "matn")
                            print(f"    msg={m.id} {kind} {name!r}")
                    except Exception as ex:
                        print(f"    mavzu o'qilmadi: {str(ex)[:80]}")
            except Exception as ex:
                print(f"mavzular o'qilmadi: {str(ex)[:120]}")
            n2 = 0
            async for m in app.get_chat_history(c.id, limit=30):
                n2 += 1
                doc = getattr(getattr(m, "document", None), "file_name", "") or ""
                cap = (getattr(m, "caption", None) or getattr(m, "text", "") or "")[:70]
                dt = getattr(m, "date", None)
                ts = dt.strftime("%m-%d %H:%M") if dt is not None else "?"
                kind = "fayl" if getattr(m, "document", None) else ("media" if getattr(m, "media", None) else "matn")
                print(f"  XABOR {ts} id={m.id} {kind} {doc!r} matn={cap!r}")
            print(f"(oxirgi {n2} xabar)")
        await app.stop()

    asyncio.run(main())


def cmd_udel(spec):
    """Akkaunt joylagan slaydshou postlarini kanaldan o'chirish.

    a1 = {"channel": "@arumediatvuz", "after_ts": 1798151000, "marker": "Tomosha qilish: https://t.me/arumediatvbot?start="}
    """
    import asyncio
    d = json.loads(spec) if isinstance(spec, str) else spec
    channel = (d.get("channel") or "@arumediatvuz").strip()
    after = int(d.get("after_ts") or 0)
    marker = d.get("marker") or "Tomosha qilish: https://t.me/arumediatvbot?start="
    from pyrogram import Client
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        ids = []
        async for m in app.get_chat_history(channel, limit=500):
            cap = (getattr(m, "caption", None) or getattr(m, "text", "") or "")
            dt = getattr(m, "date", None)
            ts = int(dt.timestamp()) if dt is not None and hasattr(dt, "timestamp") else 0
            if marker in cap and ts >= after:
                ids.append(m.id)
        print(f"topildi: {len(ids)} ta o'chiriladigan xabar")
        for i in range(0, len(ids), 50):
            await app.delete_messages(channel, ids[i:i + 50])
        await app.stop()
        print(f"O'CHIRILDI: {len(ids)} ta")

    asyncio.run(main())


def cmd_slidepost(targets):
    """Kanalga slaydshou post: KETMA-KET, `slaydshoupost.md` dagilarni takrorlamaydi.

    Argument: `arg1` = "1/1/1,2/1/1,3/1/1" (anime/bo'lim/qism). Har post darhol
    faylga yoziladi — run uzilsa ham qayta joylanmaydi.
    """
    done = _ss_done()
    print(f"slaydshoupost.md: {len(done)} ta joylangan")
    ok_n = 0
    for t in [x.strip() for x in (targets or "").split(",") if x.strip()]:
        force = t.startswith("!")
        t = t.lstrip("!")
        if t in done and not force:
            print(f"{t}: allaqachon joylangan — o'tkazildi")
            continue
        parts = t.split("/")
        if len(parts) < 3:
            print(f"{t}: target noto'g'ri (anime/bo'lim/qism kerak)")
            continue
        a, s, n = (int(x) for x in parts[:3])
        d = bridge("slidepost", {"target": t, **({"force": True} if force else {})})
        if not (d.get("posted") or d.get("already")):
            print(f"{t}: JOYLANDI EMAS — {json.dumps(d, ensure_ascii=False)[:300]}")
            continue
        info = ""
        try:
            r = bridge("sqlq", {"q": f"SELECT a.name AS anime, s.nomi AS bolim FROM anime_db a, season_db s WHERE a.id={a} AND s.anime_id={a} AND s.season_id={s} LIMIT 1"})
            row = (r.get("rows") or [{}])[0]
            info = f"{row.get('anime') or ''} · {row.get('bolim') or ''} · {n}-qism"
        except Exception as e:  # noqa: BLE001
            print("nomlar:", e)
        note = "joylandi" if d.get("posted") else "bazada allaqachon e'lon qilingan"
        _ss_add(f"- {t} — {info} — {note} — {time.strftime('%Y-%m-%d %H:%M', time.gmtime())} UTC")
        done.add(t)
        ok_n += 1
        print(f"{t}: {note} (epizod {d.get('epizod')})")
    print(f"TAYYOR: {ok_n} ta post")


def cmd_adump(jwt, slug):
    """AniBla movies/ va series/ detail to'liq JSONini chiqarish."""
    for path in (f"movies/{enc(slug)}", f"series/{enc(slug)}"):
        try:
            d = anibla(path, jwt)
        except SystemExit as e:
            print(path, "XATO", e)
            continue
        print("==", path)
        s = json.dumps(d, ensure_ascii=False)
        print("uzunlik:", len(s))
        def walk(o, pre=""):
            if isinstance(o, dict):
                for k, v in o.items():
                    kk = f"{pre}.{k}" if pre else k
                    if isinstance(v, (dict, list)):
                        walk(v, kk)
                    else:
                        sv = str(v)
                        if any(w in k.lower() for w in ("video", "file", "url", "link", "src", "hls", "mp4", "m3u8", "path")) or "http" in sv or ".m3u8" in sv or ".mp4" in sv:
                            print(f"  {kk} = {sv[:150]}")
        walk(d)


def cmd_vprobe(jwt, slug):
    # Film/qism manzilini YUKLAMASDAN tekshirish: master -> variant tanlovi,
    # sifat zinapoyasi, ovoz yo'llari va davomiylik (foiz shundan hisoblanadi).
    det = (anibla(f"movies/{enc(slug)}", jwt).get("data") or {})
    video = (det.get("video") or "").strip()
    print("video:", str(video)[:140])
    if not video:
        raise SystemExit("video maydoni bo'sh")
    sep = "&" if "?" in video else "?"
    c, t = http(video + sep + "format=api")
    f = (json.loads(t).get("file") or "")
    master = urllib.parse.urljoin(video, f)
    print("master:", master[:140])
    c, raw = http(master)
    text = raw.decode(errors="replace")
    print("master turi:", "master playlist" if "#EXT-X-STREAM-INF" in text else "variant/media playlist")
    for ln in text.splitlines():
        if ln.startswith("#EXT-X-STREAM-INF"):
            h = re.search(r"RESOLUTION=\d+x(\d+)", ln)
            bw = re.search(r"BANDWIDTH=(\d+)", ln)
            print(f"  sifat: {h.group(1) if h else '?'}p"
                  f" {int(bw.group(1)) // 1000 if bw else '?'} kbit/s")
        elif ln.startswith("#EXT-X-MEDIA"):
            print("  ovoz:", ln[:110])
    pick = _master(video)
    print("tanlandi:", pick.replace("\n", "  +  ")[:170])
    print("davomiylik:", round(_playlist_dur(pick), 1), "s")


def cmd_movie(jwt, slug, target):
    # Film: movies/<slug> -> video -> master -> navbat (target: "9/6/1").
    det = anibla(f"movies/{enc(slug)}", jwt)
    video = (det.get("data") or {}).get("video", "")
    master = _master(video)
    if not master:
        raise SystemExit("film video manzili topilmadi")
    d = bridge("queue", {"target": target, "url": master})
    print(json.dumps(d, ensure_ascii=False)[:500])


def cmd_peakadd(spec):
    """AniPeak animeni ilovaga qo'shish: poster (anime+bo'lim) vd omborga, keyin har
    tarjimon uchun ALOHIDA anime (faqat nom+poster) va uning bo'limi (to'liq ma'lumot).

    a1 = {"name","poster","tr":[[tr_id,"NOM"],...],"season":{...}}
    """
    if isinstance(spec, list):
        # Ro'yxat: har bo'lim ketma-ket qo'shiladi (navbat tartibi o'zgarmaydi).
        for sp in spec:
            cmd_peakadd(sp)
        return
    if spec.get("anime_id"):
        # MAVJUD animega YANGI BO'LIM (masalan serial ichidagi film): anime yozuvi
        # yaratilmaydi, faqat bo'lim posteri + bo'lim ma'lumoti qo'shiladi.
        p_season = _vd_poster(spec["poster"], "season")
        print("== bo'lim posteri:", p_season)
        body = dict(spec["season"])
        body.update({"anime_id": str(int(spec["anime_id"])), "photo_url": p_season,
                     "tarjimon": spec.get("tarjimon", "")})
        d = bridge("season", body)
        print("bo'lim:", json.dumps(d, ensure_ascii=False)[:400])
        if not d.get("ok"):
            raise SystemExit("bo'lim qo'shilmadi")
        # Filmning o'zini navbatga qo'yish (anipeak_uuid berilgan bo'lsa).
        ap = (spec.get("anipeak_uuid") or "").strip()
        tgt = (spec.get("queue_target") or "").strip()
        if ap and tgt:
            eps = bridge("peak_episodes", {"uuid": ap}).get("episodes") or []
            if not eps:
                print(f"!! {tgt}: AniPeak'da qism topilmadi")
                return
            q = bridge("queue", {"target": tgt,
                                "anipeak": {"uuid": eps[0].get("uuid") or "", "group": "HSUB", "h": 0}})
            print(f"navbat [{tgt}]:", json.dumps(q, ensure_ascii=False)[:300])
        return
    p_anime = _vd_poster(spec["poster"], "anime")
    print("== anime posteri:", p_anime)
    p_season = _vd_poster(spec["poster"], "season")
    print("== bo'lim posteri:", p_season)
    out = []
    for tr_id, tr_name in spec["tr"]:
        d = bridge("anime", {"name": spec["name"], "photo_url": p_anime, "translator_id": int(tr_id)})
        print(f"anime [{tr_name}]:", json.dumps(d, ensure_ascii=False)[:250])
        if not d.get("ok"):
            raise SystemExit("anime qo'shilmadi")
        aid = d.get("anime_id") or d.get("id")
        body = dict(spec["season"])
        body.update({"anime_id": str(aid), "photo_url": p_season, "tarjimon": tr_name})
        d2 = bridge("season", body)
        print(f"bo'lim [{tr_name}]:", json.dumps(d2, ensure_ascii=False)[:350])
        out.append({"tr_id": int(tr_id), "anime_id": aid, "season": d2})
    print("== natija:", json.dumps(out, ensure_ascii=False))


def download_to_file(url, dst):
    """To'g'ridan-to'g'ri yuklab olish (xotirasiz, bo'lak-bo'lak). Qaytadi: bayt."""
    req = urllib.request.Request(url, headers={"User-Agent": "arumediatv-importer"})
    n = 0
    with urllib.request.urlopen(req, timeout=1800) as r, open(dst, "wb") as f:
        while True:
            buf = r.read(1 << 20)
            if not buf:
                break
            f.write(buf)
            n += len(buf)
    return n


def cmd_msgcheck(spec):
    """Kanaldagi xabarlar bor-yo'qligini tekshiradi (o'chgan/buzuq bo'laklarni aniqlash uchun).
    a1 = {"chat": -1006066898439, "ids": [6234, 6267]}
    Har xabar: mavjudmi, turi, hajmi, yuklab olinadimi (birinchi 1 MB).
    """
    import asyncio
    d = json.loads(spec) if isinstance(spec, str) else spec
    chat, ids = int(d["chat"]), [int(x) for x in d["ids"]]
    from pyrogram import Client
    api_id = 0
    import sqlite3
    try:
        c = sqlite3.connect("file:tool/agent/tg_session.session?mode=ro", uri=True)
        api_id = int(c.execute("SELECT api_id FROM sessions").fetchone()[0] or 0)
        c.close()
    except Exception:
        pass
    api_id = api_id or int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        try:
            n = 0
            async for _ in app.get_dialogs(limit=1000):
                n += 1
            print(f"dialoglar: {n}")
        except Exception as x:  # noqa: BLE001
            print(f"dialoglar xato: {x!r}")
        for mid in ids:
            try:
                m = await app.get_messages(chat, mid)
                if getattr(m, "empty", False) or getattr(m, "service", False):
                    print(f"#{mid}: YO'Q / o'chirilgan yoki oddiy xabar")
                    continue
                v = m.video or getattr(m, "document", None)
                size = getattr(v, "file_size", 0) or 0
                name = getattr(v, "file_name", "") or ""
                ok = ""
                if v is not None:
                    try:
                        path = await app.download_media(m, file_name=f"/tmp/chunk_{mid}", in_memory=False)
                        ok = f" | yuklab olindi: {os.path.getsize(path) if path else '?'} bayt"
                    except Exception as x:
                        ok = f" | YUKLASH XATO: {x!r}"
                print(f"#{mid}: mavjud, {name[:30]}, {size / 1048576:.1f} MB, sana={m.date}{ok}")
            except Exception as x:
                print(f"#{mid}: XATO {x!r}")
        await app.stop()

    asyncio.run(main())


def cmd_kickinfo(spec):
    """Worker /api/anibla/kick ni chaqiradi: yuklash navbatini ishga tushiradi va runlar/loglarni chop etadi."""
    import urllib.request
    base, et = API_BASE.rstrip("/"), ET
    req = urllib.request.Request(base + "/api/anibla/kick", data=b"{}",
                                 headers={"Content-Type": "application/json", "X-Encode-Token": et}, method="POST")
    with urllib.request.urlopen(req, timeout=120) as r:
        d = json.loads(r.read())
    print("MSG:", d.get("msg"))
    print("RUNS:", [(x.get("id"), x.get("status"), x.get("conclusion"), x.get("created_at", x.get("created"))) for x in d.get("runs", [])])
    print("JOBS:", str(d.get("latest_jobs"))[:600].replace("##[", "# ["))
    print("LOG_TAIL:")
    print(str(d.get("log_tail", ""))[-2500:])


def cmd_vdl(spec):
    """vd faylining bo'laklarini Bot API (getFile) orqali tekshiradi — frames xatosini tashxislash uchun.
    a1 = vd nomi (masalan "vd_720p_5_1_351.mp4"). /api/vd/dl dan file_id lar olinadi, har biri
    getFile bilan sinab ko'riladi: uzunligi, kutilgan uzunlik, xato matni chop etiladi."""
    name = spec.strip()
    if not name:
        raise SystemExit("format: a1 = vd fayl nomi")
    m = bridge_call({"act": "vd", "name": name}) if False else None
    import urllib.request, urllib.parse
    base = API_BASE.rstrip("/")
    et = ET
    req = urllib.request.Request(base + "/api/vd/dl", data=json.dumps({"name": name}).encode(),
                                 headers={"Content-Type": "application/json", "X-Encode-Token": et}, method="POST")
    with urllib.request.urlopen(req, timeout=60) as r:
        m = json.loads(r.read())
    token = m["bot_token"]
    print("::add-mask::" + token)
    key_hex, ids, size = m.get("key", ""), m["chunk_ids"], int(m["size"])
    print(f"{name}: {len(ids)} bo'lak, {size} bayt (kutilgan oxirgi: {size - (len(ids) - 1) * 18 * 1048576})")
    CHUNK = 18 * 1048576
    for n, fid in enumerate(ids):
        exp = min(CHUNK, size - n * CHUNK)
        try:
            u = f"https://api.telegram.org/bot{token}/getFile?file_id={urllib.parse.quote(fid)}"
            with urllib.request.urlopen(u, timeout=60) as r:
                res = json.loads(r.read())
            fpath = res["result"]["file_path"]
            with urllib.request.urlopen(f"https://api.telegram.org/file/bot{token}/{fpath}", timeout=300) as r:
                data = r.read()
            status = "OK" if len(data) == exp else f"HAJM MOS EMAS (kutilgan {exp})"
            print(f"bo'lak {n}: {len(data)} bayt, {status}")
        except Exception as x:
            body = ""
            if hasattr(x, "read"):
                try:
                    body = x.read()[:200].decode(errors="replace")
                except Exception:
                    pass
            print(f"bo'lak {n}: XATO {x!r} {body}")


def cmd_vdcheck(spec):
    """Videoni kanal bo'laklaridan yig'ib, shifrini ochib (kalit bazadan o'qiladi, logga chiqmaydi),
    ffprobe bilan tekshiradi. a1 = {"anime":5,"season":1,"ep":127,"quality":"720p","chat":-1006066898439}.
    To'liq yig'ilgan fayl VA bazadagi hajmga qisqartirilgan variant alohida ffprobe qilinadi."""
    import asyncio, subprocess, tempfile
    d = json.loads(spec) if isinstance(spec, str) else spec
    a, s, ep, q = int(d["anime"]), int(d["season"]), int(d["ep"]), str(d["quality"]).rstrip("p")
    chat = int(d.get("chat", -1006066898439))
    row = bridge("sqlq", {"q": f"SELECT url_{q}p AS name, size_{q}p AS size, key_{q}p AS key, q{q}_vd_msgs AS msgs FROM epizod_db WHERE anime_id={a} AND season_id={s} AND epizod_number={ep} LIMIT 1"})
    if d.get("key_ep"):
        row2 = bridge("sqlq", {"q": f"SELECT key_{q}p AS key FROM epizod_db WHERE anime_id={a} AND season_id={s} AND epizod_number={int(d['key_ep'])} LIMIT 1"})
        r2 = (row2.get("rows") or [{}])[0]
        if r2.get("key"):
            r_key_ep = r2["key"]
        else:
            r_key_ep = None
    rows = row.get("rows") or (row.get("result") or {}).get("rows") or []
    if isinstance(row, dict) and "rows" in row:
        rows = row["rows"]
    r = rows[0] if rows else {}
    key_hex = r.get("key", "")
    if d.get("key_ep") and locals().get("r_key_ep"):
        key_hex = r_key_ep
        print(f"kalit {d['key_ep']}-qismdan olindi")
    if d.get("msgs"):
        msgs = str(d["msgs"])
    else:
        msgs = r.get("msgs", "")
    name, size = r.get("name", ""), int(r.get("size", 0))
    ids = [int(x) for x in str(msgs).split(",") if x.strip()]
    print(f"{name}: baza hajmi {size}, {len(ids)} bo'lak, msgs={msgs}")
    if not key_hex or not ids:
        raise SystemExit("kalit yoki bo'laklar yo'q")
    from pyrogram import Client
    api_id = int(os.environ["TG_API_ID"])
    CHUNK = 18 * 1048576

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        try:
            n = 0
            async for _ in app.get_dialogs(limit=1000):
                n += 1
            print(f"dialoglar: {n}")
        except Exception as x:  # noqa: BLE001
            print(f"dialoglar xato: {x!r}")
        full = Path(tempfile.mkdtemp()) / "full.mp4"
        key = bytes.fromhex(key_hex)
        from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
        total = 0
        with open(full, "wb") as f:
            for n, mid in enumerate(ids):
                m = await app.get_messages(chat, mid)
                path = await app.download_media(m, file_name=f"/tmp/vdc_{n}")
                data = Path(path).read_bytes()
                print(f"bo'lak {n}: msg={mid}, {len(data)} bayt (kutilgan {min(CHUNK, size - n * CHUNK) if size - n * CHUNK > 0 else 'MANFIY'})")
                off = n * CHUNK
                dec = Cipher(algorithms.AES(key), modes.CTR((off // 16).to_bytes(16, "big"))).encryptor().update(data)
                f.write(dec)
                total += len(data)
        await app.stop()
        print(f"jami yig'ildi: {total} bayt (baza: {size})")
        print("boshi (shifrdan keyin):", open(full, "rb").read(16))
        for label, p in [("to'liq", full)] + ([("kesilgan(baza)", full)] if total != size else []):
            f2 = full
            if total != size and label.startswith("kesil"):
                f2 = full.with_name("cut.mp4")
                with open(full, "rb") as i, open(f2, "wb") as o:
                    o.write(i.read(size))
            r = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration,size,format_name", "-of", "json", str(f2)], capture_output=True, text=True)
            print(f"{label}: ffprobe rc={r.returncode}", (r.stdout or r.stderr)[-200:].replace(chr(10), " "))

    asyncio.run(main())


def cmd_orireg(spec):
    """Fayllar kanalidagi MAVJUD xabarni qismning asl videosi sifatida bog'laydi va kodlashni
    navbat boshiga qo'yadi (qayta ko'chirishsiz). a1 = {"target": "5/1/127", "msg": 11252, "height": 720}."""
    d = json.loads(spec) if isinstance(spec, str) else spec
    r = bridge("orireg", {"target": d["target"], "msg_id": int(d["msg"]), "height": int(d.get("height", 0))})
    print(json.dumps(r, ensure_ascii=False)[:300])


def cmd_botmsgs(spec):
    """Bot yuborgan oxirgi xabarlarni o'qiydi (kodlash/bot bildirishnomalari). a1 = {"chat": -1006066898439, "probe_msg": 11569, "bot_id": 0}"""
    import asyncio
    d = json.loads(spec) if isinstance(spec, str) else spec
    chat = int(d.get("chat", -1006066898439))
    probe = int(d.get("probe_msg", 0))
    from pyrogram import Client
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        try:
            n = 0
            async for _ in app.get_dialogs(limit=1000):
                n += 1
        except Exception:
            pass
        bots = []
        async for dl in app.get_dialogs(limit=1000):
            if getattr(dl.chat, "type", "") and str(dl.chat.type) == "bot":
                bots.append(dl.chat)
        print(f"bot chatlar: {len(bots)}")
        for b in bots[:3]:
            print(f"== bot {b.id} ({getattr(b, 'username', '')})")
            async for msg in app.get_chat_history(b.id, limit=40):
                t = (msg.text or msg.caption or "").replace(chr(10), " | ")
                if t.strip():
                    print(f"[{msg.date}] {t[:140]}")
        await app.stop()

    asyncio.run(main())


def cmd_wdiag(spec):
    """Worker diagnostika yo'llarini (qdiag) har ikki front orqali sinaydi va natijani chop etadi."""
    import urllib.request, urllib.error
    path = (spec or "/api/encode/qdiag").strip()
    bases = [API_BASE.rstrip("/"), "https://arumediatv.uzcom.workers.dev"]
    for base in bases:
        try:
            req = urllib.request.Request(base + path, data=b"{}",
                                         headers={"Content-Type": "application/json", "X-Encode-Token": ET,
                                                  "User-Agent": "curl/8.5.0", "Accept": "*/*"}, method="POST")
            with urllib.request.urlopen(req, timeout=60) as r:
                t = r.read().decode(errors="replace")
            print(f"== {base}{path} -> 200")
            print(t[:3000])
            return
        except urllib.error.HTTPError as x:
            body = b""
            try:
                body = x.read()[:300]
            except Exception:
                pass
            print(f"== {base}{path} -> HTTP {x.code}: {body.decode(errors='replace')}")
        except Exception as x:
            print(f"== {base}{path} -> XATO {x!r}")


def cmd_findgroup(spec):
    """Akkaunt dialoglari orasida nom/username ichida kalit so'z bor guruhlarni topadi
    va mumkin bo'lgan username'larni ham sinaydi. a1 = "abyss" (kalit so'z)."""
    import asyncio
    key = (spec or "abyss").strip().lower()
    from pyrogram import Client
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        print("== dialoglar ichidan:")
        n = 0
        async for dl in app.get_dialogs(limit=1000):
            n += 1
            c = dl.chat
            title = (getattr(c, "title", None) or getattr(c, "first_name", "") or "").lower()
            un = (getattr(c, "username", "") or "").lower()
            if key in title or key in un:
                print(f"  chat id={c.id}, type={c.type}, title={getattr(c, 'title', None) or getattr(c, 'first_name', '')!r}, username={getattr(c, 'username', '')}")
        print(f"  (jami {n} dialog ko'rildi)")
        cands = ["abyssmanga", "abyss_manga", "abyssmangavip", "abyss_manga_vip", "abyssvip",
                 "abyss_manga_vip2", "abyssmanga2", "abyss_manga2", "abyss_vip", "abyssscan", "abyss_scan"]
        print("== username sinash:")
        for u in cands:
            try:
                c = await app.get_chat(u)
                print(f"  @{u} TOPDI: id={c.id}, type={c.type}, title={getattr(c, 'title', None) or getattr(c, 'first_name', '')!r}")
            except Exception:
                pass
        await app.stop()

    asyncio.run(main())


def cmd_chfind(key):
    """Kanallarning oxirgi postlaridan 'Joylandi' topadi — e'lon kanalini aniqlash. a1 = "Joylandi"."""
    import asyncio
    from pyrogram import Client
    from pyrogram.file_id import FileId
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        found = 0
        async for dl in app.get_dialogs(limit=300):
            c = dl.chat
            if getattr(c, "type", None) not in ("channel", "supergroup"):
                continue
            try:
                async for m in app.get_chat_history(c.id, limit=8):
                    txt = (getattr(m, "text", "") or getattr(m, "caption", "") or "")
                    if "Joylandi" in txt:
                        t = getattr(c, "title", "") or ""
                        un = getattr(c, "username", "") or ""
                        print(f"  TOPDI: id={c.id}, title={t!r}, username=@{un}")
                        print(f"    oxirgi post: {txt[:100]!r}")
                        found += 1
                        break
            except Exception:
                continue
            if found >= 8:
                break
        print(f"(jami {found} kanalda topildi)")
        await app.stop()

    asyncio.run(main())


def cmd_chatlist(key):
    """Akkauntning barcha guruh/kanal dialoglari. a1 = kalit (bo'sh = hammasi)."""
    import asyncio
    key = (key or "").strip().lower()
    from pyrogram import Client
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        n = 0
        shown = 0
        async for dl in app.get_dialogs(limit=2000):
            n += 1
            c = dl.chat
            if getattr(c, "type", None) in ("bot", "private"):
                continue
            title = (getattr(c, "title", None) or "") 
            un = (getattr(c, "username", "") or "")
            if key and key not in title.lower() and key not in un.lower():
                continue
            forum = getattr(c, "is_forum", None)
            members = getattr(c, "members_count", "?")
            print(f"  id={c.id}, type={c.type}, forum={forum}, a'zo={members}, title={title!r}, username={un}")
            shown += 1
        print(f"  (jami {n} dialog, {shown} guruh/kanal)")
        await app.stop()

    asyncio.run(main())


def cmd_topics(spec):
    """Forum mavzularini xom API orqali o'qish. a1 = {"chat": -100...}"""
    import asyncio
    d = json.loads(spec) if isinstance(spec, str) else spec
    c = str(d["chat"]).strip()
    chat = int(c) if c.lstrip("-").isdigit() else c
    from pyrogram import Client
    from pyrogram.raw import functions
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        try:
            async for _ in app.get_dialogs(limit=1000):
                pass
        except Exception:
            pass
        offset = 0
        total = 0
        cand = None
        for nm in ("GetForumTopics", "GetForumTopicsRequest", "GetTopicsRequest"):
            cand = getattr(functions.channels, nm, None)
            if cand is not None:
                print(f"  (ishlatilmoqda: channels.{nm})")
                break
        if cand is None:
            print("  MAVJUD: " + ", ".join(x for x in dir(functions.channels) if "opic" in x))
            await app.stop()
            return
        while True:
            r = await app.invoke(cand(
                channel=await app.resolve_peer(chat), offset_date=0, offset_id=0, offset_topic=offset, limit=100))
            for t in r.topics:
                total += 1
                closed = getattr(t, "closed", None)
                print(f"  topic_id={t.id}, yopiq={closed}, nom={getattr(t, 'title', '')!r}, oxirgi_msg={getattr(t, 'last_message_id', '?')}")
            if len(r.topics) < 100:
                break
            offset = r.topics[-1].id
        print(f"  (jami {total} mavzu)")
        await app.stop()

    asyncio.run(main())


def cmd_tfiles(spec):
    """Har forum mavzusidagi fayllar inventarizatsiyasi. a1 = {"chat": -100..., "topics": [id,...] yoki null}"""
    import asyncio
    import re
    d = json.loads(spec) if isinstance(spec, str) else spec
    c = str(d["chat"]).strip()
    chat = int(c) if c.lstrip("-").isdigit() else c
    only = d.get("topics") or None
    from pyrogram import Client
    from pyrogram.raw import functions
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        try:
            async for _ in app.get_dialogs(limit=1000):
                pass
        except Exception:
            pass
        peer = await app.resolve_peer(chat)
        topics = []
        offset = 0
        while True:
            r = await app.invoke(functions.channels.GetForumTopics(
                channel=peer, offset_date=0, offset_id=0, offset_topic=offset, limit=100))
            topics.extend(r.topics)
            if len(r.topics) < 100:
                break
            offset = r.topics[-1].id
        inv = []
        for t in topics:
            if only and t.id not in only:
                continue
            title = getattr(t, "title", "") or f"topic-{t.id}"
            files = []
            try:
                await asyncio.sleep(3)
                offset_id = 0
                seen = 0
                while True:
                    _repl = getattr(functions.messages, "GetRepliesRequest", None) or getattr(functions.messages, "GetReplies", None)
                    if _repl is None:
                        raise AttributeError("GetReplies topilmadi")
                    for attempt in range(6):
                        try:
                            r2 = await app.invoke(_repl(
                                peer=peer, msg_id=t.id, offset_id=offset_id, offset_date=0,
                                add_offset=0, limit=100, max_id=0, min_id=0, hash=0))
                            break
                        except Exception as fw:
                            if "FloodWait" in type(fw).__name__:
                                wait = int(getattr(fw, "value", 0) or 0) or 30
                                await asyncio.sleep(wait + 5)
                            else:
                                raise
                    else:
                        raise RuntimeError("flood: 6 urinish yetmadi")
                    await asyncio.sleep(2)
                    batch = list(getattr(r2, "messages", []) or [])
                    if not batch:
                        break
                    for mm in batch:
                        mid = getattr(mm, "id", 0)
                        media = getattr(mm, "media", None)
                        doc = None
                        photo = False
                        if media is not None:
                            mt = type(media).__name__
                            if mt == "MessageMediaDocument":
                                doc = getattr(media, "document", None)
                            elif mt == "MessageMediaPhoto":
                                photo = True
                        if doc is not None or photo:
                            name = ""
                            if doc is not None:
                                for att in getattr(doc, "attributes", []) or []:
                                    if type(att).__name__ == "DocumentAttributeFilename":
                                        name = (getattr(att, "file_name", "") or "").strip()
                            if not name:
                                name = (getattr(mm, "message", "") or "").strip()[:80] or f"msg-{mid}"
                            dt = getattr(mm, "date", None)
                            files.append({"msg_id": mid, "name": name, "size": (getattr(doc, "size", 0) if doc is not None else 0) or 0,
                                          "date": (int(dt.timestamp()) if dt is not None and hasattr(dt, "timestamp") else int(getattr(mm, "date", 0) or 0))})
                        seen += 1
                    ids = [getattr(mm, "id", 0) for mm in batch if getattr(mm, "id", 0) != t.id]
                    if not ids:
                        break
                    offset_id = min(ids)
                    if seen >= 3000:
                        break
            except Exception as x:
                print(f"  topic {t.id} o'qishda xato: {x!r}")
            files.sort(key=lambda f: f["msg_id"])
            inv.append({"topic_id": t.id, "title": title, "closed": bool(getattr(t, "closed", False)), "files": files})
        with open("tool/agent/abyss_inventory.json", "w") as f:
            json.dump(inv, f, ensure_ascii=False, indent=1)
        print(f"== inventar: {len(inv)} mavzu, tool/agent/abyss_inventory.json ga yozildi")
        for it in inv:
            n = len(it["files"])
            sz = sum(f["size"] for f in it["files"]) / 1e6
            chs = set()
            for f in it["files"]:
                mm = re.search(r"chapter\s*[#/]?\s*(\d+)", f["name"], re.I)
                if mm:
                    chs.add(int(mm.group(1)))
            miss = ""
            if chs:
                lo, hi = min(chs), max(chs)
                missing = sorted(set(range(lo, hi + 1)) - chs)
                miss = f", boblar {lo}-{hi}, YO'Q: {missing if missing else 'yoq'}"
            print(f"  topic={it['topic_id']}, fayl={n}, hajm={sz:.0f} MB, {it['title']!r}{miss}")
        await app.stop()

    asyncio.run(main())


def cmd_gdump(spec):
    """Guruh tarixini yig'adi: fayl nomlari, o'lchamlari, captionlar. a1 = {"chat": -100..., "limit": 5000}"""
    import asyncio
    d = json.loads(spec) if isinstance(spec, str) else spec
    chat = int(d["chat"]) if str(d["chat"]).lstrip("-").isdigit() else d["chat"]
    limit = int(d.get("limit") or 5000)
    from pyrogram import Client
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        names = {}
        caps = {}
        total_files = 0
        total_size = 0
        n = 0
        async for m in app.get_chat_history(chat, limit=limit):
            n += 1
            doc = getattr(m, "document", None) or getattr(m, "video", None) or getattr(m, "audio", None)
            if doc is None:
                continue
            name = (getattr(doc, "file_name", "") or "").strip()
            sz = getattr(doc, "file_size", 0) or 0
            total_files += 1
            total_size += sz
            if name:
                names[name] = names.get(name, 0) + 1
            c = (getattr(m, "caption", None) or getattr(m, "text", "") or "").strip()
            if c:
                caps[c] = caps.get(c, 0) + 1
        print(f"xabarlar: {n}, fayllar: {total_files}, jami hajm: {total_size/1e6:.1f} MB")
        print(f"unikal nomlar: {len(names)}, unikal captionlar: {len(caps)}")
        print("== unikal fayl nomlari:")
        for k in sorted(names)[:400]:
            print(f"  {names[k]}x | {k}")
        print("== unikal captionlar:")
        for k in sorted(caps)[:200]:
            print(f"  {caps[k]}x | {k[:120]}")
        await app.stop()

    asyncio.run(main())


def cmd_groupinfo(spec):
    """Guruh haqida to'liq ma'lumot: forum mavzulari, oxirgi xabarlar, fayllar. a1 = {"chat": -1003454329372}"""
    import asyncio
    d = json.loads(spec) if isinstance(spec, str) else spec
    c = str(d["chat"]).strip()
    chat = int(c) if c.lstrip("-").isdigit() else c
    from pyrogram import Client
    api_id = int(os.environ["TG_API_ID"])

    async def main():
        app = Client("tg_session", api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        try:
            n = 0
            async for _ in app.get_dialogs(limit=1000):
                n += 1
        except Exception:
            pass
        try:
            ch = await app.get_chat(chat)
            print(f"guruh: id={ch.id}, type={ch.type}, title={ch.title!r}, forum={getattr(ch, 'is_forum', None)}, a'zolar={getattr(ch, 'members_count', '?')}")
        except Exception as x:
            print(f"get_chat XATO: {x!r}")
            await app.stop()
            return
        try:
            topics = []
            async for t in app.get_forum_topics(chat):
                topics.append(t)
            print(f"mavzular: {len(topics)}")
            for t in topics[:30]:
                print(f"  mavzu id={t.id}, {t.title!r}")
        except Exception as x:
            print(f"mavzular o'qilmadi: {x!r}")
        try:
            cnt = 0
            async for m in app.get_chat_history(chat, limit=8):
                v = m.video or m.document or m.photo
                nm = getattr(v, "file_name", "") if v else ""
                mq = "bor" if v else "yoq"
                print(f"  xabar id={m.id}, media={mq}, fayl={nm[:40]}")
                cnt += 1
            print(f"oxirgi {cnt} xabar ko'rildi")
        except Exception as x:
            print(f"tarix XATO: {x!r}")
        await app.stop()

    asyncio.run(main())


def cmd_orcopy(spec):
    """Kanaldagi video xabarlarini FAYLLAR KANALIGA (ci/TG_CHANNEL_ID) asosiy akkaunt
    bilan copy_message qilib, qismning asl videosi sifatida kodlash navbati boshiga qo'yadi.

    a1 = [{"chat": -1003742937836, "msg": 189, "target": "5/1/126"}, ...]
    Har xabar o'lchami/davomiyligi chop etiladi (tekshirish uchun).
    """
    import asyncio
    items = json.loads(spec) if isinstance(spec, str) else spec
    to_chat = int(open("ci/TG_CHANNEL_ID").read().strip() or 0)
    if not to_chat:
        raise SystemExit("ci/TG_CHANNEL_ID bo'sh")
    from pyrogram import Client
    api_id = 0
    import sqlite3
    try:
        c = sqlite3.connect("file:tool/agent/tg_session.session?mode=ro", uri=True)
        api_id = int(c.execute("SELECT api_id FROM sessions").fetchone()[0] or 0)
        c.close()
    except Exception:
        pass
    api_id = api_id or int(os.environ["TG_API_ID"])
    sess = "tg_session"

    async def main():
        app = Client(sess, api_id=api_id, api_hash=os.environ["TG_API_HASH"], workdir="tool/agent", no_updates=True)
        await app.start()
        try:
            n = 0
            async for _ in app.get_dialogs(limit=1000):
                n += 1
            print(f"dialoglar: {n}")
        except Exception as x:  # noqa: BLE001
            print(f"dialoglar xato: {x!r}")
        for it in items:
            c = str(it["chat"]).strip()
            chat = int(c) if c.lstrip("-").isdigit() else c
            msg, target = int(it["msg"]), it["target"]
            try:
                try:
                    m = await app.get_messages(chat, msg)
                except Exception as x:  # noqa: BLE001
                    print(f"{target}: kanal keshda topilmadi ({x!r}) — dialoglar chuqurroq isitiladi")
                    async for _ in app.get_dialogs(limit=0):
                        pass
                    m = await app.get_messages(chat, msg)
                v = m.video or getattr(m, "document", None)
                w = getattr(v, "width", 0) or 0
                h = getattr(v, "height", 0) or 0
                size = getattr(v, "file_size", 0) or 0
                dur = getattr(v, "duration", 0) or 0
                print(f"{target}: manba {w}x{h}, {size / 1048576:.1f} MB, {dur / 60:.1f} daqiqa")
                new = await app.copy_message(to_chat, chat, msg)
                d = bridge("orireg", {"target": target, "msg_id": new.id, "height": int(h or 0)})
                print(f"{target}: fayllar kanaliga msg={new.id} ->", json.dumps(d, ensure_ascii=False)[:300])
            except Exception as x:  # noqa: BLE001
                print(f"{target}: XATO {x!r}")
        await app.stop()

    asyncio.run(main())


def cmd_vdvideo(spec):
    """AniPeak (yoki boshqa) TAYYOR videoni QAYTA KODLASHSSIZ vd omborga qo'shish.

    a1 = JSON massiv: [{url, name, anime, season, ep, quality, title?, intros?[]}]
    Har fayl: yuklab olinadi -> yangi AES-128-CTR kalit -> `epizod_db` qatori (url/size/key)
    -> 18 MiB shifrlangan bo'laklarga bo'linib R2 ga (`vdlib.stage_file`); bo'laklarni
    Telegram'ga worker o'zi (`vdstore.yml`) saqlaydi.
    """
    from pathlib import Path
    import secrets
    import tempfile
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "vd"))
    import vdlib  # noqa: PLC0415
    for it in spec:
        url = it["url"]
        name = it["name"]
        dst = Path(tempfile.gettempdir()) / ("vd_" + name)
        print(f"== yuklab olinmoqda: {name} <- {url[:80]}")
        n = download_to_file(url, dst)
        print(f"   hajm: {n} bayt")
        key = secrets.token_hex(16)
        payload = {"anime_id": it["anime"], "season_id": it["season"], "epizod_number": it["ep"],
                   "epizod_name": it.get("title", ""), "quality": it["quality"],
                   "url": name, "size": n, "key": key}
        for i, v in enumerate(it.get("intros") or [], 1):
            if v:
                payload[f"intro_{i}"] = str(v)
        d = bridge("epadd", payload)
        print("   epadd:", json.dumps(d, ensure_ascii=False)[:250])
        if not d.get("ok"):
            raise SystemExit("epadd ishlamadi")
        st = vdlib.stage_file(dst, name, key,
                              progress=lambda c, t: print(f"   bo'lak {c}/{t}") if (c % 4 == 0 or c == t) else None)
        print(f"   stage: {st}")
        try:
            dst.unlink()
        except OSError:
            pass


def cmd_siteprobe(url):
    # Tashqi saytni runner'dan tekshirish: holat, sarlavha, HTML belgilari.
    import re as _re
    hdrs = {"User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36",
            "Accept": "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8",
            "Accept-Language": "en-US,en;q=0.9"}
    for path in [url, url.rstrip('/') + '/ajax/anime/search?keyword=naruto']:
        try:
            req = urllib.request.Request(path, headers=hdrs)
            with urllib.request.urlopen(req, timeout=20) as r:
                body = r.read(600000).decode('utf-8', 'replace')
                m = _re.search(r'<title>(.*?)</title>', body, _re.S)
                print(f"== {path}\n  HTTP {r.status} {r.headers.get('Content-Type','')}")
                print("  title:", (m.group(1).strip()[:120] if m else '-'))
                print("  boshlanish:", body[:300].replace('\n', ' ')[:300])
                if '/watch/' in path:
                    import re as _re2
                    pats = ['iframe', 'embed', 'm3u8', '.mp4', 'player', 'ajax', 'api', 'fetch(']
                    for p in pats:
                        hits = [m2.group(0)[:160] for m2 in _re2.finditer(r'[^\"\'<>]*' + _re2.escape(p) + r'[^\"\'<>]*', body)][:6]
                        if hits:
                            print(f"  [{p}]:")
                            for h in hits:
                                print("    ", h.strip()[:160])
        except Exception as e:  # noqa: BLE001
            print(f"== {path}\n  XATO: {repr(e)[:200]}")


def cmd_peakq(q, ep_num):
    # AniPeak: qidiruv -> 1-fasl -> N-qism -> XOM video ro'yxati (fast belgisi bor-yo'qligi).
    d = bridge("peak_search", {"q": q, "page": 1})
    items = d.get("items") or []
    if not items:
        raise SystemExit(f"AniPeak'da '{q}' topilmadi")
    it = items[0]
    print(f"anime: {it.get('name')} ({it.get('year')}) uuid={it['uuid']}")
    d = bridge("peak_seasons", {"uuid": it["uuid"]})
    seasons = d.get("seasons") or []
    if not seasons:
        raise SystemExit("fasl topilmadi")
    # "-fasl" kabi nomlanmagan/axlat fasllar 404 beradi — eng ko'p qismli faslni tanlaymiz.
    sl = max(seasons, key=lambda s: s.get("count") or 0)
    print(f"fasl: {sl.get('label')} uuid={sl['uuid']} (qismlar={sl.get('count')})")
    d = bridge("peak_episodes", {"uuid": sl["uuid"]})
    eps = d.get("episodes") or d.get("items") or []
    if not eps:
        raise SystemExit("qismlar topilmadi")
    n = int(ep_num or 1)
    ep = next((e for e in eps if int(e.get("num") or 0) == n), None) or eps[0]
    print(f"qism: {ep.get('num')} uuid={ep['uuid']}")
    d = bridge("peak_video", {"uuid": ep["uuid"]})
    print(json.dumps(d.get("videos") or d, ensure_ascii=False)[:4000])


def cmd_peakspeed(q, ep_num):
    # AniPeak 720p URL'ining real yuklash tezligi (30 MB Range bilan).
    import time
    d = bridge("peak_search", {"q": q, "page": 1})
    items = d.get("items") or []
    if not items:
        raise SystemExit("topilmadi")
    it = items[0]
    d = bridge("peak_seasons", {"uuid": it["uuid"]})
    sl = max((d.get("seasons") or [None]), key=lambda s: (s or {}).get("count") or 0)
    d = bridge("peak_episodes", {"uuid": sl["uuid"]})
    eps = d.get("episodes") or d.get("items") or []
    n = int(ep_num or 1)
    ep = next((e for e in eps if int(e.get("num") or 0) == n), None) or eps[0]
    d = bridge("peak_video", {"uuid": ep["uuid"]})
    vids = d.get("videos") or []
    v = next((x for x in vids if x.get("quality") == "720P"), vids[0] if vids else None)
    if not v:
        raise SystemExit("video yo'q")
    print(f"label={v.get('label')} group={v.get('group')} quality={v.get('quality')} size={v.get('size', {}).get('format')}")
    print(f"url: {v['url'][:90]}...")
    t0 = time.time()
    req = urllib.request.Request(v["url"], headers={
        "Range": "bytes=0-31457279",
        "User-Agent": "Mozilla/5.0 (Linux; Android 13) AppleWebKit/537.36 Chrome/120 Mobile Safari/537.36",
        "Referer": "https://rust.ohya.men/",
    })
    with urllib.request.urlopen(req, timeout=120) as r:
        total = 0
        while True:
            chunk = r.read(1 << 20)
            if not chunk:
                break
            total += len(chunk)
    dt = time.time() - t0
    print(f"yuklandi: {total / 1048576:.1f} MB / {dt:.1f} s = {total / 1048576 / dt:.1f} MB/s (HTTP {r.status})")


def cmd_epq(jwt, slug, nums, season=None):
    # AniBla fasllari
    ss = anibla(f"seasons/{enc(slug)}")
    seasons = ss.get("data", [])
    if isinstance(seasons, dict):
        seasons = seasons.get("rows", [])
    print("Fasllar:", [(s.get("slug"), (s.get("uz") or {}).get("title")) for s in seasons])
    sl = season or (seasons[0].get("slug") if seasons else "")
    want = [int(x) for x in nums.split(",") if x.strip().isdigit()]
    eps = anibla(f"episodes/{enc(slug)}/{enc(sl)}?view=compact")
    epr = eps.get("data", [])
    if isinstance(epr, dict):
        epr = epr.get("rows", [])
    print(f"Fasl '{sl}': {len(epr)} qism")
    by_num = {}
    for e in epr:
        n = e.get("number") or e.get("episode_number")
        if n is None:
            try:
                n = int(str(e.get("slug", "")).strip("-epq"))
            except ValueError:
                continue
        by_num[int(n)] = e.get("slug")
    for n in want:
        es = by_num.get(n)
        if not es:
            print(f"#{n}: AniBla'da YO'Q")
            continue
        row = {"n": n, "slug": es}
        try:
            det = anibla(f"episodes/{enc(slug)}/{enc(sl)}/{enc(es)}", jwt)
            row["video"] = (det.get("data") or {}).get("video", "")
        except Exception as x:  # noqa: BLE001
            row["err"] = repr(x)
        if row.get("video"):
            sep = "&" if "?" in row["video"] else "?"
            try:
                c, t = http(row["video"] + sep + "format=api")
                master = (json.loads(t).get("file") or "")
                row["master"] = urllib.parse.urljoin(row["video"], master) if master else ""
                if row["master"]:
                    c2, m3u = http(row["master"])
                    res = sorted({int(m.group(1)) for m in re.finditer(r"RESOLUTION=(\d+)x(\d+)", m3u.decode(errors="replace"))}, reverse=True)
                    row["sifatlar"] = [f"{h}p" for h in res]
            except Exception as x:  # noqa: BLE001
                row["err"] = repr(x)
        print(json.dumps(row, ensure_ascii=False))


def cmd_show(jwt, slug, season=None):
    ss = anibla(f"seasons/{enc(slug)}")
    seasons = ss.get("data", [])
    if isinstance(seasons, dict):
        seasons = seasons.get("rows", [])
    print("== Fasllar:", json.dumps(seasons, ensure_ascii=False)[:2000])
    sl = season or (seasons[0].get("slug") if seasons else "")
    eps = anibla(f"episodes/{enc(slug)}/{enc(sl)}?view=compact")
    epr = eps.get("data", [])
    if isinstance(epr, dict):
        epr = epr.get("rows", [])
    print(f"== Fasl '{sl}': {len(epr)} qism")
    out = []
    for e in epr:
        row = {"n": e.get("number") or e.get("episode_number"), "slug": e.get("slug"), "name": e.get("name")}
        try:
            det = anibla(f"episodes/{enc(slug)}/{enc(sl)}/{enc(e['slug'])}", jwt)
            dv = det.get("data", {})
            row["video"] = dv.get("video", "")
        except SystemExit as x:
            row["err"] = str(x)
        except Exception as x:  # noqa: BLE001
            row["err"] = repr(x)
        if row.get("video"):
            sep = "&" if "?" in row["video"] else "?"
            try:
                c, t = http(row["video"] + sep + "format=api")
                master = json.loads(t).get("file", "")
                row["master"] = urllib.parse.urljoin(row["video"], master) if master else ""
            except Exception as x:  # noqa: BLE001
                row["err"] = f"m3u8: {x!r}"
        out.append(row)
        print(json.dumps(row, ensure_ascii=False))


def cmd_queue(jwt, payload):
    items = json.loads(payload)
    ok_n = 0
    for it in items:
        d = bridge("queue", it)
        if d.get("ok"):
            ok_n += 1
        else:
            print("XATO:", json.dumps(it, ensure_ascii=False), "->", json.dumps(d, ensure_ascii=False))
    print(f"navbatga qo'yildi: {ok_n}/{len(items)}")
    d = bridge("status", {})
    print("holat:", json.dumps(d, ensure_ascii=False)[:1500])


if __name__ == "__main__":
    mode = sys.argv[1] if len(sys.argv) > 1 else "probe"
    jwt = os.environ.get("ANIBLA_JWT", "").strip()
    # UZ: secret yo'q yoki ombordagi token eskigan bo'lsa — bazadagi token
    # (`app_config.anibla_token`, panel bot "Token ulash" yozgan). Qiymat
    # CHOP ETILMAYDI, faqat muddati aytiladi.
    if not jwt or ((_jwt_exp(jwt) or 0) * 1000) <= time.time() * 1000:
        t = _db_token()
        if t:
            jwt = t
            print(f"JWT manba: baza (exp={_jwt_exp(t)})")
        elif jwt:
            print(f"JWT: ombordagi token eskigan (exp={_jwt_exp(jwt)})")
    a1 = sys.argv[2] if len(sys.argv) > 2 else ""
    a2 = sys.argv[3] if len(sys.argv) > 3 else ""
    a3 = sys.argv[4] if len(sys.argv) > 4 else ""
    if mode == "probe":
        cmd_probe(jwt, a1)
    elif mode == "show":
        cmd_show(jwt, a1, a2 or None)
    elif mode == "epq":
        cmd_epq(jwt, a1, a2, a3 or None)
    elif mode == "peakq":
        cmd_peakq(a1, a2)
    elif mode == "siteprobe":
        cmd_siteprobe(a1)
    elif mode == "peakspeed":
        cmd_peakspeed(a1, a2)
    elif mode == "batch":
        cmd_batch(jwt, a1, a2, a3)
    elif mode == "checkdur":
        cmd_checkdur(jwt, a1, a2)
    elif mode == "unqueue":
        cmd_unqueue(a1)
    elif mode == "jobkill":
        cmd_jobkill(a1)
    elif mode == "clean":
        cmd_clean(a1)
    elif mode == "purge":
        cmd_purge(a1, a2)
    elif mode == "meta":
        cmd_meta(jwt, a1)
    elif mode == "vidtest":
        cmd_vidtest(jwt, a1)
    elif mode == "moviekeys":
        cmd_moviekeys(jwt, a1)
    elif mode == "addanime":
        cmd_addanime(jwt, a1, a2, a3)
    elif mode == "addseries":
        cmd_addseries(jwt, a1, a2, a3)
    elif mode == "animeupd":
        cmd_animeupd(a1, a2)
    elif mode == "filmadd":
        cmd_filmadd(jwt, a1, a2)
    elif mode == "delseason":
        # Bo'lim(lar)ni FAQAT BAZADAN o'chirish: a1="anime/season anime/season ..." (fayllar tegmaydi).
        for part in (a1 or "").replace(",", " ").split():
            q = part.split("/")
            d = bridge("delseason", {"anime_id": int(q[0]), "season_id": int(q[1])})
            print(f"== delseason {part}", json.dumps(d, ensure_ascii=False)[:300])
    elif mode == "delanime":
        d = bridge("delanime", {"anime_id": int(a1)})
        print(json.dumps(d, ensure_ascii=False)[:300])
    elif mode == "wfoff":
        cmd_wfoff(a1, a2)
    elif mode == "reposter":
        cmd_reposter(a1)
    elif mode == "imgprobe":
        cmd_imgprobe(a1)
    elif mode == "sessprobe":
        cmd_sessprobe(a1)
    elif mode == "tmaprobe":
        cmd_tmaprobe(a1)
    elif mode == "wipaanime":
        cmd_wipaanime(a1)
    elif mode == "wipeall":
        cmd_wipeall(a1)
    elif mode == "wipeanime":
        cmd_wipeanime(a1)
    elif mode == "g2all":
        cmd_g2all(a1)
    elif mode == "g2dispatch":
        cmd_g2dispatch(a1, a2)
    elif mode == "g2runs":
        cmd_g2runs(a1, a2)
    elif mode == "first":
        cmd_first(jwt, a1, a2)
    elif mode == "wipeseason":
        cmd_wipeseason(a1, a2)
    elif mode == "qeps":
        cmd_qeps(jwt, a1, a2)
    elif mode == "orcopy":
        cmd_orcopy(a1)
    elif mode == "vdl":
        cmd_vdl(a1)
    elif mode == "vdcheck":
        cmd_vdcheck(a1)
    elif mode == "orireg":
        cmd_orireg(a1)
    elif mode == "botmsgs":
        cmd_botmsgs(a1)
    elif mode == "wdiag":
        cmd_wdiag(a1)
    elif mode == "chfind":
        cmd_chfind(a1)
    elif mode == "chatlist":
        cmd_chatlist(a1)
    elif mode == "abysssync":
        from abyss_sync import run as abyss_run
        abyss_run(a1)
    elif mode == "tfiles":
        cmd_tfiles(a1)
    elif mode == "topics":
        cmd_topics(a1)
    elif mode == "gdump":
        cmd_gdump(a1)
    elif mode == "findgroup":
        cmd_findgroup(a1)
    elif mode == "groupinfo":
        cmd_groupinfo(a1)
    elif mode == "kickinfo":
        cmd_kickinfo(a1)
    elif mode == "msgcheck":
        cmd_msgcheck(a1)
    elif mode == "requeue":
        cmd_requeue(a1)
    elif mode == "prior":
        cmd_prior(a1)
    elif mode == "encq":
        d = bridge("encq", {"targets": json.loads(a1)})
        print(json.dumps(d, ensure_ascii=False)[:3000])
    elif mode == "sql":
        cmd_sql(a1)
    elif mode == "search":
        cmd_search(a1)
    elif mode == "sqlall":
        cmd_sqlall(a1)
    elif mode == "fixanime":
        cmd_fixanime(a1)
    elif mode == "posterfix":
        cmd_posterfix(a1, a2)
    elif mode == "imgtest":
        cmd_imgtest(a1)
    elif mode == "apiget":
        cmd_apiget(a1)
    elif mode == "postdiag":
        cmd_postdiag(jwt, a1, a2)
    elif mode == "vdround":
        cmd_vdround(a1)
    elif mode == "posterurl":
        cmd_posterurl(a1, a2)
    elif mode == "sinfo":
        cmd_sinfo(jwt, a1)
    elif mode == "addseason":
        cmd_addseason(jwt, a1, a2)
    elif mode == "addbolim":
        cmd_addbolim(jwt, a1, a2, a3)
    elif mode == "addanimeonly":
        cmd_addanimeonly(jwt, a1, a2, a3)
    elif mode == "botuptest":
        cmd_botuptest(a1)
    elif mode == "seasonupd":
        # Bo'lim maydonlarini yangilash: arg1 = JSON (masalan {"anime_id":7,"season_id":2,"yili":"2007"}).
        d = bridge("season_upd", json.loads(a1 or "{}"))
        print("season_upd:", json.dumps(d, ensure_ascii=False)[:300])
    elif mode == "chk":
        cmd_chk(a1, a2)
    elif mode == "scan":
        cmd_scan(a1)
    elif mode == "netprobe":
        # Tashqi saytni tekshirish: netprobe <url> [deep-url]
        cmd_netprobe(a1, a2)
    elif mode == "browserprobe":
        test_download = (a3.strip().lower() in ("download", "test-download", "yuklab"))
        cmd_browserprobe(a1, test_download)
    elif mode == "tgclean":
        cmd_tgclean()
    elif mode == "dialogs":
        cmd_dialogs()
    elif mode == "topics":
        # Forum mavzulari: arg1 = chat id (masalan -1004370181721), vergul bilan bir nechta ham bo'ladi.
        for cid in (a1 or "").split(","):
            cid = cid.strip()
            if cid:
                print(f"== chat {cid}")
                cmd_topics(int(cid))
    elif mode == "mangascan":
        # Mavzular katalogi: arg1 = chat id, arg2 = mavzu id'lari (vergul bilan).
        cmd_mangascan(int(a1), [int(x) for x in (a2 or "").split(",") if x.strip()])
    elif mode == "jobs":
        d = bridge("jobs", {"like": a1, "limit": 200})
        for r in d.get("rows", []):
            print(f"#{r['id']} {r['state']:8} {r['target']:12} {r['caption'][:45]}")
    elif mode == "movie":
        cmd_movie(jwt, a1, a2)
    elif mode == "adump":
        cmd_adump(jwt, a1)
    elif mode == "vprobe":
        cmd_vprobe(jwt, a1)
    elif mode == "ssbot":
        cmd_ssbot(a1)
    elif mode == "ssfix":
        cmd_ssfix(a1)
    elif mode == "frcheck":
        cmd_frcheck(a1)
    elif mode == "chrecent":
        cmd_chrecent(a1)
    elif mode == "abyssup":
        cmd_abyssup(a1)
    elif mode == "drvls":
        cmd_drvls(a1)
    elif mode == "abyssscan":
        cmd_abyssscan(a1)
    elif mode == "udel":
        cmd_udel(a1)
    elif mode == "upost":
        cmd_upost(a1)
    elif mode == "slidepost":
        cmd_slidepost(a1)
    elif mode == "info":
        aid = int(a1 or 0)
        d = bridge("empty", {"anime_id": aid})
        print("== bo'sh qismlar:", json.dumps(d, ensure_ascii=False)[:6000])
    elif mode == "get":
        # Worker API'sidan o'qish: a1 = yo'l (masalan "/api/epizods/5/1").
        c, t = http(API_BASE.rstrip("/") + (a1 or "/"))
        safe = t.decode(errors="replace").replace("##[", "# [").replace("::", ": :")
        print(f"== GET {a1} HTTP {c}\n{safe[:8000]}")
    elif mode == "peakdiscover":
        # AniPeak aniqlash: a1 = qidiruv. Qidiruv -> barcha fasllar -> qismlar -> xom qism + videolar.
        q = a1 or ""
        d = bridge("peak_search", {"q": q, "page": 1})
        items = d.get("items") or []
        print(f"== qidiruv '{q}': {len(items)} ta")
        for it in items[:8]:
            print(f"  {it.get('name')} | {it.get('name_en')} | {it.get('year')} | uuid={it.get('uuid')} | img={it.get('img')}")
        if not items:
            raise SystemExit("topilmadi")
        it = items[0]
        d = bridge("peak_seasons", {"uuid": it["uuid"]})
        seasons = d.get("seasons") or []
        print(f"== fasllar ({len(seasons)}):", json.dumps(seasons, ensure_ascii=False))
        for sl in seasons:
            d = bridge("peak_episodes", {"uuid": sl["uuid"]})
            eps = d.get("episodes") or []
            print(f"  fasl {sl.get('label')}: {len(eps)} qism | {json.dumps(eps[:3], ensure_ascii=False)}")
        if seasons:
            d = bridge("peak_episodes", {"uuid": seasons[0]["uuid"]})
            eps = d.get("episodes") or []
            if eps:
                ep = eps[0]
                d = bridge("peak_ep", {"uuid": ep["uuid"]})
                print("== 1-qism xom data:", json.dumps(d.get("data") or d, ensure_ascii=False)[:3500])
    elif mode == "peakep":
        # a1 = qism uuid — xom data (intro/opening vaqtlari)
        d = bridge("peak_ep", {"uuid": a1 or ""})
        print("== data:", json.dumps(d.get("data") or d, ensure_ascii=False)[:5000])
    elif mode == "peakeps":
        # a1 = fasl uuid — qismlar ro'yxati (raqam | nom | uuid)
        d = bridge("peak_episodes", {"uuid": a1 or ""})
        eps = d.get("episodes") or []
        print(f"== qismlar: {len(eps)}")
        if eps:
            print("== namuna qism:", json.dumps(eps[0], ensure_ascii=False)[:400])
        for e in eps:
            print(f"  {e.get('num')} | {e.get('title')} | {e.get('uuid')}")
        if a2:
            print("== sql:", json.dumps(bridge("sqlq", {"q": a2}), ensure_ascii=False)[:1200])
    elif mode == "peakseries":
        # a1 = serial uuid — janrlar, studiya, turi, synopsis
        d = bridge("peak_series", {"uuid": a1 or ""})
        v = d.get("data") or {}
        print("== nom:", v.get("name"), "|", v.get("name_en"), "|", v.get("year"))
        print("== janrlar:", [g.get("name") for g in (v.get("genres") or [])])
        print("== studiya:", [g.get("name") for g in (v.get("studios") or [])])
        print("== turi:", (v.get("type") or {}).get("name"))
        print("== synopsis:", (v.get("synopsis") or "")[:1200])
    elif mode == "peakqueue":
        # a1 = fasl uuid; a2 = "anime_sub/anime_dub"; a3 = qismlar ("1-26" yoki "1,3,5"; bo'sh = hammasi).
        # Har qism AniPeak'dan ENG BALAND sifat bilan navbatga tushadi (sub -> HSUB, dub -> DUB).
        d = bridge("peak_episodes", {"uuid": a1 or ""})
        eps = d.get("episodes") or []
        a = (a2 or "").split("/")
        sub = int(a[0]) if a and a[0].strip() else 0
        dub = int(a[1]) if len(a) > 1 and a[1].strip() else 0
        want = set()
        for part in (a3 or "").split(","):
            part = part.strip()
            if not part:
                continue
            if "-" in part:
                x, y = part.split("-")
                want.update(range(int(x), int(y) + 1))
            else:
                want.add(int(part))
        ok_n, bad = 0, []
        for e in eps:
            num = e.get("num")
            if want and num not in want:
                continue
            for aid, grp in ((sub, "HSUB"), (dub, "DUB")):
                if not aid:
                    continue
                try:
                    r = bridge("queue", {"target": f"{aid}/1/{num}",
                                         "anipeak": {"uuid": e.get("uuid") or "", "group": grp, "h": 0}})
                except Exception as ex:  # noqa: BLE001
                    bad.append(f"{num}/{grp}: {ex}")
                    continue
                if r.get("ok"):
                    ok_n += 1
                else:
                    bad.append(f"{num}/{grp}: {r.get('error') or r}")
        print(f"== qismlar: {len(eps)} | navbatga qo'yildi: {ok_n}")
        if bad:
            print("== XATO:", json.dumps(bad[:10], ensure_ascii=False))
    elif mode == "acts":

        # a1 = JSON ro'yxat — ketma-ket bridge amallari (har biri {"act": ...}).
        for it in json.loads(a1):
            d = bridge(it.get("act") or "", it)
            print(f"== {it.get('act')} ->", json.dumps(d, ensure_ascii=False)[:600], flush=True)
    elif mode == "act":
        # Xom bridge amali: a1 = JSON (masalan {"act":"anime","name":"...","translator_id":2})
        body = json.loads(a1)
        d = bridge(body.get("act") or "", body)
        print("== act", json.dumps(d, ensure_ascii=False)[:1500])
    elif mode == "gh2fail":
        # Log yuklash: GitHub imzolangan URL'ga 302 qiladi; `Authorization` u yerga uzatilmaydi.
        def job_logs(api_url, hdr):
            class _NoRedir(urllib.request.HTTPRedirectHandler):
                def redirect_request(self, *a, **k):
                    return None
            loc = ""
            try:
                with urllib.request.build_opener(_NoRedir).open(
                        urllib.request.Request(api_url, headers=hdr), timeout=60) as r:
                    loc = r.headers.get("Location") or ""
            except urllib.error.HTTPError as e:
                loc = e.headers.get("Location") or ""
            if not loc:
                return ""
            with urllib.request.urlopen(
                    urllib.request.Request(loc, headers={"User-Agent": "arumediatv-agent"}),
                    timeout=120) as r:
                return r.read().decode(errors="replace")
        # Ikkinchi akkaunt repo'sidagi run'lar: `arg1` bo'sh -> oxirgi 3 run va qadamlar;
        # `arg1` = run id -> shu running yiqilgan job logi (oxiri).
        tok = os.environ.get("GH2", "")
        if not tok:
            raise SystemExit("GH2 bo'sh — gh2.enc ochilmadi")
        repo = os.environ.get("GH2_REPO", "aniraxuzuser/avtoencode")
        g = {"Authorization": f"Bearer {tok}", "Accept": "application/vnd.github+json"}
        want = (a1 or "").strip()
        if not want:
            c, t = http(f"https://api.github.com/repos/{repo}/actions/runs?per_page=3", headers=g)
            for r0 in json.loads(t).get("workflow_runs") or []:
                print(f"run {r0['id']} [{r0.get('name')}] {r0['status']}/{r0.get('conclusion')} {r0.get('created_at')}")
                c2, t2 = http(f"https://api.github.com/repos/{repo}/actions/runs/{r0['id']}/jobs", headers=g)
                for j in json.loads(t2).get("jobs") or []:
                    print(f"  job {j['id']} {j.get('name')}: {j.get('conclusion')}")
                    for st in j.get("steps") or []:
                        print(f"    {st.get('number')}. {st.get('name')}: {st.get('status')}/{st.get('conclusion')}")
        else:
            c, t = http(f"https://api.github.com/repos/{repo}/actions/runs/{want}/jobs", headers=g)
            for j in json.loads(t).get("jobs") or []:
                if (j.get("conclusion") or "") != "failure":
                    continue
                t2 = job_logs(f"https://api.github.com/repos/{repo}/actions/jobs/{j['id']}/logs", g)
                lines = t2.splitlines()
                print(f"== job {j['name']} log oxiri ({len(lines)} qator):")
                print("\n".join(lines[-60:]))
    elif mode == "vdimport":
        # Ikkinchi akkauntdagi (`aniraxuzuser/avtoencode`) `vdimport.yml` ni ishga tushirib kuzatadi.
        tok = os.environ.get("GH2", "")
        if not tok:
            raise SystemExit("GH2 bo'sh — gh2.enc ochilmadi")
        repo = os.environ.get("GH2_REPO", "aniraxuzuser/avtoencode")
        g = {"Authorization": f"Bearer {tok}", "Accept": "application/vnd.github+json"}
        c, t = http(f"https://api.github.com/repos/{repo}/actions/workflows/vdimport.yml/dispatches",
                    "POST", body={"ref": "main", "inputs": {"spec": a1}}, headers=g)
        print(f"dispatch -> HTTP {c}")
        if c not in (201, 204):
            raise SystemExit("dispatch ishlamadi")
        run_id = 0
        for _ in range(24):
            time.sleep(10)
            c, t = http(f"https://api.github.com/repos/{repo}/actions/workflows/vdimport.yml/runs?per_page=1", headers=g)
            runs = json.loads(t).get("workflow_runs") or []
            if not runs:
                continue
            r0 = runs[0]
            run_id = r0["id"]
            print(f"run {run_id}: {r0['status']} / {r0.get('conclusion')}")
            if r0.get("status") == "completed":
                break
        if not run_id:
            raise SystemExit("run topilmadi")
        c, t = http(f"https://api.github.com/repos/{repo}/actions/runs/{run_id}/jobs", headers=g)
        for j in json.loads(t).get("jobs") or []:
            for st in j.get("steps") or []:
                print(f"  {st.get('name')}: {st.get('status')}/{st.get('conclusion')}")
    elif mode == "peakadd":
        # a1 = JSON — anime(lar) + bo'lim(lar) yaratish (posterlar vd omborga)
        cmd_peakadd(json.loads(a1))
    elif mode == "vdposter":
        # a1 = tashqi rasm URL, a2 = prefiks (anime|season) — vd omborga yuklab, bare nom qaytaradi.
        print("== poster:", _vd_poster(a1, a2 or "anime"))
    elif mode == "vdvideo":
        # a1 = JSON: tayyor videolarni qayta kodlashsiz qo'shish (18 MiB bo'laklar).
        cmd_vdvideo(json.loads(a1))
    elif mode == "voices":
        # Ovoz guruhi diagnostikasi: a1="anime/season" — server qaytargan `voices` ko'rinishi.
        q = (a1 or "").split("/")
        d = bridge("voices", {"anime_id": int(q[0]), "season_id": int(q[1])})
        print("== guruh:", d.get("group"))
        for e in d.get("episodes", []):
            vs = e.get("voices") or []
            print(f"  {e.get('epizod_number')}-qism (id={e.get('epizod_id')}): {len(vs)} ta boshqa ovoz")
            for v in vs:
                print(f"     - {v.get('tr_name')!r} tr_id={v.get('tr_id')} epizod_id={v.get('epizod_id')}"
                      f" num={v.get('epizod_number')} free={v.get('free')} 720p={str(v.get('url_720p'))[:36]}")
    elif mode == "link":
        # Ovoz guruhi: a1="anime/season", a2="anime/season" — ikkalasi bitta gid ostida.
        p = (a1 or "").split("/")
        q = (a2 or "").split("/")
        d = bridge("link", {"anime_id": int(p[0]), "season_id": int(p[1]),
                            "twin_anime_id": int(q[0]), "twin_season_id": int(q[1])})
        print("== link", json.dumps(d, ensure_ascii=False)[:1000])
    elif mode == "unlink":
        # Ovoz guruhidan chiqarish: a1 (yoki a2) = "anime/season".
        q = (a2 or a1 or "").split("/")
        d = bridge("unlink", {"twin_anime_id": int(q[0]), "twin_season_id": int(q[1])})
        print("== unlink", json.dumps(d, ensure_ascii=False)[:1000])
    elif mode == "kick":
        c, t = http(API_BASE.rstrip("/") + "/api/anibla/kick", "POST", {},
                    {"X-Encode-Token": ET})
        # `::` va `##[` Actions log buyruqlari sifatida yashirilmasin.
        safe = t.decode(errors="replace").replace("##[", "# [").replace("::", ": :")
        print(f"== kick HTTP {c}\n{safe[:6000]}")
    elif mode == "epstat":
        d = bridge("epstat", {"anime_id": int(a1 or 0)})
        rows = d.get("qismlar", [])
        no_quality = [r["n"] for r in rows if not any(r.get("q", []))]
        partial = [r["n"] for r in rows if any(r.get("q", [])) and not all(r.get("q", []))]
        no_kadr = [r["n"] for r in rows if not r.get("kadr")]
        print(f"jami={len(rows)} sifatsiz={no_quality} qisman={partial}")
        print(f"kadrsiz={len(no_kadr)}: {no_kadr[:60]}")
        errs = {}
        for f in d.get("frames_q", []):
            e = (f.get("error") or "")[:90]
            if e:
                errs.setdefault(e, []).append(f.get("epizod_id"))
        for e, ids in errs.items():
            print(f"frames_xato x{len(ids)}: {e} | epizod_id: {ids[:12]}")
        # Namuna qismlar uchun /frames endpointini sinash (ilova shu endpointdan kadrlarni oladi).
        aid = int(a1 or 0)
        sid = int(os.environ.get("EPSTAT_SID", "1"))
        by_n = {r["n"]: r for r in rows}
        samples = [int(x) for x in (a2 or "1,100,328,348,361,365").split(",") if x.strip().isdigit()]
        for n in samples:
            r = by_n.get(n)
            if not r:
                print(f"frames[{n}]: bazada yo'q")
                continue
            try:
                c, t = http(f"{API_BASE.rstrip('/')}/api/epizods/{aid}/{sid}/{r['id']}/frames")
                jpegs = t.count(b"\xff\xd8\xff") if isinstance(t, bytes) else -1
                print(f"frames[{n}] id={r['id']} kadr_bayroq={r.get('kadr')} -> HTTP {c}, {len(t)} bayt, JPEG~{jpegs}")
            except Exception as x:  # noqa: BLE001
                print(f"frames[{n}] id={r['id']} -> xato: {x!r}")
    elif mode == "stat":
        d = bridge("status", {})
        for j in d.get("anibla", [])[:30]:
            cap = (j.get("caption") or "").replace("\n", " / ")
            print(f"#{j.get('id')} {j.get('state'):8} urinish={j.get('attempts')} | {cap} | {(j.get('error') or '')[:100]}")
        print("-- encode:")
        for j in (d.get("encode") or [])[:12]:
            print(f"  {j.get('state') or j.get('status')} | {(j.get('title') or j.get('caption') or '')[:80]}")
    elif mode == "unstick":
        # Ikkinchi akkauntdagi repoda qotgan (25 daqiqadan eski, tugamagan)
        # anibla.yml runlarini bekor qiladi va workflow'ni qayta ishga tushiradi.
        tok = os.environ.get("GH2", "")
        if not tok:
            raise SystemExit("GH2 bo'sh — gh2.enc ochilmadi")
        repo = os.environ.get("GH2_REPO", "aniraxuzuser/avtoencode")
        g = {"Authorization": f"Bearer {tok}", "Accept": "application/vnd.github+json"}
        c, t = http(f"https://api.github.com/repos/{repo}/actions/workflows/anibla.yml/runs?per_page=10", headers=g)
        runs = json.loads(t).get("workflow_runs", [])
        import time as _t
        now = _t.time()
        for r in runs:
            if r.get("status") == "completed":
                continue
            started = r.get("run_started_at") or r.get("created_at") or ""
            age = 0
            if started:
                from datetime import datetime, timezone
                dt = datetime.fromisoformat(started.replace("Z", "+00:00"))
                age = now - dt.timestamp()
            print(f"run {r['id']}: {r['status']}/{r.get('conclusion')} age={int(age)}s")
            # Yuklash 20 MiB qismlar bilan KETMA-KET ketadi — 25 daqiqa juda kam edi
            # (uzun yuklash o'ldirilib, ish boshidan boshlanardi). Run o'zi 200 daqiqada
            # qat'iy tugaydi (`HARD_MIN`), shuning uchun chegara — 210 daqiqa.
            if age > 210 * 60:
                try:
                    c, t = http(f"https://api.github.com/repos/{repo}/actions/runs/{r['id']}/cancel", "POST", headers=g)
                    print(f"  cancel -> HTTP {c}")
                except Exception as x:  # noqa: BLE001
                    print(f"  cancel xato: {x!r}")
                    # 409: GitHub qotgan 'queued' runni bekor qilmaydi — runni O'CHIRISH yordam beradi
                    # (ro'yxatdan yo'qoladi, `gh_workflow_busy` band deb hisoblamaydi).
                    try:
                        c, t = http(f"https://api.github.com/repos/{repo}/actions/runs/{r['id']}", "DELETE", headers=g)
                        print(f"  delete -> HTTP {c}")
                    except Exception as x:  # noqa: BLE001
                        print(f"  delete xato: {x!r}")
        c, t = http(f"https://api.github.com/repos/{repo}/actions/workflows/anibla.yml/dispatches", "POST",
                    {"ref": "main"}, g)
        print(f"dispatch -> HTTP {c}")
    elif mode == "runstop":
        # a1 = run id (yoki vergul bilan bir nechta) — OSILIB qolgan anibla run(lar)ini
        # to'xtatadi va navbat bo'lsa yangi run ochadi. Run bekor qilinsa `on_cancel`
        # ishni navbatga qaytaradi, yangi run esa YANGI kod bilan yuklaydi.
        tok = os.environ.get("GH2", "")
        if not tok:
            raise SystemExit("GH2 bo'sh — gh2.enc ochilmadi")
        repo = os.environ.get("GH2_REPO", "aniraxuzuser/avtoencode")
        h = {"Authorization": f"Bearer {tok}", "Accept": "application/vnd.github+json",
             "User-Agent": "aru-agent", "X-GitHub-Api-Version": "2022-11-28"}
        for rid in [x.strip() for x in (a1 or "").split(",") if x.strip().isdigit()]:
            done = False
            for act in ("cancel", "force-cancel"):
                try:
                    c, t = http(f"https://api.github.com/repos/{repo}/actions/runs/{rid}/{act}", "POST", headers=h)
                except Exception as x:  # noqa: BLE001
                    print(f"run {rid} {act} xato: {x!r}")
                    continue
                print(f"run {rid} {act} -> HTTP {c}")
                if c in (200, 202):
                    done = True
                    break
            if not done:
                try:
                    c, t = http(f"https://api.github.com/repos/{repo}/actions/runs/{rid}", "DELETE", headers=h)
                    print(f"run {rid} delete -> HTTP {c}")
                except Exception as x:  # noqa: BLE001
                    print(f"run {rid} delete xato: {x!r}")
        try:
            c, t = http(f"https://api.github.com/repos/{repo}/actions/workflows/anibla.yml/dispatches",
                        "POST", {"ref": "main"}, h)
            print(f"dispatch -> HTTP {c}")
        except Exception as x:  # noqa: BLE001
            print(f"dispatch xato: {x!r}")
    elif mode == "epri":
        # a1 = "anime/season/epizod_id" — kodlash navbatining ENG BOSHIGA qo'yadi va
        # encode'ni darhol uyg'otadi (`/api/encode/prioritize`). a2="reset" — `done`
        # tozalanadi: BARCHA sifatlar qaytadan kodlanadi.
        a, s_, e = (int(x) for x in (a1 or "").split("/")[:3])
        if (a2 or "").strip().lower() in ("reset", "1", "yes"):
            d = bridge("sqlq", {"q": "UPDATE encode_jobs SET state='queued', done='', attempts=0, error='', "
                                       f"runner='', lease_until=0 WHERE anime_id={a} AND season_id={s_} AND epizod_id={e} "
                                       "AND state<>'running'"})
            print("reset:", json.dumps(d, ensure_ascii=False)[:200])
        d = bridge("sqlq", {"q": f"SELECT anime_id,season_id,epizod_id,state,queued_at,done,attempts,origin "
                                  f"FROM encode_jobs WHERE anime_id={a} AND season_id={s_} AND epizod_id={e} LIMIT 2"})
        print("encode qatori:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
        c, t = http(API_BASE.rstrip("/") + "/api/encode/prioritize", "POST", {"a": a, "s": s_, "e": e},
                    {"X-Encode-Token": ET})
        print(f"prioritize -> HTTP {c} {t.decode(errors='replace')[:300]}")
        d = bridge("sqlq", {"q": "SELECT anime_id,season_id,epizod_id,queued_at,state FROM encode_jobs "
                                  "WHERE state='queued' ORDER BY queued_at ASC LIMIT 3"})
        print("encode navbat boshi:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
    elif mode == "enqueue":
        # a1 = "anime/season/epizod_id", a2 = asl video nomi, a3 = hajm — kanalda ALLAQACHON
        # turgan asl videoni qayta yuklamasdan kodlash navbatiga qo'yadi va eng boshiga suradi.
        a, s_, e = (int(x) for x in (a1 or "").split("/")[:3])
        origin = (a2 or "").strip()
        # a3 = "hajm" yoki "hajm x balandlik" (masalan "597225394x1080"). Balandlik 0 bo'lsa
        # sifat rejasi YARATILMAYDI (`encode_reset_plan` faqat h>0 da ishlaydi).
        size, height = 0, 0
        try:
            txt = (a3 or "").lower().replace(" ", "")
            if "x" in txt:
                sz, hh = txt.split("x", 1)
                size, height = int(sz or 0), int(hh or 0)
            else:
                size = int(txt or 0)
        except ValueError:
            size, height = 0, 0
        body = {"anime_id": a, "season_id": s_, "epizod_id": e, "origin": origin, "size": size, "height": height}
        # UZ: `queue` "bir xil video" deb rejani (encode_q) YANGILAMAY qo'yadi. Shuning uchun
        # avval eski `origin` bo'shatiladi — shunda worker yangi ish sifatida qabul qilib,
        # 4 sifat rejasini yaratadi.
        bridge("sqlq", {"q": f"UPDATE encode_jobs SET origin='' WHERE anime_id={a} AND season_id={s_} "
                                  f"AND epizod_id={e} AND state<>'running'"})
        c, t = http(API_BASE.rstrip("/") + "/api/encode/queue", "POST", body, {"X-Encode-Token": ET})
        print(f"queue -> HTTP {c} {t.decode(errors='replace')[:300]}")
        c, t = http(API_BASE.rstrip("/") + "/api/encode/prioritize", "POST", {"a": a, "s": s_, "e": e},
                    {"X-Encode-Token": ET})
        print(f"prioritize -> HTTP {c} {t.decode(errors='replace')[:300]}")
        d = bridge("sqlq", {"q": f"SELECT quality,state FROM encode_q WHERE anime_id={a} AND season_id={s_} "
                                  f"AND epizod_id={e} LIMIT 6"})
        print("sifat rejasi:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
        d = bridge("sqlq", {"q": "SELECT anime_id,season_id,epizod_id,state,queued_at,origin FROM encode_jobs "
                                  "WHERE state='queued' ORDER BY queued_at ASC LIMIT 3"})
        print("encode navbat boshi:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
    elif mode == "anraw":
        # AniBla javobini XOM ko'rish (nima uchun qism ro'yxati bo'sh chiqayotganini aniqlash).
        for path in (f"media/mobile?search={enc(a1)}&limit=6&page=1", f"seasons/{enc(a1)}",
                     f"series/{enc(a1)}", f"movies/{enc(a1)}", f"medias/{enc(a1)}",
                     f"series/{enc(a1)}/seasons"):
            try:
                d = anibla(path, jwt)
                print(f"== {path} ->", json.dumps(d, ensure_ascii=False)[:1500])
            except SystemExit as e:
                print(f"== {path} -> XATO {e}")
            except Exception as e:  # noqa: BLE001
                print(f"== {path} -> XATO {e!r}")
    elif mode == "ans":
        # Bir nechta nom bilan AniBla qidiruvi — haqiqiy slug'ni topish uchun.
        qs = [q.strip() for q in (a1 or "").split("|") if q.strip()]
        for q in qs:
            try:
                d = anibla(f"media/mobile?search={enc(q)}&limit=10&page=1")
            except Exception as e:  # noqa: BLE001
                print(f"'{q}' -> XATO {e!r}")
                continue
            rows = d.get("data") or []
            if isinstance(rows, dict):
                rows = rows.get("rows", rows.get("data", []))
            print(f"'{q}': {len(rows)} natija")
            for it in rows[:10]:
                nm = it.get("name") or (it.get("uz") or {}).get("title") or it.get("title")
                print(f"   slug={it.get('slug')} | {nm} | {(it.get('year') or it.get('date') or '')[:4]} | {it.get('kind') or it.get('type')}")
    elif mode == "eprn":
        # a1 = "anime/season/qism1,qism2" — qism RAQAMI bo'yicha: `done` tozalanadi va
        # kodlash navbatining ENG BOSHIGA qo'yiladi (yetishmagan sifatlar qayta kodlanadi).
        p_ = (a1 or "").split("/")
        a, s_ = int(p_[0]), int(p_[1])
        for x in p_[2].replace(" ", ",").split(","):
            if not x.strip():
                continue
            n = int(x)
            d = bridge("sqlq", {"q": f"SELECT epizod_id FROM epizod_db WHERE anime_id={a} "
                                      f"AND season_id={s_} AND epizod_number={n} LIMIT 2"})
            rows = d.get("rows") or []
            if not rows:
                print(f"#{n}: bazada yo'q")
                continue
            for r in rows:
                e = int(r["epizod_id"])
                bridge("sqlq", {"q": "UPDATE encode_jobs SET state='queued', done='', attempts=0, error='', "
                                     f"runner='', lease_until=0 WHERE anime_id={a} AND season_id={s_} "
                                     f"AND epizod_id={e} AND state<>'running'"})
                c, t = http(API_BASE.rstrip("/") + "/api/encode/prioritize", "POST",
                            {"a": a, "s": s_, "e": e}, {"X-Encode-Token": ET})
                print(f"#{n} (id {e}) prioritize -> HTTP {c} {t.decode(errors='replace')[:160]}")
        d = bridge("sqlq", {"q": "SELECT anime_id,season_id,epizod_id,queued_at,state FROM encode_jobs "
                                  "WHERE state='queued' ORDER BY queued_at ASC LIMIT 4"})
        print("encode navbat boshi:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
    elif mode == "prio":
        # a1 = "post:93" — bitta navbat ishini ENG BOSHIGA suradi (post kodlash navbati).
        tbl, _, ident = (a1 or "").partition(":")
        ident = ident.strip()
        if tbl == "post":
            q1 = ("UPDATE post_jobs SET queued_at=(SELECT COALESCE(MIN(queued_at),0) FROM post_jobs "
                  f"WHERE state='queued') - 1000 WHERE id={int(ident)} AND state='queued'")
            print("update:", bridge("sqlq", {"q": q1}))
            d = bridge("sqlq", {"q": "SELECT id,name,state,queued_at FROM post_jobs WHERE state='queued' "
                                     "ORDER BY queued_at ASC LIMIT 3"})
            print("post navbat boshi:", json.dumps(d.get("rows"), ensure_ascii=False)[:400])
        else:
            print("noma'lum jadval:", tbl)
    elif mode == "qadd":
        # a1 = "anime_id/season_id/slug/season_slug/361-370" — AniBla'dan manbalarni olib,
        # qismlarni O'SISH TARTIBIDA navbatga qo'yadi (har biri alohida ish, `queued_at` bo'yicha).
        parts = (a1 or "").split("/")
        if len(parts) < 5:
            print("format: anime_id/season_id/slug/season_slug/361-370")
        else:
            a_, s_, slug, seas, rng = int(parts[0]), int(parts[1]), parts[2], parts[3], parts[4]
            nums = []
            for chunk in rng.replace(" ", ",").split(","):
                if "-" in chunk:
                    lo, _, hi = chunk.partition("-")
                    nums.extend(range(int(lo), int(hi) + 1))
                elif chunk.strip():
                    nums.append(int(chunk))
            def load_eps(sl):
                r = anibla(f"episodes/{enc(slug)}/{enc(sl)}?view=compact").get("data", [])
                return r.get("rows", []) if isinstance(r, dict) else r

            epr = load_eps(seas)
            if not epr:
                # Fasl slugi noto'g'ri bo'lishi mumkin — AniBla'dan fasllar ro'yxatini olib,
                # eng ko'p qismli faslni avtomatik tanlaymiz.
                ss = anibla(f"seasons/{enc(slug)}").get("data", [])
                if isinstance(ss, dict):
                    ss = ss.get("rows", [])
                best, best_n = "", 0
                for se in ss:
                    sl = se.get("slug") or ""
                    if not sl:
                        continue
                    rows = load_eps(sl)
                    print(f"  fasl {sl}: {len(rows)} qism")
                    if len(rows) > best_n:
                        best, best_n = sl, len(rows)
                if best:
                    seas, epr = best, load_eps(best)
                    print(f"  tanlandi: fasl '{seas}' ({len(epr)} qism)")
            by_num = {}
            for e in epr:
                n = e.get("number") or e.get("episode_number")
                if n is not None:
                    by_num[int(n)] = e.get("slug")
            print(f"AniBla '{slug}/{seas}': {len(epr)} qism, so'ralgan: {nums[0]}..{nums[-1]}")
            for n in sorted(nums):
                slug_ep = by_num.get(n)
                if not slug_ep:
                    print(f"  #{n}: AniBla'da YO'Q — o'tkazib yuborildi")
                    continue
                det = anibla(f"episodes/{enc(slug)}/{enc(seas)}/{enc(slug_ep)}", jwt)
                vurl = (det.get("data") or {}).get("video", "")
                if not vurl:
                    print(f"  #{n}: video manbasi yo'q — o'tkazib yuborildi")
                    continue
                sep = "&" if "?" in vurl else "?"
                c, t = http(vurl + sep + "format=api")
                master = json.loads(t).get("file", "")
                full = urllib.parse.urljoin(vurl, master) if master else ""
                if not full:
                    print(f"  #{n}: m3u8 olinmadi — o'tkazib yuborildi")
                    continue
                r = bridge("queue", {"target": f"{a_}/{s_}/{n}", "url": full})
                print(f"  #{n}: {json.dumps(r, ensure_ascii=False)[:120]}")
            d = bridge("sqlq", {"q": "SELECT id,target,state,queued_at FROM anibla_jobs "
                                     "WHERE state='queued' ORDER BY queued_at ASC LIMIT 12"})
            print("anibla navbat:", json.dumps(d.get("rows"), ensure_ascii=False)[:600])
    elif mode == "delq":
        # a1 = "anibla:4569-4578" — navbatdagi ishlarni O'CHIRADI (yuklanmayotgan bo'lsa).
        tbl, _, rng = (a1 or "").partition(":")
        lo, _, hi = rng.partition("-")
        lo, hi = int(lo), int(hi or lo)
        ids = list(range(lo, hi + 1))
        if tbl == "anibla":
            # `sqlq` faqat SELECT/UPDATE — o'chirish worker'ning `unqueue` amali bilan.
            print("unqueue:", json.dumps(bridge("unqueue", {"ids": ids}), ensure_ascii=False)[:400])
            d = bridge("sqlq", {"q": f"SELECT id,state FROM anibla_jobs WHERE id BETWEEN {lo} AND {hi} LIMIT 20"})
        else:
            print("update:", json.dumps(bridge("sqlq", {"q":
                  f"UPDATE post_jobs SET state='deleted' WHERE id BETWEEN {lo} AND {hi} AND state='queued'"}),
                  ensure_ascii=False)[:300])
            d = bridge("sqlq", {"q": f"SELECT id,state FROM post_jobs WHERE id BETWEEN {lo} AND {hi} LIMIT 20"})
        print("qoldiq:", json.dumps(d.get("rows"), ensure_ascii=False)[:300])
    elif mode == "ghcheck":
        # GitHub Actions ichidan tekshiruv: `gh_token.enc` ni ENCODE_TOKEN bilan ochib,
        # qaysi akkaunt nomidan ishlashini va `uzcoders0001` ga kirish bor-yo'qligini ko'rsatadi.
        import subprocess
        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())
        enc = Path("tool/encode/gh_token.enc")
        tok = ""
        if enc.exists():
            r = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                                "-pass", "env:K", "-in", str(enc)],
                               env={**os.environ, "K": k}, capture_output=True)
            tok = r.stdout.decode().strip()
        print("token bor:", bool(tok), "uzunlik:", len(tok))
        H = {"Authorization": "Bearer " + tok, "Accept": "application/vnd.github+json"}
        for path_ in ("/user", "/users/uzcoders0001", "/repos/uzcoders0001/avtoencode"):
            c, t = http("https://api.github.com" + path_, headers=H)
            body = t.decode(errors="replace")
            if path_ == "/user" and c == 200:
                d = json.loads(body)
                print(f"  {path_} -> {c} login={d.get('login')} id={d.get('id')}")
            else:
                print(f"  {path_} -> {c} {body[:160]}")
        c, t = http("https://api.github.com/user/repos?per_page=100", headers=H)
        if c == 200:
            names = [x["full_name"] for x in json.loads(t)]
            print(f"  ko'rinadigan repolar: {len(names)}; birinchilari: {names[:5]}")
    elif mode == "gsync":
        # To'plamlarni (`tool/**`, `.github/workflows/*`) `gh_repo.txt` dagi repoga ko'chiradi.
        # Token — `tool/encode/gh_token.enc` (ENCODE_TOKEN bilan ochiladi).
        import subprocess
        r = subprocess.run(["python3", "tool/packs/sync_repo.py"], capture_output=True, text=True)
        print("rc:", r.returncode)
        print((r.stdout or "")[-3000:])
        if r.returncode != 0:
            print("STDERR:", (r.stderr or "")[-1500:])
    elif mode == "secset":
        # `uzcoders0001/avtoencode` repo sirlarini o'rnatadi. Qiymatlar: ENCODE_TOKEN (env),
        # API_BASE (env), TG_API_ID (session.enc dan), Turso va Drive (shifrlangan fayllardan).
        # Ochiq matn hech qayerda ko'rinmaydi — faqat nom natijasi chop etiladi.
        import subprocess
        try:
            import nacl.public, nacl.encoding  # noqa: F401
        except ImportError:
            subprocess.run(["pip", "install", "-q", "pynacl"], check=False)
        import nacl.public
        import nacl.encoding
        import base64

        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())
        repo = "uzcoders0001/avtoencode"

        def dec(path):
            r = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                                "-pass", "env:K", "-in", path],
                               env={**os.environ, "K": k}, capture_output=True)
            return r.stdout

        vals = {"ENCODE_TOKEN": k, "API_BASE": API_BASE.rstrip("/")}
        # TG_API_ID/HASH — agent workflow'ning env'ida bor (ARUMEDIA sirlari).
        if os.environ.get("TG_API_ID"):
            vals["TG_API_ID"] = os.environ["TG_API_ID"].strip()
        if os.environ.get("TG_API_HASH"):
            vals["TG_API_HASH"] = os.environ["TG_API_HASH"].strip()
        try:
            db = dec("tool/encode/session.enc")
            open("/tmp/s_enc.sqlite", "wb").write(db)
            import sqlite3
            c = sqlite3.connect("/tmp/s_enc.sqlite")
            vals["TG_API_ID"] = str(c.execute("SELECT api_id FROM sessions").fetchone()[0])
        except Exception as ex:  # noqa: BLE001
            print("api_id olinmadi:", ex)
        try:
            t = json.loads(dec("tool/migrate/new_turso.enc").decode())
            vals["TURSO_URL"] = t.get("url", "")
            vals["TURSO_TOKEN"] = t.get("token", "")
        except Exception as ex:  # noqa: BLE001
            print("turso olinmadi:", ex)
        try:
            d = json.loads(dec("tool/drive/creds.enc").decode())
            vals["DRIVE_CLIENT_ID"] = d.get("client_id", "")
            vals["DRIVE_CLIENT_SECRET"] = d.get("client_secret", "")
        except Exception as ex:  # noqa: BLE001
            print("drive olinmadi:", ex)

        enc_tok = dec("tool/encode/gh_token.enc").decode().strip()
        H = {"Authorization": "Bearer " + enc_tok, "Accept": "application/vnd.github+json"}
        c, tb = http(f"https://api.github.com/repos/{repo}/actions/secrets/public-key", headers=H)
        if c != 200:
            raise SystemExit(f"public-key olinmadi: {c} {tb[:200]}")
        pk = json.loads(tb)
        key = nacl.public.PublicKey(base64.b64decode(pk["key"]), nacl.encoding.RawEncoder)
        for name, val in vals.items():
            if not val:
                print(f"  {name}: qiymat yo'q — o'tkazib yuborildi")
                continue
            sealed = nacl.public.SealedBox(key).encrypt(str(val).encode())
            body = {"encrypted_value": base64.b64encode(sealed).decode(), "key_id": pk["key_id"]}
            c2, t2 = http(f"https://api.github.com/repos/{repo}/actions/secrets/{name}",
                          method="PUT", body=body, headers=H)
            print(f"  {name}: HTTP {c2}" + ("" if c2 in (201, 204) else f" {t2[:120]}"))
    elif mode == "ghruns":
        # Yangi repo (`uzcoders0001/avtoencode`) run'lari: holat, xulosa va nom.
        import subprocess
        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())
        r = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                            "-pass", "env:K", "-in", "tool/encode/gh_token.enc"],
                           env={**os.environ, "K": k}, capture_output=True)
        tok = r.stdout.decode().strip()
        H = {"Authorization": "Bearer " + tok, "Accept": "application/vnd.github+json"}
        repo = "uzcoders0001/avtoencode"
        c, t = http(f"https://api.github.com/repos/{repo}/actions/runs?per_page=15", headers=H)
        if c != 200:
            raise SystemExit(f"runs: {c} {t[:200]}")
        runs = json.loads(t).get("workflow_runs", [])
        print(f"run'lar: {len(runs)}")
        bad = 0
        for x in runs:
            st, cc = x.get("status"), x.get("conclusion") or "-"
            name = (x.get("name") or "")[:32]
            print(f"  {x.get('created_at','')[:16]} {st:11} {cc:9} {name}")
            if cc in ("failure", "cancelled", "timed_out"):
                bad += 1
        print("xato bilan tugagan:", bad)
    elif mode == "ghwhy":
        # Yangi repoda OXIRGI yiqilgan run'ning qadamini va log dumini ko'rsatadi.
        # a1 = workflow nomida qidiriladigan matn (masalan "yuklovchi"), bo'sh bo'lsa hammasi.
        import subprocess, io, zipfile
        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())

        def gtok():
            r = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                                "-pass", "env:K", "-in", "tool/encode/gh_token.enc"],
                               env={**os.environ, "K": k}, capture_output=True)
            return r.stdout.decode().strip()

        T = gtok()
        H = {"Authorization": "Bearer " + T, "Accept": "application/vnd.github+json"}
        repo = "uzcoders0001/avtoencode"
        q = (a1 or "").strip().lower()
        c, t = http(f"https://api.github.com/repos/{repo}/actions/runs?per_page=20", headers=H)
        runs = json.loads(t).get("workflow_runs", [])
        sel = [x for x in runs if (not q or q in (x.get("name") or "").lower())]
        print(f"mos run'lar: {len(sel)}")
        for x in sel[:5]:
            print(f"  {x.get('created_at','')[:16]} {x.get('status')} {x.get('conclusion') or '-'} {(x.get('name') or '')[:34]}")
        bad = [x for x in sel if (x.get("conclusion") or "") in ("failure", "timed_out", "cancelled")]
        if not bad:
            print("yiqilgan run yo'q")
        else:
            r0 = bad[0]
            print(f"OXIRGI YIQILGAN: id={r0['id']} {r0.get('created_at','')[:16]} {(r0.get('name') or '')[:40]}")
            c2, t2 = http(f"https://api.github.com/repos/{repo}/actions/runs/{r0['id']}/jobs", headers=H)
            jobs = json.loads(t2).get("jobs", []) if c2 == 200 else []
            for j in jobs:
                for st in j.get("steps", []):
                    if st.get("conclusion") in ("failure", "cancelled", "timed_out"):
                        print(f"  QADAM: {st.get('number')}. {st.get('name')} -> {st.get('conclusion')}")
                c3, t3 = http(f"https://api.github.com/repos/{repo}/actions/jobs/{j['id']}/logs", headers=H)
                if c3 != 200:
                    print(f"  log olib bo'lmadi: HTTP {c3}")
                    continue
                raw = t3
                if raw[:2] == b"PK":
                    try:
                        z = zipfile.ZipFile(io.BytesIO(raw))
                        txt = "\n".join(z.read(n).decode(errors="replace") for n in z.namelist())
                    except Exception as ex:  # noqa: BLE001
                        txt = f"zip xato: {ex}"
                else:
                    txt = raw.decode(errors="replace")
                lines = [ln for ln in txt.splitlines() if ln.strip()]
                print("  ---- log dumi ----")
                for ln in lines[-25:]:
                    print("  " + ln[-220:])
    elif mode == "ghwf":
        # Repo default branch, workflow fayllari va `upload.yml` dispatch sinovi.
        import subprocess
        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())
        r = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                            "-pass", "env:K", "-in", "tool/encode/gh_token.enc"],
                           env={**os.environ, "K": k}, capture_output=True)
        T = r.stdout.decode().strip()
        H = {"Authorization": "Bearer " + T, "Accept": "application/vnd.github+json"}
        repo = "uzcoders0001/avtoencode"
        c, t = http(f"https://api.github.com/repos/{repo}", headers=H)
        if c != 200:
            raise SystemExit(f"repo: {c} {t[:150]}")
        d = json.loads(t)
        branch = d.get("default_branch")
        print(f"default_branch={branch} private={d.get('private')}")
        c2, t2 = http(f"https://api.github.com/repos/{repo}/actions/workflows", headers=H)
        wf = json.loads(t2).get("workflows", []) if c2 == 200 else []
        print("workflow'lar:", [(w.get("path") or "").split("/")[-1] for w in wf][:20])
        want = (a1 or "upload.yml").strip()
        c3, t3 = http(f"https://api.github.com/repos/{repo}/actions/workflows/{want}/dispatches",
                      method="POST", body={"ref": branch}, headers=H)
        print(f"dispatch {want} -> HTTP {c3} {t3[:150].decode(errors='replace')}")
    elif mode == "ghlog":
        # OXIRGI run (xulosa muhim emas) logining dumi. a1 = workflow nomidagi matn.
        import subprocess, io, zipfile
        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())
        r = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                            "-pass", "env:K", "-in", "tool/encode/gh_token.enc"],
                           env={**os.environ, "K": k}, capture_output=True)
        T = r.stdout.decode().strip()
        H = {"Authorization": "Bearer " + T, "Accept": "application/vnd.github+json"}
        repo = "uzcoders0001/avtoencode"
        q = (a1 or "").strip().lower()
        c, t = http(f"https://api.github.com/repos/{repo}/actions/runs?per_page=25", headers=H)
        runs = json.loads(t).get("workflow_runs", [])
        sel = [x for x in runs if (not q or q in (x.get("name") or "").lower())]
        if not sel:
            raise SystemExit("mos run topilmadi")
        r0 = sel[0]
        print(f"run={r0['id']} {(r0.get('name') or '')[:40]} {r0.get('status')} {r0.get('conclusion') or '-'} "
              f"created={r0.get('created_at')} event={r0.get('event')}")
        c2, t2 = http(f"https://api.github.com/repos/{repo}/actions/runs/{r0['id']}/jobs", headers=H)
        jobs = json.loads(t2).get("jobs", []) if c2 == 200 else []
        for j in jobs:
            print(f"  job {j.get('name')} {j.get('conclusion') or j.get('status')}")
            for st in j.get("steps", []):
                print(f"    {st.get('number')}. {st.get('name')} -> {st.get('conclusion')}")
            c3, t3 = _job_log(H, f"https://api.github.com/repos/{repo}/actions/jobs/{j['id']}/logs")
            if c3 != 200:
                print(f"    log HTTP {c3}")
                continue
            raw = t3
            if raw[:2] == b"PK":
                try:
                    z = zipfile.ZipFile(io.BytesIO(raw))
                    txt = "\n".join(z.read(n).decode(errors="replace") for n in z.namelist())
                except Exception as ex:  # noqa: BLE001
                    txt = f"zip xato: {ex}"
            else:
                txt = raw.decode(errors="replace")
            lines = [ln for ln in txt.splitlines() if ln.strip()]
            print("    ---- log dumi (40) ----")
            for ln in lines[-40:]:
                print("    " + ln[-200:])
    elif mode == "epall":
        # a1 = "5/1/335-450" — shu oraliqdagi qismlarni QISM RAQAMI TARTIBIDA kodlash navbati boshiga.
        parts_ = (a1 or "").split("/")
        a_, s_ = int(parts_[0]), int(parts_[1])
        lo_, hi_ = (0, 10 ** 6)
        if len(parts_) > 2 and "-" in parts_[2]:
            l, _, h = parts_[2].partition("-")
            lo_, hi_ = int(l), int(h)
        print(f"oraliq: {lo_}..{hi_}")
        eps = bridge("sqlq", {"q": "SELECT epizod_id, epizod_number FROM epizod_db "
                                    f"WHERE anime_id={a_} AND season_id={s_} "
                                    f"AND epizod_number BETWEEN {lo_} AND {hi_} ORDER BY epizod_number ASC LIMIT 300"})
        rows = eps.get("rows") or []
        first_n = rows[0].get("epizod_number") if rows else None
        last_n = rows[-1].get("epizod_number") if rows else None
        print("bazada topildi:", len(rows), "birinchi/oxirgi:", first_n, last_n)
        mn = bridge("sqlq", {"q": "SELECT MIN(queued_at) AS m FROM encode_jobs WHERE state='queued' "
                                  f"AND NOT (anime_id={a_} AND season_id={s_}) LIMIT 1"})
        base = ((mn.get("rows") or [{}])[0] or {}).get("m") or 0
        target = int(base) - 200000 if base else 1
        up = bridge("sqlq", {"q": "UPDATE encode_jobs SET queued_at = "
                                   f"{target} + (SELECT epizod_number FROM epizod_db d WHERE d.epizod_id = encode_jobs.epizod_id LIMIT 1) "
                                   f"WHERE anime_id={a_} AND season_id={s_} AND state='queued' AND epizod_id IN "
                                   f"(SELECT epizod_id FROM epizod_db WHERE anime_id={a_} AND season_id={s_} "
                                   f"AND epizod_number BETWEEN {lo_} AND {hi_})"})
        print("update:", json.dumps(up, ensure_ascii=False)[:200])
        d = bridge("sqlq", {"q": "SELECT e.epizod_id, d.epizod_number, e.queued_at, e.state FROM encode_jobs e "
                                 "LEFT JOIN epizod_db d ON d.epizod_id = e.epizod_id "
                                 f"WHERE e.anime_id={a_} AND e.season_id={s_} AND e.state='queued' "
                                 "ORDER BY e.queued_at ASC LIMIT 10"})
        print("kodlash navbat boshi:", json.dumps(d.get("rows"), ensure_ascii=False)[:600])
    elif mode == "epfix":
        # a1 = "5/1/335-450" — kodlash navbatidagi qismlarni RAQAM bo'yicha boshiga suradi.
        # `encode_jobs` da raqam yo'q: epizod_db bilan mos kalitni AVTOMATIK topamiz.
        parts_ = (a1 or "").split("/")
        a_, s_ = int(parts_[0]), int(parts_[1])
        lo_, hi_ = 0, 10 ** 6
        if len(parts_) > 2 and "-" in parts_[2]:
            l, _, h = parts_[2].partition("-")
            lo_, hi_ = int(l), int(h)
        jobs = (bridge("sqlq", {"q": "SELECT epizod_id FROM encode_jobs "
                                     f"WHERE anime_id={a_} AND season_id={s_} AND state='queued' LIMIT 500"}).get("rows") or [])
        eps = (bridge("sqlq", {"q": "SELECT * FROM epizod_db "
                                     f"WHERE anime_id={a_} AND season_id={s_} LIMIT 600"}).get("rows") or [])
        print("encode_jobs:", len(jobs), "epizod_db:", len(eps))
        num = {}
        for e in eps:
            n = e.get("epizod_number")
            if n is None:
                continue
            for k in ("epizod_id", "id", "epizod"):
                v = e.get(k)
                if v is not None:
                    num[str(v)] = int(n)
        pairs = []
        for j in jobs:
            n = num.get(str(j.get("epizod_id")))
            if n is not None and lo_ <= n <= hi_:
                pairs.append((int(j["epizod_id"]), n))
        print("mos qismlar:", len(pairs), "namuna:", pairs[:3], "oxiri:", (pairs[-3:] if pairs else None))
        if not pairs:
            print("epizod_db kalitlari:", (list(eps[0].keys())[:12] if eps else None))
            print("encode_jobs ids:", [j.get("epizod_id") for j in jobs[:10]])
        else:
            # Navbat tartibi `queued_at ASC`: eng kichik qiymat = navbat boshi.
            # Timestamp'lar ~1.7e12, shuning uchun qism raqamini (1..N) mutlaq qiymat qilamiz.
            tgt = 0
            case = " ".join(f"WHEN {eid} THEN {n}" for eid, n in pairs)
            ids = ",".join(str(eid) for eid, _ in pairs)
            up = bridge("sqlq", {"q": f"UPDATE encode_jobs SET queued_at = {tgt} + CASE epizod_id {case} END "
                                       f"WHERE anime_id={a_} AND season_id={s_} AND state='queued' AND epizod_id IN ({ids})"})
            print("update:", json.dumps(up, ensure_ascii=False)[:200])
            chk = bridge("sqlq", {"q": f"SELECT COUNT(*) AS n FROM encode_jobs WHERE anime_id={a_} AND season_id={s_} "
                                        "AND state='queued' AND queued_at < 0 LIMIT 1"})
            print("boshiga o'tdi (queued_at<0):", json.dumps(chk.get("rows"), ensure_ascii=False)[:120])
    elif mode == "vdfix":
        # VD zanjirini bo'shatish: 1) holat, 2) tiqilib qolgan `storing` ijaralarni bo'shatish,
        # 3) `vdstore.yml` ni uyg'otish, 4) (a2 berilса) osilgan run'ni bekor qilish.
        import subprocess
        def st():
            d = bridge("sqlq", {"q": "SELECT state, COUNT(*) AS n FROM vd_queue GROUP BY state LIMIT 10"})
            return d.get("rows")
        print("OLDIN:", json.dumps(st(), ensure_ascii=False)[:300])
        up = bridge("sqlq", {"q": "UPDATE vd_queue SET state='uploaded', lease=0 "
                                   "WHERE state='storing' AND lease > 0"})
        print("bo'shatildi:", json.dumps(up, ensure_ascii=False)[:120])
        print("KEYIN:", json.dumps(st(), ensure_ascii=False)[:300])
        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())
        r = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                            "-pass", "env:K", "-in", "tool/encode/gh_token.enc"],
                           env={**os.environ, "K": k}, capture_output=True)
        T = r.stdout.decode().strip()
        H = {"Authorization": "Bearer " + T, "Accept": "application/vnd.github+json"}
        repo = "uzcoders0001/avtoencode"
        c, t = http(f"https://api.github.com/repos/{repo}/actions/workflows/vdstore.yml/dispatches",
                    method="POST", body={"ref": "main"}, headers=H)
        print(f"vdstore dispatch -> HTTP {c}")
        if a2:
            c2, t2 = http(f"https://api.github.com/repos/{repo}/actions/runs/{int(a2)}/cancel",
                          method="POST", body={}, headers=H)
            print(f"run {a2} cancel -> HTTP {c2} {t2[:80].decode(errors='replace')}")
    elif mode == "ghlogs":
        # a1 = "filtr1|filtr2" — har biri uchun oxirgi run logining dumi.
        import subprocess, io, zipfile
        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())
        r0 = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                             "-pass", "env:K", "-in", "tool/encode/gh_token.enc"],
                            env={**os.environ, "K": k}, capture_output=True)
        T = r0.stdout.decode().strip()
        H = {"Authorization": "Bearer " + T, "Accept": "application/vnd.github+json"}
        repo = "uzcoders0001/avtoencode"
        c, t = http(f"https://api.github.com/repos/{repo}/actions/runs?per_page=30", headers=H)
        runs = json.loads(t).get("workflow_runs", [])
        for flt in [x.strip() for x in (a1 or "").split("|") if x.strip()]:
            sel = [x for x in runs if flt.lower() in (x.get("name") or "").lower()]
            if not sel:
                print(f"== {flt}: run topilmadi")
                continue
            r1 = sel[0]
            print(f"== {flt}: run={r1['id']} {r1.get('status')} {r1.get('conclusion') or '-'} {r1.get('created_at')}")
            c2, t2 = http(f"https://api.github.com/repos/{repo}/actions/runs/{r1['id']}/jobs", headers=H)
            jobs = json.loads(t2).get("jobs", []) if c2 == 200 else []
            for j in jobs:
                bad = [st for st in j.get("steps", []) if st.get("conclusion") not in ("success", "skipped", None)]
                print("   qadamlar:", [(st.get("name"), st.get("conclusion")) for st in j.get("steps", [])][-4:])
                c3, t3 = _job_log(H, f"https://api.github.com/repos/{repo}/actions/jobs/{j['id']}/logs")
                if c3 != 200:
                    print(f"   log HTTP {c3}")
                    continue
                raw = t3
                if raw[:2] == b"PK":
                    try:
                        z = zipfile.ZipFile(io.BytesIO(raw))
                        txt = "\n".join(z.read(n).decode(errors="replace") for n in z.namelist())
                    except Exception as ex:  # noqa: BLE001
                        txt = f"zip xato: {ex}"
                else:
                    txt = raw.decode(errors="replace")
                lines = [ln for ln in txt.splitlines() if ln.strip()]
                for ln in lines[-12:]:
                    print("   " + ln[-190:])
    elif mode == "ghqueue":
        # Tugamagan run'lar: kim navbatni ushlab turibdi (bekor qilish a2="cancel" bo'lsa).
        import subprocess, time
        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())
        r0 = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                             "-pass", "env:K", "-in", "tool/encode/gh_token.enc"],
                            env={**os.environ, "K": k}, capture_output=True)
        T = r0.stdout.decode().strip()
        H = {"Authorization": "Bearer " + T, "Accept": "application/vnd.github+json"}
        repo = "uzcoders0001/avtoencode"
        c, t = http(f"https://api.github.com/repos/{repo}/actions/runs?per_page=40", headers=H)
        runs = json.loads(t).get("workflow_runs", [])
        import datetime
        now = datetime.datetime.now(datetime.timezone.utc)
        live = [x for x in runs if x.get("status") != "completed"]
        print("tugamagan run'lar:", len(live))
        for x in live:
            cr = datetime.datetime.fromisoformat(x["created_at"].replace("Z", "+00:00"))
            age = int((now - cr).total_seconds() // 60)
            print(f"  {x['id']} {x.get('status'):11} {age:4d} daq  {(x.get('name') or '')[:38]}")
        if (a1 or "") == "cancel":
            for x in live:
                cr = datetime.datetime.fromisoformat(x["created_at"].replace("Z", "+00:00"))
                age = int((now - cr).total_seconds() // 60)
                if age >= 20:
                    c2, t2 = http(f"https://api.github.com/repos/{repo}/actions/runs/{x['id']}/cancel",
                                  method="POST", body={}, headers=H)
                    print(f"  cancel {x['id']} ({age} daq) -> HTTP {c2}")
    elif mode == "ghcancel":
        # a1 = "id,id" — run'larni bekor qiladi (navbatni bo'shatish uchun).
        import subprocess
        k = "".join(os.environ.get("ENCODE_TOKEN", "").split())
        r0 = subprocess.run(["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000",
                             "-pass", "env:K", "-in", "tool/encode/gh_token.enc"],
                            env={**os.environ, "K": k}, capture_output=True)
        T = r0.stdout.decode().strip()
        H = {"Authorization": "Bearer " + T, "Accept": "application/vnd.github+json"}
        repo = "uzcoders0001/avtoencode"
        for rid in [x.strip() for x in (a1 or "").replace(" ", ",").split(",") if x.strip().isdigit()]:
            c, t = http(f"https://api.github.com/repos/{repo}/actions/runs/{rid}/cancel",
                        method="POST", body={}, headers=H)
            print(f"cancel {rid} -> HTTP {c}")
    elif mode == "queue":
        cmd_queue(jwt, a1)
    else:
        raise SystemExit(f"noma'lum rejim: {mode}")
