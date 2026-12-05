"""Compare two Miiru server binaries on the same cached subtitle archive (Linux)."""

import io
import json
import os
from pathlib import Path
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlencode
from urllib.request import urlopen
from zipfile import ZipFile


def fetch(url):
    with urlopen(url, timeout=10) as response:
        return response.read()


def measure(binary, source):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    with tempfile.TemporaryDirectory() as tmp:
        env = dict(os.environ, MIIRU_DB_PATH=tmp + "/db", MIIRU_DATA_DIR=tmp,
                   MIIRU_PORT=str(port), XDG_CONFIG_HOME=tmp, XDG_DATA_HOME=tmp)
        process = subprocess.Popen([binary], env=env, stdout=subprocess.DEVNULL)
        try:
            base = f"http://127.0.0.1:{port}"
            for _ in range(100):
                try:
                    fetch(base + "/api/health")
                    break
                except OSError:
                    if process.poll() is not None:
                        raise RuntimeError("Miiru exited during startup")
                    time.sleep(0.05)
            query = urlencode(dict(url=source, name="fixture.zip"))
            url = base + "/api/subtitles/jimaku/archive-files?" + query
            expected = fetch(url)
            assert json.loads(expected)[0]["path"] == "S01E01.srt"
            times = []
            for _ in range(50):
                start = time.perf_counter_ns()
                result = fetch(url)
                times.append((time.perf_counter_ns() - start) / 1_000_000)
                assert result == expected
            status = Path(f"/proc/{process.pid}/status").read_text().splitlines()
            peak = next(line for line in status if line.startswith("VmHWM:"))
            return statistics.median(times), int(peak.split()[1])
        finally:
            process.terminate()
            process.wait(timeout=10)


def main():
    baseline, optimized = sys.argv[1:]
    data = io.BytesIO()
    with ZipFile(data, "w") as archive:
        archive.writestr("S01E01.srt", b"example")
        archive.writestr("padding.bin", bytes(16 * 1024 * 1024))
    payload = data.getvalue()

    class Source(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def log_message(self, *_):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Source) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{server.server_port}/fixture.zip"
        for binary in [baseline, optimized, optimized, baseline]:
            latency, peak = measure(binary, url)
            print(f"{binary}: median={latency:.3f} ms, peak RSS={peak} KiB", flush=True)
        server.shutdown()


if __name__ == "__main__":
    main()
