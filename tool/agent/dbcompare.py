import json
import os
import re
import subprocess
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PREVIOUS_TURSO_COMMIT = "cebd977ecb539c8bf7e8082a44584c2654e11e55"

QUERIES = [
    ("episodes_total", "SELECT COUNT(*) AS n FROM epizod_db"),
    ("history_total", "SELECT COUNT(*) AS n FROM watch_history_db"),
    ("users_total", "SELECT COUNT(*) AS n FROM users_db"),
    ("sessions_total", "SELECT COUNT(*) AS n FROM sessions_db"),
    ("op_episodes", "SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id=5 AND season_id=1"),
    ("op_history", "SELECT COUNT(*) AS n FROM watch_history_db WHERE anime_id=5 AND season_id=1"),
    ("op_max", "SELECT COALESCE(MAX(epizod_number),0) AS n FROM epizod_db WHERE anime_id=5 AND season_id=1"),
    ("op_360p", "SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id=5 AND season_id=1 AND COALESCE(url_360p,'')<>''"),
    ("op_480p", "SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id=5 AND season_id=1 AND COALESCE(url_480p,'')<>''"),
    ("op_720p", "SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id=5 AND season_id=1 AND COALESCE(url_720p,'')<>''"),
    ("op_1080p", "SELECT COUNT(*) AS n FROM epizod_db WHERE anime_id=5 AND season_id=1 AND COALESCE(url_1080p,'')<>''"),
    ("op_numbers", "SELECT epizod_number FROM epizod_db WHERE anime_id=5 AND season_id=1 ORDER BY epizod_number"),
]

LABELS = [
    ("episodes_total", "Barcha qismlar"),
    ("history_total", "Barcha tarix yozuvlari"),
    ("users_total", "Foydalanuvchilar"),
    ("sessions_total", "Sessiyalar"),
    ("op_episodes", "One Piece qismlari"),
    ("op_history", "One Piece tarix yozuvlari"),
    ("op_max", "One Piece eng katta qism raqami"),
    ("op_360p", "One Piece 360p"),
    ("op_480p", "One Piece 480p"),
    ("op_720p", "One Piece 720p"),
    ("op_1080p", "One Piece 1080p"),
]


def validate_select(sql):
    if not re.match(r"^\s*SELECT\b", sql, re.IGNORECASE) or ";" in sql:
        raise ValueError("Faqat bitta SELECT so'roviga ruxsat verilir")


def normalize_url(url):
    value = url.strip().rstrip("/")
    if value.startswith("libsql://"):
        return "https://" + value[len("libsql://"):]
    return value


def format_ranges(numbers, limit=40):
    values = sorted(set(int(n) for n in numbers))
    if not values:
        return "-"
    ranges = []
    start = previous = values[0]
    for value in values[1:] + [None]:
        if value is not None and value == previous + 1:
            previous = value
            continue
        ranges.append(str(start) if start == previous else f"{start}-{previous}")
        if value is not None:
            start = previous = value
    suffix = ""
    if len(ranges) > limit:
        suffix = f", ... (yana {len(ranges) - limit} oraliq)"
        ranges = ranges[:limit]
    return ", ".join(ranges) + suffix


def cell_value(cell):
    if cell.get("type") == "null":
        return None
    return cell.get("value")


def result_rows(result):
    columns = [column["name"] for column in result.get("cols", [])]
    return [dict(zip(columns, [cell_value(cell) for cell in row])) for row in result.get("rows", [])]


def decrypt(data):
    key = "".join(os.environ.get("ENCODE_TOKEN", "").split())
    if not key:
        raise RuntimeError("ENCODE_TOKEN yo'q")
    result = subprocess.run(
        ["openssl", "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000", "-pass", "env:K"],
        input=data,
        capture_output=True,
        env={**os.environ, "K": key},
    )
    if result.returncode != 0:
        raise RuntimeError("shifrlangan konfiguratsiya ochilmadi")
    return json.loads(result.stdout.decode())


def previous_turso_bytes():
    fetch = subprocess.run(
        ["git", "-C", str(ROOT), "fetch", "--depth=1", "origin", PREVIOUS_TURSO_COMMIT],
        capture_output=True,
    )
    if fetch.returncode != 0:
        raise RuntimeError("eski Turso konfiguratsiyasi olinmadi")
    show = subprocess.run(
        ["git", "-C", str(ROOT), "show", f"{PREVIOUS_TURSO_COMMIT}:tool/migrate/new_turso.enc"],
        capture_output=True,
    )
    if show.returncode != 0:
        raise RuntimeError("eski Turso konfiguratsiyasi topilmadi")
    return show.stdout


class Database:
    def __init__(self, config):
        self.config = config
        self.kind = "supabase" if config.get("anon") and config.get("k") else "libsql"

    def run_many(self, queries):
        for sql in queries:
            validate_select(sql)
        requests = [{"type": "execute", "stmt": {"sql": sql}} for sql in queries]
        requests.append({"type": "close"})
        if self.kind == "supabase":
            url = normalize_url(self.config["url"]) + "/rest/v1/rpc/aru_pipeline"
            body = {"k": self.config["k"], "req": {"requests": requests}}
            headers = {
                "apikey": self.config["anon"],
                "Authorization": "Bearer " + self.config["anon"],
                "Content-Type": "application/json",
            }
        else:
            url = normalize_url(self.config["url"]) + "/v2/pipeline"
            body = {"requests": requests}
            headers = {
                "Authorization": "Bearer " + self.config["token"],
                "Content-Type": "application/json",
            }
        request = urllib.request.Request(
            url,
            data=json.dumps(body).encode(),
            headers=headers,
            method="POST",
        )
        with urllib.request.urlopen(request, timeout=120) as response:
            payload = json.loads(response.read())
        results = payload.get("results", [])[:len(queries)]
        if len(results) != len(queries):
            raise RuntimeError("bazadan to'liq javob kelmadi")
        output = []
        for item in results:
            if item.get("type") == "error":
                message = str(item.get("error", {}).get("message", "so'rov xatosi"))
                output.append(RuntimeError(message.replace("\n", " ")[:180]))
            else:
                output.append(result_rows(item["response"]["result"]))
        return output


def load_sources():
    current = ROOT / "tool/migrate/new_turso.enc"
    supabase = ROOT / "tool/migrate/supabase_rpc.enc"
    ample = ROOT / "tool/migrate/ample.enc"
    specs = [
        ("Turso-hozirgi", lambda: current.read_bytes()),
        ("Turso-oldingi", previous_turso_bytes),
        ("Supabase", lambda: supabase.read_bytes()),
        ("Ample", lambda: ample.read_bytes()),
    ]
    sources = []
    for name, loader in specs:
        try:
            sources.append((name, Database(decrypt(loader()))))
        except Exception as error:
            print(f"{name}: ulanmadi — {error}", flush=True)
    return sources


def main():
    sources = load_sources()
    if not sources:
        raise SystemExit("Hech qaysi bazaga ulanib bo'lmadi")
    print("== Faqat SELECT so'rovlari; hech qanday yozuv bajarilmaydi ==", flush=True)
    results = {}
    for name, database in sources:
        try:
            rows = database.run_many([sql for _, sql in QUERIES])
            results[name] = {key: value for (key, _), value in zip(QUERIES, rows)}
            print(f"{name}: so'rovlar bajarildi", flush=True)
        except Exception as error:
            print(f"{name}: so'rov xatosi — {error}", flush=True)
    for key, label in LABELS:
        parts = []
        for name, _ in sources:
            value = results.get(name, {}).get(key, "o'qilmadi")
            if isinstance(value, Exception):
                value = f"xato: {value}"
            elif isinstance(value, list):
                value = value[0].get("n", "?") if value else "?"
            parts.append(f"{name}={value}")
        print(f"{label}: " + " | ".join(parts), flush=True)
    all_numbers = set()
    for values in results.values():
        rows = values.get("op_numbers", [])
        if isinstance(rows, list):
            all_numbers.update(int(row["epizod_number"]) for row in rows if row.get("epizod_number") is not None)
    if all_numbers:
        print(f"One Piece qism raqamlari ittifoqi: {len(all_numbers)} ta ({format_ranges(all_numbers)})", flush=True)
        for name, _ in sources:
            rows = results.get(name, {}).get("op_numbers", [])
            if not isinstance(rows, list):
                continue
            present = {int(row["epizod_number"]) for row in rows if row.get("epizod_number") is not None}
            missing = sorted(all_numbers - present)
            print(f"{name}: ittifoqqa nisbatan yetishmayotgan {len(missing)} ta — {format_ranges(missing)}", flush=True)
    print("Diagnostika tugadi; baza ma'lumotlari o'zgartirilmadi.", flush=True)


if __name__ == "__main__":
    main()
