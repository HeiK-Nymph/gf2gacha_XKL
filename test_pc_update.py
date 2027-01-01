"""旧三文件伴随文件判定规则回归（与 Rust updater::legacy_companions 同组样例）。"""
import json
import tempfile
import unittest
from pathlib import Path

from backend import pc_update

ROOT = Path(__file__).resolve().parent
FIXTURE = json.loads(
    (ROOT / "tools" / "legacy_companion_cases.json").read_text(encoding="utf-8")
)


class LegacyCompanionTests(unittest.TestCase):
    def test_shared_fixture_cases(self):
        dll = FIXTURE["dll_bytes_utf8"].encode("utf-8")
        for case in FIXTURE["cases"]:
            with self.subTest(case=case["name"]), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                if "manifest_raw" in case:
                    (root / "package.json").write_text(case["manifest_raw"], encoding="utf-8")
                elif case.get("manifest") is not None:
                    (root / "package.json").write_text(
                        json.dumps(case["manifest"], ensure_ascii=False), encoding="utf-8"
                    )
                if case.get("dll"):
                    (root / "WebView2Loader.dll").write_bytes(dll)
                result = pc_update.legacy_native_files(root)
                self.assertEqual(bool(result["files"]), case["clean"], result)
                if case["clean"]:
                    self.assertEqual(result["files"], ["WebView2Loader.dll", "package.json"])
                    self.assertEqual(result["reason"], "")
                elif case["name"] == "missing_package_json":
                    self.assertEqual(result["reason"], "")
                else:
                    self.assertTrue(result["reason"], result)

    def test_recovery_failure_keeps_backup_and_retries(self):
        with tempfile.TemporaryDirectory() as tmp:
            app_root = Path(tmp) / "app"
            internal = app_root / "_internal"
            txn_id = "20260101000000-fail"
            txn_dir = internal / "logs" / "updates" / txn_id
            backup_dir = txn_dir / "backup"
            backup_dir.mkdir(parents=True)
            (app_root / "gf2gacha_XKL.exe").write_bytes(b"new-broken")
            (backup_dir / "missing-backup.exe").write_bytes(b"unused")
            journal = {
                "txn_id": txn_id, "state": "installing", "from": "1.1.18",
                "target_version": "2.0.0", "target_build": 20000,
                "backups": [{
                    "name": "gf2gacha_XKL.exe", "existed": True,
                    "backup": str(backup_dir / "missing.exe"),  # 故意缺失
                    "sha256": "0" * 64,
                }],
            }
            (txn_dir / "journal.json").write_text(json.dumps(journal), encoding="utf-8")
            (internal / "logs" / "updates" / "current.json").write_text(
                json.dumps({"txn_id": txn_id, "state": "installing"}), encoding="utf-8")
            result = pc_update.recover_interrupted(app_root, internal, log=lambda *_: None)
            saved = json.loads((txn_dir / "journal.json").read_text(encoding="utf-8"))
            self.assertFalse(result["recovered"])
            self.assertTrue(result["errors"])
            self.assertEqual(saved["state"], "rollback_failed")
            self.assertTrue(saved["rollback_errors"])
            self.assertTrue(backup_dir.is_dir(), "恢复失败必须保留备份")
            # 第二次仍可继续尝试，而不是被当成终态跳过
            result2 = pc_update.recover_interrupted(app_root, internal, log=lambda *_: None)
            self.assertFalse(result2["recovered"])
            self.assertTrue(result2["errors"])


if __name__ == "__main__":
    unittest.main()
