import json
import re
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
EP_SQL = f"""SELECT e.anime_id,e.season_id,e.epizod_id,e.epizod_number,e.created_at
FROM epizod_db e JOIN encode_jobs j ON j.anime_id=e.anime_id AND j.season_id=e.season_id AND j.epizod_id=e.epizod_id
WHERE j.queued_at < {MIN_VALID_UNIX_MS} LIMIT 1000"""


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


def build_plan(jobs, qrows, r2rows, tgrows, episodes=None):
    qmap = _group(qrows)
    r2map = _group(r2rows)
    tgmap = _group(tgrows)
    epmap = _group(episodes or [])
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
        if any(row.get("state") == "running" for row in qualities):
            errors.append(f"{label}: encode_q da aktiv ish bor")
            continue
        episode_rows = epmap.get(key, [])
        created = int(episode_rows[0].get("created_at") or 0) if len(episode_rows) == 1 else 0
        valid_originals = {int(row["queued_at"]) for row in qualities
                           if int(row["queued_at"]) >= MIN_VALID_UNIX_MS}
        if created >= MIN_VALID_UNIX_MS:
            if any(value != created for value in valid_originals):
                errors.append(f"{label}: epizod created_at={created}, encode_q={sorted(valid_originals)}")
                continue
            original = created
        elif len(valid_originals) == 1:
            original = next(iter(valid_originals))
        else:
            errors.append(f"{label}: ishonchli asl vaqt topilmadi")
            continue
        q_updates = []
        invalid_quality = False
        for row in qualities:
            old_q = int(row["queued_at"])
            if old_q == original:
                continue
            quality = str(row.get("quality") or "")
            if row.get("state") != "queued" or not re.fullmatch(r"[A-Za-z0-9_]+", quality):
                errors.append(f"{label}: encode_q {quality} holati/qiymati xavfsiz emas")
                invalid_quality = True
                break
            q_updates.append({"quality": quality, "old_queued_at": old_q})
        if invalid_quality:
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
                     "old_queued_at": old, "queued_at": original, "q_updates": q_updates})
        backup.append({**job, "restored_queued_at": original, "encode_q": qualities})
    return plan, backup, errors


def _signature(plan):
    return sorted((row["anime_id"], row["season_id"], row["epizod_id"],
                   row["old_queued_at"], row["queued_at"],
                   tuple(sorted((q["quality"], q["old_queued_at"]) for q in row["q_updates"])))
                  for row in plan)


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


def _quote(value):
    return "'" + str(value).replace("'", "''") + "'"


def q_update_sql(row):
    updates = row["q_updates"]
    if not updates:
        return None
    qualities = ",".join(_quote(item["quality"]) for item in updates)
    old_case = " ".join(f"WHEN {_quote(item['quality'])} THEN {int(item['old_queued_at'])}" for item in updates)
    return (f"UPDATE encode_q SET queued_at={int(row['queued_at'])} "
            f"WHERE anime_id={int(row['anime_id'])} AND season_id={int(row['season_id'])} "
            f"AND epizod_id={int(row['epizod_id'])} AND state='queued' "
            f"AND quality IN ({qualities}) AND queued_at = CASE quality {old_case} END")


def q_verify_sql(row):
    updates = row["q_updates"]
    qualities = ",".join(_quote(item["quality"]) for item in updates)
    return (f"SELECT COUNT(*) AS n FROM encode_q WHERE anime_id={int(row['anime_id'])} "
            f"AND season_id={int(row['season_id'])} AND epizod_id={int(row['epizod_id'])} "
            f"AND quality IN ({qualities}) AND queued_at={int(row['queued_at'])} LIMIT 1")


def _fetch(bridge):
    return (_rows(bridge, JOBS_SQL), _rows(bridge, Q_SQL), _rows(bridge, R2_SQL),
            _rows(bridge, TG_SQL), _rows(bridge, EP_SQL))


def run(bridge, apply=False):
    current = _fetch(bridge)
    plan, backup, errors = build_plan(*current)
    jobs = current[0]
    print(f"encodefix: noto'g'ri qator={len(jobs)}, reja={len(plan)}, xato={len(errors)}")
    for error in errors[:100]:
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
    current_plan, _, current_errors = build_plan(*_fetch(bridge))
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
            qcount = 0
            for row in chunk:
                sql = q_update_sql(row)
                if not sql:
                    continue
                result = bridge("sqlq", {"q": sql})
                if not result.get("ok"):
                    raise SystemExit(f"encode_q UPDATE xatosi {a}/{s}/{row['epizod_id']}: {str(result)[:300]}")
                verified_q = _rows(bridge, q_verify_sql(row))
                count_q = int(verified_q[0]["n"]) if verified_q else 0
                if count_q != len(row["q_updates"]):
                    raise SystemExit(f"encode_q tekshiruv xatosi {a}/{s}/{row['epizod_id']}: {count_q}/{len(row['q_updates'])}")
                qcount += count_q
            print(f"{a}/{s}: jobs={count}/{len(chunk)}, encode_q={qcount}")
    remaining = _fetch(bridge)
    remaining_keys = {_key(row) for row in remaining[0]}
    left = [row for row in plan if _key(row) in remaining_keys]
    if left:
        raise SystemExit(f"Ba'zi qatorlar tiklanmadi: {len(left)}")
    remaining_plan, _, remaining_errors = build_plan(*remaining)
    print(f"UPDATE tugadi: qolgan noto'g'ri qator={len(remaining[0])}, reja={len(remaining_plan)}, xato={len(remaining_errors)}")
