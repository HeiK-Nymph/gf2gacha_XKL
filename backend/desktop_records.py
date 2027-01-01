"""Optional fast path for the Windows beta. The regular build needs no DLL."""
import ctypes
import os
import sys
from array import array
from functools import lru_cache
from pathlib import Path
from threading import Lock


@lru_cache(maxsize=1)
def native():
    if not getattr(sys, "frozen", False):
        return None
    path = Path(sys._MEIPASS) / "xkl_merge.dll"
    if not path.is_file():
        return None
    try:
        fn = ctypes.CDLL(str(path)).merge_indices
    except (OSError, AttributeError):
        return None
    fn.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_size_t, ctypes.c_void_p]
    fn.restype = ctypes.c_ssize_t
    return fn


def merged(new, old):
    fn = native()
    if fn is None:
        return None
    rows = [r for page in new for r in page.get("data", {}).get("list", [])]
    split = len(rows)
    rows.extend(r for page in old for r in page.get("data", {}).get("list", []))
    if not rows:
        return []
    try:
        times = array("q", (r.get("time", 0) for r in rows))
    except (TypeError, OverflowError):
        return None
    indices = array("I", [0]) * len(rows)
    count = fn(times.buffer_info()[0], len(rows), split, indices.buffer_info()[0])
    if count < 0:
        return None
    result = [rows[i].copy() for i in indices[:count]]
    for row in result:
        row.pop("_fake_id", None)
    return result


_lock = Lock()


def directory(legacy):
    if native() is None:
        return legacy
    with _lock:
        return _directory(legacy)


@lru_cache(maxsize=1)
def _directory(legacy):
    buf = ctypes.create_unicode_buffer(32768)
    if ctypes.windll.shell32.SHGetFolderPathW(None, 5, None, 0, buf) != 0:
        return legacy
    docs = Path(buf.value)
    if docs.drive.lower() != "c:" or docs != Path.home() / "Documents":
        return legacy
    dest = docs / "gf2gacha_XKL" / "records"
    for folder in (docs, dest.parent, dest):
        if folder.exists() and folder.stat(follow_symlinks=False).st_file_attributes & 0x400:
            return legacy
    dest.mkdir(parents=True, exist_ok=True)
    if legacy.is_dir():
        _copy_once(legacy, dest)
    return dest


def _copy_once(source, dest):
    """Copy atomically on Windows. Never replace or resurrect a deleted account."""
    import json
    import tempfile
    import re
    marker = dest / ".migrated-1x"
    if marker.exists():
        return
    for src in source.glob("*.json"):
        target = dest / src.name
        if target.exists() or not re.fullmatch(r"[\w-]{1,64}", src.stem):
            continue
        if src.is_symlink() or not src.is_file():
            continue
        data = src.read_bytes()
        try:
            if not isinstance(json.loads(data), dict):
                continue
        except (ValueError, UnicodeError):
            continue
        with tempfile.NamedTemporaryFile(dir=dest, delete=False, suffix=".part") as f:
            tmp = Path(f.name)
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        try:
            if tmp.read_bytes() != data:
                raise OSError("record copy verification failed")
            tmp.rename(target)
        except FileExistsError:
            pass
        finally:
            tmp.unlink(missing_ok=True)
    marker.touch()
