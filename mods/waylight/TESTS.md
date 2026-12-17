# Waylight 0.7.0 verification

## Build case

The Arena checkout did not have `cargo` or a local runnable game SDK. I reviewed the changed source against upstream declarations and engine implementations at the exact pin, then reviewed the edited call sites, borrows and deny-warnings gate again. The repository's **host native SDK CI** is the full-mod build path (`tools/native_sdk_check.py`: Cargo check, unit tests and Clippy). This is not the Android application’s Compile step.

## Tests added or extended

- `core.rs`: old WAYLIGHT1/2 plus WAYLIGHT3 round trip and preserved favorite data; name validation, ranked selection, hysteresis, tracking priority and hidden marks; six-tick fades; beam near/vertical limits; adaptive cone at 20/60/300 m; metre/kilometre boundary; edge placement; scroll easing, clamp, drag threshold and confirmation timeout.
- `icons.rs`: 16×16 ASCII palette and outline closure, greedy rectangle reconstruction, and filtered scanline CRC.
- `panel.rs`: screen bounds and both overlay exclusion zones at 320×130, 360×180, 440×200 and 160×123.
- `tools/test_tooling.py`: checks PNG chunk CRCs, decodes sprite and font sheet RGBA, asserts matching Rust pixels, transparency, correct dimensions and private-use font mapping. The existing bilingual gate checks identical locale keys and printf arity.

## Local results

- `python3 tools/test_tooling.py`: 43 passed.
- Strict pin validation, deterministic catalog package and catalog check, versioned root ZIP and byte-for-byte file comparison: passed.
- Sprite review: manually inspected a nearest-neighbor contact sheet of the twelve 16 px and 9 px silhouettes. Phone blending and bilingual spacing still need in-game confirmation.
- Source scan (`src/*.rs`): no `std::net`, `std::process` or `Command::spawn`/process spawning, unsafe block or unsafe function, `dlopen`, `libc::`, `env!`, or `include_bytes!`. The `deny(unsafe_code)` lint remains; `mod_api::Command` is the existing in-game command registration, not a subprocess. Waylight still writes only its existing profile save and transient atomic-write sibling.

**Release build passed:** [Mods CI #49941467170](https://github.com/markosbin4u/Mod-starling-/actions/runs/49941467170) on package commit `a7f966a`; both `native-sdk-check` (pinned check, 10 Waylight Rust tests, Clippy with warnings denied) and `validate-and-pack` passed. The first pass caught and the release fixes strict formatting lints and a stale package.

`waylight-0.7.0.smod`: 49,722 bytes, SHA-256 `e60c418bb1ba4d05c274cd59e66c6ce9da5abe52bb51c4f1d7b67c6b2470d1b8`. Built from the deterministic catalog archive with `cd work && zip -r ../waylight-0.7.0.smod .`; all 43 files match the deterministic package byte for byte after extraction.

## Phone checklist

1. Open the dashboard at the usual GUI scale with Keys / Mouse / Back and the top-left shortcuts visible. Check bottom Close, selected actions, star hit regions, and the red three-second deletion confirmation.
2. Open the editor: two rows of six icons, tint and selected ring, coordinates, preview, initial field focus, and Save with an empty/valid name.
3. Compare the same icon and color in the list and at 5 m, 30 m and 300 m (including behind terrain). Check the tracked dim label, distance and edge arrow, including with a flight HUD present.
4. Stand 1 m from a beam and look up. Back out past 12 m, then cross a wall edge to watch the transition. Toggle Reduce effects and check it removes pulse and halo.
5. Try both Arabic and English. Drag with a finger; a swipe must not select, toggle a favorite, or confirm deletion. Also test the arrows if Android does not dispatch drag events on that device.
