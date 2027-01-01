(plain, special) => {
  // Hides parts of a page. `plain` holds CSS selectors, `special` holds rules
  // that CSS cannot express, such as "the box whose text says Sponsored".
  const add = (rules) => {
    const sheet = new CSSStyleSheet();
    for (const rule of rules) {
      // One at a time, so a rule the browser does not know spoils only itself
      try { sheet.insertRule(rule, sheet.cssRules.length); } catch {}
    }
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  };
  add(plain.map((selector) => `${selector}{display:none!important}`));
  if (!special.length) return;

  const matcher = (text) => {
    const parts = /^\/(.*)\/([a-z]*)$/s.exec(text);
    if (parts) return new RegExp(parts[1], parts[2]);
    return { test: (value) => value.includes(text) };
  };
  const steps = {
    "css-selector": (nodes, arg, first) =>
      first ? [...document.querySelectorAll(arg)]
        : nodes.flatMap((n) => (/^\s*[+~]/.test(arg)
          ? [...(n.parentElement?.querySelectorAll(`:scope>:nth-child(${[...n.parentElement.children].indexOf(n) + 1})${arg}`) ?? [])]
          : [...n.querySelectorAll(`:scope${arg}`)])),
    "has-text": (nodes, arg) => { const m = matcher(arg); return nodes.filter((n) => m.test(n.textContent)); },
    "min-text-length": (nodes, arg) => nodes.filter((n) => n.textContent.length >= Number(arg)),
    "matches-path": (nodes, arg) => (matcher(arg).test(location.pathname + location.search) ? nodes : []),
    "matches-attr": (nodes, arg) => {
      const [name, value] = arg.split("=").map((p) => p.replace(/^"|"$/g, ""));
      const [byName, byValue] = [matcher(name), value === undefined ? null : matcher(value)];
      return nodes.filter((n) => [...n.attributes].some((a) =>
        (name.startsWith("/") ? byName.test(a.name) : a.name === name) && (!byValue || byValue.test(a.value))));
    },
    "upward": (nodes, arg) => nodes.map((n) => {
      if (!/^\d+$/.test(arg)) return n.parentElement?.closest(arg);
      let up = n;
      for (let i = Number(arg); i > 0 && up; i--) up = up.parentElement;
      return up;
    }).filter(Boolean),
    "xpath": (nodes, arg, first) => (first ? [document] : nodes).flatMap((n) => {
      const found = document.evaluate(arg, n, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
      return Array.from({ length: found.snapshotLength }, (_, i) => found.snapshotItem(i)).filter((e) => e.nodeType === 1);
    }),
  };
  for (const [name, pseudo] of [["matches-css", null], ["matches-css-before", "::before"], ["matches-css-after", "::after"]]) {
    steps[name] = (nodes, arg) => {
      const at = arg.indexOf(":");
      const value = matcher(arg.slice(at + 1).trim());
      return nodes.filter((n) => value.test(getComputedStyle(n, pseudo).getPropertyValue(arg.slice(0, at).trim())));
    };
  }
  const act = (node, action) => {
    if (!action) node.style.setProperty("display", "none", "important");
    else if (action.type === "remove") node.remove();
    else if (action.type === "style" && !node.style.cssText.includes(action.arg)) node.style.cssText += `;${action.arg}`;
    else if (action.type === "remove-attr") node.removeAttribute(action.arg);
    else if (action.type === "remove-class") node.classList.remove(action.arg);
  };
  const known = special.filter((rule) => rule.selector.every((s) => steps[s.type]));
  const run = () => {
    for (const { selector, action } of known) {
      try {
        const nodes = selector.reduce((found, s, i) => (i && !found.length ? found : steps[s.type](found, s.arg, i === 0)), []);
        for (const node of nodes) act(node, action);
      } catch {}
    }
  };
  let waiting = false;
  const later = () => {
    if (waiting) return;
    waiting = true;
    setTimeout(() => { waiting = false; run(); }, 200);
  };
  new MutationObserver(later).observe(document, { childList: true, subtree: true });
  later();
};
