import io
import json
import os
from pathlib import Path
import shutil
from threading import Thread
import unittest
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import Request, urlopen
from zipfile import ZipFile

from pocket_studio import Studio

ROOT = Path(__file__).resolve().parents[1]
DEMO = ROOT / 'mods/pocket_discs_demo/assets/pocket_discs_demo/sounds/track.ogg'


class StudioTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.ffmpeg = os.environ.get('FFMPEG', 'ffmpeg')
        cls.server = Studio(('127.0.0.1', 0), cls.ffmpeg, True)
        cls.url = f'http://127.0.0.1:{cls.server.server_port}'
        cls.thread = Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()
        cls.thread.join()

    def send(self, slug='test', media=b'fake', extra=None):
        query = urlencode({'id': slug, 'title': 'تجربة 🎵', 'color': 'purple'})
        return urlopen(Request(f'{self.url}/convert?{query}', data=media,
                               headers={'Content-Type': 'application/octet-stream', **(extra or {})}), timeout=15)

    def test_static_and_status(self):
        with urlopen(self.url) as r:
            self.assertIn(b'Pocket Discs Studio', r.read())
        with urlopen(self.url + '/status') as r:
            self.assertTrue(json.load(r)['preview'])

    def test_invalid_metadata_and_cross_origin_are_rejected(self):
        with self.assertRaises(HTTPError) as invalid:
            self.send(slug='../outside')
        self.assertEqual(invalid.exception.code, 400)
        invalid.exception.close()
        with self.assertRaises(HTTPError) as foreign:
            self.send(extra={'Origin': 'https://example.invalid', 'Sec-Fetch-Site': 'cross-site'})
        self.assertEqual(foreign.exception.code, 403)
        foreign.exception.close()

    def test_real_upload_and_download(self):
        if not shutil.which(self.ffmpeg):
            self.skipTest('FFmpeg unavailable')
        with self.send(media=DEMO.read_bytes()) as r:
            self.assertIn('pocket_discs_test.smod', r.headers['Content-Disposition'])
            self.assertGreater(float(r.headers['X-Track-Duration']), 4)
            package = r.read()
        with ZipFile(io.BytesIO(package)) as z:
            song = json.loads(z.read('data/pocket_discs_test/jukebox_song/track.json'))
            self.assertEqual(song['description']['text'], 'تجربة 🎵')
            self.assertIn(b'\x01vorbis', z.read('assets/pocket_discs_test/sounds/track.ogg')[:100])


if __name__ == '__main__':
    unittest.main()
