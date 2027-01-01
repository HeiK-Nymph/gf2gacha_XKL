"""把原生 2.0.0 构建产物打成协议 ZIP。

格式 3（默认，单文件交付）：只包含 gf2gacha_XKL/gf2gacha_XKL.exe。
格式 2（旧三文件兼容）：包含 EXE、WebView2Loader.dll、package.json。

用法：
    python tools/make_native_package.py --exe <gf2gacha_XKL.exe> \
        --version 2.0.0 --build 20000 --out release/gf2gacha_XKL_2.0.0_win-x64.zip
"""
import argparse
import hashlib
import json
import zipfile
from pathlib import Path


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--dll", type=Path, help="仅格式 2 需要")
    parser.add_argument("--version", required=True)
    parser.add_argument("--build", type=int, required=True)
    parser.add_argument("--channel", default="stable")
    parser.add_argument("--format", dest="package_format", type=int, choices=(2, 3), default=3)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()

    exe = args.exe.read_bytes()
    files = [("gf2gacha_XKL.exe", exe)]
    if args.package_format == 2:
        if not args.dll:
            raise SystemExit("格式 2 需要 --dll")
        files.append(("WebView2Loader.dll", args.dll.read_bytes()))
        package = {
            "current_version": args.version,
            "channel": args.channel,
            "build": args.build,
            "package_format": 2,
            "files": {name: sha256(data) for name, data in files},
        }
        files.append(("package.json", json.dumps(package, ensure_ascii=False, indent=2).encode("utf-8")))
    args.out.parent.mkdir(parents=True, exist_ok=True)
    tmp = args.out.with_suffix(args.out.suffix + ".tmp")
    if tmp.exists():
        tmp.unlink()
    with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, data in files:
            info = zipfile.ZipInfo("gf2gacha_XKL/" + name)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o100644 << 16
            info.flag_bits = 0
            info.date_time = (2027, 1, 2, 0, 0, 0)
            archive.writestr(info, data)
    data = tmp.read_bytes()
    tmp.replace(args.out)
    print(f"native package (format {args.package_format}): {args.out}")
    print(f"size: {len(data)}")
    print(f"sha256: {sha256(data)}")
    print(f"exe sha256: {sha256(exe)}")
    if args.package_format == 2:
        print("package.json:", json.dumps(package, ensure_ascii=False))


if __name__ == "__main__":
    main()
