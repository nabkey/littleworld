#!/usr/bin/env python3
"""Check the crate architecture: which crates may depend on which.

- Internal edges must match RULES: the sim and wire types depend on nothing of ours,
  the viewer compiles only tank-proto, and so on.
- The pure crates (no IO, no async) may use only the external crates in PURE_EXTERNAL.
  Dev-dependencies are not restricted.
- Every crate opts into the workspace lints, and each deterministic crate's clippy.toml
  bans at least everything crates/pure.clippy.toml bans (it may ban more, as tank-brain
  bans the World).

A new crate, or a new edge, means editing this file on purpose: that is the point.
Run from anywhere: `python3 scripts/arch_check.py`.
"""

import json
import os
import tomllib
import subprocess
import sys

# crate -> internal crates it may depend on (normal dependencies).
RULES = {
    "tank-proto": set(),
    "tank-sim": set(),
    "tank-brain": {"tank-sim"},
    "tank-probe": {"tank-sim", "tank-brain"},
    "tank-observe": {"tank-sim", "tank-proto"},
    "tank-server": {"tank-sim", "tank-brain", "tank-observe", "tank-proto", "tank-probe"},
    "tank-viewer": {"tank-proto"},
    # Browser (wasm) bindings over the pure crates.
    "tank-lab": {"tank-sim", "tank-brain", "tank-probe"},
    "tank-cli": {
        "tank-sim",
        "tank-brain",
        "tank-observe",
        "tank-proto",
        "tank-probe",
        "tank-server",
    },
}

# Pure crates: the only external crates they may depend on.
PURE_EXTERNAL = {
    "tank-proto": {"serde", "postcard"},
    "tank-sim": {"serde", "toml", "rayon"},
    "tank-brain": {"serde", "postcard", "rayon"},
    "tank-observe": {"serde"},
    "tank-probe": {"serde"},
}

# Crates whose clippy.toml must include the shared determinism bans.
DETERMINISTIC = {"tank-sim", "tank-brain", "tank-observe", "tank-probe"}


def bans(path: str) -> set[tuple[str, str]]:
    """The (kind, path) pairs a clippy.toml disallows."""
    with open(path, "rb") as f:
        cfg = tomllib.load(f)
    return {
        (kind, entry["path"] if isinstance(entry, dict) else entry)
        for kind in ("disallowed-types", "disallowed-methods")
        for entry in cfg.get(kind, [])
    }


def main() -> int:
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    meta = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--no-deps"],
            cwd=root,
            check=True,
            capture_output=True,
            text=True,
        ).stdout
    )
    members = {p["name"]: p for p in meta["packages"]}
    errors = []

    for name in sorted(set(members) - set(RULES)):
        errors.append(f"{name}: new crate; add it to RULES in scripts/arch_check.py")
    for name in sorted(set(RULES) - set(members)):
        errors.append(f"{name}: listed in RULES but no longer in the workspace")

    for name, pkg in sorted(members.items()):
        if name not in RULES:
            continue
        normal = [d for d in pkg["dependencies"] if d["kind"] is None]
        for dep in sorted({d["name"] for d in normal}):
            if dep in members:
                if dep not in RULES[name]:
                    errors.append(f"{name} -> {dep}: internal dependency not allowed")
            elif name in PURE_EXTERNAL and dep not in PURE_EXTERNAL[name]:
                errors.append(
                    f"{name} -> {dep}: pure crate may not use this external crate"
                )

        crate_dir = os.path.dirname(pkg["manifest_path"])
        with open(pkg["manifest_path"], encoding="utf-8") as f:
            manifest = f.read()
        if "[lints]\nworkspace = true" not in manifest:
            errors.append(f"{name}: Cargo.toml lacks `[lints] workspace = true`")

        if name in DETERMINISTIC:
            cfg = os.path.join(crate_dir, "clippy.toml")
            if not os.path.exists(cfg):
                errors.append(f"{name}: needs a clippy.toml (link crates/pure.clippy.toml)")
            else:
                shared = bans(os.path.join(root, "crates", "pure.clippy.toml"))
                for kind, path in sorted(shared - bans(cfg)):
                    errors.append(f"{name}: clippy.toml is missing {kind} {path}")

    for e in errors:
        print(f"arch_check: {e}", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
