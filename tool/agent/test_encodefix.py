import contextlib
import io
import sqlite3
import unittest

from tool.agent import encodefix


ORIGINAL = 1798730413374


def job(old=335, state="queued"):
    return {"anime_id": 5, "season_id": 1, "epizod_id": 1586, "queued_at": old,
            "state": state, "done": "", "runner": "", "lease_until": 0, "attempts": 0}


def quality(timestamp=ORIGINAL, name="360p", state="queued"):
    return {"anime_id": 5, "season_id": 1, "epizod_id": 1586, "quality": name,
            "queued_at": timestamp, "state": state, "runner": "", "lease_until": 0}


def r2(timestamp=ORIGINAL, suffix=""):
    return {"anime_id": 5, "season_id": 1, "epizod_id": 1586, "quality": "360p",
            "queued_at": timestamp, "file_name": f"ep_5_1_1586_360p_{timestamp}{suffix}.mp4",
            "state": "uploaded"}


def tg(timestamp=ORIGINAL, suffix=""):
    return {"anime_id": 5, "season_id": 1, "epizod_id": 1586,
            "file_name": f"ep_5_1_1586_360p_{timestamp}{suffix}.mp4"}


def episode(created=ORIGINAL):
    return {"anime_id": 5, "season_id": 1, "epizod_id": 1586,
            "epizod_number": 335, "created_at": created}


class FakeBridge:
    def __init__(self, jobs, qrows, r2rows=None, tgrows=None, episodes=None, change_second=False):
        self.jobs = jobs
        self.qrows = qrows
        self.r2rows = r2rows or []
        self.tgrows = tgrows or []
        self.episodes = episodes or []
        self.change_second = change_second
        self.job_reads = 0
        self.updated = False
        self.qupdated = False
        self.calls = []

    def __call__(self, act, payload):
        sql = payload["q"]
        self.calls.append(sql)
        if sql.startswith("UPDATE encode_jobs"):
            self.updated = True
            return {"ok": True}
        if sql.startswith("UPDATE encode_q"):
            self.qupdated = True
            return {"ok": True}
        if sql.startswith("SELECT COUNT(*) AS n FROM encode_jobs"):
            return {"ok": True, "rows": [{"n": 1}]}
        if sql.startswith("SELECT COUNT(*) AS n FROM encode_q"):
            return {"ok": True, "rows": [{"n": 1}]}
        if sql == encodefix.JOBS_SQL:
            self.job_reads += 1
            if self.updated:
                rows = []
            elif self.change_second and self.job_reads > 1:
                rows = [{**self.jobs[0], "queued_at": 336}]
            else:
                rows = self.jobs
            return {"ok": True, "rows": rows}
        if sql == encodefix.Q_SQL:
            return {"ok": True, "rows": [] if self.updated else self.qrows}
        if sql == encodefix.R2_SQL:
            return {"ok": True, "rows": [] if self.updated else self.r2rows}
        if sql == encodefix.TG_SQL:
            return {"ok": True, "rows": [] if self.updated else self.tgrows}
        if sql == encodefix.EP_SQL:
            return {"ok": True, "rows": [] if self.updated else self.episodes}
        raise AssertionError(sql)


class BuildPlanTests(unittest.TestCase):
    def test_valid_original_timestamp_and_files(self):
        plan, backup, errors = encodefix.build_plan(
            [job()], [quality(), quality(name="480p")], [r2(suffix="_f")], [tg(), tg(suffix="_f")])
        self.assertEqual(errors, [])
        self.assertEqual(plan[0]["old_queued_at"], 335)
        self.assertEqual(plan[0]["queued_at"], ORIGINAL)
        self.assertEqual(backup[0]["restored_queued_at"], ORIGINAL)

    def test_conflicting_quality_timestamps_are_rejected(self):
        plan, _, errors = encodefix.build_plan([job()], [quality(), quality(ORIGINAL + 1)], [], [])
        self.assertEqual(plan, [])
        self.assertTrue(errors)

    def test_running_job_is_rejected(self):
        plan, _, errors = encodefix.build_plan([job(state="running")], [quality()], [], [])
        self.assertEqual(plan, [])
        self.assertTrue(errors)

    def test_old_file_names_are_rejected(self):
        plan, _, errors = encodefix.build_plan([job()], [quality()], [r2(335)], [tg(335)])
        self.assertEqual(plan, [])
        self.assertTrue(errors)

    def test_missing_all_original_sources_is_rejected(self):
        plan, _, errors = encodefix.build_plan([job()], [], [], [])
        self.assertEqual(plan, [])
        self.assertTrue(errors)

    def test_episode_creation_restores_damaged_quality_row(self):
        plan, _, errors = encodefix.build_plan([job()], [quality(335)], [r2()], [tg()], [episode()])
        self.assertEqual(errors, [])
        self.assertEqual(plan[0]["queued_at"], ORIGINAL)
        self.assertEqual(plan[0]["q_updates"], [{"quality": "360p", "old_queued_at": 335}])

    def test_episode_creation_covers_missing_quality_rows(self):
        plan, _, errors = encodefix.build_plan([job()], [], [], [], [episode()])
        self.assertEqual(errors, [])
        self.assertEqual(plan[0]["queued_at"], ORIGINAL)
        self.assertEqual(plan[0]["q_updates"], [])

    def test_episode_and_quality_conflict_is_rejected(self):
        plan, _, errors = encodefix.build_plan([job()], [quality(ORIGINAL + 1)], [], [], [episode()])
        self.assertEqual(plan, [])
        self.assertTrue(errors)

    def test_running_quality_is_rejected(self):
        plan, _, errors = encodefix.build_plan([job()], [quality(335, state="running")], [], [], [episode()])
        self.assertEqual(plan, [])
        self.assertTrue(errors)


class RunTests(unittest.TestCase):
    def test_dry_run_never_updates(self):
        bridge = FakeBridge([job()], [quality()], [r2()], [tg()])
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            encodefix.run(bridge, apply=False)
        self.assertFalse(bridge.updated)
        self.assertIn("DRY-RUN", output.getvalue())

    def test_apply_prints_backup_and_updates(self):
        bridge = FakeBridge([job()], [quality()], [r2()], [tg()])
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            encodefix.run(bridge, apply=True)
        self.assertTrue(bridge.updated)
        self.assertIn("ENCODEFIX_BACKUP_BEGIN", output.getvalue())
        self.assertIn("UPDATE tugadi", output.getvalue())
        update = next(sql for sql in bridge.calls if sql.startswith("UPDATE encode_jobs"))
        self.assertIn("state='queued'", update)
        self.assertIn("WHEN 1586 THEN 335", update)
        self.assertIn(f"WHEN 1586 THEN {ORIGINAL}", update)

    def test_apply_updates_damaged_quality_row(self):
        bridge = FakeBridge([job()], [quality(335)], [r2()], [tg()], [episode()])
        with contextlib.redirect_stdout(io.StringIO()):
            encodefix.run(bridge, apply=True)
        self.assertTrue(bridge.qupdated)
        update = next(sql for sql in bridge.calls if sql.startswith("UPDATE encode_q"))
        self.assertIn("state='queued'", update)
        self.assertIn("WHEN '360p' THEN 335", update)

    def test_apply_aborts_when_plan_changes(self):
        bridge = FakeBridge([job()], [quality()], [r2()], [tg()], change_second=True)
        with contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaises(SystemExit):
                encodefix.run(bridge, apply=True)
        self.assertFalse(bridge.updated)


class SqlTests(unittest.TestCase):
    def test_update_is_single_guarded_statement(self):
        row = {"anime_id": 5, "season_id": 1, "epizod_id": 1586,
               "old_queued_at": 335, "queued_at": ORIGINAL}
        sql = encodefix.update_sql([row])
        self.assertTrue(sql.startswith("UPDATE encode_jobs"))
        self.assertNotIn(";", sql)
        self.assertIn("state='queued'", sql)
        self.assertIn("queued_at = CASE epizod_id", sql)
        self.assertTrue(encodefix.verify_sql([row]).endswith("LIMIT 1"))

    def test_update_and_verify_work_in_sqlite(self):
        row = {"anime_id": 5, "season_id": 1, "epizod_id": 1586,
               "old_queued_at": 335, "queued_at": ORIGINAL}
        db = sqlite3.connect(":memory:")
        db.execute("CREATE TABLE encode_jobs (anime_id INTEGER, season_id INTEGER, epizod_id INTEGER, queued_at INTEGER, state TEXT)")
        db.execute("INSERT INTO encode_jobs VALUES (5,1,1586,335,'queued')")
        db.execute(encodefix.update_sql([row]))
        self.assertEqual(db.execute("SELECT queued_at FROM encode_jobs").fetchone()[0], ORIGINAL)
        self.assertEqual(db.execute(encodefix.verify_sql([row])).fetchone()[0], 1)
        stale = {**row, "old_queued_at": 999}
        self.assertEqual(db.execute(encodefix.update_sql([stale])).rowcount, 0)

    def test_quality_update_and_verify_work_in_sqlite(self):
        row = {"anime_id": 5, "season_id": 1, "epizod_id": 1586, "queued_at": ORIGINAL,
               "q_updates": [{"quality": "360p", "old_queued_at": 335}]}
        db = sqlite3.connect(":memory:")
        db.execute("CREATE TABLE encode_q (anime_id INTEGER, season_id INTEGER, epizod_id INTEGER, quality TEXT, queued_at INTEGER, state TEXT)")
        db.execute("INSERT INTO encode_q VALUES (5,1,1586,'360p',335,'queued')")
        db.execute(encodefix.q_update_sql(row))
        self.assertEqual(db.execute("SELECT queued_at FROM encode_q").fetchone()[0], ORIGINAL)
        self.assertEqual(db.execute(encodefix.q_verify_sql(row)).fetchone()[0], 1)
        stale = {**row, "q_updates": [{"quality": "360p", "old_queued_at": 999}]}
        self.assertEqual(db.execute(encodefix.q_update_sql(stale)).rowcount, 0)

    def test_fetch_queries_work_in_sqlite(self):
        db = sqlite3.connect(":memory:")
        db.execute("CREATE TABLE encode_jobs (anime_id INTEGER, season_id INTEGER, epizod_id INTEGER, queued_at INTEGER, state TEXT, done TEXT, runner TEXT, lease_until INTEGER, attempts INTEGER)")
        db.execute("CREATE TABLE encode_q (anime_id INTEGER, season_id INTEGER, epizod_id INTEGER, quality TEXT, queued_at INTEGER, state TEXT, runner TEXT, lease_until INTEGER)")
        db.execute("CREATE TABLE r2_files (anime_id INTEGER, season_id INTEGER, epizod_id INTEGER, quality TEXT, queued_at INTEGER, file_name TEXT, state TEXT)")
        db.execute("CREATE TABLE tg_files (file_name TEXT)")
        db.execute("CREATE TABLE epizod_db (anime_id INTEGER, season_id INTEGER, epizod_id INTEGER, epizod_number INTEGER, created_at INTEGER)")
        db.execute("INSERT INTO encode_jobs VALUES (5,1,1586,335,'queued','','',0,0)")
        db.execute(f"INSERT INTO encode_q VALUES (5,1,1586,'360p',{ORIGINAL},'queued','',0)")
        name = f"ep_5_1_1586_360p_{ORIGINAL}.mp4"
        db.execute(f"INSERT INTO r2_files VALUES (5,1,1586,'360p',{ORIGINAL},'{name}','uploaded')")
        db.execute(f"INSERT INTO tg_files VALUES ('{name}')")
        db.execute(f"INSERT INTO epizod_db VALUES (5,1,1586,335,{ORIGINAL})")
        for sql in (encodefix.JOBS_SQL, encodefix.Q_SQL, encodefix.R2_SQL,
                    encodefix.TG_SQL, encodefix.EP_SQL):
            self.assertEqual(len(db.execute(sql).fetchall()), 1)


if __name__ == "__main__":
    unittest.main()
