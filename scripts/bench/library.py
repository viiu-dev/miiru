"""Linux HTTP benchmark: python3 scripts/bench/library.py BASELINE_SERVER UPDATED_SERVER."""
import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import sqlite3
import statistics
import subprocess
import tempfile
import time
import urllib.request


@contextlib.contextmanager
def server(binary, directory):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    url = f"http://127.0.0.1:{port}"
    env = dict(os.environ, TMPDIR=str(directory), MIIRU_PORT=str(port), MIIRU_DB_PATH=str(directory / "db"),
               MIIRU_DATA_DIR=str(directory), XDG_CONFIG_HOME=str(directory),
               XDG_DATA_HOME=str(directory), MIIRU_ANILIST_URL=url + "/unused")
    start = time.perf_counter()
    proc = subprocess.Popen([binary], env=env, stdout=subprocess.DEVNULL)
    try:
        for _ in range(1000):
            if proc.poll() is not None:
                raise RuntimeError("Server exited")
            try:
                with urllib.request.urlopen(url + "/api/health", timeout=1):
                    break
            except OSError:
                time.sleep(0.002)
        else:
            raise RuntimeError("Server did not become ready")
        yield url, proc.pid, 1000 * (time.perf_counter() - start)
    finally:
        proc.terminate()
        proc.wait(timeout=10)


def seed(path):
    uid = "local-default"
    with sqlite3.connect(path) as db:
        titles = ["series" + chr(97+i//26) + chr(97+i%26) for i in range(128)]
        db.executemany("INSERT INTO anime_metadata_cache(anime_key,anime_title,cover_url) VALUES(?,?,?)",
                       [(t, t, "cover") for t in titles])
        db.executemany("""INSERT INTO watch_sessions(user_id,info_hash,torrent_title,file_id,file_name,magnet_or_url)
                          VALUES(?,?,?,?,?,?)""",
                       ((uid, str(i), titles[i%128], i//128, f"Episode {i//128+1}.mkv", "local") for i in range(8000)))
        db.executemany("""INSERT INTO mined_words(user_id,anime_key,anime_title,info_hash,file_id,file_name,note_id,word,sentence)
                          VALUES(?,?,?,?,?,?,?,?,?)""",
                       ((uid, titles[i%128], titles[i%128], str(i%8000), i%7, "episode", i, "word", "sample sentence") for i in range(100000)))
        db.executemany("""INSERT INTO bookmarked_cues(user_id,anime_key,anime_title,info_hash,torrent_title,file_id,file_name,
                          start_ms,end_ms,timestamp_ms,sentence) VALUES(?,?,?,?,?,?,?,?,?,?,?)""",
                       ((uid, titles[i%128], titles[i%128], str(i%8000), "release", i%7, "episode", i, i+1, i, "sentence") for i in range(50000)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline")
    parser.add_argument("updated")
    args = parser.parse_args()
    routes = {"library": "/api/playback/sessions", "release poll": "/api/releases",
              "episode words": "/api/mining/words?info_hash=128&file_id=2",
              "episode bookmarks": "/api/bookmarks?info_hash=128&file_id=2"}
    expected = {}
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        with server(args.baseline, root):
            pass
        seed(root / "db")
        for run, binary in enumerate([args.baseline, args.updated, args.updated, args.baseline]):
            work = root / str(run)
            work.mkdir()
            shutil.copyfile(root / "db", work / "db")
            with server(binary, work):
                pass  # Measure steady-state startup after any schema migration.
            with server(binary, work) as (url, pid, startup):
                print(f"{binary}: startup {startup:.2f} ms", flush=True)
                for name, route in routes.items():
                    times = []
                    for i in range(10):
                        start = time.perf_counter_ns()
                        with urllib.request.urlopen(url + route, timeout=15) as response:
                            data = response.read()
                        if i:
                            times.append((time.perf_counter_ns() - start) / 1e6)
                        value = json.loads(data)
                        if name == "library":
                            assert len(value) == 24
                        elif name.startswith("episode"):
                            assert len(value) > 0
                        digest = hashlib.sha256(data).digest()
                        assert expected.setdefault(name, digest) == digest
                    print(f"  {name}: {statistics.median(times):.3f} ms")
                peak = next(line for line in Path(f"/proc/{pid}/status").read_text().splitlines() if line.startswith("VmHWM:"))
                print(peak, flush=True)


if __name__ == "__main__":
    main()
