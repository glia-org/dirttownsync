#!/usr/bin/env python3
"""Generates assets/img/contours.svg: a seamless tile of topographic contour lines.
Heightfield: periodic fractal value noise (smooth interpolation, fixed seed), so the tile repeats without a seam.
Lines: marching squares with linear interpolation at evenly spaced heights; every fifth line is an index contour
(heavier). Spacing on the map is uneven because the ground is: lines crowd where it is steep.
Run:  python3 -I site/tools/contours.py        (writes ../assets/img/contours.svg; stdlib only)"""
import math, random, sys
from pathlib import Path

W, H = 1200, 800          # tile size in px (viewBox)
CELL = 10                 # grid cell in px for marching squares
NX, NY = W // CELL, H // CELL
SEED = 7
OCTAVES = [(3, 1.0), (6, .5), (12, .22), (24, .08)]   # (lattice cells across the tile, amplitude)
LEVELS = 26               # contour count; every 5th is an index contour

def lattice(n, m, rnd): return [[rnd.random() for _ in range(n)] for _ in range(m)]
def smooth(t): return t * t * t * (t * (t * 6 - 15) + 10)

def make_height():
    rnd = random.Random(SEED)
    layers = []
    for n, amp in OCTAVES:
        m = max(2, round(n * H / W))
        layers.append((n, m, amp, lattice(n, m, rnd)))
    def h(x, y):                       # x, y in 0..1, periodic
        v = 0.0
        for n, m, amp, g in layers:
            fx, fy = x * n, y * m
            ix, iy = int(math.floor(fx)), int(math.floor(fy))
            tx, ty = smooth(fx - ix), smooth(fy - iy)
            a, b = g[iy % m][ix % n], g[iy % m][(ix + 1) % n]
            c, d = g[(iy + 1) % m][ix % n], g[(iy + 1) % m][(ix + 1) % n]
            v += amp * ((a + (b - a) * tx) * (1 - ty) + (c + (d - c) * tx) * ty)
        return v
    return h

def main():
    h = make_height()
    grid = [[h((i % NX) / NX, (j % NY) / NY) for i in range(NX + 1)] for j in range(NY + 1)]
    lo = min(min(r) for r in grid); hi = max(max(r) for r in grid)
    levels = [lo + (hi - lo) * (k + .5) / LEVELS for k in range(LEVELS)]
    out = {False: [], True: []}
    for k, lv in enumerate(levels):
        segs = []
        for j in range(NY):
            for i in range(NX):
                a, b, c, d = grid[j][i], grid[j][i + 1], grid[j + 1][i + 1], grid[j + 1][i]   # tl tr br bl
                idx = (a > lv) | ((b > lv) << 1) | ((c > lv) << 2) | ((d > lv) << 3)
                if idx in (0, 15): continue
                def e(p, q, vp, vq, P, Q): t = (lv - vp) / (vq - vp); return (P[0] + (Q[0] - P[0]) * t, P[1] + (Q[1] - P[1]) * t)
                x0, y0, x1, y1 = i * CELL, j * CELL, (i + 1) * CELL, (j + 1) * CELL
                T = lambda: e(0, 0, a, b, (x0, y0), (x1, y0)); R = lambda: e(0, 0, b, c, (x1, y0), (x1, y1))
                B = lambda: e(0, 0, d, c, (x0, y1), (x1, y1)); L = lambda: e(0, 0, a, d, (x0, y0), (x0, y1))
                table = {1: [(L, T)], 2: [(T, R)], 3: [(L, R)], 4: [(R, B)], 6: [(T, B)], 7: [(L, B)], 8: [(L, B)], 9: [(T, B)],
                         11: [(R, B)], 12: [(L, R)], 13: [(T, R)], 14: [(L, T)]}
                if idx in (5, 10):
                    mid = (a + b + c + d) / 4
                    if (idx == 5) == (mid > lv): table[idx] = [(L, B), (T, R)] if idx == 5 else [(L, T), (R, B)]
                    else: table[idx] = [(L, T), (R, B)] if idx == 5 else [(L, B), (T, R)]
                for p, q in table[idx]: segs.append((p(), q()))
        out[k % 5 == 2].extend(chain(segs))
    def path(lines):
        s = []
        for ln in lines:
            s.append('M' + ' '.join(f'{x:.1f} {y:.1f}' for x, y in ln).replace(' ', ',', 1) if False else 'M' + 'L'.join(f'{x:.1f} {y:.1f}' for x, y in ln))
        return ''.join(s)
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" fill="none" stroke="#5a3d12" stroke-linejoin="round" stroke-linecap="round">'
           f'<path d="{path(out[False])}" stroke-opacity=".12" stroke-width="1"/><path d="{path(out[True])}" stroke-opacity=".22" stroke-width="1.6"/></svg>')
    dest = Path(__file__).resolve().parent.parent / 'assets' / 'img' / 'contours.svg'
    dest.write_text(svg, encoding='utf8'); print(dest, len(svg) // 1024, 'KB')

def chain(segs):
    """Joins segments that share an end point into polylines."""
    key = lambda p: (round(p[0], 2), round(p[1], 2))
    ends = {}
    for n, (p, q) in enumerate(segs):
        ends.setdefault(key(p), []).append(n); ends.setdefault(key(q), []).append(n)
    used = [False] * len(segs); lines = []
    for n in range(len(segs)):
        if used[n]: continue
        used[n] = True; p, q = segs[n]; line = [p, q]
        for end in (0, 1):
            while True:
                tip = line[-1] if end == 0 else line[0]
                nxt = next((m for m in ends.get(key(tip), []) if not used[m]), None)
                if nxt is None: break
                used[nxt] = True; a, b = segs[nxt]
                other = b if key(a) == key(tip) else a
                if end == 0: line.append(other)
                else: line.insert(0, other)
        lines.append(line)
    return lines

main()
