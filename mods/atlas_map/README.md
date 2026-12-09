# Atlas Map

`atlas_map` · `native` · v`0.1.0` · `side = "client"`

> **Unofficial companion mod for Starling Preview — not affiliated with JourneyMap, Xaero's, or any other map mod.**

A phone-first minimap for Starling Preview. A round map in the corner that turns with your
view, drawn from each block's **own top texture** so the world looks like the world, with hill
shading, five zoom steps, cave slices and saved Y levels, waypoints on the disc and in the
world, and an optional radar that only shows what is inside the disc.

| Field | Value |
| --- | --- |
| **Target** | Starling Preview 8 (`preview-2026.12.05`) · Minecraft Java `26.3` |
| **Status** | `experimental` (packaged + SDK-checked; on-device verification pending) |
| **Package** | [`dist/atlas_map.smod`](../../dist/atlas_map.smod) |
| **License** | [MIT](../../LICENSE) |

## What it does

- **Real block colours.** Each block's colour is the average of its own top texture, read from
  the resource packs you are using (`RenderAssets::atlas_sprite_pixels`). Stone reads as stone,
  a pack's look carries onto the map, and nothing is invented for a block the packs cannot draw.
- **Hill shading.** Light falls from the north-west, water darkens with its depth, and high
  ground lifts a touch, so hills and valleys read as land instead of a flat carpet.
- **Five zoom steps** on `=` and `-`, one block a pixel in the middle. Zooming in draws more
  texels per block instead of blurring, and the window follows the zoom.
- **Keeps up with you.** Every column read is kept for the current slice, so walking into ground
  already seen costs no world reads at all; new ground is read a few hundred columns a tick,
  nearest the player first.
- **Touch buttons that work.** Three buttons under the disc — HUD on/off, zoom out, zoom in —
  hit-tested in `mouse_button_post` against `host.cursor()`, because a HUD drawn over the world
  receives no clicks of its own. The row is a real 16-pixel touch target.
- **Cave view:** the map reads a horizontal slice at your feet, or at a saved Y level, so you can
  see the shape of a cave instead of the surface above it.
- **Waypoints:** open the waypoint page, type a name, and the waypoint is stored at your feet
  with its colour: a marker on the disc, a beam in the world, and the distance beside the disc.
- **Radar inside the disc only:** players and mobs inside the drawn circle, never past 96
  blocks. No ores, no chests, nothing through stone.
- **Bilingual:** every label and setting ships in English and Arabic.
- **Fair play:** the mod reads only. It never places, breaks, gives, teleports, or sends
  world-changing packets.

## Credits

The block-colour, hill-shading and cover logic follows [Frontier](https://github.com/Zekrenlight/frontier)
by **Zekrenlight** (MIT). This implementation reads the engine's stitched block atlas instead of
decoding the packs' PNG files, and adds the zoom, the tile store and the touch button row.

## Commands and keys

| What | How |
| --- | --- |
| Open the waypoint screen | the **Map** key, or `/atlas gui` |
| Toggle the map | the **Toggle map** key, or `/atlas toggle` |
| Status sheet | `/atlas` |
| Add a waypoint at your feet | name it on the screen and tap **Add here**, or `/atlas wp Home` |
| Delete a waypoint | select it on the screen and tap **Delete**, or `/atlas rm Home` |
| Pin a slice | pick a saved level on the screen, or `/atlas level -20` (no Y clears the pin) |
| Cycle the slice | **Cycle slice** on the screen, or `/atlas slice` |
| On/off | `/atlas on`, `/atlas off` |

Both keys are rebindable under **Options > Controls** (category *Atlas Map*).

## Settings (Options > Mods > Atlas Map)

| Setting | Default | Notes |
| --- | --- | --- |
| Enabled | on | Same switch as `/atlas toggle`. |
| Map size | 64 blocks | 32–128, step 8. A 128-block window is 16,384 cells, rebuilt over ~10 ticks. |
| Screen corner | top right | Four corners, keeps clear of the hotbar. |
| Cave slice | off | Read a flat slice at your feet instead of the surface height. |
| Radar | **off** | Dots for players and mobs inside the drawn circle only, never past 96 blocks, nothing through stone. |
| Waypoint beams | on | A coloured beam in the world at each waypoint. |
| Waypoint names | on | The nearest few names with their distance beside the map. |

## How it stays cheap

- The map samples the window in 1,024-column slices once per tick and swaps the finished image in
  with **one** texture upload; the previous map stays on screen meanwhile.
- A block edit repaints a 3×3 patch (at most nine reads, one small region upload), eight edits a tick.
- Rebuilds are at least ten ticks apart and start only once the player leaves a small drift radius,
  so walking never queues scan after scan. Nothing here loads a chunk or writes to the world.
- Radar is asked only for the box around the player and clamps every dot to the drawn circle.

## Files it writes

`config/atlas_map/book.tsv` — one tab-separated record per waypoint (`W`) and saved level (`Y`),
keyed by dimension. Plain text, safe to edit while the game is closed; broken lines are skipped
instead of hiding the rest.

## Install on Android

1. Download [`dist/atlas_map.smod`](../../dist/atlas_map.smod) or build it with the command below.
2. Open the file from Downloads / your file manager with **Starling Preview**.
3. Open a world, go to **Options > Mods**, enable the mod, then tap **Compile** and wait for the build to finish (Android **ARM64** + internet required).
4. **Restart the game** to load `libatlas_map.so`. Re-run **Compile** after every Starling Preview update.

## Check, test & package

From the repository root (Python 3.11+, no third-party packages):

```bash
python3 tools/smod.py check atlas_map
python3 tools/smod.py build atlas_map
python3 tools/smod.py catalog
```

See [Adding a mod](../../docs/ADD_MOD.md) for phone testing and PC-side `cargo sunrise-mod` checks.
