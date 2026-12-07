# Contributing

Thanks for helping improve **Starling Mods**! Issues, ideas, translations, docs fixes, and new mods are welcome.

## Ways to contribute

- 🐛 **Report a bug:** use the **[Bug report](https://github.com/markosbin4u/Mod-starling-/issues/new?template=bug_report.yml)** form with your Starling build, phone / Android / ABI, mod version, single-player vs. server context, and diagnostics text (never include account tokens).
- 💡 **Suggest a mod:** use **[Mod idea](https://github.com/markosbin4u/Mod-starling-/issues/new?template=mod_idea.yml)** and describe the touch-control workflow and balance cost.
- 🛠️ **Add or update a mod / tool:** follow **[docs/ADD_MOD.md](docs/ADD_MOD.md)** and **[docs/ENGINE_NOTES.md](docs/ENGINE_NOTES.md)**.

## Ground rules

- Target **Starling Preview / Sunrise** (`.smod`, pinned in [`starling.json`](starling.json)), not stable Horizon `.hmod`.
- No client cheats, anti-cheat bypasses, or deceptive descriptions; state gameplay balance changes plainly.
- Original code and art only, or properly attributed material under a compatible license. Never commit Minecraft game assets or prebuilt `.so` / `.jar` / `.class` / `target/` / `.sunrise/` files.
- Keep public docs in clear English; keep in-game `en_us.json` and `ar_sa.json` key sets identical when `require_bilingual` is enabled.

## Before opening a pull request

Requires **Python 3.11+** only:

```bash
python3 tools/test_tooling.py
python3 tools/smod.py check --all --strict-pin
python3 tools/smod.py build --all
python3 tools/smod.py catalog
python3 tools/smod.py catalog --check
```

Additionally:

- Bump `version` in `mods/<id>/sunrise-mod.toml` (SemVer) for player-facing mod changes and record them in [`CHANGELOG.md`](CHANGELOG.md).
- For **native** mods, run `cd mods/<id> && cargo test && cargo sunrise-mod check && cargo sunrise-mod build` when Rust 1.95+ and `cargo sunrise-mod` are available.
- Only mark a mod `"tested"` in `mod.json` after on-device verification (Compile v2 + gameplay for native; gameplay for content), and record the build/device in `tested_on`.
- Make sure `git status` is clean after `build` + `catalog` — CI rejects stale packages or generated catalog files.

## License

By submitting a contribution, you agree to license it under the repository's **[MIT License](LICENSE)**.
