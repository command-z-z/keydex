"""Collect license files for locked dependencies used by this release build."""

import json
from pathlib import Path
import subprocess


def main():
    rustc = subprocess.check_output(["rustc", "-vV"], text=True)
    host = next(
        line.split()[1] for line in rustc.splitlines() if line.startswith("host:")
    )
    deps = json.loads(
        subprocess.check_output(
            [
                "cargo",
                "metadata",
                "--format-version=1",
                "--offline",
                "--locked",
                "--filter-platform",
                host,
            ],
        )
    )
    groups = {}
    for package in sorted(deps["packages"], key=lambda p: (p["name"], p["version"])):
        if package["id"] in deps["workspace_members"]:
            continue
        root = Path(package["manifest_path"]).parent
        label = f"{package['name']} {package['version']} ({package['license']})"
        files = [
            f
            for f in sorted(root.iterdir())
            if f.is_file()
            and f.name.upper().startswith(
                ("LICENSE", "COPYING", "NOTICE", "COPYRIGHT", "UNLICENSE")
            )
        ]
        if not files or not package["license"]:
            raise SystemExit(f"Review the licensing for {label} before packaging")
        for file in files:
            text = file.read_text(encoding="utf-8").strip()
            groups.setdefault(text, []).append(f"{label} / {file.name}")

    print("Keydex — Rust dependencies, including build dependencies")
    print("Identical notices are grouped. See Cargo.lock in the source release.")
    for text, labels in groups.items():
        print("\n" + "=" * 72)
        print(*labels, sep="\n")
        print("\n" + text)


if __name__ == "__main__":
    main()
