# Rust workspace (schematic core & CLI)

Standalone, safe-Rust workspace behind the Starling schematic project (`#![forbid(unsafe_code)]`, edition 2024):

| Crate | Version | Kind | Role |
| --- | --- | --- | --- |
| [`schem-core`](schem-core/) | `0.2.0` | Library | Parsers (`.litematic` v1–v7, `.schem` v1–v3, structure `.nbt`, MCEdit `.schematic`), NBT, straddling bit arrays, placements/transforms, materials, verifier, canonical `schem.report.v1` reports, **`plan`** (`PlacementPlan`, gather stacks/shulkers, `schem.plan.v1` JSON/MD/TSV exports, `schem_planner.state.v1` TSV codec), and std-only **`inflate`** |
| [`schem-cli`](schem-cli/) | `0.2.0` | Binary | CLI for canonical JSON / Markdown material &amp; layer reports (`--pure-inflate` switch), fast header `inspect`, and `.litematic` v7 `roundtrip` conversion |

### Compression backends

- **Default (`flate2-backend`):** `std` + `flate2` with `default-features = false, features = ["rust_backend"]` (`miniz_oxide`).
- **`--no-default-features`:** **zero external crates**; `formats::load_pure` / `report::analyze_bytes_pure` decode gzip, RFC 1950 zlib, and raw NBT through `schem_core::inflate` (stored, fixed-Huffman and dynamic-Huffman DEFLATE blocks, LSB-first bits / MSB-first codes, bounded output).

This zero-dependency mode is what [`mods/schem_planner`](../mods/schem_planner/README.md) compiles on Android via Starling Compile v2, using a byte-synced copy in `mods/schem_planner/src/schem_core/` maintained by [`tools/sync_schem_core.py`](../tools/sync_schem_core.py). Desktop and mod decode paths are compared byte-for-byte in CI.

Requires stable Rust with **edition 2024** support (uses `let`-chains; CI uses `stable`). `Cargo.lock` is committed for reproducible builds; CI uses `--locked` and verifies `git diff --exit-code -- Cargo.lock`.

```bash
cd rust
cargo test --locked --workspace --all-targets
cargo clippy --locked --workspace --all-targets -- -D warnings

# Zero-dependency std-only inflate backend (same code path as the Android .smod)
cargo test --locked -p schem-core --no-default-features --all-targets
cargo clippy --locked -p schem-core --no-default-features --all-targets -- -D warnings

cargo run -p schem-cli -- report path/to/build.litematic
cargo run -p schem-cli -- report path/to/build.litematic --json > report.json
cargo run -p schem-cli -- report path/to/build.litematic --json --pure-inflate
cargo run -p schem-cli -- inspect path/to/build.schem
cargo run -p schem-cli -- roundtrip path/to/build.schem /tmp/build.litematic
```

## Three-way cross-check with the Python stdlib tool

Generate the 8 deterministic fixtures (including RFC 1950 zlib Sponge v3 and uncompressed structure NBT), then compare `flate2`, `--pure-inflate`, and Python canonical JSON byte-for-byte across `default`, `--no-fluids`, and `--no-layers`:

```bash
cargo build --locked -p schem-cli
python3 ../tools/schem.py make-fixtures /tmp/schem-fixtures
python3 ../tools/schem.py cross-check /tmp/schem-fixtures --cli ./target/debug/schem-cli
SCHEM_CLI="$(pwd)/target/debug/schem-cli" SCHEM_REQUIRE_RUST=1 python3 ../tools/test_schem.py
```

Licensing &amp; attribution live in [`schem-core/LICENSE`](schem-core/LICENSE) and [`schem-core/NOTICE`](schem-core/NOTICE) (MIT; adapted from Horizonmatica, crediting masa, Sakura-Ryoko, and aleksilassila; auto-printer deliberately omitted).
