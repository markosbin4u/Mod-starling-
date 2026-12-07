# Rust workspace (Stage 1)

Standalone, std + pure-Rust `flate2` only Rust workspace behind the Starling schematic project:

| Crate | Kind | Role |
| --- | --- | --- |
| [`schem-core`](schem-core/) | Library | Parsers (`.litematic`, `.schem`, structure `.nbt`, `.schematic`), NBT, straddling bit arrays, placements/transforms, materials, verifier, canonical `schem.report.v1` reports |
| [`schem-cli`](schem-cli/) | Binary | CLI for canonical JSON / Markdown material &amp; layer reports, fast header `inspect`, and `.litematic` v7 `roundtrip` conversion |

Requires stable Rust with **edition 2024** support (uses `let`-chains; CI uses `stable`).

`Cargo.lock` is committed for reproducible `schem-cli` builds; CI uses `--locked`.

```bash
cd rust
cargo test --locked --workspace --all-targets
cargo run -p schem-cli -- report path/to/build.litematic
cargo run -p schem-cli -- report path/to/build.litematic --json > report.json
cargo run -p schem-cli -- inspect path/to/build.schem
cargo run -p schem-cli -- roundtrip path/to/build.schem /tmp/build.litematic
```

## Cross-check with the Python stdlib tool

Generate identical synthetic fixtures in Python, then compare Rust and Python canonical JSON byte-for-byte:

```bash
python3 ../tools/schem.py make-fixtures /tmp/schem-fixtures
SCHEM_CLI="$(pwd)/target/debug/schem-cli" python3 ../tools/test_schem.py
```

Licensing &amp; attribution live in [`schem-core/LICENSE`](schem-core/LICENSE) and [`schem-core/NOTICE`](schem-core/NOTICE) (MIT; adapted from Horizonmatica, crediting masa, Sakura-Ryoko, and aleksilassila).
