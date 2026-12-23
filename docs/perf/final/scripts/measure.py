"""Q1b: measures nodes and builds of the reference graphs on this machine.

Every measured command runs under the shared lock `/tmp/terrane-bigeval.lock` (one big
evaluation at a time on the dev machine). Next to every number the script records the 1-minute
load average before, after and the highest seen during the run (sampled every second), so a
number taken under foreign load can be marked or taken again.

    python3 measure.py nodes  --res 1024 --threads 1 4         # terrane bench of every fixture
    python3 measure.py build  light --res 8192 --tile 2048 --threads 4
    python3 measure.py plan   light --res 65536 --tile 2048    # estimate only, nothing built
    python3 measure.py replan                                  # estimates again, new costs

Results are JSON files under `docs/perf/final/raw/`; `summarize.py` turns them into
`devbox.json` and `README.md`.
"""

import argparse
import fcntl
import json
import os
import shutil
import signal
import subprocess
import threading
import time
from datetime import datetime, timezone
from pathlib import Path

from projects import FIXTURES, REFERENCE_GRAPHS, ROOT, reference_project

TERRANE = ROOT / "target" / "release" / "terrane"
RAW = ROOT / "docs" / "perf" / "final" / "raw"
LOCK = "/tmp/terrane-bigeval.lock"
# Builds go to a scratch folder on the real disk (not tmpfs), removed after each run.
WORK = ROOT / "target" / "q1b-work"
# A build above this resident size is stopped, so the OOM killer never hits another agent's
# process (the machine has 15 GB; other agents need about 2 GB).
RSS_LIMIT_BYTES = 12 * 1024**3
SAMPLE_SECONDS = 1.0
# Before a measurement the script waits (at most LOAD_WAIT_S) until the 1-minute load average is
# below QUIET_LOAD; a number taken at a higher load is marked in the summary (task rule: load 2).
QUIET_LOAD = 2.0
LOAD_WAIT_S = 15
# Builds longer than this are stopped and recorded as not finished.
DEFAULT_TIMEOUT_S = 3600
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
    """Allocated bytes of a directory tree (`du`, so sparse files count what they use)."""
    if not path.exists():
        return 0
    out = subprocess.run(["du", "-sb", str(path)], capture_output=True, text=True, check=False)
    return int(out.stdout.split()[0]) if out.stdout else 0


class Sampler(threading.Thread):
    """Samples load, RSS and the size of a folder while a child runs."""

    def __init__(self, pid: int, watch_dir: Path | None):
        super().__init__(daemon=True)
        self.pid, self.watch_dir = pid, watch_dir
        self.max_load, self.max_rss, self.max_disk = load_1min(), 0, 0
        self.killed_for_memory = False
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
            n += 1
            if self.watch_dir is not None and n % 10 == 0:
                self.max_disk = max(self.max_disk, dir_bytes(self.watch_dir))


def wait_for_quiet() -> None:
    """Waits until the load is below QUIET_LOAD, at most LOAD_WAIT_S."""
    deadline = time.monotonic() + LOAD_WAIT_S
    while load_1min() >= QUIET_LOAD and time.monotonic() < deadline:
        time.sleep(5)


def run_measured(cmd: list[str], watch_dir: Path | None = None,
                 timeout_s: float = DEFAULT_TIMEOUT_S) -> dict:
    """Runs `cmd` under the shared lock; returns wall time, peak RSS, load and stdout."""
    wait_for_quiet()
    with open(LOCK, "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        load_before = load_1min()
        start = time.monotonic()
        child = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        sampler = Sampler(child.pid, watch_dir)
        sampler.start()
        timer = threading.Timer(timeout_s, lambda: child.kill())
        timer.start()
        stdout, stderr, exit_code, maxrss_kib = wait_with_rusage(child)
        wall = time.monotonic() - start
        timed_out = not timer.is_alive() and child.returncode != 0
        timer.cancel()
        sampler.stop.set()
        sampler.join()
        max_disk = max(sampler.max_disk, dir_bytes(watch_dir) if watch_dir else 0)
        return {
            "cmd": [str(c) for c in cmd],
            "exit": exit_code,
            "wall_s": wall,
            "peak_rss_bytes": max(sampler.max_rss, maxrss_kib * 1024),
            "killed_for_memory": sampler.killed_for_memory,
            "timed_out": timed_out and not sampler.killed_for_memory,
            "timeout_s": timeout_s,
            "max_disk_bytes": max_disk,
            "load_before": load_before,
            "load_after": load_1min(),
            "load_max": max(sampler.max_load, load_1min()),
            "date_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
            "stdout": stdout,
            "stderr_tail": stderr[-4000:],
        }


def wait_with_rusage(child: subprocess.Popen) -> tuple[str, str, int, int]:
    """Reads both pipes, then reaps the child with `wait4` for its own peak RSS (`ru_maxrss`,
    KiB on Linux), which the 1 s sampling can miss."""
    texts = {}
    readers = [
        threading.Thread(target=lambda k=k, f=f: texts.__setitem__(k, f.read()))
        for k, f in (("out", child.stdout), ("err", child.stderr))
    ]
    for r in readers:
        r.start()
    for r in readers:
        r.join()
    _, status, usage = os.wait4(child.pid, 0)
    child.returncode = os.waitstatus_to_exitcode(status)
    return texts["out"], texts["err"], child.returncode, usage.ru_maxrss


def eval_flags(threads: int) -> list[str]:
    return ["--threads", str(threads), "--compute", "cpu"]


def fixtures() -> dict[str, Path]:
    """Every node fixture plus the reference graphs (with their Output nodes)."""
    out = {p.stem: p for p in sorted(FIXTURES.glob("N*.terrane"))}
    for name in REFERENCE_GRAPHS:
        out[f"chain-{name}"] = reference_project(name, WORK / "projects")
    return out


def cmd_nodes(a):
    """terrane bench of every fixture at `--res`, once per thread count."""
    dst = RAW / "nodes"
    dst.mkdir(parents=True, exist_ok=True)
    for name, project in fixtures().items():
        for t in a.threads:
            target = dst / f"{name}-{a.res}px-{t}t.json"
            if target.exists() and not a.again:
                continue
            repeat = 2 if name.startswith("chain-") else a.repeat
            cmd = [TERRANE, "bench", project, "--res", str(a.res), "--repeat", str(repeat)]
            r = run_measured(cmd + eval_flags(t))
            r["result"] = parse_json(r.pop("stdout"))
            r.update({"fixture": name, "res": a.res, "threads": t})
            target.write_text(json.dumps(r, indent=1))
            print(f"{name} {t}T: {r['wall_s']:.1f} s, load {r['load_max']:.2f}, exit {r['exit']}")


def parse_json(text: str):
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        return None


def build_args(a) -> list[str]:
    args = ["--res", str(a.res), "--tile", str(a.tile)]
    if a.context_res:
        args += ["--context-res", str(a.context_res)]
    if a.budget:
        args += ["--mem-budget", a.budget]
    return args + eval_flags(a.threads)


def run_name(a) -> str:
    extra = f"-ctx{a.context_res}" if a.context_res else ""
    extra += f"-mem{a.budget}" if a.budget else ""
    return f"{a.graph}-{a.res}px-tile{a.tile}{extra}-{a.threads}t"


def plan_json(project: Path, a, out: Path) -> dict | None:
    cmd = [TERRANE, "plan", project, "--json", "--out", out] + build_args(a)
    r = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, check=False)
    return parse_json(r.stdout)


def cmd_plan(a):
    """The estimate of `terrane plan` alone (sizes this machine cannot build)."""
    project = reference_project(a.graph, WORK / "projects")
    out = WORK / "plan-out"
    plan = plan_json(project, a, out)
    dst = RAW / "plans"
    dst.mkdir(parents=True, exist_ok=True)
    rec = {"graph": a.graph, "res": a.res, "tile": a.tile, "threads": a.threads, "plan": plan}
    (dst / f"{run_name(a)}.json").write_text(json.dumps(rec, indent=1))
    secs = plan["seconds"]["total"] if plan else None
    print(f"{run_name(a)}: estimate {secs} s")


def cmd_build(a):
    """One measured build: the plan's estimate, then the build with time, RSS and disk."""
    project = reference_project(a.graph, WORK / "projects")
    out = WORK / f"build-{run_name(a)}"
    shutil.rmtree(out, ignore_errors=True)
    plan = plan_json(project, a, out)
    cmd = [TERRANE, "build", project, "--out", out, "--force"] + build_args(a)
    r = run_measured(cmd, watch_dir=out, timeout_s=a.timeout)
    r["summary"] = parse_json(r.pop("stdout"))
    r.update({
        "graph": a.graph, "res": a.res, "tile": a.tile, "threads": a.threads,
        "context_res": a.context_res, "budget": a.budget, "plan": plan,
        "output_bytes": dir_bytes(out) - dir_bytes(out / ".terrane-build"),
    })
    shutil.rmtree(out, ignore_errors=True)
    dst = RAW / "builds"
    dst.mkdir(parents=True, exist_ok=True)
    (dst / f"{run_name(a)}.json").write_text(json.dumps(r, indent=1))
    est = plan["seconds"]["total"] if plan else float("nan")
    print(f"{run_name(a)}: {r['wall_s']:.1f} s (estimate {est:.1f} s), "
          f"peak RSS {r['peak_rss_bytes'] / 2**30:.2f} GiB, disk {r['max_disk_bytes'] / 2**30:.2f} "
          f"GiB, load max {r['load_max']:.2f}, exit {r['exit']}"
          + (" KILLED (memory)" if r["killed_for_memory"] else ""))


def cmd_replan(_a):
    """The estimate of every measured build and plan again with the current declared costs
    (after `costs.py apply` and a rebuild), stored next to the first estimate as `plan_after`."""
    for f in sorted((RAW / "builds").glob("*.json")) + sorted((RAW / "plans").glob("*.json")):
        rec = json.loads(f.read_text())
        a = argparse.Namespace(graph=rec["graph"], res=rec["res"], tile=rec["tile"],
                               threads=rec["threads"], context_res=rec.get("context_res"),
                               budget=rec.get("budget"))
        project = reference_project(a.graph, WORK / "projects")
        rec["plan_after"] = plan_json(project, a, WORK / "plan-out")
        f.write_text(json.dumps(rec, indent=1))
        print(f"{f.name}: estimate after {rec['plan_after']['seconds']['total']:.1f} s")


def main():
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = p.add_subparsers(dest="cmd", required=True)
    n = sub.add_parser("nodes")
    n.add_argument("--res", type=int, default=1024)
    n.add_argument("--threads", type=int, nargs="+", default=[1, 4])
    n.add_argument("--repeat", type=int, default=3)
    n.add_argument("--again", action="store_true", help="measure files that exist again")
    for name in ("build", "plan"):
        b = sub.add_parser(name)
        b.add_argument("graph", choices=sorted(REFERENCE_GRAPHS))
        b.add_argument("--res", type=int, required=True)
        b.add_argument("--tile", type=int, default=2048)
        b.add_argument("--threads", type=int, default=4)
        b.add_argument("--context-res", type=int)
        b.add_argument("--budget")
        b.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT_S)
    sub.add_parser("replan")
    a = p.parse_args()
    {"nodes": cmd_nodes, "build": cmd_build, "plan": cmd_plan, "replan": cmd_replan}[a.cmd](a)


if __name__ == "__main__":
    main()
