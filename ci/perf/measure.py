#!/usr/bin/env python3
"""hubba's resource budget: measure a release build and compare with ci/perf/budget.json.

Runs in CI on Linux (see .github/workflows/ci.yml, job "Performance"), and locally:

    sudo apt-get install xvfb libgl1-mesa-dri libxkbcommon-x11-0 libegl1
    cargo build --release
    xvfb-run -a python3 ci/perf/measure.py target/release/hubba

Instruction counts (job "Benchmarks", Linux, needs valgrind): every workload of
plugins/tasks/examples/bench.rs runs under cachegrind, which counts executed
instructions. The count is the same on every run, so small slowdowns show up:

    cargo build --release -p hubba-tasks --example bench
    python3 ci/perf/measure.py target/release/examples/bench --bench

On Windows and macOS CI only checks the size of the binary:

    python ci/perf/measure.py target/release/hubba.exe --size-only=binary_windows_mb

and on Windows that the window opens (the runner has no OpenGL, so this is the Direct3D
way of crates/hubba-app/src/gpu.rs):

    python ci/perf/measure.py target/release/hubba.exe --opens

What it does, all in a throw-away data folder (never your real data):
  1. `hubba mcp`: creates TASKS tasks with notes and runs searches, like an agent would.
     Measures how long that takes and the MCP server's peak memory.
  2. Opens the window (software OpenGL under Xvfb) on that board. Measures the time to
     the first frame, then lets it sit idle and measures CPU use, memory, threads and how
     often a thread wakes up (a timer that runs without need shows here long before it
     shows as CPU).
  3. The size of the binary.

Every number is compared with its limit in budget.json; any number over its limit fails
the job. Results also go to the job summary and to perf-results.json. Times (first frame,
MCP session) depend on how busy the shared CI machine is, so their limits only catch
big regressions; instruction counts and memory are the precise ones.

After a change that is *meant* to cost more (or that saves a lot), update the budget:

    xvfb-run -a python3 ci/perf/measure.py target/release/hubba --update

and commit budget.json with the reason in the pull request.
"""

import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
BUDGET = HERE / "budget.json"
TASKS = 200
SETTLE_S = 10  # after the first frame, before measuring idle
# The nightly run idles much longer (HUBBA_PERF_IDLE_S=600) to catch slow creep.
IDLE_S = int(os.environ.get("HUBBA_PERF_IDLE_S", "30"))
STARTS = 3  # time to first frame: the fastest of this many starts (runners are noisy)


def env_for(data_dir):
    env = dict(os.environ)
    env.update(
        HUBBA_DATA_DIR=str(data_dir),
        HUBBA_PERF="1",
        # Xvfb has no GPU: Mesa's software OpenGL (llvmpipe) draws instead.
        WGPU_BACKEND="gl",
        # Without this glibc keeps freed large blocks and RSS reads too high.
        MALLOC_MMAP_THRESHOLD_="131072",
    )
    env.pop("WAYLAND_DISPLAY", None)
    return env


def mcp_session(exe, env):
    """Seed the board through MCP the way an agent would; returns (seconds, peak MB)."""
    calls = [{"method": "initialize", "params": {"protocolVersion": "2025-06-18",
                                                  "capabilities": {},
                                                  "clientInfo": {"name": "ci", "version": "1"}}},
             # Not part of what's measured (and CI shouldn't ask GitHub for updates).
             tool("hubba_update_settings", {"check_updates": False})]
    words = ["login", "sync", "tray", "board", "drag", "theme", "clipboard", "notes",
             "search", "devices", "picture", "update"]
    for i in range(TASKS):
        a, b = words[i % len(words)], words[(i * 7 + 3) % len(words)]
        calls.append(tool("tasks_create_task", {
            "title": f"Fix {a} {b} number {i}",
            "description": f"When {a} meets {b} things go wrong. " * 3,
            "status": ["todo", "in_progress", "done"][i % 3],
            "priority": ["low", "medium", "high"][i % 3],
            "tags": [a, "perf"] if i % 2 else [b],
        }))
        if i % 4 == 0:
            calls.append(tool("tasks_add_note", {"id": i + 1, "text": f"Looked at {a}."}))
    for q in ["sync login", "drag board", "notes clipbrd", "@hubba theme", "zzz"]:
        calls.append(tool("hubba_search", {"query": q}))
    import resource  # Unix only; this part runs on Linux

    lines = [json.dumps({"jsonrpc": "2.0", "id": n, **c}) for n, c in enumerate(calls, 1)]
    before = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    start = time.monotonic()
    p = subprocess.run([exe, "mcp"], input="\n".join(lines) + "\n", env=env,
                       capture_output=True, text=True, timeout=300)
    took = time.monotonic() - start
    peak_kb = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    answers = [json.loads(l) for l in p.stdout.splitlines() if l.strip()]
    errors = [a for a in answers if "error" in a or a.get("result", {}).get("isError")]
    if p.returncode != 0 or len(answers) != len(calls) or errors:
        sys.exit(f"MCP session failed (exit {p.returncode}, {len(answers)}/{len(calls)} "
                 f"answers, errors: {errors[:2]})\n{p.stderr[-2000:]}")
    # ru_maxrss of all children so far: the MCP server is the first and only one.
    return took, max(peak_kb, before) / 1024


BENCH_CASES = ["fill", "search", "list", "draw", "glass"]


def instructions(exe, case):
    """Millions of instructions `exe case` executes (child processes not counted)."""
    p = subprocess.run(["valgrind", "--tool=cachegrind", "--cache-sim=no",
                        "--cachegrind-out-file=/dev/null", exe, case],
                       capture_output=True, text=True, timeout=600)
    for line in p.stderr.splitlines():
        if "I refs:" in line and p.returncode == 0:
            return int(line.split("I refs:")[1].strip().replace(",", "")) / 1e6
    sys.exit(f"bench {case} failed (exit {p.returncode}):\n{p.stderr[-3000:]}")


def tool(name, args):
    return {"method": "tools/call", "params": {"name": name, "arguments": args}}


def proc_stat(pid):
    """(cpu ticks, rss MB, peak rss MB, threads) of a running process."""
    stat = Path(f"/proc/{pid}/stat").read_text()
    fields = stat[stat.rindex(")") + 2:].split()
    ticks = int(fields[11]) + int(fields[12])  # utime + stime
    status = dict(
        line.split(":", 1) for line in Path(f"/proc/{pid}/status").read_text().splitlines()
        if ":" in line
    )
    kb = lambda k: int(status[k].split()[0])  # noqa: E731
    return ticks, kb("VmRSS") / 1024, kb("VmHWM") / 1024, int(status["Threads"])


def wakeups(pid):
    """How many times each thread (by id) has gone to sleep and been woken, so far."""
    counts = {}
    for task in Path(f"/proc/{pid}/task").iterdir():
        try:
            status = (task / "status").read_text()
        except FileNotFoundError:
            continue  # the thread just ended
        name = status.split("\n", 1)[0].split(":", 1)[1].strip()
        line = next(l for l in status.splitlines() if l.startswith("voluntary_ctxt_switches:"))
        counts[task.name] = (name, int(line.split()[1]))
    return counts


def start_window(exe, env):
    """Start the window; returns (process, log, ms to first frame)."""
    log = tempfile.TemporaryFile(mode="w+")
    p = subprocess.Popen([exe], env=env, stdout=log, stderr=subprocess.STDOUT)
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline and p.poll() is None:
        time.sleep(0.05)
        log.seek(0)
        for line in log.read().splitlines():
            if line.startswith("hubba-perf first_frame_ms="):
                return p, log, int(line.split("=", 1)[1])
    log.seek(0)
    stop(p)
    sys.exit(f"the window never drew a frame (exit {p.poll()}):\n{log.read()[-3000:]}")


def stop(p):
    p.terminate()
    try:
        p.wait(timeout=10)
    except subprocess.TimeoutExpired:
        p.kill()


def window_session(exe, env):
    # The first start also warms the disk cache and Mesa's shader cache, as on a
    # computer that has run hubba before; the fastest start is the one compared.
    starts = []
    for _ in range(STARTS - 1):
        p, _, ms = start_window(exe, env)
        stop(p)
        starts.append(ms)
    p, _, ms = start_window(exe, env)
    starts.append(ms)
    try:
        time.sleep(SETTLE_S)
        t0, _, _, _ = proc_stat(p.pid)
        w0 = wakeups(p.pid)
        time.sleep(IDLE_S)
        t1, rss, peak, threads = proc_stat(p.pid)
        w1 = wakeups(p.pid)
        if p.poll() is not None:
            sys.exit("hubba quit while it was being measured")
        idle_cpu = 100.0 * (t1 - t0) / os.sysconf("SC_CLK_TCK") / IDLE_S
        woken = sorted(((n - w0.get(tid, (name, 0))[1]) / IDLE_S, name)
                       for tid, (name, n) in w1.items())
        print("wakeups per second:", ", ".join(f"{name} {n:.2f}" for n, name in woken[::-1] if n))
        return min(starts), idle_cpu, rss, peak, threads, sum(n for n, _ in woken)
    finally:
        stop(p)


def main():
    # The table has ✅/❌; Windows consoles default to a code page without them.
    sys.stdout.reconfigure(encoding="utf-8")
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    update = "--update" in sys.argv
    size_only = next((a.split("=", 1)[1] for a in sys.argv if a.startswith("--size-only=")), None)
    if not args:
        sys.exit(__doc__)
    exe = str(Path(args[0]).resolve())
    if size_only:
        finish({size_only: os.path.getsize(exe) / 1e6}, update, "Binary size")
        return
    if "--opens" in sys.argv:
        with tempfile.TemporaryDirectory(prefix="hubba-perf-", ignore_cleanup_errors=True) as d:
            env = env_for(d)
            del env["WGPU_BACKEND"]
            p, _, ms = start_window(exe, env)
            time.sleep(3)
            if p.poll() is not None:
                sys.exit(f"hubba quit right after the first frame (exit {p.poll()})")
            stop(p)
        print(f"the window drew its first frame after {ms} ms")
        return
    if "--bench" in sys.argv:
        results = {f"bench_{case}": instructions(exe, case) for case in BENCH_CASES}
        finish(results, update, "Instruction counts (valgrind, millions)",
               f"plugins/tasks/examples/bench.rs, board of {TASKS} tasks.")
        return
    with tempfile.TemporaryDirectory(prefix="hubba-perf-") as d:
        env = env_for(d)
        mcp_s, mcp_mb = mcp_session(exe, env)
        first_frame, idle_cpu, rss, peak, threads, woken = window_session(exe, env)
    results = {
        "binary_mb": os.path.getsize(exe) / 1e6,
        "first_frame_ms": first_frame,
        "idle_cpu_percent": idle_cpu,
        "idle_rss_mb": rss,
        "peak_rss_mb": peak,
        "threads": threads,
        "idle_wakeups": woken,
        "mcp_seconds": mcp_s,
        "mcp_peak_rss_mb": mcp_mb,
    }
    finish(results, update, "hubba resource budget (Linux, Xvfb, software OpenGL)",
           f"{TASKS} tasks seeded through MCP; first frame = fastest of {STARTS} starts; "
           f"idle measured for {IDLE_S} s.")


def finish(results, update, title, note=""):
    Path("perf-results.json").write_text(json.dumps(results, indent=2) + "\n")
    budget = json.loads(BUDGET.read_text())
    if update:
        for k, v in results.items():
            budget["metrics"][k]["baseline"] = round(v, 2)
        save_budget(budget)
        print(f"updated {BUDGET}")
    report(results, budget, title, note)


def save_budget(budget):
    """One line per metric, so a budget change is a one-line diff."""
    lines = [f'    "{k}": {json.dumps(m, ensure_ascii=False)}' for k, m in budget["metrics"].items()]
    BUDGET.write_text('{\n  "metrics": {\n' + ",\n".join(lines) + "\n  }\n}\n")


def limit_of(m):
    return max(m["baseline"] * (1 + m["margin_percent"] / 100), m["baseline"] + m.get("slack", 0))


def report(results, budget, title, note):
    rows, failed = [], []
    for k, v in results.items():
        m = budget["metrics"][k]
        if not m["baseline"]:
            # A new metric: reported, not judged, until a baseline is committed.
            rows.append(f"| {m['label']} | {v:.1f} {m['unit']} | – | – | – | no baseline yet |")
            continue
        lim = limit_of(m)
        ok = v <= lim
        if not ok:
            failed.append(k)
        change = (v / m["baseline"] - 1) * 100
        rows.append(f"| {m['label']} | {v:.1f} {m['unit']} | {m['baseline']:.1f} | "
                    f"{change:+.0f} % | {lim:.1f} | {'✅' if ok else '❌ over budget'} |")
    text = "\n".join([
        f"### {title}",
        "",
        note,
        "",
        "| Metric | Now | Baseline | Change | Limit | |",
        "|---|---|---|---|---|---|",
        *rows,
        "",
        "Over budget on purpose? Run `ci/perf/measure.py --update` and commit budget.json "
        "(see ci/perf/measure.py)." if failed else "",
    ])
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write(text + "\n")
    if failed:
        sys.exit(f"over budget: {', '.join(failed)}")


if __name__ == "__main__":
    main()
