#!/usr/bin/env python3
"""Exercise the real CLI with deterministic screen geometry and OCR boxes."""

from pathlib import Path
import json
import subprocess
import sys
import tempfile
import unittest

exe = Path(sys.argv.pop(1) if len(sys.argv) > 1 else "target/debug/keydex").resolve()


class Detection(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.env = dict(
            HOME=tmp.name, XDG_RUNTIME_DIR=tmp.name, PATH=tmp.name + ":/usr/bin"
        )
        self.cfg = root / ".config/keydex/config.toml"
        self.cfg.parent.mkdir(parents=True)

        def helper(name, script):
            program = root / name
            program.write_text("#!/usr/bin/python3\nimport os, sys\n" + script)
            program.chmod(0o700)

        helper(
            "hyprctl",
            """print('[{"name":"TEST","x":-300,"y":10,"width":300,"height":150,"scale":1,"transform":0,"focused":true}]' if sys.argv[-1]=="monitors" else os.environ.get("ACTIVE","{}"))""",
        )
        helper(
            "grim",
            r"""
w,h=300,150
if "-g" in sys.argv:
    bounds=sys.argv[sys.argv.index("-g")+1]
    assert bounds=="-280,20 200x100", bounds
    w,h=200,100
rgb=bytearray(w*h*3)
if "SHAPES" in os.environ:
    for a,b in ((15,104),(162,192)):
        for y in range(34,67):
            for x in range(a,b):
                if y in (34,66) or x in (a,b-1):
                    rgb[(y*w+x)*3]=230
sys.stdout.buffer.write(f"P6\n{w} {h}\n255\n".encode()+rgb)
""",
        )
        helper(
            "tesseract",
            r"""
sys.stdin.buffer.read()
print("level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext")
print(os.environ["TSV"])
""",
        )
        self.env["TSV"] = (
            "5\t1\t1\t1\t1\t1\t20\t40\t80\t20\t98\tDelete\n5\t1\t2\t1\t1\t1\t108\t40\t28\t20\t98\tNo"
        )

    def cli(self, *args):
        return subprocess.run(
            [exe, *args], env=self.env, text=True, capture_output=True, timeout=5
        )

    def dump(self, *args):
        result = self.cli(*args, "--dump")
        self.assertEqual(result.returncode, 0, result.stderr)
        return json.loads(result.stdout)

    def test_separate_click_targets_even_on_same_ocr_line(self):
        original = self.env["TSV"]
        for flag in ("--search", "--text"):
            for block in (2, 1):
                self.env["TSV"] = original.replace("5\t1\t2\t", f"5\t1\t{block}\t")
                items = self.dump("hints", "--strategy", "vision", flag, "No")["hints"]
                self.assertEqual(
                    [(i["title"], i["x"] + i["width"] // 2) for i in items],
                    [("No", -178)],
                )

    def test_chinese_blocks_not_joined_across_buttons(self):
        self.env["TSV"] = (
            "5\t1\t1\t1\t1\t1\t20\t40\t20\t20\t98\t设\n5\t1\t1\t1\t1\t2\t40\t40\t20\t20\t98\t置\n5\t1\t2\t1\t1\t1\t61\t40\t20\t20\t98\t关"
        )
        items = self.dump("hints", "--strategy", "vision", "--search", "sz")["hints"]
        self.assertEqual([i["title"] for i in items], ["设置"])

    def test_role_never_returns_grid_fallback(self):
        result = self.dump("hints", "--role", "button")
        self.assertEqual((result["mode"], len(result["hints"])), ("hints", 0))
        self.assertEqual(self.dump("hints")["mode"], "grid")

    def test_visual_roles_use_the_correct_detector_ignore_case(self):
        self.env["SHAPES"] = "yes"
        self.assertEqual(
            [t["title"] for t in self.dump("hints", "--role", "TEXT")["hints"]],
            ["Delete", "No"],
        )
        self.assertEqual(len(self.dump("hints", "--role", "CONTOUR")["hints"]), 2)
        self.assertEqual(self.dump("hints", "--role", "button")["hints"], [])

    def test_scoped_capture_preserves_global_origin(self):
        self.env["ACTIVE"] = (
            '{"pid":55,"address":"0x20","at":[-280,20],"size":[200,100]}'
        )
        for mode, collection in (
            (["vim"], "words"),
            (["hints", "--strategy", "vision"], "hints"),
        ):
            for scope, x, y in (
                ("window", -260, 60),
                ("screen", -280, 50),
                ("auto", -260, 60),
            ):
                first = self.dump(*mode, "--capture-scope", scope)[collection][0]
                self.assertEqual((first["x"], first["y"]), (x, y))
        del self.env["ACTIVE"]
        self.assertNotEqual(
            self.cli("vim", "--capture-scope", "window", "--dump").returncode, 0
        )

    def test_segment_finds_icon_without_duplicate_word_border(self):
        self.env["SHAPES"] = "yes"
        targets = self.dump("hints", "--strategy", "segment")["hints"]
        self.assertEqual(
            sorted(i["role"] for i in targets), ["contour", "text", "text"]
        )
        icon = next(i for i in targets if i["role"] == "contour")
        self.assertGreater(icon["x"], -150)

    def test_profile_and_cli_override_capture_and_confidence(self):
        self.env["ACTIVE"] = (
            '{"pid":55,"address":"0x20","at":[-280,20],"size":[200,100],"class":"editor"}'
        )
        self.cfg.write_text(
            '[hints]\ncapture_scope="window"\nmin_confidence=99\n[apps.editor.hints]\ncapture_scope="screen"\n'
        )
        self.assertEqual(self.dump("hints", "--strategy", "vision")["hints"], [])
        self.assertEqual(
            self.dump("hints", "--strategy", "vision", "--min-confidence", "50")[
                "hints"
            ][0]["x"],
            -280,
        )
        self.assertEqual(
            self.dump(
                "hints",
                "--strategy",
                "vision",
                "--min-confidence",
                "50",
                "--capture-scope",
                "window",
            )["hints"][0]["x"],
            -260,
        )

    def test_custom_grid_keys(self):
        self.cfg.write_text(
            '[grid]\nrow_keys="ab"\ncolumn_keys="qwe"\n[recursive_grid]\nkeys="qweasdzxc"\n'
        )
        self.assertEqual(
            [i["label"] for i in self.dump("grid")["hints"]],
            ["AQ", "AW", "AE", "BQ", "BW", "BE"],
        )
        self.assertEqual(self.dump("recursive_grid")["hints"][0]["label"], "Q")
        self.cfg.write_text('[grid]\nrow_keys="aa"\n')
        self.assertNotEqual(self.cli("config", "check").returncode, 0)


if __name__ == "__main__":
    unittest.main()
