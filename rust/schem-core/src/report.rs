//! Deterministic schematic reports shared byte-for-byte with `tools/schem.py`.
//!
//! Canonical JSON uses sorted object keys, no whitespace, UTF-8 strings, and
//! integer-only counts so the Rust CLI and the Python stdlib tool can be
//! cross-checked byte-for-byte in CI.

use std::collections::{BTreeMap, HashMap};

use crate::formats::Format;
use crate::materials::{items_for_state, planted_by};
use crate::schematic::{BlockState, Region, Schematic};

pub const REPORT_SCHEMA: &str = "schem.report.v1";
pub const DEFAULT_STACK_SIZE: u64 = 64;
pub const SHULKER_SLOTS: u64 = 27;
pub const DOUBLE_CHEST_SLOTS: u64 = 54;

/// Offline block -> item mapping matching the Horizon port's `item_for` fallback.
/// Live item-registry resolution (wall variants with no same-named item) arrives
/// with the in-game Sunrise host in Stage 2; `state_totals` is always exact.
pub fn item_for_state(state: &BlockState) -> Option<(String, u64)> {
    if state.is_air() || state.is_void() {
        return None;
    }
    let per = u64::from(items_for_state(state));
    if per == 0 {
        return None;
    }
    let item = match state.name.as_str() {
        "minecraft:water" | "minecraft:bubble_column" => "minecraft:water_bucket".to_string(),
        "minecraft:lava" => "minecraft:lava_bucket".to_string(),
        name => planted_by(name).map(str::to_string).unwrap_or_else(|| name.to_string()),
    };
    Some((item, per))
}

#[derive(Clone, Copy, Debug)]
pub struct ReportOptions {
    /// Include water / lava (counted as buckets). Default `true`, like Litematica.
    pub include_fluids: bool,
    /// Include per-Y non-air block counts. Default `true`.
    pub include_layers: bool,
}

impl Default for ReportOptions {
    fn default() -> Self {
        Self { include_fluids: true, include_layers: true }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MaterialRow {
    item: String,
    count: u64,
}

/// Builds the canonical report value. Deterministic for identical input bytes.
pub fn analyze(schematic: &Schematic, format: Format, options: ReportOptions) -> Json {
    let (bounds_min, bounds_max) = schematic.bounds();
    let size = if schematic.regions.is_empty() {
        [0; 3]
    } else {
        [0, 1, 2].map(|i| bounds_max[i] - bounds_min[i] + 1)
    };

    let mut state_totals: BTreeMap<String, u64> = BTreeMap::new();
    let mut material_totals: BTreeMap<String, u64> = BTreeMap::new();
    let mut air_cells = 0u64;
    let mut void_cells = 0u64;
    let mut volume = 0u64;
    let mut blocks = 0u64;
    let mut block_entities = 0u64;
    let mut entities = 0u64;
    let mut layers: BTreeMap<i32, u64> = BTreeMap::new();
    let mut regions: Vec<&Region> = schematic.regions.iter().collect();
    regions.sort_by(|a, b| a.name.cmp(&b.name));

    let mut region_json = Vec::with_capacity(regions.len());
    for region in regions {
        let hist = region.histogram();
        let mut region_blocks = 0u64;
        volume += region.volume();
        block_entities += region.block_entities.len() as u64;
        entities += region.entity_count as u64;

        for (state, &n) in region.palette.iter().zip(hist.iter()) {
            if n == 0 {
                continue;
            }
            if state.is_air() {
                air_cells += n;
                continue;
            }
            if state.is_void() {
                void_cells += n;
                continue;
            }
            region_blocks += n;
            *state_totals.entry(state.to_string_full()).or_insert(0) += n;
            if let Some((item, per)) = item_for_state(state) {
                let is_fluid = matches!(state.name.as_str(), "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column");
                if options.include_fluids || !is_fluid {
                    *material_totals.entry(item).or_insert(0) += n * per;
                }
            }
        }
        blocks += region_blocks;

        if options.include_layers {
            let [sx, _, sz] = region.size;
            let mut solid: Vec<bool> = region.palette.iter().map(|s| !s.is_air() && !s.is_void()).collect();
            // Guard against corrupt palettes indexing air; histogram already handled counts,
            // this keeps layer iteration branch-light.
            if solid.is_empty() {
                solid.push(false);
            }
            for y in 0..region.size[1] {
                let mut row = 0u64;
                for z in 0..sz {
                    for x in 0..sx {
                        let pi = region.palette_index([x, y, z]) as usize;
                        if solid.get(pi).copied().unwrap_or(false) {
                            row += 1;
                        }
                    }
                }
                if row > 0 {
                    *layers.entry(region.min[1] + y).or_insert(0) += row;
                }
            }
        }

        region_json.push(Json::object([
            ("block_entities", Json::uint(region.block_entities.len() as u64)),
            ("blocks", Json::uint(region_blocks)),
            ("entities", Json::uint(region.entity_count as u64)),
            ("min", Json::ivec(region.min)),
            ("name", Json::str(&region.name)),
            ("palette_size", Json::uint(region.palette.len() as u64)),
            ("position", Json::ivec(region.position)),
            ("raw_size", Json::ivec(region.raw_size)),
            ("size", Json::ivec(region.size)),
            ("volume", Json::uint(region.volume())),
        ]));
    }

    let mut states: Vec<(String, u64)> = state_totals.into_iter().collect();
    states.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let state_json: Vec<Json> = states
        .into_iter()
        .map(|(state, count)| Json::object([("count", Json::uint(count)), ("state", Json::str(&state))]))
        .collect();

    let mut mats: Vec<MaterialRow> = material_totals
        .into_iter()
        .map(|(item, count)| MaterialRow { item, count })
        .collect();
    mats.sort_by(|a, b| b.count.cmp(&a.count).then(a.item.cmp(&b.item)));
    let material_json: Vec<Json> = mats
        .iter()
        .map(|m| {
            let c = m.count;
            Json::object([
                ("count", Json::uint(c)),
                ("double_chests", Json::uint(c.div_ceil(DEFAULT_STACK_SIZE * DOUBLE_CHEST_SLOTS))),
                ("item", Json::str(&m.item)),
                ("remainder", Json::uint(c % DEFAULT_STACK_SIZE)),
                ("shulker_boxes", Json::uint(c.div_ceil(DEFAULT_STACK_SIZE * SHULKER_SLOTS))),
                ("stack_size", Json::uint(DEFAULT_STACK_SIZE)),
                ("stacks", Json::uint(c / DEFAULT_STACK_SIZE)),
            ])
        })
        .collect();

    let layer_json: Vec<Json> = layers
        .into_iter()
        .map(|(y, n)| Json::object([("blocks", Json::uint(n)), ("y", Json::int(i64::from(y)))]))
        .collect();

    let (format_id, format_version) = match format {
        Format::Litematic => ("litematic", schematic.version),
        Format::Sponge(v) => ("sponge", i64::from(v)),
        Format::Structure => ("structure", 0),
        Format::McEdit => ("mcedit", 0),
    };
    let m = &schematic.metadata;
    let distinct_items = material_json.len() as u64;

    Json::object([
        ("air_cells", Json::uint(air_cells)),
        ("author", Json::str(&m.author)),
        ("block_entities", Json::uint(block_entities)),
        ("blocks", Json::uint(blocks)),
        ("bounds_max", Json::ivec(bounds_max)),
        ("bounds_min", Json::ivec(bounds_min)),
        ("data_version", Json::int(schematic.data_version)),
        ("description", Json::str(&m.description)),
        ("distinct_items", Json::uint(distinct_items)),
        ("distinct_states", Json::uint(state_json.len() as u64)),
        ("entities", Json::uint(entities)),
        ("format", Json::str(format_id)),
        ("format_label", Json::str(&format.name())),
        ("format_version", Json::int(format_version)),
        ("include_fluids", Json::Bool(options.include_fluids)),
        ("layers", Json::Array(layer_json)),
        ("materials", Json::Array(material_json)),
        ("name", Json::str(&m.name)),
        ("region_count", Json::uint(region_json.len() as u64)),
        ("regions", Json::Array(region_json)),
        ("schema", Json::str(REPORT_SCHEMA)),
        ("size", Json::ivec(size)),
        ("state_totals", Json::Array(state_json)),
        ("structure_void_cells", Json::uint(void_cells)),
        ("time_created_ms", Json::int(m.time_created)),
        ("time_modified_ms", Json::int(m.time_modified)),
        ("volume", Json::uint(volume)),
    ])
}

/// Loads bytes and returns canonical JSON + Markdown in one pass.
pub fn analyze_bytes(bytes: &[u8], options: ReportOptions) -> Result<(String, String), String> {
    let (schematic, format) = crate::formats::load(bytes)?;
    Ok(analyze_pair(&schematic, format, options))
}

/// [`analyze_bytes`], always decompressing with the dependency-free [`crate::inflate`] reader.
pub fn analyze_bytes_pure(bytes: &[u8], options: ReportOptions) -> Result<(String, String), String> {
    let (schematic, format) = crate::formats::load_pure(bytes, crate::schematic::MAX_UNPACKED)?;
    Ok(analyze_pair(&schematic, format, options))
}

fn analyze_pair(schematic: &Schematic, format: Format, options: ReportOptions) -> (String, String) {
    let report = analyze(schematic, format, options);
    let json = report.to_canonical_json();
    let md = render_markdown(&report);
    (json, md)
}

fn get<'a>(v: &'a Json, key: &str) -> &'a Json {
    match v {
        Json::Object(map) => &map[key],
        _ => panic!("expected report object"),
    }
}

fn as_u64(v: &Json) -> u64 {
    match v {
        Json::UInt(n) => *n,
        Json::Int(n) if *n >= 0 => *n as u64,
        _ => 0,
    }
}

fn as_str(v: &Json) -> &str {
    match v {
        Json::Str(s) => s.as_str(),
        _ => "",
    }
}

fn as_arr(v: &Json) -> &[Json] {
    match v {
        Json::Array(items) => items.as_slice(),
        _ => &[],
    }
}

/// Human-readable Markdown summary for issues, PRs, Discord, or phone viewing.
pub fn render_markdown(report: &Json) -> String {
    let mut out = String::new();
    let name = as_str(get(report, "name"));
    out.push_str(&format!("# Schematic report: {}\n\n", if name.is_empty() { "Unnamed" } else { name }));
    let size = as_arr(get(report, "size"));
    let dims = if size.len() == 3 {
        format!("{} x {} x {}", as_u64(&size[0]), as_u64(&size[1]), as_u64(&size[2]))
    } else {
        "0 x 0 x 0".into()
    };
    out.push_str("| Field | Value |\n| --- | --- |\n");
    for (label, value) in [
        ("Name", if name.is_empty() { "—".into() } else { name.to_string() }),
        ("Author", {
            let a = as_str(get(report, "author"));
            if a.is_empty() { "—".into() } else { a.to_string() }
        }),
        ("Format", as_str(get(report, "format_label")).to_string()),
        ("Data version", as_u64(get(report, "data_version")).to_string()),
        ("Size (X x Y x Z)", dims),
        ("Non-air blocks", as_u64(get(report, "blocks")).to_string()),
        ("Volume (cells)", as_u64(get(report, "volume")).to_string()),
        ("Regions", as_u64(get(report, "region_count")).to_string()),
        ("Distinct items / states", format!("{} / {}", as_u64(get(report, "distinct_items")), as_u64(get(report, "distinct_states")))),
        ("Block entities / entities", format!("{} / {}", as_u64(get(report, "block_entities")), as_u64(get(report, "entities")))),
        ("Fluids as buckets", if matches!(get(report, "include_fluids"), Json::Bool(true)) { "included".into() } else { "excluded".into() }),
    ] {
        out.push_str(&format!("| **{label}** | {} |\n", value.replace('|', "\\|")));
    }

    out.push_str("\n## Materials (64-stack baseline)\n\n");
    out.push_str("| # | Item | Count | Stacks + rest | Shulker boxes* | Double chests* |\n| ---: | --- | ---: | ---: | ---: | ---: |\n");
    for (i, row) in as_arr(get(report, "materials")).iter().enumerate() {
        let c = as_u64(get(row, "count"));
        out.push_str(&format!(
            "| {} | `{}` | {} | {} x 64 + {} | {} | {} |\n",
            i + 1,
            as_str(get(row, "item")),
            c,
            as_u64(get(row, "stacks")),
            as_u64(get(row, "remainder")),
            as_u64(get(row, "shulker_boxes")),
            as_u64(get(row, "double_chests")),
        ));
    }
    out.push_str("\n\\* Container equivalents use a 64-per-slot baseline; non-64 items (ender pearls, buckets, tools, etc.) take more slots in-game.\n");

    let layers = as_arr(get(report, "layers"));
    if !layers.is_empty() {
        out.push_str("\n## Layers (schematic Y)\n\n| Y | Non-air blocks |\n| ---: | ---: |\n");
        for row in layers {
            let y = match get(row, "y") {
                Json::Int(v) => v.to_string(),
                other => as_u64(other).to_string(),
            };
            out.push_str(&format!("| {y} | {} |\n", as_u64(get(row, "blocks"))));
        }
    }

    out.push_str("\n## Top block states\n\n| Block state | Cells |\n| --- | ---: |\n");
    for row in as_arr(get(report, "state_totals")).iter().take(25) {
        out.push_str(&format!("| `{}` | {} |\n", as_str(get(row, "state")), as_u64(get(row, "count"))));
    }
    out.push_str("\n_Generated by `schem-core` / `tools/schem.py` (`schem.report.v1`). Offline item mapping; live registry resolution and world verification are handled by the game-side stages._\n");
    out
}

/// Minimal deterministic JSON value: `BTreeMap` keys + compact separators match
/// Python's `json.dumps(..., sort_keys=True, separators=(",", ":"), ensure_ascii=False)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Str(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    pub fn str(s: &str) -> Self {
        Self::Str(s.to_string())
    }
    pub fn int(v: i64) -> Self {
        Self::Int(v)
    }
    pub fn uint(v: u64) -> Self {
        Self::UInt(v)
    }
    pub fn ivec(v: [i32; 3]) -> Self {
        Self::Array(v.into_iter().map(|n| Self::Int(i64::from(n))).collect())
    }
    pub fn object<const N: usize>(entries: [(&str, Json); N]) -> Self {
        let mut map = BTreeMap::new();
        for (k, v) in entries {
            map.insert(k.to_string(), v);
        }
        Self::Object(map)
    }

    pub fn to_canonical_json(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Int(n) => out.push_str(&n.to_string()),
            Self::UInt(n) => out.push_str(&n.to_string()),
            Self::Str(s) => write_escaped(s, out),
            Self::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Self::Object(map) => {
                out.push('{');
                for (i, (k, v)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_escaped(k, out);
                    out.push(':');
                    v.write(out);
                }
                out.push('}');
            }
        }
    }
}

fn write_escaped(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Fast region lookup helper for future streaming layer/verifier consumers.
pub fn index_by_region(schematic: &Schematic) -> HashMap<&str, &Region> {
    schematic.regions.iter().map(|r| (r.name.as_str(), r)).collect()
}
