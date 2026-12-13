#!/usr/bin/env python3
"""Generate the topographic contour texture used behind the app content.

Run:  python3 -I app/ui/tools/contours.py        (no libraries needed)
Writes src/assets/contours-light.svg and contours-dark.svg (same lines, two line colours).

Method: periodic fractal gradient noise on a grid (a few broad hills and a valley with
finer relief on top), marching squares at a fixed elevation interval, segments chained
into closed or edge-to-edge lines, simplified (Douglas-Peucker) and drawn as smooth
quadratic curves. The field wraps, so the tile repeats without seams. Every fifth line
is an index contour (thicker); two of them carry an elevation number.
"""
import math, os, random

W, H = 1440, 960          # tile size in px (the CSS draws it at this size)
CELL = 8                  # grid cell in px
NX, NY = W // CELL, H // CELL
BASE = (3, 2)             # lattice cells across the tile for the broadest octave
OCT = [(1.0, 1), (0.45, 2), (0.17, 4), (0.06, 8)]   # (amplitude, frequency factor)
LEVELS = 50               # contour lines across the elevation range
INDEX_EVERY = 5
SEED = 7
LOW_M, HIGH_M = 140, 390  # elevation range in metres (for the labels)
EPS = 0.45                # simplification tolerance in px

rng = random.Random(SEED)

def make_octave(px, py):
    return [[(lambda a: (math.cos(a), math.sin(a)))(rng.uniform(0, 2 * math.pi)) for _ in range(px)] for _ in range(py)]

def fade(t): return t * t * t * (t * (t * 6 - 15) + 10)

def perlin(g, px, py, x, y):
    x0, y0 = int(math.floor(x)), int(math.floor(y))
    fx, fy = x - x0, y - y0
    def dot(ix, iy):
        gx, gy = g[iy % py][ix % px]
        return gx * (x - ix) + gy * (y - iy)
    u, v = fade(fx), fade(fy)
    a = dot(x0, y0) + u * (dot(x0 + 1, y0) - dot(x0, y0))
    b = dot(x0, y0 + 1) + u * (dot(x0 + 1, y0 + 1) - dot(x0, y0 + 1))
    return a + v * (b - a)

octs = []
for amp, f in OCT:
    px, py = BASE[0] * f, BASE[1] * f
    octs.append((amp, px, py, make_octave(px, py)))

# field on (NX+1) x (NY+1) points; the last row/column repeats the first, so tiles join
field = [[0.0] * (NX + 1) for _ in range(NY + 1)]
for j in range(NY + 1):
    for i in range(NX + 1):
        fx, fy = (i % NX) / NX, (j % NY) / NY
        field[j][i] = sum(a * perlin(g, px, py, fx * px, fy * py) for a, px, py, g in octs)
lo = min(min(r) for r in field); hi = max(max(r) for r in field)
# spread the elevations: half linear, half rank-equalised, so lines are not bunched into cliffs and plateaus
ranked = sorted(v for row in field[:-1] for v in row[:-1])
def rank(v):
    import bisect
    return bisect.bisect_left(ranked, v) / len(ranked)
for row in field:
    for i in range(NX + 1):
        row[i] = 0.5 * (row[i] - lo) / (hi - lo) + 0.5 * rank(row[i])

def lerp_t(a, b, lv):
    return (lv - a) / (b - a)

def contour_lines(lv):
    """Marching squares for one level; returns polylines (list of points) and a closed flag."""
    segs = []  # pairs of edge keys with their coordinates
    for j in range(NY):
        r0, r1 = field[j], field[j + 1]
        for i in range(NX):
            a, b, c, d = r0[i], r0[i + 1], r1[i + 1], r1[i]   # tl tr br bl
            if (a < lv) == (b < lv) == (c < lv) == (d < lv):
                continue
            def top():    return (('h', i, j),     ((i + lerp_t(a, b, lv)) * CELL, j * CELL))
            def right():  return (('v', i + 1, j), ((i + 1) * CELL, (j + lerp_t(b, c, lv)) * CELL))
            def bottom(): return (('h', i, j + 1), ((i + lerp_t(d, c, lv)) * CELL, (j + 1) * CELL))
            def left():   return (('v', i, j),     (i * CELL, (j + lerp_t(a, d, lv)) * CELL))
            case = (a >= lv) * 8 + (b >= lv) * 4 + (c >= lv) * 2 + (d >= lv)
            if case in (1, 14):   segs.append((left(), bottom()))
            elif case in (2, 13): segs.append((bottom(), right()))
            elif case in (3, 12): segs.append((left(), right()))
            elif case in (4, 11): segs.append((top(), right()))
            elif case in (6, 9):  segs.append((top(), bottom()))
            elif case in (7, 8):  segs.append((left(), top()))
            elif case in (5, 10):
                centre_hi = (a + b + c + d) / 4 >= lv
                if (case == 5) == centre_hi:
                    segs.append((left(), top())); segs.append((bottom(), right()))
                else:
                    segs.append((left(), bottom())); segs.append((top(), right()))
    # chain segments by shared edge keys
    ends = {}
    for n, (p, q) in enumerate(segs):
        ends.setdefault(p[0], []).append(n)
        ends.setdefault(q[0], []).append(n)
    used = [False] * len(segs)
    out = []
    def walk(n, key):
        pts = []
        while True:
            used[n] = True
            p, q = segs[n]
            nxt = q if p[0] == key else p
            pts.append(nxt[1]); key = nxt[0]
            cand = [m for m in ends.get(key, []) if not used[m]]
            if not cand: return pts, key
            n = cand[0]
    # open lines first (start at an edge key with a single segment)
    for key, ns in list(ends.items()):
        if len(ns) == 1 and not used[ns[0]]:
            n = ns[0]; p, q = segs[n]
            start = p if p[0] == key else q
            pts, _ = walk(n, key)
            out.append(([start[1]] + pts, False))
    for n in range(len(segs)):
        if not used[n]:
            p, q = segs[n]
            pts, _ = walk(n, p[0])
            out.append(([p[1]] + pts, True))
    return out

def rdp(pts, eps):
    if len(pts) < 3: return pts
    (x1, y1), (x2, y2) = pts[0], pts[-1]
    dx, dy = x2 - x1, y2 - y1
    L = math.hypot(dx, dy) or 1e-9
    dmax, idx = 0, 0
    for k in range(1, len(pts) - 1):
        d = abs(dy * pts[k][0] - dx * pts[k][1] + x2 * y1 - y2 * x1) / L
        if d > dmax: dmax, idx = d, k
    if dmax <= eps: return [pts[0], pts[-1]]
    return rdp(pts[:idx + 1], eps)[:-1] + rdp(pts[idx:], eps)

def fmt(v): return ('%.1f' % v).rstrip('0').rstrip('.')

def smooth_path(pts, closed):
    if len(pts) < 3:
        return 'M' + ' '.join(f'{fmt(x)} {fmt(y)}' for x, y in pts)
    mid = lambda p, q: ((p[0] + q[0]) / 2, (p[1] + q[1]) / 2)
    if closed:
        pts = pts[:-1] if pts[0] == pts[-1] else pts
        m = mid(pts[-1], pts[0])
        d = [f'M{fmt(m[0])} {fmt(m[1])}']
        for k in range(len(pts)):
            c, m = pts[k], mid(pts[k], pts[(k + 1) % len(pts)])
            d.append(f'Q{fmt(c[0])} {fmt(c[1])} {fmt(m[0])} {fmt(m[1])}')
        return ''.join(d) + 'Z'
    d = [f'M{fmt(pts[0][0])} {fmt(pts[0][1])}']
    m = mid(pts[0], pts[1]); d.append(f'L{fmt(m[0])} {fmt(m[1])}')
    for k in range(1, len(pts) - 1):
        m = mid(pts[k], pts[k + 1])
        d.append(f'Q{fmt(pts[k][0])} {fmt(pts[k][1])} {fmt(m[0])} {fmt(m[1])}')
    d.append(f'L{fmt(pts[-1][0])} {fmt(pts[-1][1])}')
    return ''.join(d)

def length(pts): return sum(math.dist(pts[k], pts[k + 1]) for k in range(len(pts) - 1))

normal, index, labels = [], [], []
label_budget = 2
for n in range(1, LEVELS):
    lv = n / LEVELS + 1e-6
    is_index = n % INDEX_EVERY == 0
    metres = round(LOW_M + (HIGH_M - LOW_M) * lv)
    for pts, closed in contour_lines(lv):
        if length(pts) < (70 if closed else 24): continue
        pts = rdp(pts, EPS)
        if is_index and label_budget and not closed and length(pts) > 520:
            # a number in a gap of the line, set along the line, readable left to right
            mid_k = len(pts) // 2
            cx, cy = pts[mid_k]
            if 70 < cx < W - 70 and 70 < cy < H - 70 and (not labels or abs(cy - labels[-1][1]) > 240):
                tx, ty = pts[min(mid_k + 2, len(pts) - 1)][0] - pts[max(mid_k - 2, 0)][0], pts[min(mid_k + 2, len(pts) - 1)][1] - pts[max(mid_k - 2, 0)][1]
                ang = math.degrees(math.atan2(ty, tx))
                if ang > 90: ang -= 180
                if ang < -90: ang += 180
                labels.append((cx, cy, ang, metres))
                label_budget -= 1
                a = [p for p in pts[:mid_k] if math.dist(p, (cx, cy)) > 17]
                # split into two pieces around the label
                first, second, seen = [], [], False
                for p in pts:
                    if math.dist(p, (cx, cy)) <= 17: seen = True; continue
                    (second if seen else first).append(p)
                for piece in (first, second):
                    if len(piece) > 1: index.append(smooth_path(piece, False))
                continue
        (index if is_index else normal).append(smooth_path(pts, closed))

def svg(colour, opacity):
    parts = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" fill="none" stroke="{colour}" stroke-opacity="{opacity}" stroke-linecap="round" stroke-linejoin="round">',
             f'<path stroke-width="1.1" d="{"".join(normal)}"/>',
             f'<path stroke-width="1.9" d="{"".join(index)}"/>']
    for x, y, ang, m in labels:
        parts.append(f'<text transform="translate({fmt(x)} {fmt(y)}) rotate({fmt(ang)})" text-anchor="middle" dominant-baseline="central" '
                     f'font-family="Segoe UI,Arial,sans-serif" font-size="11" font-weight="600" fill="{colour}" fill-opacity="{opacity}" stroke="none">{m}</text>')
    parts.append('</svg>')
    return ''.join(parts)

here = os.path.dirname(os.path.abspath(__file__))
out = os.path.join(here, '..', 'src', 'assets')
os.makedirs(out, exist_ok=True)
for name, colour, opacity in (('light', '#17160f', '.055'), ('dark', '#fff3cc', '.045')):
    p = os.path.join(out, f'contours-{name}.svg')
    open(p, 'w').write(svg(colour, opacity))
    print(p, os.path.getsize(p) // 1024, 'KB')
print('lines', len(normal), len(index), 'labels', [(round(x), round(y), m) for x, y, a, m in labels])
