/* "Try it": runs a copy of the app's browser preview (demo/, made by tools/copy-demo.sh) in a frame. The preview has
   its own in-page mock bridge: its actions change made-up data in that page only; nothing is sent anywhere.
   Buttons load a scene (?show=...), the page's language and a light/dark switch are passed on, Reset reloads the
   scene. The window is the app's size (1160 x 760) scaled down to fit; on narrow screens the narrow layout (500 px).
   It is the page's hero, so it loads at once; below 560 px the section shows a picture and plain links instead. */
(function () {
  'use strict';
  var root = document.querySelector('[data-demo]');
  if (!root) return;
  var frame = root.querySelector('iframe'), win = root.querySelector('.demo-win'), buttons = root.querySelectorAll('[data-show]');
  var themeBtn = root.querySelector('[data-theme-toggle]'), resetBtn = root.querySelector('[data-reset]');
  var scene = 'home', dark = true, started = false, narrow = false, size = [1160, 760];

  function fit() {
    var cw = win.parentNode.clientWidth;
    if (!cw) return 1;
    narrow = cw < 760;
    size = narrow ? [500, 800] : [1160, 760];
    var k = Math.min(1, cw / size[0]);
    frame.style.width = size[0] + 'px'; frame.style.height = size[1] + 'px';
    frame.style.transform = 'scale(' + k + ')';
    win.style.height = Math.round(size[1] * k) + 'px'; win.style.width = Math.round(size[0] * k) + 'px'; win.style.maxWidth = '100%';
    return k;
  }
  function url() {
    return 'demo/index.html?show=' + encodeURIComponent(scene) + '&lang=' + (document.documentElement.lang === 'de' ? 'de' : 'en') +
      '&theme=' + (dark ? 'dark' : 'light') + (narrow ? '&frame=narrow' : '');
  }
  function load() {
    started = true; fit();
    try { frame.contentWindow.location.replace(new URL(url(), location.href).href); } catch (e) { frame.src = url(); }
    for (var i = 0; i < buttons.length; i++) buttons[i].setAttribute('aria-pressed', buttons[i].getAttribute('data-show') === scene ? 'true' : 'false');
  }
  for (var i = 0; i < buttons.length; i++) buttons[i].addEventListener('click', function () { scene = this.getAttribute('data-show'); load(); });
  if (resetBtn) resetBtn.addEventListener('click', load);
  if (themeBtn) themeBtn.addEventListener('click', function () { dark = !dark; themeBtn.setAttribute('aria-pressed', dark ? 'true' : 'false'); load(); });

  var lastNarrow = null;
  function onResize() { var before = narrow; fit(); if (win.parentNode.clientWidth > 0 && (!started || before !== narrow)) load(); }
  if (window.ResizeObserver) new ResizeObserver(onResize).observe(win.parentNode); else window.addEventListener('resize', onResize);
  new MutationObserver(function () { if (started) load(); }).observe(document.documentElement, { attributes: true, attributeFilter: ['lang'] });

  fit();
  if (win.parentNode.clientWidth > 0) load();   // the hero: loads at once; stays unloaded where the picture is shown instead
  root._demo = { load: load, scene: function () { return scene; } };
})();
