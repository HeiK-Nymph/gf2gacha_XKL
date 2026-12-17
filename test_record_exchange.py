#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""记录互导回归：RawJson / MccExcel / EreJson / EreExcel

只碰临时目录（把 main.__file__ 指到临时目录），不启动窗口、不弹框、不联网。

运行：python test_record_exchange.py
"""
import json
import sys
import tempfile
import unittest
from datetime import datetime
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT))

import main  # noqa: E402
from backend import record_exchange as rx  # noqa: E402


def rec(pool_id, item, timestamp, item_num=1):
    return {"pool_id": pool_id, "item": item, "time": timestamp, "item_num": item_num}


def flatten(pages):
    out = []
    for page in pages or []:
        out.extend((page.get("data") or {}).get("list") or [])
    return out


class ExchangeTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="xkl_exchange_")
        self.root = Path(self.tmp.name)
        self.records_dir = self.root / "records"
        patcher = mock.patch.object(main, "__file__", str(self.root / "main.py"))
        patcher.start()
        self.addCleanup(patcher.stop)
        with mock.patch.object(main.GachaApp, "_cleanup_old_updater"):
            self.app = main.GachaApp()

    def tearDown(self):
        self.tmp.cleanup()

    # ---- 辅助 ----
    def _write(self, name, payload):
        path = self.root / name
        path.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
        return path

    def _saved(self, uid="1001"):
        return json.loads((self.records_dir / f"{uid}.json").read_text(encoding="utf-8"))

    # ---- 基础转换 ----
    def test_chrono_roundtrip_keeps_same_second_order(self):
        # 同一秒 10 条：先抽到的 100 在前（旧→新），XKL 内部应存成 109…100（新→旧）
        chrono = [rec(261001, 100 + i, 1700000000) for i in range(10)]
        pools = {3: chrono}
        gacha = rx.chrono_to_gacha(pools)
        items = [r["item"] for r in flatten(gacha["character_pool"])]
        self.assertEqual(items, list(range(109, 99, -1)))
        back = rx.gacha_to_chrono(gacha)[3]
        self.assertEqual([r["item"] for r in back], [100 + i for i in range(10)])

    def test_raw_json_roundtrip(self):
        chrono = {1: [rec(1, 10, 1700000000)], 3: [rec(2, 20, 1700000001), rec(2, 21, 1700000002)]}
        target = self.root / "out.json"
        count = rx.write_raw_json(target, chrono)
        self.assertEqual(count, 3)
        payload = json.loads(target.read_text(encoding="utf-8"))
        self.assertEqual(set(payload), {"1", "3"})
        self.assertEqual([row["item"] for row in payload["3"]], [20, 21])
        parsed = rx.read_raw_json(target)
        self.assertEqual([row["item"] for row in parsed[3]], [20, 21])

    # ---- RawJson 导入 ----
    def test_import_raw_json_merges_and_backs_up(self):
        first = self._write("a.json", {"3": [rec(1, 10, 1700000000), rec(1, 11, 1700000001)]})
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(first), None)):
            res = self.app.import_raw_json("1001", False)
        self.assertEqual(res["status"], "success", res)
        self.assertIn("新增 2 条", res["message"])
        self.assertEqual(len(flatten(self._saved()["character_pool"])), 2)
        self.assertFalse((self.records_dir / "1001.json.bak").exists())

        second = self._write("b.json", {"3": [rec(1, 11, 1700000001), rec(1, 12, 1700000002)]})
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(second), None)):
            res = self.app.import_raw_json("1001", False)
        self.assertEqual(res["status"], "success", res)
        self.assertIn("新增 1 条", res["message"])
        self.assertEqual(len(flatten(self._saved()["character_pool"])), 3)
        self.assertTrue((self.records_dir / "1001.json.bak").exists())

    def test_import_raw_json_reverse_flag(self):
        chrono = [rec(3, 30, 1700000000), rec(3, 31, 1700000001), rec(3, 32, 1700000002)]
        newest_first = list(reversed(chrono))
        path = self._write("rev.json", {"4": newest_first})
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(path), None)):
            res = self.app.import_raw_json("2002", True)
        self.assertEqual(res["status"], "success", res)
        saved = flatten(self._saved("2002")["weapon_pool"])
        self.assertEqual([r["item"] for r in saved], [32, 31, 30])  # 新→旧

    def test_import_is_idempotent(self):
        payload = {"6": [rec(5, 50, 1700000000), rec(5, 51, 1700000001)]}
        path = self._write("same.json", payload)
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(path), None)):
            self.app.import_raw_json("3003", False)
            self.app.import_raw_json("3003", False)
        self.assertEqual(len(flatten(self._saved("3003")["custom_character_pool"])), 2)

    def test_import_cancelled(self):
        with mock.patch.object(self.app, "_pick_open_file", return_value=(None, None)):
            res = self.app.import_raw_json("1001", False)
        self.assertEqual(res["status"], "cancelled")
        self.assertFalse(self.records_dir.exists())

    def test_import_corrupt_json(self):
        path = self.root / "bad.json"
        path.write_text("{not json", encoding="utf-8")
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(path), None)):
            res = self.app.import_raw_json("1001", False)
        self.assertEqual(res["status"], "error")
        self.assertIn("RawJson", res["message"])
        self.assertFalse((self.records_dir / "1001.json").exists())

    # ---- MccExcel ----
    def test_mcc_excel_roundtrip_and_skip_pools(self):
        chrono = {
            1: [rec(11, 111, 1700000000), rec(11, 112, 1700000001)],
            5: [rec(15, 115, 1700000002)],  # XKL 没有初始采购池，应跳过
        }
        target = self.root / "mcc.xlsx"
        count = rx.write_mcc_excel(target, chrono, name_of=lambda item_id: "名字")
        self.assertEqual(count, 3)

        parsed = rx.read_mcc_excel(target)
        self.assertEqual([r["item"] for r in parsed[1]], [111, 112])
        self.assertEqual(parsed[1][0]["time"], 1700000000)

        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(target), None)):
            res = self.app.import_mcc_excel("1001")
        self.assertEqual(res["status"], "success", res)
        self.assertIn("初始采购", res["message"])
        saved = self._saved()
        self.assertEqual(len(flatten(saved["permanent_pool"])), 2)
        self.assertEqual(flatten(saved["character_pool"]), [])

    def test_mcc_excel_only_unknown_pools_is_error(self):
        target = self.root / "only5.xlsx"
        rx.write_mcc_excel(target, {5: [rec(1, 2, 1700000000)]})
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(target), None)):
            res = self.app.import_mcc_excel("1001")
        self.assertEqual(res["status"], "error")
        self.assertIn("没有可导入", res["message"])

    # ---- EreJson ----
    def test_import_ere_json(self):
        payload = {
            "result": [
                ["3", [[11036, 0, 0, 0, 261001, 1700000000], [11037, 0, 0, 0, 261001, 1700000001]]],
                ["8", [[1, 0, 0, 0, 999, 1700000002]]],
            ]
        }
        path = self._write("ere.json", payload)
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(path), None)):
            res = self.app.import_ere_json("4004")
        self.assertEqual(res["status"], "success", res)
        self.assertIn("神秘箱", res["message"])
        saved = flatten(self._saved("4004")["character_pool"])
        self.assertEqual([r["item"] for r in saved], [11037, 11036])
        self.assertEqual(saved[0]["pool_id"], 261001)

    # ---- EreExcel ----
    def _ere_excel(self, rows, sheet="定向采购", path=None):
        from openpyxl import Workbook

        workbook = Workbook()
        workbook.remove(workbook.active)
        ws = workbook.create_sheet(sheet)
        ws.append(["时间", "备注", "类别", "名称"])
        for row in rows:
            ws.append(row)
        target = path or (self.root / "ere.xlsx")
        workbook.save(str(target))
        workbook.close()
        return target

    def test_desktop_item_tables_are_sufficient(self):
        tables = self.root / "json"
        tables.mkdir()
        self._write("json/ssr.json", {"SSR_character": {"12": "角色甲"}})
        self._write("json/non_ssr.json", {"R_weapon": {"32": "武器乙", "33": "武器乙"}})
        self._write("json/catalog.json", {"items": {
            "12": {"type": "character", "name": "错误角色"},
            "32": {"type": "weapon", "name": "错误武器"},
        }})
        self.assertEqual(rx.load_name_maps(self.root), ({"角色甲": 12}, {"武器乙": 32}))
        self.assertEqual(rx.load_item_names(self.root), {12: "角色甲", 32: "武器乙", 33: "武器乙"})

    def test_import_ere_excel_resolves_names(self):
        character, weapon = rx.load_name_maps()
        name, item_id = next(iter(character.items()))
        timestamp = 1700000000
        target = self._ere_excel([[
            datetime.fromtimestamp(timestamp).strftime(rx.TIME_FORMAT), 261001, "角色", name,
        ]])
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(target), None)):
            res = self.app.import_ere_excel("5005")
        self.assertEqual(res["status"], "success", res)
        saved = flatten(self._saved("5005")["character_pool"])
        self.assertEqual(saved[0]["item"], item_id)
        self.assertEqual(saved[0]["time"], timestamp)

    def test_import_ere_excel_unknown_name_rejected(self):
        target = self._ere_excel([[
            datetime.fromtimestamp(1700000000).strftime(rx.TIME_FORMAT), 261001, "角色", "不存在的角色名",
        ]])
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(target), None)):
            res = self.app.import_ere_excel("5005")
        self.assertEqual(res["status"], "error")
        self.assertIn("无法反查", res["message"])
        self.assertFalse((self.records_dir / "5005.json").exists())

    # ---- 两步导入（先 preview 拿 uid，再按目标 uid 合并）----
    def test_preview_reports_uid_from_ere_json(self):
        payload = {
            "account": "3898920",
            "result": [["3", [[11036, 0, 0, 0, 261001, 1700000000]]]],
        }
        path = self._write("ere_acc.json", payload)
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(path), None)):
            res = self.app.exchange_preview("ere_json")
        self.assertEqual(res["status"], "success", res)
        self.assertEqual(res["uid"], "3898920")
        self.assertEqual(res["total"], 1)
        self.assertTrue(res["file"].endswith("ere_acc.json"))
        # preview 只读不写
        self.assertFalse(self.records_dir.exists())

    def test_preview_ignores_non_numeric_account(self):
        payload = {"account": "not-a-uid", "result": [["3", [[11036, 0, 0, 0, 261001, 1700000000]]]]}
        path = self._write("ere_bad_acc.json", payload)
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(path), None)):
            res = self.app.exchange_preview("ere_json")
        self.assertEqual(res["status"], "success", res)
        self.assertIsNone(res["uid"])

    def test_import_creates_record_for_new_uid(self):
        path = self._write("raw_new.json", {"3": [rec(1, 10, 1700000000)]})
        with mock.patch.object(self.app, "_pick_open_file", return_value=(str(path), None)):
            preview = self.app.exchange_preview("raw_json")
        self.assertIsNone(preview["uid"])

        res = self.app.exchange_import("raw_json", preview["file"], "7777")
        self.assertEqual(res["status"], "success", res)
        self.assertIn("7777", res["message"])
        saved = self._saved("7777")
        self.assertEqual(len(flatten(saved["character_pool"])), 1)
        self.assertEqual(len(flatten(saved["weapon_pool"])), 0)

    def test_exchange_import_rejects_bad_uid(self):
        path = self._write("raw_bad_uid.json", {"3": [rec(1, 10, 1700000000)]})
        for bad in ("", "../evil", "a/b", "x" * 65):
            res = self.app.exchange_import("raw_json", str(path), bad)
            self.assertEqual(res["status"], "error", bad)
        self.assertFalse(self.records_dir.exists())

    def test_exchange_import_missing_file(self):
        res = self.app.exchange_import("raw_json", str(self.root / "missing.json"), "1234")
        self.assertEqual(res["status"], "error")
        self.assertIn("不存在", res["message"])

    def test_preview_cancelled(self):
        with mock.patch.object(self.app, "_pick_open_file", return_value=(None, None)):
            res = self.app.exchange_preview("raw_json")
        self.assertEqual(res["status"], "cancelled")



        character, weapon = rx.load_name_maps()
        self.assertGreaterEqual(len(character), 60)
        self.assertGreaterEqual(len(weapon), 190)
        names = rx.load_item_names()
        self.assertGreaterEqual(len(names), 250)

    def test_export_raw_json_and_mcc(self):
        gacha = {
            "permanent_pool": rx.to_pages([rec(1, 10, 1700000001), rec(1, 11, 1700000000)]),
            "character_pool": rx.to_pages([rec(2, 20, 1700000002)]),
            "weapon_pool": [], "custom_character_pool": [], "custom_weapon_pool": [],
        }
        self.assertEqual(self.app.export_record("6006", gacha)["status"], "success")

        out_dir = self.root / "out"
        out_dir.mkdir()
        with mock.patch.object(self.app, "_pick_directory", return_value=(str(out_dir), None)):
            res = self.app.export_raw_json("6006")
            self.assertEqual(res["status"], "success", res)
            raw_files = list(out_dir.glob("gf2gacha-raw-*.json"))
            self.assertEqual(len(raw_files), 1)
            payload = json.loads(raw_files[0].read_text(encoding="utf-8"))
            self.assertEqual([row["time"] for row in payload["1"]], [1700000000, 1700000001])

            res = self.app.export_mcc_excel("6006")
            self.assertEqual(res["status"], "success", res)
            excel_files = list(out_dir.glob("gf2gacha-excel-*.xlsx"))
            self.assertEqual(len(excel_files), 1)
            parsed = rx.read_mcc_excel(excel_files[0])
            self.assertEqual(len(parsed[1]), 2)

    def test_export_missing_record(self):
        res = self.app.export_raw_json("9999")
        self.assertEqual(res["status"], "error")
        self.assertIn("还没有", res["message"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
