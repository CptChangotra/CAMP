const root = document.documentElement;
const $ = selector => document.querySelector(selector);
const $$ = selector => [...document.querySelectorAll(selector)];
// Animate even with Reduce Motion on, but then offer a button that stops it.
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
let stopped = false;
try { stopped = localStorage.getItem("motion") === "off"; } catch {}
const still = calm && stopped;
root.classList.toggle("motion", !still);
root.classList.toggle("stopped", still);
const status = $("#status");
root.classList.add("js");

async function copy(source) {
  try {
    await navigator.clipboard.writeText(source.textContent);
    return "copied ✓";
  } catch {
    // No clipboard access: select the text so ⌘C works.
    getSelection().selectAllChildren(source);
    return "press ⌘C";
  }
}
for (const button of $$("[data-copy]")) {
  let reset;
  button.addEventListener("click", async () => {
    status.textContent = await copy(document.getElementById(button.dataset.copy));
    button.classList.toggle("done", status.textContent === "copied ✓");
    clearTimeout(reset);
    reset = setTimeout(() => { button.classList.remove("done"); status.textContent = ""; }, 1800);
  });
}

// The hero's install box opens on the visitor's own system.
const systems = $$("[data-os]");
function pickSystem(os) {
  for (const tab of systems) tab.setAttribute("aria-pressed", tab.dataset.os === os);
  for (const panel of $$("[data-panel]")) panel.classList.toggle("on", panel.dataset.panel === os);
}
for (const tab of systems) tab.addEventListener("click", () => pickSystem(tab.dataset.os));
const agent = navigator.userAgent;
// Phones and anything unknown get the macOS tab.
const system = /Windows/.test(agent) ? "windows" : /Linux/.test(agent) && !/Android/.test(agent) ? "linux" : "mac";
pickSystem(system);

function setPanelActive(panel, active) {
  if (panel.inert === !active) return;
  panel.inert = !active;
}

// The step nearest the reading line picks the visible panel.
const steps = $$(".step"), shots = $$(".shot"), tour = $(".tour"), screen = $(".screen"), progress = $(".progress");
let current = -1;
function show(index) {
  if (index === current) return;
  current = index;
  steps.forEach((step, i) => step.classList.toggle("on", i === index));
  shots.forEach((shot, i) => {
    shot.classList.toggle("on", i === index);
    setPanelActive(shot, i === index);
  });
}

// The hero window faces the pointer; it also grows a touch as you scroll.
const tilt = $(".tilt");
function onScroll() {
  if (!still) {
    const p = Math.min(scrollY / 600, 1);
    tilt.style.setProperty("--s", 0.94 + 0.06 * p);
  }
  const narrow = innerWidth <= 860;
  const line = narrow ? screen.getBoundingClientRect().bottom + 100 : innerHeight / 2;
  let nearest = 0, best = Infinity;
  steps.forEach((step, i) => {
    const box = step.getBoundingClientRect();
    const distance = Math.abs(box.top + box.height / 2 - line);
    if (distance < best) { best = distance; nearest = i; }
  });
  const box = tour.getBoundingClientRect();
  if (box.top < innerHeight && box.bottom > 0) show(nearest);
  progress.style.setProperty("--p", Math.min(Math.max((line - box.top) / box.height, 0), 1));
}
let queued = false;
const schedule = () => {
  if (queued) return;
  queued = true;
  requestAnimationFrame(() => { queued = false; onScroll(); });
};
addEventListener("scroll", schedule, { passive: true });
addEventListener("resize", schedule);
show(0);
onScroll();

if (!still) {
  // The angle from the window's centre to the pointer, as if the pointer floated 1400px in front of the page.
  const angle = offset => Math.atan(offset / 1400) * 180 / Math.PI * 0.4; // damped: a few degrees near, about 13 at the far edge
  const face = (x, y) => { tilt.style.setProperty("--ry", `${x}deg`); tilt.style.setProperty("--rx", `${y}deg`); };
  addEventListener("pointermove", event => {
    // Measured on the parent, which does not turn, so the tilt cannot feed back into itself.
    const box = tilt.parentElement.getBoundingClientRect();
    face(angle(event.clientX - box.left - box.width / 2), -angle(event.clientY - box.top - box.height / 2));
  }, { passive: true });
  root.addEventListener("pointerleave", () => face(0, 0));
}

if (!still && "IntersectionObserver" in window) {
  const observer = new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      entry.target.classList.add("seen");
      observer.unobserve(entry.target);
    }
  });
  for (const element of $$(".camp-term, #tour-title, #who h2, .side, .rest li, #features h2, #cli h2, #sounds h2, .pads, #install h2, details")) {
    // Only hide what is still below the screen, so nothing visible flashes.
    if (element.getBoundingClientRect().top < innerHeight) continue;
    element.classList.add("rise");
    observer.observe(element);
  }
}

// ⌘K: jump around the page, the way the app lists its shortcuts.
const palette = $("#palette"), input = palette.querySelector("input"), list = palette.querySelector("ul");
const go = id => () => document.getElementById(id).scrollIntoView();
const actions = [
  // Windows has an installer and no command, so there it leads to the download.
  ["copy the install command", async () => {
    const code = $("[data-panel].on code");
    if (code) status.textContent = await copy(code);
    else $("[data-panel].on a.button").click();
  }],
  ["take the tour", go("tour")],
  ["the terminal and its robot", go("cli")],
  ["hear the sounds", go("sounds")],
  ["everything else", go("features")],
  ["install", go("install")],
  ["questions", go("faq")],
  ["open GitHub", () => { location.href = "https://github.com/CptChangotra/CAMP"; }],
];
// Once the page scrolls, the header folds to its icon in the corner. It opens in place when the pointer comes near,
// or on keyboard focus or a tap.
const header = $("header"), nav = header.querySelector("nav");
let openWidth = 0, hovered = false, tapped = false;
const fold = () => {
  const past = scrollY > 40; // a small nudge is enough; no need to leave the hero first
  header.classList.toggle("folded", past && !hovered && !tapped && !header.querySelector(":focus-visible"));
  header.style.setProperty("--shift", past ? "0px" : `${(openWidth - header.clientWidth) / 2}px`);
};
const measure = () => {
  header.classList.remove("dock", "ready", "folded");
  openWidth = nav.offsetWidth;
  header.style.setProperty("--open", `${openWidth}px`);
  header.classList.add("dock");
  fold();
  nav.offsetWidth; // settle the first position before transitions switch on
  header.classList.add("ready");
};
addEventListener("pointermove", event => {
  if (event.pointerType !== "mouse") return;
  // Generous reach: 90px around the pill, or around the whole header once it is open.
  const reach = 90, box = header.getBoundingClientRect();
  const width = header.classList.contains("folded") ? 49 : openWidth;
  const near = header.classList.contains("dock") && event.clientY < box.bottom + reach && event.clientX > box.right - width - reach;
  if (near !== hovered) { hovered = near; fold(); }
}, { passive: true });
document.documentElement.addEventListener("pointerleave", () => { hovered = false; fold(); });
header.addEventListener("focusin", fold);
header.addEventListener("focusout", () => setTimeout(fold));
header.addEventListener("click", event => {
  if (!header.classList.contains("folded")) return;
  event.preventDefault();
  event.stopPropagation();
  tapped = true;
  fold();
}, true);
addEventListener("pointerdown", event => { if (!header.contains(event.target)) { tapped = false; fold(); } });
addEventListener("scroll", () => { tapped = false; fold(); }, { passive: true });
addEventListener("resize", measure);
// Dock only once the header's fonts are in, so the width is measured once. This also waits for the rest
// of this script, which shows the ⌘K button. Until then the header is centred by the normal page flow.
const dock = () => Promise.all([400, 700, 800].map(weight => document.fonts.load(`${weight} 13px "JetBrains Mono"`))).then(measure, measure);
// Waiting for "load" as well makes sure the stylesheet is applied: measured unstyled, the header spans the window.
if (document.readyState === "complete") dock();
else addEventListener("load", dock);

// The header's install button goes to the nearer terminal for the visitor's system, which glows gold once it is in view.
const installButton = $("header nav a.button");
if (installButton) {
  let observer, timer;
  const glow = box => {
    clearTimeout(timer);
    box.classList.add("arrived");
    timer = setTimeout(() => box.classList.remove("arrived"), 1200);
  };
  installButton.addEventListener("click", event => {
    event.preventDefault();
    const maxScroll = Math.max(0, document.documentElement.scrollHeight - innerHeight);
    const target = document.getElementById(scrollY < maxScroll / 2 ? "hero-install" : "install");
    // Further down, that is the block under the system's own heading. Windows has a sentence there, not a terminal.
    const box = target.matches(".code") ? target : $(`[data-system="${system}"]`).nextElementSibling;
    observer?.disconnect();
    clearTimeout(timer);
    for (const lit of $$(".arrived")) lit.classList.remove("arrived");
    if ("IntersectionObserver" in window) {
      observer = new IntersectionObserver(([entry]) => {
        if (entry.intersectionRatio < 0.9) return;
        observer.disconnect();
        glow(box);
      }, { threshold: 0.9 });
      observer.observe(box);
    } else glow(box);
    box.scrollIntoView({ behavior: "smooth", block: "center" });
  });
}
let matches = [], selected = 0;
function run(index) {
  const action = matches[index];
  if (!action) return;
  palette.close();
  action[1]();
}
function render() {
  matches = actions.filter(([name]) => name.toLowerCase().includes(input.value.trim().toLowerCase()));
  selected = Math.min(Math.max(selected, 0), Math.max(matches.length - 1, 0));
  list.replaceChildren(...matches.map(([name], i) => {
    const item = document.createElement("li"), button = document.createElement("button");
    button.type = "button";
    button.textContent = name;
    button.classList.toggle("on", i === selected);
    button.addEventListener("click", () => run(i));
    item.append(button);
    return item;
  }));
}
function openPalette() {
  input.value = "";
  selected = 0;
  render();
  palette.showModal();
}
const opener = $(".palette-open");
opener.hidden = false;
opener.addEventListener("click", openPalette);
input.addEventListener("input", () => { selected = 0; render(); });
input.addEventListener("keydown", event => {
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    selected += event.key === "ArrowDown" ? 1 : -1;
    render();
    list.querySelector(".on")?.scrollIntoView({ block: "nearest" });
  } else if (event.key === "Enter") {
    event.preventDefault();
    run(selected);
  }
});
palette.addEventListener("click", event => { if (event.target === palette) palette.close(); });
addEventListener("keydown", event => {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
    event.preventDefault();
    palette.open ? palette.close() : openPalette();
  }
});

// Vim motions: j/k step through the showcases, d/u or Ctrl+D/U half a page, gg/G top and bottom,
// J/K next and previous section, / or : opens the jump palette.
const sections = $$("main > section");
let pendingG = 0, stepTarget = 0, stepAt = -Infinity;
// Every resting place on the page: each section, each tour step, and the merged state of the six-cards scroll.
function stops() {
  const y = element => element.getBoundingClientRect().top + scrollY;
  const centred = element => y(element) + element.offsetHeight / 2 - innerHeight / 2;
  const list = [];
  for (const section of sections) {
    if (section.id === "tour") {
      list.push(y(section), ...steps.map(centred));
    } else if (section.id === "merge") {
      list.push(y(section), y(section) + 0.75 * (section.offsetHeight - innerHeight));
    } else {
      list.push(y(section));
    }
  }
  list.push(root.scrollHeight - innerHeight);
  return list.map(Math.round).sort((a, b) => a - b);
}
// One showcase per press. A press mid-scroll continues from where the last one is heading.
function step(direction) {
  const from = performance.now() - stepAt < 700 ? stepTarget : scrollY;
  const all = stops();
  const next = direction > 0 ? all.find(top => top > from + 4) : all.findLast(top => top < from - 4);
  if (next === undefined) return;
  stepTarget = next;
  stepAt = performance.now();
  scrollTo({ top: next, behavior: "smooth" });
}
addEventListener("keydown", event => {
  const target = event.target;
  const pageKey = event.ctrlKey && (event.key === "d" || event.key === "u");
  if (event.metaKey || event.altKey || (event.ctrlKey && !pageKey) || palette.open
      || target.closest("input, textarea, select, [contenteditable]")) return;
  const page = innerHeight / 2;
  const scroll = top => scrollBy({ top, behavior: "auto" });
  const hop = direction => {
    const tops = sections.map(section => section.getBoundingClientRect().top);
    const index = direction > 0 ? tops.findIndex(top => top > 8) : tops.findLastIndex(top => top < -8);
    sections[index]?.scrollIntoView();
  };
  const isSecondG = event.key === "g" && performance.now() - pendingG < 600;
  pendingG = event.key === "g" && !isSecondG ? performance.now() : 0;
  switch (event.key) {
    case "j": step(1); break;
    case "k": step(-1); break;
    case "d": scroll(page); break;
    case "u": scroll(-page); break;
    case "g": if (isSecondG) scrollTo({ top: 0, behavior: "auto" }); else return; break;
    case "G": scrollTo({ top: root.scrollHeight, behavior: "auto" }); break;
    case "J": hop(1); break;
    case "K": hop(-1); break;
    case "/": case ":": openPalette(); break;
    default: return;
  }
  event.preventDefault();
});

// Reading progress, and six loose cards collapsing into one as you scroll.
const merge = $("#merge"), scrollbar = $(".scrollbar");
const clamp = value => Math.min(Math.max(value, 0), 1);
const ease = value => value * value * (3 - 2 * value);
if (!still) merge.classList.add("live");
let merging = false;
function onMerge() {
  merging = false;
  scrollbar.style.setProperty("--read", clamp(scrollY / (root.scrollHeight - innerHeight)));
  if (still) return;
  const box = merge.getBoundingClientRect();
  const p = clamp(-box.top / (box.height - innerHeight));
  merge.style.setProperty("--m", ease(clamp((p - 0.1) / 0.5)));
  merge.style.setProperty("--in", ease(clamp((p - 0.45) / 0.25)));
}
const scheduleMerge = () => {
  if (merging) return;
  merging = true;
  requestAnimationFrame(onMerge);
};
addEventListener("scroll", scheduleMerge, { passive: true });
addEventListener("resize", scheduleMerge);
onMerge();

// A way to stop it, offered to anyone whose system asks for reduced motion.
if (calm) {
  const toggle = document.createElement("button");
  toggle.type = "button";
  toggle.className = "motion-toggle";
  toggle.textContent = still ? "▶ play animations" : "❚❚ stop animations";
  toggle.addEventListener("click", () => {
    try { localStorage.setItem("motion", still ? "on" : "off"); } catch {}
    location.reload();
  });
  document.body.append(toggle);
}

// The terminal's robot, with the faces and words the camp command prints.
const FACES = {
  working: [String.raw`     o
  .--+--.
 [| o o |]
  |  -  |
  '-----'`, "Working..."],
  needs: [String.raw`     o   !
  .--+--.
 [| O O |]
  |  o  |
  '-----'`, "BOSS! I NEED YOU!"],
  done: [String.raw`     o
  .--+--.
 [| ^ ^ |]
  |  u  |
  '-----'`, "✓"],
  quiet: [String.raw`     o  zZ
  .--+--.
 [| - - |]
  |  .  |
  '-----'`, "Just chilling haha!"],
};
const robot = $(".robot"), moods = $$("[data-mood][aria-pressed]");
for (const button of moods) {
  button.addEventListener("click", () => {
    const mood = button.dataset.mood, [face, words] = FACES[mood];
    robot.dataset.mood = mood;
    robot.querySelector("pre").textContent = face;
    robot.querySelector("p").textContent = words;
    status.textContent = mood === "done" ? "Done" : words;
    for (const other of moods) other.setAttribute("aria-pressed", other === button);
  });
}

// The same table with time left or clock times, as `camp resets in` and `camp resets at` print it.
const styles = $$("[data-resets]");
for (const button of styles) {
  button.addEventListener("click", () => {
    for (const cell of $$(".out [data-in]")) cell.textContent = cell.dataset[button.dataset.resets];
    status.textContent = button.dataset.resets === "in" ? "Resets in 2h 10m" : "Resets at 14:30";
    for (const other of styles) other.setAttribute("aria-pressed", other === button);
  });
}

// One sound at a time. Nothing is loaded until something is pressed.
let playing;
function play(button) {
  playing?.stop();
  return new Promise(resolve => {
    const audio = new Audio(`assets/sounds/${button.dataset.sound}.m4a`);
    const end = finished => { button.classList.remove("on"); resolve(finished); };
    playing = { stop() { audio.pause(); end(false); } };
    audio.addEventListener("ended", () => end(true));
    audio.addEventListener("error", () => end(true));
    button.classList.add("on");
    audio.play().catch(() => end(false));
  });
}
// Browsers keep a page silent until it is clicked, so the hero's alerts replay with sound on request.
const hear = $(".hear"), notes = $$(".notes [data-sound]");
let round = 0;
const quiet = () => { round++; hear.setAttribute("aria-pressed", "false"); };
for (const pad of $$("[data-sound]")) pad.addEventListener("click", () => { quiet(); play(pad); });
hear.addEventListener("click", async () => {
  const on = hear.getAttribute("aria-pressed") === "true";
  quiet();
  if (on) return playing?.stop();
  const mine = round;
  hear.setAttribute("aria-pressed", "true");
  for (const note of notes) {
    if (!still) note.animate({ opacity: [0, 1], translate: ["60px", "0"] }, { duration: 600, easing: "ease-out" });
    await play(note);
    if (mine !== round) return;
  }
  quiet();
});
