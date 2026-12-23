"""Q2: runs one `terrane build` under the shared big-evaluation lock and measures it.

Every build of the scale verification goes through `build()`: it takes
`/tmp/terrane-bigeval.lock` (one big evaluation at a time on the dev machine, task rule), runs
the CLI with `--progress json`, samples the resident memory and the size of the output folder
every second, stops the build when it passes `RSS_LIMIT_BYTES` (so the kernel's OOM killer never
hits another agent's process) or when free disk falls below 12 GB, and can send SIGINT after a share of the tiles (the cancel half
of a resume test). The result is a plain dict that `verify.py` stores as JSON.
"""

import fcntl
import json
import os
import signal
import subprocess
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TERRANE = ROOT / "target" / "release" / "terrane"
TERRANE_GPU = ROOT / "target-gpu" / "release" / "terrane"
LOCK = "/tmp/terrane-bigeval.lock"
# Resident size at which a build is stopped: the machine has 15 GB and the other agents need
# about 2-3 GB (the same limit as Q1b's measure.py).
RSS_LIMIT_BYTES = 12 * 1024**3
# Free disk below which a build is stopped (task rule: keep at least 12 GB free).
MIN_FREE_DISK_BYTES = 12 * 1000**3
SAMPLE_SECONDS = 1.0
# The folder size is read every this many samples (`du` is slow on big folders).
DISK_SAMPLE_EVERY = 10
DEFAULT_TIMEOUT_S = 4 * 3600
PAGE_KIB = 1024


def load_1min() -> float:
    return float(Path("/proc/loadavg").read_text().split()[0])


def rss_bytes(pid: int) -> int:
    """Resident set size of a process (0 when it is gone)."""
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmRSS:"):
                return int(line.split()[1]) * PAGE_KIB
    except (FileNotFoundError, ProcessLookupError):
        pass
    return 0


def dir_bytes(path: Path) -> int:
    """Allocated bytes of a folder (`du`, so sparse files count what they use)."""
    if not path.exists():
        return 0
    out = subprocess.run(["du", "-sb", str(path)], capture_output=True, text=True, check=False)
    return int(out.stdout.split()[0]) if out.stdout else 0


def free_disk_bytes(path: Path) -> int:
    """Free bytes on the file system of `path` (for unprivileged users)."""
    st = os.statvfs(path)
    return st.f_bavail * st.f_frsize


class Sampler(threading.Thread):
    """Samples load, RSS and folder size of a running child; kills it above the RSS limit or
    when the free disk falls below `MIN_FREE_DISK_BYTES`."""

    def __init__(self, pid: int, watch_dir: Path):
        super().__init__(daemon=True)
        self.pid, self.watch_dir = pid, watch_dir
        self.max_load, self.max_rss, self.max_disk = load_1min(), 0, 0
        self.killed_for_memory = False
        self.killed_for_disk = False
        self.min_free_disk = free_disk_bytes(watch_dir.parent)
        self.stop = threading.Event()

    def run(self):
        n = 0
        while not self.stop.wait(SAMPLE_SECONDS):
            self.max_load = max(self.max_load, load_1min())
            rss = rss_bytes(self.pid)
            self.max_rss = max(self.max_rss, rss)
            if rss > RSS_LIMIT_BYTES:
                self.killed_for_memory = True
                os.kill(self.pid, signal.SIGKILL)
            free = free_disk_bytes(self.watch_dir.parent)
            self.min_free_disk = min(self.min_free_disk, free)
            if free < MIN_FREE_DISK_BYTES:
                self.killed_for_disk = True
                os.kill(self.pid, signal.SIGKILL)
            n += 1
            if n % DISK_SAMPLE_EVERY == 0:
                self.max_disk = max(self.max_disk, dir_bytes(self.watch_dir))


def build_command(project: Path, out: Path, res: int, tile: int, *, region=None,
                  context_res=None, mem_budget=None, threads=4, compute="cpu",
                  resume=False, gpu=False) -> list[str]:
    """The `terrane build` command line of one run (a profile JSON file when a region is set)."""
    exe = TERRANE_GPU if gpu else TERRANE
    cmd = [str(exe), "build", str(project), "--out", str(out), "--force",
           "--progress", "json", "--threads", str(threads), "--compute", compute]
    if region is not None:
        profile = {"name": "Q2 region", "res": res, "tile": tile,
                   "region": {"min": list(region[0]), "max": list(region[1])}}
        if context_res:
            profile["context_res"] = context_res
        pj = out.parent / f"{out.name}.profile.json"
        pj.write_text(json.dumps(profile))
        cmd += ["--profile-json", str(pj)]
    cmd += ["--res", str(res), "--tile", str(tile)]
    if context_res:
        cmd += ["--context-res", str(context_res)]
    if mem_budget:
        cmd += ["--mem-budget", mem_budget]
    if resume:
        cmd += ["--resume"]
    if gpu:
        cmd += ["--gpu-allow-software"]
    return cmd


def build(cmd: list[str], out: Path, *, cancel_after_share=None, env=None,
          timeout_s: float = DEFAULT_TIMEOUT_S) -> dict:
    """Runs a build command under the lock. With `cancel_after_share` (0..1) SIGINT is sent once
    that share of the tiles is reported done (the build should then exit with code 2)."""
    out.parent.mkdir(parents=True, exist_ok=True)
    with open(LOCK, "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        load_before = load_1min()
        start = time.monotonic()
        child = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                                 env={**os.environ, **(env or {})})
        sampler = Sampler(child.pid, out)
        sampler.start()
        timer = threading.Timer(timeout_s, child.kill)
        timer.start()
        stderr_lines: list[str] = []
        err_reader = threading.Thread(
            target=lambda: stderr_lines.extend(child.stderr), daemon=True)
        err_reader.start()
        events, cancelled_at = _read_events(child, cancel_after_share)
        child.wait()
        err_reader.join()
        wall = time.monotonic() - start
        timer.cancel()
        sampler.stop.set()
        sampler.join()
    done = next((e for e in reversed(events) if e.get("event") == "done"), None)
    return {
        "cmd": cmd, "exit": child.returncode, "wall_s": round(wall, 2),
        "peak_rss_bytes": sampler.max_rss, "peak_rss_gib": round(sampler.max_rss / 1024**3, 2),
        "killed_for_memory": sampler.killed_for_memory, "killed_for_disk": sampler.killed_for_disk,
        "max_disk_bytes": sampler.max_disk, "min_free_disk_bytes": sampler.min_free_disk,
        "load_before": load_before, "load_max": sampler.max_load,
        "cancelled_after_tiles": cancelled_at,
        "start": next((e for e in events if e.get("event") == "start"), None),
        "done": done, "notices": [e["message"] for e in events if e.get("event") == "notice"],
        "stderr_tail": "".join(stderr_lines[-15:]),
    }


def _read_events(child: subprocess.Popen, cancel_after_share) -> tuple[list[dict], int | None]:
    """Reads the JSON progress lines; sends SIGINT after the requested share of tiles."""
    events, cancelled_at = [], None
    for line in child.stdout:
        try:
            ev = json.loads(line)
        except json.JSONDecodeError:
            continue
        if ev.get("event") != "tile":
            events.append(ev)
            continue
        if (cancel_after_share is not None and cancelled_at is None
                and ev["done"] >= cancel_after_share * ev["total"]):
            cancelled_at = ev["done"]
            child.send_signal(signal.SIGINT)
    return events, cancelled_at
