"""Password-protected local vault. Use an HTTPS reverse proxy for remote access."""
import argparse
import base64
import getpass
import hmac
import json
import os
import re
from html.parser import HTMLParser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlencode, urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener

ROOT = Path(__file__).resolve().parent


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


class Metadata(HTMLParser):
    def __init__(self):
        super().__init__()
        self.images = {}

    def handle_starttag(self, tag, attrs):
        if tag != 'meta':
            return
        attrs = dict(attrs)
        key = attrs.get('property') or attrs.get('name')
        value = attrs.get('content') or ''
        if key in ('og:image', 'og:image:secure_url', 'twitter:image') and len(value) < 4096:
            url = urlsplit(value)
            if url.scheme == 'https' and url.hostname and not url.username and not url.password:
                self.images.setdefault(key, value)


def thumbnail(key):
    if not re.fullmatch(r'[A-Za-z0-9_-]{1,80}', key):
        return None
    req = Request('https://www.pornhub.com/view_video.php?' + urlencode({'viewkey': key}),
                  headers={'User-Agent': 'Mozilla/5.0', 'Accept': 'text/html'})
    with build_opener(NoRedirect).open(req, timeout=6) as response:
        html = response.read(512_000).decode('utf-8', errors='replace')
    parser = Metadata()
    parser.feed(html)
    return next((parser.images[k] for k in ('og:image:secure_url', 'og:image', 'twitter:image') if k in parser.images), None)


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass  # Do not log private video identifiers.

    def reply(self, code, content=b'', kind='text/plain', **headers):
        self.send_response(code)
        self.send_header('Cache-Control', 'no-store')
        self.send_header('Referrer-Policy', 'no-referrer')
        self.send_header('X-Content-Type-Options', 'nosniff')
        self.send_header('X-Frame-Options', 'DENY')
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(len(content)))
        for k, v in headers.items():
            self.send_header(k.replace('_', '-'), v)
        self.end_headers()
        self.wfile.write(content)

    def do_GET(self):
        supplied = self.headers.get('Authorization', '').encode('utf-8')
        if not hmac.compare_digest(supplied, self.server.auth):
            return self.reply(401, b'Private vault', WWW_Authenticate='Basic realm="Private Vault", charset="UTF-8"')
        path = urlsplit(self.path).path
        files = {'/': ('index.html', 'text/html; charset=utf-8'), '/vault.js': ('vault.js', 'text/javascript; charset=utf-8'),
                 '/vault.css': ('vault.css', 'text/css; charset=utf-8')}
        if path in files:
            name, mime = files[path]
            return self.reply(200, (ROOT / name).read_bytes(), mime)
        if path.startswith('/api/thumbnail/'):
            if self.headers.get('Sec-Fetch-Site') not in (None, 'same-origin'):
                return self.reply(403)
            try:
                image = thumbnail(path.removeprefix('/api/thumbnail/'))
            except (OSError, ValueError):
                image = None
            return self.reply(200, json.dumps({'image': image}).encode(), 'application/json')
        self.reply(404)


if __name__ == '__main__':
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--port', type=int, default=8770)
    args = ap.parse_args()
    password = os.environ.get('VAULT_PASSWORD') or getpass.getpass('Vault password (12+ characters): ')
    if len(password) < 12:
        ap.error('Choose a password of at least 12 characters.')
    with ThreadingHTTPServer(('127.0.0.1', args.port), Handler) as server:
        server.auth = b'Basic ' + base64.b64encode(f'owner:{password}'.encode())
        print(f'Open http://127.0.0.1:{args.port} and sign in as owner.', flush=True)
        server.serve_forever()
