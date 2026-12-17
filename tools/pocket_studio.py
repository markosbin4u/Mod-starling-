#!/usr/bin/env python3
"""Run Pocket Discs Studio locally; no third-party Python modules required."""
import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

import pocket_discs as discs

ASSETS = Path(__file__).with_name('pocket_studio')
FILES = {'/': ('index.html', 'text/html; charset=utf-8'),
         '/studio.css': ('studio.css', 'text/css; charset=utf-8'),
         '/studio.js': ('studio.js', 'application/javascript; charset=utf-8')}


class Studio(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address, ffmpeg, preview=False):
        super().__init__(address, Handler)
        self.ffmpeg = ffmpeg
        self.preview = preview
        self.slot = threading.BoundedSemaphore(1)


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        # No filenames, titles or query strings in access logs.
        pass

    def setup(self):
        super().setup()
        self.connection.settimeout(35)

    def body(self, status, data, mime, extra=()):
        self.send_response(status)
        self.send_header('Content-Type', mime)
        self.send_header('Content-Length', str(len(data)))
        self.send_header('Cache-Control', 'no-store')
        self.send_header('X-Content-Type-Options', 'nosniff')
        self.send_header('Content-Security-Policy', "default-src 'self'; media-src blob:; img-src 'self' data:; object-src 'none'; base-uri 'none'")
        for key, val in extra:
            self.send_header(key, val)
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def json(self, status, value):
        self.body(status, json.dumps(value, ensure_ascii=False).encode(), 'application/json; charset=utf-8')

    def do_GET(self):
        path = urlsplit(self.path).path
        if path == '/status':
            return self.json(200, {'ready': bool(shutil.which(self.server.ffmpeg)), 'preview': self.server.preview})
        if path in FILES:
            name, content_type = FILES[path]
            return self.body(200, (ASSETS / name).read_bytes(), content_type)
        self.json(404, {'error': 'Not found'})

    def do_POST(self):
        request = urlsplit(self.path)
        if request.path != '/convert':
            return self.json(404, {'error': 'Unknown endpoint'})
        origin = self.headers.get('Origin')
        # Preview proxies may rewrite Host; browser cross-site POSTs still send Sec-Fetch-Site.
        fetch_site = self.headers.get('Sec-Fetch-Site')
        host_match = origin and urlsplit(origin).netloc.lower() == self.headers.get('Host', '').lower()
        if fetch_site not in (None, 'same-origin') or (origin and not host_match and fetch_site != 'same-origin'):
            return self.json(403, {'error': 'Open Pocket Discs Studio directly in the browser'})
        if self.headers.get_content_type() != 'application/octet-stream' or self.headers.get('Transfer-Encoding'):
            return self.json(415, {'error': 'Expected a raw audio file'})
        try:
            length = int(self.headers.get('Content-Length', '0'))
            if not 0 < length <= discs.MAX_INPUT:
                return self.json(413, {'error': 'Choose a nonempty file under 100 MiB'})
            q = parse_qs(request.query, max_num_fields=3, strict_parsing=True)
            slug, title, color = (q.get(k, [''])[0] for k in ('id', 'title', 'color'))
            name = discs.track_id(slug)
            discs.title_text(title)
            if color not in discs.COLORS:
                raise ValueError('Choose a disc color')
        except ValueError as exc:
            return self.json(400, {'error': str(exc)})
        if not self.server.slot.acquire(blocking=False):
            return self.json(429, {'error': 'Studio is converting another track. Try again shortly.'})
        try:
            with tempfile.TemporaryDirectory(prefix='pocket-studio-') as directory:
                work = Path(directory)
                source = work / 'input.audio'
                with source.open('wb') as file:
                    while length:
                        chunk = self.rfile.read(min(length, 65536))
                        if not chunk:
                            return self.json(400, {'error': 'Incomplete audio upload'})
                        file.write(chunk)
                        length -= len(chunk)
                archive, duration = discs.build_package(source, work, slug, title, color, self.server.ffmpeg)
            self.body(200, archive, 'application/octet-stream',
                      [('Content-Disposition', f'attachment; filename="{name}.smod"'), ('X-Track-Duration', f'{duration:.2f}')])
        except FileNotFoundError:
            self.json(503, {'error': 'FFmpeg is missing. Install FFmpeg and restart Studio.'})
        except (subprocess.SubprocessError, socket.timeout, OSError):
            self.json(422, {'error': 'Could not read this audio. Try an unprotected MP3, WAV, M4A or OGG.'})
        except ValueError as exc:
            self.json(422, {'error': str(exc)})
        finally:
            self.server.slot.release()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--host', default='127.0.0.1')
    p.add_argument('--port', type=int, default=8765)
    p.add_argument('--ffmpeg', default=os.environ.get('FFMPEG', 'ffmpeg'))
    p.add_argument('--preview', action='store_true', help='Show a notice that conversion runs on a hosted sandbox')
    args = p.parse_args()
    if not shutil.which(args.ffmpeg):
        p.error('FFmpeg is required. Install it or provide --ffmpeg /path/to/ffmpeg.')
    with Studio((args.host, args.port), args.ffmpeg, args.preview) as server:
        print(f'Pocket Discs Studio: http://{args.host}:{server.server_port}', flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == '__main__':
    main()
