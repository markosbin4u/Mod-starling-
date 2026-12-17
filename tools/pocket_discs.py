#!/usr/bin/env python3
"""Convert a local audio file into a Pocket Discs content .smod for Starling 0.9.3."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import wave

import smod

MAX_SECONDS = 600
MAX_INPUT = 100 * 1024 * 1024
MAX_OGG = 12 * 1024 * 1024
COLORS = {"amber": "13", "green": "cat", "blue": "wait", "red": "blocks", "purple": "mall"}
FORMATS = "mp3,wav,ogg,flac,aac,mov,m4a,mp4,3gp,3g2,mj2,matroska,webm,aiff"
README = """# Pocket Discs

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
"""


def track_id(slug: str) -> str:
    if not re.fullmatch(r"[a-z][a-z0-9_]{0,19}", slug):
        raise ValueError("ID must start with a lowercase letter and have up to 20 lowercase letters, digits or underscores")
    return f"pocket_discs_{slug}"


def title_text(title: str) -> str:
    title = title.strip()
    if not title or len(title) > 80 or not title.isprintable():
        raise ValueError("Title must contain 1–80 printable characters")
    return title


def write_project(project: Path, title: str, color: str, ogg: bytes, length: float) -> None:
    title = title_text(title)
    ns = project.name
    if not ns.startswith("pocket_discs_") or track_id(ns.removeprefix("pocket_discs_")) != ns:
        raise ValueError("Invalid Pocket Discs package ID")
    if color not in COLORS:
        raise ValueError("Invalid disc color")
    if not (0 < length <= MAX_SECONDS and 0 < len(ogg) <= MAX_OGG and ogg.startswith(b"OggS")):
        raise ValueError("Invalid stream or duration")
    record = f"minecraft:music_disc_{COLORS[color]}"
    item = f"{ns}:disc"
    key = f"item.{ns}.disc"
    text = {"text": title}
    files = {
        f"data/{ns}/sunrise/item/disc.json": {"template": record, "components": {
            "minecraft:item_name": text, "minecraft:jukebox_playable": f"{ns}:track"}},
        f"data/{ns}/sunrise/creative_tab/discs.json": {"title": "Pocket Discs", "icon": item, "items": [item]},
        f"data/{ns}/jukebox_song/track.json": {"sound_event": {"sound_id": f"{ns}:track"},
            "description": text, "length_in_seconds": length, "comparator_output": 1},
        f"assets/{ns}/sounds.json": {"track": {"sounds": [{"name": f"{ns}:track", "stream": True}]}},
        f"assets/{ns}/items/disc.json": {"model": {"type": "minecraft:model", "model": f"minecraft:item/music_disc_{COLORS[color]}"}},
        f"assets/{ns}/lang/en_us.json": {key: title},
        f"assets/{ns}/lang/ar_sa.json": {key: title},
    }
    for name, data in files.items():
        p = project / name
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    (project / f"assets/{ns}/sounds").mkdir()
    (project / f"assets/{ns}/sounds/track.ogg").write_bytes(ogg)
    (project / "sunrise-mod.toml").write_text(
        f'id = "{ns}"\nname = "Pocket Discs"\nversion = "0.1.0"\napi = "0.2"\n'
        'description = "A custom music disc for Starling 0.9.3 jukeboxes."\n'
        'authors = ["markosbin4u"]\nside = "both"\ncapabilities = ["registries"]\n', encoding="utf-8")
    (project / "README.md").write_text(README, encoding="utf-8")
    (project / "mod.json").write_text(json.dumps({"features": ["A custom track in the vanilla Jukebox", "Starling 0.9.3 content package; no native Compile"]}) + "\n", encoding="utf-8")
    smod.generate_icon(project, {"id": ns}, {"icon": {"letters": "PD"}})


def convert(source: Path, work: Path, ffmpeg: str) -> tuple[bytes, float]:
    source = source.resolve(strict=True)
    if not source.is_file() or not 0 < source.stat().st_size <= MAX_INPUT:
        raise ValueError("Input must be a local audio file of at most 100 MiB")
    pcm = work / "track.wav"
    ogg = work / "track.ogg"
    base = [ffmpeg, "-nostdin", "-hide_banner", "-loglevel", "error", "-protocol_whitelist", "file"]
    subprocess.run(base + ["-format_whitelist", FORMATS, "-i", str(source), "-map", "0:a:0",
                    "-map_metadata", "-1", "-t", str(MAX_SECONDS + 1), "-ac", "1", "-ar", "44100",
                    "-c:a", "pcm_s16le", str(pcm)], check=True, timeout=180)
    with wave.open(str(pcm), "rb") as audio:
        length = audio.getnframes() / audio.getframerate()
    if not 0 < length <= MAX_SECONDS:
        raise ValueError("Audio must be nonempty and no more than 10 minutes")
    subprocess.run(base + ["-i", str(pcm), "-c:a", "libvorbis", "-q:a", "4", str(ogg)], check=True, timeout=180)
    if ogg.stat().st_size > MAX_OGG:
        raise ValueError("The compressed track exceeds the 12 MiB audio limit")
    return ogg.read_bytes(), length


def build_package(source: Path, work: Path, slug: str, title: str, color: str, ffmpeg: str) -> tuple[bytes, float]:
    ns, title = track_id(slug), title_text(title)
    if color not in COLORS:
        raise ValueError("Invalid disc color")
    ogg, duration = convert(source, work, ffmpeg)
    project = work / ns
    write_project(project, title, color, ogg, duration)
    files, _, _, _ = smod.validate(project, smod.load_config())
    data = smod.pack_bytes(files)
    smod.verify_archive(data)
    return data, duration


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("audio", type=Path)
    p.add_argument("--title", required=True)
    p.add_argument("--id", required=True, help="Unique lowercase track ID")
    p.add_argument("--color", choices=COLORS, default="amber")
    p.add_argument("--ffmpeg", default=os.environ.get("FFMPEG", "ffmpeg"))
    p.add_argument("--out", type=Path, default=Path.cwd(), help="output directory")
    args = p.parse_args()
    try:
        ns, title = track_id(args.id), title_text(args.title)
        out = args.out.resolve() / f"{ns}.smod"
        if out.exists():
            raise ValueError(f"Output already exists: {out}")
        with tempfile.TemporaryDirectory(prefix="pocket-discs-") as directory:
            data, duration = build_package(args.audio, Path(directory), args.id, title, args.color, args.ffmpeg)
            out.parent.mkdir(parents=True, exist_ok=True)
            with out.open("xb") as output:
                output.write(data)
    except (ValueError, OSError, subprocess.SubprocessError, smod.CheckError) as exc:
        p.exit(1, f"Pocket Discs: {exc}\n")
    print(f"{out} ({duration:.1f} s)\n/give @s {ns}:disc")


if __name__ == "__main__":
    main()
