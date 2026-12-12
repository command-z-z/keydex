"""Check documented hotkeys, local links and release URLs before packaging."""

from pathlib import Path
import re

root = Path(__file__).resolve().parents[1]
version = re.search(r'^version = "(.*?)"', (root / "Cargo.toml").read_text(), re.M)[1]
lua = (root / "examples/hyprland.lua").read_text()
bindings = {}
for chord, args in re.findall(
    r'hl\.bind\("([^"]+)".*?keydex \.\. " toggle ([^"]+)"', lua
):
    key = chord.lower().replace(" ", "").replace("slash", "/").replace("period", ".")
    assert key not in bindings, f"Duplicate shortcut {key}"
    bindings[key] = f"keydex {args}"

assert len(bindings) == 16
for filename, section, alternate in [
    ("README.md", "Shortcuts", "[简体中文](README.zh-CN.md)"),
    ("README.zh-CN.md", "快捷键", "[English](README.md)"),
]:
    path = root / filename
    text = path.read_text()
    assert f"## {section}\n" in text and alternate in text, filename
    rows = re.findall(
        r"^\| `(Super\+[^`]+)` \| [^|]+ \| `(keydex [^`]+)` \|$", text, re.M
    )
    actual = {chord.lower(): command for chord, command in rows}
    assert len(rows) == len(bindings) and actual == bindings, (
        path,
        actual.items() ^ bindings.items(),
    )
    assert f"releases/download/v{version}" in text
    assert f"keydex-{version}-linux-x86_64.tar.gz" in text
    for item in re.findall(r"\]\(([^)]+)\)", text):
        if item.startswith("#"):
            assert f"## {item[1:]}\n" in text.lower(), item
        elif not item.startswith("https://"):
            assert (root / item).is_file(), item
    print(f"{path.name} matches the {len(rows)} Hyprland bindings and v{version}.")
