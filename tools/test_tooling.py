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
            ("mods/schem_planner/icon.png", (128, 128)),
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
        self.assertEqual(choice_sizes, {"hud_mode": 4, "layer_scope": 5, "material_sort": 3})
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
        orphan = sorted(set(en) - used)
        self.assertEqual(orphan, [], f"unreferenced translation keys: {orphan}")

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


if __name__ == "__main__":
    unittest.main(verbosity=2)
