## Summary

<!-- What changed and why? Link related issues. -->

## Type of change

- [ ] New mod (`mods/<id>/`)
- [ ] Mod update / fix (bumped `version` in `mods/<id>/sunrise-mod.toml`)
- [ ] Tooling / CI / docs

## Verification

- [ ] `python3 tools/test_tooling.py` passes locally.
- [ ] `python3 tools/smod.py check --all --strict-pin` passes.
- [ ] Ran `python3 tools/smod.py build --all && python3 tools/smod.py catalog` and committed `dist/`, `README.md`, and `MODS.md` (`catalog --check` is clean).
- [ ] In-game `en_us.json` and `ar_sa.json` key sets match (when `require_bilingual` is enabled).
- [ ] Updated `CHANGELOG.md` for user-facing changes.
- [ ] No prebuilt binaries (`.so`, `.jar`, `.class`), `target/`, `.sunrise/`, or unlicensed third-party assets included; inspirations are credited.
- [ ] **Native mods on PC (if available):** `cargo test && cargo sunrise-mod check && cargo sunrise-mod build` pass.

## On-device testing

<!-- Required before setting `status = "tested"` in mod.json. Write "Not yet on-device" if still experimental. -->

- **Starling build:** `preview-YYYY.MM.DD`
- **Phone / Android / ABI:**
- **Compile v2 (native only):** passed / n/a
- **Gameplay steps & result:**
- **Screenshots / clip:**
