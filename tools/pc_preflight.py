"""Offline checks for the PC bridge manifest. Never extracts or runs a package."""
import argparse
import base64
import hashlib
import json
import re
import stat
import zipfile
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs), "duplicate JSON key")
    return result


def canonical(data):
    return json.dumps(data, ensure_ascii=False, sort_keys=True,
                      separators=(",", ":"), allow_nan=False).encode()


def number(value):
    require(type(value) is int and 0 < value < 2**53, "invalid integer")
    return value


def version(value):
    require(isinstance(value, str) and re.fullmatch(
        r"(0|[1-9][0-9]{0,5})(\.(0|[1-9][0-9]{0,5})){2}", value), "invalid version")
    return tuple(map(int, value.split(".")))


def verify(raw, key, revision, installed, build):
    require(len(raw) <= 65536, "manifest too large")
    doc = json.loads(raw.decode(), object_pairs_hook=unique)
    signature = base64.b64decode(doc.pop("signature"), validate=True)
    key.verify(signature, canonical(doc))
    require(doc["key_id"] == "pc-1" and number(doc["revision"]) >= revision,
            "unknown key or stale manifest")
    latest = doc["latest"]
    require(latest["enabled"] is True and number(latest["package_format"]) in (2, 3),
            "paused or unsupported release")
    for channel, item in (("bridge", doc), ("stable", latest)):
        v = item["current_version"]
        version(v)
        b = number(item["build"])
        url = f"https://r2.gf2gacha-xkl.uk/releases/pc/{channel}/{v}-{b}.zip"
        require(item["channel"] == channel and item["download_url"] == url, "invalid source")
        require(number(item["size"]) <= 128 << 20 and
                re.fullmatch("[0-9a-fA-F]{64}", item["sha256"]), "invalid package metadata")
    require(version(doc["current_version"]) >= (1, 1, 18) and
            doc["build"] >= 10118 >= number(latest["min_bridge_build"]), "bridge unreachable")
    require(version(latest["current_version"]) >= max((2, 0, 0), version(installed)) and
            latest["build"] > max(number(build), doc["build"]), "downgrade or same build")
    return doc


def check_native(path, item):
    with path.open("rb") as stream:
        require(path.stat().st_size == item["size"], "size mismatch")
        require(hashlib.file_digest(stream, "sha256").hexdigest() == item["sha256"].lower(),
                "digest mismatch")
        with zipfile.ZipFile(stream) as archive:
            entries = archive.infolist()
            fmt = item["package_format"]
            if fmt == 3:
                name = "gf2gacha_XKL/gf2gacha_XKL.exe"
                require(len(entries) == 1 and entries[0].orig_filename == name,
                        "unexpected or duplicate native files")
                entry = entries[0]
                mode = entry.external_attr >> 16
                require(stat.S_IFMT(mode) in (0, stat.S_IFREG)
                        and not entry.external_attr & 0x410 and not entry.flag_bits & 1
                        and 0 < entry.file_size <= (64 << 20), "invalid archive entry")
                data = archive.read(name)
                require(len(data) == entry.file_size and len(data) > 0, "invalid archive entry")
                return
            require(fmt == 2, "unsupported package format")
            names = {"gf2gacha_XKL.exe", "WebView2Loader.dll", "package.json"}
            prefix = "gf2gacha_XKL/"
            require(len(entries) == len(names) and
                    {e.orig_filename for e in entries} == {prefix + n for n in names},
                    "unexpected or duplicate native files")
            for entry in entries:
                mode = entry.external_attr >> 16
                require(stat.S_IFMT(mode) in (0, stat.S_IFREG) and
                        not entry.external_attr & 0x410 and not entry.flag_bits & 1 and
                        0 < entry.file_size <= (65536 if entry.filename == prefix + "package.json"
                                                else 64 << 20), "invalid archive entry")
            info = json.loads(archive.read(prefix + "package.json"), object_pairs_hook=unique)
            for field in ("current_version", "build", "channel", "package_format"):
                require(canonical(info[field]) == canonical(item[field]), "package metadata mismatch")
            files = names - {"package.json"}
            require(set(info["files"]) == files, "file list mismatch")
            for name in files:
                require(hashlib.sha256(archive.read(prefix + name)).hexdigest() == info["files"][name],
                        "file digest mismatch")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("public_key", type=Path, help="trusted raw Ed25519 public key")
    parser.add_argument("native_zip", type=Path)
    parser.add_argument("--revision", type=int, required=True)
    parser.add_argument("--installed", default="1.1.18")
    parser.add_argument("--build", type=int, default=10118)
    args = parser.parse_args()
    trusted = Ed25519PublicKey.from_public_bytes(args.public_key.read_bytes())
    with args.manifest.open("rb") as source:
        manifest = verify(source.read(65537), trusted, args.revision, args.installed, args.build)
    check_native(args.native_zip, manifest["latest"])
    print("Manifest and native archive verified", manifest["revision"])
