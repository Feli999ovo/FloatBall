// 输入框「/」选技能：药丸 + 候选菜单（照 design-reference/index.html 的 .x-skpill / .x-slash）。
// 只列已启用且主控确实有权用的技能；药丸按会话保存，不写进消息和历史。
import { $, ask, invoke, listen, mutable, S } from "./state.js";

const ICONS = {
  doc: [
    ["path", { d: "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" }],
    ["path", { d: "M14 3v5h5" }],
    ["path", { d: "M9 13h6M9 16.5h4" }],
  ],
  write: [
    ["path", { d: "M15 4.5a2.1 2.1 0 0 1 3 3L8.5 17l-4 1 1-4z" }],
    ["path", { d: "M13 20h7M16.5 16h3.5" }],
  ],
  pages: [
    ["path", { d: "M8 7V5a2 2 0 0 1 2-2h6l4 4v10a2 2 0 0 1-2 2h-2" }],
    ["rect", { x: "4", y: "7", width: "12", height: "14", rx: "2" }],
    ["path", { d: "M7.5 12h5M7.5 15.5h3" }],
  ],
  code: [["path", { d: "m8 7-5 5 5 5M16 7l5 5-5 5M13.5 5l-3 14" }]],
  palette: [
    [
      "path",
      {
        d: "M12 3a9 9 0 1 0 0 18c1 0 1.7-.8 1.7-1.7 0-.5-.2-.9-.5-1.2-.3-.3-.5-.7-.5-1.2 0-1 .8-1.7 1.7-1.7H16a5 5 0 0 0 5-5c0-4-4-7.2-9-7.2z",
      },
    ],
    ["circle", { cx: "7.5", cy: "12", r: ".9", fill: "currentColor", stroke: "none" }],
    ["circle", { cx: "9.5", cy: "7.8", r: ".9", fill: "currentColor", stroke: "none" }],
    ["circle", { cx: "14.5", cy: "7.8", r: ".9", fill: "currentColor", stroke: "none" }],
  ],
  pdf: [
    ["path", { d: "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" }],
    ["path", { d: "M14 3v5h5" }],
    ["rect", { x: "8", y: "12", width: "8", height: "5", rx: "1" }],
  ],
  warn: [
    ["path", { d: "M10.3 4.2 2.8 17.5a2 2 0 0 0 1.7 3h15a2 2 0 0 0 1.7-3L13.7 4.2a2 2 0 0 0-3.4 0z" }],
    ["path", { d: "M12 9.5V14" }],
    ["circle", { cx: "12", cy: "17.2", r: ".9", fill: "currentColor", stroke: "none" }],
  ],
};

const CSS = `
.fb-skpill{display:inline-flex;align-items:center;gap:2px;flex:none;height:26px;max-width:132px;min-width:0;box-sizing:border-box;padding:0 2px 0 9px;margin-inline-end:4px;border-radius:999px;
  background:rgba(255,241,220,.16);box-shadow:inset 0 0 0 1px rgba(255,241,220,.3);color:#FFF1DC;font:var(--type-caption);white-space:nowrap}
.fb-skpill[hidden]{display:none}
.fb-skpill-name{min-width:0;overflow:hidden;text-overflow:ellipsis}
.fb-skpill-x{position:relative;display:grid;place-items:center;flex:none;width:22px;height:22px;padding:0;border:0;border-radius:50%;background:none;color:inherit;cursor:pointer;font:var(--type-small)}
.fb-skpill-x::after{content:"";position:absolute;inset:-11px}
.fb-skpill-x:hover,.fb-skpill-x:focus-visible{background:rgba(255,241,220,.2);outline:none}
@container (width < 210px){.fb-skpill{max-width:88px}}
.fb-slash{position:fixed;z-index:30;width:280px;max-width:calc(100vw - 16px);overflow-y:auto;overscroll-behavior:contain;box-sizing:border-box;padding:6px;border-radius:14px;
  background:#1d1a42;box-shadow:inset 0 0 0 1px #3a3668,0 12px 32px rgba(0,0,0,.4);color:#fff}
.fb-slash[hidden]{display:none}
.fb-slash p{margin:2px 8px 6px;font:var(--type-caption);color:rgba(255,255,255,.6)}
.fb-slash button{display:flex;align-items:center;gap:10px;width:100%;min-height:40px;padding:4px 8px;border:0;border-radius:10px;background:none;color:#fff;text-align:left;cursor:pointer}
.fb-slash button[aria-selected=true],.fb-slash button:hover{background:#3a3570}
.fb-slash button:focus-visible{outline:2px solid rgba(255,241,220,.8);outline-offset:-2px}
.fb-slash .fb-slash-ic{display:grid;place-items:center;flex:none;width:24px;height:24px;border-radius:8px;background:#3b3350;box-shadow:inset 0 0 0 1px #5a4d5e;color:rgba(255,255,255,.88);font:var(--type-caption)}
.fb-slash .fb-slash-ic svg{width:15px;height:15px}
.fb-slash .fb-slash-tx{flex:1;min-width:0;display:flex;flex-direction:column}
.fb-slash b{font:var(--type-small);font-weight:var(--weight-medium);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.fb-slash small{font:var(--type-caption);color:rgba(255,255,255,.6);overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
body.collapsed .fb-slash,body.resizing .fb-slash{visibility:hidden;pointer-events:none}
`;

const picks = new WeakMap();
let menu = null;
let pill = null;
let pillName = null;
let pillRemove = null;
let items = [];
let idx = 0;
let composing = false;
let lastConv = null;
let rendering = false;

function ensureStyle() {
  if (document.getElementById("fbSlashStyles")) return;
  const style = document.createElement("style");
  style.id = "fbSlashStyles";
  style.textContent = CSS;
  document.head.appendChild(style);
}

function setIcon(el, icon) {
  const parts = ICONS[icon];
  if (!parts) {
    el.textContent = icon && icon !== "✦" ? icon : "✦";
    return;
  }
  const ns = "http://www.w3.org/2000/svg";
  const s = document.createElementNS(ns, "svg");
  s.setAttribute("viewBox", "0 0 24 24");
  s.setAttribute("fill", "none");
  s.setAttribute("stroke", "currentColor");
  s.setAttribute("stroke-width", "1.6");
  s.setAttribute("stroke-linecap", "round");
  s.setAttribute("stroke-linejoin", "round");
  s.setAttribute("aria-hidden", "true");
  s.setAttribute("focusable", "false");
  for (const [tag, attrs] of parts) {
    const node = document.createElementNS(ns, tag);
    for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
    s.appendChild(node);
  }
  el.replaceChildren(s);
}

// 主控（agents 里 id = lead，旧配置退回第一个）的「会的技能」才是主控确实有权用的。
export function availableSkills(cfg = S.cfg) {
  const skills = Array.isArray(cfg?.skills) ? cfg.skills : [];
  const agents = Array.isArray(cfg?.agents) ? cfg.agents : [];
  const lead = agents.find((a) => a.id === "lead") || agents[0];
  const allowed = new Set(Array.isArray(lead?.skills) ? lead.skills : []);
  return skills.filter((s) => s && s.id && !s._new && s.name && s.on !== false && allowed.has(s.id));
}

function skillById(id, cfg = S.cfg) {
  if (!id) return null;
  return availableSkills(cfg).find((s) => s.id === id) || null;
}

// 供发送/队列重试时按当前配置重新校验技能 id（已启用且主控有权用）。
export function availableSkill(id, cfg = S.cfg) {
  return skillById(id, cfg);
}

function currentPick(conv) {
  if (!conv) return null;
  const id = picks.get(conv);
  if (!id) return null;
  const skill = skillById(id);
  if (!skill) picks.delete(conv);
  return skill;
}

export function pickedSkill(conv = S.conv) {
  const skill = currentPick(conv);
  if (!skill && conv === S.conv && !rendering) renderPill();
  return skill;
}

export function clearPickedSkill(conv = S.conv) {
  if (!conv) return;
  picks.delete(conv);
  if (conv === S.conv) renderPill();
}

function setPicked(conv, id) {
  if (!conv) return;
  if (id) picks.set(conv, id);
  else picks.delete(conv);
  if (conv === S.conv) renderPill();
}

function renderPill() {
  if (!pill) return;
  rendering = true;
  const skill = currentPick(S.conv);
  rendering = false;
  if (!skill) {
    pill.remove();
    pill.hidden = true;
    ask.setAttribute("aria-label", "输入问题");
    return;
  }
  if (!pill.isConnected) {
    const capsule = $("#capsule"),
      attach = $("#attach");
    if (capsule) capsule.insertBefore(pill, attach && attach.parentNode === capsule ? attach : ask);
  }
  pillName.textContent = `✦ ${skill.name}`;
  pillRemove.setAttribute("aria-label", `移除技能「${skill.name}」`);
  pillRemove.title = "移除技能";
  pill.hidden = false;
  ask.setAttribute("aria-label", `输入问题（用技能：${skill.name}）`);
}

function slashQuery() {
  const m = ask.value.match(/^\/(\S*)$/);
  return m ? m[1] : null;
}

function shouldShow() {
  if (!S.open || document.activeElement !== ask || composing || S.sending || ask.classList.contains("sending"))
    return false;
  return slashQuery() !== null;
}

export function slashOpen() {
  return !!(menu && !menu.hidden);
}

// 定位候选菜单并返回它在视口里的上下边（窗口命中区 / 舞台 measure 用）。
export function placeSlash() {
  if (!menu || menu.hidden) return null;
  menu.style.maxHeight = "";
  const r = ask.getBoundingClientRect(),
    width = menu.offsetWidth,
    full = menu.scrollHeight,
    above = Math.max(0, r.top - 10 - 8),
    below = Math.max(0, innerHeight - r.bottom - 10 - 8),
    up = below < full && above > below,
    space = up ? above : below,
    height = Math.max(1, Math.min(full, space || full));
  menu.style.maxHeight = `${height}px`;
  const left = Math.max(8, Math.min(innerWidth - width - 8, r.left));
  let top = up ? r.top - 10 - height : r.bottom + 10;
  if (top < 8) top = 8;
  const br = document.body.getBoundingClientRect();
  menu.style.left = `${left - br.left}px`;
  menu.style.top = `${top - br.top}px`;
  return { top, bottom: top + height };
}

function hideMenu() {
  if (!menu || menu.hidden) return;
  menu.hidden = true;
  items = [];
  idx = 0;
  ask.setAttribute("aria-expanded", "false");
  ask.removeAttribute("aria-activedescendant");
  mutable.fitNow?.();
}

function optionButton(skill, i) {
  const b = document.createElement("button");
  b.type = "button";
  b.id = `fb-slash-opt-${i}`;
  b.setAttribute("role", "option");
  b.setAttribute("aria-selected", String(i === idx));
  b.tabIndex = -1;
  const ic = document.createElement("span");
  ic.className = "fb-slash-ic";
  ic.setAttribute("aria-hidden", "true");
  setIcon(ic, skill.icon);
  const tx = document.createElement("span");
  tx.className = "fb-slash-tx";
  const name = document.createElement("b");
  name.textContent = skill.name;
  const desc = document.createElement("small");
  desc.textContent = skill.when || "";
  tx.append(name, desc);
  b.append(ic, tx);
  b.addEventListener("click", (e) => {
    e.preventDefault();
    e.stopPropagation();
    pick(i);
  });
  return b;
}

function draw() {
  if (!shouldShow()) return hideMenu();
  const query = (slashQuery() || "").toLowerCase();
  items = availableSkills().filter(
    (s) =>
      !query ||
      s.name.replace(/\s/g, "").toLowerCase().includes(query) ||
      String(s.when || "")
        .toLowerCase()
        .includes(query),
  );
  if (idx >= items.length) idx = Math.max(0, items.length - 1);
  menu.replaceChildren();
  const head = document.createElement("p");
  head.textContent = items.length ? "调用技能" : "没有匹配的已启用技能";
  menu.appendChild(head);
  items.forEach((skill, i) => menu.appendChild(optionButton(skill, i)));
  menu.hidden = false;
  placeSlash();
  mutable.fitNow?.();
  ask.setAttribute("aria-controls", "slash");
  ask.setAttribute("aria-expanded", "true");
  if (items.length) ask.setAttribute("aria-activedescendant", `fb-slash-opt-${idx}`);
  else ask.removeAttribute("aria-activedescendant");
  const selected = items.length ? menu.querySelector(`#fb-slash-opt-${idx}`) : null;
  if (selected?.scrollIntoView) selected.scrollIntoView({ block: "nearest" });
}

function pick(i) {
  const skill = items[i];
  if (!skill) return;
  ask.value = "";
  hideMenu();
  setPicked(S.conv, skill.id);
  ask.dispatchEvent(new Event("input", { bubbles: true }));
  ask.focus({ preventScroll: true });
  ask.setSelectionRange(0, 0);
}

function syncConv() {
  if (S.conv === lastConv) return;
  lastConv = S.conv;
  hideMenu();
  renderPill();
}

function onKeydown(e) {
  if (e.isComposing || e.keyCode === 229) return;
  if (menu.hidden) {
    if (e.key === "Backspace" && currentPick(S.conv) && ask.selectionStart === 0 && ask.selectionEnd === 0) {
      e.preventDefault();
      clearPickedSkill(S.conv);
    }
    return;
  }
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    e.stopImmediatePropagation();
    if (items.length) {
      idx = (idx + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
      draw();
    }
    return;
  }
  if ((e.key === "Enter" || e.key === "Tab") && items.length) {
    e.preventDefault();
    e.stopImmediatePropagation();
    pick(idx);
    return;
  }
  if (e.key === "Escape") {
    e.preventDefault();
    e.stopImmediatePropagation();
    hideMenu();
  }
}

function onDocPointer(e) {
  if (!menu || menu.hidden) return;
  if (e.target === ask || menu.contains(e.target) || (pill && pill.contains(e.target))) return;
  hideMenu();
}

export function hideSlashMenu() {
  hideMenu();
}

export function syncSlash() {
  if (!menu) return;
  syncConv();
  renderPill();
  if (!menu.hidden) {
    if (shouldShow()) draw();
    else hideMenu();
  }
}

// 配置/技能变化后重算药丸与菜单。若同树有 #139 的 refreshConfig，会先置 mutable.skillsStale，
// 这里等它刷新完再同步；没有该刷新点时自行补拉配置或等原 config 监听写回。
let configRevision = 0;
async function syncSlashConfig(reload) {
  const request = ++configRevision;
  if ("skillsStale" in mutable) {
    for (let i = 0; i < 100 && mutable.skillsStale; i++) await new Promise((r) => setTimeout(r, 10));
  } else if (reload) {
    try {
      const cfg = await invoke("get_config");
      if (request !== configRevision) return;
      S.cfg = cfg;
    } catch (_) {
      return;
    }
  } else {
    const before = S.cfg;
    for (let i = 0; i < 20 && S.cfg === before; i++) await new Promise((r) => setTimeout(r, 10));
  }
  if (request === configRevision) syncSlash();
}

export function initSlash() {
  if (menu) return;
  ensureStyle();
  pill = document.createElement("span");
  pill.id = "skillPill";
  pill.className = "fb-skpill";
  pill.hidden = true;
  pillName = document.createElement("span");
  pillName.className = "fb-skpill-name";
  pillRemove = document.createElement("button");
  pillRemove.type = "button";
  pillRemove.className = "fb-skpill-x";
  pillRemove.textContent = "×";
  pillRemove.setAttribute("aria-label", "移除技能");
  pillRemove.title = "移除技能";
  pillRemove.addEventListener("click", (e) => {
    e.preventDefault();
    e.stopPropagation();
    clearPickedSkill(S.conv);
    ask.focus({ preventScroll: true });
  });
  pill.append(pillName, pillRemove);

  menu = document.createElement("div");
  menu.id = "slash";
  menu.className = "fb-slash";
  menu.hidden = true;
  menu.setAttribute("role", "listbox");
  menu.setAttribute("aria-label", "调用技能");
  menu.addEventListener("pointerdown", (e) => {
    e.stopPropagation();
    e.preventDefault();
  });
  document.body.appendChild(menu);
  ask.setAttribute("aria-controls", "slash");
  ask.setAttribute("aria-expanded", "false");

  ask.addEventListener("input", () => {
    syncConv();
    if (composing) return;
    if (slashQuery() !== null) draw();
    else hideMenu();
  });
  ask.addEventListener("compositionstart", () => {
    composing = true;
    hideMenu();
  });
  ask.addEventListener("compositionend", () => {
    composing = false;
    if (slashQuery() !== null) draw();
    else hideMenu();
  });
  ask.addEventListener("keydown", onKeydown, true);
  ask.addEventListener("focus", () => {
    syncConv();
    renderPill();
  });
  ask.addEventListener("blur", () =>
    setTimeout(() => {
      if (document.activeElement !== ask) hideMenu();
    }, 0),
  );
  document.addEventListener("pointerdown", onDocPointer, true);
  window.addEventListener("resize", () => hideMenu());
  document.addEventListener("click", () => setTimeout(syncConv, 0), true);
  const msgs = $("#msgs"),
    title = $("#title");
  if (msgs || title) {
    const observer = new MutationObserver(() => syncConv());
    if (msgs) observer.observe(msgs, { childList: true });
    if (title) observer.observe(title, { childList: true, characterData: true, subtree: true });
  }
  lastConv = S.conv;
  mutable.syncSlash = syncSlash;
  renderPill();
}

let configListening = false;
// 在 initMonitors 之后调用：若同树有 #139 的 refreshConfig，它的监听先置 mutable.skillsStale，
// 这里再等它刷新完；本树没有时由 syncSlashConfig 自行等待/补拉。
export function initSlashSync() {
  if (configListening) return;
  configListening = true;
  if (typeof listen !== "function") return;
  listen("config", () => syncSlashConfig(false));
  listen("skills:changed", () => syncSlashConfig(true));
}
