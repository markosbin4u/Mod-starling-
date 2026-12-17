# Pocket Discs Studio

The workshop turns a song on your phone or computer into a `.smod` for Starling 0.9.3. The studio is a web interface **outside the game**: Starling plays the finished disc, while Studio handles file selection and conversion.

## Android (Termux)

1. Install Termux and allow it to read shared downloads with `termux-setup-storage`.
2. Install the tools: `pkg install python ffmpeg unzip`.
3. Put `Pocket-Discs-Studio.zip` in Downloads and run:

   ```sh
   unzip ~/storage/downloads/Pocket-Discs-Studio.zip -d ~/pocket-discs-studio
   cd ~/pocket-discs-studio
   python tools/pocket_studio.py
   ```

4. Keep Termux running. Open `http://127.0.0.1:8765` in your phone browser, pick your track, title and color, and download the `.smod`. Open that download with Starling 0.9.3. Enable it and reopen the world. Find the disc in Creative or copy the `/give` command from Studio, then use it on a Jukebox.

## Computer

Unzip the Studio bundle, install Python 3.11+ and FFmpeg (with the `libvorbis` encoder), and run `python3 tools/pocket_studio.py` from the extracted directory. On Windows use `py tools/pocket_studio.py`. Open `http://127.0.0.1:8765`. Use `--port` if that port is already taken.

## Privacy and limits

In local mode the file goes only from your browser to the Studio running on the same device, and temporary files are removed after conversion. The hosted preview sends the file to its temporary sandbox; use local mode for private audio. Neither mode publishes a track. `.smod` does contain the converted audio, so share only tracks you have rights to redistribute. The cover animation is a browser preview, not a change to the Jukebox block's animation in Minecraft. Limit: ten minutes, 100 MiB input, common local audio formats only. Android on-device install/playback and Termux compatibility have not been verified here.
