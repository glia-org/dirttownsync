/* "Dig here, it arrives there": two small terrain patches in raw WebGL 2, no libraries.
   Left: your PC, which the visitor digs with the pointer. Right: Anna's PC. Save sends the change: a dump truck
   crosses to the other patch, tips its load, and that patch takes on the new shape. An illustration of what the app
   does with a world, not the app. Cheap by design: two 72 x 72 meshes, one draw per patch plus one for road, truck
   and soil; frames are drawn only while something moves or changes, and not at all while off screen.
   The ground is a heightfield; contour lines are computed per pixel from its height (every fifth is heavier). */
(function () {
  'use strict';
  var N = 72, TILT = 50 * Math.PI / 180, S = Math.sin(TILT), C = Math.cos(TILT);
  var BUCKET = 0.2, FLOOR = -0.3, CEIL = 0.34, KONT = 22;

  var VS = '#version 300 es\n' +
    'in vec2 aUV; in vec3 aD; uniform vec2 uScale; uniform vec2 uTilt;\n' +
    'out vec2 vUV; out float vH; out vec2 vN;\n' +
    'void main(){ float h = aD.x; vUV = aUV; vH = h; vN = aD.yz;\n' +
    ' float sy = aUV.y * uTilt.x - h * uTilt.y; float depth = -(aUV.y * uTilt.y + h * uTilt.x) * .5;\n' +
    ' gl_Position = vec4(aUV.x * uScale.x, -sy * uScale.y, depth, 1.); }';
  var FS = '#version 300 es\nprecision mediump float;\n' +
    'in vec2 vUV; in float vH; in vec2 vN; uniform vec3 uCursor; uniform float uCursorOn; uniform float uK; out vec4 o;\n' +
    'float ln(float c, float w){ return 1. - smoothstep(.0, 1.2, abs(fract(c + .5) - .5) / max(w, 1e-4)); }\n' +
    'void main(){\n' +
    ' vec3 n = normalize(vec3(vN.x, sqrt(max(1. - dot(vN, vN), .001)), vN.y));\n' +
    ' vec3 sun = normalize(vec3(-.5, .72, -.45));\n' +
    ' float l = .5 + .62 * max(dot(n, sun), 0.);\n' +
    ' vec3 lo = vec3(.43, .30, .16), mid = vec3(.74, .58, .33), hi = vec3(.95, .83, .55);\n' +
    ' float t = smoothstep(-.3, .32, vH); vec3 col = t < .5 ? mix(lo, mid, t * 2.) : mix(mid, hi, t * 2. - 1.);\n' +
    ' col *= l;\n' +
    ' float c = vH * uK; float w = fwidth(c);\n' +
    ' float a = ln(c, w) * .38, a5 = ln(c / 5., w / 5.) * .7;\n' +
    ' col = mix(col, vec3(.22, .13, .04), clamp(a + a5, 0., .8));\n' +
    ' float e = max(abs(vUV.x), abs(vUV.y)); col = mix(col, vec3(.09, .08, .05), smoothstep(.975, .99, e));\n' +
    ' float d = length(vUV - uCursor.xy); float fw = fwidth(d);\n' +
    ' float ring = (1. - smoothstep(.0, 1.5 * fw + .006, abs(d - uCursor.z))) * uCursorOn;\n' +
    ' col = mix(col, vec3(.96, .72, .0), ring);\n' +
    ' o = vec4(col, 1.); }';
  var VS2 = '#version 300 es\nin vec2 aP; in vec4 aC; uniform vec2 uRes; out vec4 vC;\n' +
    'void main(){ vec2 c = aP / uRes * 2. - 1.; gl_Position = vec4(c.x, -c.y, 0., 1.); vC = aC; }';
  var FS2 = '#version 300 es\nprecision mediump float;\nin vec4 vC; out vec4 o;\nvoid main(){ o = vec4(vC.rgb * vC.a, vC.a); }';

  function reduced() { return window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches; }

  function baseHeights() {
    var H = new Float32Array(N * N), sum = 0, i, j;
    function g(u, v, cu, cv, s) { var du = u - cu, dv = v - cv; return Math.exp(-(du * du + dv * dv) / s); }
    for (j = 0; j < N; j++) for (i = 0; i < N; i++) {
      var u = -1 + 2 * i / (N - 1), v = -1 + 2 * j / (N - 1);
      var h = .13 * Math.sin(1.7 * u + .6) * Math.sin(1.4 * v - .3) + .15 * g(u, v, -.45, -.35, .22) + .12 * g(u, v, .5, .4, .2) -
        .09 * g(u, v, .05, .62, .16) + .02 * Math.sin(9 * u + 3) * Math.sin(8 * v);
      H[j * N + i] = h; sum += h;
    }
    var mean = sum / (N * N);
    for (i = 0; i < H.length; i++) H[i] = Math.max(FLOOR + .04, Math.min(CEIL - .04, H[i] - mean));
    return H;
  }

  function init(root, opts) {
    opts = opts || {};
    var canvas = root.querySelector('canvas'), hit = root.querySelector('.dig-hit');
    var gl = canvas && canvas.getContext('webgl2', { antialias: true, alpha: true, premultipliedAlpha: true });
    if (!gl) return null;

    function sh(type, src) { var s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s)); return s; }
    function prog(vs, fs) { var p = gl.createProgram(); gl.attachShader(p, sh(gl.VERTEX_SHADER, vs)); gl.attachShader(p, sh(gl.FRAGMENT_SHADER, fs)); gl.linkProgram(p); if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p)); return p; }
    var P1, P2;
    try { P1 = prog(VS, FS); P2 = prog(VS2, FS2); } catch (e) { return null; }

    /* mesh */
    var uv = new Float32Array(N * N * 2), idx = new Uint16Array((N - 1) * (N - 1) * 6), i, j, k = 0;
    for (j = 0; j < N; j++) for (i = 0; i < N; i++) { uv[2 * (j * N + i)] = -1 + 2 * i / (N - 1); uv[2 * (j * N + i) + 1] = -1 + 2 * j / (N - 1); }
    for (j = 0; j < N - 1; j++) for (i = 0; i < N - 1; i++) { var a = j * N + i; idx.set([a, a + N, a + 1, a + 1, a + N, a + N + 1], k); k += 6; }
    var uvBuf = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, uvBuf); gl.bufferData(gl.ARRAY_BUFFER, uv, gl.STATIC_DRAW);
    var idxBuf = gl.createBuffer(); gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, idxBuf); gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, idx, gl.STATIC_DRAW);
    var locUV = gl.getAttribLocation(P1, 'aUV'), locD = gl.getAttribLocation(P1, 'aD');
    var U1 = {}; ['uScale', 'uTilt', 'uCursor', 'uCursorOn', 'uK'].forEach(function (n) { U1[n] = gl.getUniformLocation(P1, n); });

    function makePatch() {
      var p = { h: baseHeights(), d: new Float32Array(N * N * 3), buf: gl.createBuffer(), vao: gl.createVertexArray(), dirty: true };
      gl.bindVertexArray(p.vao);
      gl.bindBuffer(gl.ARRAY_BUFFER, uvBuf); gl.enableVertexAttribArray(locUV); gl.vertexAttribPointer(locUV, 2, gl.FLOAT, false, 0, 0);
      gl.bindBuffer(gl.ARRAY_BUFFER, p.buf); gl.bufferData(gl.ARRAY_BUFFER, p.d.byteLength, gl.DYNAMIC_DRAW);
      gl.enableVertexAttribArray(locD); gl.vertexAttribPointer(locD, 3, gl.FLOAT, false, 0, 0);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, idxBuf);
      gl.bindVertexArray(null);
      return p;
    }
    var A = makePatch(), B = makePatch();
    function upload(p) {
      var h = p.h, d = p.d, step = 2 / (N - 1), x, y;
      for (y = 0; y < N; y++) for (x = 0; x < N; x++) {
        var o = y * N + x, hl = h[y * N + Math.max(x - 1, 0)], hr = h[y * N + Math.min(x + 1, N - 1)], hu = h[Math.max(y - 1, 0) * N + x], hd = h[Math.min(y + 1, N - 1) * N + x];
        var sx = (hr - hl) / (step * (Math.min(x + 1, N - 1) - Math.max(x - 1, 0))) * 1.8, sz = (hd - hu) / (step * (Math.min(y + 1, N - 1) - Math.max(y - 1, 0))) * 1.8;
        var len = Math.sqrt(sx * sx + 1 + sz * sz);
        d[3 * o] = h[o]; d[3 * o + 1] = -sx / len; d[3 * o + 2] = -sz / len;
      }
      gl.bindBuffer(gl.ARRAY_BUFFER, p.buf); gl.bufferSubData(gl.ARRAY_BUFFER, 0, d); p.dirty = false;
    }
    function sample(h, u, v) {
      var fx = (u + 1) / 2 * (N - 1), fy = (v + 1) / 2 * (N - 1);
      fx = Math.max(0, Math.min(N - 1.001, fx)); fy = Math.max(0, Math.min(N - 1.001, fy));
      var x = Math.floor(fx), y = Math.floor(fy), tx = fx - x, ty = fy - y;
      return (h[y * N + x] * (1 - tx) + h[y * N + x + 1] * tx) * (1 - ty) + (h[(y + 1) * N + x] * (1 - tx) + h[(y + 1) * N + x + 1] * tx) * ty;
    }

    /* road, truck and soil: one small dynamic triangle buffer */
    var buf2 = gl.createBuffer(), vao2 = gl.createVertexArray(), MAXV = 6000, v2 = new Float32Array(MAXV * 6), n2 = 0;
    var locP = gl.getAttribLocation(P2, 'aP'), locC = gl.getAttribLocation(P2, 'aC'), uRes = gl.getUniformLocation(P2, 'uRes');
    gl.bindVertexArray(vao2); gl.bindBuffer(gl.ARRAY_BUFFER, buf2); gl.bufferData(gl.ARRAY_BUFFER, v2.byteLength, gl.DYNAMIC_DRAW);
    gl.enableVertexAttribArray(locP); gl.vertexAttribPointer(locP, 2, gl.FLOAT, false, 24, 0);
    gl.enableVertexAttribArray(locC); gl.vertexAttribPointer(locC, 4, gl.FLOAT, false, 24, 8); gl.bindVertexArray(null);
    function tri(x1, y1, x2, y2, x3, y3, c) {
      if (n2 + 3 > MAXV) return; var o = n2 * 6, q = [x1, y1, x2, y2, x3, y3];
      for (var m = 0; m < 3; m++) { v2[o++] = q[2 * m]; v2[o++] = q[2 * m + 1]; v2[o++] = c[0]; v2[o++] = c[1]; v2[o++] = c[2]; v2[o++] = c[3]; } n2 += 3;
    }
    function poly(pts, c) { for (var m = 1; m < pts.length - 1; m++) tri(pts[0][0], pts[0][1], pts[m][0], pts[m][1], pts[m + 1][0], pts[m + 1][1], c); }
    function rect(x, y, w, h, c) { poly([[x, y], [x + w, y], [x + w, y + h], [x, y + h]], c); }
    function disc(x, y, r, c) { var pts = [], m; for (m = 0; m < 12; m++) pts.push([x + r * Math.cos(m * Math.PI / 6), y + r * Math.sin(m * Math.PI / 6)]); poly(pts, c); }

    /* layout in CSS pixels */
    var W = 0, Hc = 0, dpr = 1, pw = 0, R = 0;
    function layout() {
      var r = canvas.getBoundingClientRect(); W = Math.max(1, r.width); Hc = Math.max(1, r.height);
      dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(W * dpr); canvas.height = Math.round(Hc * dpr);
      pw = W * .44; R = Math.min(pw / 2 * .97, (Hc / 2) / (S + .3));
      need = true;
    }
    function tscale() { return Math.max(1, Math.min(1.5, W / 700)); }
    function vpRect(which) { return which === 0 ? [0, 0, pw, Hc] : [W - pw, 0, pw, Hc]; }

    /* state */
    var need = true, visible = true, anim = null, hover = null, down = false, dirty = false, status = 'idle';
    var clods = [], reducedMotion = reduced(), raf = 0, lastT = 0, auto = null;
    var snapshot = null, startB = null;
    var pose = null;               // set by still(): freezes truck and soil for the still image

    function setState(left, right, msg) {
      var pa = root.querySelector('[data-patch=a]'), pb = root.querySelector('[data-patch=b]');
      if (pa) pa.setAttribute('data-state', left); if (pb) pb.setAttribute('data-state', right);
      var live = root.querySelector('.dig-live'); if (live && msg) live.setAttribute('data-msg', msg);
      var save = root.querySelector('[data-act=save]');
      if (save) { save.disabled = !(dirty && !anim); }
      var reset = root.querySelector('[data-act=reset]'); if (reset) reset.disabled = !!anim;
      var dig = root.querySelector('[data-act=auto]'); if (dig) dig.disabled = !!anim || !!auto;
    }
    function msg(k) { return root.getAttribute('data-msg-' + k + '-' + (document.documentElement.lang === 'de' ? 'de' : 'en')) || ''; }
    function announce(txt) { var live = root.querySelector('.dig-live'); if (live) live.textContent = txt; }

    /* digging */
    function stamp(u, v) {
      var h = A.h, rim = BUCKET * 1.55, i0 = Math.max(0, Math.floor((u - rim + 1) / 2 * (N - 1))), i1 = Math.min(N - 1, Math.ceil((u + rim + 1) / 2 * (N - 1)));
      var j0 = Math.max(0, Math.floor((v - rim + 1) / 2 * (N - 1))), j1 = Math.min(N - 1, Math.ceil((v + rim + 1) / 2 * (N - 1)));
      var removed = 0, tw = 0, i, j, du, dv, d, w;
      for (j = j0; j <= j1; j++) for (i = i0; i <= i1; i++) {
        du = -1 + 2 * i / (N - 1) - u; dv = -1 + 2 * j / (N - 1) - v; d = Math.sqrt(du * du + dv * dv);
        if (d < BUCKET) { w = 1 - d / BUCKET; w = w * w * (3 - 2 * w); var nh = Math.max(FLOOR, h[j * N + i] - .03 * w); removed += h[j * N + i] - nh; h[j * N + i] = nh; }
        else if (d < rim) { w = 1 - Math.abs(d - BUCKET * 1.25) / (BUCKET * .3); if (w > 0) tw += w; }
      }
      if (tw > 0 && removed > 0) for (j = j0; j <= j1; j++) for (i = i0; i <= i1; i++) {
        du = -1 + 2 * i / (N - 1) - u; dv = -1 + 2 * j / (N - 1) - v; d = Math.sqrt(du * du + dv * dv);
        if (d >= BUCKET && d < rim) { w = 1 - Math.abs(d - BUCKET * 1.25) / (BUCKET * .3); if (w > 0) h[j * N + i] = Math.min(CEIL, h[j * N + i] + removed * .7 * w / tw); }
      }
      /* soften the pile and the walls a little so the ground does not keep the stamp's shape */
      var si0 = Math.max(1, i0 - 1), si1 = Math.min(N - 2, i1 + 1), sj0 = Math.max(1, j0 - 1), sj1 = Math.min(N - 2, j1 + 1), tmp = [], q = 0;
      for (j = sj0; j <= sj1; j++) for (i = si0; i <= si1; i++) tmp[q++] = (h[j * N + i - 1] + h[j * N + i + 1] + h[(j - 1) * N + i] + h[(j + 1) * N + i]) / 4;
      q = 0; for (j = sj0; j <= sj1; j++) for (i = si0; i <= si1; i++) { h[j * N + i] += .4 * (tmp[q++] - h[j * N + i]); }
      A.dirty = true; dirty = true; need = true;
    }
    var last = null;
    function digTo(u, v) {
      if (last) {
        var dx = u - last[0], dz = v - last[1], dist = Math.sqrt(dx * dx + dz * dz), steps = Math.max(1, Math.ceil(dist / (BUCKET * .3)));
        for (var s = 1; s <= steps; s++) stamp(last[0] + dx * s / steps, last[1] + dz * s / steps);
      } else stamp(u, v);
      last = [u, v];
    }
    function pick(clientX, clientY) {
      var r = hit.getBoundingClientRect(), px = clientX - r.left, py = clientY - r.top;
      var u = (px - pw / 2) / R, rel = (py - Hc / 2) / R, v = rel / S, k2;
      for (k2 = 0; k2 < 3; k2++) v = (rel + sample(A.h, u, v) * C) / S;
      return [Math.max(-1, Math.min(1, u)), Math.max(-1, Math.min(1, v))];
    }
    function setStatusPlaying() { if (!anim) setState('playing', 'idle', ''); }
    if (hit) {
      hit.addEventListener('pointerdown', function (e) {
        if (anim || auto) return; down = true; hit.setPointerCapture(e.pointerId); var p = pick(e.clientX, e.clientY); last = null; digTo(p[0], p[1]); hover = p; setStatusPlaying(); frame(); e.preventDefault();
      });
      hit.addEventListener('pointermove', function (e) {
        var p = pick(e.clientX, e.clientY); hover = p; need = true; if (down && !anim) digTo(p[0], p[1]); frame();
      });
      function up() { if (down) { down = false; last = null; } }
      hit.addEventListener('pointerup', up); hit.addEventListener('pointercancel', up);
      hit.addEventListener('pointerleave', function () { if (!down) { hover = null; need = true; frame(); } });
    }

    /* actions */
    function resetAll() {
      if (anim) return; A.h = baseHeights(); B.h = baseHeights(); A.dirty = B.dirty = true; dirty = false; clods = []; auto = null; need = true;
      setState('idle', 'idle', ''); announce(msg('reset')); frame();
    }
    function save() {
      if (!dirty || anim) return;
      snapshot = new Float32Array(A.h); startB = new Float32Array(B.h); dirty = false;
      announce(msg('saved'));
      if (reducedMotion) { B.h.set(snapshot); B.dirty = true; need = true; setState('saved', 'done', ''); announce(msg('done')); frame(); return; }
      anim = { t0: performance.now(), dumped: false }; setState('saved', 'arriving', ''); frame();
    }
    function autoDig() {
      if (anim || auto) return;
      if (reducedMotion) { last = null; for (var s = 0; s <= 40; s++) { var t = s / 40; digTo(-.6 + 1.2 * t, .25 * Math.sin(t * 6.3) - .1); } last = null; setState('playing', 'idle', ''); frame(); return; }
      auto = { t0: performance.now(), n: 0 }; last = null; setState('playing', 'idle', ''); frame();
    }
    root.addEventListener('click', function (e) {
      var b = e.target.closest && e.target.closest('[data-act]'); if (!b) return; var a = b.getAttribute('data-act');
      if (a === 'save') save(); else if (a === 'reset') resetAll(); else if (a === 'auto') autoDig();
    });

    /* truck geometry, drawn in CSS px then scaled by dpr through uRes */
    var YEL = [.96, .72, 0, 1], DARK = [.09, .08, .05, 1], WIN = [.8, .9, .95, 1], SOIL = [.45, .31, .16, 1], GREY = [.6, .6, .58, 1];
    function truck(x, y, s, tilt, load) {
      function T(px, py) { return [x + px * s, y + py * s]; }
      function Rb(px, py) { var dx = px - 0, dy = py - 17, c = Math.cos(tilt), sn = Math.sin(tilt); return T(dx * c - dy * sn, dx * sn + dy * c + 17); }   // bed pivots at its rear bottom
      poly([T(-2, 16), T(54, 16), T(54, 22), T(-2, 22)], DARK);
      poly([Rb(-1.5, 2.5), Rb(35.5, 2.5), Rb(35.5, 17.5), Rb(-1.5, 17.5)], DARK);
      poly([Rb(0, 4), Rb(34, 4), Rb(34, 16), Rb(0, 16)], YEL);
      if (load > .02) { var top = 16 - 9 * load; poly([Rb(1.5, top), Rb(32.5, top), Rb(32.5, 15), Rb(1.5, 15)], SOIL); }
      poly([T(35, 7), T(47, 7), T(54, 14), T(54, 21), T(35, 21)], DARK);
      poly([T(36.5, 9), T(46, 9), T(52.5, 15), T(52.5, 20), T(36.5, 20)], YEL);
      poly([T(38.5, 10.5), T(45, 10.5), T(49.5, 15), T(38.5, 15)], WIN);
      disc(x + 9 * s, y + 23 * s, 5.6 * s, DARK); disc(x + 43 * s, y + 23 * s, 5.6 * s, DARK);
      disc(x + 9 * s, y + 23 * s, 2.2 * s, GREY); disc(x + 43 * s, y + 23 * s, 2.2 * s, GREY);
    }
    function ease(t) { return t < .5 ? 2 * t * t : 1 - Math.pow(-2 * t + 2, 2) / 2; }
    var T_TRAVEL = 1700, T_DUMP = 700, T_MORPH = 1000;
    function truckPose(el) {
      var s = tscale(), roadY = Hc / 2 - 12 * s, xs = pw * .62, xe = W - pw + pw * .5;
      var x, tilt = 0, load = 1;
      if (el < T_TRAVEL) { x = xs + (xe - xs) * ease(el / T_TRAVEL); }
      else { x = xe; var t = Math.min(1, (el - T_TRAVEL) / T_DUMP); tilt = -Math.sin(Math.min(1, t * 1.4) * Math.PI / 2) * .55 * (el < T_TRAVEL + T_DUMP + 300 ? 1 : Math.max(0, 1 - (el - T_TRAVEL - T_DUMP - 300) / 400)); load = 1 - Math.min(1, Math.max(0, (t - .15) / .7)); }
      return { x: x, y: roadY, s: s, tilt: tilt, load: load };
    }

    function update(now, dt) {
      var changed = false;
      if (auto) {
        var t = (now - auto.t0) / 1100;
        if (t >= 1) { auto = null; last = null; setState('playing', 'idle', ''); }
        else { digTo(-.62 + 1.24 * t, .28 * Math.sin(t * 6.3) - .08); }
        changed = true;
      }
      if (anim) {
        var el = now - anim.t0;
        if (!anim.dumped && el >= T_TRAVEL + T_DUMP * .25) {
          anim.dumped = true; var tp = truckPose(el);
          for (var q = 0; q < 26; q++) clods.push({ x: tp.x + (-2 + Math.random() * 6) * tp.s, y: tp.y + 15 * tp.s, vx: -(.25 + Math.random() * .9), vy: -.2 + Math.random() * .4, born: now + q * 22, s: (1.8 + Math.random() * 2.2) * tp.s });
        }
        if (el > T_TRAVEL + T_DUMP * .3) {
          var m = Math.min(1, (el - T_TRAVEL - T_DUMP * .3) / T_MORPH), e2 = m * m * (3 - 2 * m);
          for (var i2 = 0; i2 < B.h.length; i2++) B.h[i2] = startB[i2] + (snapshot[i2] - startB[i2]) * e2;
          B.dirty = true;
        }
        if (el > T_TRAVEL + T_DUMP * .3 + T_MORPH + 450) {
          anim = null; B.h.set(snapshot); B.dirty = true; setState('saved', 'done', ''); announce(msg('done'));
        }
        changed = true;
      }
      for (var c = clods.length - 1; c >= 0; c--) {
        var cl = clods[c]; if (now < cl.born) continue;
        cl.vy += .0016 * dt * 1; cl.x += cl.vx * dt * .06; cl.y += cl.vy * dt * .09; cl.life = (cl.life || 0) + dt;
        if (cl.life > 600) clods.splice(c, 1); changed = true;
      }
      if (changed) need = true;
    }

    function draw(now) {
      gl.viewport(0, 0, canvas.width, canvas.height); gl.disable(gl.SCISSOR_TEST); gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      gl.enable(gl.SCISSOR_TEST); gl.enable(gl.DEPTH_TEST); gl.depthFunc(gl.LESS); gl.disable(gl.BLEND);
      gl.useProgram(P1);
      for (var w = 0; w < 2; w++) {
        var p = w === 0 ? A : B, r = vpRect(w);
        if (p.dirty) upload(p);
        var x = Math.round(r[0] * dpr), wd = Math.round(r[2] * dpr), ht = canvas.height;
        gl.viewport(x, 0, wd, ht); gl.scissor(x, 0, wd, ht); gl.clear(gl.DEPTH_BUFFER_BIT);
        gl.uniform2f(U1.uScale, R / (pw / 2), R / (Hc / 2)); gl.uniform2f(U1.uTilt, S, C); gl.uniform1f(U1.uK, KONT);
        var cur = (w === 0 && hover && !anim) ? hover : null;
        gl.uniform3f(U1.uCursor, cur ? cur[0] : 0, cur ? cur[1] : 0, BUCKET); gl.uniform1f(U1.uCursorOn, cur ? (down || auto ? 1 : .75) : 0);
        gl.bindVertexArray(p.vao); gl.drawElements(gl.TRIANGLES, idx.length, gl.UNSIGNED_SHORT, 0);
      }
      /* road, truck, soil */
      gl.disable(gl.DEPTH_TEST); gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      gl.viewport(0, 0, canvas.width, canvas.height); gl.scissor(0, 0, canvas.width, canvas.height);
      n2 = 0;
      var s = tscale(), ry = Hc / 2 - 12 * s;
      rect(pw - 4, ry + 17 * s, W - 2 * pw + 8, 9 * s, [.12, .11, .07, 1]);
      for (var dx = pw + 6; dx < W - pw - 8; dx += 18 * s) rect(dx, ry + 21 * s, 9 * s, 1.6 * s, YEL);
      var tp = null;
      if (anim) tp = truckPose(now - anim.t0); else if (pose) tp = pose;
      for (var c = 0; c < clods.length; c++) { var cl = clods[c]; if (now < cl.born && !pose) continue; rect(cl.x, cl.y, cl.s, cl.s, [.45, .31, .16, Math.max(0, 1 - (cl.life || 0) / 600)]); }
      if (tp) truck(tp.x, tp.y, tp.s, tp.tilt, tp.load);
      gl.useProgram(P2); gl.uniform2f(uRes, W, Hc);
      gl.bindVertexArray(vao2); gl.bindBuffer(gl.ARRAY_BUFFER, buf2); gl.bufferSubData(gl.ARRAY_BUFFER, 0, v2, 0, n2 * 6); gl.drawArrays(gl.TRIANGLES, 0, n2);
      gl.bindVertexArray(null);
    }

    function frame() {
      if (raf) return;
      raf = requestAnimationFrame(function (now) {
        raf = 0; if (!visible) return;
        var dt = Math.min(50, now - (lastT || now)); lastT = now;
        update(performance.now(), dt);
        if (need) { need = false; draw(performance.now()); }
        if (anim || auto || clods.length) frame(); else lastT = 0;
      });
    }
    var ro = window.ResizeObserver ? new ResizeObserver(function () { layout(); frame(); }) : null;
    if (ro) ro.observe(canvas); else window.addEventListener('resize', function () { layout(); frame(); });
    if (window.IntersectionObserver) new IntersectionObserver(function (en) { visible = en[0].isIntersecting; if (visible) { need = true; frame(); } }).observe(root);
    canvas.addEventListener('webglcontextlost', function (e) { e.preventDefault(); root.classList.remove('ok'); });
    if (window.matchMedia) { var mq = window.matchMedia('(prefers-reduced-motion: reduce)'); (mq.addEventListener || mq.addListener).call(mq, 'change', function () { reducedMotion = reduced(); }); }

    root.classList.add('ok'); layout(); setState('idle', 'idle', ''); frame();

    /* hooks for the still image and for tests */
    var api = {
      state: function () { return { sumA: A.h.reduce(function (a, b) { return a + b; }, 0), dirty: dirty, anim: !!anim, minA: Math.min.apply(null, A.h), minB: Math.min.apply(null, B.h), equal: A.h.every(function (v, i) { return v === B.h[i]; }), left: (root.querySelector('[data-patch=a]') || root).getAttribute('data-state'), right: (root.querySelector('[data-patch=b]') || root).getAttribute('data-state'), clods: clods.length }; },
      still: function () {
        reducedMotion = true; last = null; for (var s = 0; s <= 50; s++) { var t = s / 50; digTo(-.7 + 1.4 * t, .3 * Math.sin(t * 6.3) - .1); } last = null; hover = null;
        pose = { x: pw * .62 + (W - pw + pw * .5 - pw * .62) * .5, y: Hc / 2 - 12 * tscale(), s: tscale(), tilt: 0, load: 1 };
        setState('saved', 'arriving', ''); need = true; frame();
      }
    };
    root._dig = api;
    return api;
  }

  window.DirtDig = { init: init };
  function boot() { var els = document.querySelectorAll('.dig'); for (var q = 0; q < els.length; q++) if (!els[q]._dig) { try { init(els[q]); } catch (e) { } } }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot); else boot();
})();
