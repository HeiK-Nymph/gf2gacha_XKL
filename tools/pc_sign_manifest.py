"""给 PC 桥接清单生成 Ed25519 签名（私钥只在发布端离线保管，不进仓库）。

用法：
    python tools/pc_sign_manifest.py manifest.unsigned.json path/to/pc-1.key --out manifest.json
"""
import argparse
import base64
import hashlib
import json
import sys
from pathlib import Path

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey


def canonical(data) -> bytes:
    return json.dumps(data, ensure_ascii=False, sort_keys=True,
                      separators=(",", ":"), allow_nan=False).encode("utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path, help="待签名清单（不含 signature 字段）")
    parser.add_argument("private_key", type=Path, help="32 字节 Ed25519 原始私钥文件")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()

    raw_key = args.private_key.read_bytes()
    if len(raw_key) != 32:
        raise SystemExit("私钥必须是 32 字节 Ed25519 原始种子")
    document = json.loads(args.manifest.read_text(encoding="utf-8"))
    if not isinstance(document, dict) or "signature" in document:
        raise SystemExit("清单必须是无 signature 字段的 JSON 对象")
    key = Ed25519PrivateKey.from_private_bytes(raw_key)
    document["signature"] = base64.b64encode(key.sign(canonical(document))).decode("ascii")
    args.out.write_text(json.dumps(document, ensure_ascii=False, indent=2), encoding="utf-8")
    pub = key.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
    print(f"已签名 -> {args.out}")
    print(f"公钥 sha256: {hashlib.sha256(pub).hexdigest()}")


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(f"签名失败: {exc}", file=sys.stderr)
        raise SystemExit(1)
