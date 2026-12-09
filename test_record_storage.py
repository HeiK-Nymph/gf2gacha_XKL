#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""抽卡记录落盘回归：原子写 / 滚动备份 / 非法记录名 / 本地文件损坏保护

不创建窗口、不联网、不碰真实 records 目录（把 main.__file__ 指到临时目录）。

运行：python test_record_storage.py
"""
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT))

import main  # noqa: E402


def rec(pool_id, item, time_value):
    return {"pool_id": pool_id, "item": item, "time": time_value, "item_num": 1}


def page(records, next_value=""):
    return {"code": 0, "message": "OK", "data": {"list": records, "next": next_value}}


def gacha(character_pages):
    return {
        "permanent_pool": [],
        "character_pool": character_pages,
        "weapon_pool": [],
        "custom_character_pool": [],
        "custom_weapon_pool": [],
    }


def flatten(pages):
    out = []
    for one in pages:
        out.extend((one.get("data") or {}).get("list") or [])
    return out


class RecordStorageTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="xkl_records_")
        self.root = Path(self.tmp.name)
        patcher = mock.patch.object(main, "__file__", str(self.root / "main.py"))
        patcher.start()
        self.addCleanup(patcher.stop)
        with mock.patch.object(main.GachaApp, "_cleanup_old_updater"):
            self.app = main.GachaApp()
        self.records_dir = self.root / "records"

    def tearDown(self):
        self.tmp.cleanup()

    def test_first_save_writes_file(self):
        res = self.app.export_record("1001", gacha([page([rec(1, 10, 1700000000)])]))
        self.assertEqual(res["status"], "success", res)
        saved = json.loads((self.records_dir / "1001.json").read_text(encoding="utf-8"))
        self.assertEqual(len(flatten(saved["character_pool"])), 1)
        # 首存没有旧文件，不产生备份
        self.assertFalse((self.records_dir / "1001.json.bak").exists())
        # 不留临时文件
        self.assertEqual(list(self.records_dir.glob("*.tmp")), [])

    def test_second_save_merges_and_keeps_rolling_backup(self):
        first = gacha([page([rec(1, 10, 1700000000), rec(1, 11, 1700000001)])])
        self.assertEqual(self.app.export_record("1001", first)["status"], "success")
        first_bytes = (self.records_dir / "1001.json").read_bytes()

        second = gacha([page([rec(1, 12, 1700000002), rec(1, 11, 1700000001)])])
        res = self.app.export_record("1001", second)
        self.assertEqual(res["status"], "success", res)

        saved = json.loads((self.records_dir / "1001.json").read_text(encoding="utf-8"))
        items = [r["item"] for r in flatten(saved["character_pool"])]
        self.assertEqual(sorted(items), [10, 11, 12], "合并后既不能丢旧记录，也不能重复")
        # 备份是合并前那一版，原样可回滚
        bak = self.records_dir / "1001.json.bak"
        self.assertTrue(bak.is_file())
        self.assertEqual(bak.read_bytes(), first_bytes)

    def test_write_failure_keeps_original_intact(self):
        self.assertEqual(self.app.export_record("1001", gacha([page([rec(1, 10, 1700000000)])]))["status"], "success")
        before = (self.records_dir / "1001.json").read_bytes()

        with mock.patch.object(main.os, "replace", side_effect=OSError("磁盘满")):
            res = self.app.export_record("1001", gacha([page([rec(1, 99, 1700000009)])]))

        self.assertEqual(res["status"], "error")
        self.assertEqual((self.records_dir / "1001.json").read_bytes(), before, "写失败不能动原文件")
        self.assertEqual(list(self.records_dir.glob("*.tmp")), [], "失败要清掉临时文件")

    def test_invalid_record_id_rejected(self):
        for bad in ("", "   ", "../evil", "a/b", "x" * 65, "中文uid"):
            res = self.app.export_record(bad, gacha([page([rec(1, 10, 1700000000)])]))
            self.assertEqual(res["status"], "error", f"{bad!r} 应该被拒绝")
        self.assertFalse((self.root / "evil.json").exists())
        self.assertEqual(list(self.records_dir.glob("*.json")) if self.records_dir.exists() else [], [])

    def test_corrupt_local_file_is_not_overwritten(self):
        self.records_dir.mkdir(parents=True, exist_ok=True)
        target = self.records_dir / "1001.json"
        target.write_text("{not json", encoding="utf-8")

        res = self.app.export_record("1001", gacha([page([rec(1, 10, 1700000000)])]))

        self.assertEqual(res["status"], "error")
        self.assertEqual(target.read_text(encoding="utf-8"), "{not json", "解析失败不能覆盖用户原文件")

    def test_structure_anomaly_is_reported(self):
        self.records_dir.mkdir(parents=True, exist_ok=True)
        target = self.records_dir / "1001.json"
        target.write_text("[1, 2, 3]", encoding="utf-8")

        res = self.app.export_record("1001", gacha([page([rec(1, 10, 1700000000)])]))

        self.assertEqual(res["status"], "error")
        self.assertEqual(json.loads(target.read_text(encoding="utf-8")), [1, 2, 3])

    # ---- 账号管理：删除某个 UID 的记录 ----
    def test_delete_record_removes_backup_too(self):
        self.assertEqual(self.app.export_record("1001", gacha([page([rec(1, 10, 1700000000)])]))["status"], "success")
        self.assertEqual(self.app.export_record("1001", gacha([page([rec(1, 11, 1700000001)])]))["status"], "success")
        self.assertTrue((self.records_dir / "1001.json.bak").is_file())

        res = self.app.delete_record("1001")

        self.assertEqual(res["status"], "success", res)
        self.assertFalse((self.records_dir / "1001.json").exists())
        self.assertFalse((self.records_dir / "1001.json.bak").exists())
        self.assertEqual(self.app.get_record_list()["data"], [])

    def test_delete_record_rejects_bad_or_missing(self):
        self.assertEqual(self.app.delete_record("../evil")["status"], "error")
        self.assertEqual(self.app.delete_record("")["status"], "error")
        self.assertEqual(self.app.delete_record("9999")["status"], "error")
        self.assertFalse((self.root / "evil.json").exists())


if __name__ == "__main__":
    unittest.main(verbosity=2)
