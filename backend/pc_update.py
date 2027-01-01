"""PC 桥接版更新协议与原生包事务辅助。

仅包含：
* 双入口清单的严格解析与 Ed25519 验签（与 tools/pc_preflight.py 等价）。
* latest 入口校验（暂停、来源、降级、包格式）。
* 原生 ZIP 三文件校验与安全解包。
* 事务日志、目标文件备份/恢复与中断恢复。
"""
import base64
import hashlib
import json
import os
import re
import shutil
import stat
import sys
import time
import uuid
import zipfile
from pathlib import Path

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

KEY_ID = "pc-1"
BRIDGE_VERSION = "1.1.18"
BRIDGE_BUILD = 10118
MIN_NATIVE_VERSION = (2, 0, 0)
PACKAGE_FORMATS = (2, 3)
MANIFEST_LIMIT = 65536
MAX_PACKAGE_SIZE = 128 << 20
MAX_BINARY_SIZE = 64 << 20
MAX_METADATA_SIZE = 65536
NATIVE_FILES = ("gf2gacha_XKL.exe", "WebView2Loader.dll", "package.json")
NATIVE_NAMES = {f"gf2gacha_XKL/{name}" for name in NATIVE_FILES}
PACKAGE_URL = "https://r2.gf2gacha-xkl.uk/releases/pc/{channel}/{version}-{build}.zip"
VERSION_RE = re.compile(r"(0|[1-9][0-9]{0,5})(\.(0|[1-9][0-9]{0,5})){2}")
SHA256_RE = re.compile(r"[0-9a-fA-F]{64}")
TERMINAL_STATES = ("committed", "rolled_back", "failed")


class UpdateError(Exception):
    def __init__(self, code, message):
        super().__init__(message)
        self.code = code
        self.message = message


def _require(condition, code, message):
    if not condition:
        raise UpdateError(code, message)


def _reject_constant(value):
    raise ValueError(f"unsupported JSON constant: {value}")


def _unique_pairs(pairs, code="invalid_manifest"):
    result = {}
    for key, value in pairs:
        if key in result:
            raise UpdateError(code, f"JSON 包含重复键: {key}")
        result[key] = value
    return result


def canonical(data) -> bytes:
    """与 tools/pc_preflight.py 的 canonical 完全一致的规范化序列化。"""
    return json.dumps(
        data, ensure_ascii=False, sort_keys=True,
        separators=(",", ":"), allow_nan=False,
    ).encode("utf-8")


def _strict_json(raw: bytes, limit: int, code: str):
    _require(isinstance(raw, (bytes, bytearray)), code, "JSON 数据类型无效")
    _require(len(raw) <= limit, code, "JSON 数据过大")
    try:
        text = bytes(raw).decode("utf-8")
        return json.loads(
            text,
            object_pairs_hook=lambda pairs: _unique_pairs(pairs, code),
            parse_constant=_reject_constant,
        )
    except UpdateError:
        raise
    except (UnicodeError, ValueError) as exc:
        raise UpdateError(code, f"JSON 解析失败: {exc}")


def _number(value, code, label):
    _require(type(value) is int and 0 < value < 2**53, code, f"{label} 无效")
    return value


def parse_version(value, code="invalid_manifest"):
    _require(isinstance(value, str) and VERSION_RE.fullmatch(value), code, "版本号格式无效")
    return tuple(int(part) for part in value.split("."))


def load_public_key(path: Path) -> bytes:
    try:
        raw = Path(path).read_bytes()
    except OSError as exc:
        raise UpdateError("invalid_key", f"无法读取可信公钥: {exc}") from exc
    _require(len(raw) == 32, "invalid_key", "可信公钥必须是 32 字节 Ed25519 原始公钥")
    try:
        Ed25519PublicKey.from_public_bytes(raw)
    except Exception as exc:
        raise UpdateError("invalid_key", f"可信公钥无效: {exc}") from exc
    return raw


def verify_signed_manifest(raw: bytes, pubkey_bytes: bytes, accepted_revision: int) -> tuple:
    """验签并校验 key_id / 修订号；返回 (doc, revision)。尚未检查 latest 是否启用。"""
    _require(len(pubkey_bytes) == 32, "invalid_key", "可信公钥长度错误")
    try:
        key = Ed25519PublicKey.from_public_bytes(pubkey_bytes)
    except Exception as exc:
        raise UpdateError("invalid_key", f"可信公钥无效: {exc}") from exc
    doc = _strict_json(raw, MANIFEST_LIMIT, "invalid_manifest")
    _require(isinstance(doc, dict), "invalid_manifest", "清单顶层必须是对象")
    signature = doc.pop("signature", None)
    _require(isinstance(signature, str) and signature, "invalid_manifest", "清单缺少签名")
    try:
        signature_bytes = base64.b64decode(signature.encode("ascii"), validate=True)
    except Exception as exc:
        raise UpdateError("invalid_manifest", f"签名编码无效: {exc}") from exc
    try:
        key.verify(signature_bytes, canonical(doc))
    except InvalidSignature as exc:
        raise UpdateError("bad_signature", "清单签名校验失败") from exc
    _require(doc.get("key_id") == KEY_ID, "invalid_key", "未知的签名密钥标识")
    revision = _number(doc.get("revision"), "invalid_manifest", "修订号")
    _require(type(accepted_revision) is int and revision >= accepted_revision,
             "stale_revision", "清单修订号低于本机已接受版本")
    return doc, revision


def _package_url(channel: str, version: str, build: int) -> str:
    """生产环境只接受 R2 固定地址；仅本机演练可用回环地址覆盖。"""
    override = os.environ.get("GF2XKL_BRIDGE_TEST_ORIGIN", "").strip()
    if override and re.fullmatch(r"http://(127\.0\.0\.1|localhost)(:[0-9]+)?", override):
        return f"{override.rstrip('/')}/releases/pc/{channel}/{version}-{build}.zip"
    return PACKAGE_URL.format(channel=channel, version=version, build=build)


def _validate_entry(channel: str, item, code="invalid_manifest"):
    _require(isinstance(item, dict), code, f"{channel} 入口不是对象")
    version_text = item.get("current_version")
    version = parse_version(version_text, code)
    build = _number(item.get("build"), code, f"{channel} build")
    expected_url = _package_url(channel, version_text, build)
    _require(item.get("channel") == channel, "invalid_source", f"{channel} 通道不正确")
    _require(item.get("download_url") == expected_url, "invalid_source", f"{channel} 下载来源不被允许")
    size = _number(item.get("size"), code, f"{channel} size")
    _require(size <= MAX_PACKAGE_SIZE, code, f"{channel} 包大小超限")
    sha256 = item.get("sha256")
    _require(isinstance(sha256, str) and SHA256_RE.fullmatch(sha256), "invalid_package", f"{channel} 摘要格式无效")
    return {"version": version, "version_text": version_text, "build": build, "size": size, "sha256": sha256}


def select_latest(doc: dict, installed_version: str, local_build: int) -> dict:
    """返回 latest 对象；拒绝暂停、错误来源、降级、不受支持格式。"""
    installed = parse_version(installed_version)
    latest = doc.get("latest")
    _require(isinstance(latest, dict), "invalid_manifest", "清单缺少 latest")
    # 与 preflight 一致：先判断暂停/格式，签名有效即保存过修订号的暂停清单必须生效
    _require(latest.get("enabled") is True, "paused", "更新已暂停")
    _require(latest.get("package_format") in PACKAGE_FORMATS, "unsupported", "目标包格式不受支持")
    top = _validate_entry("bridge", doc)
    min_bridge = _number(latest.get("min_bridge_build"), "invalid_manifest", "min_bridge_build")
    _require(top["version"] >= (1, 1, 18) and top["build"] >= BRIDGE_BUILD >= min_bridge,
             "bridge_unreachable", "桥接版不可达或被暂停")
    stable = _validate_entry("stable", latest)
    _require(stable["version"] >= max(MIN_NATIVE_VERSION, installed), "downgrade", "目标版本低于当前版本")
    _require(stable["build"] > max(local_build, top["build"]), "downgrade", "目标构建号未递增")
    return latest


def fetch_manifest(url: str, timeout: int = 15) -> bytes:
    import requests

    session = requests.Session()
    session.trust_env = False
    session.headers.update({"Accept": "application/json", "User-Agent": "gf2gacha_XKL-bridge-updater"})
    with session.get(url, timeout=timeout, verify=True, stream=True) as response:
        response.raise_for_status()
        chunks = []
        total = 0
        for chunk in response.iter_content(8192):
            if not chunk:
                continue
            total += len(chunk)
            _require(total <= MANIFEST_LIMIT, "manifest_too_large", "清单超过 64 KiB 上限")
            chunks.append(chunk)
    return b"".join(chunks)


def _state_dir(internal: Path) -> Path:
    return Path(internal) / "logs"


def _contract_state_path(internal: Path) -> Path:
    return _state_dir(internal) / "bridge_contract.json"


def read_contract_state(internal: Path) -> dict:
    try:
        data = json.loads(_contract_state_path(internal).read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except Exception:
        return {}


def write_contract_state(internal: Path, state: dict) -> None:
    _write_json_atomic(_contract_state_path(internal), state)


def evaluate_bridge_manifest(raw: bytes, pubkey_bytes: bytes, internal: Path,
                             installed_version: str, local_build: int) -> dict:
    """验签、持久化修订号（即使暂停）并选择 latest；返回状态字典。"""
    contract = read_contract_state(internal)
    accepted = contract.get("revision")
    if type(accepted) is not int or accepted < 0:
        accepted = 0
    doc, revision = verify_signed_manifest(raw, pubkey_bytes, accepted)
    if revision > accepted:
        contract.update({
            "revision": revision,
            "key_id": doc.get("key_id"),
            "accepted_at": time.strftime("%Y-%m-%d %H:%M:%S"),
        })
        write_contract_state(internal, contract)
    try:
        latest = select_latest(doc, installed_version, local_build)
    except UpdateError as exc:
        if exc.code == "paused":
            return {"status": "paused", "revision": revision, "latest": doc.get("latest")}
        raise
    contract.update({
        "revision": revision,
        "target_version": latest.get("current_version"),
        "target_build": latest.get("build"),
    })
    write_contract_state(internal, contract)
    return {"status": "ok", "revision": revision, "manifest": doc, "latest": latest}


def _file_sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _write_json_atomic(path: Path, data) -> None:
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + f".tmp-{os.getpid()}-{uuid.uuid4().hex[:6]}")
    try:
        with open(tmp, "w", encoding="utf-8") as handle:
            json.dump(data, handle, ensure_ascii=False, indent=2)
            handle.flush()
            try:
                os.fsync(handle.fileno())
            except OSError:
                pass
        os.replace(tmp, path)
    finally:
        try:
            if tmp.exists():
                tmp.unlink()
        except OSError:
            pass


def _atomic_write_bytes(path: Path, data: bytes) -> None:
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + f".tmp-{os.getpid()}-{uuid.uuid4().hex[:6]}")
    try:
        with open(tmp, "wb") as handle:
            handle.write(data)
            handle.flush()
            try:
                os.fsync(handle.fileno())
            except OSError:
                pass
        os.replace(tmp, path)
    finally:
        try:
            if tmp.exists():
                tmp.unlink()
        except OSError:
            pass


def _replace_with_retry(source: Path, target: Path, timeout: float = 30.0) -> None:
    deadline = time.time() + timeout
    while True:
        try:
            os.replace(source, target)
            return
        except PermissionError:
            if time.time() >= deadline:
                raise
            time.sleep(0.5)


def install_staged_file(staging_dir: Path, target_path: Path, timeout: float = 30.0) -> str:
    """把暂存文件原子替换到安装目录，返回写入内容的 SHA-256。"""
    data = (Path(staging_dir) / Path(target_path).name).read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    target_path = Path(target_path)
    tmp = target_path.with_name(f".{target_path.name}.new-{uuid.uuid4().hex[:8]}")
    try:
        with open(tmp, "wb") as handle:
            handle.write(data)
            handle.flush()
            try:
                os.fsync(handle.fileno())
            except OSError:
                pass
        _replace_with_retry(tmp, target_path, timeout)
    finally:
        try:
            if tmp.exists():
                tmp.unlink()
        except OSError:
            pass
    return digest


def validate_and_extract_native(zip_path: Path, latest: dict, staging_dir: Path = None) -> dict:
    """校验原生包（格式 2：三文件；格式 3：单文件 EXE）并可选解包到暂存目录。"""
    zip_path = Path(zip_path)
    package_format = latest.get("package_format")
    try:
        size = zip_path.stat().st_size
    except OSError as exc:
        raise UpdateError("invalid_package", f"找不到更新包: {exc}") from exc
    _require(size == latest.get("size"), "package_mismatch", "更新包大小与清单不一致")
    _require(_file_sha256(zip_path) == str(latest.get("sha256", "")).lower(),
             "package_mismatch", "更新包摘要与清单不一致")
    try:
        with zipfile.ZipFile(zip_path, "r") as archive:
            entries = archive.infolist()
            if package_format == 3:
                expected = "gf2gacha_XKL/gf2gacha_XKL.exe"
                _require(len(entries) == 1 and entries[0].filename == expected,
                         "invalid_package", "原生单文件包条目不符合约定")
                entry = entries[0]
                mode = entry.external_attr >> 16
                _require(
                    stat.S_IFMT(mode) in (0, stat.S_IFREG)
                    and not (entry.external_attr & 0x410)
                    and not (entry.flag_bits & 1)
                    and not entry.is_dir()
                    and 0 < entry.file_size <= MAX_BINARY_SIZE,
                    "invalid_package", "原生包条目属性异常",
                )
                try:
                    data = archive.read(expected)
                except Exception as exc:
                    raise UpdateError("invalid_package", f"无法读取包内文件: {exc}") from exc
                _require(len(data) > 0, "invalid_package", "原生包文件为空")
                if staging_dir is not None:
                    staging_dir = Path(staging_dir)
                    staging_dir.mkdir(parents=True, exist_ok=True)
                    _atomic_write_bytes(staging_dir / "gf2gacha_XKL.exe", data)
                return {"package_format": 3, "current_version": latest.get("current_version"),
                        "channel": latest.get("channel"), "build": latest.get("build")}
            _require(package_format == 2, "unsupported", "目标包格式不受支持")
            _require(len(entries) == len(NATIVE_FILES), "invalid_package", "原生包文件数量不符合约定")
            names = set()
            for entry in entries:
                _require(entry.filename in NATIVE_NAMES, "invalid_package", "原生包包含意外文件")
                _require(entry.filename not in names, "invalid_package", "原生包包含重复路径")
                names.add(entry.filename)
                mode = entry.external_attr >> 16
                _require(stat.S_IFMT(mode) in (0, stat.S_IFREG)
                         and not (entry.external_attr & 0x410)
                         and not (entry.flag_bits & 1),
                         "invalid_package", "原生包条目属性异常")
                limit = MAX_METADATA_SIZE if entry.filename.endswith("package.json") else MAX_BINARY_SIZE
                _require(0 < entry.file_size <= limit, "invalid_package", "原生包条目大小异常")
            _require(names == NATIVE_NAMES, "invalid_package", "原生包文件列表不符合约定")
            try:
                package_raw = archive.read("gf2gacha_XKL/package.json")
            except Exception as exc:
                raise UpdateError("invalid_package", f"无法读取包内清单: {exc}") from exc
            package_info = _strict_json(package_raw, MAX_METADATA_SIZE, "invalid_package")
            _require(isinstance(package_info, dict), "invalid_package", "包内清单不是对象")
            for field in ("current_version", "build", "channel", "package_format"):
                _require(field in package_info
                         and canonical(package_info[field]) == canonical(latest[field]),
                         "package_mismatch", f"包内清单字段 {field} 与外部清单不一致")
            files = package_info.get("files")
            binary_names = set(NATIVE_FILES) - {"package.json"}
            _require(isinstance(files, dict) and set(files) == binary_names,
                     "package_mismatch", "包内文件列表不符合约定")
            payload = {}
            for name in NATIVE_FILES:
                try:
                    data = archive.read(f"gf2gacha_XKL/{name}")
                except Exception as exc:
                    raise UpdateError("invalid_package", f"无法读取包内文件 {name}: {exc}") from exc
                if name in binary_names:
                    _require(isinstance(files[name], str)
                             and hashlib.sha256(data).hexdigest() == files[name],
                             "package_mismatch", f"包内文件 {name} 摘要不一致")
                payload[name] = data
    except UpdateError:
        raise
    except (zipfile.BadZipFile, OSError, RuntimeError) as exc:
        raise UpdateError("invalid_package", f"更新包损坏: {exc}") from exc
    if staging_dir is not None:
        staging_dir = Path(staging_dir)
        staging_dir.mkdir(parents=True, exist_ok=True)
        for name, data in payload.items():
            _atomic_write_bytes(staging_dir / name, data)
    return package_info

def updates_root(internal: Path) -> Path:
    return _state_dir(internal) / "updates"


def txn_dir(internal: Path, txn_id: str) -> Path:
    return updates_root(internal) / txn_id


def current_pointer_path(internal: Path) -> Path:
    return updates_root(internal) / "current.json"


def new_txn_id() -> str:
    return time.strftime("%Y%m%d%H%M%S") + "-" + uuid.uuid4().hex[:8]


def write_journal(internal: Path, journal: dict) -> None:
    journal["updated_at"] = time.strftime("%Y-%m-%d %H:%M:%S")
    directory = txn_dir(internal, journal["txn_id"])
    directory.mkdir(parents=True, exist_ok=True)
    _write_json_atomic(directory / "journal.json", journal)
    _write_json_atomic(current_pointer_path(internal), {
        "txn_id": journal["txn_id"],
        "state": journal.get("state"),
        "updated_at": journal["updated_at"],
    })


def load_current_journal(internal: Path) -> dict | None:
    try:
        pointer = json.loads(current_pointer_path(internal).read_text(encoding="utf-8"))
        txn_id = pointer.get("txn_id") if isinstance(pointer, dict) else None
        if not isinstance(txn_id, str) or not re.fullmatch(r"[0-9A-Za-z_-]{1,64}", txn_id):
            return None
        path = txn_dir(internal, txn_id) / "journal.json"
        journal = json.loads(path.read_text(encoding="utf-8"))
        return journal if isinstance(journal, dict) and journal.get("txn_id") == txn_id else None
    except Exception:
        return None


LEGACY_FORMAT2_MANIFEST_FILES = {"gf2gacha_XKL.exe", "WebView2Loader.dll"}
LEGACY_FORMAT2_COMPANIONS = ("WebView2Loader.dll", "package.json")


def legacy_native_files(app_root: Path) -> dict:
    """识别可事务清理的旧三文件原生包伴随文件。

    与 Rust updater::legacy_companions 使用同一组规则：只有 package.json 是格式 2
    清单、版本字段有效、files 恰好包含两个二进制且旧 DLL 内容与清单摘要匹配时，
    才允许备份并清理 WebView2Loader.dll 与 package.json。返回
    {"files": [...], "reason": "..."}；无法确认时 files 为空并给出保留原因。
    """
    app_root = Path(app_root)
    info_path = app_root / "package.json"
    try:
        info_stat = os.lstat(info_path)
    except FileNotFoundError:
        return {"files": [], "reason": ""}
    except OSError as exc:
        return {"files": [], "reason": f"无法读取 package.json: {exc}"}

    def keep(reason):
        return {"files": [], "reason": reason}

    if (not stat.S_ISREG(info_stat.st_mode)
            or (getattr(info_stat, "st_file_attributes", 0) & 0x400)):
        return keep("package.json 不是普通文件")
    if info_stat.st_size > MAX_METADATA_SIZE:
        return keep("package.json 过大")
    try:
        raw = info_path.read_bytes()
        info = _strict_json(raw, MAX_METADATA_SIZE, "legacy_manifest")
    except UpdateError as exc:
        return keep(f"package.json 无法解析: {exc.message}")
    except OSError as exc:
        return keep(f"无法读取 package.json: {exc}")
    if not isinstance(info, dict):
        return keep("package.json 不是对象")
    package_format = info.get("package_format")
    if type(package_format) is not int or package_format != 2:
        return keep("package.json 不是格式 2 清单")
    version = info.get("current_version")
    if not isinstance(version, str) or not VERSION_RE.fullmatch(version):
        return keep("旧清单版本字段无效")
    channel = info.get("channel")
    if not isinstance(channel, str) or not channel.strip():
        return keep("旧清单通道字段无效")
    build = info.get("build")
    if type(build) is not int or not (0 < build < 2**53):
        return keep("旧清单 build 字段无效")
    files = info.get("files")
    if not isinstance(files, dict) or set(files) != LEGACY_FORMAT2_MANIFEST_FILES:
        return keep("旧清单文件集合不符合约定")
    for name in sorted(LEGACY_FORMAT2_MANIFEST_FILES):
        digest = files.get(name)
        if not isinstance(digest, str) or not SHA256_RE.fullmatch(digest):
            return keep(f"旧清单摘要无效: {name}")

    dll_path = app_root / "WebView2Loader.dll"
    try:
        dll_stat = os.lstat(dll_path)
    except FileNotFoundError:
        return keep("旧 DLL 缺失")
    except OSError as exc:
        return keep(f"无法读取旧 DLL 信息: {exc}")
    if (not stat.S_ISREG(dll_stat.st_mode)
            or (getattr(dll_stat, "st_file_attributes", 0) & 0x400)):
        return keep("旧 DLL 不是普通文件")
    if dll_stat.st_size > MAX_BINARY_SIZE:
        return keep("旧 DLL 过大")
    try:
        actual = _file_sha256(dll_path)
    except OSError as exc:
        return keep(f"无法读取旧 DLL: {exc}")
    if actual.lower() != files["WebView2Loader.dll"].lower():
        return keep("旧 DLL 摘要与旧清单不一致")
    return {"files": list(LEGACY_FORMAT2_COMPANIONS), "reason": ""}


def backup_target_files(app_root: Path, backup_dir: Path, names=NATIVE_FILES) -> list:
    app_root = Path(app_root)
    backup_dir = Path(backup_dir)
    backup_dir.mkdir(parents=True, exist_ok=True)
    records = []
    for name in names:
        target = app_root / name
        record = {"name": name, "existed": False, "backup": None, "sha256": None}
        if target.exists() or target.is_symlink():
            info = os.lstat(target)
            _require(stat.S_ISREG(info.st_mode) and not (getattr(info, "st_file_attributes", 0) & 0x400),
                     "unsafe_target", f"目标路径不是普通文件: {name}")
            backup = backup_dir / name
            shutil.copy2(target, backup)
            digest = _file_sha256(target)
            _require(_file_sha256(backup) == digest, "backup_failed", f"备份校验失败: {name}")
            record.update(existed=True, backup=str(backup), sha256=digest)
        records.append(record)
    return records


def restore_target_files(app_root: Path, records: list) -> list:
    """按备份记录恢复目标文件；返回错误信息列表。"""
    app_root = Path(app_root)
    errors = []
    for record in records:
        name = record.get("name")
        if name not in NATIVE_FILES:
            errors.append(f"拒绝恢复未知文件: {name}")
            continue
        target = app_root / name
        staged = None
        try:
            if record.get("existed"):
                if target.is_file() and _file_sha256(target) == record.get("sha256"):
                    continue  # 已是备份内容（例如中断发生在替换 EXE 之前）
                backup = Path(record.get("backup") or "")
                _require(backup.is_file(), "restore_failed", f"备份文件缺失: {name}")
                staged = app_root / f".{name}.restore-{uuid.uuid4().hex[:6]}"
                shutil.copy2(backup, staged)
                _replace_with_retry(staged, target)
                _require(_file_sha256(target) == record.get("sha256"),
                         "restore_failed", f"恢复后摘要不一致: {name}")
            elif target.exists():
                target.unlink()
        except Exception as exc:
            try:
                if staged is not None and staged.exists():
                    staged.unlink()
            except OSError:
                pass
            errors.append(f"{name}: {exc}")
    return errors


def cleanup_txn_files(internal: Path, txn_id: str, keep_backup: bool = False) -> None:
    directory = txn_dir(internal, txn_id)
    for name in ("staging", "package.zip", "recovery"):
        path = directory / name
        try:
            if path.is_dir():
                shutil.rmtree(path, ignore_errors=True)
            elif path.exists():
                path.unlink()
        except OSError:
            pass
    if not keep_backup:
        shutil.rmtree(directory / "backup", ignore_errors=True)


def localappdata_state_path() -> Path:
    base = os.environ.get("LOCALAPPDATA") or str(Path.home() / "AppData" / "Local")
    return Path(base) / "gf2gacha_XKL" / "logs" / "update_state.json"


RUNONCE_KEY = r"Software\Microsoft\Windows\CurrentVersion\RunOnce"
RUNONCE_NAME = "gf2gacha_XKL_recovery"


def set_runonce(command: str) -> None:
    if os.environ.get("GF2XKL_SKIP_RUNONCE", "").strip() == "1":
        return
    import winreg

    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, RUNONCE_KEY) as key:
        winreg.SetValueEx(key, RUNONCE_NAME, 0, winreg.REG_SZ, command)


def clear_runonce() -> None:
    try:
        import winreg

        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUNONCE_KEY, 0, winreg.KEY_SET_VALUE) as key:
            winreg.DeleteValue(key, RUNONCE_NAME)
    except OSError:
        pass


def prepare_bridge_recovery(app_root: Path, txn_id: str) -> Path | None:
    """把独立恢复副本放到安装目录外，并登记 RunOnce；仅本地演练可跳过。"""
    if os.environ.get("GF2XKL_SKIP_RUNONCE", "").strip() == "1":
        return None
    if not getattr(sys, "frozen", False):
        return None
    source = Path(sys.executable)
    if not source.is_file():
        raise OSError("缺少恢复程序源文件")
    source_dir = source.parent
    internal_dir = source_dir / "_internal"
    if not internal_dir.is_dir():
        raise OSError("恢复程序缺少运行库目录")
    local_root = localappdata_state_path().parent.parent
    recovery_dir = local_root / "updates" / txn_id / "recovery"
    if recovery_dir.exists():
        shutil.rmtree(recovery_dir, ignore_errors=True)
    recovery_dir.mkdir(parents=True, exist_ok=True)
    target = recovery_dir / "recover.exe"
    shutil.copy2(source, target)
    shutil.copytree(internal_dir, recovery_dir / "_internal")
    set_runonce(f'"{target}" --recover-bridge "{Path(app_root)}" "{txn_id}"')
    return target


def remove_bridge_recovery(txn_id: str, delay: bool = False) -> None:
    """清理安装目录外的桥接恢复副本；恢复程序自身运行时延迟删除。"""
    if not txn_id:
        return
    directory = localappdata_state_path().parent.parent / "updates" / txn_id / "recovery"
    if not directory.exists():
        return
    if delay and os.name == "nt":
        import subprocess

        try:
            subprocess.Popen(
                f'cmd.exe /c ping -n 3 127.0.0.1 >nul & rmdir /s /q "{directory}"',
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                creationflags=getattr(subprocess, "DETACHED_PROCESS", 0)
                | getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
            return
        except Exception:
            pass
    shutil.rmtree(directory, ignore_errors=True)
    try:
        directory.parent.rmdir()
    except OSError:
        pass


def load_journal(internal: Path, txn_id: str) -> dict | None:
    try:
        path = txn_dir(internal, txn_id) / "journal.json"
        data = json.loads(path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) and data.get("txn_id") == txn_id else None
    except Exception:
        return None


def write_localappdata_state(fields: dict) -> None:
    _write_json_atomic(localappdata_state_path(), fields)


def read_localappdata_state() -> dict:
    try:
        data = json.loads(localappdata_state_path().read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except Exception:
        return {}


def auto_state_path(internal: Path) -> Path:
    return _state_dir(internal) / "bridge_auto.json"


def read_auto_state(internal: Path) -> dict:
    try:
        data = json.loads(auto_state_path(internal).read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except Exception:
        return {}


def write_auto_state(internal: Path, state: dict) -> None:
    _write_json_atomic(auto_state_path(internal), state)


def recover_interrupted(app_root: Path, internal: Path, log=print) -> dict:
    """桥接版启动时检查未完成事务；若当前运行的是桥接版则恢复旧目标文件。"""
    journal = load_current_journal(internal)
    if not journal:
        return {"recovered": False}
    state = journal.get("state")
    txn_id = journal.get("txn_id")
    if state == "committed":
        cleanup_txn_files(internal, txn_id, keep_backup=False)
        return {"recovered": False, "state": state}
    if state in TERMINAL_STATES:
        return {"recovered": False, "state": state}
    if state in ("downloading", "verified", "backed_up", "installing", "switched", "health_check", "rollback_failed"):
        errors = []
        if state in ("installing", "switched", "health_check", "rollback_failed") or journal.get("backups"):
            errors = restore_target_files(app_root, journal.get("backups") or [])
        if errors:
            # 恢复未完成：保留事务非终态、备份与诊断信息，下次启动/RunOnce 继续尝试。
            journal["rollback_errors"] = errors
            journal["recovery_failed_at"] = time.strftime("%Y-%m-%d %H:%M:%S")
            if state != "rollback_failed":
                journal["state"] = "rollback_failed"
            write_journal(internal, journal)
            cleanup_txn_files(internal, txn_id, keep_backup=True)
            detail = f"恢复未完成（保留备份重试）: {'；'.join(errors)}"
            log(f"[BRIDGE] {detail}")
            _write_json_atomic(_state_dir(internal) / "update_state.json", {
                "phase": "failed",
                "from": journal.get("from", BRIDGE_VERSION),
                "to": journal.get("target_version", ""),
                "error": detail,
                "txn_id": txn_id,
                "updated_at": time.strftime("%Y-%m-%d %H:%M:%S"),
            })
            return {"recovered": False, "state": journal["state"], "txn_id": txn_id, "errors": errors}
        journal["state"] = "rolled_back"
        journal["error"] = "检测到上次升级中断，已恢复桥接版"
        journal["recovered_at"] = time.strftime("%Y-%m-%d %H:%M:%S")
        journal["recovery_errors"] = errors
        write_journal(internal, journal)
        cleanup_txn_files(internal, txn_id, keep_backup=False)
        _write_json_atomic(_state_dir(internal) / "update_state.json", {
            "phase": "rolled_back",
            "from": journal.get("from", BRIDGE_VERSION),
            "to": journal.get("target_version", ""),
            "error": journal["error"],
            "txn_id": txn_id,
            "updated_at": time.strftime("%Y-%m-%d %H:%M:%S"),
        })
        try:
            native_state = read_localappdata_state()
            if native_state.get("txn_id") == txn_id and native_state.get("phase") != "ok":
                native_state.update(phase="rolled_back", error=journal["error"])
                write_localappdata_state(native_state)
        except Exception as exc:
            log(f"[BRIDGE] 清理原生状态失败: {exc}")
        log(f"[BRIDGE] 已恢复中断事务 {txn_id}，错误: {errors or '无'}")
        return {"recovered": True, "state": "rolled_back", "txn_id": txn_id, "errors": errors}
    return {"recovered": False, "state": state}
