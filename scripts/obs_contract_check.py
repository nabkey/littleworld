#!/usr/bin/env python3
"""Check the observation-channel & fast-path skip contract in tank-brain.

Prevents silent empty-tile blindness (like skipping landscape fields under
`if tile[CH_OCCUPIED] > 0.5`) by enforcing two rules on non-test code in
`crates/tank-brain/src/`:

1. No raw `CH_*` range splits (`..CH_` or `CH_... ..`): tile encoders must
   iterate `TILE_ENV_RANGES` / `TILE_OCC_RANGES` exported by `tank_sim::observe`
   (which are compile-time verified to partition `0..TILE_CHANNELS`).
2. Every `if` gating on `CH_OCCUPIED` must either verify its skipped invariant
   with a `debug_assert` in its `else` branch, or be explicitly annotated with
   `// semantic-guard:` explaining why non-zero skipped channels are not a fast-path.

Run from anywhere: `python3 scripts/obs_contract_check.py`.
"""

import os
import re
import sys

RAW_CH_RANGE = re.compile(r"(\.\.\s*=?\s*CH_[A-Z0-9_]+|CH_[A-Z0-9_]+\s*\.\.)")
IF_CH_OCCUPIED = re.compile(r"\bif\b[^\n]*\bCH_OCCUPIED\b")


def strip_test_tail(lines: list[str]) -> list[str]:
    """Drop inline `#[cfg(test)]` modules at the bottom of a file."""
    out = []
    for line in lines:
        if re.match(r"^\s*#\[cfg\(test\)\]", line):
            break
        out.append(line)
    return out


def else_block_has_debug_assert(lines: list[str], start_idx: int) -> bool:
    """Given the line index of `if ... CH_OCCUPIED ... {`, check if its matching
    `else { ... }` contains a `debug_assert`."""
    depth = 0
    seen_open = False
    for i in range(start_idx, len(lines)):
        code = lines[i].split("//", 1)[0]
        for pos, ch in enumerate(code):
            if ch == "{":
                depth += 1
                seen_open = True
            elif ch == "}":
                depth -= 1
                if seen_open and depth == 0:
                    tail = code[pos + 1 :]
                    else_idx = None
                    if re.search(r"\belse\b", tail):
                        else_idx = i
                    elif i + 1 < len(lines) and re.match(r"^\s*else\b", lines[i + 1]):
                        else_idx = i + 1
                    if else_idx is None:
                        return False
                    edepth = 0
                    eseen = False
                    for j in range(else_idx, len(lines)):
                        ecode = tail if j == i else lines[j].split("//", 1)[0]
                        if "debug_assert" in ecode:
                            return True
                        for ech in ecode:
                            if ech == "{":
                                edepth += 1
                                eseen = True
                            elif ech == "}":
                                edepth -= 1
                                if eseen and edepth == 0:
                                    return False
                    return False
    return False


def main() -> int:
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    src_dir = os.path.join(root, "crates", "tank-brain", "src")
    errors = []

    for dirpath, _, filenames in sorted(os.walk(src_dir)):
        for fname in sorted(filenames):
            if not fname.endswith(".rs"):
                continue
            if fname == "tests.rs" or fname.endswith("_tests.rs"):
                continue
            path = os.path.join(dirpath, fname)
            rel = os.path.relpath(path, root)
            with open(path, encoding="utf-8") as f:
                lines = strip_test_tail(f.readlines())

            for idx, line in enumerate(lines):
                code = line.split("//", 1)[0]
                if RAW_CH_RANGE.search(code):
                    errors.append(
                        f"{rel}:{idx + 1}: raw `CH_*` range split; use TILE_ENV_RANGES / "
                        f"TILE_OCC_RANGES from tank_sim::observe"
                    )
                if IF_CH_OCCUPIED.search(code):
                    prev = lines[idx - 1] if idx > 0 else ""
                    if "semantic-guard:" in line or "semantic-guard:" in prev:
                        continue
                    if not else_block_has_debug_assert(lines, idx):
                        errors.append(
                            f"{rel}:{idx + 1}: `if` gating on CH_OCCUPIED must have a "
                            f"`debug_assert` in its `else` branch (or a `// semantic-guard:` comment)"
                        )

    for e in errors:
        print(f"obs_contract_check: {e}", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
