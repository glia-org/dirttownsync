#!/usr/bin/env python3
"""Checks the site before a commit:  python3 -I site/tools/check-site.py [site-folder]
- every HTML file parses (tags balanced) and has a lang, a title and unique ids
- every local reference (href, src, CSS url(), preload) exists; fragment links point at an id in that file
- no external URL except in <a href> links and the canonical / og:url / og:image metadata, which are listed
- no http:// anywhere; no <script src>, <link>, <img>, <iframe>, @import or url() pointing to another server
- every <img> has alt, width and height
- demo/ (the app's built preview, generated: its bundle holds XML namespace strings and error-message URLs): no
  network calls (fetch, XMLHttpRequest, WebSocket, sendBeacon, EventSource, importScripts), its HTML loads only local
  files; other URLs in the bundle are listed, not failed
- assets/dig.js and demo.js: no network calls; SVG files: no external references
Exit code 1 on any problem."""
import re, sys
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urlsplit, unquote

root = Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent).resolve()
problems, external = [], {}
VOID = {'meta', 'link', 'img', 'br', 'hr', 'input', 'source', 'area', 'base', 'col', 'wbr', 'path', 'circle', 'rect'}
SKIP_DIRS = {'tools'}  # tools/ holds scripts and tools/preview, a copy of the app UI used for screenshots
GENERATED = 'demo'      # the app's built preview: scanned separately below

def is_ext(u): return bool(re.match(r'^(https?:)?//', u)) or u.startswith(('mailto:', 'tel:'))

class P(HTMLParser):
    def __init__(self, f):
        super().__init__(convert_charrefs=True); self.f = f; self.stack = []; self.ids = set(); self.refs = []; self.lang = False; self.title = False; self.in_title = False; self.imgs = []
    def err(self, m): problems.append(f'{self.f.relative_to(root)}:{self.getpos()[0]}: {m}')
    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag == 'html' and a.get('lang'): self.lang = True
        if tag == 'title': self.in_title = True
        if 'id' in a:
            if a['id'] in self.ids: self.err(f'duplicate id {a["id"]}')
            self.ids.add(a['id'])
        if tag == 'img':
            for k in ('alt', 'width', 'height'):
                if k not in a: self.err(f'<img> without {k}: {a.get("src")}')
        for k in ('href', 'src', 'poster'):
            if k in a and a[k] is not None:
                self.refs.append((tag, k, a[k], a.get('rel', ''), a.get('property', '')))
        if tag == 'meta' and a.get('content', '').startswith(('http://', 'https://')):
            if (a.get('property') or a.get('name')) not in ('og:url', 'og:image'): self.err(f'external URL in meta {a}')
            else: external.setdefault(a['content'], []).append(f'{self.f.relative_to(root)} meta {a.get("property")}')
        if tag == 'style' or tag == 'script': pass
        if tag not in VOID:
            self.stack.append((tag, self.getpos()[0]))
    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if tag not in VOID and self.stack and self.stack[-1][0] == tag: self.stack.pop()
    def handle_endtag(self, tag):
        if tag == 'title': self.in_title = False
        if tag in VOID: return
        if not self.stack or self.stack[-1][0] != tag:
            self.err(f'unexpected </{tag}> (open: {self.stack[-1] if self.stack else None})'); return
        self.stack.pop()
    def handle_data(self, d):
        if self.in_title and d.strip(): self.title = True

def css_urls(text): return re.findall(r'url\(\s*[\'"]?([^\'")]+)', text)

def check_local(f, u, ids_by_file):
    u2 = urlsplit(u)
    if u.startswith('data:') : return
    path = unquote(u2.path)
    target = f if path == '' else (root / path.lstrip('/') if path.startswith('/') else (f.parent / path))
    if target.is_dir(): target = target / 'index.html'
    if not target.exists(): problems.append(f'{f.relative_to(root)}: missing {u}'); return
    if u2.fragment and target.suffix == '.html':
        ids = ids_by_file.get(target)
        if ids is not None and u2.fragment not in ids: problems.append(f'{f.relative_to(root)}: no #{u2.fragment} in {target.relative_to(root)}')

htmls = [p for p in root.rglob('*.html') if not (set(p.relative_to(root).parts) & SKIP_DIRS)]
NET = re.compile(r'\b(fetch|XMLHttpRequest|WebSocket|sendBeacon|EventSource|importScripts)\b\s*[(\w]')
parsed = {}
for f in htmls:
    txt = f.read_text(encoding='utf8')
    p = P(f); p.feed(txt); p.close()
    if p.stack: p.err(f'unclosed <{p.stack[-1][0]}> from line {p.stack[-1][1]}')
    if not p.lang: problems.append(f'{f.relative_to(root)}: <html> without lang')
    if not p.title: problems.append(f'{f.relative_to(root)}: no title')
    parsed[f] = (p, txt)
ids_by_file = {f: p.ids for f, (p, t) in parsed.items()}

for f, (p, txt) in parsed.items():
    if 'http://' in txt: problems.append(f'{f.relative_to(root)}: contains http://')
    for tag, k, u, rel, prop in p.refs:
        if is_ext(u):
            if tag == 'a' and k == 'href' or (tag == 'link' and rel == 'canonical'):
                external.setdefault(u, []).append(str(f.relative_to(root)))
            else: problems.append(f'{f.relative_to(root)}: external <{tag} {k}> {u}')
        else: check_local(f, u, ids_by_file)
    for style in re.findall(r'<style[^>]*>(.*?)</style>', txt, re.S):
        for u in css_urls(style):
            if is_ext(u): problems.append(f'{f.relative_to(root)}: external url() {u}')
            elif not u.startswith('data:'): check_local(f, u, ids_by_file)
    for m in re.finditer(r'@import', ''.join(re.findall(r'<style[^>]*>(.*?)</style>', txt, re.S))): problems.append(f'{f.relative_to(root)}: @import')

demo_urls = {}
for f in root.rglob('*'):
    parts = set(f.relative_to(root).parts)
    if f.suffix == '.svg' and not (parts & SKIP_DIRS):
        t = f.read_text(encoding='utf8')
        for u in re.findall(r'(?:href|src)=[\'"](https?:[^\'"]+)', t) + css_urls(t):
            if is_ext(u): problems.append(f'{f.relative_to(root)}: external reference {u}')
    if f.suffix == '.js' and GENERATED in f.relative_to(root).parts[:1]:
        t = f.read_text(encoding='utf8')
        for m in NET.finditer(t): problems.append(f'{f.relative_to(root)}: network call {m.group(0)}')
        for u in set(re.findall(r'https?://[^\s"\'`)\\<>]+', t)):
            if not u.startswith(('http://www.w3.org/', 'https://svelte.dev/e/')): demo_urls[u[:110]] = 1
        continue
    if f.suffix in ('.css', '.js') and not (parts & SKIP_DIRS):
        t = f.read_text(encoding='utf8')
        for m in NET.finditer(t): problems.append(f'{f.relative_to(root)}: network call {m.group(0)}')
        if 'http://' in t: problems.append(f'{f.relative_to(root)}: contains http://')
        if f.suffix == '.css':
            for u in css_urls(t):
                if is_ext(u): problems.append(f'{f.relative_to(root)}: external url() {u}')
                elif not u.startswith('data:'): check_local(f, u, {})
        else:
            for u in re.findall(r'''(?:fetch|import|XMLHttpRequest|sendBeacon)\s*\(?\s*['"](https?:[^'"]+)''', t): problems.append(f'{f.relative_to(root)}: network call {u}')

print('External URLs (links and metadata only):')
for u in sorted(external): print(f'  {u}  <- {", ".join(sorted(set(external[u])))}')
print('Other URLs inside the demo bundle (strings for links the app opens in the real app; the demo frame is sandboxed without popups; w3.org namespaces and svelte.dev error texts omitted):')
for u in sorted(demo_urls): print('  ' + u)
print(f'{len(htmls)} HTML files checked: ' + ', '.join(str(f.relative_to(root)) for f in htmls))
if problems:
    print('\nPROBLEMS:'); [print('  ' + x) for x in problems]; sys.exit(1)
print('OK')
