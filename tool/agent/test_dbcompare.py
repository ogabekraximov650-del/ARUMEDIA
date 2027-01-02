import unittest

from dbcompare import format_ranges, normalize_url, result_rows, validate_select


class DbCompareTest(unittest.TestCase):
    def test_faqat_select_ruxsat_given(self):
        validate_select("SELECT COUNT(*) AS n FROM epizod_db")
        validate_select("  select epizod_number from epizod_db")
        for sql in (
            "DELETE FROM epizod_db",
            "UPDATE epizod_db SET url_360p=''",
            "INSERT INTO epizod_db VALUES (1)",
            "SELECT 1; DROP TABLE epizod_db",
        ):
            with self.subTest(sql=sql), self.assertRaises(ValueError):
                validate_select(sql)

    def test_url_normalizatsiyasi(self):
        self.assertEqual(normalize_url("libsql://example.turso.io/"), "https://example.turso.io")
        self.assertEqual(normalize_url(" https://example.com/ "), "https://example.com")

    def test_qism_oraliqlari(self):
        self.assertEqual(format_ranges([8, 1, 2, 3, 5, 7, 7]), "1-3, 5, 7-8")
        self.assertEqual(format_ranges([]), "-")

    def test_hrana_qatorlari(self):
        result = {
            "cols": [{"name": "n"}, {"name": "value"}],
            "rows": [
                [{"type": "integer", "value": "4"}, {"type": "null"}],
                [{"type": "integer", "value": "5"}, {"type": "text", "value": "ok"}],
            ],
        }
        self.assertEqual(result_rows(result), [{"n": "4", "value": None}, {"n": "5", "value": "ok"}])


if __name__ == "__main__":
    unittest.main()
