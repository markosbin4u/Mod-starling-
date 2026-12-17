# Pocket Discs — resource-pack fallback

A report on Android showed that the custom-item `.smod` appeared in Mods but `/give` did not recognize it; a crash was reported afterward. The crash cause is not confirmed without the Android diagnostics. Disable or move the original Pocket Discs `.smod` out of `sunrise-mods/` before retesting. Do not remove a save folder.

This version avoids custom item registration entirely: it replaces the sound of the existing `minecraft:music_disc_13` with a local resource `.zip`. It does not add another disc, change the name printed by the Jukebox, or install a native mod. Track length is limited to 170 seconds to leave room within the original record's playback window. Enable only one replacement for disc 13 at once. The resource-pack method and the original custom-item mod are different formats and must not be installed in the same folder. A hosted Studio page only converts files; it is not a Minecraft server.

The ready-made `dist/pocket-disc-13-demo.zip` contains the original Pocket Chimes demo. Import it as a resource pack, enable it in **Options > Resource Packs**, and play disc 13 in a Jukebox. In Creative, use `/give @s minecraft:music_disc_13`. Retest in a disposable single-player world first. In remote multiplayer each listener must enable the matching resource pack; no automatic sharing is included.

## Static GitHub Pages build

In `tools/pocket_pages`, run `npm ci --ignore-scripts` then `npm run build -- /path/to/output`. Serve that output as static files; no Python or FFmpeg server is needed. It uses a pinned WebAssembly FFmpeg binary, fetched by the browser on first conversion. Audio stays in the browser. Android browsers with limited memory may fail on larger tracks; try short clips. FFmpeg's compiled license and source information are distributed with the pinned npm dependency; when republishing a build, follow the applicable FFmpeg/FFmpeg.wasm and codec library licenses.

To deploy on GitHub, use **Settings > Pages > Source > GitHub Actions**. Once this workflow is on `main`, run **Pocket Discs Pages**. GitHub Pages hosts the static app, not the old Python backend. Local tests exercise the conversion worker and inspect the resulting ZIP; Android Starling playback is not verified.
