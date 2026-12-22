// The first script of every widget document: the guard, then the height
// reporter. See WIDGET_FRAME in src-tauri/core/src/bundle/fold.rs for what
// each is for.
(function () {
  if (self.origin !== 'null') {
    try {
      document.write(
        '<body style="margin:0"><iframe sandbox="allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads allow-forms allow-modals" style="border:0;width:100%;height:100vh"></iframe><plaintext style="display:none">',
      );
      document.querySelector('iframe').src = location.href;
    } catch (e) {
      window.stop();
    }
    return;
  }
  if (parent === window) return;
  var last = 0,
    queued = 0;
  function send() {
    queued = 0;
    var h = Math.ceil(document.documentElement.getBoundingClientRect().height);
    if (!(h > 0) || Math.abs(h - last) < 2) return;
    last = h;
    parent.postMessage({ mfw: 1, type: 'size', height: h }, '*');
  }
  function later() {
    if (!queued) queued = setTimeout(send, 30);
  }
  function start() {
    new ResizeObserver(later).observe(document.documentElement);
    new MutationObserver(later).observe(document.documentElement, {
      subtree: true,
      childList: true,
      attributes: true,
      characterData: true,
    });
    addEventListener('load', later);
    addEventListener('message', function () {
      setTimeout(later, 0);
    });
    document.fonts && document.fonts.ready.then(later);
    later();
  }
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', start);
  else start();
})();
