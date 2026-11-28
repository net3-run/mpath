#!/usr/bin/env python3
"""Local `msync` vs `rsync` benchmark report.

The harness builds synthetic corpora under one work directory (or accepts real
directories with `--corpus label=path`), starts `msync serve`, then alternates
`msync sync` and `rsync` over the same payload. It verifies byte-identical
output trees (the parity fingerprint), records wall time and peak client RSS,
and prints a Markdown report (plus JSON with `--json-out`).

Scenarios:
- fresh-large: first copy of 1 GiB (512 MiB random + 512 MiB text + 1000 files)
- fresh-small: first copy of 5000 small files (2 KiB each)
- incr-large: 1 MiB rewrite inside the 1 GiB tree after both destinations are
  already in sync (rsync runs with `--no-whole-file` to force its delta path,
  matching remote rsync behaviour)

Usage:
  ./msync/bench/rsync_bench.py [--work DIR] [--runs 3] [--json-out FILE]
  ./msync/bench/rsync_bench.py --no-synthetic --corpus repo=/path/to/tree
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
MSYNC = os.path.join(ROOT, "target", "release", "msync")
RSYNC = shutil.which("rsync")
EXCLUDE = "--exclude=.msync"


def sh(cmd, cwd=None, capture=False):
    return subprocess.run(
        cmd, cwd=cwd, capture_output=capture, text=True, check=False
    )


def fingerprint(root):
    out = []
    for base, _dirs, files in os.walk(root):
        for name in sorted(files):
            path = os.path.join(base, name)
            rel = os.path.relpath(path, root)
            if rel.split(os.sep, 1)[0] == ".msync":
                continue
            with open(path, "rb") as fh:
                digest = hashlib.sha256(fh.read()).hexdigest()
            out.append((rel, os.path.getsize(path), digest))
    out.sort()
    return out


def reset(path):
    shutil.rmtree(path, ignore_errors=True)
    os.makedirs(path, exist_ok=True)


def peak_rss_mib(stderr):
    if sys.platform == "darwin":
        match = re.search(r"(\d+)\s+maximum resident set size", stderr)
        if match:
            return int(match.group(1)) / (1024 * 1024)
    else:
        match = re.search(r"Maximum resident set size \(kbytes\):\s*(\d+)", stderr)
        if match:
            return int(match.group(1)) / 1024
    return 0.0


def timed(cmd):
    """Runs cmd under /usr/bin/time, returning (seconds, peak RSS MiB, stdout)."""
    prefix = ["/usr/bin/time", "-l"] if sys.platform == "darwin" else ["/usr/bin/time", "-v"]
    start = time.monotonic()
    proc = subprocess.run(prefix + cmd, capture_output=True, text=True)
    elapsed = time.monotonic() - start
    if proc.returncode != 0:
        raise SystemExit(f"command failed ({proc.returncode}): {' '.join(cmd)}\n{proc.stderr}")
    return elapsed, peak_rss_mib(proc.stderr), proc.stdout


def make_large(src):
    os.makedirs(os.path.join(src, "many"), exist_ok=True)
    rand = os.path.join(src, "rand.bin")
    if not os.path.exists(rand):
        with open(rand, "wb") as fh:
            fh.write(os.urandom(512 * 1024 * 1024))
    text = os.path.join(src, "text.bin")
    if not os.path.exists(text):
        unit = b"msync rsync benchmark corpus line 0123456789 abcdefghijklmnopqrstuvwxyz\n"
        cnt = (512 * 1024 * 1024) // len(unit)
        with open(text, "wb") as fh:
            fh.write(unit * cnt)
    for idx in range(1000):
        path = os.path.join(src, "many", f"f{idx:04}.txt")
        if not os.path.exists(path):
            with open(path, "w") as fh:
                fh.write(f"small file {idx} payload lorem ipsum dolor sit amet\n")


def make_small(src):
    os.makedirs(src, exist_ok=True)
    for idx in range(5000):
        sub = os.path.join(src, f"d{idx % 50:02}")
        os.makedirs(sub, exist_ok=True)
        with open(os.path.join(sub, f"f{idx:05}.txt"), "w") as fh:
            fh.write(f"file {idx} " + "x" * 2000 + "\n")


def start_server(src, work):
    """Starts a server and reads its log file so a full pipe cannot stall it."""
    log_path = os.path.join(work, f"serve-{time.time_ns()}.log")
    log_fh = open(log_path, "w")
    proc = subprocess.Popen(
        [
            MSYNC,
            "serve",
            "--insecure-dev-secret",
            "--no-gitignore",
            "--listen",
            "127.0.0.1:0",
            src,
        ],
        stdout=log_fh,
        stderr=subprocess.STDOUT,
        text=True,
    )
    log_fh.close()
    reader = open(log_path, "r", errors="replace")
    deadline = time.monotonic() + 10
    try:
        while time.monotonic() < deadline:
            line = reader.readline()
            if not line:
                if proc.poll() is not None:
                    break
                time.sleep(0.02)
                continue
            match = re.search(r"listening on ([^ ]+)", line)
            if match:
                return proc, match.group(1)
    finally:
        reader.close()
    proc.kill()
    raise SystemExit(f"msync serve did not report a listening address (log: {log_path})")


def msync_cmd(addr, dst, json_out=False):
    cmd = [MSYNC, "sync", "--insecure-dev-secret", "--no-gitignore"]
    if json_out:
        cmd.append("--json")
    else:
        cmd.append("-q")
    cmd += [dst, addr]
    return cmd


def rsync_cmd(src, dst, delta=False):
    cmd = [RSYNC, "-a", "--delete", EXCLUDE]
    if delta:
        # Default 1-second mtime granularity misses our sub-second rewrites;
        # a negative modify-window compares nanoseconds instead.
        cmd += ["--no-whole-file", "--modify-window=-1"]
    cmd += [src + "/", dst + "/"]
    return cmd


def bytes_of_tree(root):
    return sum(
        os.path.getsize(os.path.join(base, name))
        for base, _dirs, files in os.walk(root)
        for name in files
        if ".msync" not in os.path.relpath(os.path.join(base, name), root).split(os.sep)
    )


def verify(actual, expected, tag):
    if fingerprint(actual) != expected:
        raise SystemExit(f"{tag}: parity mismatch")


def parse_msync_json(out):
    line = out.strip().splitlines()[-1] if out.strip() else "{}"
    try:
        return json.loads(line)
    except json.JSONDecodeError:
        return {}


def run_fresh(name, src, dst_msync, dst_rsync, server_addr, runs, msync_opt=None):
    total = bytes_of_tree(src)
    expected = fingerprint(src)
    result = {"name": name, "payload_mib": total / (1024 * 1024), "msync": [], "rsync": []}
    for run in range(runs):
        reset(dst_msync)
        sec, rss, out = timed(msync_cmd(server_addr, dst_msync, json_out=True))
        verify(dst_msync, expected, f"{name}/msync")
        stat = parse_msync_json(out)
        result["msync"].append(
            {
                "sec": sec,
                "rss": rss,
                "wire_bytes": stat.get("wire_bytes"),
                "reused_bytes": stat.get("reused_bytes"),
            }
        )

        reset(dst_rsync)
        sec, rss, _ = timed(rsync_cmd(src, dst_rsync))
        verify(dst_rsync, expected, f"{name}/rsync")
        result["rsync"].append({"sec": sec, "rss": rss})
        print(f"{name}: run {run + 1}/{runs}", file=sys.stderr)
    return result


def summarize(result):
    for tool in ("msync", "rsync"):
        samples = [item["sec"] for item in result[tool]]
        result[tool + "_median"] = statistics.median(samples)
        result[tool + "_cold"] = samples[0]
        result[tool + "_mib_s"] = result["payload_mib"] / result[tool + "_median"]
        result[tool + "_rss"] = max(item["rss"] for item in result[tool])
    result["ratio"] = result["rsync_median"] / result["msync_median"]
    return result


def run_incremental(src, dst_msync, dst_rsync, server_addr, runs):
    expected = fingerprint(src)
    # Both destinations are already in sync; mutate 1 MiB in the middle of
    # rand.bin and a small slice of text.bin on the source side.
    rand = os.path.join(src, "rand.bin")
    with open(rand, "r+b") as fh:
        fh.seek(256 * 1024 * 1024)
        fh.write(os.urandom(1024 * 1024))
    text = os.path.join(src, "text.bin")
    with open(text, "r+b") as fh:
        fh.seek(64 * 1024 * 1024)
        fh.write(os.urandom(4096))
    expected = fingerprint(src)
    result = {"name": "incr-large", "payload_mib": 1.0, "msync": [], "rsync": []}
    for run in range(runs):
        sec, rss, out = timed(msync_cmd(server_addr, dst_msync, json_out=True))
        verify(dst_msync, expected, "incr-large/msync")
        stat = parse_msync_json(out)
        result["msync"].append(
            {
                "sec": sec,
                "rss": rss,
                "wire_bytes": stat.get("wire_bytes"),
                "reused_bytes": stat.get("reused_bytes"),
            }
        )

        sec, rss, _ = timed(rsync_cmd(src, dst_rsync, delta=True))
        verify(dst_rsync, expected, "incr-large/rsync")
        result["rsync"].append({"sec": sec, "rss": rss})
        print(f"incr-large: run {run + 1}/{runs}", file=sys.stderr)
        # Re-mutate a different 1 MiB region for the next run so the delta is
        # never already applied.
        if run + 1 < runs:
            with open(rand, "r+b") as fh:
                fh.seek((256 + 128 * run) * 1024 * 1024)
                fh.write(os.urandom(1024 * 1024))
            expected = fingerprint(src)
    return summarize(result)


def pick_largest_file(root):
    best = None
    best_size = -1
    for base, _dirs, files in os.walk(root):
        for name in files:
            path = os.path.join(base, name)
            rel = os.path.relpath(path, root)
            if rel.split(os.sep, 1)[0] == ".msync":
                continue
            if os.path.getsize(path) > best_size:
                best_size = os.path.getsize(path)
                best = path
    if best is None or best_size < 8192:
        raise SystemExit(f"{root}: no file large enough for an incremental probe")
    return best, best_size


def run_incremental_corpus(label, src, dst_msync, dst_rsync, server_addr, runs):
    """Rewrites 4 KiB inside the largest file, repeated with distinct offsets."""
    path, size = pick_largest_file(src)
    result = {"name": f"{label}-incr", "payload_mib": 0.004, "msync": [], "rsync": []}
    for run in range(runs):
        offset = (size // 2 + run * 65536) % max(size - 4096, 1)
        with open(path, "r+b") as fh:
            fh.seek(offset)
            fh.write(os.urandom(4096))
        expected = fingerprint(src)
        sec, rss, out = timed(msync_cmd(server_addr, dst_msync, json_out=True))
        verify(dst_msync, expected, "incr-real/msync")
        stat = parse_msync_json(out)
        result["msync"].append(
            {
                "sec": sec,
                "rss": rss,
                "wire_bytes": stat.get("wire_bytes"),
                "reused_bytes": stat.get("reused_bytes"),
            }
        )
        sec, rss, _ = timed(rsync_cmd(src, dst_rsync, delta=True))
        verify(dst_rsync, expected, "incr-real/rsync")
        result["rsync"].append({"sec": sec, "rss": rss})
        print(f"{label}-incr: run {run + 1}/{runs}", file=sys.stderr)
    return summarize(result)


def run_corpus(label, src, work, runs):
    dst_msync = os.path.join(work, "dst_msync")
    dst_rsync = os.path.join(work, "dst_rsync")
    server, addr = start_server(src, work)
    try:
        fresh = run_fresh(f"{label}-fresh", src, dst_msync, dst_rsync, addr, runs)
        fresh["file_cnt"] = sum(len(files) for _b, _d, files in os.walk(src))
    finally:
        server.terminate()
        server.wait(timeout=10)

    # Re-open a warm server for the repeated delta probes; the destinations are
    # already in sync from the fresh pass.
    server, addr = start_server(src, work)
    try:
        incr = run_incremental_corpus(label, src, dst_msync, dst_rsync, addr, runs)
    finally:
        server.terminate()
        server.wait(timeout=10)
    return summarize(fresh), incr


def markdown(result_li, args):
    lines = [
        "| 场景 | 数据量 | msync 中位耗时 | msync 吞吐 | rsync 中位耗时 | rsync 吞吐 | msync/rsync |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for item in result_li:
        lines.append(
            f"| {item['name']} | {item['payload_mib']:.1f} MiB | "
            f"{item['msync_median'] * 1000:.0f} ms | {item['msync_mib_s']:.1f} MiB/s | "
            f"{item['rsync_median'] * 1000:.0f} ms | {item['rsync_mib_s']:.1f} MiB/s | "
            f"{item['ratio']:.2f}x |"
        )
    lines.append("")
    lines.append("| 场景 | msync 首次(冷缓存) | msync 稳态中位 | msync 峰值 RSS | rsync 峰值 RSS |")
    lines.append("| --- | ---: | ---: | ---: | ---: |")
    for item in result_li:
        lines.append(
            f"| {item['name']} | {item['msync_cold'] * 1000:.0f} ms | "
            f"{item['msync_median'] * 1000:.0f} ms | {item['msync_rss']:.1f} MiB | "
            f"{item['rsync_rss']:.1f} MiB |"
        )
    lines.append("")
    lines.append(f"host: {sys.platform}/{os.uname().machine}, runs={args.runs}, cpu={os.cpu_count()}")
    return "\n".join(lines)


def main():
    # Debug logs dominate small-file timings and can fill pipes; keep the
    # benchmark quiet unless the caller explicitly asks for another level.
    os.environ["RUST_LOG"] = os.environ.get("MSYNC_BENCH_RUST_LOG", "warn")
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", default="/var/tmp/msync-rsync-report")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--json-out", default="")
    parser.add_argument(
        "--corpus",
        action="append",
        default=[],
        metavar="LABEL=PATH",
        help="add a real directory corpus (fresh + 4 KiB incremental)",
    )
    parser.add_argument("--no-synthetic", action="store_true")
    args = parser.parse_args()
    if not RSYNC:
        raise SystemExit("rsync not found")
    if not os.path.exists(MSYNC):
        raise SystemExit(f"msync binary not found: {MSYNC} (run cargo build --release -p msync)")

    work = args.work
    dst_msync = os.path.join(work, "dst_msync")
    dst_rsync = os.path.join(work, "dst_rsync")
    os.makedirs(work, exist_ok=True)

    result_li = []
    if not args.no_synthetic:
        large_src = os.path.join(work, "large", "src")
        small_src = os.path.join(work, "small", "src")
        make_large(large_src)
        make_small(small_src)
        server, addr = start_server(large_src, work)
        try:
            result_li.append(summarize(run_fresh("fresh-large", large_src, dst_msync, dst_rsync, addr, args.runs)))
            # Warm both destinations for the incremental pass.
            reset(dst_msync)
            reset(dst_rsync)
            sh(msync_cmd(addr, dst_msync), capture=True)
            sh(rsync_cmd(large_src, dst_rsync), capture=True)
            result_li.append(run_incremental(large_src, dst_msync, dst_rsync, addr, args.runs))
        finally:
            server.terminate()
            server.wait(timeout=10)

        # Small-file scenario needs its own server root.
        server, addr = start_server(small_src, work)
        try:
            result_li.append(summarize(run_fresh("fresh-small", small_src, dst_msync, dst_rsync, addr, args.runs)))
        finally:
            server.terminate()
            server.wait(timeout=10)

    real_li = []
    for spec in args.corpus:
        if "=" not in spec:
            raise SystemExit(f"--corpus expects LABEL=PATH, got {spec}")
        label, path = spec.split("=", 1)
        fresh, incr = run_corpus(label, path, work, args.runs)
        real_li.extend([fresh, incr])

    all_li = result_li + real_li
    print(markdown(all_li, args))
    if args.json_out:
        with open(args.json_out, "w") as fh:
            json.dump(all_li, fh, indent=2)


if __name__ == "__main__":
    main()
