# Frame Doctor

`frame_doctor` · `native` · v`0.1.0` · `side = "client"`

> **Unofficial mod for Starling. MIT · not affiliated with Mojang, Microsoft, or the Starling maintainers.**

Starling caps a phone at **60 FPS** the first time it starts. That is a sensible default — a steady
60° runs cooler than 70 to 90 that dip — but it is written over your own Max Framerate, and nothing
in the game's settings puts it back. Frame Doctor lifts that cap and hands the limiter your own
number.

| Field | Value |
| --- | --- |
| Mod id | `frame_doctor` |
| Version | `0.1.0` |
| Side | `client` only |
| Package | [`dist/frame_doctor.smod`](../../dist/frame_doctor.smod) |
| Target | Starling v0.9.1 (`8eb271b`) and Preview 8 (`7a34d592`) |
| License | MIT |

## What it changes

| Hook | What it does |
| --- | --- |
| `framerate_limit` | Once a frame, answers with `max(your Max Framerate, the limit the game derived)`. |
| `client_tick_pre` | Once a tick, re-reads your setting and keeps the best rate reached. |

Nothing else. No packets, no server settings, no world writes, no `options.txt` edit.

## The rules it will not break

1. **It only lifts.** Battery Mode, the inactivity throttle and a minimised window keep their lower
   limit; the mod never raises a number the game lowered for a reason.
2. **A skipped frame stays skipped.** The limiter's `0` means "draw nothing this frame", so it is
   passed back untouched.
3. **Unlimited stays unlimited.** `260` is the ceiling and means no cap; anything at or above it is
   answered as `260`.
4. **Turning it off is enough.** The answer is computed each frame and nothing is persisted, so the
   game's own limit returns on the next frame.

## Why a hook and not a settings edit

`Graphics::apply_mobile_defaults` (in `crates/sunrise-client-render/src/graphics/starling.rs`)
writes `max_fps = 60` at a phone's first start, where the game's own default is `120`
(`settings.rs`). The writable surface mods get for graphics, `RenderControlsChange`, has no
frame-cap field, and `ClientGraphicsOptions::max_fps` is a read-only snapshot.

`framerate_limit` is the one moment where the number is both visible and writable, and its own
documentation describes exactly this use: *"A mod's answer takes the game's place, as a frame-rate
mod does for a window in the background: lower it, or raise it above the game's own throttles."*

## Why not go further

Three ideas look tempting and are all wrong on this build, per the maintainers' own measurements
(`docs/starling-performance.md`):

- **Lowering Resolution Scale** buys little: their fit is `gpu = 5.9 ms + 6.6 ms × pixels`, so going
  from 100% to 25% saves about 6 ms and costs clarity.
- **GPU Culling on Android** is off on purpose: it saved no GPU time and sometimes left terrain out.
- **Mali Fast Terrain** is experimental and reports *fewer* FPS on Mali-G57 than 0.7.8 did.

Frame Doctor does not pretend to fix what the renderer has to fix. It removes one artificial
ceiling that never should have been permanent.

## Install

1. Download [`dist/frame_doctor.smod`](../../dist/frame_doctor.smod).
2. Tap the file and choose **Starling**. Do not copy it into a folder.
3. In the game: **Options > Mods > Frame Doctor**, turn it on, then tap **Compile**.
4. Set **Max Framerate** where you want it (Options > Video Settings).

If the game stutters after this, the GPU cannot hold the higher rate — turn the mod off, or set Max
Framerate lower. Raising a limit cannot make a phone faster than its GPU; it only stops the game
from holding it back.

## Status

The decision logic is unit-tested (`cargo test`), including the mobile-default case, the
never-lower case, the minimised window and unlimited. The hook pairing compiles against the pinned
API in CI. **It has not been verified in game yet** — `tested_on` in `mod.json` says so, and it will
be updated after a phone run.
