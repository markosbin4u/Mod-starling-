#!/usr/bin/env python3
"""Stdlib test suite for the Starling mod workshop (`python3 tools/test_tooling.py`)."""

from __future__ import annotations

import hashlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import unittest
import zipfile
import zlib

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import ci_annotate  # noqa: E402
import native_sdk_check as nsdk  # noqa: E402
import smod  # noqa: E402


class WorkspaceCase(unittest.TestCase):
    """An isolated mini-repo with starling.json, README markers, mods/ and dist/."""

    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="smod-test-"))
        (self.tmp / "mods").mkdir()
        (self.tmp / "dist").mkdir()
        shutil.copyfile(ROOT / "starling.json", self.tmp / "starling.json")
        (self.tmp / "README.md").write_text(
            f"# Test\n\n{smod.CATALOG_START}\nold\n{smod.CATALOG_END}\n", encoding="utf-8"
        )
        self.config = smod.load_config(self.tmp)
        self.env = {**os.environ, "SMOD_REPO_ROOT": str(self.tmp)}

    def tearDown(self) -> None:
        shutil.rmtree(self.tmp, ignore_errors=True)

    def cli(self, *args: str, expect: int = 0) -> subprocess.CompletedProcess[str]:
        proc = subprocess.run(
            [sys.executable, str(ROOT / "tools" / "smod.py"), *args],
            cwd=self.tmp,
            env=self.env,
            capture_output=True,
            text=True,
        )
        if proc.returncode != expect:
            self.fail(f"smod {' '.join(args)} exited {proc.returncode} (want {expect})\n{proc.stdout}\n{proc.stderr}")
        return proc

    def copy_mod(self, mod_id: str) -> Path:
        dest = self.tmp / "mods" / mod_id
        shutil.copytree(ROOT / "mods" / mod_id, dest)
        return dest


class InfiniteTradesTests(WorkspaceCase):
    def test_shipped_mod_validates_and_builds_deterministically(self) -> None:
        project = self.copy_mod("infinite_trades")
        first = smod.build_mod(project, self.tmp / "dist", self.config)
        second = smod.build_mod(project, self.tmp / "dist2", self.config)
        self.assertEqual(first["sha256"], second["sha256"])
        self.assertEqual(first["kind"], "native")
        data = (self.tmp / "dist" / "infinite_trades.smod").read_bytes()
        with zipfile.ZipFile(io.BytesIO(data)) as zf:
            names = set(zf.namelist())
            self.assertIn("sunrise-mod.toml", names)
            self.assertIn("Cargo.toml", names)
            self.assertIn("src/lib.rs", names)
            self.assertIn("icon.png", names)
            self.assertNotIn("mod.json", names)
            self.assertNotIn(".gitignore", names)
            manifest = tomllib.loads(zf.read("sunrise-mod.toml").decode("utf-8"))
            self.assertEqual(manifest["api"], "0.2")
            self.assertEqual(manifest["capabilities"], ["registries"])
            self.assertEqual(manifest["native"]["sunrise"], self.config["target"]["commit"])
            lib = zf.read("src/lib.rs").decode("utf-8")
            self.assertIn("fn trade_with_villager(", lib)
            self.assertIn("fn entity_interact(", lib)
            self.assertIn("#[mod_api::sunrise_mod]", lib)

    def test_legacy_wrappers_match_new_cli(self) -> None:
        project = self.copy_mod("infinite_trades")
        entry = smod.build_mod(project, self.tmp / "dist", self.config)
        proc = subprocess.run(
            [
                sys.executable,
                str(ROOT / "build_smod.py"),
                "--project",
                str(project),
                "--out",
                str(self.tmp / "legacy" / "infinite_trades.smod"),
            ],
            capture_output=True,
            text=True,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(
            hashlib.sha256((self.tmp / "legacy" / "infinite_trades.smod").read_bytes()).hexdigest(),
            entry["sha256"],
        )

    def test_missing_arabic_tooltip_is_refused(self) -> None:
        project = self.copy_mod("infinite_trades")
        lang = project / "assets/infinite_trades/lang/ar_sa.json"
        table = json.loads(lang.read_text(encoding="utf-8"))
        del table["infinite_trades.settings.wandering_trader.tooltip"]
        lang.write_text(json.dumps(table, ensure_ascii=False), encoding="utf-8")
        with self.assertRaisesRegex(smod.CheckError, "ar_sa.json is missing keys"):
            smod.validate(project, self.config)

    def test_wrong_cargo_api_path_is_refused(self) -> None:
        project = self.copy_mod("infinite_trades")
        cargo = project / "Cargo.toml"
        cargo.write_text(cargo.read_text(encoding="utf-8").replace(".sunrise/sdk", "elsewhere"), encoding="utf-8")
        with self.assertRaisesRegex(smod.CheckError, "Cargo.toml must contain exact line"):
            smod.validate(project, self.config)

    def test_non_square_icon_is_refused(self) -> None:
        project = self.copy_mod("infinite_trades")
        png = bytearray((project / "icon.png").read_bytes())
        png[16:24] = struct.pack(">II", 128, 64)
        (project / "icon.png").write_bytes(png)
        with self.assertRaisesRegex(smod.CheckError, "nonzero square"):
            smod.validate(project, self.config)

    def test_pin_mismatch_warns_or_fails_with_strict_pin(self) -> None:
        project = self.copy_mod("infinite_trades")
        manifest = project / "sunrise-mod.toml"
        other = "0" * 40
        manifest.write_text(
            manifest.read_text(encoding="utf-8").replace(self.config["target"]["commit"], other),
            encoding="utf-8",
        )
        _, _, _, warnings = smod.validate(project, self.config)
        self.assertTrue(any("differs from starling.json" in w for w in warnings))
        with self.assertRaisesRegex(smod.CheckError, "differs from starling.json"):
            smod.validate(project, self.config, strict_pin=True)


class ScaffoldTests(WorkspaceCase):
    def test_native_scaffold_end_to_end(self) -> None:
        self.cli(
            "new", "quick_heal", "--name", "Quick Heal", "--type", "native",
            "--theme", "ruby", "--summary-en", "Greets joining players.", "--summary-ar", "يرحب باللاعبين.",
        )
        project = self.tmp / "mods" / "quick_heal"
        self.assertTrue((project / "icon.png").is_file())
        self.assertTrue((project / "README.md").is_file())
        self.assertFalse((project / "icon.png").stat().st_mode & 0o111)
        entry = smod.build_mod(project, self.tmp / "dist", self.config)
        data = entry["path"].read_bytes()
        with zipfile.ZipFile(io.BytesIO(data)) as zf:
            lib = zf.read("src/lib.rs").decode("utf-8")
            self.assertIn('format!("Quick Heal says hello, {player}!")', lib)
            # Starling Compile v2 `hooks_path` contract: root lib.rs -> crate::hooks.
            self.assertRegex(lib, r"#\[\s*mod_api\s*::\s*sunrise_mod\s*\]")
            cargo = tomllib.loads(zf.read("Cargo.toml").decode("utf-8"))
            self.assertEqual(cargo["dependencies"]["sunrise-mod-api"]["path"], ".sunrise/sdk/api/crates/sunrise-mod-api")

    def test_content_scaffold_end_to_end(self) -> None:
        self.cli(
            "new", "glow_decor", "--name", "Glow Decor", "--type", "content",
            "--theme", "amethyst", "--summary-en", "Adds a glowing block.", "--summary-ar", "يضيف بلوكاً مضيئاً.",
        )
        project = self.tmp / "mods" / "glow_decor"
        entry = smod.build_mod(project, self.tmp / "dist", self.config)
        self.assertEqual(entry["kind"], "content")
        self.assertEqual(entry["warnings"], [])
        with zipfile.ZipFile(io.BytesIO(entry["path"].read_bytes())) as zf:
            names = set(zf.namelist())
            self.assertNotIn("Cargo.toml", names)
            self.assertIn("data/glow_decor/sunrise/block/glowing_amethyst.json", names)
            self.assertIn("data/minecraft/tags/block/mineable/pickaxe.json", names)
            manifest = tomllib.loads(zf.read("sunrise-mod.toml").decode("utf-8"))
            self.assertNotIn("native", manifest)

    def test_content_broken_own_model_reference_is_refused(self) -> None:
        self.cli("new", "glow_decor", "--name", "Glow Decor", "--type", "content")
        bs = self.tmp / "mods/glow_decor/assets/glow_decor/blockstates/glowing_amethyst.json"
        bs.write_text(bs.read_text(encoding="utf-8").replace("block/glowing_amethyst", "block/missing"), encoding="utf-8")
        with self.assertRaisesRegex(smod.CheckError, "unresolved own reference 'glow_decor:block/missing'"):
            smod.validate(self.tmp / "mods" / "glow_decor", self.config)

    def test_content_missing_arabic_block_key_is_refused(self) -> None:
        self.cli("new", "glow_decor", "--name", "Glow Decor", "--type", "content")
        ar = self.tmp / "mods/glow_decor/assets/glow_decor/lang/ar_sa.json"
        ar.write_text("{}", encoding="utf-8")
        with self.assertRaisesRegex(smod.CheckError, "ar_sa.json is missing keys: block.glow_decor.glowing_amethyst"):
            smod.validate(self.tmp / "mods" / "glow_decor", self.config)

    def test_two_mods_catalog_is_idempotent(self) -> None:
        self.cli("new", "alpha_mod", "--name", "Alpha", "--type", "native")
        self.cli("new", "beta_blocks", "--name", "Beta Blocks", "--type", "content")
        self.cli("build", "--all")
        self.cli("catalog")
        self.cli("catalog", "--check")
        catalog = json.loads((self.tmp / "dist" / "mods.json").read_text(encoding="utf-8"))
        self.assertEqual(catalog["count"], 2)
        self.assertEqual([m["id"] for m in catalog["mods"]], ["alpha_mod", "beta_blocks"])
        for m in catalog["mods"]:
            self.assertTrue(m["download"].endswith(f"/dist/{m['id']}.smod"))
            self.assertRegex(m["sha256"], r"^[0-9a-f]{64}$")
            self.assertTrue(m["features"], f"{m['id']} should expose catalog highlights")
        readme = (self.tmp / "README.md").read_text(encoding="utf-8")
        self.assertIn("| | Mod | Type | Version | Status | Download |", readme)
        self.assertNotRegex(readme, r"[\u0600-\u06ff]")
        # Make MODS.md stale: --check must fail.
        (self.tmp / "MODS.md").write_text("stale\n", encoding="utf-8")
        self.cli("catalog", "--check", expect=1)

    def test_duplicate_scaffold_refused_without_force(self) -> None:
        self.cli("new", "alpha_mod", "--name", "Alpha")
        self.cli("new", "alpha_mod", "--name", "Alpha", expect=1)

    def test_invalid_id_refused(self) -> None:
        self.cli("new", "Bad-Name", "--name", "Bad", expect=1)
        self.cli("new", "_leading", "--name", "Leading", "--type", "native", expect=1)
        self.cli("new", "9native", "--name", "Nine", "--type", "native")  # smod-9native starts with [a-z0-9]

    def test_catalog_detects_stale_smod_and_self_heals(self) -> None:
        self.cli("new", "alpha_mod", "--name", "Alpha", "--type", "native")
        self.cli("catalog")
        self.cli("catalog", "--check")
        self.assertTrue((self.tmp / "dist" / "alpha_mod.smod").is_file())
        # Source edit without rebuilding: --check must flag dist/alpha_mod.smod.
        lib = self.tmp / "mods" / "alpha_mod" / "src" / "lib.rs"
        lib.write_text(lib.read_text(encoding="utf-8") + "\n// touched\n", encoding="utf-8")
        out = self.cli("catalog", "--check", expect=1)
        self.assertIn("dist/alpha_mod.smod", out.stderr)
        self.cli("catalog")
        self.cli("catalog", "--check")

    def test_pin_updates_target_and_native_mods_only(self) -> None:
        self.cli("new", "alpha_mod", "--name", "Alpha", "--type", "native")
        self.cli("new", "beta_blocks", "--name", "Beta", "--type", "content")
        new_commit = "a" * 40
        self.cli(
            "pin", "--commit", new_commit, "--game", "26.4",
            "--tag", "preview-2027.01.01", "--release-name", "Starling Preview 9",
        )
        cfg = json.loads((self.tmp / "starling.json").read_text(encoding="utf-8"))
        self.assertEqual(cfg["target"]["commit"], new_commit)
        self.assertEqual(cfg["target"]["game"], "26.4")
        native = tomllib.loads((self.tmp / "mods" / "alpha_mod" / "sunrise-mod.toml").read_text(encoding="utf-8"))
        self.assertEqual(native["native"]["sunrise"], new_commit)
        self.assertEqual(native["native"]["game"], "26.4")
        content = tomllib.loads((self.tmp / "mods" / "beta_blocks" / "sunrise-mod.toml").read_text(encoding="utf-8"))
        self.assertNotIn("native", content)
        self.cli("check", "--all", "--strict-pin")
        self.cli("pin", "--commit", "not-a-sha", expect=1)

    def test_build_all_prunes_orphan_packages_only_in_dist(self) -> None:
        self.cli("new", "alpha_mod", "--name", "Alpha", "--type", "native")
        (self.tmp / "dist" / "deleted_mod.smod").write_bytes(b"old")
        (self.tmp / "dist" / "keep-notes.txt").write_text("keep", encoding="utf-8")
        self.cli("build", "--all")
        self.assertFalse((self.tmp / "dist" / "deleted_mod.smod").exists())
        self.assertTrue((self.tmp / "dist" / "alpha_mod.smod").exists())
        self.assertTrue((self.tmp / "dist" / "keep-notes.txt").exists())


class RepoDocsTests(unittest.TestCase):
    """Guardrails over the real checkout: English public docs, live links, brand & catalog."""

    @staticmethod
    def public_docs() -> list[Path]:
        docs = [ROOT / name for name in ("README.md", "MODS.md", "CONTRIBUTING.md", "CHANGELOG.md")]
        docs += sorted((ROOT / "docs").glob("*.md"))
        docs += sorted((ROOT / "mods").glob("*/README.md"))
        return [p for p in docs if p.is_file()]

    def test_public_surfaces_are_english(self) -> None:
        arabic = re.compile(r"[\u0600-\u06ff\u0750-\u077f\ufb50-\ufdff\ufe70-\ufeff]")
        surfaces: list[Path] = self.public_docs()
        surfaces += sorted((ROOT / ".github").rglob("*.yml"))
        surfaces += [ROOT / ".github" / "PULL_REQUEST_TEMPLATE.md"]
        for path in surfaces:
            with self.subTest(path=str(path.relative_to(ROOT))):
                self.assertIsNone(arabic.search(path.read_text(encoding="utf-8")))

    def test_local_markdown_links_and_images_resolve(self) -> None:
        from urllib.parse import unquote

        link_re = re.compile(r"!?\[[^\]]*\]\(\s*(<[^>]+>|[^)\s]+)(?:\s+\"[^\"]*\")?\s*\)")
        html_src_re = re.compile(r'<img\b[^>]*\bsrc="([^"]+)"')
        for doc in self.public_docs():
            text = doc.read_text(encoding="utf-8")
            targets = [m.group(1).strip("<>") for m in link_re.finditer(text)] + html_src_re.findall(text)
            for target in targets:
                if target.startswith(("http://", "https://", "mailto:", "#")) or "<" in target:
                    continue
                rel = unquote(target.split("#", 1)[0])
                if not rel:
                    continue
                with self.subTest(doc=str(doc.relative_to(ROOT)), target=target):
                    self.assertTrue((doc.parent / rel).resolve().exists(), f"broken link {target!r} in {doc}")

    def test_brand_assets_dimensions(self) -> None:
        for rel, expected in (
            ("docs/assets/banner.png", (1200, 360)),
            ("docs/assets/social-preview.png", (1200, 630)),
            ("mods/infinite_trades/icon.png", (128, 128)),
            ("mods/schem_planner/icon.png", (128, 128)),
        ):
            data = (ROOT / rel).read_bytes()
            self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n", rel)
            self.assertEqual(struct.unpack(">II", data[16:24]), expected, rel)

        captures = {
            "android-all-layers-hud.jpg": (1600, 720),
            "android-single-layer-box.jpg": (1600, 720),
        }
        capture_dir = ROOT / "docs" / "assets" / "schem_planner"
        self.assertEqual({p.name for p in capture_dir.glob("*.jpg")}, set(captures))
        for name, expected in captures.items():
            data = (capture_dir / name).read_bytes()
            with self.subTest(capture=name):
                self.assertEqual(data[:3], b"\xff\xd8\xff", name)
                self.assertLessEqual(len(data), 400 * 1024, name)
                self.assertNotIn(b"Exif\x00\x00", data, name)
                self.assertNotIn(b"http://ns.adobe.com/xap/1.0/", data, name)
                offset = 2
                dims = None
                while offset + 4 <= len(data):
                    if data[offset] != 0xFF:
                        break
                    marker = data[offset + 1]
                    if marker in (0xD9, 0xDA):  # EOI / start of scan
                        break
                    if marker == 0xFF:  # fill byte
                        offset += 1
                        continue
                    if marker == 0x01 or 0xD0 <= marker <= 0xD7:  # standalone marker
                        offset += 2
                        continue
                    seg_len = struct.unpack(">H", data[offset + 2 : offset + 4])[0]
                    if marker in (0xC0, 0xC1, 0xC2):  # baseline / extended / progressive SOF
                        height, width = struct.unpack(">HH", data[offset + 5 : offset + 9])
                        dims = (width, height)
                        break
                    offset += 2 + seg_len
                self.assertEqual(dims, expected, name)

    def test_checkout_catalog_and_packages_are_fresh(self) -> None:
        proc = subprocess.run(
            [sys.executable, str(ROOT / "tools" / "smod.py"), "catalog", "--check"],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        config = smod.load_config(ROOT)
        catalog = json.loads((ROOT / "dist" / "mods.json").read_text(encoding="utf-8"))
        self.assertEqual(catalog["count"], len(smod.discover_mods(ROOT)))
        public_branch = config.get("download_branch", "main")
        for entry in catalog["mods"]:
            package = ROOT / entry["package"]
            self.assertEqual(package.stat().st_size, entry["size"])
            self.assertEqual(hashlib.sha256(package.read_bytes()).hexdigest(), entry["sha256"])
            self.assertTrue(entry["features"], f"{entry['id']} highlights missing")
            self.assertEqual(entry["download"], smod.download_url(config, entry["package"]))
            self.assertIn(f"/{public_branch}/dist/{entry['id']}.smod", entry["download"])
        if public_branch == "main":
            for doc in self.public_docs():
                text = doc.read_text(encoding="utf-8")
                self.assertNotIn("githubusercontent.com/markosbin4u/Mod-starling-/arena/", text, str(doc))
                self.assertNotIn("mods.yml/badge.svg?branch=arena/", text, str(doc))

    def test_no_unshipped_planned_mods_are_advertised(self) -> None:
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        roadmap = (ROOT / "docs" / "ROADMAP.md").read_text(encoding="utf-8")
        add_mod = (ROOT / "docs" / "ADD_MOD.md").read_text(encoding="utf-8")
        banned = (
            "Veinminer",
            "veinminer_timber",
            "Harvest & Care",
            "harvest_care",
            "Gravestones",
            "gravestones",
            "Deco / Food",
            "Planned mod",
            "Planned next",
            "3–5 well-tested",
            "mod #2 and #3",
            "no-compile content mod with original pixel art",
        )
        for name, text in (("README.md", readme), ("docs/ROADMAP.md", roadmap), ("docs/ADD_MOD.md", add_mod)):
            for needle in banned:
                self.assertNotIn(needle, text, f"{name} still advertises unshipped work: {needle}")
        self.assertNotIn("\n## Roadmap\n", readme)
        self.assertNotIn("## Planned mods", roadmap)
        for shipped in ("Infinite Villager Trades", "Litematica"):
            self.assertIn(shipped, readme)
            self.assertIn(shipped, roadmap)


class SchemPlannerGateTests(unittest.TestCase):
    """Stage 2 native `.smod` guardrails: SDK-only deps, exact vendored core, EN/AR arity, non-cheat."""

    MOD = ROOT / "mods" / "schem_planner"

    def prod_sources(self) -> dict[str, str]:
        out: dict[str, str] = {}
        for path in sorted((self.MOD / "src").glob("*.rs")):
            text = path.read_text(encoding="utf-8")
            prod = re.split(r"\n#\[cfg\(test\)\]\s*\nmod tests\s*\{", text, maxsplit=1)[0]
            out[path.name] = prod
        return out

    @staticmethod
    def placeholders(fmt: str) -> int:
        return len(re.findall(r"%(?:\d+\$)?s", fmt.replace("%%", "")))

    def test_vendored_schem_core_is_fresh_and_registry_free(self) -> None:
        proc = subprocess.run(
            [sys.executable, str(ROOT / "tools" / "sync_schem_core.py"), "--check"],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        vendored = tomllib.loads((self.MOD / "src" / "schem_core" / "Cargo.toml").read_text(encoding="utf-8"))
        self.assertNotIn("dependencies", vendored)
        self.assertNotIn("workspace", vendored)
        self.assertNotIn("dev-dependencies", vendored)
        self.assertNotIn("build-dependencies", vendored)
        self.assertNotIn("target", vendored)
        pkg = vendored["package"]
        ws = tomllib.loads((ROOT / "rust" / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]
        for key in ("version", "edition", "license", "repository"):
            self.assertIsInstance(pkg[key], str, key)
            self.assertEqual(pkg[key], ws[key], key)
        self.assertEqual(vendored["features"], {"default": [], "flate2-backend": []})
        for name in ("LICENSE", "NOTICE"):
            self.assertEqual(
                (self.MOD / "src" / "schem_core" / name).read_bytes(),
                (ROOT / "rust" / "schem-core" / name).read_bytes(),
                name,
            )
        self.assertIn("Stage 2", (self.MOD / "NOTICE").read_text(encoding="utf-8"))

        root_cargo = tomllib.loads((self.MOD / "Cargo.toml").read_text(encoding="utf-8"))
        for section in ("dependencies", "dev-dependencies", "build-dependencies"):
            for dep_name, spec in root_cargo.get(section, {}).items():
                self.assertIsInstance(spec, dict, f"{dep_name} must be a local path dependency")
                self.assertNotIn("version", spec, f"{dep_name} would pull from crates.io")
                rel = str(spec.get("path", ""))
                self.assertTrue(rel and ".." not in rel.split("/") and "\\" not in rel, rel)
        core_dep = root_cargo["dependencies"]["schem-core"]
        self.assertEqual(core_dep["path"], "src/schem_core")
        self.assertIs(core_dep.get("default-features"), False)

    def test_entry_lint_hooks_and_non_cheat_surface(self) -> None:
        lib = (self.MOD / "src" / "lib.rs").read_text(encoding="utf-8")
        self.assertIn("#![deny(unsafe_code)]", lib)
        self.assertNotIn("#![forbid(unsafe_code)]", lib)
        self.assertEqual(lib.count("#[mod_api::sunrise_mod]"), 1)
        self.assertNotIn("__subscriptions", lib, "sunrise_mod already expands subscription metadata")
        self.assertNotIn("ModEntry::new", lib, "sunrise_mod generates `pub fn hooks()` from Default")
        joined = "\n".join(self.prod_sources().values())
        for forbidden in (
            ".set_block(",
            "run_command",
            "TextClick::OpenFile",
            "auto_printer",
            "schem_core::printer",
            "Command::op(",
        ):
            self.assertNotIn(forbidden, joined, forbidden)
        # Default feature flags on rust/schem-core vs the vendored copy: pure inflate needs no flate2.
        core_toml = (ROOT / "rust" / "schem-core" / "Cargo.toml").read_text(encoding="utf-8")
        self.assertIn('default = ["flate2-backend"]', core_toml)
        self.assertIn("optional = true", core_toml)

    def test_setting_visibility_controllers_registered_first(self) -> None:
        lib = (self.MOD / "src" / "lib.rs").read_text(encoding="utf-8")
        choice_sizes = {
            m.group(1): len(re.findall(r'"schem_planner\.settings\.[^"]+"', m.group(2)))
            for m in re.finditer(
                r'SettingSpec::choice\(\s*"([a-z0-9_]+)"\s*,\s*"[^"]+"\s*,\s*\[(.*?)\]',
                lib,
                re.S,
            )
        }
        self.assertEqual(
            choice_sizes,
            {
                "hud_mode": 4,
                "layer_scope": 5,
                "material_sort": 3,
                "holo_mode": 3,
                "holo_placed": 2,
                # v0.3.1: replaces the boolean `holo_box` toggle with 3-way tint + frame choices.
                "holo_tint": 3,
                "holo_frame": 3,
                # v0.6.1 (A7): which edge the touch bar hugs — Left / Right.
                "quick_bar_side": 2,
            },
        )
        order = [m.group(1) for m in re.finditer(r'remember\(\s*&s\.([a-z0-9_]+)\s*,', lib)]
        conditions = re.findall(
            r'show_setting_when_choice\(\s*"([a-z0-9_]+)"\s*,\s*"([a-z0-9_]+)"\s*,\s*(\d+)\s*\)',
            lib,
        )
        self.assertEqual(len(conditions), 2)
        for key, controller, idx in conditions:
            self.assertIn(key, order)
            self.assertIn(controller, choice_sizes)
            self.assertLess(order.index(controller), order.index(key), f"{controller} must precede {key}")
            self.assertLess(int(idx), choice_sizes[controller])

    def test_translation_keys_and_printf_arity_match_en_ar_and_fallback(self) -> None:
        lang_dir = self.MOD / "assets" / "schem_planner" / "lang"
        en = json.loads((lang_dir / "en_us.json").read_text(encoding="utf-8"))
        ar = json.loads((lang_dir / "ar_sa.json").read_text(encoding="utf-8"))
        self.assertEqual(set(en), set(ar))
        self.assertGreater(len(en), 100)
        call_re = re.compile(
            r'\btr(10|[0-9])\(\s*(?:&\s*)?"([a-z0-9_.-]+)"\s*,\s*"((?:[^"\\]|\\.)*)"',
            re.S,
        )
        used: set[str] = set()
        checked = 0
        for filename, text in self.prod_sources().items():
            for m in call_re.finditer(text):
                arity = int(m.group(1))
                key = f"schem_planner.{m.group(2)}"
                fallback = json.loads(f'"{m.group(3)}"')
                with self.subTest(file=filename, key=key):
                    self.assertIn(key, en, f"missing EN key {key}")
                    self.assertIn(key, ar, f"missing AR key {key}")
                    self.assertEqual(self.placeholders(fallback), arity, f"fallback arity for {key}")
                    self.assertEqual(self.placeholders(en[key]), arity, f"en_us arity for {key}")
                    self.assertEqual(self.placeholders(ar[key]), arity, f"ar_sa arity for {key}")
                    used.add(key)
                    checked += 1
        self.assertGreater(checked, 45, "expected every chat/HUD message to go through tr0..tr10")

        lib = (self.MOD / "src" / "lib.rs").read_text(encoding="utf-8")
        for m in re.finditer(r'"(schem_planner\.settings\.[a-z0-9_.-]+)"', lib):
            key = m.group(1)
            self.assertIn(key, en, f"setting key {key} missing from en_us")
            used.add(key)
        for m in re.finditer(r'const CAT_[A-Z_]+: &str = "(schem_planner\.[a-z0-9_.-]+)";', lib):
            used.add(m.group(1))
        # `mirror_label` builds `msg.mirror.{none,flip-z,flip-x}` from `plan::mirror_axis`.
        used.update(k for k in en if k.startswith("schem_planner.msg.mirror."))
        # The dashboard screen's rows and title are read by `ui_core`'s `Row` table and its
        # `TITLE_KEY`, which the screen mounts as widgets; every key under `ui.` is referenced
        # there by construction.
        used.update(k for k in en if k.startswith("schem_planner.ui."))
        orphan = sorted(set(en) - used)
        self.assertEqual(orphan, [], f"unreferenced translation keys: {orphan}")

        # The `ui.` keys are referenced from the screens rather than from `trN`, so the blanket
        # exemption above used to hide a whole surface: the materials list shipped with English
        # literals for a year because nothing checked it. This walks the screens the way the
        # `trN` walk above does, and checks the same three things - the key exists in both
        # languages, and the argument count in the call matches the placeholders in both.
        ui_call_re = re.compile(
            r'\bui(?:_args)?\(\s*"(schem_planner\.ui\.[a-z0-9_.-]+)"\s*,\s*"((?:[^"\\]|\\.)*)"',
            re.S,
        )
        ui_checked = 0
        for filename, text in self.prod_sources().items():
            for m in ui_call_re.finditer(text):
                key = m.group(1)
                fallback = json.loads(f'"{m.group(2)}"')
                with self.subTest(file=filename, key=key):
                    self.assertIn(key, en, f"missing EN key {key}")
                    self.assertIn(key, ar, f"missing AR key {key}")
                    self.assertEqual(
                        self.placeholders(fallback),
                        self.placeholders(en[key]),
                        f"fallback and en_us disagree on arity for {key}",
                    )
                    self.assertEqual(
                        self.placeholders(en[key]),
                        self.placeholders(ar[key]),
                        f"en_us and ar_sa disagree on arity for {key}",
                    )
                ui_checked += 1
        # Seven direct sites today; most `ui.*` text reaches the screen through `ui_core`'s
        # tables, which this cannot see. The floor only guards against the walk finding nothing.
        self.assertGreater(ui_checked, 4, "expected the screens to read their text from ui.* keys")

    def test_preview_variant_matches_the_shipped_source(self) -> None:
        """A Preview package that lags the shipped one is a silent second-class download.

        The shipped `.smod` pins the current release; `dist/preview/` pins Preview 8 for phones
        that have not moved. Both come from this one source tree, so a change that reaches one
        must reach the other — that is what `tools/build_preview_variant.py` does, and it is the
        CI step this test guards.
        """
        import zipfile

        preview = ROOT / "dist" / "preview" / "schem_planner-preview8.smod"
        stable = ROOT / "dist" / "schem_planner.smod"
        self.assertTrue(preview.is_file(), "the Preview 8 package is missing")
        self.assertTrue(stable.is_file(), "the shipped package is missing")

        def payload(path: pathlib.Path) -> str:
            # The pins differ by design, so the manifest is left out and the rest compared.
            with zipfile.ZipFile(path) as archive:
                joined = b"".join(
                    archive.read(name)
                    for name in sorted(archive.namelist())
                    if "sunrise-mod.toml" not in name
                )
            return hashlib.sha256(joined).hexdigest()

        self.assertEqual(
            payload(preview),
            payload(stable),
            "the Preview 8 package was built from a different source than the shipped one",
        )

    def test_command_tree_and_tappable_buttons_resolve(self) -> None:
        src = self.prod_sources()["commands.rs"]
        block = src.split("pub fn register(", 1)[1].split("] {", 1)[0]
        usages = re.findall(r'\(\s*"((?:[^"\\]|\\.)*)"\s*,\s*[a-z_]+(?:\s+as\s+Handler)?\s*,?\s*\)', block)
        self.assertGreater(len(usages), 25)
        self.assertEqual(len(usages), len(set(usages)), "duplicate /schem usage")
        trie: dict = {}
        arg_re = re.compile(r"^\[([a-z_]+):(word|string|text|block_pos|integer(?:\(-?\d+,-?\d+\))?)\]$")
        for usage in usages:
            tokens = usage.split()
            self.assertEqual(tokens[0], "schem", usage)
            node = trie
            seen_arg = False
            for tok in tokens[1:]:
                if tok.startswith("["):
                    seen_arg = True
                    self.assertRegex(tok, arg_re, usage)
                    self.assertNotIn(":", tok.split(":", 1)[0], usage)
                    node = node.setdefault("*", {})
                else:
                    self.assertFalse(seen_arg, f"literal after argument in {usage!r}")
                    self.assertRegex(tok, r"^[a-z0-9_-]+$", usage)
                    node = node.setdefault(tok, {})

        def prefix_ok(command_prefix: str) -> bool:
            tokens = command_prefix.strip().split()
            if not tokens or tokens[0] != "/schem":
                return False
            node = trie
            for tok in tokens[1:]:
                if tok.startswith("{") or tok.startswith('"') or re.match(r"^-?\d", tok):
                    return bool(node)
                if tok in node:
                    node = node[tok]
                elif "*" in node:
                    # Unquoted Brigadier word/string tokens never contain ':' or '"'.
                    if any(ch in tok for ch in ':"{'):
                        return False
                    node = node["*"]
                else:
                    return False
            return True

        cmds: list[str] = re.findall(r'"(/schem(?:\s+[^"{]*)?)"', src)
        cmds += re.findall(r'format!\(\s*"(/schem\s+[^"]*\{[^"]*)"', src)
        cmds += re.findall(r'"(/schem\s+[a-z ]+)"\s*,\s*page', src)
        self.assertGreater(len(cmds), 20)
        for c in cmds:
            with self.subTest(button=c):
                self.assertTrue(prefix_ok(c), f"button command does not match registered tree: {c!r}")
                if "{" in c and not c.startswith("/schem load "):
                    self.assertNotIn(":", c.split("{", 1)[0], f"unquoted ':' in generated command {c!r}")

    def test_new_mod_template_uses_deny_and_single_entry_macro(self) -> None:
        smod_src = (ROOT / "tools" / "smod.py").read_text(encoding="utf-8")
        self.assertIn("#![deny(unsafe_code)]", smod_src)
        self.assertNotIn("#![forbid(unsafe_code)]", smod_src)

    def test_hologram_hot_paths_are_bounded_optional_and_lock_free(self) -> None:
        src = self.prod_sources()
        lib = src["lib.rs"]
        self.assertIn("mod holo;", lib)
        self.assertIn("mod holo_core;", lib)
        holo = src["holo.rs"]
        core = src["holo_core.rs"]
        self.assertIn('.registrar(HOLO_WIRE_VERSION).optional()', holo)
        self.assertIn('PayloadId(HOLO_CHANNEL.into())', holo)
        # Only bounded primitives / owned strings / capped edit lists cross `Wire`.
        wire_struct = core.split("pub struct HoloSync {", 1)[1].split("\n}", 1)[0]
        for banned in ("Identifier", "Text", "BlockState", "ModelRef", "Placement"):
            self.assertNotIn(banned, wire_struct, f"HoloSync must not carry {banned}")
        self.assertIn("MAX_DIRTY_POSITIONS", core)
        self.assertIn("MAX_DIRTY_CHUNKS", core)
        # Frame submission consumes prebuilt batches only: no world reads or file/registry parsing.
        submit = holo.split("    pub fn submit(\n", 1)[1].split("\n    }\n}", 1)[0]
        for banned in (
            "block_state(",
            "host.level(",
            "block_state_id(",
            "block_state_string(",
            "read_schematic_file(",
            "load_pure(",
            "block_state_model(",
        ):
            self.assertNotIn(banned, submit, f"render hot path must not run {banned}")
        # `ToClient::send` needs `&mut dyn ServerHost`: the `Store` guard is scoped and dropped first.
        sync_player = holo.split("    pub fn sync_player(\n", 1)[1].split("\n    pub fn send_cleared(", 1)[0]
        self.assertLess(sync_player.index("(now, msg)"), sync_player.index("self.send(host, player, &snapshot.1)"))
        self.assertIn("commit_holo_sent", sync_player)
        with_session = src["commands.rs"].split("fn with_session<T>(", 1)[1].split("\n}\n", 1)[0]
        self.assertLess(with_session.index("drop(store);"), with_session.index("shared.holo.sync_player"))
        self.assertIn("TickBudget::default()", holo)
        self.assertIn("DrawBudget::new(", holo)
        self.assertIn("model_alpha_pct(", core)
        self.assertIn("placed_argb(", core)
        full_core = (self.MOD / "src" / "holo_core.rs").read_text(encoding="utf-8")
        self.assertIn("VerifyStatus::WrongBlock.overlay_argb()", full_core)
        self.assertIn("VerifyStatus::Correct.overlay_argb()", full_core)

    def test_easy_place_channel_is_optional_cancellable_and_lock_free(self) -> None:
        src = self.prod_sources()
        lib = src["lib.rs"]
        self.assertIn("mod easy_core;", lib)
        self.assertIn("mod easy_place;", lib)
        self.assertIn("self.shared.easy.register(r, &self.shared);", lib)
        self.assertIn("fn interaction_key_mapping_triggered(", lib)
        easy = src["easy_place.rs"]
        core = src["easy_core.rs"]
        auto = src["auto_place.rs"]
        self.assertIn(".registrar(EASY_WIRE_VERSION).optional()", easy)
        self.assertIn("host.has_channel(&payload_id())", easy)
        # The client-cache lock is released before `token.send`, and vanilla Use is cancelled only
        # on `Ok(_)` (accepted send) or local hold/rate gating — never on send failure / missing channel.
        use_fn = easy.split("    pub fn interaction_use(\n", 1)[1].split("\n    }\n}", 1)[0]
        self.assertLess(use_fn.index("shared.holo.with_client"), use_fn.index("match token.send(host, &req)"))
        self.assertIn("Ok(_) => {", use_fn)
        self.assertIn("ev.swing_hand = false;\n                Flow::Cancel", use_fn)
        self.assertIn("Err(_) => {", use_fn)
        # Server handler drops `Store` before world reads / `place_missing_candidate` (which reaches
        # the sole writer `commit_one` in `auto_place.rs`) and before action-bar sends.
        handler = easy.split("pub(crate) fn handle_request(\n", 1)[1].split("\nfn notice_line(", 1)[0]
        self.assertLess(handler.index("let gate = match gate {"), handler.index("place_missing_candidate("))
        self.assertIn("aim_consistent(eye, view, req.pos, reach)", handler)
        self.assertIn("CellStatus::Wrong => return Err((PlacePause::WrongPresent, None))", handler)
        self.assertNotIn("destroy_block(", easy)
        self.assertNotIn("start_replacement(", easy)
        self.assertIn("pub(crate) fn place_missing_candidate(", auto)
        self.assertIn("pub struct EasyPlaceRequest {", core)
        wire = core.split("pub struct EasyPlaceRequest {", 1)[1].split("\n}", 1)[0]
        self.assertEqual(
            [ln.strip() for ln in wire.splitlines() if ln.strip().startswith("pub ")],
            ["pub pos: [i32; 3],", "pub face: [i32; 3],", "pub load_id: u32,"],
        )


class NativeSdkCheckTests(unittest.TestCase):
    """Offline gates for host-side `cargo check/test/clippy` against the pinned Starling `mod_api`."""

    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="native-sdk-test-"))
        self.pin = nsdk.load_pin(ROOT)
        self.starling = self.make_starling(self.tmp / "starling")

    def tearDown(self) -> None:
        shutil.rmtree(self.tmp, ignore_errors=True)

    @staticmethod
    def make_starling(base: Path) -> Path:
        for rel in (
            "Cargo.toml",
            "crates/sunrise-mod-api/Cargo.toml",
            "crates/sunrise-mod-api/src/lib.rs",
            "crates/sunrise-mod-api/build.rs",
            "crates/sunrise-mod-vocab/Cargo.toml",
            "crates/sunrise-mod-vocab/build.rs",
            "crates/sunrise-mod-vocab/src/exports/text.rs",
        ):
            p = base / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text("[workspace]\n" if rel == "Cargo.toml" else "// fixture\n", encoding="utf-8")
        return base

    def make_repo_mod(self, mod_id: str = "demo_native", *, commit: str | None = None, cargo: str | None = None):
        repo = self.tmp / f"repo-{mod_id}-{len(list(self.tmp.glob('repo-*')))}"
        mod_dir = repo / "mods" / mod_id
        (mod_dir / "src").mkdir(parents=True)
        shutil.copyfile(ROOT / "starling.json", repo / "starling.json")
        (mod_dir / "sunrise-mod.toml").write_text(
            f'id = "{mod_id}"\nname = "Demo"\nversion = "0.1.0"\n'
            f'[native]\ngame = "{self.pin.game}"\nsunrise = "{commit or self.pin.commit}"\n',
            encoding="utf-8",
        )
        (mod_dir / "Cargo.toml").write_text(
            cargo
            if cargo is not None
            else '[package]\nname = "mod-demo"\nversion = "0.1.0"\nedition = "2024"\n'
            f'[dependencies]\nsunrise-mod-api = {{ path = "{nsdk.CANONICAL_API_PATH}" }}\n',
            encoding="utf-8",
        )
        (mod_dir / "src" / "lib.rs").write_text("// demo\n", encoding="utf-8")
        return repo, mod_dir

    @staticmethod
    def make_tar(path: Path, entries: list[tuple[str, str, bytes | str]]) -> None:
        """entries: (name, kind in {'file','dir','sym','hard'}, payload bytes or link target)."""
        with tarfile.open(path, "w:gz") as tf:
            for name, kind, payload in entries:
                info = tarfile.TarInfo(name)
                if kind == "dir":
                    info.type = tarfile.DIRTYPE
                    info.mode = 0o755
                    tf.addfile(info)
                elif kind in ("sym", "hard"):
                    info.type = tarfile.SYMTYPE if kind == "sym" else tarfile.LNKTYPE
                    info.linkname = str(payload)
                    tf.addfile(info)
                else:
                    data = payload if isinstance(payload, bytes) else payload.encode()
                    info.size = len(data)
                    info.mode = 0o644
                    tf.addfile(info, io.BytesIO(data))

    def test_real_mods_stage_without_mutating_sources(self) -> None:
        mods = nsdk.discover_native_mods(ROOT, self.pin)
        self.assertEqual([m.mod_id for m in mods], ["colossus", "frame_doctor", "infinite_trades", "schem_planner", "waylight"])
        out = self.tmp / "out"
        for mod in mods:
            manifest = mod.mod_dir / "Cargo.toml"
            before = manifest.read_bytes()
            staged = nsdk.stage_mod(mod, self.starling, out, self.pin)
            self.assertEqual(manifest.read_bytes(), before, "source Cargo.toml must stay untouched")
            parsed = tomllib.loads((staged.stage_dir / "Cargo.toml").read_text(encoding="utf-8"))
            api = (self.starling / "crates" / "sunrise-mod-api").resolve().as_posix()
            self.assertEqual(parsed["dependencies"]["sunrise-mod-api"]["path"], api)
            self.assertIn("Compile v2", (staged.stage_dir / "Cargo.toml").read_text(encoding="utf-8"))
            self.assertNotIn(nsdk.CANONICAL_API_PATH, (staged.stage_dir / "Cargo.toml").read_text(encoding="utf-8"))
            self.assertTrue((staged.stage_dir / "src" / "lib.rs").is_file())
            if mod.mod_id == "schem_planner":
                self.assertEqual(parsed["dependencies"]["schem-core"]["path"], "src/schem_core")
                self.assertIs(parsed["dependencies"]["schem-core"]["default-features"], False)
                self.assertTrue((staged.stage_dir / "src" / "schem_core" / "src" / "inflate.rs").is_file())
                text_rs = (staged.stage_dir / "src" / "text.rs").read_text(encoding="utf-8")
                self.assertIn("use mod_api::text::TextClick;", text_rs)

    def test_subtable_target_alias_and_cache_dirs(self) -> None:
        cargo = (
            '[package]\nname = "mod-demo"\nversion = "0.1.0"\nedition = "2024"\n'
            f'[dependencies.sunrise-mod-api]\npath = "{nsdk.CANONICAL_API_PATH}" # canonical\n'
            '[dependencies]\nhelper = { path = "src/helper" }\n'
            '[target.\'cfg(unix)\'.dev-dependencies]\n'
            f'api_alias = {{ package = "sunrise-mod-api", path = \'{nsdk.CANONICAL_API_PATH}\' }}\n'
        )
        repo, mod_dir = self.make_repo_mod("demo_tables", cargo=cargo)
        (mod_dir / "src" / "helper").mkdir()
        (mod_dir / "src" / "helper" / "Cargo.toml").write_text("[package]\nname='helper'\n", encoding="utf-8")
        (mod_dir / "src" / "target").mkdir()
        (mod_dir / "src" / "target" / "junk.rs").write_text("bad", encoding="utf-8")
        (mod_dir / ".sunrise" / "sdk").mkdir(parents=True)
        (mod_dir / "src" / "__pycache__").mkdir()
        (mod_dir / "src" / "__pycache__" / "x.pyc").write_bytes(b"\0")
        pin = nsdk.load_pin(repo)
        mod = nsdk.discover_native_mods(repo, pin)[0]
        staged = nsdk.stage_mod(mod, self.starling, self.tmp / "out-tables", pin)
        parsed = tomllib.loads((staged.stage_dir / "Cargo.toml").read_text(encoding="utf-8"))
        api = (self.starling / "crates" / "sunrise-mod-api").resolve().as_posix()
        self.assertEqual(parsed["dependencies"]["sunrise-mod-api"]["path"], api)
        self.assertEqual(parsed["target"]["cfg(unix)"]["dev-dependencies"]["api_alias"]["path"], api)
        self.assertEqual(parsed["dependencies"]["helper"]["path"], "src/helper")
        self.assertTrue((staged.stage_dir / "src" / "helper" / "Cargo.toml").is_file())
        self.assertFalse((staged.stage_dir / "src" / "target").exists())
        self.assertFalse((staged.stage_dir / ".sunrise").exists())
        self.assertFalse((staged.stage_dir / "src" / "__pycache__").exists())

    def test_pin_drift_noncanonical_api_and_symlink_inputs_are_refused(self) -> None:
        repo, _ = self.make_repo_mod("demo_old_pin", commit="0" * 40)
        with self.assertRaises(nsdk.CheckError):
            nsdk.discover_native_mods(repo, nsdk.load_pin(repo))

        bad_cargo = (
            '[package]\nname = "mod-demo"\nversion = "0.1.0"\nedition = "2024"\n'
            '[dependencies]\nsunrise-mod-api = { path = "vendor/sunrise-mod-api" }\n'
        )
        repo2, _ = self.make_repo_mod("demo_bad_api", cargo=bad_cargo)
        with self.assertRaises(nsdk.CheckError):
            nsdk.discover_native_mods(repo2, nsdk.load_pin(repo2))

        repo3, mod_dir3 = self.make_repo_mod("demo_link")
        try:
            (mod_dir3 / "src" / "linked.rs").symlink_to(mod_dir3 / "src" / "lib.rs")
        except (OSError, NotImplementedError) as exc:
            self.skipTest(f"symlinks unavailable: {exc}")
        pin3 = nsdk.load_pin(repo3)
        mod3 = nsdk.discover_native_mods(repo3, pin3)[0]
        with self.assertRaises(nsdk.CheckError):
            nsdk.stage_mod(mod3, self.starling, self.tmp / "out-link", pin3)

    def test_tarball_doc_symlink_materializes_and_attacks_are_refused(self) -> None:
        good = self.tmp / "good.tar.gz"
        self.make_tar(
            good,
            [
                ("starling-7a34d59/", "dir", b""),
                ("starling-7a34d59/Cargo.toml", "file", b"[workspace]\n"),
                ("starling-7a34d59/AGENTS.md", "file", b"agent notes\n"),
                ("starling-7a34d59/CLAUDE.md", "sym", "AGENTS.md"),
            ],
        )
        out = self.tmp / "good-out"
        nsdk.safe_extract_tarball(good, out)
        self.assertFalse((out / "CLAUDE.md").is_symlink())
        self.assertEqual((out / "CLAUDE.md").read_bytes(), b"agent notes\n")

        attacks: dict[str, list[tuple[str, str, bytes | str]]] = {
            "traversal": [("starling-x/../../evil", "file", b"x")],
            "absolute": [("/tmp/evil", "file", b"x")],
            "second_root": [("starling-x/a.rs", "file", b"x"), ("other/b.rs", "file", b"x")],
            "abs_symlink": [("starling-x/Cargo.toml", "file", b""), ("starling-x/L", "sym", "/etc/passwd")],
            "escaping_symlink": [("starling-x/Cargo.toml", "file", b""), ("starling-x/sub/L", "sym", "../../outside")],
            "dangling_symlink": [("starling-x/Cargo.toml", "file", b""), ("starling-x/L", "sym", "missing.rs")],
            "cyclic_symlink": [
                ("starling-x/Cargo.toml", "file", b""),
                ("starling-x/A", "sym", "B"),
                ("starling-x/B", "sym", "A"),
            ],
            "hardlink": [("starling-x/Cargo.toml", "file", b""), ("starling-x/H", "hard", "starling-x/Cargo.toml")],
        }
        for name, entries in attacks.items():
            with self.subTest(attack=name):
                arc = self.tmp / f"{name}.tar.gz"
                self.make_tar(arc, entries)
                with self.assertRaises(nsdk.CheckError):
                    nsdk.safe_extract_tarball(arc, self.tmp / f"out-{name}")

    def test_runner_and_diagnostics_map_to_mod_files(self) -> None:
        mod = [m for m in nsdk.discover_native_mods(ROOT, self.pin) if m.mod_id == "schem_planner"][0]
        staged = nsdk.stage_mod(mod, self.starling, self.tmp / "out-run", self.pin)
        calls = self.tmp / "calls.jsonl"
        fake_cargo = self.tmp / "fake-cargo"
        script = (
            f"#!{sys.executable}\n"
            "import json, os, sys\n"
            f"with open({str(calls)!r}, 'a', encoding='utf-8') as f:\n"
            "    f.write(json.dumps({'argv': sys.argv[1:], 'target': os.environ.get('CARGO_TARGET_DIR'), 'cwd': os.getcwd()}) + '\\n')\n"
            "if os.environ.get('FAKE_FAIL') == '1' and sys.argv[1] == 'check':\n"
            "    sys.stderr.write('error[E0432]: unresolved import `mod_api::TextClick`\\n"
            " --> src/text.rs:9:5\\n')\n"
            "    raise SystemExit(101)\n"
            "if os.environ.get('FAKE_TEST_FAIL') == '1' and sys.argv[1] == 'test':\n"
            "    sys.stderr.write(\"---- unit::overflows stdout ----\\n\\n\"\n"
            "                     \"thread 'unit::overflows' panicked at src/lib.rs:1:1:\\n\"\n"
            "                     \"attempt to add with overflow\\n\")\n"
            "    raise SystemExit(101)\n"
            "print('running 13 tests')\n"
            "print('test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s')\n"
        )
        fake_cargo.write_text(script, encoding="utf-8")
        fake_cargo.chmod(0o755)
        target_dir = self.tmp / "shared-target"

        old = os.environ.pop("FAKE_FAIL", None)
        old_test = os.environ.pop("FAKE_TEST_FAIL", None)
        try:
            rc_ok, log_ok = nsdk.run_staged(
                staged, root=ROOT, starling_src=self.starling, target_dir=target_dir, pin=self.pin,
                cargo=str(fake_cargo),
            )
            self.assertEqual(rc_ok, 0)
            all_calls = [json.loads(line)["argv"] for line in calls.read_text(encoding="utf-8").splitlines()]
            self.assertEqual([c[0] for c in all_calls], ["check", "test", "clippy"])
            self.assertEqual(all_calls[2][-5:], ["--", "-D", "warnings", "-A", "clippy::question_mark"])
            for line in calls.read_text(encoding="utf-8").splitlines():
                rec = json.loads(line)
                self.assertEqual(rec["target"], str(target_dir.resolve()))
                self.assertEqual(rec["cwd"], str(staged.stage_dir))

            calls.write_text("", encoding="utf-8")
            os.environ["FAKE_FAIL"] = "1"
            rc_bad, log_bad = nsdk.run_staged(
                staged, root=ROOT, starling_src=self.starling, target_dir=target_dir, pin=self.pin,
                cargo=str(fake_cargo),
            )
            self.assertEqual(rc_bad, 101)
            ran_bad = [json.loads(line)["argv"][0] for line in calls.read_text(encoding="utf-8").splitlines()]
            self.assertEqual(ran_bad, ["check"], "stop after first failing command for this mod")
            self.assertIn("--> mods/schem_planner/src/text.rs:9:5", log_bad)
            ann = ci_annotate.annotation_for(log_bad, rc_bad, workspace=ROOT)
            self.assertIn("file=mods/schem_planner/src/text.rs,line=9,col=5", ann)

            calls.write_text("", encoding="utf-8")
            os.environ["FAKE_FAIL"] = "0"
            os.environ["FAKE_TEST_FAIL"] = "1"
            rc_test, log_test = nsdk.run_staged(
                staged, root=ROOT, starling_src=self.starling, target_dir=target_dir, pin=self.pin,
                cargo=str(fake_cargo),
            )
            self.assertEqual(rc_test, 101)
            ran_test = [json.loads(line)["argv"][0] for line in calls.read_text(encoding="utf-8").splitlines()]
            self.assertEqual(ran_test, ["check", "test", "clippy"], "clippy still runs after a test failure")
            self.assertIn("thread 'unit::overflows' panicked", log_test)

            abs_log = f"error[E0308]: mismatched types\n  --> {staged.stage_dir}/src/session.rs:12:9\n"
            normed = nsdk.normalize_diagnostics(abs_log, staged, ROOT, self.starling, self.pin)
            ann_abs = ci_annotate.annotation_for(normed, 101, workspace=ROOT)
            self.assertIn("file=mods/schem_planner/src/session.rs,line=12", ann_abs)
        finally:
            for key, val in (("FAKE_FAIL", old), ("FAKE_TEST_FAIL", old_test)):
                if val is None:
                    os.environ.pop(key, None)
                else:
                    os.environ[key] = val

    def test_module_only_text_types_never_imported_from_mod_api_root(self) -> None:
        # `exports/text.rs` re-exports {Text, TextHover, TextFormError, InlineImageReplacement} at root;
        # TextClick and TextStyle live only under `mod_api::text::` (caught on-device as E0432 in 0.2.0).
        module_only = {"TextClick", "TextStyle"}
        root_path_re = re.compile(r"\bmod_api::(\w+)\b")
        use_block_re = re.compile(r"\buse\s+mod_api::\{([^}]*)\}\s*;", re.S)
        checked = 0
        for mod in nsdk.discover_native_mods(ROOT, self.pin):
            for rs in sorted((mod.mod_dir / "src").rglob("*.rs")):
                if "schem_core" in rs.relative_to(mod.mod_dir / "src").parts:
                    continue
                checked += 1
                src = rs.read_text(encoding="utf-8")
                src_no_comments = re.sub(r"(?m)^\s*//.*$", "", src)
                for m in root_path_re.finditer(src_no_comments):
                    self.assertNotIn(m.group(1), module_only, f"{rs}: use mod_api::text::{m.group(1)}")
                for m in use_block_re.finditer(src_no_comments):
                    imported = {
                        part.strip().split(" as ", 1)[0].strip()
                        for part in m.group(1).split(",")
                        if part.strip()
                    }
                    bad = imported & module_only
                    self.assertFalse(bad, f"{rs}: {sorted(bad)} must come from mod_api::text::{{...}}")
        self.assertGreaterEqual(checked, 5)
        planner_text = (ROOT / "mods" / "schem_planner" / "src" / "text.rs").read_text(encoding="utf-8")
        self.assertIn("use mod_api::text::TextClick;", planner_text)
        # `TextStyle` is #[non_exhaustive]: cross-crate struct literals fail E0639 even with ..Default.
        for rs in sorted((ROOT / "mods" / "schem_planner" / "src").glob("*.rs")):
            code_only = re.sub(r"(?m)//.*$", "", rs.read_text(encoding="utf-8"))
            self.assertNotRegex(code_only, r"\bTextStyle\s*\{", rs.name)

    def test_multi_diagnostic_annotations_and_player_handle_gate(self) -> None:
        multi = (
            "error[E0599]: no method named `player_dimension` found for reference `&dyn Host`\n"
            "   --> mods/schem_planner/src/commands.rs:161:10\n"
            "    |\n161 |     host.player_dimension(player)\n\n"
            "error[E0061]: this function takes 3 arguments but 2 arguments were supplied\n"
            "   --> mods/schem_planner/src/commands.rs:357:27\n"
            "    |\n357 |     let (player, prefs) = player_guard(shared, host)?;\n\n"
            "error: aborting due to 2 previous errors\n\n"
            "error: could not compile `mod-schem_planner` (lib) due to 2 previous errors\n"
        )
        dup_target = (
            "error[E0599]: no method named `block_states` found for reference `&dyn Host`\n"
            "   --> mods/schem_planner/src/session.rs:241:25\n\n"
            "error[E0599]: no method named `block_states` found for reference `&dyn mod_api::Host`\n"
            "   --> mods/schem_planner/src/session.rs:241:25\n"
        )
        self.assertEqual(len(nsdk.diagnostic_blocks(dup_target)), 1, "lib + lib test duplicates collapse")

        cap = nsdk.MAX_ANNOTATIONS_PER_MOD
        many = "".join(
            f"error[E0001]: synthetic diagnostic {i}\n   --> mods/schem_planner/src/lib.rs:{i}:1\n\n"
            for i in range(1, cap + 3)
        )
        overflow = nsdk.emit_annotations(many, 101, ROOT)
        self.assertIn(f"{cap + 2} unique diagnostics total", overflow)
        self.assertIn(f"mods/schem_planner/src/lib.rs:{cap + 1}:1", overflow)
        self.assertIn(f"mods/schem_planner/src/lib.rs:{cap + 2}:1", overflow)

        out = nsdk.emit_annotations(multi, 101, ROOT)
        anns = [line for line in out.splitlines() if line.startswith("::error")]
        self.assertEqual(len(anns), 2, out)
        self.assertIn("file=mods/schem_planner/src/commands.rs,line=161,col=10", anns[0])
        self.assertIn("file=mods/schem_planner/src/commands.rs,line=357,col=27", anns[1])
        self.assertNotIn("could not compile", out)

        planner_src = ROOT / "mods" / "schem_planner" / "src"
        for rs in sorted(planner_src.glob("*.rs")):
            src = rs.read_text(encoding="utf-8")
            # `player_world` host_area entries generate PlayerRef handle reads, not Host methods.
            self.assertNotRegex(src, r"\b(?:host|read_host)\s*(?:\.\s*|\n\s*\.\s*)player_(?:dimension|level)\s*\(", rs.name)
        commands = (planner_src / "commands.rs").read_text(encoding="utf-8")
        calls = re.findall(r"(?<!fn )\bplayer_guard\(([^)]*)\)", commands)
        self.assertGreaterEqual(len(calls), 20)
        for args in calls:
            self.assertEqual(args.replace(" ", ""), "shared,host,cmd")
        session_src = (planner_src / "session.rs").read_text(encoding="utf-8")
        self.assertIn("player\n        .dimension(read_host)", session_src)
        self.assertIn("HostBlockStates", session_src, "&dyn Host::block_states() needs HostBlockStates in scope")
        self.assertIn("FnOnce(&mut Session, &dyn Host)", commands)
        self.assertIn("i64::from(y)\n            .saturating_add(dy)", commands)
        self.assertNotIn("(i64::from(y) + dy)", commands, "i64 addition can overflow before clamp")
        self.assertIn("let capped = Cell::new(false);", session_src, "dual for_each_block closures share Cell<bool>")
        self.assertNotIn("let mut capped = false;", session_src)
        self.assertNotIn("update_hud(host, player, uuid,", commands)
        lib_src = (planner_src / "lib.rs").read_text(encoding="utf-8")
        self.assertNotIn("update_hud(host, p, uuid,", lib_src)
        self.assertIn("now.is_multiple_of(HUD_MIN_INTERVAL)", lib_src)
        self.assertIn("now.is_multiple_of(INVENTORY_REFRESH_TICKS)", lib_src)
        self.assertIn("u128::from(p.placed) * 100", session_src)
        self.assertIn(".checked_div(u128::from(p.total))", session_src)
        self.assertNotIn("p.placed\n        .saturating_mul(100)", session_src)

    def test_mods_workflow_runs_native_sdk_gate(self) -> None:
        wf = (ROOT / ".github" / "workflows" / "mods.yml").read_text(encoding="utf-8")
        self.assertIn("native-sdk-check:", wf)
        self.assertIn("dtolnay/rust-toolchain@stable", wf)
        self.assertIn("components: clippy", wf)
        self.assertIn("python3 tools/native_sdk_check.py run", wf)
        self.assertIn("python3 tools/sync_schem_core.py --check", wf)

    def test_block_event_surface_and_mod_readme_versions(self) -> None:
        lib = (ROOT / "mods" / "schem_planner" / "src" / "lib.rs").read_text(encoding="utf-8")
        # Copy-only generated BlockChangedEvent has no lifetime parameter, and its dimension is
        # LevelDimension (not &str): convert with `.key().id()` before comparing to stored ids.
        self.assertIn("ev: &mut BlockChangedEvent)", lib)
        self.assertNotRegex(lib, r"(?<![A-Za-z])BlockChangedEvent<'_>")
        self.assertIn("ev.dimension.key().id()", lib)
        block_body = lib.split("fn block_changed(", 1)[1].split("\n    }\n", 1)[0]
        self.assertNotIn("session.dimension == ev.dimension", block_body)
        for mod in nsdk.discover_native_mods(ROOT, self.pin):
            version = tomllib.loads((mod.mod_dir / "sunrise-mod.toml").read_text(encoding="utf-8"))["version"]
            cargo_version = tomllib.loads((mod.mod_dir / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
            self.assertEqual(cargo_version, version, f"{mod.mod_id}: Cargo.toml vs sunrise-mod.toml version drift")
            readme = (mod.mod_dir / "README.md").read_text(encoding="utf-8")
            self.assertRegex(
                readme,
                rf"(?:v`{re.escape(version)}`|`v{re.escape(version)}`)",
                f"{mod.mod_id}/README.md version badge is stale",
            )
        en_guide = (ROOT / "mods" / "schem_planner" / "README.md").read_text(encoding="utf-8")
        ar_guide = (ROOT / "mods" / "schem_planner" / "README_AR.md").read_text(encoding="utf-8")
        # Both guides must carry whatever version the manifest says, not a frozen one.
        sp_version = tomllib.loads(
            (ROOT / "mods" / "schem_planner" / "sunrise-mod.toml").read_text(encoding="utf-8")
        )["version"]
        self.assertIn(f"v`{sp_version}`", en_guide)
        self.assertIn(f"الإصدار `{sp_version}`", ar_guide)
        # v0.3.3–v0.3.6 player-facing contract: Easy Place (ON by default since v0.3.6, per-session off + hold,
        # exact needed block on aimed ghosts, never placing a wrong held block first or breaking wrong blocks)
        # + default-OFF Survival-fair placer with quiet once-per-stall pauses, default-ON fair wrong-block
        # replacement, short plain have/total HUD, 14-action Controls parity, Balanced tint, single-layer floor
        # ring, 380 paired EN/AR keys, and exact Litematica display name + /litematica alias.
        for needle in (
            "/schem easy on",
            "/schem easy off",
            "/schem easy hold",
            "/schem easy [on|off|toggle|default|status]",
            "ON by default",
            "have/total",
            "Easy Place",
            "schem_planner:easy",
            "schem_planner:holo` v3",
            "schem_planner:control` v2",
            "/schem auto on",
            "/schem place once",
            "/schemkeys",
            "Balanced",
            "OFF",
            "/schem origin ground",
            "/schem auto replace on",
            "Litematica",
            "/litematica",
            "masa",
        ):
            self.assertIn(needle, en_guide, f"schem_planner/README.md missing v0.3.6 contract: {needle}")
        for needle in (
            "/schem easy on",
            "/schem easy off",
            "/schem easy hold",
            "/schem easy [on|off|toggle|default|status]",
            "مفعّل افتراضياً",
            "معك/المطلوب",
            "Easy Place",
            "schem_planner:easy",
            "schem_planner:holo` v3",
            "schem_planner:control` v2",
            "/schem auto on",
            "/schem auto replace on",
            "/schem place once",
            "/schemkeys",
            "متوازن",
            "/schem origin ground",
            "يدك فارغة",
            "Litematica",
            "/litematica",
            "masa",
        ):
            self.assertIn(needle, ar_guide, f"schem_planner/README_AR.md missing v0.3.6 contract: {needle}")
        # The key and test counts are facts about the tree, not a frozen contract: read them and
        # require both guides to state the real numbers, so a release that adds strings or tests
        # cannot leave the readmes claiming the previous release's totals.
        import json as _json

        keys = len(
            _json.loads(
                (ROOT / "mods" / "schem_planner" / "assets" / "schem_planner" / "lang" / "en_us.json").read_text(
                    encoding="utf-8"
                )
            )
        )
        arabic_keys = len(
            _json.loads(
                (ROOT / "mods" / "schem_planner" / "assets" / "schem_planner" / "lang" / "ar_sa.json").read_text(
                    encoding="utf-8"
                )
            )
        )
        self.assertEqual(keys, arabic_keys, "en_us and ar_sa key counts differ")
        # The mod's own tests only: `src/schem_core/` is vendored from `rust/schem-core` and its
        # tests belong to that crate, not to this count.
        unit_tests = sum(
            1
            for path in (ROOT / "mods" / "schem_planner" / "src").glob("*.rs")
            for line in path.read_text(encoding="utf-8").splitlines()
            if line.strip() == "#[test]"
        )
        self.assertIn(f"**{keys}**", en_guide, f"README.md does not state the real key count ({keys})")
        self.assertIn(f"**{keys}**", ar_guide, f"README_AR.md does not state the real key count ({keys})")
        self.assertIn(
            f"**{unit_tests}**", en_guide, f"README.md does not state the real unit-test count ({unit_tests})"
        )
        self.assertIn(
            f"**{unit_tests}**", ar_guide, f"README_AR.md does not state the real unit-test count ({unit_tests})"
        )
        manifest = (ROOT / "mods" / "schem_planner" / "sunrise-mod.toml").read_text(encoding="utf-8")
        catalog_meta = (ROOT / "mods" / "schem_planner" / "mod.json").read_text(encoding="utf-8")
        for text in (manifest, catalog_meta, en_guide, ar_guide):
            self.assertNotIn("No automated block placement in public", text)
            self.assertNotIn("لا يشمل وضعاً تلقائياً للبلوكات", text)

    def test_litematica_branding_keeps_schem_planner_identity_and_aliases(self) -> None:
        mod = ROOT / "mods" / "schem_planner"
        manifest = tomllib.loads((mod / "sunrise-mod.toml").read_text(encoding="utf-8"))
        self.assertEqual(manifest["id"], "schem_planner")
        self.assertEqual(manifest["name"], "Litematica")
        # The version moves with each release; these are the things that must not.
        self.assertRegex(manifest["version"], r"^0\.[4-9]\.\d+$")
        self.assertIn("not affiliated with masa", manifest["description"])

        meta = json.loads((mod / "mod.json").read_text(encoding="utf-8"))
        self.assertEqual(meta["icon"]["text"], "LM")
        self.assertIn("litematica", meta["tags"])
        self.assertIn("masa", meta["summary_en"])
        self.assertIn("masa", meta["summary_ar"])

        lang_dir = mod / "assets" / "schem_planner" / "lang"
        en = json.loads((lang_dir / "en_us.json").read_text(encoding="utf-8"))
        ar = json.loads((lang_dir / "ar_sa.json").read_text(encoding="utf-8"))
        self.assertEqual(len(en), len(ar))
        self.assertGreater(len(en), 370)
        self.assertEqual(set(en), set(ar))
        self.assertEqual(en["schem_planner.keys.category"], "Litematica")
        self.assertEqual(ar["schem_planner.keys.category"], "Litematica")
        for side in (en, ar):
            self.assertNotEqual(side["schem_planner.msg.auto_short.unsupported"], "Fluid/NBT")
            self.assertIn("/litematica", side["schem_planner.msg.help_brand"])
            self.assertIn("masa", side["schem_planner.msg.help_brand"])
            for key, value in side.items():
                self.assertNotIn("Schematic Build Planner", value, key)
                self.assertNotIn("Litematica for Starling", value, key)

        for rel in ("sunrise-mod.toml", "mod.json", "README.md", "README_AR.md"):
            self.assertNotIn("Litematica for Starling", (mod / rel).read_text(encoding="utf-8"), rel)

        commands = (mod / "src" / "commands.rs").read_text(encoding="utf-8")
        self.assertIn('const COMMAND_ALIAS: &str = "litematica";', commands)
        self.assertIn('usage.strip_prefix("schem")?', commands)
        self.assertIn("rest.starts_with(' ')", commands)
        self.assertIn("bind(ev, shared, &alias, f);", commands)
        self.assertIn("usage: &str, f: Handler", commands)
        self.assertNotIn("usage: &'static str", commands)
        self.assertIn("fn litematica_alias_mirrors_only_schem_usages()", commands)
        self.assertIn('tr0(\n                "msg.help_brand",', commands)

        holo = (mod / "src" / "holo.rs").read_text(encoding="utf-8")
        controls = (mod / "src" / "controls.rs").read_text(encoding="utf-8")
        easy = (mod / "src" / "easy_place.rs").read_text(encoding="utf-8")
        self.assertIn('HOLO_CHANNEL: &str = "schem_planner:holo"', holo)
        self.assertIn('HOLO_WIRE_VERSION: &str = "3"', holo)
        self.assertIn('CONTROL_CHANNEL: &str = "schem_planner:control"', controls)
        self.assertIn('CONTROL_WIRE_VERSION: &str = "2"', controls)
        self.assertIn('EASY_CHANNEL: &str = "schem_planner:easy"', easy)
        self.assertIn('EASY_WIRE_VERSION: &str = "1"', easy)
        # Compact phone sidebar title and saved-state filename stay stable for width & in-place upgrades.
        session = (mod / "src" / "session.rs").read_text(encoding="utf-8")
        self.assertIn('"Schem: %s"', session)
        self.assertIn("schem_planner.state", session)
        # v0.3.6 UX guardrails: Easy starts ON, short plain HUD, once-per-stall pause chat.
        self.assertIn("hud_lines: 4,", session)
        self.assertIn("easy_place_default: true,", session)
        self.assertIn("hud_item_value", session)
        auto_core = (mod / "src" / "auto_core.rs").read_text(encoding="utf-8")
        self.assertIn("PAUSE_FLAP_MIN_INTERVAL: u64 = 20", auto_core)
        self.assertNotIn("PAUSE_CHAT_INTERVAL", auto_core)
        self.assertIn('("schem easy hold [state:word]", easy_hold_cmd)', commands)
        self.assertIn("loaded_quick_lines", commands)


class ColossusGateTests(unittest.TestCase):
    def test_bilingual_settings_and_source_boundary(self) -> None:
        mod = ROOT / "mods" / "colossus"
        lang = mod / "assets" / "colossus" / "lang"
        en, ar = [json.loads((lang / f"{name}.json").read_text(encoding="utf-8"))
                  for name in ("en_us", "ar_sa")]
        rust = "\n".join(file.read_text(encoding="utf-8") for file in sorted((mod / "src").glob("*.rs")))
        self.assertEqual(en.keys(), ar.keys())
        self.assertEqual(set(en) - {"colossus.name"}, set(re.findall(r'"(colossus\.settings\.[^"]+)"', rust)))
        self.assertTrue(all(value.strip() for table in (en, ar) for value in table.values()))
        self.assertIn("#![deny(unsafe_code)]", rust)
        self.assertNotRegex(rust.replace("#![deny(unsafe_code)]", ""),
                            r"\bunsafe\b|std::(?:net|process|fs)|Command::new|dlopen|libc::|env!|include_bytes|File::|OpenOptions|write_all")


class WaylightGateTests(unittest.TestCase):
    def test_icon_pngs_and_bitmap_font_match_rust_stencils(self) -> None:
        mod = ROOT / "mods" / "waylight"
        assets = mod / "assets" / "waylight"
        rust = (mod / "src" / "icons.rs").read_text(encoding="utf-8")
        names = re.findall(r'"waylight:(icon_[a-z]+)"', rust)
        rows = re.findall(r'^\s*"([.OHWS]{16})",$', rust, re.M)
        self.assertEqual(len(names), 12)
        self.assertEqual(len(rows), 16 * len(names))
        palette = {".": bytes(4), "O": bytes.fromhex("10141cff"), "H": bytes.fromhex("ffffffff"),
                   "W": bytes.fromhex("d6dce4ff"), "S": bytes.fromhex("96a0afff")}

        def pixels(path: Path, w: int, h: int) -> list[bytes]:
            data = path.read_bytes()
            self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
            pos, packed, done = 8, bytearray(), False
            while pos < len(data):
                n, tag = struct.unpack_from(">I4s", data, pos)
                body = data[pos + 8:pos + 8 + n]
                self.assertEqual(zlib.crc32(tag + body), struct.unpack_from(">I", data, pos + 8 + n)[0])
                if tag == b"IHDR":
                    self.assertEqual(struct.unpack(">IIBBBBB", body), (w, h, 8, 6, 0, 0, 0))
                elif tag == b"IDAT":
                    packed.extend(body)
                elif tag == b"IEND":
                    done = True
                pos += n + 12
            self.assertTrue(done)
            raw = zlib.decompress(packed)
            stride = w * 4 + 1
            self.assertEqual(len(raw), h * stride)
            self.assertEqual(raw[::stride], bytes(h))
            return [raw[y * stride + 1:(y + 1) * stride] for y in range(h)]

        font = json.loads((assets / "font" / "icons.json").read_text(encoding="utf-8"))["providers"][0]
        self.assertEqual((font["type"], font["file"], font["height"], font["ascent"]),
                         ("bitmap", "waylight:font/icons.png", 16, 15))
        self.assertEqual([len(row) for row in font["chars"]], [6, 6])
        self.assertEqual(list(map(ord, "".join(font["chars"]))), list(range(0xE000, 0xE00C)))
        atlas = pixels(assets / "textures" / "font" / "icons.png", 96, 32)
        for i, name in enumerate(names):
            expected = [b"".join(palette[c] for c in row) for row in rows[i * 16:(i + 1) * 16]]
            image = pixels(assets / "textures" / "gui" / "sprites" / f"{name}.png", 16, 16)
            self.assertEqual(image, expected, name)
            self.assertEqual(image, [atlas[i // 6 * 16 + y][i % 6 * 64:(i % 6 + 1) * 64] for y in range(16)], name)
            self.assertIn(0, b"".join(image)[3::4], name)
            self.assertIn(255, b"".join(image)[3::4], name)

    def test_dialog_locales_cover_labels_and_command_feedback(self) -> None:
        mod = ROOT / "mods" / "waylight"
        lang = mod / "assets" / "waylight" / "lang"
        en, ar = [json.loads((lang / f"{name}.json").read_text(encoding="utf-8"))
                  for name in ("en_us", "ar_sa")]
        self.assertEqual(en.keys(), ar.keys())
        rust = "\n".join(path.read_text(encoding="utf-8") for path in (mod / "src").glob("*.rs"))
        referenced = {"waylight." + key for key in re.findall(r'\b(?:words|tr)\("([a-z_]+)"', rust)}
        referenced.update("waylight." + key for key in re.findall(r'"(symbol_[a-z_]+)"', rust))
        self.assertEqual(set(en), referenced | set(re.findall(r'"(waylight\.(?:key|settings)\.[^"]+)"', rust)))
        for key in en:
            self.assertEqual(en[key].count("%s"), ar[key].count("%s"), key)
        self.assertNotIn("send_chat(", rust, "local navigation should not use the server chat path")


if __name__ == "__main__":
    unittest.main(verbosity=2)
