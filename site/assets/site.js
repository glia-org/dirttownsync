/* Language: English by default, German with ?lang=de or when the browser asks for German. The page works without
   this script (English only). Loaded in the head so the right language shows from the first paint. */
(function () {
  var doc = document.documentElement;
  doc.classList.add('js');
  var titles = {
    en: 'Dirt Town Sync · Anyone in your crew can host the world',
    de: 'Dirt Town Sync · Jeder in deiner Crew kann die Welt hosten'
  };
  function pick() {
    var q = new URLSearchParams(location.search).get('lang');
    if (q === 'de' || q === 'en') return q;
    return (navigator.language || 'en').slice(0, 2) === 'de' ? 'de' : 'en';
  }
  function set(l) {
    doc.lang = l;
    if (titles[l] && doc.hasAttribute('data-home')) document.title = titles[l];
    var links = document.querySelectorAll('a[data-keep-lang]');
    for (var i = 0; i < links.length; i++) links[i].search = '?lang=' + l;
    var sc = document.querySelectorAll('a[data-scene]');
    for (var k = 0; k < sc.length; k++) sc[k].search = '?show=' + sc[k].getAttribute('data-scene') + '&lang=' + l;
  }
  set(pick());
  document.addEventListener('DOMContentLoaded', function () {
    set(doc.lang);
    var sw = document.querySelectorAll('.lang a[data-l]');
    for (var i = 0; i < sw.length; i++) sw[i].addEventListener('click', function (e) {
      e.preventDefault();
      var l = this.getAttribute('data-l');
      set(l);
      history.replaceState(null, '', '?lang=' + l + location.hash);
    });
  });
})();
