"""生成签名前的 PC 双入口更新清单（顶层 bridge + latest stable）。

用法：
    python tools/make_pc_manifest.py --bridge-zip ... --native-zip ... --revision 1 \
        --out manifest.unsigned.json
然后用离线私钥签名：
    python tools/pc_sign_manifest.py manifest.unsigned.json <私钥> --out manifest.json
"""
import argparse
import hashlib
import json
from pathlib import Path


def digest(path: Path) -> tuple[int, str]:
    data = path.read_bytes()
    return len(data), hashlib.sha256(data).hexdigest()


def package_url(channel: str, version: str, build: int, origin: str) -> str:
    return f"{origin.rstrip('/')}/releases/pc/{channel}/{version}-{build}.zip"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bridge-zip", type=Path, required=True)
    parser.add_argument("--native-zip", type=Path, required=True)
    parser.add_argument("--revision", type=int, required=True)
    parser.add_argument("--origin", default="https://r2.gf2gacha-xkl.uk")
    parser.add_argument("--bridge-version", default="1.1.18")
    parser.add_argument("--bridge-build", type=int, default=10118)
    parser.add_argument("--native-version", default="2.0.0")
    parser.add_argument("--native-build", type=int, default=20000)
    parser.add_argument("--native-format", type=int, choices=(2, 3), default=3)
    parser.add_argument("--min-bridge-build", type=int, default=10118)
    parser.add_argument("--bridge-notes", default="过渡版本，随后自动升级至 2.0.0")
    parser.add_argument("--native-notes", default="Rust 原生后端与独立数据目录")
    parser.add_argument("--paused", action="store_true", help="发布暂停的 latest 清单")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()

    bridge_size, bridge_sha = digest(args.bridge_zip)
    native_size, native_sha = digest(args.native_zip)
    document = {
        "current_version": args.bridge_version,
        "channel": "bridge",
        "build": args.bridge_build,
        "download_url": package_url("bridge", args.bridge_version, args.bridge_build, args.origin),
        "sha256": bridge_sha,
        "size": bridge_size,
        "update_info": args.bridge_notes,
        "latest": {
            "enabled": not args.paused,
            "current_version": args.native_version,
            "channel": "stable",
            "build": args.native_build,
            "min_bridge_build": args.min_bridge_build,
            "package_format": args.native_format,
            "download_url": package_url("stable", args.native_version, args.native_build, args.origin),
            "sha256": native_sha,
            "size": native_size,
            "update_info": args.native_notes,
        },
        "revision": args.revision,
        "key_id": "pc-1",
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(document, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"unsigned manifest: {args.out}")
    print(f"bridge: {args.bridge_version} build {args.bridge_build} size {bridge_size} sha {bridge_sha}")
    print(f"native: {args.native_version} build {args.native_build} size {native_size} sha {native_sha}")
    print(f"latest enabled: {not args.paused}, revision: {args.revision}")
    print("next: python tools/pc_sign_manifest.py <unsigned> <private-key> --out <signed>")


if __name__ == "__main__":
    main()
