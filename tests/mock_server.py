#!/usr/bin/env python3
"""Faux FreshRSS (API Google Reader) + faux Karakeep, pour les tests et la démo.

Usage : python3 tests/mock_server.py [port]   (0 = port libre ; le port est écrit sur la 1re ligne)
Compte FreshRSS : demo / api-secret · clé Karakeep : kk-key
"""
import hashlib
import json
import struct
import sys
import threading
import time
import urllib.parse
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

USER, PW, TOKEN, KEY = 'demo', 'api-secret', 'demo/0123abcd', 'kk-key'
READ = 'user/-/state/com.google/read'
STAR = 'user/-/state/com.google/starred'
ALL = 'user/-/state/com.google/reading-list'

CATS = [
    ('user/-/label/Tech', 'Tech', [(1, 'LinuxFr.org'), (2, 'Fedora Magazine'), (3, 'Phoronix')]),
    ('user/-/label/Économie & co', 'Économie & co', [(4, 'Les Échos')]),
    ('user/-/label/Ville', 'Ville', [(5, 'Actu locale'), (6, 'Site de la mairie')]),
]
TITLES = [
    'Fedora 44 est disponible : GNOME 50, DNF5 partout et noyau 6.19',
    'Rust 1.97 stabilise les closures asynchrones dans les traits',
    'GTK 4.20 : le nouveau moteur de rendu Vulkan devient la norme',
    'Le marché du vélo électrique ralentit en Europe',
    'Ligne C du métro : les essais commencent au printemps',
    'Travaux avenue de la Gare : circulation alternée jusqu\'en mars',
    'libadwaita 1.8 : de nouveaux widgets pour les applications adaptatives',
    'FreshRSS 1.27 améliore l\'API Google Reader',
    'Les prix de l\'énergie en légère baisse ce trimestre',
    'Un nouveau parc urbain en centre-ville',
    'WebKitGTK corrige plusieurs failles de sécurité',
    'Wayland : le partage d\'écran fonctionne enfin partout',
]
lock = threading.Lock()
ITEMS = []
now = int(time.time())
for n in range(30):
    cat = CATS[n % 3]
    fid, fname = cat[2][n % len(cat[2])]
    t = TITLES[n % len(TITLES)] + ('' if n < len(TITLES) else f' (suite {n // len(TITLES)})')
    ITEMS.append({
        'id': f'tag:google.com,2005:reader/item/{n:016x}', 'title': t, 'feed': f'feed/{fid}', 'source': fname,
        'published': now - n * 5400, 'read': n % 4 == 3, 'starred': n in (1, 6),
        'content': (f'<h2>{t}</h2><p>Résumé de l\'article numéro {n}. <b>Texte en gras</b>, un <a href="/article/{n}">lien relatif</a> '
                    f'et du <code>code</code>.</p><script>alert("x")</script><blockquote>Une citation pour la forme.</blockquote>'
                    f'<p onclick="evil()">Paragraphe avec un attribut à supprimer.</p>' + ('<p><img src="@BASE@/img/thumb.jpg"></p>' if n % 2 == 0 else '')),
        'link': f'https://example.org/article/{n}',
    })
BOOKMARKS = {}
LISTS = [{'id': 'l1', 'name': 'À lire', 'type': 'manual'}, {'id': 'l2', 'name': 'Auto', 'type': 'smart'}]
LIST_ITEMS = {}
LOG = []


def png(w, h, pixel):
    """PNG minimal fabriqué avec la bibliothèque standard (pas besoin de Pillow)."""
    raw = b''.join(b'\x00' + b''.join(bytes(pixel(x, y)) for x in range(w)) for y in range(h))

    def chunk(t, d):
        return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d) & 0xffffffff)
    return (b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0))
            + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b''))


def image(kind):
    if kind == 'fav':  # rond blanc sur fond orange
        return png(32, 32, lambda x, y: (255, 255, 255) if (x - 16) ** 2 + (y - 16) ** 2 < 64 else (230, 97, 0))
    # dégradé bleu avec un soleil
    return png(400, 260, lambda x, y: (250, 210, 90) if (x - 200) ** 2 + (y - 120) ** 2 < 2500 else (40 + y // 3, 90 + y // 4, 160))


FAKE_RPM = b'FAUX-RPM-' * 500
RPM_NAME = 'feedrss-9.9.0-1.fc44.x86_64.rpm'
BASE = ''


def release():
    """Fausse réponse de GET /repos/ankister/feedrss/releases/latest."""
    return {'tag_name': 'v9.9.0', 'draft': False, 'prerelease': False, 'html_url': f'{BASE}/releases/v9.9.0',
            'body': 'Version de démonstration.\n- Nouvelle fonction A\n- Correction B',
            'assets': [{'name': RPM_NAME, 'browser_download_url': f'{BASE}/dl/{RPM_NAME}', 'size': len(FAKE_RPM)},
                       {'name': 'feedrss-9.9.0-1.fc44.src.rpm', 'browser_download_url': f'{BASE}/dl/src', 'size': 1},
                       {'name': 'SHA256SUMS', 'browser_download_url': f'{BASE}/dl/SHA256SUMS', 'size': 100}]}


IMAGES = {'/img/fav.png': ('image/png', image('fav')), '/img/thumb.jpg': ('image/png', image('thumb'))}


def unread_counts():
    c = {}
    for i in ITEMS:
        if not i['read']:
            for k in (i['feed'], cat_of(i['feed']), ALL):
                c[k] = c.get(k, 0) + 1
    return c


def cat_of(feed):
    for cid, _, feeds in CATS:
        if any(f'feed/{f}' == feed for f, _ in feeds):
            return cid
    return ''


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def send(self, code, body=b'', ctype='application/json'):
        if isinstance(body, (dict, list)):
            body = json.dumps(body).encode()
        elif isinstance(body, str):
            body = body.encode()
        self.send_response(code)
        self.send_header('Content-Type', ctype)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def body(self):
        n = int(self.headers.get('Content-Length') or 0)
        return self.rfile.read(n) if n else b''

    def do_GET(self):
        self.route('GET')

    def do_POST(self):
        self.route('POST')

    def do_PUT(self):
        self.route('PUT')

    def route(self, method):
        raw = self.path
        path, _, query = raw.partition('?')
        q = urllib.parse.parse_qs(query)
        LOG.append((method, raw))
        if path == '/repos/ankister/feedrss/releases/latest':
            return self.send(200, release())
        if path == f'/dl/{RPM_NAME}':
            return self.send(200, FAKE_RPM, 'application/octet-stream')
        if path in ('/dl/SHA256SUMS', '/dl/BADSUMS'):
            h = hashlib.sha256(FAKE_RPM if path == '/dl/SHA256SUMS' else b'autre').hexdigest()
            return self.send(200, f'{h}  {RPM_NAME}\n', 'text/plain')
        if path in IMAGES:
            return self.send(200, IMAGES[path][1], IMAGES[path][0])
        if path.startswith('/api/v1'):
            return self.karakeep(method, path[7:])
        g = '/api/greader.php'
        if not path.startswith(g):
            return self.send(404, 'introuvable', 'text/plain')
        path = path[len(g):]
        if path == '/accounts/ClientLogin':
            f = urllib.parse.parse_qs(self.body().decode())
            if f.get('Email') == [USER] and f.get('Passwd') == [PW]:
                return self.send(200, f'SID={TOKEN}\nLSID=null\nAuth={TOKEN}\n', 'text/plain')
            return self.send(401, 'Unauthorized', 'text/plain')
        if self.headers.get('Authorization') != f'GoogleLogin auth={TOKEN}':
            return self.send(401, 'Unauthorized', 'text/plain')
        p = path[len('/reader/api/0'):]
        if p == '/token':
            return self.send(200, 'TOKEN-T\n', 'text/plain')
        if p == '/subscription/list':
            subs = []
            for cid, cname, feeds in CATS:
                for fid, fname in feeds:
                    subs.append({'id': f'feed/{fid}', 'title': fname, 'htmlUrl': f'https://site{fid}.org/',
                                 'iconUrl': 'f.php?fav' if fid == 1 else '/img/fav.png', 'categories': [{'id': cid, 'label': cname}]})
            return self.send(200, {'subscriptions': subs})
        if p == '/unread-count':
            c = unread_counts()
            return self.send(200, {'max': 1000, 'unreadcounts': [{'id': k, 'count': v} for k, v in c.items()]})
        if p.startswith('/stream/contents/'):
            segs = p[len('/stream/contents/'):]
            if '%2F' in segs.upper():
                return self.send(400, 'flux invalide (slash encodé)', 'text/plain')
            sid = '/'.join(urllib.parse.unquote(x) for x in segs.split('/'))
            with lock:
                its = [i for i in ITEMS if sid == ALL or sid == i['feed'] or sid == cat_of(i['feed']) or (sid == STAR and i['starred'])]
            if sid not in (ALL, STAR) and not sid.startswith('feed/') and not sid.startswith('user/-/label/'):
                return self.send(400, 'flux inconnu', 'text/plain')
            if q.get('xt') == [READ]:
                its = [i for i in its if not i['read']]
            its.sort(key=lambda i: i['published'], reverse=q.get('r') != ['o'])
            n = int(q.get('n', ['20'])[0])
            start = int(q.get('c', ['0'])[0])
            page = its[start:start + n]
            out = []
            for i in page:
                cats = [ALL] + ([READ] if i['read'] else []) + ([STAR] if i['starred'] else []) + [cat_of(i['feed'])]
                out.append({'id': i['id'], 'title': i['title'], 'published': i['published'], 'author': 'Rédaction',
                            'canonical': [{'href': i['link']}], 'alternate': [{'href': i['link']}], 'categories': cats,
                            'origin': {'streamId': i['feed'], 'title': i['source']}, 'summary': {'content': i['content']}})
            r = {'id': sid, 'items': out}
            if start + n < len(its):
                r['continuation'] = str(start + n)
            return self.send(200, r)
        if method == 'POST' and p in ('/edit-tag', '/mark-all-as-read'):
            f = urllib.parse.parse_qs(self.body().decode())
            if f.get('T') != ['TOKEN-T']:
                return self.send(401, 'token', 'text/plain')
            with lock:
                if p == '/edit-tag':
                    for i in ITEMS:
                        if i['id'] in f.get('i', []):
                            for key, on in (('a', True), ('r', False)):
                                for tag in f.get(key, []):
                                    if tag == READ:
                                        i['read'] = on
                                    elif tag == STAR:
                                        i['starred'] = on
                else:
                    sid, ts = f['s'][0], int(f['ts'][0]) // 1_000_000
                    for i in ITEMS:
                        if (sid == ALL or sid == i['feed'] or sid == cat_of(i['feed'])) and i['published'] <= ts:
                            i['read'] = True
            return self.send(200, 'OK', 'text/plain')
        return self.send(404, 'introuvable', 'text/plain')

    def karakeep(self, method, p):
        if self.headers.get('Authorization') != f'Bearer {KEY}':
            return self.send(401, {'message': 'Unauthorized'})
        b = json.loads(self.body() or b'null')
        if p == '/lists' and method == 'GET':
            return self.send(200, {'lists': LISTS})
        if p == '/lists' and method == 'POST':
            l = {'id': f'l{len(LISTS) + 1}', 'name': b['name'], 'type': b.get('type', 'manual')}
            LISTS.append(l)
            return self.send(201, l)
        if p == '/bookmarks' and method == 'POST':
            for bid, bm in BOOKMARKS.items():
                if bm['url'] == b['url']:
                    return self.send(200, {'id': bid, **bm})
            bid = f'bm{len(BOOKMARKS) + 1}'
            BOOKMARKS[bid] = {'url': b['url'], 'title': b.get('title'), 'tags': []}
            return self.send(201, {'id': bid, **BOOKMARKS[bid]})
        parts = p.strip('/').split('/')
        if len(parts) == 3 and parts[0] == 'bookmarks' and parts[2] == 'tags' and method == 'POST':
            BOOKMARKS[parts[1]]['tags'] += [t['tagName'] for t in b['tags']]
            return self.send(200, {'attached': []})
        if len(parts) == 4 and parts[0] == 'lists' and parts[2] == 'bookmarks' and method == 'PUT':
            LIST_ITEMS.setdefault(parts[1], set()).add(parts[3])
            return self.send(204, b'')
        if p == '/_state':
            return self.send(200, {'bookmarks': BOOKMARKS, 'lists': LISTS, 'list_items': {k: sorted(v) for k, v in LIST_ITEMS.items()}})
        return self.send(404, {'message': 'Not found'})


if __name__ == '__main__':
    srv = ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1]) if len(sys.argv) > 1 else 0), H)
    base = BASE = f'http://127.0.0.1:{srv.server_address[1]}'
    for i in ITEMS:
        i['content'] = i['content'].replace('@BASE@', base)
    print(srv.server_address[1], flush=True)
    srv.serve_forever()
