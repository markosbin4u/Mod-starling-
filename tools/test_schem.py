#!/usr/bin/env python3
"""Unit, golden, roundtrip, and optional Rust/Python cross-checks for tools/schem.py.

Run standalone (stdlib only):
    python3 tools/test_schem.py

With the Rust CLI built (or in CI):
    SCHEM_CLI=rust/target/debug/schem-cli python3 tools/test_schem.py
    SCHEM_REQUIRE_RUST=1 python3 tools/test_schem.py   # fail if schem-cli is absent

Real user sample (auto-detected via $SCHEM_SAMPLE or google_drive/):
    SCHEM_SAMPLE=/path/to/mansin-medieval-ub7ndx24.litematic python3 tools/test_schem.py
"""

from __future__ import annotations

import json
import os
import random
import re
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import schem  # noqa: E402

ROOT = schem.REPO_ROOT


def reference_pack(values: list[int], bits: int) -> list[int]:
    """Independent big-int bitstream model: bit `i*bits + b` = bit `b` of values[i]."""
    stream = 0
    for i, v in enumerate(values):
        stream |= (v & ((1 << bits) - 1)) << (i * bits)
    n = max(1, (len(values) * bits + 63) // 64)
    words = [(stream >> (64 * w)) & 0xFFFF_FFFF_FFFF_FFFF for w in range(n)]
    return [w - (1 << 64) if w >= (1 << 63) else w for w in words]


class NBTTests(unittest.TestCase):
    def test_roundtrip_gzip_raw_and_zlib(self) -> None:
        root = {
            "b": schem.TagByte(-5),
            "s": schem.TagShort(-1234),
            "i": schem.TagInt(-(1 << 30)),
            "l": schem.TagLong((1 << 62) + 7),
            "d": 1.25,
            "str": 'quote " backslash \\ newline\n arabic: تجربة',
            "bytes": schem.ByteArray(bytes([0, 127, 128, 255])),
            "list": schem.TagList(3, [schem.TagInt(1), schem.TagInt(2)]),
            "empty": schem.TagList(10, []),
            "ints": schem.IntArray([-1, 0, (1 << 31) - 1]),
            "longs": schem.LongArray([-(1 << 63), -1, 0, (1 << 63) - 1]),
            "nested": {"x": schem.TagInt(46), "y": schem.TagInt(38), "z": schem.TagInt(34)},
        }
        gz = schem.write_nbt(root)
        self.assertEqual(gz[:2], b"\x1f\x8b")
        self.assertEqual(schem.write_nbt(root), gz, "gzip output must be deterministic (mtime=0)")
        for blob in (gz, schem.write_nbt(root, compress=False)):
            back = schem.read_nbt(blob)
            self.assertEqual(back, root)
            self.assertIsInstance(back["b"], schem.TagByte)
            self.assertIsInstance(back["l"], schem.TagLong)
            self.assertEqual(schem.tag_int(back["s"]), -1234)
            self.assertIsNone(schem.tag_int(back["str"]))
        raw = schem.write_nbt(root, compress=False)
        zl = zlib.compress(raw)
        self.assertEqual(schem.read_nbt(zl), root)

    def test_modified_utf8_nul_decodes(self) -> None:
        # Java's C0 80 is a two-byte encoding of U+0000: root name + compound key "k<NUL>".
        blob = bytes([10, 0, 2, 0xC0, 0x80, 3, 0, 3]) + b"k\xc0\x80" + struct.pack(">i", 7) + bytes([0])
        back = schem.read_nbt(blob)
        self.assertEqual(back["k\x00"], 7)

    def test_truncated_and_non_compound_rejected(self) -> None:
        for bad in (b"", b"not nbt", bytes([9, 0, 0]), bytes([10, 0, 0, 1, 0, 1, 120])):
            with self.subTest(bad=bad):
                with self.assertRaises(schem.SchemError):
                    schem.read_nbt(bad)

    def test_negative_array_length_rejected(self) -> None:
        # Compound { "l": TAG_Long_Array(length = -1) }
        blob = bytes([10, 0, 0, 12, 0, 1, ord("l")]) + struct.pack(">i", -1) + bytes([0])
        with self.assertRaises(schem.SchemError):
            schem.read_nbt(blob)


class BitArrayTests(unittest.TestCase):
    def test_bits_for_matches_palette_boundaries(self) -> None:
        expected = {1: 2, 2: 2, 3: 2, 4: 2, 5: 3, 8: 3, 9: 4, 17: 5, 33: 6, 65: 7, 129: 8, 256: 8, 257: 9, 288: 9}
        for n, bits in expected.items():
            self.assertEqual(schem.bits_for(n), bits, f"palette_len={n}")

    def test_straddling_pack_unpack_matches_bigint_model(self) -> None:
        rng = random.Random(20261207)
        for bits in list(range(2, 17)) + [31, 32]:
            for length in (1, 7, 8, 15, 64, 135, 257):
                values = [rng.getrandbits(bits) for _ in range(length)]
                longs = schem.pack_indices(values, bits)
                self.assertEqual(longs, reference_pack(values, bits), f"bits={bits} len={length}")
                self.assertTrue(all(-(1 << 63) <= w < (1 << 63) for w in longs))
                self.assertEqual(schem.unpack_indices(longs, bits, length), values)

    def test_short_long_array_and_mansin_shape(self) -> None:
        # 64,155 cells x 9 bits = 577,395 bits -> 9,022 longs (NOT ceil(64155 / 7) = 9,165).
        self.assertEqual(schem.required_longs(64_155, 9), 9_022)
        with self.assertRaises(schem.SchemError):
            schem.unpack_indices([0] * 9_021, 9, 64_155)


class MaterialTests(unittest.TestCase):
    def test_special_state_multipliers(self) -> None:
        cases = [
            (schem.BlockState.make("stone"), 1),
            (schem.BlockState.make("oak_slab", {"type": "double"}), 2),
            (schem.BlockState.make("oak_slab", {"type": "top"}), 1),
            (schem.BlockState.make("snow", {"layers": "5"}), 5),
            (schem.BlockState.make("sea_pickle", {"pickles": "3"}), 3),
            (schem.BlockState.make("turtle_egg", {"eggs": "4"}), 4),
            (schem.BlockState.make("pink_petals", {"flower_amount": "4"}), 4),
            (schem.BlockState.make("white_candle", {"candles": "3"}), 3),
            (schem.BlockState.make("oak_door", {"half": "upper"}), 0),
            (schem.BlockState.make("tall_grass", {"half": "upper"}), 0),
            (schem.BlockState.make("red_bed", {"part": "head"}), 0),
            (schem.BlockState.make("red_bed", {"part": "foot"}), 1),
            (schem.BlockState.make("glow_lichen", {"down": "true", "north": "true", "up": "false"}), 2),
            (schem.BlockState.make("glow_lichen"), 1),
            (schem.BlockState.make("piston_head"), 0),
            (schem.BlockState.make("bubble_column"), 0),
            (schem.BlockState.make("structure_void"), 0),
            (schem.BlockState.make("cave_air"), 0),
        ]
        for state, want in cases:
            with self.subTest(state=state.to_full()):
                self.assertEqual(schem.items_for_state(state), want)

    def test_crop_seed_and_bucket_mapping(self) -> None:
        self.assertEqual(schem.item_for_state(schem.BlockState.make("wheat", {"age": "7"})), ("minecraft:wheat_seeds", 1))
        self.assertEqual(schem.item_for_state(schem.BlockState.make("carrots", {"age": "3"})), ("minecraft:carrot", 1))
        self.assertEqual(schem.item_for_state(schem.BlockState.make("water")), ("minecraft:water_bucket", 1))
        self.assertEqual(schem.item_for_state(schem.BlockState.make("lava")), ("minecraft:lava_bucket", 1))
        self.assertIsNone(schem.item_for_state(schem.BlockState.make("oak_door", {"half": "upper"})))

    def test_container_math_edges_and_spruce_planks(self) -> None:
        self.assertEqual(
            schem.container_counts(0),
            {"count": 0, "stacks": 0, "remainder": 0, "shulker_boxes": 0, "double_chests": 0, "stack_size": 64},
        )
        self.assertEqual(schem.container_counts(64)["stacks"], 1)
        self.assertEqual(schem.container_counts(64)["remainder"], 0)
        self.assertEqual(schem.container_counts(1728)["shulker_boxes"], 1)
        self.assertEqual(schem.container_counts(1729)["shulker_boxes"], 2)
        self.assertEqual(schem.container_counts(3456)["double_chests"], 1)
        self.assertEqual(schem.container_counts(3457)["double_chests"], 2)
        planks = schem.container_counts(2530)
        self.assertEqual((planks["stacks"], planks["remainder"], planks["shulker_boxes"], planks["double_chests"]), (39, 34, 2, 1))


class FixtureTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.tmp = tempfile.TemporaryDirectory(prefix="schem-test-")
        cls.dir = Path(cls.tmp.name) / "fixtures"
        cls.manifest = schem.make_fixtures(cls.dir)

    @classmethod
    def tearDownClass(cls) -> None:
        cls.tmp.cleanup()

    def test_manifest_expectations_and_determinism(self) -> None:
        other = Path(self.tmp.name) / "again"
        second = schem.make_fixtures(other)
        self.assertEqual(self.manifest, second, "fixtures must be byte-reproducible")
        self.assertEqual(len(self.manifest["fixtures"]), 8)
        for entry in self.manifest["fixtures"]:
            report, cjson = schem.analyze_bytes((self.dir / entry["path"]).read_bytes())
            self.assertEqual(report["schema"], schem.REPORT_SCHEMA)
            for key, want in entry["expect"].items():
                self.assertEqual(report[key], want, f"{entry['path']}:{key}")
            self.assertEqual(json.loads(cjson), report)
            self.assertEqual(schem.canonical_json(json.loads(cjson)), cjson)

    def test_straddling_fixture_materials(self) -> None:
        report, cjson = schem.analyze_bytes((self.dir / "straddle_v7.litematic").read_bytes())
        mats = {r["item"]: r["count"] for r in report["materials"]}
        self.assertEqual(mats["minecraft:oak_slab"], 2)
        self.assertEqual(mats["minecraft:snow"], 4)
        self.assertEqual(mats["minecraft:water_bucket"], 1)
        self.assertEqual(mats["minecraft:wheat_seeds"], 1)
        self.assertEqual(mats["test:state_287[slot=287]"] if "test:state_287[slot=287]" in mats else mats["test:state_287"], 5)
        self.assertNotIn("minecraft:oak_door", mats)
        self.assertNotIn("minecraft:structure_void", mats)
        self.assertEqual((report["blocks"], report["air_cells"], report["structure_void_cells"]), (11, 123, 1))
        self.assertIn('\\"9-bit\\"\\nFixture', cjson)
        no_fluids, _ = schem.analyze_bytes((self.dir / "straddle_v7.litematic").read_bytes(), include_fluids=False)
        self.assertNotIn("minecraft:water_bucket", {r["item"] for r in no_fluids["materials"]})
        no_layers, _ = schem.analyze_bytes((self.dir / "straddle_v7.litematic").read_bytes(), include_layers=False)
        self.assertEqual(no_layers["layers"], [])

    def test_negative_v6_multi_region_and_unicode(self) -> None:
        report, _ = schem.analyze_bytes((self.dir / "negative_v6.litematic").read_bytes())
        self.assertEqual(report["format_version"], 6)
        self.assertEqual([r["name"] for r in report["regions"]], ["alpha", "zneg"])
        zneg = next(r for r in report["regions"] if r["name"] == "zneg")
        self.assertEqual((zneg["position"], zneg["raw_size"], zneg["min"], zneg["size"]), ([2, 0, 3], [-3, 2, -4], [0, 0, 0], [3, 2, 4]))
        self.assertEqual(report["author"], "مختبر")
        self.assertEqual(sum(row["blocks"] for row in report["layers"]), report["blocks"])

    def test_sponge_varint_and_error_paths(self) -> None:
        for name in ("sponge_v2.schem", "sponge_v3.schem"):
            report, _ = schem.analyze_bytes((self.dir / name).read_bytes())
            self.assertEqual(report["blocks"], 3)
            self.assertEqual(report["air_cells"], 1)
        # Truncated varint stream.
        v2 = schem.read_nbt((self.dir / "sponge_v2.schem").read_bytes())
        v2["BlockData"] = schem.ByteArray(b"\x80")
        with self.assertRaises(schem.SchemError):
            schem.analyze_bytes(schem.write_nbt(v2))
        # Unknown palette id in block data.
        v2["BlockData"] = schem.ByteArray(b"\x07\x00\x00\x00")
        with self.assertRaises(schem.SchemError):
            schem.analyze_bytes(schem.write_nbt(v2))

    def test_structure_void_and_double_slab(self) -> None:
        report, _ = schem.analyze_bytes((self.dir / "structure.nbt").read_bytes())
        self.assertEqual((report["blocks"], report["structure_void_cells"], report["air_cells"]), (2, 6, 0))
        mats = {r["item"]: r["count"] for r in report["materials"]}
        self.assertEqual(mats, {"minecraft:oak_slab": 2, "minecraft:stone": 1})

    def test_mcedit_table_neighbors_and_tile_entity_color(self) -> None:
        report, _ = schem.analyze_bytes((self.dir / "mcedit.schematic").read_bytes())
        states = {r["state"]: r["count"] for r in report["state_totals"]}
        self.assertEqual(states.get("minecraft:granite"), 1, "indented legacy table rows must not decode as air")
        self.assertEqual(states.get("minecraft:birch_planks"), 1)
        self.assertEqual(states.get("minecraft:grass_block[snowy=true]"), 1)
        self.assertEqual(states.get("minecraft:light_blue_bed[facing=south,occupied=false,part=foot]"), 1)
        mats = {r["item"]: r["count"] for r in report["materials"]}
        self.assertEqual(mats["minecraft:oak_door"], 1, "upper door half must not double-count")
        self.assertEqual(mats["minecraft:light_blue_bed"], 1, "bed head must not double-count")
        self.assertNotIn("minecraft:red_bed", mats)
        self.assertEqual(report["block_entities"], 1)

    def test_roundtrip_preserves_every_cell(self) -> None:
        for entry in self.manifest["fixtures"]:
            schem_in, _ = schem.load_schematic((self.dir / entry["path"]).read_bytes())
            out_bytes = schem.to_litematic_bytes(schem_in)
            schem_out, fmt = schem.load_schematic(out_bytes)
            self.assertEqual(fmt.kind, "litematic")
            self.assertEqual(schem_out.version, 7)
            self.assertEqual(schem_out.block_count(), schem_in.block_count())
            by_name = {r.name: r for r in schem_out.regions}
            for r in schem_in.regions:
                self.assertEqual(by_name[r.name].indices, r.indices, entry["path"])

    def test_extent_and_version_guards(self) -> None:
        v6 = schem.read_nbt((self.dir / "negative_v6.litematic").read_bytes())
        v6["Version"] = schem.TagInt(8)
        with self.assertRaises(schem.SchemError):
            schem.load_schematic(schem.write_nbt(v6))
        v6["Version"] = schem.TagInt(6)
        v6["Regions"]["zneg"]["Position"] = {"x": schem.TagInt((1 << 31) - 1), "y": schem.TagInt(0), "z": schem.TagInt(3)}
        with self.assertRaises(schem.SchemError):
            schem.load_schematic(schem.write_nbt(v6))


class LegacyTableSyncTests(unittest.TestCase):
    def test_tsv_matches_rust_embedded_table_and_all_rows_parse(self) -> None:
        tsv = schem.LEGACY_TABLE_PATH.read_text(encoding="utf-8")
        lib = (ROOT / "rust" / "schem-core" / "src" / "lib.rs").read_text(encoding="utf-8")
        match = re.search(r'pub const TABLE: &str = r#"(.*?)"#;', lib, re.S)
        self.assertIsNotNone(match)
        assert match is not None
        self.assertEqual(tsv, match.group(1) + "\n", "Python TSV and Rust TABLE must stay identical")
        rows = [line for line in tsv.splitlines() if line and not line.startswith("#")]
        self.assertEqual(len(rows), 1695)
        for line in rows:
            self.assertFalse(line[0].isspace(), f"indented row: {line!r}")
        self.assertEqual(schem.legacy_state(1 << 4 | 1).name, "minecraft:granite")
        self.assertEqual(schem.legacy_state(5 << 4 | 2).name, "minecraft:birch_planks")
        self.assertEqual(schem.legacy_state(1 << 4 | 15).name, "minecraft:stone")

    def test_printer_module_is_not_in_standalone_core(self) -> None:
        lib = (ROOT / "rust" / "schem-core" / "src" / "lib.rs").read_text(encoding="utf-8")
        self.assertNotIn("pub mod printer", lib)
        self.assertNotIn("litematica_core", lib)
        lock = (ROOT / "rust" / "Cargo.lock").read_text(encoding="utf-8")
        self.assertIn('name = "schem-core"', lock)
        self.assertIn('name = "schem-cli"', lock)
        self.assertIn('name = "flate2"', lock)


class RealSampleGoldenTests(unittest.TestCase):
    def setUp(self) -> None:
        self.sample = next((p for p in schem.default_sample_candidates() if p.is_file()), None)
        if self.sample is None:
            self.skipTest("local mansin-medieval sample not present (set SCHEM_SAMPLE to run)")

    def test_matches_recorded_golden_and_header_total(self) -> None:
        lines = schem.verify_golden(self.sample)
        self.assertIn("10,475", lines[0])
        data = self.sample.read_bytes()
        root = schem.read_nbt(data)
        self.assertEqual(schem.compound_int(root["Metadata"], "TotalBlocks"), 10_475)
        self.assertEqual(schem.compound_int(root, "SubVersion"), 1)
        region = next(iter(root["Regions"].values()))
        longs = region["BlockStates"].data
        self.assertEqual(len(longs), 9_022)
        self.assertEqual(len(longs), schem.required_longs(64_155, schem.bits_for(288)))
        report, _ = schem.analyze_bytes(data)
        self.assertEqual(sum(row["blocks"] for row in report["layers"]), 10_475)
        self.assertEqual(len(report["layers"]), 39)

    def test_real_sample_roundtrip_preserves_all_64155_cells(self) -> None:
        schem_in, _ = schem.load_schematic(self.sample.read_bytes())
        schem_out, _ = schem.load_schematic(schem.to_litematic_bytes(schem_in))
        self.assertEqual(schem_out.block_count(), 10_475)
        self.assertEqual(schem_out.regions[0].indices, schem_in.regions[0].indices)
        self.assertEqual(schem_out.regions[0].block_entities, schem_in.regions[0].block_entities)

    def test_golden_detects_tampered_expectation(self) -> None:
        golden = json.loads(schem.GOLDEN_MANSIN_PATH.read_text(encoding="utf-8"))
        golden["report"]["blocks"] += 1
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "bad.golden.json"
            bad.write_text(json.dumps(golden), encoding="utf-8")
            with self.assertRaises(schem.SchemError):
                schem.verify_golden(self.sample, bad)


class CliTests(unittest.TestCase):
    def run_cli(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(schem.TOOLS_DIR / "schem.py"), *args],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_report_outputs_and_errors(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            fdir = Path(tmp) / "fx"
            schem.make_fixtures(fdir)
            sample = fdir / "straddle_v7.litematic"
            out_json = Path(tmp) / "out" / "r.json"
            out_md = Path(tmp) / "out" / "r.md"
            out_tsv = Path(tmp) / "out" / "r.tsv"
            proc = self.run_cli(
                "report", str(sample), "--json", "--out-json", str(out_json), "--out-md", str(out_md), "--out-tsv", str(out_tsv)
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertEqual(json.loads(proc.stdout)["blocks"], 11)
            self.assertEqual(out_json.read_text(encoding="utf-8"), proc.stdout)
            self.assertIn("Schematic report:", out_md.read_text(encoding="utf-8"))
            self.assertTrue(out_tsv.read_text(encoding="utf-8").startswith("item_id\tcount\t"))

            tsv = self.run_cli("report", str(sample), "--tsv")
            self.assertEqual(tsv.returncode, 0)
            self.assertIn("minecraft:snow\t4\t0\t4\t1\t1", tsv.stdout)

            ins = self.run_cli("inspect", str(sample))
            self.assertEqual(ins.returncode, 0)
            self.assertIn("9 x 5 x 3", ins.stdout)

            lay = self.run_cli("layers", str(sample), "--json")
            self.assertEqual(lay.returncode, 0)
            self.assertEqual(sum(r["blocks"] for r in json.loads(lay.stdout)), 11)

            rt = self.run_cli("roundtrip", str(fdir / "sponge_v3.schem"), str(Path(tmp) / "converted.litematic"))
            self.assertEqual(rt.returncode, 0, rt.stderr)
            self.assertIn("verified v7", rt.stdout)

            bad = self.run_cli("inspect", str(Path(tmp) / "missing.litematic"))
            self.assertEqual(bad.returncode, 2)
            self.assertIn("error:", bad.stderr)


class CiAnnotateAndWorkflowTests(unittest.TestCase):
    def test_success_and_failure_annotations_preserve_exit_and_escape(self) -> None:
        sys.path.insert(0, str(schem.TOOLS_DIR))
        import ci_annotate  # noqa: PLC0415

        ok = ci_annotate.annotation_for("running 47 tests\n100%\ntest result: ok. 47 passed; 0 failed\n", 0)
        self.assertTrue(ok.startswith("::notice::"))
        self.assertIn("47 passed", ok)
        self.assertNotIn("%0A100%", ok)

        bad_log = "error[E0308]: 100% mismatched types\n  --> schem-core/src/report.rs:12:5\n   |\n"
        err = ci_annotate.annotation_for(bad_log, 101, schem.REPO_ROOT / "rust")
        self.assertTrue(err.startswith("::error file=schem-core/src/report.rs,line=12,col=5::"))
        self.assertIn("100%25", err)
        self.assertIn("%0A", err)
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / "t.log"
            log.write_text(bad_log, encoding="utf-8")
            proc = subprocess.run(
                [sys.executable, str(schem.TOOLS_DIR / "ci_annotate.py"), str(log), "101"],
                capture_output=True,
                text=True,
                check=False,
                env={**os.environ, "GITHUB_WORKSPACE": str(schem.REPO_ROOT / "rust")},
            )
            self.assertEqual(proc.returncode, 101)

    def test_workflow_yaml_block_scalars_keep_indentation(self) -> None:
        # Without PyYAML: guard against unindented heredoc bodies breaking `run: |` blocks.
        top_level = re.compile(r"^(name|on|permissions|env|concurrency|defaults|jobs):(?:\s|$)")
        for wf in sorted((ROOT / ".github" / "workflows").glob("*.yml")):
            for lineno, line in enumerate(wf.read_text(encoding="utf-8").splitlines(), start=1):
                if line and not line.startswith((" ", "#")):
                    self.assertRegex(line, top_level, f"{wf.name}:{lineno} dedents to column 0")

    def test_pure_inflate_and_vendored_crate_are_gated_in_ci(self) -> None:
        wf = (ROOT / ".github" / "workflows" / "schematics.yml").read_text(encoding="utf-8")
        self.assertIn("cargo test --locked -p schem-core --no-default-features --all-targets", wf)
        self.assertIn("cargo clippy --locked -p schem-core --no-default-features --all-targets -- -D warnings", wf)
        self.assertIn("sync_schem_core.py", wf)
        self.assertIn("--check", wf)
        self.assertIn("vendored-schem-core", wf)
        self.assertIn('"$VENDORED/Cargo.toml"', wf)
        self.assertIn("--pure-inflate", wf)
        cli = (ROOT / "rust" / "schem-cli" / "src" / "main.rs").read_text(encoding="utf-8")
        self.assertIn('"--pure-inflate"', cli)
        self.assertIn("report::analyze_bytes_pure", cli)


class RustCrossCheckTests(unittest.TestCase):
    def test_rust_and_python_canonical_json_are_byte_identical(self) -> None:
        cli = schem.discover_rust_cli()
        if cli is None:
            if os.environ.get("SCHEM_REQUIRE_RUST") == "1":
                self.fail("SCHEM_REQUIRE_RUST=1 but schem-cli was not found (set SCHEM_CLI)")
            self.skipTest("schem-cli not built locally; CI runs this with SCHEM_REQUIRE_RUST=1")
        with tempfile.TemporaryDirectory() as tmp:
            fdir = Path(tmp) / "fx"
            schem.make_fixtures(fdir)
            lines = schem.cross_check_with_cli(fdir, cli)
            self.assertEqual(len(lines), 8)
            # Also cross-check the real sample across flate2, pure inflate and Python when present.
            sample = next((p for p in schem.default_sample_candidates() if p.is_file()), None)
            if sample is not None:
                proc = subprocess.run([str(cli), "report", str(sample), "--json"], capture_output=True, text=True, check=True)
                pure = subprocess.run(
                    [str(cli), "report", str(sample), "--json", "--pure-inflate"],
                    capture_output=True,
                    text=True,
                    check=True,
                )
                _, py_json = schem.analyze_bytes(sample.read_bytes())
                self.assertEqual(proc.stdout.rstrip("\n"), py_json, "real sample Rust vs Python JSON")
                self.assertEqual(pure.stdout, proc.stdout, "real sample pure-inflate vs flate2 JSON")


if __name__ == "__main__":
    unittest.main(verbosity=2)
