#!/usr/bin/env python3
"""Regenerate devlog.md from the git history and the handoff notes.

Run: python3 tools/devlog/devlog.py   (from the repository root)
"""
import json, os, re, subprocess, sys
from collections import OrderedDict

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(ROOT, "devlog.md")

def git(*a):
    return subprocess.run(["git", "-C", ROOT, *a], capture_output=True, text=True, check=True).stdout

def commits():
    raw = git("log", "--reverse", "--date=format:%Y-%m-%d %H:%M", "--format=%x1e%h%x1f%ad%x1f%s%x1f%b")
    out = []
    for rec in raw.split("\x1e"):
        if not rec.strip():
            continue
        h, d, s, b = (rec.split("\x1f") + ["", "", "", ""])[:4]
        body = [l for l in b.strip().splitlines() if l.strip() and not l.startswith(("Co-Authored-By", "Claude-Session"))]
        files = git("show", "--name-only", "--format=", h).split()
        if files and all(f == "devlog.md" for f in files):
            continue  # a commit of the devlog itself is not an event
        out.append({"hash": h.strip(), "date": d, "subject": s, "body": body, "files": len(files)})
    return out

def handoff_first_line(pkg):
    p = os.path.join(ROOT, "docs", "dev", "handoff", f"{pkg}.md")
    if not os.path.exists(p):
        return ""
    for line in open(p, encoding="utf-8"):
        t = line.strip()
        if t and not t.startswith("#"):
            return re.sub(r"\s+", " ", t)[:300]
    return ""

def packages():
    try:
        p = json.load(open(os.path.join(ROOT, "docs", "plan.json"), encoding="utf-8"))
        return OrderedDict((w["id"], w) for w in p["workPackages"])
    except Exception:
        return OrderedDict()

def main():
    cs = commits()
    wps = packages()
    built = OrderedDict()
    for c in cs:
        m = re.match(r"M(\d) ([A-Za-z0-9]+): ", c["subject"])
        if m and m.group(2) in wps:
            built.setdefault(m.group(2), c)
    L = ["# Terrane devlog", "",
         "What was built and when. This file is generated from the git history by `tools/devlog/devlog.py`. "
         "A git post-commit hook runs it after every commit (event-driven; install with `tools/devlog/install-hook.sh`). Times are UTC.", ""]
    names = {"M0": "foundation", "M1": "app shell", "M2": "node packs", "M3": "builds", "M4": "delivery", "M5": "end phase"}
    started = {f"M{m.group(1)}" for c in cs for m in [re.match(r"M(\d)\b", c["subject"])] if m}
    for ms in sorted({w["milestone"] for w in wps.values() if re.fullmatch(r"M\d", w.get("milestone", ""))}):
        if ms != "M0" and ms not in started:
            continue
        ids = [i for i, w in wps.items() if w["milestone"] == ms and i != "I0"]
        L += [f"## Milestone {ms}: {names.get(ms, '')}".rstrip(": "), "",
              f"{sum(1 for i in ids if i in built)} of {len(ids)} work packages committed.", "",
              "| Package | Title | Status | Committed |", "|---|---|---|---|"]
        for i in ids:
            c = built.get(i)
            L.append(f"| {i} | {wps[i]['title']} | {'Built' if c else 'Not yet'} | {c['date'] if c else ''} |")
        L.append("")
    L += ["## Log", ""]
    day = None
    for c in reversed(cs):
        d = c["date"][:10]
        if d != day:
            L += ["", f"### {d}", ""]
            day = d
        L.append(f"- **{c['date'][11:]}** `{c['hash']}` {c['subject']} ({c['files']} files)")
        if c["body"]:
            L.append("  - " + " ".join(b.strip() for b in c["body"])[:400])
    text = "\n".join(L).rstrip() + "\n"
    old = open(OUT, encoding="utf-8").read() if os.path.exists(OUT) else ""
    if text != old:
        tmp = f"{OUT}.{os.getpid()}.tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            f.write(text)
        os.replace(tmp, OUT)  # atomic: two commits at the same time cannot mix the file
        print("devlog.md updated")
    return 0

if __name__ == "__main__":
    sys.exit(main())
