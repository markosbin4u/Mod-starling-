//! Extra regression fixtures for Stage 1: 9-bit straddling palettes (like real
//! Litematica v7 / SubVersion 1 files with >256 states), negative sizes, and
//! canonical report material math.

use crate::formats::{self, Format};
use crate::report::{self, ReportOptions};
use crate::schematic::{BlockState, Metadata, RegionBuilder, Schematic};

fn wide_palette_schematic() -> Schematic {
    // 9 x 5 x 3 = 135 cells, 288 palette states -> 9 bits/entry; entries at indices
    // 7, 14, ... cross a u64 boundary (7*9 = 63 -> bits 63..71).
    let size = [9, 5, 3];
    let mut b = RegionBuilder::new(size);
    let mut ids = vec![
        b.intern(BlockState::air()), // 0
        b.intern(BlockState::new("minecraft:stone", &[])), // 1
        b.intern(BlockState::new(
            "minecraft:oak_slab",
            &[("type", "double"), ("waterlogged", "false")],
        )), // 2
        b.intern(BlockState::new(
            "minecraft:oak_door",
            &[("facing", "north"), ("half", "upper"), ("hinge", "left"), ("open", "false"), ("powered", "false")],
        )), // 3 -> 0 items
        b.intern(BlockState::new("minecraft:snow", &[("layers", "4")])), // 4
        b.intern(BlockState::new("minecraft:water", &[("level", "0")])), // 5
        b.intern(BlockState::new("minecraft:wheat", &[("age", "7")])), // 6
        b.intern(BlockState::new("minecraft:structure_void", &[])), // 7
    ];
    for k in 8..288 {
        let slot = k.to_string();
        ids.push(b.intern(BlockState::new(&format!("test:state_{k}"), &[("slot", slot.as_str())])));
    }
    for y in 0..size[1] {
        for z in 0..size[2] {
            for x in 0..size[0] {
                let i = (y * size[2] + z) * size[0] + x;
                let pick: usize = match i {
                    0 => 1,
                    7 => 2,   // straddles bits 63..72
                    14 => 3,  // upper door half -> no extra item
                    21 => 4,  // 4 snow layers
                    28 => 5,  // water bucket
                    35 => 6,  // wheat seeds
                    42 => 7,  // structure void: neither block nor material
                    n if n % 25 == 0 => 287,
                    _ => 0,
                };
                b.set([x, y, z], ids[pick]);
            }
        }
    }
    Schematic {
        version: 7,
        data_version: 4671,
        metadata: Metadata {
            name: "Straddle \"9-bit\"\nFixture".into(),
            author: "Starling Mods".into(),
            ..Metadata::default()
        },
        regions: vec![b.finish("wide", Vec::new())],
    }
}

#[test]
fn straddling_v7_roundtrip_and_materials() {
    let s = wide_palette_schematic();
    let bytes = s.to_bytes();
    let (loaded, fmt) = formats::load(&bytes).unwrap();
    assert_eq!(fmt, Format::Litematic);
    // 6 real blocks (indices 0,7,14,21,28,35) + multiples of 25 (25,50,75,100,125)
    // = 11 non-air/non-void cells, 1 structure void (42), 123 air cells.
    assert_eq!(loaded.block_count(), 11);

    let (json, md) = report::analyze_bytes(&bytes, ReportOptions::default()).unwrap();
    assert!(json.starts_with("{\"air_cells\":123,"));
    assert!(json.contains("\\\"9-bit\\\"\\nFixture"));
    assert!(json.contains("\"item\":\"minecraft:oak_slab\",\"remainder\":2,\"shulker_boxes\":1,\"stack_size\":64,\"stacks\":0"));
    // Double slab = 2 items; snow layers=4 -> 4; water -> 1 bucket; wheat -> 1 seeds; upper door -> 0.
    assert!(json.contains("{\"count\":4,\"double_chests\":1,\"item\":\"minecraft:snow\""));
    assert!(json.contains("{\"count\":2,\"double_chests\":1,\"item\":\"minecraft:oak_slab\""));
    assert!(json.contains("{\"count\":1,\"double_chests\":1,\"item\":\"minecraft:water_bucket\""));
    assert!(json.contains("{\"count\":1,\"double_chests\":1,\"item\":\"minecraft:wheat_seeds\""));
    assert!(!json.contains("\"item\":\"minecraft:oak_door\""));
    assert!(!json.contains("\"item\":\"minecraft:structure_void\""));
    assert!(md.contains("Straddle \"9-bit\""));

    let (no_fluids, _) = report::analyze_bytes(
        &bytes,
        ReportOptions { include_fluids: false, include_layers: true },
    )
    .unwrap();
    assert!(!no_fluids.contains("water_bucket"));
}

#[test]
fn pure_inflate_backend_matches_default_on_all_wrappers() {
    let s = wide_palette_schematic();
    let root = crate::nbt::read_file_bytes(&s.to_bytes(), crate::schematic::MAX_UNPACKED).unwrap();
    let plain = crate::nbt::write("", &root);
    let gz = s.to_bytes();
    let stored_gz = crate::inflate::gzip_store(&plain);
    let stored_zl = crate::inflate::zlib_store(&plain);
    let (want, _) = report::analyze_bytes(&plain, ReportOptions::default()).unwrap();
    for bytes in [&plain, &gz, &stored_gz, &stored_zl] {
        let (got, _) = report::analyze_bytes(bytes, ReportOptions::default()).unwrap();
        let (pure, _) = report::analyze_bytes_pure(bytes, ReportOptions::default()).unwrap();
        assert_eq!(pure, want);
        assert_eq!(got, want);
    }
    assert!(formats::load_pure(&stored_gz, 16).is_err(), "unpacked cap is enforced");
    assert!(formats::load_with_limit(&gz, 16).is_err(), "default cap is enforced");
    assert!(formats::load_pure(&stored_gz, 1 << 20).is_ok());
}

#[cfg(feature = "flate2-backend")]
#[test]
fn zlib_wrapped_nbt_matches_gzip_reader() {
    use std::io::Write;

    let s = wide_palette_schematic();
    let plain = crate::nbt::write("", &crate::nbt::read_file_bytes(&s.to_bytes(), crate::schematic::MAX_UNPACKED).unwrap());
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(&plain).unwrap();
    let zbytes = enc.finish().unwrap();
    let (loaded, fmt) = formats::load(&zbytes).unwrap();
    assert_eq!(fmt, Format::Litematic);
    assert_eq!(loaded.block_count(), s.block_count());
    let (gz_json, _) = report::analyze_bytes(&s.to_bytes(), ReportOptions::default()).unwrap();
    let (zl_json, _) = report::analyze_bytes(&zbytes, ReportOptions::default()).unwrap();
    let (pure_json, _) = report::analyze_bytes_pure(&zbytes, ReportOptions::default()).unwrap();
    assert_eq!(gz_json, zl_json);
    assert_eq!(pure_json, gz_json);
}

#[test]
fn canonical_json_is_stable_across_runs() {
    let bytes = wide_palette_schematic().to_bytes();
    let (a, _) = report::analyze_bytes(&bytes, ReportOptions::default()).unwrap();
    let (b, _) = report::analyze_bytes(&bytes, ReportOptions::default()).unwrap();
    assert_eq!(a, b);
    assert!(a.ends_with("\"volume\":135}"));
}

#[test]
fn every_legacy_table_row_parses() {
    let mut rows = 0usize;
    for line in crate::legacy_blocks::TABLE.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        assert!(!line.starts_with(char::is_whitespace), "indented row: {line:?}");
        let mut fields = line.split('\t');
        let id: u32 = fields.next().unwrap().parse().expect("numeric packed id");
        let name = fields.next().unwrap();
        // `%%FILTER_ME%%` is the legacy skull sentinel resolved from `SkullType` / `Rot`.
        assert!(name.starts_with("minecraft:") || name == "%%FILTER_ME%%", "namespaced name in {line:?}");
        assert!(id <= (4095 << 4) | 15);
        rows += 1;
    }
    assert_eq!(rows, 1695, "every MCEdit table entry must remain reachable");
    assert_eq!(formats::legacy_state(1 << 4 | 1).name, "minecraft:granite");
    assert_eq!(formats::legacy_state(5 << 4 | 2).name, "minecraft:birch_planks");
}
