const { Channel } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);
let busy = false;
let files = [];     // every file in the open vault
let folder = "";    // the vault folder on screen
let sorting = { by: "name", down: false };
let viewing = null; // the file on screen
let visit = 0;      // goes up each time the room is hidden

// Answers that arrive after the room was hidden are dropped, so nothing
// private can appear on the locked screen.
async function invoke(command, values) {
  const mine = visit;
  const answer = await window.__TAURI__.core.invoke(command, values);
  if (mine !== visit) throw "The room was hidden.";
  return answer;
}

// A film must not be cut off by the automatic lock
let isPlaying = false;
function playing(on) {
  if (on === isPlaying) return;
  isPlaying = on;
  invoke("set_playing", { on }).catch(() => {});
}

function say(text = "", bad = false) {
  $("message").textContent = text;
  $("message").classList.toggle("bad", bad);
}

function show(id) {
  for (const section of document.querySelectorAll("section")) section.hidden = section.id !== id;
  // Passwords and keys never stay behind on a screen that is not showing
  for (const form of document.querySelectorAll("form")) form.reset();
  if (id !== "key") $("key-text").textContent = "";
  document.body.dataset.screen = id;
  if (id !== "room") $("files").replaceChildren();
  drawings = [];
  line = null;
  // Removing the picture or video also stops it and lets go of its memory
  $("stage").replaceChildren();
  $("view-name").textContent = "";
  viewing = null;
  playing(false);
  const inside = ["room", "view", "knock", "guard", "home", "web"].includes(id);
  if (!inside) {
    files = [];
    folder = "";
    safety.backup = null;
    $("backup-state").textContent = "";
    $("path").replaceChildren();
    $("summary").textContent = "";
  }
  screenChanged(id, inside);
  say();
  if (id !== "home") document.querySelector(`#${id} input:not([type=checkbox])`)?.focus();
}

// One thing at a time, with its message and its errors shown
async function run(waiting, work) {
  if (busy) return;
  const mine = visit;
  busy = true;
  document.body.classList.add("busy");
  say(waiting);
  try {
    const text = (await work()) ?? "";
    if (mine === visit) say(text);
  } catch (error) {
    if (mine !== visit) return;
    const text = String(error.message ?? error);
    if (text === "The vault is locked.") show("unlock");
    say(text, true);
  } finally {
    if (mine === visit) rest();
  }
}

function rest() {
  busy = false;
  document.body.classList.remove("busy");
}

function onForm(id, waiting, work) {
  $(id).querySelector("form").addEventListener("submit", (event) => {
    event.preventDefault();
    const values = Object.fromEntries(new FormData(event.target));
    run(waiting, async () => {
      if ("again" in values && values.again !== values.password) throw "The two passwords are not the same.";
      return work(values);
    });
  });
}

function size(bytes) {
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let n = 0;
  while (bytes >= 1024 && n < units.length - 1) { bytes /= 1024; n++; }
  return `${n && bytes < 10 ? bytes.toFixed(1) : Math.round(bytes)} ${units[n]}`;
}

function part(tag, text, className = "") {
  const element = document.createElement(tag);
  element.textContent = text;
  element.className = className;
  return element;
}

async function refresh() {
  const listing = await invoke("list_files");
  if (!$("shell").hidden || !$("room").hidden) files = listing.files;
  const { damaged } = listing;
  $("damaged").hidden = damaged.length === 0;
  $("damaged").textContent = `${damaged.length} vault file(s) cannot be opened because they are damaged. Nothing was deleted.`;
  // A vault folder exists only while something is in it
  while (folder && !below(folder).length) folder = folder.split("/").slice(0, -1).join("/");
  await loadSafety();
  draw();
}

const below = (path) => files.filter((f) => !path || `${f.folder}/`.startsWith(`${path}/`));
const here = () => files.filter((f) => f.folder === folder);

function button(text, label, action, className = "") {
  const element = part("button", text, className);
  if (label) element.setAttribute("aria-label", label);
  element.onclick = action;
  return element;
}

const TYPES = { image: "Picture", video: "Video", audio: "Sound", pdf: "PDF", text: "Text" };

function typeOf(file) {
  const ending = /\.([^.]{1,5})$/.exec(file.name)?.[1];
  return TYPES[file.kind] ?? (ending ? `${ending.toUpperCase()} file` : "File");
}

function row({ name, look, type, size, added, open, take }) {
  const element = document.createElement("li");
  const title = open ? button(name, `Open ${name}`, open, "name") : part("span", name, "name");
  title.title = name;
  const face = part("span", "", `look ${look}`);
  face.append(icon(look));
  element.append(face, title, part("span", type, "type"), part("span", size, "size"), part("span", added, "date"),
    button("Take out", `Take out ${name}`, take));
  if (open) {
    // The whole line opens it, not only the name
    element.classList.add("opens");
    element.onclick = (event) => { if (!event.target.closest("button")) open(); };
  }
  return element;
}

const day = (time) => new Date(time).toLocaleDateString(undefined, { dateStyle: "medium" });
const count = (n, word) => `${n.toLocaleString()} ${word}${n === 1 ? "" : "s"}`;
const total = (list) => list.reduce((sum, f) => sum + f.size, 0);

function sorted(list) {
  const { by, down } = sorting;
  const names = (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true });
  const order = { name: names, type: (a, b) => a.type.localeCompare(b.type), size: (a, b) => a.bytes - b.bytes, added: (a, b) => a.time - b.time }[by];
  return list.sort((a, b) => (down ? -order(a, b) : order(a, b)) || names(a, b));
}

function draw() {
  const steps = folder ? folder.split("/") : [];
  const trail = ["Files", ...steps].flatMap((name, n) => {
    const path = steps.slice(0, n).join("/");
    const last = n === steps.length;
    const step = last ? part("span", name) : button(name, "", () => goTo(path));
    return n ? [part("span", "/", "slash"), step] : [step];
  });
  $("path").replaceChildren(...trail);

  const prefix = folder ? `${folder}/` : "";
  const inside = new Map();
  for (const file of below(folder)) {
    if (file.folder === folder) continue;
    const name = file.folder.slice(prefix.length).split("/")[0];
    inside.set(name, [...(inside.get(name) ?? []), file]);
  }
  const folders = [...inside].map(([name, list]) => {
    const path = prefix + name;
    return {
      name, look: "folder", type: count(list.length, "file"), bytes: total(list), time: Math.max(...list.map((f) => f.added)),
      open: () => goTo(path), take: () => takeOutFolder(path),
    };
  });
  const own = here().map((file) => ({
    name: file.name, look: file.kind ?? "file", type: typeOf(file), bytes: file.size, time: file.added,
    open: file.kind && (() => view(file)), take: () => takeOut(file),
  }));
  $("files").replaceChildren(...[...sorted(folders), ...sorted(own)].map((r) => row({ ...r, size: size(r.bytes), added: day(r.time) })));
  const all = below(folder);
  $("summary").textContent = all.length ? `${count(all.length, "file")}, ${size(total(all))}, encrypted` : "";
  $("empty").hidden = files.length > 0 || !$("damaged").hidden;
  $("columns").hidden = !files.length;
  $("list").hidden = !files.length && $("empty").hidden;
  for (const head of $("columns").children) {
    const on = head.dataset.sort === sorting.by;
    head.classList.toggle("on", on);
    head.classList.toggle("down", on && sorting.down);
    head.setAttribute("aria-pressed", on);
  }
  drawReminder();
}

for (const head of $("columns").children) {
  head.onclick = () => {
    const by = head.dataset.sort;
    sorting = { by, down: sorting.by === by && !sorting.down };
    draw();
  };
}

function goTo(path) {
  if (busy) return;
  folder = path;
  say();
  draw();
}

// ---------- Viewer ----------

function view(file) {
  run("Opening…", async () => {
    // Fetched first, so a problem leaves you where you were
    const text = file.kind === "text" ? readable(await invoke("read_text", { id: file.id })) : "";
    show("view");
    viewing = file;
    $("view-name").textContent = file.name;
    $("stage").replaceChildren(picture(file, text));
    const all = here().filter((f) => f.kind);
    $("previous").disabled = all[0].id === file.id;
    $("next").disabled = all.at(-1).id === file.id;
    $("back").focus();
  });
}

function picture(file, text) {
  if (file.kind === "text") {
    const box = part("pre", text);
    box.tabIndex = 0;
    return box;
  }
  const element = document.createElement({ image: "img", pdf: "iframe" }[file.kind] ?? file.kind);
  if (file.kind === "image") {
    element.alt = file.name;
    element.title = "Click to switch between the whole picture and full width";
    const wide = (on) => {
      element.classList.toggle("wide", on);
      // Lets the keyboard scroll it too
      $("stage").tabIndex = on ? 0 : -1;
    };
    // A saved page is so tall that nobody could read it in one piece
    element.onload = () => wide(element.naturalHeight > element.naturalWidth * 2);
    element.onclick = () => wide(!element.classList.contains("wide"));
  }
  if (file.kind === "pdf") element.title = file.name;
  if (file.kind === "video" || file.kind === "audio") {
    element.controls = element.autoplay = true;
    element.onplaying = () => playing(element.isConnected);
    element.onpause = element.onended = () => playing(false);
  }
  element.onerror = () => {
    if (viewing === file) say("This file cannot be shown here. Take it out to open it in another app.", true);
  };
  element.src = `http://vault.localhost/${file.id}`;
  return element;
}

// UTF-8 or UTF-16 when it fits, otherwise the older Windows alphabet
function readable(bytes) {
  const [a, b] = new Uint8Array(bytes);
  const name = a === 0xff && b === 0xfe ? "utf-16le" : a === 0xfe && b === 0xff ? "utf-16be" : "utf-8";
  try {
    return new TextDecoder(name, { fatal: true }).decode(bytes);
  } catch {
    return new TextDecoder("windows-1252").decode(bytes);
  }
}

function turn(by) {
  const all = here().filter((f) => f.kind);
  const file = all[all.findIndex((f) => f.id === viewing?.id) + by];
  if (viewing && file) view(file);
}

function leave() {
  if (busy) return;
  show("room");
  draw();
}

$("back").onclick = leave;
$("previous").onclick = () => turn(-1);
$("next").onclick = () => turn(1);
document.addEventListener("keydown", (event) => {
  if (!viewing) return;
  if (event.key === "Escape") leave();
  // In a video or text the arrows already have a job
  if (event.target.closest("video, audio, pre")) return;
  if (event.key === "ArrowLeft") turn(-1);
  if (event.key === "ArrowRight") turn(1);
});

// ---------- Vault ----------

async function enter() {
  show("room");
  await refresh();
  await startWeb();
}

function showKey(key) {
  show("key");
  $("key-text").textContent = key;
}

function counter(doing) {
  const channel = new Channel();
  const mine = visit;
  channel.onmessage = ([n, all]) => { if (mine === visit && busy && all > 1) say(`${doing} ${n} of ${all}…`); };
  return channel;
}

function tell(first, report, keptText, failedText) {
  const lines = [first];
  if (report.kept.length) lines.push(keptText, ...report.kept);
  if (report.failed.length) throw [...lines, failedText, ...report.failed].join("\n");
  return lines.join("\n");
}

function takeOutFolder(path) {
  run("Taking it out and checking it…", async () => {
    const result = await invoke("take_out_folder", { folder: path, progress: counter("Taking out") });
    if (!result) return;
    await refresh();
    return tell(`Saved ${result.report.done} file(s) in ${result.path}`, result.report,
      "Also still in the vault, because they could not be removed:", "Not taken out, still in the vault:");
  });
}

function takeOut(file) {
  run("Taking it out and checking it…", async () => {
    const result = await invoke("take_out", { id: file.id });
    if (!result) return;
    await refresh();
    return `Saved as ${result.path}` + (result.removed_from_vault ? "" : "\nIt is also still in the vault, because it could not be removed.");
  });
}

onForm("create", "Making the vault…", async ({ password }) => showKey(await invoke("create_vault", { password })));

onForm("key", "", async ({ last }) => {
  if (last.toUpperCase() !== $("key-text").textContent.slice(-4)) throw "Those are not the last 4 characters.";
  await enter();
});

onForm("unlock", "Unlocking…", async ({ password }) => {
  await invoke("unlock", { password });
  await enter();
});

onForm("recover", "Checking the key…", async ({ recovery, password }) => {
  await invoke("recover", { recovery, password });
  await enter();
  return "Your new password is set. Your recovery key still works.";
});

for (const button of document.querySelectorAll("[data-show]")) {
  button.onclick = () => { if (!busy) show(button.dataset.show); };
}

$("lock").onclick = () => run("", async () => {
  await invoke("lock");
  show("unlock");
});

$("new-key").onclick = () => {
  if (busy) return;
  $("sure").returnValue = "no";
  $("sure").showModal();
};
$("sure").addEventListener("close", () => {
  if ($("sure").returnValue !== "yes" || busy) return;
  run("Making a new key…", async () => showKey(await invoke("new_recovery_key")));
});

function add(folders) {
  run("Locking and checking…", async () => {
    const report = await invoke("add", {
      folders, into: folder, removeOriginal: $("remove").checked, progress: counter("Locking"),
    });
    if (!report) return;
    await refresh();
    return tell(`Added ${report.done} file(s).`, report,
      "Added, but the original could not be deleted:", "Not added, and not touched:");
  });
}
$("add").onclick = () => add(false);
$("add-folder").onclick = () => add(true);

// ---------- Backup and lock ----------

const DAY = 24 * 60 * 60 * 1000;
let safety = { away: 5, choices: [], backup: null };

async function loadSafety() {
  safety = await invoke("safety_info");
}

function ago(time) {
  const days = Math.floor((new Date().setHours(0, 0, 0, 0) - new Date(time).setHours(0, 0, 0, 0)) / DAY);
  return days <= 0 ? "today" : days === 1 ? "yesterday" : `${days} days ago`;
}

function drawReminder() {
  const last = safety.backup;
  const fresh = last ? files.filter((f) => f.added >= last.time).length : files.length;
  const old = last && Date.now() - last.time > 14 * DAY;
  $("reminder").hidden = !files.length || !(fresh || old);
  $("reminder").firstElementChild.textContent = !last ? "There is no backup yet. If this drive breaks, these files are gone."
    : fresh ? `${fresh === 1 ? "1 file is" : `${fresh} files are`} not in your backup yet.`
    : `Your last backup was ${ago(last.time)}.`;
}

function drawSafety() {
  const last = safety.backup;
  $("backup-state").textContent = !last ? "There is no backup yet."
    : `Last backup: ${ago(last.time)}, in ${last.place}.${last.here ? "" : " It is not connected right now."}`;
  $("back-up").textContent = last?.here ? "Back up now" : "Back up to…";
  $("back-up-to").hidden = !last?.here;
  $("find-lost").hidden = !last;
  $("away").replaceChildren(...safety.choices.map((minutes) => {
    const option = part("option", minutes ? `${minutes} minutes` : "Never");
    option.value = minutes;
    return option;
  }));
  $("away").value = safety.away;
}

async function openSafety() {
  await loadSafety();
  show("guard");
  drawSafety();
}

$("open-safety").onclick = () => run("", openSafety);
$("reminder").querySelector("button").onclick = () => run("", openSafety);

function backUp(pick) {
  run("Backing up and checking…", async () => {
    const result = await invoke("back_up", { pick, progress: counter("Backing up and checking") });
    if (!result) return;
    await loadSafety();
    drawSafety();
    const lines = [`Your backup is complete. ${result.good} file(s) checked, ${result.new} of them new.\nIt is in ${result.place}`];
    if (result.extra) lines.push(`${result.extra} file(s) in the backup are no longer in the vault. They were kept.`);
    if (result.same_drive) lines.push("This backup is on the same drive as the vault. If that drive breaks, both are gone. A USB stick is safer.");
    if (result.failed.length) {
      lines[0] = lines[0].replace("is complete", "has everything except the files below");
      throw [...lines, "Not backed up now. An older good copy in the backup was kept:", ...result.failed].join("\n");
    }
    return lines.join("\n");
  });
}
$("back-up").onclick = () => backUp(false);
$("back-up-to").onclick = () => backUp(true);

$("find-lost").onclick = () => run("Comparing the vault with the backup…", async () => {
  const lost = await invoke("find_lost", { progress: counter("Comparing") });
  if (!lost) return;
  if (!lost.length) return "Nothing is lost. The vault has every file from the backup.";
  const [text, list] = $("lost").children;
  text.textContent = "These files are in the backup, but missing or damaged in the vault. Files you took out are listed too.";
  list.replaceChildren(...lost.slice(0, 200).map((f) => part("li", f.folder ? `${f.folder}/${f.name}` : f.name)));
  if (lost.length > 200) list.append(part("li", `and ${lost.length - 200} more`));
  $("lost").returnValue = "no";
  $("lost").showModal();
});
$("lost").addEventListener("close", () => {
  $("lost").querySelector("ul").replaceChildren();
  if ($("lost").returnValue !== "yes" || busy) return;
  run("Bringing them back and checking…", async () => {
    const report = await invoke("bring_back", { progress: counter("Bringing back") });
    if (report.failed.length) throw [`${report.done} file(s) are back.`, "These could not be brought back:", ...report.failed].join("\n");
    return `${report.done} file(s) are back in the vault.`;
  });
});

$("away").onchange = () => run("", async () => {
  try {
    await invoke("set_away", { minutes: Number($("away").value) });
  } finally {
    await loadSafety();
    drawSafety();
  }
});

$("restore").onclick = () => run("Copying the backup and checking it…", async () => {
  const result = await invoke("restore_vault", { progress: counter("Copying") });
  if (!result) return;
  await loadEntrance();
  show("unlock");
  const lines = [`Your vault is back, with ${result.files} file(s). Use the password it had when the backup was made.`];
  if (result.unfinished) lines.push("This backup was never finished, so newer files may be missing.");
  if (result.unreadable) lines.push(`${result.unreadable} file(s) could not be read from the backup drive.`);
  return lines.join("\n");
});

// ---------- Entrance ----------

let entrance = { hide_key: null };
let drawings = [];  // the shapes drawn so far while choosing a knock
let line = null;    // the shape being drawn right now

async function loadEntrance() {
  entrance = await invoke("entrance_info");
  const set = Boolean(entrance.hide_key);
  $("hide").hidden = $("quit").hidden = !set;
  $("hide").textContent = `Hide (${entrance.hide_key})`;
  $("shell-hide").hidden = !set;
  $("hide-hint").textContent = entrance.hide_key ?? "";
  $("shell-hide").title = `Hide the room (${entrance.hide_key})`;
  $("remove-line").hidden = !set;
  $("knock-state").textContent = set
    ? "Hides the room and locks the vault. The X does the same."
    : "Works once you have a knock. Until then the X closes the app.";
  $("startup").checked = Boolean(entrance.startup);
  $("startup").disabled = !set || entrance.startup === null;
  $("startup-note").textContent = entrance.startup === null ? "This needs the installed app."
    : set ? "The app starts hidden with Windows, so the knock works a few seconds after you sign in. Windows lists it under Startup apps."
    : "Turns on by itself once you have a knock.";
}

$("startup").onchange = () => run("", async () => {
  const on = $("startup").checked;
  try {
    await invoke("set_startup", { on });
  } finally {
    await loadEntrance();
  }
  return on ? "The app now starts hidden with Windows." : "The app no longer starts with Windows. After a restart the knock works once you open the app.";
});

function drawStep() {
  const left = entrance.repeats - drawings.length;
  $("pad-step").textContent = drawings.length
    ? `Good. Draw the same shape ${left === 1 ? "one more time" : `${left} more times`}.`
    : entrance.hide_key ? "Draw here to choose a new shape. The old one works until you finish." : "Draw your shape here.";
}

function drawPad() {
  const pad = $("pad");
  const scale = devicePixelRatio;
  pad.width = pad.clientWidth * scale;
  pad.height = pad.clientHeight * scale;
  const pen = pad.getContext("2d");
  pen.scale(scale, scale);
  pen.lineWidth = 4;
  pen.lineCap = pen.lineJoin = "round";
  const stroke = (points, color) => {
    pen.strokeStyle = color;
    pen.beginPath();
    for (const [x, y] of points) pen.lineTo(x, y);
    pen.stroke();
  };
  for (const old of drawings) stroke(old, "#474456");
  if (line) stroke(line, "#e8b66b");
}

function resetPad() {
  drawings = [];
  line = null;
  drawPad();
  drawStep();
}

$("open-knock").onclick = () => run("", async () => {
  await loadEntrance();
  $("hide-key").replaceChildren(...entrance.hide_keys.map((key) => part("option", key)));
  $("hide-key").value = entrance.hide_key ?? entrance.hide_keys[0];
  show("knock");
  resetPad();
});

$("pad").addEventListener("pointermove", (event) => {
  if (busy || !event.ctrlKey) return;
  line ??= [];
  const box = $("pad").getBoundingClientRect();
  for (const point of event.getCoalescedEvents()) line.push([point.clientX - box.x, point.clientY - box.y]);
  drawPad();
});

function finishLine() {
  if (!line) return;
  const all = [...drawings, line];
  line = null;
  drawPad();
  run("", async () => {
    const saved = await invoke("draw_knock", { drawings: all, hideKey: $("hide-key").value });
    if (!saved) {
      drawings = all;
      drawPad();
      drawStep();
      return;
    }
    await loadEntrance();
    resetPad();
    return `Your knock is set. Press ${entrance.hide_key} to hide, then hold Ctrl and draw it anywhere.`;
  });
}
document.addEventListener("keyup", (event) => { if (event.key === "Control") finishLine(); });
$("pad").addEventListener("pointerleave", finishLine);

$("hide-key").onchange = () => {
  if (!entrance.hide_key) return;
  run("", async () => {
    try {
      await invoke("set_hide_key", { hideKey: $("hide-key").value });
    } finally {
      await loadEntrance();
      $("hide-key").value = entrance.hide_key;
    }
  });
};

$("remove-knock").onclick = () => run("", async () => {
  await invoke("remove_knock");
  await loadEntrance();
  resetPad();
  return "The knock is removed.";
});

$("hide").onclick = () => invoke("hide").catch(() => {});
$("quit").onclick = () => invoke("quit");

// Called by the app the moment the window disappears
function snapShut(why = "") {
  visit++;
  rest();
  for (const dialog of document.querySelectorAll("dialog[open]")) dialog.close("no");
  $("lost").querySelector("ul").replaceChildren();
  drawings = [];
  line = null;
  show("unlock");
  say(why);
}

// Called by the app just before the window appears again
function reopened() {
  show("unlock");
  requestAnimationFrame(() => requestAnimationFrame(() => invoke("painted")));
}

run("", async () => {
  await loadEntrance();
  show((await invoke("vault_exists")) ? "unlock" : "create");
});
