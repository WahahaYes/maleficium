// The first script of every widget document: the guard, the theme, the
// height and the blocked address. See WIDGET_FRAME in
// crates/mfw-service/src/bundle/fold.rs for what each is for.
(function () {
  if (self.origin !== 'null') {
    try {
      document.write(
        '<body style="margin:0"><iframe sandbox="allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads allow-forms allow-modals allow-pointer-lock" allowfullscreen style="border:0;width:100%;height:100vh"></iframe><plaintext style="display:none">',
      );
      document.querySelector('iframe').src = location.href;
    } catch (e) {
      window.stop();
    }
    return;
  }
  if (parent === window) return;
  var root = document.documentElement,
    last = -2,
    queued = 0,
    themed = false;
  function post(message) {
    message.mfw = 1;
    parent.postMessage(message, '*');
  }
  function send() {
    queued = 0;
    if (!themed || document.readyState !== 'complete') return;
    var h = Math.ceil(root.getBoundingClientRect().height);
    if (Math.abs(h - last) < 2) return;
    last = h;
    post({ type: 'size', height: h });
  }
  function later() {
    if (!queued) queued = setTimeout(send, 30);
  }
  addEventListener(
    'message',
    function (e) {
      var d = e.data;
      if (e.source === parent && d && d.mfw === 1 && d.type === 'theme') {
        root.setAttribute('data-theme', d.mode);
        root.style.colorScheme = d.mode;
        for (var name in d.tokens) root.style.setProperty(name, d.tokens[name]);
        themed = true;
      }
      setTimeout(later, 0);
    },
    true,
  );
  function blocked(e) {
    if (!/^\w+:\/\//.test(e.blockedURI)) return;
    document.removeEventListener('securitypolicyviolation', blocked);
    post({ type: 'blocked', address: e.blockedURI });
  }
  document.addEventListener('securitypolicyviolation', blocked);
  function start() {
    new ResizeObserver(later).observe(root);
    new MutationObserver(later).observe(root, {
      subtree: true,
      childList: true,
      attributes: true,
      characterData: true,
    });
    addEventListener('load', later);
    document.fonts && document.fonts.ready.then(later);
    later();
  }
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', start);
  else start();
  post({ type: 'theme' });
})();
