"""第 18 节 worker 实包终态写入故障注入与重试验收。

在隔离目录中运行候选 EXE 的 `--native-update-worker update`：本地 HTTP 服务提供
使用正式 pc-1 私钥签名的清单与单文件目标包，分别对成功提交、健康检查失败自动恢复
两条路径注入 journal.json / current.json / update_state.json 的终态写入故障，并断言：

- 首次失败：非零退出码、EXE 摘要、三个状态文件、备份/恢复副本、RunOnce 实际登记、
  finalize_failure.json 与 updater.log 中记录的事务 ID / 文件 / 阶段 / 系统错误；
- 阻断保持期间重试仍失败且保留重试依据；
- 解除阻断后由 `--native-recover` 完成提交或恢复、清理备份/恢复副本/RunOnce；
- 再次执行保持相同结果且不改变程序文件。

需要不在仓库内的离线发布私钥与 build=20001 目标 EXE（用同一源码
`GF2XKL_BUILD_OVERRIDE=20001` 构建）：

    python tools/test_native_update_terminal.py --exe .runtime/native-gnu/release/gf2gacha_XKL.exe \
        --target-exe .runtime/r18-native-build20001.exe \
        --key "D:/MyProject/本地转移/pc-update-key/pc-1.key"

会临时使用真实 HKCU RunOnce 的 gf2gacha_XKL_recovery 值；如已有外部登记则拒绝运行，
结束时恢复原因。
"""
import argparse
import base64
import hashlib
import json
import os
import shutil
import subprocess
import sys
import threading
import time
import winreg
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASE = ROOT / ".runtime" / "native-terminal-tests"
RUNONCE_KEY = r"Software\Microsoft\Windows\CurrentVersion\RunOnce"
RUNONCE_VALUE = "gf2gacha_XKL_recovery"
CURRENT_VERSION = "2.0.0"
TARGET_BUILD = 20001
TARGET_VERSION = "2.0.0"
failures = []
checks = 0
REPORT = []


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


def read_json(path):
    try:
        return json.loads(Path(path).read_text(encoding="utf-8-sig"))
    except Exception:
        return None


def read_text(path):
    try:
        return Path(path).read_text(encoding="utf-8", errors="replace")
    except Exception:
        return ""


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


def api_status(state, updater_log):
    """与 update_state::handle("get_update_status") 一致的对外状态读取口径。"""
    state = state if isinstance(state, dict) else {"phase": "idle"}
    phase = state.get("phase", "idle")
    booted = (
        phase == "switched"
        and state.get("to") == CURRENT_VERSION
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
        "updater_log": str(updater_log),
    }


def canonical(doc):
    return json.dumps(doc, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()


def make_signer(key_bytes):
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
    signer = Ed25519PrivateKey.from_private_bytes(key_bytes)

    def sign(doc):
        body = dict(doc)
        body.pop("signature", None)
        body["signature"] = base64.b64encode(signer.sign(canonical(body))).decode()
        return json.dumps(body, ensure_ascii=False, indent=2).encode()

    return sign


def make_package(target_bytes, path):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        info = zipfile.ZipInfo("gf2gacha_XKL/gf2gacha_XKL.exe")
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = 0o100644 << 16
        info.flag_bits = 0
        archive.writestr(info, target_bytes)
    return Path(path).read_bytes()


class LocalRelease:
    """本地 HTTP 服务：提供签名清单与单文件目标包（仅 127.0.0.1）。"""

    def __init__(self, payload, sign):
        self.payload = payload
        self.sign = sign
        self.origin = ""
        self.requests = []

        handler = self._handler()
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
        self.origin = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def _handler(self):
        outer = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                outer.requests.append(self.path)
                if self.path.startswith("/version.json"):
                    doc = {
                        "current_version": "1.1.18", "channel": "bridge", "build": 10118,
                        "download_url": f"{outer.origin}/releases/pc/bridge/1.1.18-10118.zip",
                        "sha256": "a" * 64, "size": 100, "update_info": "过渡版本",
                        "latest": {
                            "enabled": True, "current_version": TARGET_VERSION, "channel": "stable",
                            "build": TARGET_BUILD, "min_bridge_build": 10118, "package_format": 3,
                            "download_url": f"{outer.origin}/releases/pc/stable/{TARGET_VERSION}-{TARGET_BUILD}.zip",
                            "sha256": sha(outer.payload), "size": len(outer.payload),
                            "update_info": "终态写入验收",
                        },
                        "revision": 90, "key_id": "pc-1",
                    }
                    data = outer.sign(doc)
                elif self.path == f"/releases/pc/stable/{TARGET_VERSION}-{TARGET_BUILD}.zip":
                    data = outer.payload
                else:
                    self.send_response(404)
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

        return Handler

    def close(self):
        self.server.shutdown()
        self.server.server_close()


def pids_under(work):
    """只查找当前测试工作目录下的 gf2gacha_XKL.exe，避免影响用户其它实例。"""
    command = (
        "Get-Process gf2gacha_XKL -ErrorAction SilentlyContinue | "
        "ForEach-Object { $_.Id.ToString() + '|' + $_.Path }"
    )
    try:
        out = subprocess.run(
            ["powershell", "-NoProfile", "-Command", command],
            capture_output=True, text=True, errors="replace", timeout=30,
        ).stdout
    except Exception:
        return []
    prefix = str(work).lower()
    result = []
    for line in out.splitlines():
        if "|" not in line:
            continue
        pid, path = line.split("|", 1)
        if path.strip().lower().startswith(prefix):
            try:
                result.append(int(pid.strip()))
            except ValueError:
                pass
    return result


def close_workers_under(work):
    for pid in pids_under(work):
        subprocess.run(["taskkill", "/PID", str(pid), "/F", "/T"], capture_output=True, timeout=30)
    deadline = time.time() + 10
    while time.time() < deadline and pids_under(work):
        time.sleep(0.3)


class WorkerScenario:
    def __init__(self, work_root, name, candidate, target, payload, sign, mode, fail_file):
        self.name = name
        self.mode = mode
        self.fail_file = fail_file
        self.root = work_root / name
        if self.root.exists():
            shutil.rmtree(self.root)
        self.install = self.root / "install"
        self.install.mkdir(parents=True)
        self.localappdata = self.root / "localappdata"
        self.local = self.localappdata / "gf2gacha_XKL"
        self.txn = f"r18-{mode}-{fail_file}"
        self.old_exe = candidate.read_bytes()
        self.exe = self.install / "gf2gacha_XKL.exe"
        self.exe.write_bytes(self.old_exe)
        target_bytes = target.read_bytes() if mode == "commit" else self.old_exe
        self.target_bytes = target_bytes
        self.package_path = self.root / "target.zip"
        self.payload = make_package(target_bytes, self.package_path)
        self.release = LocalRelease(self.payload, sign)
        self.worker_dir = self.root / "worker"
        self.worker_dir.mkdir()
        self.worker = self.worker_dir / "worker.exe"
        self.worker.write_bytes(candidate.read_bytes())
        self.env = dict(os.environ, **{
            "LOCALAPPDATA": str(self.localappdata),
            "GF2XKL_BRIDGE_TEST_MANIFEST_URL": f"{self.release.origin}/version.json",
            "GF2XKL_BRIDGE_TEST_ORIGIN": self.release.origin,
            "GF2XKL_DATA_DIR": str(self.root / "docs" / "gf2gacha_XKL"),
            "GF2XKL_TEST_HIDE_WINDOW": "1",
            "GF2XKL_SKIP_LAUNCH": "1",
            "GF2XKL_BRIDGE_HEALTH_SECONDS": "30" if mode == "commit" else "4",
            "NO_PROXY": "127.0.0.1,localhost",
        })
        for key in ("GF2XKL_TEST_FAIL_TERMINAL_WRITE", "GF2XKL_TEST_RUNONCE_READONLY"):
            self.env.pop(key, None)

    @property
    def txn_dir(self):
        return self.local / "updates" / self.txn

    @property
    def recovery_exe(self):
        return self.txn_dir / "recovery" / "recover.exe"

    @property
    def backup_dir(self):
        return self.txn_dir / "backup"

    @property
    def own_command(self):
        return native_command(self.recovery_exe, self.install, self.local, self.txn)

    def paths(self):
        return {
            "journal": self.txn_dir / "journal.json",
            "current": self.local / "updates" / "current.json",
            "state": self.local / "logs" / "update_state.json",
            "finalize_diag": self.txn_dir / "finalize_failure.json",
            "log": self.local / "logs" / "updater.log",
        }

    def journal(self):
        return read_json(self.paths()["journal"])

    def current(self):
        return read_json(self.paths()["current"])

    def state(self):
        return read_json(self.paths()["state"])

    def diagnostic(self):
        return read_json(self.paths()["finalize_diag"])

    def logtext(self):
        return read_text(self.paths()["log"])

    def run_worker(self, fail_file):
        env = dict(self.env)
        if fail_file:
            env["GF2XKL_TEST_FAIL_TERMINAL_WRITE"] = fail_file
        else:
            env.pop("GF2XKL_TEST_FAIL_TERMINAL_WRITE", None)
        try:
            run = subprocess.run(
                [str(self.worker), "--native-update-worker", "update",
                 str(self.install), str(self.local), self.txn],
                cwd=str(self.worker_dir), env=env, timeout=200,
                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            )
            return run.returncode
        finally:
            close_workers_under(self.root)

    def run_recover(self, fail_file):
        env = dict(self.env)
        if fail_file:
            env["GF2XKL_TEST_FAIL_TERMINAL_WRITE"] = fail_file
        else:
            env.pop("GF2XKL_TEST_FAIL_TERMINAL_WRITE", None)
        try:
            run = subprocess.run(
                [str(self.worker), "--native-recover", str(self.install), str(self.local), self.txn],
                cwd=str(self.worker_dir), env=env, timeout=120,
                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            )
            return run.returncode
        finally:
            close_workers_under(self.root)

    def snapshot(self, label, exit_code):
        state = self.state()
        paths = self.paths()
        record = {
            "label": label,
            "mode": self.mode,
            "fail_file": self.fail_file,
            "txn": self.txn,
            "exit_code": exit_code,
            "exe_sha256": sha_file(self.exe),
            "journal": self.journal(),
            "current": self.current(),
            "update_state": state,
            "get_update_status": api_status(state, paths["log"]),
            "backup_dir_present": self.backup_dir.is_dir(),
            "backup_exe_sha256": sha_file(self.backup_dir / "gf2gacha_XKL.exe")
            if (self.backup_dir / "gf2gacha_XKL.exe").is_file() else None,
            "recovery_exe_present": self.recovery_exe.is_file(),
            "runonce": get_runonce(),
            "finalize_failure": self.diagnostic(),
        }
        REPORT.append(record)
        print(f"  INFO snapshot {label}: exit={exit_code} exe={record['exe_sha256'][:12]} "
              f"journal={None if record['journal'] is None else record['journal'].get('state')} "
              f"current={record['current']} state={None if state is None else state.get('phase')} "
              f"api={record['get_update_status']['phase']} backup={record['backup_dir_present']} "
              f"recovery={record['recovery_exe_present']} runonce={'own' if record['runonce'] == self.own_command else record['runonce']}",
              flush=True)
        return record

    def close(self):
        self.release.close()
        close_workers_under(self.root)


def expected_file_label(mode, txn, fail_file):
    if fail_file == "journal":
        return f"updates/{txn}/journal.json", "journal_write"
    if fail_file == "current":
        return "updates/current.json", "index_write"
    return "logs/update_state.json", "state_write"


def test_worker_faults(work, candidate, target, key_bytes):
    sign = make_signer(key_bytes)
    for mode in ("commit", "rollback"):
        for fail_file in ("journal", "current", "state"):
            name = f"worker-{mode}-{fail_file}"
            print(f"\n[worker] {name}", flush=True)
            delete_runonce()
            scenario = WorkerScenario(work, name, candidate, target, None, sign, mode, fail_file)
            try:
                old_hash = sha_file(scenario.install / "gf2gacha_XKL.exe")
                target_hash = sha(scenario.target_bytes)
                file_label, stage = expected_file_label(mode, scenario.txn, fail_file)

                # ---- 首次：指定终态写入被阻断 ----
                code = scenario.run_worker(fail_file)
                first = scenario.snapshot("first", code)
                check(f"{name}: 首次失败返回非零退出码", code != 0, code)
                if mode == "commit":
                    check(f"{name}: 新版已安装（未被回退）",
                          sha_file(scenario.install / "gf2gacha_XKL.exe") == target_hash)
                else:
                    check(f"{name}: 旧版已恢复",
                          sha_file(scenario.install / "gf2gacha_XKL.exe") == old_hash)
                journal = first["journal"] or {}
                current = first["current"]
                state = first["update_state"] or {}
                if mode == "commit":
                    expected_journal = "health_check" if fail_file == "journal" else "committed"
                    check(f"{name}: journal 处于预期状态 {expected_journal}",
                          journal.get("state") == expected_journal, journal.get("state"))
                    if fail_file == "current":
                        check(f"{name}: 索引仍属于本事务且未删除",
                              isinstance(current, dict) and current.get("txn_id") == scenario.txn,
                              current)
                    elif fail_file == "state":
                        check(f"{name}: 提交索引已清理", current is None, current)
                    check(f"{name}: 首次不把启动回执误当终态完成（无 finalized 标记）",
                          state.get("phase") == "ok" and state.get("finalized") is not True, state)
                else:
                    expected_journal = "health_check" if fail_file == "journal" else "rolled_back"
                    check(f"{name}: journal 处于预期状态 {expected_journal}",
                          journal.get("state") == expected_journal, journal.get("state"))
                    if fail_file == "current":
                        check(f"{name}: 索引仍停在旧状态",
                              isinstance(current, dict) and current.get("txn_id") == scenario.txn
                              and current.get("state") != "rolled_back", current)
                    check(f"{name}: 对外状态记录终态同步失败",
                          state.get("phase") == "failed"
                          and state.get("failure_stage") == "terminal_finalize"
                          and state.get("retryable") is True
                          and stage in str(state.get("error", "")), state)
                check(f"{name}: 备份保留且摘要为旧版",
                      first["backup_dir_present"] and first["backup_exe_sha256"] == old_hash)
                check(f"{name}: 恢复副本保留", first["recovery_exe_present"] is True)
                check(f"{name}: 本事务 RunOnce 登记保留", get_runonce() == scenario.own_command, get_runonce())
                diag = first["finalize_failure"] or {}
                check(f"{name}: finalize_failure 记录事务/文件/阶段/错误",
                      diag.get("txn_id") == scenario.txn and diag.get("file") == file_label
                      and diag.get("stage") == stage and bool(diag.get("error")), diag)
                log = scenario.logtext()
                check(f"{name}: 日志记录事务 ID、文件、阶段与系统错误",
                      "终态收尾失败" in log and scenario.txn in log and file_label in log
                      and stage in log, log[-400:])

                # ---- 再次中断：阻断保持期间重试仍失败并保留重试依据 ----
                code2 = scenario.run_recover(fail_file)
                second = scenario.snapshot("retry-blocked", code2)
                check(f"{name}: 阻断期间重试仍返回非零", code2 != 0, code2)
                if mode == "commit":
                    check(f"{name}: 阻断期间新版文件保持不变",
                          sha_file(scenario.install / "gf2gacha_XKL.exe") == target_hash)
                else:
                    check(f"{name}: 阻断期间旧版文件保持不变",
                          sha_file(scenario.install / "gf2gacha_XKL.exe") == old_hash)
                check(f"{name}: 阻断期间备份与恢复副本保留",
                      second["backup_dir_present"] and second["recovery_exe_present"])
                check(f"{name}: 阻断期间本事务 RunOnce 登记保留",
                      get_runonce() == scenario.own_command, get_runonce())
                check(f"{name}: 阻断期间记录新的终态失败诊断",
                      (second["finalize_failure"] or {}).get("txn_id") == scenario.txn)

                # ---- 解除阻断：完成提交或恢复并清理 ----
                code3 = scenario.run_recover(None)
                final = scenario.snapshot("retry-unblocked", code3)
                check(f"{name}: 解除阻断后重试成功", code3 == 0, code3)
                if mode == "commit":
                    check(f"{name}: 最终为新版 EXE", sha_file(scenario.install / "gf2gacha_XKL.exe") == target_hash)
                    final_journal = final["journal"] or {}
                    final_state = final["update_state"] or {}
                    check(f"{name}: 最终 journal=committed", final_journal.get("state") == "committed", final_journal.get("state"))
                    check(f"{name}: 提交后索引已清理", final["current"] is None, final["current"])
                    check(f"{name}: 对外状态为 ok 且带终态标记",
                          final_state.get("phase") == "ok" and final_state.get("finalized") is True
                          and final_state.get("txn_id") == scenario.txn
                          and final_state.get("target_build") == TARGET_BUILD
                          and final_state.get("error") == "", final_state)
                    check(f"{name}: get_update_status 为 ok 且无需处理",
                          final["get_update_status"]["phase"] == "ok"
                          and final["get_update_status"]["needs_attention"] is False
                          and final["get_update_status"]["rolled_back"] is False,
                          final["get_update_status"])
                else:
                    check(f"{name}: 最终为旧版 EXE", sha_file(scenario.install / "gf2gacha_XKL.exe") == old_hash)
                    final_journal = final["journal"] or {}
                    final_state = final["update_state"] or {}
                    check(f"{name}: 最终 journal=rolled_back", final_journal.get("state") == "rolled_back", final_journal.get("state"))
                    check(f"{name}: 最终索引指向本事务 rolled_back",
                          final["current"] == {"txn_id": scenario.txn, "state": "rolled_back"}, final["current"])
                    check(f"{name}: 对外状态为 rolled_back 且清除旧失败提示",
                          final_state.get("phase") == "rolled_back" and final_state.get("finalized") is True
                          and final_state.get("txn_id") == scenario.txn
                          and final_state.get("error") != "", final_state)
                    check(f"{name}: get_update_status 为 rolled_back",
                          final["get_update_status"]["phase"] == "rolled_back"
                          and final["get_update_status"]["rolled_back"] is True,
                          final["get_update_status"])
                check(f"{name}: 备份已清理", not scenario.backup_dir.exists())
                check(f"{name}: 恢复副本已清理", not scenario.recovery_exe.exists())
                check(f"{name}: RunOnce 登记已清理", get_runonce() is None, get_runonce())

                # ---- 再次执行：幂等且不改变程序文件 ----
                code4 = scenario.run_recover(None)
                again = scenario.snapshot("repeat", code4)
                check(f"{name}: 重复执行成功", code4 == 0, code4)
                check(f"{name}: 重复执行不改变程序文件",
                      sha_file(scenario.install / "gf2gacha_XKL.exe")
                      == (target_hash if mode == "commit" else old_hash))
                check(f"{name}: 重复执行保持相同对外状态",
                      (again["update_state"] or {}).get("phase") == final["get_update_status"]["phase"])
                check(f"{name}: 重复执行后 RunOnce 仍为空", get_runonce() is None, get_runonce())
            finally:
                scenario.close()
                delete_runonce()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=ROOT / ".runtime/native-gnu/release/gf2gacha_XKL.exe")
    parser.add_argument("--target-exe", type=Path, default=ROOT / ".runtime/r18-native-build20001.exe")
    parser.add_argument("--key", type=Path, default=ROOT.parent / "本地转移" / "pc-update-key" / "pc-1.key")
    parser.add_argument("--work", type=Path, default=None)
    args = parser.parse_args()
    candidate = args.exe.resolve()
    target = args.target_exe.resolve()
    if not candidate.is_file():
        print(f"candidate exe not found: {candidate}", file=sys.stderr)
        return 2
    if not target.is_file():
        print(f"target build-20001 exe not found: {target}", file=sys.stderr)
        return 2
    if not args.key.is_file():
        print(f"离线签名私钥不存在：{args.key}（worker 实包故障注入需要签名清单）", file=sys.stderr)
        return 2
    key_bytes = args.key.read_bytes()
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
    print(f"candidate={candidate} sha256={sha_file(candidate)}")
    print(f"target={target} sha256={sha_file(target)}")
    print(f"work={work}")
    try:
        test_worker_faults(work, candidate, target, key_bytes)
    finally:
        if original is None:
            delete_runonce()
        else:
            set_runonce(original)
        (work / "report.json").write_text(
            json.dumps(REPORT, ensure_ascii=False, indent=2), encoding="utf-8")
    print("=" * 60)
    print(f"checks={checks} failures={len(failures)}")
    print(f"report={work / 'report.json'}")
    if failures:
        print("FAILED:", failures)
        return 1
    print(f"PASS native worker terminal suite ({work})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
