"""原生自动恢复与 RunOnce 实包回归（第 17、18 节）。

在隔离目录中运行候选 EXE 的 `--native-recover`，断言安装文件、事务日志、备份、
恢复副本、更新状态以及当前用户 RunOnce 注册表的实际状态。会临时使用真实
HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce 的
gf2gacha_XKL_recovery 值，并在结束时恢复原因；如已有外部登记则拒绝运行。

第 18 节新增：
- 启动恢复终态写入阻断（update_state.json / current.json 用同名目录阻断）与解除后重试；
- committed / rolled_back 终态重复执行时修正同事务过期 failed 状态、清理本事务索引，
  以及其他事务的状态、索引与 RunOnce 登记保持不变。

用法：
    python tools/test_native_recovery.py --exe .runtime/native-gnu/release/gf2gacha_XKL.exe
"""
import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
import winreg
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASE = ROOT / ".runtime" / "native-recovery-tests"
RUNONCE_KEY = r"Software\Microsoft\Windows\CurrentVersion\RunOnce"
RUNONCE_VALUE = "gf2gacha_XKL_recovery"
FILES = ("gf2gacha_XKL.exe", "WebView2Loader.dll", "package.json")
failures = []
checks = 0
R18_REPORT = []


def check(label, condition, detail=""):
    global checks
    checks += 1
    print(("  PASS " if condition else "  FAIL ") + label + ("" if condition else f" :: {detail}"), flush=True)
    if not condition:
        failures.append(label)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def sha_file(path):
    return sha(Path(path).read_bytes())


def get_runonce():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUNONCE_KEY) as key:
            return winreg.QueryValueEx(key, RUNONCE_VALUE)[0]
    except OSError:
        return None


def set_runonce(value):
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, RUNONCE_KEY) as key:
        winreg.SetValueEx(key, RUNONCE_VALUE, 0, winreg.REG_SZ, value)


def delete_runonce():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUNONCE_KEY, 0, winreg.KEY_SET_VALUE) as key:
            winreg.DeleteValue(key, RUNONCE_VALUE)
    except OSError:
        pass


def native_command(recovery_exe, install, local, txn):
    return f'"{recovery_exe}" --native-recover "{install}" "{local}" "{txn}"'


def read_json_file(path):
    try:
        return json.loads(Path(path).read_text(encoding="utf-8-sig"))
    except Exception:
        return None


def recovery_api_status(state, local):
    """与 update_state::handle("get_update_status") 一致的对外状态读取口径。"""
    state = state if isinstance(state, dict) else {"phase": "idle"}
    phase = state.get("phase", "idle")
    booted = (
        phase == "switched"
        and state.get("to") == "2.0.0"
        and state.get("target_build") == 20000
    )
    attention = phase in (
        "starting", "downloading", "verified", "extracted", "switching", "backed_up",
        "installing", "switched", "health_check", "failed", "rolled_back", "rollback_requested",
    ) and not booted and state.get("dismissed") is not True
    return {
        "status": "success",
        "phase": phase,
        "needs_attention": attention,
        "can_rollback": False,
        "rolled_back": phase == "rolled_back",
        "from": state.get("from"),
        "to": state.get("to"),
        "error": state.get("error"),
        "updater_log": str(local / "logs" / "updater.log"),
    }


def r18_snapshot(label, case, exit_code):
    state = case.state()
    index_path = case.local / "updates" / "current.json"
    record = {
        "label": label,
        "txn": case.txn,
        "exit_code": exit_code,
        "exe_sha256": sha_file(case.install / "gf2gacha_XKL.exe"),
        "journal": case.journal(),
        "current": read_json_file(index_path),
        "update_state": state,
        "get_update_status": recovery_api_status(state, case.local),
        "backup_dir_present": case.backup_dir.is_dir(),
        "backup_exe_sha256": sha_file(case.backup_file) if case.backup_file.is_file() else None,
        "recovery_exe_present": case.recovery_exe.is_file(),
        "runonce": get_runonce(),
    }
    R18_REPORT.append(record)
    print(f"  INFO snapshot {label}: exit={exit_code} exe={record['exe_sha256'][:12]} "
          f"journal={None if record['journal'] is None else record['journal'].get('state')} "
          f"current={record['current']} state={None if state is None else state.get('phase')} "
          f"api={record['get_update_status']['phase']} backup={record['backup_dir_present']} "
          f"recovery={record['recovery_exe_present']}", flush=True)
    return record


class Case:
    def __init__(self, work, name, candidate, *, backup_bytes=None, recovery_bytes=None):
        self.root = work / name
        self.install = self.root / "install"
        self.local = self.root / "local"
        self.txn = f"20260102{name}"
        self.install.mkdir(parents=True)
        self.local.mkdir(parents=True)
        self.old = backup_bytes if backup_bytes is not None else (b"OLD-EXE-" + name.encode())
        self.new = b"NEW-EXE-" + name.encode()
        (self.install / "gf2gacha_XKL.exe").write_bytes(self.new)
        self.user_file = self.install / "我的说明.txt"
        self.user_file.write_bytes(b"user-own-file")
        self.record = self.local / "records" / "900001.json"
        self.record.parent.mkdir(parents=True)
        self.record.write_bytes(b'{"character_pool":[]}')
        self.user_hash = sha_file(self.user_file)
        self.record_hash = sha_file(self.record)
        self.txn_dir = self.local / "updates" / self.txn
        self.backup_dir = self.txn_dir / "backup"
        self.recovery_dir = self.txn_dir / "recovery"
        self.backup_dir.mkdir(parents=True)
        self.recovery_dir.mkdir(parents=True)
        self.backup_file = self.backup_dir / "gf2gacha_XKL.exe"
        self.backup_file.write_bytes(self.old)
        self.recovery_exe = self.recovery_dir / "recover.exe"
        self.recovery_exe.write_bytes(recovery_bytes if recovery_bytes is not None else candidate.read_bytes())
        self.case_candidate = candidate

    def backups(self):
        return [{
            "name": "gf2gacha_XKL.exe",
            "existed": True,
            "backup": str(self.backup_file),
            "sha256": sha(self.old),
        }]

    def journal_obj(self, state="switched", backups=None, txn_id=None):
        return {
            "txn_id": txn_id if txn_id is not None else self.txn,
            "state": state,
            "from": "1.27.0",
            "target_version": "2.0.0",
            "target_build": 20000,
            "backups": backups if backups is not None else self.backups(),
            "installed": [],
            "removed": [],
            "steps": [],
        }

    def write_journal(self, value):
        path = self.txn_dir / "journal.json"
        if isinstance(value, (bytes, str)):
            path.write_bytes(value.encode() if isinstance(value, str) else value)
        else:
            path.write_text(json.dumps(value, ensure_ascii=False, indent=2), encoding="utf-8")
        path.parent.mkdir(parents=True, exist_ok=True)
        return path

    def write_state(self, state):
        path = self.local / "logs" / "update_state.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(state, ensure_ascii=False), encoding="utf-8")

    def run(self, env_extra=None):
        env = dict(os.environ)
        env.pop("GF2XKL_SKIP_RUNONCE", None)
        env.pop("GF2XKL_TEST_RUNONCE_READONLY", None)
        if env_extra:
            env.update(env_extra)
        return subprocess.run(
            [str(self.case_candidate), "--native-recover", str(self.install), str(self.local), self.txn],
            cwd=str(self.root), env=env, timeout=90,
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, errors="replace",
        )

    @property
    def journal_path(self):
        return self.txn_dir / "journal.json"

    def journal(self):
        try:
            return json.loads(self.journal_path.read_text(encoding="utf-8"))
        except Exception:
            return None

    def state(self):
        try:
            return json.loads((self.local / "logs" / "update_state.json").read_text(encoding="utf-8"))
        except Exception:
            return {}

    def diagnostic(self):
        try:
            return json.loads((self.txn_dir / "recovery_failure.json").read_text(encoding="utf-8"))
        except Exception:
            return {}

    def log(self):
        try:
            return (self.local / "logs" / "updater.log").read_text(encoding="utf-8", errors="replace")
        except Exception:
            return ""

    def assert_unchanged_install(self, label):
        check(f"{label}: 安装文件保持不变", sha_file(self.install / "gf2gacha_XKL.exe") == sha(self.new))
        check(f"{label}: 用户文件与记录保持不变",
              sha_file(self.user_file) == self.user_hash and sha_file(self.record) == self.record_hash)

    def assert_backup_and_recovery_kept(self, label):
        check(f"{label}: 备份保留", self.backup_file.is_file() and sha_file(self.backup_file) == sha(self.old))
        check(f"{label}: 恢复副本保留", self.recovery_exe.is_file())


def test_invalid_journals(work, candidate):
    print("\n[1] journal 缺失 / 截断 / 空备份必须报告失败并保留现场")
    for kind in ("missing", "truncated", "empty"):
        case = Case(work, f"journal-{kind}", candidate)
        if kind == "truncated":
            case.write_journal("{")
        elif kind == "empty":
            case.write_journal(case.journal_obj(state="switched", backups=[]))
        else:
            case.write_journal(case.journal_obj())
            case.journal_path.unlink()
        delete_runonce()
        if kind == "missing":
            # 登录触发场景：原登记可能已消失；即便存在本事务登记也应避免无限重试
            set_runonce(native_command(case.recovery_exe, case.install, case.local, case.txn))
        journal_before = case.journal_path.read_bytes() if case.journal_path.exists() else None
        run = case.run()
        label = f"journal-{kind}"
        check(f"{label}: 返回失败", run.returncode != 0, f"code={run.returncode}")
        case.assert_unchanged_install(label)
        case.assert_backup_and_recovery_kept(label)
        state = case.state()
        check(f"{label}: 状态为 failed 而非 rolled_back",
              state.get("phase") == "failed" and state.get("phase") != "rolled_back", state)
        check(f"{label}: 故障状态记录 txn 与阶段",
              state.get("txn_id") == case.txn and bool(state.get("failure_stage")), state)
        diag = case.diagnostic()
        check(f"{label}: 写入 recovery_failure 诊断",
              diag.get("txn_id") == case.txn and bool(diag.get("failure_stage")) and bool(diag.get("reason")), diag)
        check(f"{label}: 日志包含诊断", "原生恢复失败" in case.log(), case.log()[-300:])
        if journal_before is not None:
            check(f"{label}: 原始 journal 未被覆盖", case.journal_path.read_bytes() == journal_before)
        else:
            check(f"{label}: 缺失的 journal 未被凭空创建", not case.journal_path.exists())
        check(f"{label}: 日志损坏时本事务 RunOnce 已清理（避免无限重试）", get_runonce() is None, get_runonce())
        delete_runonce()


def test_invalid_backups(work, candidate):
    print("\n[2] 备份记录缺失 / 文件缺失 / 摘要不符 / 事务 ID 不符")
    # 主程序记录缺失
    case = Case(work, "backup-missing-main", candidate)
    case.write_journal(case.journal_obj(backups=[{
        "name": "WebView2Loader.dll", "existed": False, "backup": None, "sha256": None
    }]))
    run = case.run()
    check("missing-main: 返回失败", run.returncode != 0, f"code={run.returncode}")
    case.assert_unchanged_install("missing-main")
    case.assert_backup_and_recovery_kept("missing-main")
    diag = case.diagnostic()
    check("missing-main: 明确缺少主程序备份原因", "主程序" in str(diag.get("reason")), diag)

    # 备份文件缺失
    case = Case(work, "backup-file-missing", candidate)
    case.write_journal(case.journal_obj())
    case.backup_file.unlink()
    run = case.run()
    check("backup-file-missing: 返回失败", run.returncode != 0, f"code={run.returncode}")
    case.assert_unchanged_install("backup-file-missing")
    check("backup-file-missing: 恢复副本保留", case.recovery_exe.is_file())
    diag = case.diagnostic()
    check("backup-file-missing: 明确备份缺失原因", "备份文件缺失" in str(diag.get("reason")), diag)

    # 摘要不符
    case = Case(work, "backup-digest", candidate)
    backups = case.backups()
    backups[0]["sha256"] = "0" * 64
    case.write_journal(case.journal_obj(backups=backups))
    run = case.run()
    check("backup-digest: 返回失败", run.returncode != 0, f"code={run.returncode}")
    case.assert_unchanged_install("backup-digest")
    case.assert_backup_and_recovery_kept("backup-digest")
    diag = case.diagnostic()
    check("backup-digest: 明确摘要不符原因", "摘要不符" in str(diag.get("reason")), diag)

    # 事务 ID 不符
    case = Case(work, "txn-mismatch", candidate)
    journal = case.journal_obj(txn_id="other-transaction")
    case.write_journal(journal)
    before = case.journal_path.read_bytes()
    run = case.run()
    check("txn-mismatch: 返回失败", run.returncode != 0, f"code={run.returncode}")
    case.assert_unchanged_install("txn-mismatch")
    case.assert_backup_and_recovery_kept("txn-mismatch")
    check("txn-mismatch: 原 journal 未被覆盖", case.journal_path.read_bytes() == before)
    diag = case.diagnostic()
    check("txn-mismatch: 记录 txn 校验原因", diag.get("failure_stage") == "txn_mismatch", diag)
    delete_runonce()


def test_valid_recovery_and_startable_old_exe(work, candidate):
    print("\n[3] 有效日志：部分恢复后重试成功 + 旧 EXE 可启动")
    case = Case(work, "partial-retry", candidate)
    # 模拟首次恢复已把 EXE 还原、但中断在伴随后缓存前：EXE 已是旧版，另一备份文件仍待恢复
    old_companion = b"OLD-LEGACY-DLL"
    companion_backup = case.backup_dir / "WebView2Loader.dll"
    companion_backup.write_bytes(old_companion)
    backups = case.backups() + [{
        "name": "WebView2Loader.dll", "existed": True,
        "backup": str(companion_backup), "sha256": sha(old_companion)
    }]
    (case.install / "gf2gacha_XKL.exe").write_bytes(case.old)  # 上次中断已恢复
    case.write_journal(case.journal_obj(state="installing", backups=backups))
    delete_runonce()
    command = native_command(case.recovery_exe, case.install, case.local, case.txn)
    set_runonce(command)
    run = case.run()
    check("partial-retry: 重试恢复成功", run.returncode == 0, f"code={run.returncode} err={run.stderr[-300:]}")
    check("partial-retry: EXE 摘要一致为旧版", sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.old))
    restored_companion = case.install / "WebView2Loader.dll"
    check("partial-retry: 伴随文件恢复且摘要一致",
          restored_companion.is_file() and sha_file(restored_companion) == sha(old_companion))
    check("partial-retry: 用户文件与记录不变",
          sha_file(case.user_file) == case.user_hash and sha_file(case.record) == case.record_hash)
    check("partial-retry: journal 标记 rolled_back",
          (case.journal() or {}).get("state") == "rolled_back", case.journal())
    check("partial-retry: 更新状态 rolled_back", case.state().get("phase") == "rolled_back", case.state())
    check("partial-retry: 成功后备份清理", not case.backup_dir.exists())
    check("partial-retry: 成功后恢复副本清理", not case.recovery_dir.exists())
    check("partial-retry: 成功后 RunOnce 登记清除", get_runonce() is None, get_runonce())

    # 重复执行终态：不再切换、不误删
    run2 = case.run()
    check("partial-retry: 已恢复终态重复执行成功且不改文件",
          run2.returncode == 0 and sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.old)
          and sha_file(case.user_file) == case.user_hash)

    # 可启动的旧 EXE 复核：用候选 EXE 本身作为旧版备份，恢复后实际启动 --smoke
    startable = Case(work, "startable-old", candidate, backup_bytes=candidate.read_bytes())
    startable.write_journal(startable.journal_obj(state="switched"))
    delete_runonce()
    run = startable.run()
    check("startable-old: 恢复成功", run.returncode == 0, f"code={run.returncode}")
    restored = startable.install / "gf2gacha_XKL.exe"
    check("startable-old: 旧 EXE 摘要一致", sha_file(restored) == sha_file(candidate))
    data = work / "smoke-data"
    data.mkdir(exist_ok=True)
    (data / "900001.json").write_text(
        '{"character_pool":[{"data":{"list":[{"item":1013,"pool_id":1,"time":1700000000}]}}]}',
        encoding="utf-8")
    smoke = subprocess.run(
        [str(restored), "--smoke", str(data), "1"],
        cwd=str(startable.install), timeout=45,
        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        text=True, errors="replace")
    result = (data / "result.txt").read_text(encoding="utf-8", errors="replace") if (data / "result.txt").exists() else ""
    check("startable-old: 恢复后的旧 EXE 可正常启动",
          smoke.returncode == 0 and result.startswith("smoke_pass"), f"code={smoke.returncode} result={result} err={smoke.stderr[-200:]}")


def test_terminal_states(work, candidate):
    print("\n[4] committed / rolled_back 终态重复执行")
    case = Case(work, "committed-repeat", candidate)
    case.write_journal(case.journal_obj(state="committed"))
    case.write_state({"phase": "ok", "mode": "native", "txn_id": case.txn, "error": ""})
    delete_runonce()
    command = native_command(case.recovery_exe, case.install, case.local, case.txn)
    set_runonce(command)
    run = case.run()
    check("committed: 执行成功", run.returncode == 0, f"code={run.returncode}")
    check("committed: 保持新版 EXE", sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.new))
    check("committed: journal 保持 committed", (case.journal() or {}).get("state") == "committed")
    check("committed: 状态保持 ok", case.state().get("phase") == "ok", case.state())
    check("committed: RunOnce 已清理", get_runonce() is None, get_runonce())
    check("committed: 备份与恢复副本清理", not case.backup_dir.exists() and not case.recovery_dir.exists())
    run2 = case.run()
    check("committed: 重复执行仍保持新版", run2.returncode == 0
          and sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.new)
          and sha_file(case.user_file) == case.user_hash)

    case = Case(work, "rolledback-repeat", candidate)
    (case.install / "gf2gacha_XKL.exe").write_bytes(case.old)
    case.write_journal(case.journal_obj(state="rolled_back"))
    delete_runonce()
    run = case.run()
    check("rolled_back: 重复执行成功且保持旧版", run.returncode == 0
          and sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.old))
    check("rolled_back: journal 保持 rolled_back", (case.journal() or {}).get("state") == "rolled_back")
    check("rolled_back: 用户文件不变", sha_file(case.user_file) == case.user_hash)
    run2 = case.run()
    check("rolled_back: 再次执行仍保持旧版", run2.returncode == 0
          and sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.old))


def test_runonce_retry_and_ownership(work, candidate):
    print("\n[5] RunOnce 重试路径、占用与删除失败")
    # 可重试故障 + 登录触发后登记已消失：恢复失败必须重新登记正确恢复副本+事务
    case = Case(work, "retry-missing-runonce", candidate)
    case.write_journal(case.journal_obj(state="switched"))
    # 让恢复失败：目标 EXE 路径被目录占用
    (case.install / "gf2gacha_XKL.exe").unlink()
    (case.install / "gf2gacha_XKL.exe").mkdir()
    delete_runonce()  # 模拟登录触发时 Windows 已删除 RunOnce 值
    run = case.run()
    check("retry-runonce: 首次恢复失败并返回非零", run.returncode != 0, f"code={run.returncode}")
    state = case.state()
    diag = case.diagnostic()
    check("retry-runonce: 状态 failed 且诊断 retryable",
          state.get("phase") == "failed" and diag.get("retryable") is True and bool(diag.get("failure_stage")), diag)
    check("retry-runonce: 备份保留", case.backup_file.is_file() and sha_file(case.backup_file) == sha(case.old))
    check("retry-runonce: 恢复副本保留", case.recovery_exe.is_file())
    reg = get_runonce()
    expected = native_command(case.recovery_exe, case.install, case.local, case.txn)
    check("retry-runonce: 登记已重建并指向正确恢复副本与事务", reg == expected, reg)
    check("retry-runonce: 登记文件确实存在", case.recovery_exe.is_file())
    # 解除故障后再次触发，成功恢复并清理登记
    (case.install / "gf2gacha_XKL.exe").rmdir()
    run2 = case.run()
    check("retry-runonce: 重试恢复成功", run2.returncode == 0, f"code={run2.returncode}")
    check("retry-runonce: 旧 EXE 恢复且摘要一致", sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.old))
    check("retry-runonce: 成功恢复后 RunOnce 清理", get_runonce() is None, get_runonce())
    check("retry-runonce: 备份与恢复副本清理", not case.backup_dir.exists() and not case.recovery_dir.exists())

    # 其他事务占用：恢复成功不得删除他人登记；恢复失败不得覆盖他人登记
    case = Case(work, "foreign-success", candidate)
    case.write_journal(case.journal_obj(state="switched"))
    foreign = '"C://other//recover.exe" --native-recover "C://other//install" "C://other//local" "other-txn"'
    set_runonce(foreign)
    run = case.run()
    check("foreign-success: 恢复成功", run.returncode == 0, f"code={run.returncode}")
    check("foreign-success: 其他事务登记未被删除", get_runonce() == foreign, get_runonce())
    check("foreign-success: 日志说明未清理其他登记", "其他事务或程序" in case.log(), case.log()[-300:])
    delete_runonce()

    case = Case(work, "foreign-failure", candidate)
    case.write_journal(case.journal_obj(state="switched"))
    (case.install / "gf2gacha_XKL.exe").unlink()
    (case.install / "gf2gacha_XKL.exe").mkdir()
    set_runonce(foreign)
    run = case.run()
    check("foreign-failure: 可重试失败返回非零", run.returncode != 0, f"code={run.returncode}")
    check("foreign-failure: 其他事务登记未被覆盖", get_runonce() == foreign, get_runonce())
    check("foreign-failure: 备份与恢复副本保留",
          case.backup_file.is_file() and case.recovery_exe.is_file())
    delete_runonce()

    # 删除失败：只读权限导致清理登记报错并回读核验；不得触发已提交事务回退
    case = Case(work, "delete-failure", candidate)
    case.write_journal(case.journal_obj(state="committed"))
    case.write_state({"phase": "ok", "mode": "native", "txn_id": case.txn, "error": ""})
    own = native_command(case.recovery_exe, case.install, case.local, case.txn)
    set_runonce(own)
    run = case.run(env_extra={"GF2XKL_TEST_RUNONCE_READONLY": "1"})
    check("delete-failure: 已提交事务保持成功", run.returncode == 0, f"code={run.returncode}")
    check("delete-failure: 仍是新版 EXE（未回退）",
          sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.new))
    check("delete-failure: 状态保持 ok", case.state().get("phase") == "ok", case.state())
    check("delete-failure: 登记清理失败被记录并回读确认仍存在",
          "清理 RunOnce 登记失败" in case.log() and "回读" in case.log(), case.log()[-500:])
    check("delete-failure: 登记值仍存在", get_runonce() == own, get_runonce())
    delete_runonce()


def test_r18_startup_recovery_write_blocking(work, candidate):
    print("\n[6] 启动恢复：update_state.json / current.json 写入阻断后解除并重试")
    for kind in ("state", "current"):
        label = f"r18-block-{kind}"
        case = Case(work, label, candidate)
        case.write_journal(case.journal_obj(state="switched"))
        delete_runonce()
        own = native_command(case.recovery_exe, case.install, case.local, case.txn)
        set_runonce(own)
        blocker = ((case.local / "logs" / "update_state.json") if kind == "state"
                   else (case.local / "updates" / "current.json"))
        blocker.parent.mkdir(parents=True, exist_ok=True)
        blocker.mkdir()

        run = case.run()
        r18_snapshot(f"{label}-first", case, run.returncode)
        check(f"{label}: 首次恢复返回非零", run.returncode != 0, run.returncode)
        check(f"{label}: 旧版 EXE 已恢复", sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.old))
        check(f"{label}: 首次保留备份与恢复副本",
              case.backup_file.is_file() and case.recovery_exe.is_file())
        check(f"{label}: 首次保留本事务 RunOnce 重试登记", get_runonce() == own, get_runonce())
        diag = case.diagnostic() or read_json_file(case.txn_dir / "finalize_failure.json")
        check(f"{label}: 首次写入诊断（阶段/文件/错误）",
              bool(diag) and diag.get("txn_id") == case.txn and bool(diag.get("stage"))
              and bool(diag.get("reason") or diag.get("error")), diag)
        log = case.log()
        check(f"{label}: 日志记录终态收尾失败与事务 ID",
              "终态收尾失败" in log and case.txn in log, log[-400:])

        blocker.rmdir()
        run2 = case.run()
        r18_snapshot(f"{label}-retry", case, run2.returncode)
        check(f"{label}: 解除阻断后重试成功", run2.returncode == 0, run2.returncode)
        check(f"{label}: EXE 保持旧版", sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.old))
        journal = case.journal() or {}
        state = case.state()
        current = read_json_file(case.local / "updates" / "current.json")
        check(f"{label}: 日志终态为 rolled_back", journal.get("state") == "rolled_back", journal.get("state"))
        check(f"{label}: 对外状态为 rolled_back 且带终态标记（不再是 failed）",
              state.get("phase") == "rolled_back" and state.get("finalized") is True
              and state.get("txn_id") == case.txn, state)
        check(f"{label}: 对外状态清除失败提示字段",
              state.get("failure_stage") is None and "终态同步失败" not in str(state.get("error", "")), state)
        check(f"{label}: 当前事务索引为 rolled_back",
              current == {"txn_id": case.txn, "state": "rolled_back"}, current)
        api = recovery_api_status(state, case.local)
        check(f"{label}: get_update_status 为 rolled_back",
              api["phase"] == "rolled_back" and api["rolled_back"] is True, api)
        check(f"{label}: 重试后清理备份、恢复副本与本事务 RunOnce 登记",
              not case.backup_dir.exists() and not case.recovery_dir.exists()
              and get_runonce() is None, get_runonce())
        run3 = case.run()
        r18_snapshot(f"{label}-repeat", case, run3.returncode)
        check(f"{label}: 再次执行保持旧版且不重复切换",
              run3.returncode == 0 and sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.old)
              and (case.state() or {}).get("phase") == "rolled_back")
        delete_runonce()


def test_r18_terminal_sync_isolation(work, candidate):
    print("\n[7] 终态重复执行：同事务过期 failed 与其他事务状态/索引/登记隔离")
    index_path = lambda c: c.local / "updates" / "current.json"

    # A. rolled_back + 同事务过期 failed 对外状态与索引
    case = Case(work, "r18-sync-rolled-self", candidate)
    (case.install / "gf2gacha_XKL.exe").write_bytes(case.old)
    case.write_journal(case.journal_obj(state="rolled_back"))
    case.write_state({"phase": "failed", "mode": "native", "from": "1.27.0", "to": "2.0.0",
                      "target_build": 20000, "txn_id": case.txn, "error": "stale failure"})
    index_path(case).write_text(json.dumps({"txn_id": case.txn, "state": "failed"}), encoding="utf-8")
    own = native_command(case.recovery_exe, case.install, case.local, case.txn)
    delete_runonce()
    set_runonce(own)
    run = case.run()
    r18_snapshot("r18-sync-rolled-self", case, run.returncode)
    check("same-txn rolled_back: 执行成功", run.returncode == 0, run.returncode)
    check("same-txn rolled_back: 保持旧版 EXE", sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.old))
    state = case.state()
    check("same-txn rolled_back: 过期 failed 修正为 rolled_back 并带终态标记",
          state.get("phase") == "rolled_back" and state.get("finalized") is True
          and state.get("txn_id") == case.txn and "stale" not in str(state.get("error", "")), state)
    check("same-txn rolled_back: 索引同步为 rolled_back",
          read_json_file(index_path(case)) == {"txn_id": case.txn, "state": "rolled_back"})
    check("same-txn rolled_back: 清理备份、恢复副本与本事务登记",
          not case.backup_dir.exists() and not case.recovery_dir.exists() and get_runonce() is None)
    api = recovery_api_status(state, case.local)
    check("same-txn rolled_back: get_update_status 为 rolled_back",
          api["phase"] == "rolled_back" and api["rolled_back"] is True, api)

    # B. committed + 同事务过期 failed 对外状态与索引
    case = Case(work, "r18-sync-committed-self", candidate)
    case.write_journal(case.journal_obj(state="committed"))
    case.write_state({"phase": "failed", "mode": "native", "from": "1.27.0", "to": "2.0.0",
                      "target_build": 20000, "txn_id": case.txn, "error": "stale failure"})
    index_path(case).write_text(json.dumps({"txn_id": case.txn, "state": "failed"}), encoding="utf-8")
    own = native_command(case.recovery_exe, case.install, case.local, case.txn)
    delete_runonce()
    set_runonce(own)
    run = case.run()
    r18_snapshot("r18-sync-committed-self", case, run.returncode)
    check("same-txn committed: 执行成功", run.returncode == 0, run.returncode)
    check("same-txn committed: 保持新版 EXE", sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.new))
    state = case.state()
    check("same-txn committed: 过期 failed 修正为 ok 并带终态标记",
          state.get("phase") == "ok" and state.get("finalized") is True
          and state.get("txn_id") == case.txn and state.get("error") == "", state)
    check("same-txn committed: 已完成事务索引已清理", not index_path(case).exists())
    check("same-txn committed: 清理备份、恢复副本与本事务登记",
          not case.backup_dir.exists() and not case.recovery_dir.exists() and get_runonce() is None)
    api = recovery_api_status(state, case.local)
    check("same-txn committed: get_update_status 为 ok 且无需处理",
          api["phase"] == "ok" and api["needs_attention"] is False and api["rolled_back"] is False, api)
    delete_runonce()

    # C. rolled_back + 其他事务的状态、索引与 RunOnce 登记保持不变
    foreign_cmd = native_command("C:/other/recover.exe", "C:/other/install", "C:/other/local", "other-txn")
    case = Case(work, "r18-sync-rolled-foreign", candidate)
    (case.install / "gf2gacha_XKL.exe").write_bytes(case.old)
    case.write_journal(case.journal_obj(state="rolled_back"))
    foreign_state = {"phase": "failed", "mode": "native", "txn_id": "other-txn", "error": "other failure"}
    case.write_state(foreign_state)
    index_path(case).write_text(json.dumps({"txn_id": "other-txn", "state": "rolled_back"}), encoding="utf-8")
    state_path = case.local / "logs" / "update_state.json"
    state_before = state_path.read_bytes()
    index_before = index_path(case).read_bytes()
    delete_runonce()
    set_runonce(foreign_cmd)
    run = case.run()
    r18_snapshot("r18-sync-rolled-foreign", case, run.returncode)
    check("foreign rolled_back: 执行成功且保持旧版",
          run.returncode == 0 and sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.old))
    check("foreign rolled_back: 其他事务对外状态字节不变", state_path.read_bytes() == state_before)
    check("foreign rolled_back: 其他事务索引字节不变", index_path(case).read_bytes() == index_before)
    check("foreign rolled_back: 其他事务 RunOnce 登记不变", get_runonce() == foreign_cmd, get_runonce())
    check("foreign rolled_back: 本事务备份与恢复副本已清理",
          not case.backup_dir.exists() and not case.recovery_dir.exists())
    check("foreign rolled_back: journal 保持 rolled_back",
          (case.journal() or {}).get("state") == "rolled_back")
    delete_runonce()

    # D. committed + 其他事务的状态、索引与 RunOnce 登记保持不变
    case = Case(work, "r18-sync-committed-foreign", candidate)
    case.write_journal(case.journal_obj(state="committed"))
    case.write_state(foreign_state)
    index_path(case).write_text(json.dumps({"txn_id": "other-txn", "state": "staged"}), encoding="utf-8")
    state_path = case.local / "logs" / "update_state.json"
    state_before = state_path.read_bytes()
    index_before = index_path(case).read_bytes()
    delete_runonce()
    set_runonce(foreign_cmd)
    run = case.run()
    r18_snapshot("r18-sync-committed-foreign", case, run.returncode)
    check("foreign committed: 执行成功且保持新版",
          run.returncode == 0 and sha_file(case.install / "gf2gacha_XKL.exe") == sha(case.new))
    check("foreign committed: 其他事务对外状态字节不变", state_path.read_bytes() == state_before)
    check("foreign committed: 其他事务索引字节不变", index_path(case).read_bytes() == index_before)
    check("foreign committed: 其他事务 RunOnce 登记不变", get_runonce() == foreign_cmd, get_runonce())
    check("foreign committed: 本事务备份与恢复副本已清理",
          not case.backup_dir.exists() and not case.recovery_dir.exists())
    check("foreign committed: journal 保持 committed",
          (case.journal() or {}).get("state") == "committed")
    delete_runonce()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=ROOT / ".runtime/native-gnu/release/gf2gacha_XKL.exe")
    parser.add_argument("--work", type=Path, default=None)
    args = parser.parse_args()
    candidate = args.exe.resolve()
    if not candidate.is_file():
        print(f"candidate exe not found: {candidate}", file=sys.stderr)
        return 2
    original = get_runonce()
    if original is not None:
        print(f"当前用户已存在 RunOnce 登记 {RUNONCE_VALUE}={original!r}；为避免覆盖已有登记，拒绝运行本测试。", file=sys.stderr)
        return 2
    if args.work:
        work = args.work.resolve()
        if work.exists():
            shutil.rmtree(work)
    else:
        work = BASE / time.strftime("%Y%m%d-%H%M%S")
    work.mkdir(parents=True, exist_ok=True)
    candidate_copy = work / "candidate-recover.exe"
    shutil.copy2(candidate, candidate_copy)
    print(f"candidate={candidate} sha256={sha_file(candidate)}")
    print(f"work={work}")
    try:
        test_invalid_journals(work, candidate_copy)
        test_invalid_backups(work, candidate_copy)
        test_valid_recovery_and_startable_old_exe(work, candidate_copy)
        test_terminal_states(work, candidate_copy)
        test_runonce_retry_and_ownership(work, candidate_copy)
        test_r18_startup_recovery_write_blocking(work, candidate_copy)
        test_r18_terminal_sync_isolation(work, candidate_copy)
    finally:
        if original is None:
            delete_runonce()
        else:
            set_runonce(original)
        if R18_REPORT:
            (work / "r18-report.json").write_text(
                json.dumps(R18_REPORT, ensure_ascii=False, indent=2), encoding="utf-8")
    print("=" * 60)
    print(f"checks={checks} failures={len(failures)}")
    if failures:
        print("FAILED:", failures)
        return 1
    print(f"PASS native recovery suite ({work})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
