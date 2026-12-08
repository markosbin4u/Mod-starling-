# Adding a Mod

Standard workflow for every mod in this workshop so each release gets the same validation, reproducible packaging, localization, and catalog entry.

## 1. Choose the mod kind

| Kind | Choose it when | On the phone |
| --- | --- | --- |
| **Content** (`--type content`) | Blocks, items, foods, recipes, loot tables, tags, models, textures — anything `data/` + `assets/` can express | Works on every device Starling Preview supports, **no Compile step** |
| **Native** (`--type native`) | Gameplay rules, block/entity interactions, commands, live settings, or logic data cannot express | Requires Android **ARM64** → **Options > Mods > Compile** → restart (recompile after app updates) |

Rule of thumb: if content can do it cleanly, ship content. Native code is powerful, but it must be compiled against each exact Starling build.

## 2. Scaffold

Requires **Python 3.11+** (standard library only):

```bash
# Native mod: Cargo.toml, #[mod_api::sunrise_mod] Hooks impl, live `enabled` setting,
# EN/AR locales, pure function + unit test, monogram icon, mod.json, README.md
python3 tools/smod.py new example_tweaks \
  --name "Example Tweaks" \
  --type native \
  --theme emerald \
  --summary "Example native gameplay toggles with safe defaults and EN/AR localization."

# Content mod: glowing amethyst block, blockstate/model/item definition, recipe,
# block loot table, pickaxe mineable tag, EN/AR names, icon, mod.json, README.md
python3 tools/smod.py new glow_deco \
  --name "Glow Deco" \
  --type content \
  --theme amethyst \
  --summary "Craftable glowing amethyst building blocks with no Compile step."
```

Mod IDs match `[a-z0-9_]{1,64}` and equal the folder name `mods/<id>/`; native IDs also start with `[a-z0-9]` so Compile v2 can stage `smod-<id>`.

## 3. Fill in metadata (`mods/<id>/mod.json`)

`mod.json` is repo-only metadata — it is **not** packed into the `.smod`:

| Field | Purpose |
| --- | --- |
| `summary_en` | One-line catalog description (README table, `MODS.md`, `dist/mods.json`) |
| `features_en` | 3–5 concise highlights rendered as bullets in `MODS.md` |
| `tags` | Lowercase search tags such as `villagers`, `qol`, `farming`, `building` |
| `status` | `"experimental"` until verified on-device → `"tested"` (or `"wip"` while unfinished) |
| `tested_on` | e.g. `"Starling Preview 8 — <phone model>, Android <ver>, ARM64 (Compile v2 + in-game)"` |
| `require_bilingual` | Default `true`: requires `en_us.json` and `ar_sa.json` with identical, non-empty keys |
| `icon` | `{"kind": "monogram", "text": "VT", "theme": "emerald"}` or a custom `sprite` grid like `mods/infinite_trades/mod.json` |

After editing the icon spec:

```bash
python3 tools/smod.py icon <id>
```

## 4. Native authoring rules

- Keep exactly one `#[mod_api::sunrise_mod] impl Hooks for ...` at the **root of `src/lib.rs`**; write only the hook methods you use and never write `hooks()` yourself.
- Depend only on `sunrise-mod-api` (crate `mod_api`), keeping this exact line in `Cargo.toml` so both `cargo sunrise-mod` and Compile v2 can rewrite it:
  ```toml
  sunrise-mod-api = { path = ".sunrise/sdk/api/crates/sunrise-mod-api" }
  ```
- Check `host.on("<id>")` at the top of runtime hooks so disabling the mod in **Options > Mods** takes effect immediately. Use `host.on(MOD_ID)` in shared helper paths that receive `&dyn Host` (e.g. `player_logged_in` / `setting_changed` / deferred logout cleanup).
- Keep `#![deny(unsafe_code)]` at the top of `src/lib.rs` (the scaffold uses `deny` so macro-expanded entry glue is never blocked by an overly broad `forbid`; pure library cores such as `schem-core` can use `#![forbid(unsafe_code)]`).
- Mod `block_changed(&self, host: &dyn LevelHost, ...)` does **not** receive a full `Host`/`ServerHost`: use `host.block_states()` for state predicates and defer player notifications / `host.on(...)` work to `server_tick` (`ServerHost`).
- Use `mod_api::ItemIdLookup` on `Host`/`ServerHost` for live registry lookups (`item_key_of`, `item_id_of`, `block_key`); `mod_api::item_id` / `block_id` helpers are test-crate utilities, not runtime mod API.
- Keep all file I/O out of hot hooks; if a mod needs an extra pure library (see `schem_planner`), vendor it under `src/` with a concrete non-workspace `Cargo.toml`, zero crates.io dependencies for Compile v2, and a byte-sync check in CI.
- Put decisions in pure Rust functions/structs and cover edge cases with `#[cfg(test)]` unit tests (see `Stock`, `Rules`, and `tune_after_trade` in `mods/infinite_trades/src/lib.rs`, and the `NoGame` host stub in `mods/schem_planner/src/lib.rs`).
- Design for phones: avoid `tick`/`frame` hooks when an event hook works; cap scans (e.g. vein size, visited set, per-tick budget); never allocate unboundedly or touch files/network inside hot paths.
- Respect vanilla costs where a mechanic accelerates work (tool durability, seed consumption, Creative bypass, permission checks) and keep each rule behind a localized setting when reasonable.

## 5. Validate, package, index

```bash
python3 tools/test_tooling.py                  # isolated CLI/scaffold/negative/docs tests
python3 tools/smod.py check <id> --strict-pin  # validate one mod
python3 tools/smod.py build <id>               # deterministic dist/<id>.smod
python3 tools/smod.py catalog                  # refresh README table, MODS.md, dist/mods.json; verify dist/*.smod
python3 tools/smod.py catalog --check          # CI mode: fail if any package or generated file is stale
```

When updating an existing mod, bump `version` in `mods/<id>/sunrise-mod.toml` (`MAJOR.MINOR.PATCH`), add a note to [`CHANGELOG.md`](../CHANGELOG.md), then run `build` and `catalog`. The public `dist/<id>.smod` URL stays stable while serving the new version.

### Optional PC-side Rust checks (recommended for native mods)

With **Rust 1.95+** and `cargo sunrise-mod` from the matching Starling build:

```bash
cd mods/<id>
cargo test
cargo sunrise-mod check
cargo sunrise-mod build
```

`tools/smod.py check` validates package structure, reference graphs, locales, icons, and Compile v2 staging rules, but it does not invoke `rustc` — on-device **Compile** or `cargo sunrise-mod build` performs type checking.

## 6. Phone verification & release checklist

1. Open `dist/<id>.smod` with **Starling Preview**; for native mods run **Compile** and restart.
2. Test single-player (and LAN where relevant), settings toggles, English and Arabic UI, edge cases, and ~10 minutes alongside a baseline world (watch **Stats overlay**).
3. Capture 1–2 screenshots or a short clip; update `status = "tested"` and `tested_on` in `mod.json` only for what the on-device run actually verified.
   - Keep repo-hosted stills in `docs/assets/<id>/`: re-encode with `-strip` so EXIF/XMP device metadata is removed and stay within the size budget (≤ 400 KiB where guarded in `test_tooling.py`). Stage connected-app downloads under gitignored `/google_drive/`. Editing `mods/<id>/README*` repacks `dist/<id>.smod` (new digest); media-only updates belong in root `README.md` / `docs/*.md`. Link clips above ~100 MiB (view-only Drive link or browser-uploaded release asset) instead of adding them to Git history.
4. Run `python3 tools/smod.py build --all && python3 tools/smod.py catalog` and commit `mods/`, `dist/`, `README.md`, `MODS.md`, and `CHANGELOG.md`.
5. For Discord (`#mods` / `#p-mods`): state what it does, **Native vs Content**, exact Starling build, tested phone, balance notes, download + source links, license, attribution for any inspiration, and screenshots.

## 7. Handling a new Starling Preview build

1. Read upstream `docs/creators/api-changes.md` at the new release tag and adjust affected hooks.
2. Update `starling.json` and every native mod's `[native]` pin in one step:
   ```bash
   python3 tools/smod.py pin \
     --commit <40-hex-tag-commit> \
     --game <mc-version> \
     --tag preview-YYYY.MM.DD \
     --release-name "Starling Preview N"
   ```
3. Re-run tests, `check --all --strict-pin`, `build --all`, and `catalog`, then recompile native mods on the phone.

### Public branch & stable download URLs

`main` is the public default branch and `"download_branch": "main"` in [`starling.json`](../starling.json) keeps every generated raw URL stable across feature branches (`.../main/dist/<id>.smod`). Keep `download_branch` on `main` in normal development; if you ever test pre-release links from another branch, switch it back to `main` and drop any `?branch=...` badge override before merging (the docs test suite rejects hardcoded feature-branch download URLs).
