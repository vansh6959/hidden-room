// The browser: tabs, address bar, panels and daily sites. The websites
// themselves are drawn by the app in a hole below the toolbar.

const ENGINES = {
  duckduckgo: ["DuckDuckGo", "https://duckduckgo.com/?q="],
  brave: ["Brave Search", "https://search.brave.com/search?q="],
  startpage: ["Startpage", "https://www.startpage.com/sp/search?query="],
  google: ["Google", "https://www.google.com/search?q="],
  bing: ["Bing", "https://www.bing.com/search?q="],
};

const ICONS = {
  files: "M12 3 4 6v6c0 5 3.4 7.8 8 9 4.6-1.2 8-4 8-9V6zM12 11v4M12 9.5a1 1 0 1 0 0-.01",
  plus: "M12 5v14M5 12h14", close: "M6 6l12 12M18 6 6 18",
  back: "M19 12H5M11 6l-6 6 6 6", forward: "M5 12h14M13 6l6 6-6 6",
  reload: "M20 11a8 8 0 1 0-2 6.3M20 4v7h-7", lock: "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3",
  open: "M12 4a8 8 0 1 0 .01 0M12 8v5M12 16v.01", search: "M11 5a6 6 0 1 0 .01 0M15.5 15.5 20 20",
  star: "m12 4 2.4 5 5.6.8-4 3.9.9 5.5-4.9-2.6-4.9 2.6.9-5.5-4-3.9 5.6-.8z",
  save: "M5 4h11l3 3v13H5zM9 4v5h6V4M8 20v-6h8v6",
  shield: "M12 3 4 6v6c0 5 3.4 7.8 8 9 4.6-1.2 8-4 8-9V6z",
  download: "M12 4v11M7 11l5 5 5-5M5 20h14", menu: "M12 6v.01M12 12v.01M12 18v.01",
  hide: "M4 4l16 16M9.9 5.8A9.8 9.8 0 0 1 12 5.5c5 0 8.5 4.5 9 6.5a12 12 0 0 1-2.6 3.8M6.2 7.6A12 12 0 0 0 3 12c.5 2 4 6.5 9 6.5a9.700 9.700 0 0 0 4-.9",
  sound: "M5 10v4h3l4 4V6l-4 4zM15.500 9.500a4 4 0 0 1 0 5M18 7a8 8 0 0 1 0 10", muted: "M5 10v4h3l4 4V6l-4 4zM16 10l4 4M20 10l-4 4",
  pencil: "M5 19l1-4L16 5l3 3L9 18z", globe: "M12 4a8 8 0 1 0 .01 0M4 12h16M12 4c3 3 3 13 0 16M12 4c-3 3-3 13 0 16",
  again: "M4 11a8 8 0 1 1 2 6.300M4 4v7h7", print: "M7 9V4h10v5M7 17H5v-7h14v7h-2M8 14h8v6H8z",
  screen: "M4 5h16v11H4zM9 20h6M12 16v4",
  full: "M5 9V5h4M15 5h4v4M19 15v4h-4M9 19H5v-4", tools: "M9 8l-4 4 4 4M15 8l4 4-4 4",
  broom: "M14 4l-4 9M6 13h9l2 7H4z", gear: "M12 9a3 3 0 1 0 .01 0M12 3v3M12 18v3M3 12h3M18 12h3M5.600 5.600l2.100 2.100M16.300 16.300l2.100 2.100M18.400 5.600l-2.100 2.100M7.700 16.300l-2.100 2.100",
  onion: "M12 3c0 3-7 5-7 11a7 7 0 0 0 14 0c0-6-7-8-7-11zM12 9c0 2-3 3-3 5.500a3 3 0 0 0 6 0c0-2.500-3-3.500-3-5.500",
  folder: "M3 7.500a2 2 0 0 1 2-2h4l2 2.500h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
  image: "M4 5h16v14H4zM4 16l5-5 4 4 2.500-2.500L20 17M15.500 9v.01", video: "M4 6h16v12H4zM10.500 9.500v5l4-2.500z",
  audio: "M9 18V6l10-2v12M9 18a2.500 2.500 0 1 1-5 0 2.500 2.500 0 0 1 5 0M19 16a2.500 2.500 0 1 1-5 0 2.500 2.500 0 0 1 5 0",
  pdf: "M6 3h8l4 4v14H6zM14 3v4h4M9 12h6M9 16h6", text: "M6 3h8l4 4v14H6zM14 3v4h4M9 12h6M9 16h4", file: "M6 3h8l4 4v14H6zM14 3v4h4",
  knock: "M6 6h12L6 18h12", safe: "M4 5h16v13H4zM7 18v2M17 18v2M12 8.500a3 3 0 1 0 .01 0M12 11.500v.01",
  person: "M12 4a4 4 0 1 0 .01 0M4.500 20c.6-4 3.700-6 7.500-6s6.900 2 7.500 6",
  power: "M12 4v8M7.500 7a7 7 0 1 0 9 0",
};

let web = null; // everything about this visit, or null while locked

function freshWeb() {
  return {
    tabs: [], active: null, next: 1, closed: [], visited: new Map(), downloads: [], blocked: 0,
    tor: { state: "off", percent: 0 },
    data: { sites: [], engine: "duckduckgo", torEngine: "duckduckgo", engines: [], shield: true, off: [], reputation: true, remember: [], fast: true, accounts: [], nextAccount: 1 },
    account: 0, // the one new tabs use
    panel: null, choices: [], chosen: -1, video: false, asks: [],
  };
}

function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", ICONS[name]);
  if (name === "menu") path.setAttribute("stroke-width", "3.5");
  svg.append(path);
  return svg;
}

function tool(id, name) {
  $(id).querySelector(".icon")?.remove();
  $(id).prepend(icon(name));
}
for (const [id, name] of Object.entries({
  "files-tab": "files", "browser-tab": "globe", "open-knock": "knock", "open-safety": "safe", lock: "lock", "side-quit": "power", "new-tab": "plus", "new-tor-tab": "onion", "shell-hide": "hide", "web-back": "back", "web-forward": "forward",
  "web-reload": "reload", star: "star", "save-button": "save", "shield-button": "shield", "downloads-button": "download", "menu-button": "menu", "account-button": "person",
})) tool(id, name);
for (const element of document.querySelectorAll("#shell button[title], #side button[title]")) element.setAttribute("aria-label", element.title);

const current = () => web?.tabs.find((t) => t.id === web.active);
const quietly = (promise) => promise.catch((error) => {
  if (web && error !== "The room was hidden.") toast(String(error), { bad: true });
});

function hostOf(url) {
  try { return new URL(url).hostname.replace(/^www\./, ""); } catch { return ""; }
}

function pretty(url) {
  if (!/^https?:/.test(url)) return url === "about:blank" ? "" : url;
  return url.replace(/^https?:\/\/(www\.)?/, "").replace(/\/$/, "");
}

/** Turns what was typed into an address, or into a search. */
function toAddress(typed, tor = false) {
  const text = typed.trim();
  // Tor encrypts these by itself, so few of them have https
  if (/^([a-z\d-]+\.)+onion(:\d+)?([/?#]\S*)?$/i.test(text)) return { url: `http://${text}` };
  if (/^https?:\/\/[^\s]+$/i.test(text)) return { url: text };
  const local = /^(localhost|\d{1,3}(\.\d{1,3}){3}|\[[\da-f:]+\])(:\d+)?([/?#]\S*)?$/i.test(text);
  if (local) return { url: `http://${text}` };
  const domain = /^([\p{L}\d]([\p{L}\d-]*[\p{L}\d])?\.)+[\p{L}][\p{L}\d-]+(:\d+)?([/?#]\S*)?$/u.test(text);
  if (domain) return { url: `https://${text}`, guessed: true };
  return { url: searchFor(text, tor), search: true };
}

const isOnion = (url) => hostOf(url).endsWith(".onion");

// ---------- Search engines ----------

/** The built-in engines and the user's own, as { key, name, url }. The words go where %s is. */
const allEngines = () => [
  ...Object.entries(ENGINES).map(([key, [name, url]]) => ({ key, name, url: `${url}%s` })),
  ...web.data.engines.map(({ name, url }) => ({ key: url, name, url, own: true })),
];
/** Searching on an onion site from a normal tab would open a Tor tab every time. */
const enginesFor = (tor) => allEngines().filter((e) => tor || !isOnion(e.url));
const engineFor = (tor) => {
  const choices = enginesFor(tor);
  return choices.find((e) => e.key === web.data[tor ? "torEngine" : "engine"]) ?? choices[0];
};
const searchFor = (text, tor) => engineFor(tor).url.replace("%s", () => encodeURIComponent(text));

/** Finds the place for the words in the address of a search for "test". */
function searchAddress(typed) {
  let url;
  try { url = new URL(typed.trim()); } catch { throw "Paste the whole address, starting with https://"; }
  if (url.protocol !== "https:" && !(url.protocol === "http:" && isOnion(url.href))) {
    throw "Only https addresses work, so that nobody on the way can read your searches.";
  }
  let rest = url.href.slice(url.href.indexOf(url.host) + url.host.length);
  if (!rest.includes("%s")) {
    const before = rest;
    rest = rest.replace(/([?&#][^=&#]*=)test(?=[&#]|$)/i, "$1%s");
    if (rest === before) rest = rest.replace(/\/test(?=[/?#]|$)/i, "/%s");
    if (rest === before) throw "The word test is not in this address. Search for test on that site first.";
  }
  return url.origin + rest;
}

// ---------- Starting and stopping ----------

const settings = () => ({ shield: web.data.shield, off: web.data.off, reputation: web.data.reputation, remember: web.data.remember, fast: web.data.fast,
  accounts: web.data.accounts.map(({ id, all, remember }) => ({ id, all, remember })) });

async function startWeb() {
  if (web) return;
  web = freshWeb();
  const mine = visit;
  const saved = await invoke("web_load").catch((error) => {
    toast(String(error), { bad: true });
    // A damaged file must not be overwritten with an empty one by itself
    web.readOnly = true;
    return null;
  });
  if (mine !== visit || !web) return;
  try {
    if (saved) Object.assign(web.data, JSON.parse(saved));
  } catch { web.readOnly = true; }
  for (const list of ["engines", "accounts"]) if (!Array.isArray(web.data[list])) web.data[list] = [];
  const channel = new Channel();
  channel.onmessage = (message) => { if (mine === visit && web) hear(message); };
  await invoke("web_connect", { channel, settings: settings() });
  drawTabs();
}

function save() {
  web.readOnly = false;
  return quietly(invoke("web_save", { data: JSON.stringify(web.data) }));
}

const inBrowser = () => ["home", "web"].includes(document.body.dataset.screen);

// Called by show() for every change of screen
function screenChanged(id, inside) {
  $("shell").hidden = $("side").hidden = !inside;
  const where = { room: "files-tab", view: "files-tab", home: "browser-tab", web: "browser-tab", knock: "open-knock", guard: "open-safety" };
  for (const element of document.querySelectorAll(".nav")) element.setAttribute("aria-current", element.id === where[id] ? "page" : "false");
  if (!inside) {
    web = null;
    $("tab-count").textContent = "";
    $("tabs").replaceChildren();
    $("sites").replaceChildren();
    $("toasts").replaceChildren();
    $("url").value = "";
    closePanels();
    $("panel").replaceChildren();
    $("suggest").replaceChildren();
  } else if (web && !inBrowser()) {
    web.last = web.active ?? web.last;
    web.active = null;
    closePanels();
    drawTabs();
    place();
  }
}

// ---------- Layout ----------

let placed = "";
/** Tells the app which tab shows and which of our panels lie over it. */
function place(focus = false) {
  if (!web) return;
  const tab = current();
  const scale = devicePixelRatio;
  const boxes = [$("panel"), $("suggest"), ...$("toasts").children].filter((e) => !e.hidden).map((element) => {
    const box = element.getBoundingClientRect();
    return [box.left, box.top, box.right, box.bottom].map((n) => Math.round(n * scale));
  });
  const shell = $("shell").getBoundingClientRect();
  const [top, left] = [shell.height, shell.left].map((n) => Math.round(n * scale));
  // Until Tor is connected there is no page yet, only our own words
  const order = { id: tab?.live && !connecting(tab) ? tab.id : null, top, left, panels: boxes, focus };
  const key = JSON.stringify(order);
  if (key === placed && !focus) return;
  placed = key;
  invoke("web_show", order).catch(() => {});
}
addEventListener("resize", () => { placePanel(); place(); });

// ---------- Tabs ----------

function addTab(values = {}, at = web.tabs.length) {
  const tab = {
    id: web.next++, url: "", title: "", icon: null, loading: false, live: false,
    back: false, forward: false, blocked: 0, hosts: [], covered: true, ...values,
  };
  tab.element = makeTabElement(tab);
  web.tabs.splice(at, 0, tab);
  return tab;
}

const connecting = (tab) => Boolean(tab?.tor && tab.live && web.tor.state !== "ready");

/** Opens an address in a new tab, or an empty new tab. */
function newTab(url = "", { behind = false, tor = false, account = web.account } = {}) {
  const tab = addTab({ tor: tor || isOnion(url), account });
  if (url) go(tab, url);
  if (behind) drawTabs();
  else select(tab);
}

function go(tab, url, guessed = false) {
  if (isOnion(url) && !tab.tor) {
    // The normal connection cannot open these
    if (tab.live) {
      drawBar();
      return newTab(url);
    }
    tab.tor = true;
  }
  Object.assign(tab, { url, loading: true, guessed, typing: null, crashed: false });
  if (tab.live) quietly(invoke("web_go", { id: tab.id, to: url }));
  else {
    tab.live = true;
    quietly(invoke("web_open", { id: tab.id, url, tor: Boolean(tab.tor), account: tab.account ?? 0 }));
  }
}

function select(tab, focusPage = true) {
  if (!web.tabs.includes(tab)) return;
  const before = current();
  if (before && before !== tab && document.activeElement === $("url")) before.typing = $("url").value;
  closePanels();
  web.active = tab.id;
  if (!tab.tor) web.account = tab.account ?? 0;
  // After a crash a tab keeps its address and is loaded again when needed
  if (!tab.live && tab.url) go(tab, tab.url);
  const screen = tab.live ? "web" : "home";
  if (document.body.dataset.screen !== screen) show(screen);
  if (screen === "home") drawSites();
  drawTor();
  drawTabs();
  tab.element.scrollIntoView({ block: "nearest", inline: "nearest" });
  $("url").blur();
  drawBar();
  place(tab.live && focusPage);
  if (!tab.live) focusAddress();
}

/** Goes there and shows the tab, or the new one that took over. */
function open(tab, url, guessed) {
  go(tab, url, guessed);
  if (tab.tor || !isOnion(url)) select(tab);
}

function goFiles() {
  if (!web) return;
  closePanels();
  if (document.body.dataset.screen === "room" || (busy && !inBrowser())) return;
  show("room");
  draw();
}

/** Back to the tab that was open last, or a fresh one. */
function goBrowser() {
  if (!web || inBrowser()) return;
  const tab = web.tabs.find((t) => t.id === web.last) ?? web.tabs.at(-1);
  if (tab) select(tab);
  else newTab();
}

function closeTab(tab, bySite = false, stay = true) {
  const at = web.tabs.indexOf(tab);
  if (at < 0) return;
  web.tabs.splice(at, 1);
  tab.element.remove();
  if (tab.url && !bySite) web.closed.push({ url: tab.url, title: tab.title, icon: tab.icon, tor: tab.tor, account: tab.account, at });
  if (tab.live && !bySite) invoke("web_close", { id: tab.id }).catch(() => {});
  web.asks = web.asks.filter((a) => a.id !== tab.id);
  if (web.active === tab.id) {
    web.active = null;
    // Back to the page it came from, else its neighbour
    const next = web.tabs.find((t) => t.id === tab.opener) ?? web.tabs[at] ?? web.tabs[at - 1];
    if (next) select(next);
    else if (stay) newTab();
    else goFiles();
  } else drawTabs();
}

function reopen() {
  const old = web.closed.pop();
  if (!old) return;
  const tab = addTab({ title: old.title, icon: old.icon, tor: old.tor, account: old.account }, Math.min(old.at, web.tabs.length));
  go(tab, old.url);
  select(tab);
}

function step(by) {
  const tab = current();
  if (!tab) return goBrowser();
  select(web.tabs[(web.tabs.indexOf(tab) + by + web.tabs.length) % web.tabs.length]);
}

function makeTabElement(tab) {
  const element = part("div", "", "tab");
  element.setAttribute("role", "tab");
  element.tabIndex = 0;
  const [face, title, sound, close] = [part("span", ""), part("span", "", "tab-title"), part("button", "", "tab-button"), part("button", "", "tab-button")];
  close.append(icon("close"));
  close.setAttribute("aria-label", "Close tab");
  element.append(face, title, sound, close);
  element.parts = { face, title, sound };
  close.onclick = (event) => { event.stopPropagation(); closeTab(tab); };
  sound.onclick = (event) => { event.stopPropagation(); quietly(invoke("web_go", { id: tab.id, to: "mute" })); };
  element.onkeydown = (event) => { if (event.target === element && (event.key === "Enter" || event.key === " ")) select(tab); };
  element.onauxclick = (event) => { if (event.button === 1) closeTab(tab); };
  // The middle button would otherwise start scrolling
  element.onmousedown = (event) => { if (event.button === 1) event.preventDefault(); };
  element.onpointerdown = (event) => {
    if (event.button !== 0 || event.target.closest("button")) return;
    select(tab);
    drag(tab, event);
  };
  return element;
}

function drag(tab, start) {
  const { element } = tab;
  const move = (event) => {
    if (!element.classList.contains("held") && Math.abs(event.clientX - start.clientX) < 6) return;
    element.classList.add("held");
    if (!element.hasPointerCapture(event.pointerId)) element.setPointerCapture(event.pointerId);
    const at = web.tabs.indexOf(tab);
    const to = web.tabs.findIndex((other) => {
      const box = other.element.getBoundingClientRect();
      return other !== tab && event.clientX > box.left && event.clientX < box.right;
    });
    if (to < 0) return;
    const box = web.tabs[to].element.getBoundingClientRect();
    const past = to > at ? event.clientX > box.left + box.width / 2 : event.clientX < box.left + box.width / 2;
    if (!past) return;
    web.tabs.splice(at, 1);
    web.tabs.splice(to, 0, tab);
    drawTabs();
  };
  const end = () => {
    element.classList.remove("held");
    element.removeEventListener("pointermove", move);
    removeEventListener("pointerup", end);
    removeEventListener("pointercancel", end);
  };
  element.addEventListener("pointermove", move);
  addEventListener("pointerup", end);
  addEventListener("pointercancel", end);
}

function nameOf(tab) {
  return tab.title || (pretty(tab.url || tab.going || "") || (tab.tor ? "New Tor tab" : "New tab"));
}

function drawTab(tab) {
  const { face, title, sound } = tab.element.parts;
  const plain = tab.tor ? "onion" : tab.live ? "globe" : "star";
  const look = tab.loading ? "loading" : tab.icon ?? plain;
  if (face.dataset.look !== look) {
    face.dataset.look = look;
    face.className = tab.loading ? "spinner" : "tab-icon";
    if (tab.loading) face.replaceChildren();
    else face.replaceChildren(tab.icon ? picture16(tab.icon) : icon(plain));
  }
  title.textContent = nameOf(tab);
  tab.element.classList.toggle("tor", Boolean(tab.tor));
  const account = tab.tor ? null : accountOf(tab.account);
  tab.element.classList.toggle("owned", Boolean(account));
  tab.element.style.setProperty("--account", account?.color ?? "");
  tab.element.title = `${tab.title && tab.url ? `${tab.title}\n${pretty(tab.url)}` : nameOf(tab)}${tab.tor ? "\nTor tab" : account ? `\nAccount: ${account.name}` : ""}`;
  tab.element.setAttribute("aria-selected", tab.id === web.active);
  const audio = tab.muted ? "muted" : tab.sound ? "sound" : "";
  sound.hidden = !audio;
  if (audio && sound.dataset.look !== audio) {
    sound.dataset.look = audio;
    sound.replaceChildren(icon(audio));
    sound.setAttribute("aria-label", tab.muted ? "Turn sound on" : "Mute tab");
  }
}

function picture16(source) {
  const image = document.createElement("img");
  image.className = "tab-icon";
  image.alt = "";
  image.src = source;
  return image;
}

function drawTabs() {
  if (!web) return;
  const elements = web.tabs.map((t) => t.element);
  if (elements.some((e, i) => $("tabs").children[i] !== e)) $("tabs").replaceChildren(...elements);
  for (const tab of web.tabs) drawTab(tab);
  const open = web.tabs.filter((t) => t.live).length;
  $("tab-count").textContent = open || "";
  $("tab-count").title = open === 1 ? "1 open page" : `${open} open pages`;
}

// ---------- Toolbar ----------

const siteFor = (tab) => tab?.url && web.data.sites.find((s) => s.url === tab.url && (tab.tor || (s.account ?? 0) === (tab.account ?? 0)));

function drawBar() {
  const tab = current();
  if (!tab) return;
  if (document.activeElement !== $("url")) $("url").value = tab.typing ?? pretty(tab.url);
  $("web-back").disabled = !tab.live || !tab.back;
  $("web-forward").disabled = !tab.live || !tab.forward;
  $("web-reload").disabled = !tab.live || connecting(tab);
  const reload = tab.loading ? "close" : "reload";
  if ($("web-reload").dataset.look !== reload) {
    $("web-reload").dataset.look = reload;
    tool("web-reload", reload);
    $("web-reload").title = tab.loading ? "Stop" : "Reload (F5)";
    $("web-reload").setAttribute("aria-label", $("web-reload").title);
  }
  $("shell").classList.toggle("tor", Boolean(tab.tor));
  const onion = isOnion(tab.url);
  const bad = tab.url.startsWith("http:") && !onion && !/^http:\/\/(localhost|127\.0\.0\.1)[:/]/.test(tab.url);
  const look = !tab.url ? "search" : onion ? "onion" : bad ? "open" : tab.url.startsWith("https:") ? "lock" : "globe";
  $("safety").className = bad ? "bad" : "";
  $("safety").replaceChildren(icon(look), ...(bad ? ["Not secure"] : tab.tor ? ["Tor"] : []));
  $("safety").title = bad ? "Others on the network can read and change this page." : onion ? "An onion site. Tor encrypts the whole way there." : look === "lock" ? "The connection is encrypted." : "";
  $("star").hidden = !/^https?:/.test(tab.url);
  $("star").classList.toggle("on", Boolean(siteFor(tab)));
  drawAccount();
  $("save-button").disabled = !canSave(tab);
  $("shield-button").classList.toggle("on", tab.live && tab.covered);
  $("shield-count").textContent = tab.live && tab.covered && tab.blocked ? tab.blocked : "";
  $("loading").hidden = !tab.loading;
}

function focusAddress() {
  $("url").focus();
  $("url").select();
}

$("url").addEventListener("focus", () => {
  const tab = current();
  if (tab && tab.typing == null && $("url").value === pretty(tab.url)) $("url").value = tab.url === "about:blank" ? "" : tab.url;
  // After the click that brought the focus, which would undo the selection
  setTimeout(() => { if (document.activeElement === $("url")) $("url").select(); });
});
$("url").addEventListener("blur", () => setTimeout(() => {
  if (document.activeElement === $("url")) return;
  $("suggest").hidden = true;
  $("url").setAttribute("aria-expanded", "false");
  if (web) { drawBar(); place(); }
}));

function suggest() {
  const tor = Boolean(current()?.tor);
  const engine = engineFor(tor);
  const text = $("url").value.trim();
  const words = text.toLowerCase().split(/\s+/);
  const fits = (...parts) => words.every((w) => parts.some((p) => p?.toLowerCase().includes(w)));
  const found = [];
  const add = (choice) => { if (found.length < 8 && !found.some((c) => c.url === choice.url)) found.push(choice); };
  if (text) {
    const typed = toAddress(text, tor);
    add(typed.search
      ? { icon: "search", text, hint: `Search with ${engine.name}`, url: typed.url }
      : { icon: "globe", text: pretty(typed.url), hint: "Go to site", url: typed.url, guessed: typed.guessed });
    if (!typed.search) add({ icon: "search", text, hint: `Search with ${engine.name}`, url: searchFor(text, tor) });
    for (const t of web.tabs) if (t.id !== web.active && t.url && fits(t.title, pretty(t.url))) add({ picture: t.icon, icon: "globe", text: nameOf(t), hint: "Switch to tab", url: `tab:${t.id}`, tab: t });
  }
  for (const s of web.data.sites) if (!text || fits(s.name, pretty(s.url))) add({ picture: s.icon, icon: "star", text: s.name, hint: pretty(s.url), url: s.url, account: s.account });
  if (text) for (const [url, title] of [...web.visited].reverse()) if (!web.tabs.some((t) => t.url === url) && fits(title, pretty(url))) add({ icon: "globe", text: title || pretty(url), hint: pretty(url), url });
  web.choices = found;
  web.chosen = text ? 0 : -1;
  drawSuggest();
}

function drawSuggest() {
  const box = $("address").getBoundingClientRect();
  const list = $("suggest");
  list.replaceChildren(...web.choices.map((choice, i) => {
    const row = part("button", "", "item");
    row.tabIndex = -1;
    row.id = `choice${i}`;
    row.setAttribute("role", "option");
    row.setAttribute("aria-selected", i === web.chosen);
    row.append(choice.picture ? picture16(choice.picture) : icon(choice.icon), part("span", choice.text), part("span", choice.hint, "hint"));
    // Before the address loses the focus and closes the list
    row.onmousedown = (event) => { event.preventDefault(); choose(choice, event.ctrlKey || event.button === 1); };
    return row;
  }));
  if (web.chosen >= 0) $("url").setAttribute("aria-activedescendant", `choice${web.chosen}`);
  else $("url").removeAttribute("aria-activedescendant");
  list.hidden = !web.choices.length;
  $("url").setAttribute("aria-expanded", String(!list.hidden));
  Object.assign(list.style, { left: `${box.left}px`, width: `${box.width}px`, top: `${box.bottom + 6}px` });
  place();
}

function choose(choice, inNew = false) {
  $("suggest").hidden = true;
  if (choice.tab) {
    const empty = current();
    select(choice.tab);
    if (empty && !empty.live) closeTab(empty);
    return;
  }
  const tab = current();
  if (inNew) return newTab(choice.url, { tor: tab?.tor, account: choice.account });
  if (choice.account && !tab.live && !tab.tor) setAccount(tab, choice.account);
  open(tab, choice.url, choice.guessed);
}

$("url").addEventListener("input", suggest);
$("url").addEventListener("click", () => { if ($("suggest").hidden && !current()?.url) suggest(); });
$("url").addEventListener("keydown", (event) => {
  if ((event.key === "ArrowDown" || event.key === "ArrowUp") && !event.altKey) {
    event.preventDefault();
    if ($("suggest").hidden) return suggest();
    const count = web.choices.length;
    web.chosen = (web.chosen + (event.key === "ArrowDown" ? 1 : count - 1) + (web.chosen < 0 && event.key === "ArrowUp" ? 1 : 0)) % count;
    const choice = web.choices[web.chosen];
    if (!choice.tab && choice.icon !== "search") $("url").value = pretty(choice.url);
    drawSuggest();
  } else if (event.key === "Escape") {
    if (!$("suggest").hidden) {
      $("suggest").hidden = true;
      place();
    } else {
      const tab = current();
      tab.typing = null;
      $("url").value = pretty(tab.url);
      if (tab.live) { $("url").blur(); place(true); }
    }
  } else if (event.key === "Enter") {
    event.preventDefault();
    const text = $("url").value.trim();
    if (!text) return;
    const moved = !$("suggest").hidden && web.chosen > 0 ? web.choices[web.chosen] : null;
    choose(moved ?? toAddress(text, current().tor), event.altKey);
  }
});
$("address").addEventListener("submit", (event) => event.preventDefault());

$("files-tab").onclick = goFiles;
$("browser-tab").onclick = goBrowser;
$("side-quit").onclick = () => $("quit").click();
$("new-tab").onclick = () => newTab();
$("new-tor-tab").onclick = () => newTab("", { tor: true });
$("shell-hide").onclick = () => $("hide").click();
$("web-back").onclick = () => quietly(invoke("web_go", { id: web.active, to: "back" }));
$("web-forward").onclick = () => quietly(invoke("web_go", { id: web.active, to: "forward" }));
$("web-reload").onclick = () => {
  const tab = current();
  quietly(invoke("web_go", { id: tab.id, to: tab.loading ? "stop" : "reload" }));
};
$("star").onclick = star;

// ---------- Panels ----------

function closePanels() {
  $("panel").hidden = true;
  $("suggest").hidden = true;
  for (const element of document.querySelectorAll("#bar [aria-expanded=true]")) element.setAttribute("aria-expanded", "false");
  if (web) {
    web.panel = null;
    place();
  }
}

/** Opens a panel below a button. The same button closes it again. */
function openPanel(name, anchor, ...content) {
  const again = web.panel?.name === name;
  if (!again) closePanels();
  web.panel = { name, anchor };
  $("panel").replaceChildren(...content);
  $("panel").hidden = false;
  if (anchor.id !== "url") anchor.setAttribute("aria-expanded", "true");
  placePanel();
  place();
  if (!again) $("panel").querySelector("input, button, select")?.focus();
}

function placePanel() {
  if (!web?.panel) return;
  const box = web.panel.anchor.getBoundingClientRect();
  const width = $("panel").offsetWidth;
  const left = Math.max(8, Math.min(innerWidth - width - 8, box.right - width));
  Object.assign($("panel").style, { left: `${left}px`, top: `${box.bottom + 8}px` });
}

function toggle(name, open) {
  if (web.panel?.name === name) closePanels();
  else open();
}

document.addEventListener("pointerdown", (event) => {
  if (web?.panel && !event.target.closest("#panel") && !web.panel.anchor.contains(event.target)) closePanels();
});
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && web?.panel) {
    const { anchor } = web.panel;
    closePanels();
    anchor.focus();
  }
});

function item(name, text, hint, action) {
  const element = part("button", "", "item");
  element.append(icon(name), part("span", text), part("span", hint, "hint"));
  element.onclick = () => { closePanels(); action(); };
  return element;
}

function toggleField(text, detail, on, change) {
  const label = part("label", "", "field");
  const words = part("span", text);
  if (detail) words.append(part("small", detail));
  const input = document.createElement("input");
  input.type = "checkbox";
  input.className = "switch";
  input.setAttribute("role", "switch");
  input.checked = on;
  input.onchange = () => change(input.checked);
  label.append(words, input);
  return label;
}

$("menu-button").onclick = () => toggle("menu", () => {
  const live = current()?.live;
  openPanel("menu", $("menu-button"),
    item("plus", "New tab", "Ctrl+T", () => newTab()),
    item("onion", "New Tor tab", "Ctrl+Shift+N", () => newTab("", { tor: true })),
    item("person", "Accounts", "Ctrl+Shift+M", showAccounts),
    ...(web.tabs.some((t) => t.tor) ? [item("again", "New Tor identity", "", newIdentity)] : []),
    ...(web.closed.length ? [item("again", "Reopen closed tab", "Ctrl+Shift+T", reopen)] : []),
    item("download", "Downloads", "Ctrl+J", () => showDownloads()),
    document.createElement("hr"),
    ...(live ? [
      item("print", "Print", "Ctrl+P", () => quietly(invoke("web_go", { id: web.active, to: "print" }))),
      item("tools", "Developer tools", "F12", () => quietly(invoke("web_go", { id: web.active, to: "tools" }))),
    ] : []),
    item("full", "Full screen", "F11", () => invoke("web_fullscreen")),
    item("gear", "Browser settings", "", showSettings),
    document.createElement("hr"),
    item("broom", "Close all tabs and forget everything", "", clearAll),
    item("lock", "Lock the vault", "", () => $("lock").click()),
    item("power", "Quit completely", "", () => $("quit").click()));
});

function showSettings() {
  const change = (key) => (on) => {
    web.data[key] = on;
    save();
    quietly(invoke("web_settings", { settings: settings() }));
  };
  const lists = part("div", "", "field");
  const words = part("span", "Blocklists");
  const when = part("small", "Checking…");
  words.append(when);
  const update = part("button", "Update");
  const date = async () => {
    const time = await invoke("shield_updated");
    when.textContent = time ? `Updated ${new Date(time).toLocaleDateString(undefined, { dateStyle: "medium" })}` : "The copies that came with the app";
  };
  update.onclick = async () => {
    update.disabled = true;
    when.textContent = "Updating…";
    try { await invoke("shield_update"); await date(); } catch (error) { when.textContent = String(error); }
    update.disabled = false;
    place();
  };
  lists.append(words, update);
  openPanel("settings", $("menu-button"), part("h2", "Browser settings"),
    engineField("Search with", "", false),
    engineField("Search in Tor tabs with", "Google and some others often refuse Tor visitors.", true),
    ...ownEngines(),
    toggleField("Block ads and trackers", "", web.data.shield, change("shield")),
    toggleField("Warn about dangerous sites", "Uses Microsoft SmartScreen, which may send addresses to Microsoft.", web.data.reputation, change("reputation")),
    toggleField("Faster big downloads", "Fetches a file in several pieces at once. Programs stay with the browser while the warning above is on.", web.data.fast, change("fast")),
    lists, ...rememberedList());
  quietly(date());
}

function engineField(text, detail, tor) {
  const label = part("label", "", "field");
  const words = part("span", text);
  if (detail) words.append(part("small", detail));
  const select = document.createElement("select");
  select.append(...enginesFor(tor).map(({ key, name }) => {
    const option = part("option", name);
    option.value = key;
    return option;
  }));
  select.value = engineFor(tor).key;
  select.onchange = () => { web.data[tor ? "torEngine" : "engine"] = select.value; save(); };
  label.append(words, select);
  return label;
}

function ownEngines() {
  const lines = web.data.engines.map((own) => {
    const line = part("div", "", "field");
    const words = part("span", own.name);
    words.append(part("small", hostOf(own.url)));
    line.append(words, button("Remove", `Remove ${own.name}`, () => {
      web.data.engines = web.data.engines.filter((e) => e !== own);
      for (const key of ["engine", "torEngine"]) if (web.data[key] === own.url) web.data[key] = "duckduckgo";
      save();
      showSettings();
    }));
    return line;
  });
  const add = part("button", "", "item");
  add.append(icon("plus"), part("span", "Add a search engine"));
  add.onclick = addEngine;
  return [...lines, add];
}

function addEngine() {
  const form = document.createElement("form");
  form.style.margin = "0";
  form.style.gap = "0";
  const field = (text, hint) => {
    const label = part("label", text, "stack");
    const input = document.createElement("input");
    input.required = true;
    input.spellcheck = false;
    input.placeholder = hint;
    label.append(input);
    return [label, input];
  };
  const [nameLabel, name] = field("Name", "Ecosia");
  name.maxLength = 30;
  const [urlLabel, url] = field("Address", "https://www.ecosia.org/search?q=test");
  const problem = part("p", "");
  problem.setAttribute("role", "alert");
  problem.style.color = "var(--red)";
  const buttons = part("div", "", "row");
  const cancel = part("button", "Cancel");
  cancel.type = "button";
  cancel.onclick = showSettings;
  buttons.append(cancel, part("button", "Add and use", "main"));
  form.append(nameLabel, urlLabel, problem, buttons);
  form.onsubmit = (event) => {
    event.preventDefault();
    try {
      const engine = { name: name.value.trim(), url: searchAddress(url.value) };
      if (!engine.name) throw "Give it a name.";
      if (allEngines().some((e) => e.url === engine.url)) throw "This one is already in the list.";
      if (allEngines().some((e) => e.name.toLowerCase() === engine.name.toLowerCase())) throw "This name is already taken.";
      web.data.engines.push(engine);
      const tor = isOnion(engine.url);
      web.data[tor ? "torEngine" : "engine"] = engine.url;
      save();
      showSettings();
      toast(`${tor ? "Tor tabs" : "Normal tabs"} now search with ${engine.name}`);
    } catch (why) {
      problem.textContent = String(why);
      place();
    }
  };
  openPanel("settings", $("menu-button"), part("h2", "Add a search engine"),
    part("p", "Open the site, search for the word test, then copy the address of the results page and paste it here."), form);
  name.focus();
}

function rememberedList() {
  const kept = [{ id: 0, remember: web.data.remember }, ...web.data.accounts.filter((a) => !a.all)]
    .flatMap((a) => [...a.remember].sort().map((root) => [root, a]));
  if (!kept.length) return [part("p", "To stay logged in on a site, open it and click the shield.")];
  return [part("h2", "Staying logged in"), ...kept.map(([root, account]) => {
    const line = part("div", "", "field");
    const words = part("span", root);
    if (account.id) words.append(part("small", account.name));
    line.append(words, button("Forget", `Forget the login for ${root}${account.id ? ` in ${account.name}` : ""}`, () => {
      setRemember(root, false, account.id);
      showSettings();
    }));
    return line;
  })];
}

$("shield-button").onclick = () => toggle("shield", showShield);
function showShield() {
  const tab = current();
  const host = hostOf(tab.url);
  if (!tab.live || !host) {
    return openPanel("shield", $("shield-button"), part("h2", "Shield"), part("p", web.data.shield ? "Ads and trackers are blocked on every site." : "The shield is off. Turn it on in the browser settings."));
  }
  const count = part("div", String(tab.blocked), "big");
  count.append(part("small", tab.blocked === 1 ? "ad or tracker blocked on this page" : "ads and trackers blocked on this page"));
  const list = part("ul", "", "hosts");
  list.append(...tab.hosts.map(([name, n]) => {
    const line = document.createElement("li");
    line.append(part("span", name), part("span", String(n)));
    return line;
  }));
  const off = web.data.off.includes(host);
  openPanel("shield", $("shield-button"), part("h2", host),
    toggleField("Shield for this site", off ? "Off. Ads and trackers can load." : "Turn off if the site looks broken.", web.data.shield && !off, (on) => {
      web.data.off = web.data.off.filter((h) => h !== host);
      if (!on) web.data.off.push(host);
      if (on) web.data.shield = true;
      save();
      quietly(invoke("web_settings", { settings: settings() }).then(() => invoke("web_go", { id: tab.id, to: "reload" })));
      closePanels();
    }),
    ...(tab.tor ? [part("p", "Tor tabs keep no logins.")] : [rememberField(tab.root, tab.account ?? 0)]),
    ...(web.data.shield && !off ? [count, list] : []));
}

function setRemember(root, on, account = 0) {
  const owner = accountOf(account) ?? web.data;
  owner.remember = owner.remember.filter((r) => r !== root);
  if (on) owner.remember.push(root);
  saveAccounts();
}

function rememberField(root, id) {
  const account = accountOf(id);
  if (account?.all) return part("p", `${account.name} stays logged in on every site, encrypted in the vault.`);
  const where = account ? ` in the account ${account.name}` : "";
  return toggleField("Stay logged in here", `Keeps the login for ${root}${where}, encrypted in the vault.`, (account ?? web.data).remember.includes(root), (on) => setRemember(root, on, id));
}

function clearAll() {
  quietly(invoke("web_clear"));
}

// ---------- Accounts ----------

// Bright enough on dark, and none close to the purple of Tor tabs
const COLORS = ["#6cb2ff", "#5fd38d", "#ff9d5c", "#ff8fb3", "#4fd6d2", "#e8dc5b"];
const MAIN = { id: 0, name: "Main", color: "#ecbb55" };
const accountOf = (id) => web.data.accounts.find((a) => a.id === id);
const keepsLogins = () => web.data.remember.length || web.data.accounts.some((a) => a.all || a.remember.length);

function saveAccounts() {
  save();
  return quietly(invoke("web_settings", { settings: settings() }));
}

function badge(account) {
  const circle = part("span", [...account.name][0].toUpperCase(), "badge");
  circle.style.setProperty("--account", account.color);
  return circle;
}

function setAccount(tab, id) {
  tab.account = web.account = id;
}

/** The button shows whose tab this is. */
function drawAccount() {
  const tab = current();
  const account = accountOf(tab.account) ?? MAIN;
  const button = $("account-button");
  const words = tab.tor ? "Accounts. Tor tabs have none." : `Account: ${account.name}`;
  const look = tab.tor ? "tor" : account.name + account.color;
  if (button.dataset.look === look) return;
  button.dataset.look = look;
  button.title = `${words} (Ctrl+Shift+M)`;
  button.setAttribute("aria-label", button.title);
  button.replaceChildren(tab.tor || !account.id ? icon("person") : badge(account));
}

/** An empty tab changes hands. A page stays with its account, so that gets a new tab. */
function useAccount(id) {
  const tab = current();
  closePanels();
  if (!tab || tab.live || tab.tor) return newTab("", { account: id });
  setAccount(tab, id);
  select(tab);
}

$("account-button").onclick = () => toggle("accounts", showAccounts);
function showAccounts() {
  const tab = current();
  const page = tab && !tab.tor && /^https?:/.test(tab.url) ? tab.url : null;
  const rows = [MAIN, ...web.data.accounts].map((account) => {
    const mine = tab && !tab.tor && (tab.account ?? 0) === account.id;
    const line = part("div", "", "account");
    const use = part("button", "", "item");
    if (mine) use.setAttribute("aria-current", "true");
    use.title = `New tab as ${account.name}`;
    use.append(badge(account), part("span", account.name), part("span", mine ? "This tab" : "", "hint"));
    use.onclick = () => useAccount(account.id);
    line.append(use);
    if (page && !mine) {
      const here = button("This page", `Open this page as ${account.name}`, () => { closePanels(); newTab(page, { account: account.id }); });
      line.append(here);
    }
    if (account.id) {
      const edit = part("button", "", "tool");
      edit.append(icon("pencil"));
      edit.title = `Change ${account.name}`;
      edit.setAttribute("aria-label", edit.title);
      edit.onclick = () => editAccount(account);
      line.append(edit);
    }
    return line;
  });
  const add = part("button", "", "item");
  add.id = "add-account";
  add.append(icon("plus"), part("span", "Add account"));
  add.onclick = () => editAccount(null);
  openPanel("accounts", $("account-button"), part("h2", "Accounts"),
    part("p", "Each account has its own logins, so one site can be open as two people."), ...rows, document.createElement("hr"), add);
}

function editAccount(known) {
  const form = document.createElement("form");
  form.style.margin = "0";
  form.style.gap = "0";
  const label = part("label", "Name", "stack");
  const name = document.createElement("input");
  Object.assign(name, { value: known?.name ?? "", placeholder: "Work", required: true, maxLength: 24, spellcheck: false });
  label.append(name);
  let all = known?.all ?? true;
  const keep = toggleField("Stay logged in", "Keeps every login of this account, encrypted in the vault. Off: only for sites you choose with the shield.", all, (on) => { all = on; });
  const problem = part("p", "");
  problem.setAttribute("role", "alert");
  problem.style.color = "var(--red)";
  const buttons = part("div", "", "row");
  if (known) {
    const remove = part("button", "Remove");
    remove.type = "button";
    remove.onclick = () => {
      if (remove.dataset.sure) return removeAccount(known);
      remove.dataset.sure = "yes";
      remove.textContent = "Really remove";
      problem.textContent = `This closes the tabs of ${known.name} and deletes its logins for good.`;
      place();
    };
    buttons.append(remove);
  }
  buttons.append(part("button", known ? "Save" : "Add and open", "main"));
  form.append(label, keep, problem, buttons);
  form.onsubmit = async (event) => {
    event.preventDefault();
    const text = name.value.trim();
    const taken = [MAIN, ...web.data.accounts].some((a) => a !== known && a.name.toLowerCase() === text.toLowerCase());
    if (!text || taken) {
      problem.textContent = text ? "This name is already taken." : "Give it a name.";
      return place();
    }
    if (known) {
      Object.assign(known, { name: text, all });
      saveAccounts();
      drawTabs();
      drawBar();
      return showAccounts();
    }
    // Numbers are never used twice, so a new account cannot find old logins
    const id = web.data.nextAccount++;
    const used = web.data.accounts.map((a) => a.color);
    const color = COLORS.find((c) => !used.includes(c)) ?? COLORS[id % COLORS.length];
    web.data.accounts.push({ id, name: text, color, all, remember: [] });
    const mine = web;
    await saveAccounts();
    if (web === mine) useAccount(id);
  };
  openPanel("accounts", $("account-button"), part("h2", known ? "Change account" : "Add account"), form);
  name.focus();
}

function removeAccount(account) {
  const { id, name } = account;
  web.data.accounts = web.data.accounts.filter((a) => a !== account);
  for (const site of web.data.sites) if (site.account === id) delete site.account;
  web.closed = web.closed.filter((t) => t.account !== id);
  web.account = 0;
  const gone = web.tabs.filter((t) => !t.tor && t.account === id);
  // The one on screen goes last, so that no other tab of this account opens up
  for (const tab of gone.sort((a, b) => (a === current()) - (b === current()))) closeTab(tab);
  web.closed = web.closed.filter((t) => t.account !== id);
  closePanels();
  saveAccounts();
  drawTabs();
  drawBar();
  drawSites();
  toast(`${name} and its logins are removed`);
}

// ---------- Saving pages ----------

const canSave = (tab) => Boolean(tab?.live && !connecting(tab) && /^https?:/.test(tab.url));

function savePage(what) {
  const tab = current();
  if (!canSave(tab) || web.saving) return;
  const day = new Date();
  const date = [day.getFullYear(), day.getMonth() + 1, day.getDate()].map((n) => String(n).padStart(2, "0")).join("-");
  // Long titles are cut short, but the date must stay
  const title = `${[...(tab.title || hostOf(tab.url)).replace(/\.pdf$/i, "")].slice(0, 90).join("")} ${date}`;
  web.saving = toast(what === "page" ? "Saving the page…" : "Taking a picture…", { stay: 0 });
  const mine = web.saving;
  setTimeout(() => { if (web?.saving === mine) heardKept({ why: "Saving took too long. Try again." }); }, 60_000);
  invoke("web_keep", { id: tab.id, what, title }).catch((why) => heardKept({ why: String(why) }));
}

function heardKept({ file, name, why, cut }) {
  web.saving?.();
  web.saving = null;
  if (why) return toast(why, { bad: true });
  toast(cut ? `${name} is in the vault. The page is very long, so the picture stops before the end.` : `${name} is in the vault`,
    { action: "Open", run: () => openDownload({ file }) });
  refresh().catch(() => {});
}

$("save-button").onclick = () => toggle("save", () => openPanel("save", $("save-button"), part("h2", "Save in the vault"),
  item("save", "Page, as a PDF", "Ctrl+S", () => savePage("page")),
  item("full", "Picture of the whole page", "Ctrl+Shift+S", () => savePage("picture")),
  item("screen", "Picture of what you see", "", () => savePage("screen")),
  part("p", "Encrypted, and readable without internet. You find it under Files, in Saved pages.")));

// ---------- Daily sites ----------

function star() {
  const tab = current();
  if (!/^https?:/.test(tab?.url ?? "")) return;
  let known = siteFor(tab);
  const isNew = !known;
  if (isNew) {
    known = { name: tab.title || hostOf(tab.url), url: tab.url, icon: tab.icon, ...(tab.tor ? { tor: true } : tab.account && { account: tab.account }) };
    web.data.sites.push(known);
    save();
    drawBar();
  }
  editSite(known, $("star"), isNew ? "Added to daily sites" : "Daily site");
}

function editSite(known, anchor, heading) {
  const form = document.createElement("form");
  form.style.margin = "0";
  form.style.gap = "0";
  const field = (name, value) => {
    const label = part("label", name, "stack");
    const input = document.createElement("input");
    input.value = value;
    input.required = true;
    input.spellcheck = false;
    label.append(input);
    return [label, input];
  };
  const [nameLabel, name] = field("Name", known?.name ?? "");
  const [urlLabel, url] = field("Address", known ? pretty(known.url) : "");
  const buttons = part("div", "", "row");
  if (known) {
    const remove = part("button", "Remove");
    remove.type = "button";
    remove.onclick = () => {
      web.data.sites = web.data.sites.filter((s) => s !== known);
      done();
    };
    buttons.append(remove);
  }
  buttons.append(part("button", "Save", "main"));
  form.append(nameLabel, urlLabel, buttons);
  const done = () => {
    save();
    closePanels();
    drawSites();
    drawBar();
  };
  form.onsubmit = (event) => {
    event.preventDefault();
    let address = known && url.value === pretty(known.url) ? known.url : null;
    if (!address) {
      const typed = toAddress(url.value);
      if (typed.search) {
        url.setCustomValidity("Type a web address, such as example.com");
        url.reportValidity();
        return;
      }
      address = typed.url;
    }
    if (known) {
      if (hostOf(known.url) !== hostOf(address)) known.icon = null;
      Object.assign(known, { name: name.value.trim(), url: address });
    } else web.data.sites.push({ name: name.value.trim(), url: address, icon: null });
    done();
  };
  url.oninput = () => url.setCustomValidity("");
  openPanel("site", anchor, part("h2", heading), form);
}

function drawSites() {
  if (!web) return;
  const tiles = web.data.sites.map((s) => {
    const tile = part("div", "", "site");
    const button = part("button", "");
    const face = part("span", s.icon ? "" : (s.name || hostOf(s.url)).slice(0, 1).toUpperCase(), "face");
    if (s.icon) face.append(picture16(s.icon));
    button.append(face, part("b", s.name));
    const account = accountOf(s.account);
    if (account) face.append(badge(account));
    button.title = pretty(s.url) + (s.tor ? "\nOpens in a Tor tab" : account ? `\nOpens as ${account.name}` : "");
    button.onclick = (event) => {
      const tab = current();
      const tor = tab.tor || s.tor;
      if (event.ctrlKey) return newTab(s.url, { behind: true, tor, account: s.account });
      // Saved from a Tor tab, so it never opens over the normal connection
      tab.tor = tor;
      if (account && !tor) setAccount(tab, account.id);
      open(tab, s.url);
    };
    button.onauxclick = (event) => { if (event.button === 1) newTab(s.url, { behind: true, tor: current()?.tor || s.tor, account: s.account }); };
    const edit = part("button", "", "tool edit");
    edit.append(icon("pencil"));
    edit.setAttribute("aria-label", `Change ${s.name}`);
    edit.onclick = () => editSite(s, edit, "Daily site");
    tile.append(button, edit);
    return tile;
  });
  const add = part("button", "");
  add.id = "add-site";
  const face = part("span", "", "face");
  face.append(icon("plus"));
  add.append(face, part("b", "Add site"));
  add.onclick = () => editSite(null, add, "Add a daily site");
  $("sites").replaceChildren(...tiles, add);
  $("home-heading").textContent = current()?.tor ? "New Tor tab" : HEADING;
  $("home-note").textContent = current()?.tor ? TOR_NOTE : web.blocked
    ? `${web.blocked.toLocaleString()} ads and trackers blocked since you unlocked. Everything here is forgotten when the vault locks, except your daily sites and the logins you chose to keep.`
    : "Tabs, history and logins are forgotten when the vault locks. To stay logged in on a site, click the shield there, or use an account that stays logged in. Logins and your daily sites are kept encrypted in the vault.";
}

// ---------- Tor ----------

const HEADING = $("home-heading").textContent;
const TOR_NOTE = "This tab goes through Tor. Websites do not see where you connect from, and your internet provider does not see which sites you visit, only that you use Tor. Addresses ending in .onion open here too. Pages load slower, and logging in still tells that site who you are. If being recognised could put you in danger, use the official Tor Browser: it hides more.";

/** Shown in place of the page until Tor is connected. */
function drawTor() {
  const tab = current();
  $("web").replaceChildren();
  if (!connecting(tab)) return;
  const bar = document.createElement("progress");
  bar.setAttribute("aria-label", "Connecting to Tor");
  Object.assign(bar, { max: 100, value: web.tor.percent });
  const box = part("div", "", "connecting");
  box.append(icon("onion"), part("h2", "Connecting to Tor"), bar,
    part("p", web.tor.slow ? "This is taking long. Some networks block Tor. It keeps trying." : "This takes about ten seconds the first time."));
  $("web").append(box);
}

function heardTor({ state, percent, why }) {
  const before = web.tor.state;
  if (state === "connecting") {
    if (before !== "connecting") {
      const mine = web.tor = { state, percent: 0 };
      setTimeout(() => {
        if (web?.tor !== mine || mine.state !== "connecting") return;
        mine.slow = true;
        drawTor();
      }, 45_000);
    }
    web.tor.percent = percent;
  } else if (state === "ready") web.tor.state = state;
  else {
    web.tor = { state: "off", percent: 0 };
    for (const t of web.tabs.filter((t) => t.tor)) {
      if (state === "failed") Object.assign(t, { live: false, loading: false, back: false, forward: false });
      else {
        t.live = false;
        t.url = "";
        closeTab(t, false, false);
      }
    }
    if (state === "failed") {
      if (current()?.tor) show("home");
      toast(`${why} Tor tabs are paused, and nothing went around Tor.`, { bad: true, ...(current()?.tor && { action: "Connect again", run: () => current() && select(current()) }) });
    } else {
      web.closed = web.closed.filter((t) => !t.tor);
      newTab("", { tor: true });
      toast("Tor starts over. Sites see you as someone new.");
    }
    drawSites();
    drawTabs();
    drawBar();
  }
  drawTor();
  place();
}

function newIdentity() {
  quietly(invoke("web_forget_tor"));
}

// ---------- Downloads ----------

$("downloads-button").onclick = () => toggle("downloads", showDownloads);
function showDownloads() {
  if (!web.downloads.length) {
    return openPanel("downloads", $("downloads-button"), part("h2", "Downloads"), part("p", "Files you download go straight into the vault, in the Downloads folder."));
  }
  openPanel("downloads", $("downloads-button"), part("h2", "Downloads"), ...web.downloads.slice(0, 12).map((d) => {
    const box = part("div", "", "download");
    const line = part("div", "");
    const words = part("span", downloadWords(d));
    const open = ["going", "waiting", "paused", "checking"].includes(d.state);
    line.append(words);
    if (open) {
      const buttons = part("span", "", "buttons");
      const pause = d.state !== "paused";
      const word = pause ? "Pause" : "Resume";
      if (d.state !== "checking") buttons.append(button(word, `${word} ${d.name}`, () => quietly(invoke("web_pause_download", { id: d.id, pause }))));
      buttons.append(button("Cancel", `Cancel ${d.name}`, () => quietly(invoke("web_cancel_download", { id: d.id }))));
      line.append(buttons);
    }
    if (d.state === "done") line.append(button("Open", `Open ${d.name}`, () => openDownload(d)));
    box.append(part("b", d.name));
    let bar;
    if (open) {
      bar = document.createElement("progress");
      if (d.total > 0) Object.assign(bar, { max: d.total, value: d.received });
      box.append(bar);
    }
    box.append(line);
    d.shown = { state: d.state, words, bar };
    return box;
  }));
}

function downloadWords(d) {
  const part = d.total > 0 ? `${size(d.received)} of ${size(d.total)}` : size(d.received);
  if (d.state === "waiting") return `${part}, waiting for the connection…`;
  if (d.state === "checking") return d.held ? "Held back by the browser's safety check. It may not know this program." : "Checking that it is safe…";
  if (d.state === "paused") return `${part}, paused${d.why ? `. ${d.why}` : ""}`;
  if (d.state !== "going") return { locking: "Locking into the vault…", done: "In the vault", failed: d.why }[d.state];
  const speed = speedOf(d);
  if (!speed) return part;
  const left = d.total > 0 ? `, ${timeLeft((d.total - d.received) / speed)}` : "";
  return `${part}, ${size(speed)}/s${left}`;
}

/** Bytes per second over the last few seconds. */
function speedOf({ seen = [] }) {
  const [first, last] = [seen[0], seen.at(-1)];
  return seen.length > 1 && last.time - first.time > 400 ? ((last.received - first.received) * 1000) / (last.time - first.time) : 0;
}

function timeLeft(seconds) {
  if (seconds < 60) return `${Math.max(1, Math.round(seconds))} s left`;
  if (seconds < 3600) return `${Math.round(seconds / 60)} min left`;
  return `${Math.floor(seconds / 3600)} h ${Math.round((seconds % 3600) / 60)} min left`;
}

async function openDownload(download) {
  goFiles();
  const file = files.find((f) => f.id === download.file);
  if (!file) return;
  folder = file.folder;
  draw();
  if (file.kind) view(file);
}

function heardDownload({ type, id, ...news }) {
  let download = web.downloads.find((d) => d.id === id);
  if (!download) {
    download = { id, received: 0, total: 0, state: "going" };
    web.downloads.unshift(download);
    toast(`Downloading ${news.name}`, { action: "Show", run: showDownloads });
  }
  const before = download.state;
  Object.assign(download, news);
  if (download.state !== "going" || before !== "going") download.seen = [];
  if (download.state === "checking" && before !== "checking") {
    setTimeout(() => {
      download.held = download.state === "checking";
      if (download.held && web?.panel?.name === "downloads") showDownloads();
    }, 40000);
  }
  if (download.state === "going" && "received" in news) {
    const time = performance.now();
    download.seen = [...(download.seen ?? []), { time, received: news.received }].filter((s) => time - s.time < 4000);
  }
  if (web.panel?.name === "downloads") {
    const { shown } = download;
    // Only the numbers change, so buttons stay put under the mouse
    if (shown?.words.isConnected && shown.state === download.state) {
      shown.words.textContent = downloadWords(download);
      if (shown.bar && download.total > 0) shown.bar.value = download.received;
    } else showDownloads();
  }
  if (news.state === "done") {
    toast(`${download.name} is in the vault`, { action: "Open", run: () => openDownload(download) });
    refresh().catch(() => {});
  }
  if (news.state === "failed") toast(`${download.name}: ${download.why}`, { bad: true });
}

// ---------- Short messages ----------

function toast(text, { bad = false, action, run: act, stay = 6000, more = [] } = {}) {
  const element = part("div", "", bad ? "toast bad" : "toast");
  element.append(part("span", text));
  const close = () => { element.remove(); place(); };
  for (const [name, work] of [...(action ? [[action, act]] : []), ...more]) {
    const choice = part("button", name);
    choice.onclick = () => { close(); work(); };
    element.append(choice);
  }
  $("toasts").append(element);
  while ($("toasts").children.length > 3) $("toasts").firstChild.remove();
  place();
  if (stay) setTimeout(close, stay);
  return close;
}

function nextAsk() {
  const ask = web.asks[0];
  if (!ask || ask.shown) return;
  ask.shown = true;
  const answer = (allow) => () => {
    web.asks = web.asks.filter((a) => a !== ask);
    quietly(invoke("web_answer", { request: ask.request, allow }));
    nextAsk();
  };
  toast(`${ask.origin} wants to ${ask.what}`, { action: "Block", run: answer(false), more: [["Allow", answer(true)]], stay: 0 });
}

// ---------- News from the app ----------

function hear(message) {
  const tab = web.tabs.find((t) => t.id === message.id);
  switch (message.type) {
    case "tab": if (tab) heardTab(tab, message); break;
    case "opened": {
      const at = web.tabs.findIndex((t) => t.id === message.opener) + 1;
      const opened = addTab({ id: message.id, going: message.url, opener: message.opener, live: true, loading: true, tor: message.tor, account: message.account }, at || undefined);
      if (message.behind) drawTabs();
      else select(opened);
      break;
    }
    case "closed": if (tab) closeTab(tab, true); break;
    case "popup": toast(`Pop-up blocked${hostOf(message.url) ? ` from ${hostOf(message.url)}` : ""}`, /^https?:/.test(message.url) ? { action: "Open it", run: () => newTab(message.url, { tor: tab?.tor, account: tab?.account }) } : {}); break;
    case "onion": toast("This link leads to an onion site, which only opens through Tor.", { action: "Open in Tor tab", run: () => newTab(message.url) }); break;
    case "tor": heardTor(message); break;
    case "focus": closePanels(); $("url").blur(); break;
    case "key": act(message.action); break;
    case "video": web.video = message.on; break;
    case "ask": web.asks.push(message); nextAsk(); break;
    case "download": heardDownload(message); break;
    case "kept": heardKept(message); break;
    case "problem": toast(message.why, { bad: true }); break;
    case "gone":
      web.tor = { state: "off", percent: 0 };
      web.saving?.();
      web.saving = null;
      for (const t of web.tabs) Object.assign(t, { live: false, loading: false, back: false, forward: false });
      if (current()) show("home");
      drawTabs();
      drawSites();
      drawBar();
      place();
      toast("The browser stopped working.", { bad: true, action: "Reload tab", run: () => current() && select(current()) });
      break;
    case "cleared":
      web.tabs = [];
      Object.assign(web, { active: null, closed: [], downloads: [], asks: [], blocked: 0, tor: { state: "off", percent: 0 } });
      web.visited.clear();
      web.saving?.();
      web.saving = null;
      drawTabs();
      goFiles();
      toast(keepsLogins() ? "All tabs are closed and forgotten, except the logins you chose to keep." : "All tabs are closed and everything about them is forgotten.");
      break;
  }
}

function heardTab(tab, { type, id, going, failed, unreachable, crashed, back_to, ...news }) {
  if (news.blocked !== undefined && !back_to) web.blocked += Math.max(0, news.blocked - (news.loading ? 0 : tab.blocked));
  if (news.loading) {
    // Only the name of a tab may tell where it is going. The address changes
    // when the page is really there, or a site could pretend to be another.
    tab.going = going;
  }
  if (news.url !== undefined) {
    // A new site brings its own picture and name
    const host = hostOf(news.url);
    if (host !== tab.host) Object.assign(tab, { icon: null, title: "", host });
    // A tab that only started a download has nothing to show
    if (back_to && news.url === "about:blank" && tab.opener) return closeTab(tab);
  }
  Object.assign(tab, news);
  // Pages from Tor tabs are not suggested in normal ones
  if (news.title && !tab.tor && /^https?:/.test(tab.url)) {
    web.visited.delete(tab.url);
    web.visited.set(tab.url, news.title);
    if (web.visited.size > 500) web.visited.delete(web.visited.keys().next().value);
  }
  const known = news.icon && web.data.sites.find((s) => hostOf(s.url) === hostOf(tab.url) && s.icon !== news.icon);
  if (known && news.icon.length < 30_000) {
    known.icon = news.icon;
    save();
  }
  if (unreachable && tab.guessed) {
    tab.guessed = false;
    const plain = tab.url.replace(/^https:/, "http:");
    toast(`${hostOf(tab.url)} did not answer over a secure connection.`, { action: "Try without", run: () => { go(tab, plain); select(tab); } });
  }
  if (crashed) toast("This page crashed.", { bad: true, action: "Reload", run: () => quietly(invoke("web_go", { id: tab.id, to: "reload" })) });
  drawTab(tab);
  if (tab === current()) {
    drawBar();
    if (web.panel?.name === "shield" && news.blocked !== undefined && !news.loading) showShield();
  }
}

// ---------- Keys ----------

function act(name) {
  if (!web) return;
  const tab = current();
  const number = /^tab(\d)$/.exec(name)?.[1];
  if (number) {
    const chosen = number === "9" ? web.tabs.at(-1) : web.tabs[number - 1];
    if (chosen) select(chosen);
    return;
  }
  ({
    new: () => newTab(), tor: () => newTab("", { tor: true }), reopen, close: () => tab && closeTab(tab), next: () => step(1), previous: () => step(-1),
    address: () => (tab ? focusAddressFrom() : newTab()), star: () => tab && star(), save: () => savePage("page"), picture: () => savePage("picture"),
    downloads: () => tab && toggle("downloads", showDownloads), accounts: () => tab && toggle("accounts", showAccounts), clear: clearAll, fullscreen: () => invoke("web_fullscreen"),
    reload: () => tab?.live && $("web-reload").click(), back: () => tab?.back && $("web-back").click(), forward: () => tab?.forward && $("web-forward").click(),
  })[name]?.();
}

function focusAddressFrom() {
  closePanels();
  // The website has the keyboard, so our own page must take it back first
  quietly(invoke("focus_page").then(focusAddress));
}

// The same keys while our own page has the keyboard
document.addEventListener("keydown", (event) => {
  if (!web || $("shell").hidden) {
    // Reloading would drop the page while the vault stays open
    if (event.key === "F5" || (event.ctrlKey && event.key.toLowerCase() === "r")) event.preventDefault();
    return;
  }
  const key = event.key.toLowerCase();
  const plain = !event.ctrlKey && !event.altKey && !event.shiftKey;
  const ctrl = event.ctrlKey && !event.altKey;
  let name = null;
  if (ctrl && !event.shiftKey) name = { t: "new", n: "new", w: "close", f4: "close", tab: "next", pagedown: "next", pageup: "previous", l: "address", e: "address", k: "address", d: "star", s: "save", j: "downloads", r: "reload", f: "none", p: "none", g: "none" }[key] ?? (/^[1-9]$/.test(key) ? `tab${key}` : null);
  if (ctrl && event.shiftKey) name = { t: "reopen", n: "tor", m: "accounts", s: "picture", tab: "previous", delete: "clear", r: "reload" }[key];
  if (event.altKey && !event.ctrlKey) name = { d: "address", arrowleft: "back", arrowright: "forward" }[key];
  if (plain) name = { f5: "reload", f6: "address", f11: "fullscreen", f3: "none", f7: "none" }[key];
  if (!name) return;
  event.preventDefault();
  act(name);
});
