import base64
import hashlib
import tempfile
import unittest
import zipfile
from pathlib import Path

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from pc_preflight import canonical, verify, check_native


def entry(channel, version, build):
    return dict(channel=channel, current_version=version, build=build, size=1,
                sha256="a" * 64, download_url=(
                    f"https://r2.gf2gacha-xkl.uk/releases/pc/{channel}/{version}-{build}.zip"))


class Preflight(unittest.TestCase):
    def setUp(self):
        self.key = Ed25519PrivateKey.generate()
        self.latest = dict(entry("stable", "2.0.0", 20000), enabled=True,
                           min_bridge_build=10118, package_format=3)
        self.doc = dict(entry("bridge", "1.1.18", 10118), latest=self.latest,
                        revision=7, key_id="pc-1")

    def signed(self):
        sig = self.key.sign(canonical(self.doc))
        return canonical(dict(self.doc, signature=base64.b64encode(sig).decode()))

    def validate(self, raw):
        return verify(raw, self.key.public_key(), 7, "1.1.18", 10118)

    def test_signature(self):
        raw = self.signed()
        self.assertEqual(self.validate(raw), self.doc)
        with self.assertRaises(InvalidSignature):
            self.validate(raw.replace(b"20000", b"20001"))
        with self.assertRaises(ValueError):
            self.validate(b'{"revision":7,' + raw[1:])

    def test_release_rules(self):
        for field, value in [("enabled", False), ("package_format", 4),
                             ("min_bridge_build", 10119), ("download_url", "http://example.org"),
                             ("channel", "beta"), ("size", True)]:
            with self.subTest(field=field):
                original = self.latest[field]
                self.latest[field] = value
                with self.assertRaises(ValueError):
                    self.validate(self.signed())
                self.latest[field] = original
        for revision, version, build in [(8, "1.1.18", 10118), (7, "2.0.1", 19999),
                                         (7, "2.0.0", 20000)]:
            with self.assertRaises(ValueError):
                verify(self.signed(), self.key.public_key(), revision, version, build)

    def _single(self, path, scenario):
        with zipfile.ZipFile(path, "w") as z:
            name = "gf2gacha_XKL/gf2gacha_XKL.exe"
            if scenario == "extra":
                z.writestr(name, b"sample")
                z.writestr("gf2gacha_XKL/WebView2Loader.dll", b"extra")
            elif scenario == "wrong_name":
                z.writestr("gf2gacha_XKL/other.exe", b"sample")
            elif scenario == "empty":
                z.writestr(name, b"")
            else:
                z.writestr(name, b"sample")
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        self.latest.update(size=path.stat().st_size,
                           sha256="0" * 64 if scenario == "digest" else digest)
        item = self.validate(self.signed())["latest"]
        if scenario == "valid":
            check_native(path, item)
        else:
            with self.assertRaises(ValueError):
                check_native(path, item)

    def test_archive_format3(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "test.zip"
            for scenario in ("valid", "extra", "wrong_name", "empty", "digest"):
                with self.subTest(scenario=scenario):
                    self._single(path, scenario)

    def test_archive_format2(self):
        self.latest["package_format"] = 2
        files = {"gf2gacha_XKL.exe": b"sample", "WebView2Loader.dll": b"fixture"}
        info = dict(self.latest, files={n: hashlib.sha256(v).hexdigest()
                                       for n, v in files.items()})
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "test.zip"
            for scenario in ("valid", "extra", "corrupt", "wrong_build", "digest"):
                with self.subTest(scenario=scenario):
                    with zipfile.ZipFile(path, "w") as z:
                        for name, data in files.items():
                            z.writestr("gf2gacha_XKL/" + name,
                                       b"changed" if scenario == "corrupt" else data)
                        if scenario == "extra":
                            z.writestr("../records/sample.json", b"{}")
                        metadata = dict(info, build=1) if scenario == "wrong_build" else info
                        z.writestr("gf2gacha_XKL/package.json", canonical(metadata))
                    digest = hashlib.sha256(path.read_bytes()).hexdigest()
                    self.latest.update(size=path.stat().st_size,
                                       sha256="0"*64 if scenario == "digest" else digest)
                    item = self.validate(self.signed())["latest"]
                    if scenario == "valid":
                        check_native(path, item)
                    else:
                        with self.assertRaises(ValueError):
                            check_native(path, item)


if __name__ == "__main__":
    unittest.main()
