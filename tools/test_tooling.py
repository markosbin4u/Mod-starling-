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
import tempfile
import tomllib
import unittest
import zipfile

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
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
        ):
            data = (ROOT / rel).read_bytes()
            self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n", rel)
            self.assertEqual(struct.unpack(">II", data[16:24]), expected, rel)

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


if __name__ == "__main__":
    unittest.main(verbosity=2)
