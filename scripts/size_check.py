#!/usr/bin/env python3
"""File-size ratchet for Rust sources.

- A `.rs` file under crates/ may be at most LIMIT lines.
- Files already over LIMIT are listed in scripts/size_baseline.txt with their allowed
  length. They may shrink but not grow.
- `--tighten` lowers each baseline entry to the file's current length and drops files
  that are now within LIMIT or gone. It never raises a number.

If a big file really must grow, split it first. Raising its number in the baseline by
hand is allowed, but it shows in the diff and should be explained in the commit message.
"""

import os
import sys

LIMIT = 800
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASELINE = os.path.join(ROOT, "scripts", "size_baseline.txt")
HEADER = (
    "# Rust files allowed over the size limit, and their maximum line counts.\n"
    "# Lower with `python3 scripts/size_check.py --tighten`.\n"
)


def line_counts() -> dict[str, int]:
    counts = {}
    for dirpath, dirnames, filenames in os.walk(os.path.join(ROOT, "crates")):
        dirnames[:] = [d for d in dirnames if d not in ("target", "dist")]
        for f in filenames:
            if f.endswith(".rs"):
                path = os.path.join(dirpath, f)
                with open(path, encoding="utf-8") as fh:
                    counts[os.path.relpath(path, ROOT)] = sum(1 for _ in fh)
    return counts


def read_baseline() -> dict[str, int]:
    base = {}
    if os.path.exists(BASELINE):
        with open(BASELINE, encoding="utf-8") as fh:
            for line in fh:
                line = line.strip()
                if line and not line.startswith("#"):
                    n, path = line.split(maxsplit=1)
                    base[path] = int(n)
    return base


def write_baseline(base: dict[str, int]) -> None:
    with open(BASELINE, "w", encoding="utf-8") as fh:
        fh.write(HEADER)
        for path, n in sorted(base.items(), key=lambda kv: (-kv[1], kv[0])):
            fh.write(f"{n:>6} {path}\n")


def main() -> int:
    counts = line_counts()
    base = read_baseline()

    if sys.argv[1:] == ["--tighten"]:
        tightened = {
            p: min(n, counts[p])
            for p, n in base.items()
            if p in counts and counts[p] > LIMIT
        }
        write_baseline(tightened)
        return 0
    if sys.argv[1:]:
        print("usage: size_check.py [--tighten]", file=sys.stderr)
        return 2

    errors = []
    for path, n in sorted(counts.items()):
        if path in base:
            if n > base[path]:
                errors.append(
                    f"{path}: {n} lines, over its baseline of {base[path]}; split it"
                )
        elif n > LIMIT:
            errors.append(f"{path}: {n} lines, over the {LIMIT}-line limit; split it")
    for e in errors:
        print(f"size_check: {e}", file=sys.stderr)
    stale = [p for p, n in base.items() if counts.get(p, 0) < n]
    if stale and not errors:
        print(
            f"size_check: {len(stale)} file(s) shrank; "
            "run `python3 scripts/size_check.py --tighten` to lock that in"
        )
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
