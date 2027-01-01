import json
import time

MIN_VALID_UNIX_MS = 946684800000
JOB_COLS = "anime_id,season_id,epizod_id,queued_at,state,done,runner,lease_until,attempts"
JOBS_SQL = f"SELECT {JOB_COLS} FROM encode_jobs WHERE queued_at < {MIN_VALID_UNIX_MS} LIMIT 1000"
Q_SQL = f"""SELECT q.anime_id,q.season_id,q.epizod_id,q.quality,q.queued_at,q.state,q.runner,q.lease_until
FROM encode_q q JOIN encode_jobs j ON j.anime_id=q.anime_id AND j.season_id=q.season_id AND j.epizod_id=q.epizod_id
WHERE j.queued_at < {MIN_VALID_UNIX_MS} LIMIT 5000"""
R2_SQL = f"""SELECT r.anime_id,r.season_id,r.epizod_id,r.quality,r.queued_at,r.file_name,r.state
FROM r2_files r JOIN encode_jobs j ON j.anime_id=r.anime_id AND j.season_id=r.season_id AND j.epizod_id=r.epizod_id
WHERE j.queued_at < {MIN_VALID_UNIX_MS} LIMIT 5000"""
TG_SQL = f"""SELECT j.anime_id,j.season_id,j.epizod_id,f.file_name FROM encode_jobs j
JOIN tg_files f ON INSTR(f.file_name, 'ep_'||j.anime_id||'_'||j.season_id||'_'||j.epizod_id||'_') = 1
WHERE j.queued_at < {MIN_VALID_UNIX_MS} LIMIT 5000"""


def _rows(bridge, sql):
    result = bridge("sqlq", {"q": sql})
    if not result.get("ok"):
        raise RuntimeError(str(result)[:300])
    return result.get("rows") or []


def _key(row):
    return tuple(int(row[k]) for k in ("anime_id", "season_id", "epizod_id"))


def _group(rows):
    grouped = {}
    for row in rows:
        grouped.setdefault(_key(row), []).append(row)
    return grouped


def _file_has_timestamp(name, timestamp):
    return name.endswith(f"_{timestamp}.mp4") or name.endswith(f"_{timestamp}_f.mp4")


def build_plan(jobs, qrows, r2rows, tgrows):
    qmap = _group(qrows)
    r2map = _group(r2rows)
    tgmap = _group(tgrows)
    plan = []
    backup = []
    errors = []
    for job in jobs:
        key = _key(job)
        a, s, e = key
        label = f"{a}/{s}/{e}"
        old = int(job["queued_at"])
        if job.get("state") != "queued":
            errors.append(f"{label}: state={job.get('state')} — faqat queued ruxsat etilgan")
            continue
        qualities = qmap.get(key, [])
        originals = {int(row["queued_at"]) for row in qualities}
        if not qualities:
            errors.append(f"{label}: encode_q da asl qiymat yo'q")
            continue
        if len(originals) != 1:
            errors.append(f"{label}: encode_q qiymatlari farq qiladi: {sorted(originals)}")
            continue
        original = next(iter(originals))
        if original < MIN_VALID_UNIX_MS or original == old:
            errors.append(f"{label}: encode_q qiymati yaroqsiz: {original}")
            continue
        bad_r2 = [row for row in r2map.get(key, [])
                  if int(row["queued_at"]) != original or not _file_has_timestamp(row["file_name"], original)]
        if bad_r2:
            errors.append(f"{label}: r2_files nomi/qiymati mos emas: {len(bad_r2)}")
            continue
        bad_tg = [row for row in tgmap.get(key, []) if not _file_has_timestamp(row["file_name"], original)]
        if bad_tg:
            errors.append(f"{label}: tg_files nomi mos emas: {len(bad_tg)}")
            continue
        plan.append({"anime_id": a, "season_id": s, "epizod_id": e,
                     "old_queued_at": old, "queued_at": original})
        backup.append({**job, "restored_queued_at": original})
    return plan, backup, errors


def _signature(plan):
    return sorted((row["anime_id"], row["season_id"], row["epizod_id"],
                   row["old_queued_at"], row["queued_at"]) for row in plan)


def _chunks(rows, size=25):
    for i in range(0, len(rows), size):
        yield rows[i:i + size]


def _cases(rows, field):
    return " ".join(f"WHEN {int(row['epizod_id'])} THEN {int(row[field])}" for row in rows)


def update_sql(rows):
    first = rows[0]
    ids = ",".join(str(int(row["epizod_id"])) for row in rows)
    return (f"UPDATE encode_jobs SET queued_at = CASE epizod_id {_cases(rows, 'queued_at')} END "
            f"WHERE anime_id={int(first['anime_id'])} AND season_id={int(first['season_id'])} "
            f"AND state='queued' AND epizod_id IN ({ids}) "
            f"AND queued_at = CASE epizod_id {_cases(rows, 'old_queued_at')} END")


def verify_sql(rows):
    first = rows[0]
    ids = ",".join(str(int(row["epizod_id"])) for row in rows)
    return (f"SELECT COUNT(*) AS n FROM encode_jobs WHERE anime_id={int(first['anime_id'])} "
            f"AND season_id={int(first['season_id'])} AND epizod_id IN ({ids}) "
            f"AND queued_at = CASE epizod_id {_cases(rows, 'queued_at')} END LIMIT 1")


def _fetch(bridge):
    return (_rows(bridge, JOBS_SQL), _rows(bridge, Q_SQL),
            _rows(bridge, R2_SQL), _rows(bridge, TG_SQL))


def run(bridge, apply=False):
    jobs, qrows, r2rows, tgrows = _fetch(bridge)
    plan, backup, errors = build_plan(jobs, qrows, r2rows, tgrows)
    print(f"encodefix: noto'g'ri qator={len(jobs)}, reja={len(plan)}, xato={len(errors)}")
    for error in errors[:50]:
        print("XATO:", error)
    if not jobs:
        print("Tuzatiladigan qator yo'q")
        return
    if errors:
        print("UPDATE bajarilmadi: reja toza emas")
        if apply:
            raise SystemExit(1)
        return
    if not apply:
        print("DRY-RUN: UPDATE bajarilmadi")
        print(json.dumps(plan[:20], ensure_ascii=False))
        return
    print("ENCODEFIX_BACKUP_BEGIN")
    print(json.dumps({"created_at": int(time.time() * 1000), "rows": backup}, ensure_ascii=False))
    print("ENCODEFIX_BACKUP_END")
    current = _fetch(bridge)
    current_plan, _, current_errors = build_plan(*current)
    if current_errors or _signature(current_plan) != _signature(plan):
        raise SystemExit("Reja ikkinchi o'qishda o'zgardi; UPDATE bajarilmadi")
    groups = {}
    for row in plan:
        groups.setdefault((row["anime_id"], row["season_id"]), []).append(row)
    for (a, s), rows in sorted(groups.items()):
        for chunk in _chunks(rows):
            result = bridge("sqlq", {"q": update_sql(chunk)})
            if not result.get("ok"):
                raise SystemExit(f"UPDATE xatosi {a}/{s}: {str(result)[:300]}")
            verified = _rows(bridge, verify_sql(chunk))
            count = int(verified[0]["n"]) if verified else 0
            if count != len(chunk):
                raise SystemExit(f"Tekshiruv xatosi {a}/{s}: {count}/{len(chunk)}")
            print(f"{a}/{s}: {count}/{len(chunk)} qator tiklandi")
    remaining_jobs, remaining_q, remaining_r2, remaining_tg = _fetch(bridge)
    remaining_keys = {_key(row) for row in remaining_jobs}
    left = [row for row in plan if _key(row) in remaining_keys]
    if left:
        raise SystemExit(f"Ba'zi qatorlar tiklanmadi: {len(left)}")
    remaining_plan, _, remaining_errors = build_plan(remaining_jobs, remaining_q, remaining_r2, remaining_tg)
    print(f"UPDATE tugadi: qolgan noto'g'ri qator={len(remaining_jobs)}, reja={len(remaining_plan)}, xato={len(remaining_errors)}")
