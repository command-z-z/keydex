#!/usr/bin/env python3
"""Benchmark end-to-end hint CLI calls with no access to a live desktop."""

import argparse
import json
import math
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

SIZES = (50, 512, 1_000, 5_000)
FILTERS = ((), ("--search", "sz"), ("--text", "sz"))
LIMIT = 512


def environment(home):
    # The child's only helper is this mock. No inherited session socket,
    # desktop, accessibility bus, screenshot program or personal settings.
    helper = home / "hyprctl"
    helper.write_text("""#!/bin/sh
case "$*" in
  "-j monitors") echo '[{"name":"TEST","x":0,"y":0,"width":3840,"height":2160,"scale":1,"transform":0,"focused":true}]' ;;
  "-j activewindow") echo '{}' ;;
  *) exit 1 ;;
esac
""")
    helper.chmod(0o700)
    return dict(HOME=str(home), XDG_CONFIG_HOME=str(home), XDG_RUNTIME_DIR=str(home),
                PATH=str(home), LC_ALL="C.UTF-8")


def dataset(n):
    # Keep a match at the bottom of each screen, including beyond slot 512.
    return [
        dict(x=i % 100 * 38, y=i // 100 * 42, width=28, height=24, role="button",
             title=("设置" if i % 10 == 0 or i == n - 1 else "项目") + str(i))
        for i in range(n)
    ]


def check(output, expected):
    result = json.loads(output)
    if result["output"] != "TEST" or result["mode"] != "hints":
        raise ValueError("unexpected output or mode")
    hints = result["hints"]
    if len(hints) > LIMIT or len(hints) != len(expected):
        raise ValueError(f"got {len(hints)} hints, expected {len(expected)}")
    codes = sorted(h["label"] for h in hints)
    if any(not c for c in codes) or any(b.startswith(a) for a, b in zip(codes, codes[1:])):
        raise ValueError("empty, duplicate or conflicting hint labels")
    for hit, item in zip(hints, expected):
        if any(hit[k] != v for k, v in item.items()):
            raise ValueError(f"unexpected hint {hit!r}, expected {item!r}")


def measure(binary, baseline, env, runs, warmup):
    header = ["targets", "filter"]
    engines = [("candidate", binary)]
    if baseline:
        engines.insert(0, ("1.0.0", baseline))
    for name, _ in engines:
        header.extend([name + " hits", name + " median / p95 ms"])
    print("| " + " | ".join(header) + " |")
    print("|" + " --- |" * len(header))
    for size in SIZES:
        items = dataset(size)
        payload = json.dumps({"hints": items}, ensure_ascii=False, separators=(",", ":")).encode()
        for flags in FILTERS:
            cases = []
            for name, exe in engines:
                # Only the optional 1.0.0 reference searched an already-capped set.
                limited = name == "1.0.0" and flags[:1] == ("--search",)
                pool = items[:LIMIT] if limited else items
                expected = [h for h in pool if not flags or h["title"].startswith("设置")][:LIMIT]
                cmd = [exe, "hints", "--targets", "-", *flags, "--dump"]
                cases.append((cmd, expected, []))
            for i in range(warmup + runs):
                # Alternate which build goes first to reduce scheduling bias.
                for cmd, expected, samples in (cases if i % 2 == 0 else reversed(cases)):
                    start = time.perf_counter_ns()
                    result = subprocess.run(cmd, env=env, input=payload, capture_output=True,
                                            timeout=15, check=True)
                    elapsed = (time.perf_counter_ns() - start) / 1_000_000
                    check(result.stdout, expected)
                    if i >= warmup:
                        samples.append(elapsed)
            row = [str(size), " ".join(flags) or "all"]
            for _, expected, samples in cases:
                p95 = sorted(samples)[math.ceil(0.95 * runs) - 1]
                row.extend([str(len(expected)), f"{statistics.median(samples):.2f} / {p95:.2f}"])
            print("| " + " | ".join(row) + " |", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="?", type=Path, default=Path("target/release/keydex"))
    parser.add_argument("--baseline-1-0-0", metavar="PATH", type=Path, dest="baseline",
                        help="also measure a 1.0.0 binary with its known search truncation")
    parser.add_argument("--runs", type=int, default=31)
    parser.add_argument("--warmup", type=int, default=3)
    args = parser.parse_args()
    if args.runs < 1 or args.warmup < 0:
        parser.error("use --runs >= 1 and --warmup >= 0")
    print(f"warmup {args.warmup}, measured runs {args.runs} per case")
    with tempfile.TemporaryDirectory(prefix="keydex-perf-") as tmp:
        env = environment(Path(tmp))
        baseline = args.baseline.resolve(strict=True) if args.baseline else None
        measure(args.binary.resolve(strict=True), baseline, env, args.runs, args.warmup)


if __name__ == "__main__":
    main()
