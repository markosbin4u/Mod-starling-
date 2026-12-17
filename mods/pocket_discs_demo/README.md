# Pocket Discs

`v0.1.0` · Content mod for **Starling 0.9.3 / Minecraft Java 26.3**

Open the `.smod` with Starling, enable it in your mod profile, and reopen the world. This is a content mod, not native Rust: it does not need the native Compile step. In Creative, look for the **Pocket Discs** tab, or use the `/give` command printed by the builder. Hold the disc and use it on a **Jukebox**, not a Note Block. Use the empty hand to eject it. Check the **Jukebox/Note Blocks** volume slider if it is silent.

- The downloadable demo plays an original short synthesized melody. Its command is `/give @s pocket_discs_demo:disc`.
- To turn your own track into a disc, install Python 3.11+ and FFmpeg with `libvorbis` on a computer (or in Termux, if available), then run from the repository root:

  ```sh
  python3 tools/pocket_discs.py recording.mp3 --title 'My Recording' --id my_recording --color blue
  ```

  The output is `pocket_discs_my_recording.smod`. The builder converts common audio formats such as MP3, WAV, M4A and OGG to mono Ogg Vorbis for positional playback. There is no in-game file picker or conversion on the fly. The converter runs locally, does not upload the audio, and limits tracks to 10 minutes and inputs to 100 MiB. Use a different ID for each track you want installed at the same time. Keep the same ID when replacing the audio on an existing disc. Disable or remove the old package before opening its replacement.
- No survival recipe in this version. Use Creative or `/give` with commands enabled. This first version targets single-player; multiplayer playback and installing matching content on remote servers have not been verified.
- The generated `.smod` contains a copy of the audio. Share only packs with audio you have permission to distribute.

The generator uses the item template, string `minecraft:jukebox_playable` component, `jukebox_song` data and streamed sound entries read by the Starling `v0.9.3` source. Host tests verify archive contents and the offline conversion. Actual installation, playback, distance falloff and ejection on Android still need device testing.
