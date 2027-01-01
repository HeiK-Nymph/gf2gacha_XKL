"""Exercise a trusted Windows release ZIP in isolation, optionally starting from an older ZIP."""
import argparse
import hashlib
import json
import os
import subprocess
import tempfile
import threading
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


def verify(package, previous):
    payload = package.read_bytes()

    class Download(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

    with tempfile.TemporaryDirectory(prefix="gf2 update ") as tmp:
        with zipfile.ZipFile(previous or package) as archive:
            archive.extractall(tmp)
        root = Path(tmp) / "gf2gacha_XKL"
        internal = root / "_internal"
        marker = internal / "previous-build.txt"
        marker.touch()
        record = internal / "records" / "sample.txt"
        record.parent.mkdir(exist_ok=True)
        record.write_text("keep")
        env = dict(os.environ, GF2XKL_SKIP_LAUNCH="1", NO_PROXY="127.0.0.1")
        env.pop("GF2XKL_APP_ROOT", None)

        def run(*args):
            subprocess.run(
                [root / "updater.exe", *args], cwd=root, env=env,
                creationflags=subprocess.DETACHED_PROCESS, stdin=subprocess.DEVNULL,
                timeout=90, check=True,
            )
            assert record.read_text() == "keep"
            return json.loads((internal / "logs/update_state.json").read_text("utf-8"))

        with ThreadingHTTPServer(("127.0.0.1", 0), Download) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                state = run("--url", f"http://127.0.0.1:{server.server_port}/update.zip",
                            "--sha256", hashlib.sha256(payload).hexdigest(),
                            "--size", str(len(payload)))
            finally:
                server.shutdown()
                thread.join()
        assert state["phase"] == "switched" and not marker.exists(), state
        help_run = subprocess.run(
            [root / "updater.exe", "--help"], cwd=root, env=env,
            capture_output=True, text=True, errors="replace", timeout=60,
        )
        help_text = (help_run.stdout or "") + (help_run.stderr or "")
        assert "--rollback" not in help_text, help_text
        assert json.loads((internal / "logs/update_state.json").read_text("utf-8"))["phase"] == "switched"
        print("PASS", previous or package, "->", package)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    parser.add_argument("--previous", type=Path)
    args = parser.parse_args()
    verify(args.package, args.previous)
