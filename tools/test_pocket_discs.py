import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import unittest
import wave
import zipfile

import pocket_discs as pd
import smod

ROOT = Path(__file__).resolve().parents[1]


class PocketDiscsTests(unittest.TestCase):
    def test_names_and_paths(self):
        self.assertEqual(pd.track_id('personal_3'), 'pocket_discs_personal_3')
        for bad in ('', 'UPPER', '../disc', 'x' * 21, 'my track'):
            with self.assertRaises(ValueError):
                pd.track_id(bad)
        self.assertEqual(pd.title_text('  تسجيل شخصي  '), 'تسجيل شخصي')
        with self.assertRaises(ValueError):
            pd.title_text('bad\nname')

    def test_generated_disc_links_song_and_audio(self):
        demo = ROOT / 'mods/pocket_discs_demo'
        audio = (demo / 'assets/pocket_discs_demo/sounds/track.ogg').read_bytes()
        self.assertIn(b'\x01vorbis', audio[:100])
        with tempfile.TemporaryDirectory() as work:
            p = Path(work) / pd.track_id('test')
            pd.write_project(p, 'تجربة', 'purple', audio, 4.5)
            files, manifest, _, _ = smod.validate(p, smod.load_config(ROOT))
            archive = smod.pack_bytes(files)
            smod.verify_archive(archive)
            self.assertNotIn('native', manifest)
            with zipfile.ZipFile(io.BytesIO(archive)) as z:
                ns = p.name
                item = json.loads(z.read(f'data/{ns}/sunrise/item/disc.json'))
                song = json.loads(z.read(f'data/{ns}/jukebox_song/track.json'))
                sounds = json.loads(z.read(f'assets/{ns}/sounds.json'))
                self.assertEqual(item['components']['minecraft:jukebox_playable'], f'{ns}:track')
                self.assertEqual(song['sound_event']['sound_id'], f'{ns}:track')
                self.assertEqual(song['description']['text'], 'تجربة')
                self.assertEqual(sounds['track']['sounds'], [{'name': f'{ns}:track', 'stream': True}])
                self.assertEqual(hashlib.sha256(z.read(f'assets/{ns}/sounds/track.ogg')).digest(),
                                 hashlib.sha256(audio).digest())

    @unittest.skipUnless(os.getenv('FFMPEG') or shutil.which('ffmpeg'), 'FFmpeg unavailable')
    def test_mp3_to_vorbis(self):
        ffmpeg = os.getenv('FFMPEG', 'ffmpeg')
        with tempfile.TemporaryDirectory() as work:
            d = Path(work)
            with wave.open(str(d / 'input.wav'), 'wb') as w:
                w.setparams((2, 2, 22050, 0, 'NONE', 'not compressed'))
                w.writeframes(struct.pack('<hh', 900, -900) * 22050)
            subprocess.run([ffmpeg, '-nostdin', '-loglevel', 'error', '-i', str(d / 'input.wav'),
                            str(d / 'input.mp3')], check=True)
            result, duration = pd.convert(d / 'input.mp3', d, ffmpeg)
            self.assertAlmostEqual(duration, 1., delta=.05)
            self.assertIn(b'\x01vorbis', result[:100])
            with wave.open(str(d / 'track.wav'), 'rb') as w:
                self.assertEqual((w.getnchannels(), w.getframerate()), (1, 44100))


if __name__ == '__main__':
    unittest.main()
