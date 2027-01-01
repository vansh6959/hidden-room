// Stops pop-ups that nobody clicked for. This has to happen inside the page:
// while WebView2 handles a new window, it lets other requests of the page
// through without asking, so ads could slip in behind a pop-up.
(() => {
  const clicked = () => navigator.userActivation.isActive;
  const { Image, Proxy, Reflect, String, URL } = window;
  const encode = encodeURIComponent;
  // The app answers this address itself. It never leaves the PC.
  const report = (url) => {
    try { new Image().src = `https://popup.hidden-room.invalid/?${encode(new URL(String(url || "about:blank"), document.baseURI).href)}`; } catch {}
  };
  const opensNew = (link) => link && /^(a|area)$/i.test(link.localName) && link.href && link.target && !/^_(self|top|parent)$/i.test(link.target);
  window.open = new Proxy(window.open, {
    apply(target, self, args) {
      if (clicked() || /^_(self|top|parent)$/i.test(args[1] ?? "")) return Reflect.apply(target, self, args);
      report(args[0]);
      return null;
    },
  });
  HTMLElement.prototype.click = new Proxy(HTMLElement.prototype.click, {
    apply(target, self, args) {
      if (clicked() || !opensNew(self)) return Reflect.apply(target, self, args);
      report(self.href);
    },
  });
  addEventListener("click", (event) => {
    if (event.isTrusted || clicked()) return;
    const link = event.composedPath().find(opensNew);
    if (!link) return;
    event.preventDefault();
    report(link.href);
  }, true);
})();
