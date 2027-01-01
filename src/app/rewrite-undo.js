import { $, S, invoke } from "./state.js";
import { toast } from "./toast.js";

const MAX_STACK = 10;
const UNDO_MS = 6000;
const bound = new WeakMap();

let bar, barMsg, barBtn, barKbd;
let ready = false;
const stack = [];
let active = null;
let paused = false;
let pausedLeft = 0;
let plainTimer = 0;
let keepalive = 0;

export function bindRewriteMessage(msg, raw) {
  if (!msg) return null;
  const rewrite =
    raw && raw.supported === true && Number.isSafeInteger(raw.requestId)
      ? { supported: true, requestId: raw.requestId, expiresInMs: Number(raw.expiresInMs) || 0 }
      : { supported: false, message: (raw && raw.message) || "这个系统或控件暂不支持安全替换原文" };
  bound.set(msg, rewrite);
  return rewrite;
}

export function rewriteForMessage(msg) {
  return msg ? bound.get(msg) || null : null;
}

export function addRewriteAction(meta, rewrite, out) {
  if (!rewrite) return;
  const hint = (text) => {
    const s = document.createElement("span");
    s.className = "rw-hint";
    s.textContent = text;
    meta.appendChild(s);
  };
  if (rewrite.supported !== true || !Number.isSafeInteger(rewrite.requestId)) {
    hint(rewrite.message || "这个系统或控件暂不支持安全替换原文");
    return;
  }
  const candidate = String(out || "").trim();
  if (!candidate) {
    hint("改写结果为空，没法替换原文");
    return;
  }
  if (hasControlOrTooLong(candidate)) {
    hint("改写结果跨行或太长，暂不支持直接替换，可复制使用");
    return;
  }
  const button = document.createElement("button");
  button.type = "button";
  button.className = "rw-replace";
  button.textContent = "替换原文";
  button.addEventListener("click", () => clickReplace(button, rewrite, candidate));
  meta.appendChild(button);
}

export function initRewriteUndo() {
  if (ready) return;
  ready = true;
  bar = $("#undoToast");
  barMsg = $("#undoMsg");
  barBtn = $("#undoBtn");
  barKbd = $("#undoKbd");
  if (!bar) return;
  barKbd.textContent = S.cfg?.platform === "macos" ? "⌘Z" : "Ctrl+Z";
  barBtn.addEventListener("click", () => {
    const entry = stack[stack.length - 1];
    if (entry && active === entry && !entry.dead) undoEntry(entry);
  });
  bar.addEventListener("pointerenter", pauseCountdown);
  bar.addEventListener("pointerleave", resumeCountdown);
  document.addEventListener("keydown", onKeydown);
}

const errText = (e) => (typeof e === "string" ? e : e?.message || String(e));

function hasControlOrTooLong(text) {
  if (text.length > 40000) return true;
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    if (c < 0x20 || c === 0x7f) return true;
  }
  return false;
}

function showBar() {
  if (!bar) return;
  bar.hidden = false;
  bar.classList.add("on");
}

function hideBar() {
  clearTimeout(plainTimer);
  plainTimer = 0;
  if (!bar) return;
  bar.hidden = true;
  bar.classList.remove("on", "x-ut-plain");
  barBtn.hidden = false;
  barKbd.hidden = false;
}

function showPlain(msg) {
  clearTimeout(plainTimer);
  stopKeepalive();
  paused = false;
  active = null;
  if (!bar) return;
  barMsg.textContent = msg;
  barBtn.hidden = true;
  barKbd.hidden = true;
  bar.classList.add("x-ut-plain");
  showBar();
  plainTimer = setTimeout(() => {
    if (bar.classList.contains("x-ut-plain")) hideBar();
  }, 2000);
}

function showUndoBar(entry) {
  if (active && active !== entry && !active.dead) {
    stopKeepalive();
    if (paused) {
      const left = Math.max(800, pausedLeft);
      active.expiresAt = performance.now() + left;
      invoke("sel_extend_undo", { undoId: active.undoId, remainingMs: Math.round(left) }).catch(() => {});
      schedule(active, left);
    }
    paused = false;
  }
  clearTimeout(plainTimer);
  plainTimer = 0;
  active = entry;
  paused = false;
  if (!bar) return;
  barMsg.textContent = "已替换原文";
  barBtn.hidden = false;
  barKbd.hidden = false;
  barKbd.textContent = S.cfg?.platform === "macos" ? "⌘Z" : "Ctrl+Z";
  bar.classList.remove("x-ut-plain");
  showBar();
}

function schedule(entry, ms) {
  clearTimeout(entry.timer);
  entry.timer = setTimeout(() => expireEntry(entry), Math.max(0, ms));
}

function removeEntry(entry) {
  const i = stack.indexOf(entry);
  if (i >= 0) stack.splice(i, 1);
}

function stopKeepalive() {
  clearInterval(keepalive);
  keepalive = 0;
}

function syncButtons() {
  const top = stack.length ? stack[stack.length - 1] : null;
  for (const entry of stack) {
    const b = entry.button;
    if (!b) continue;
    const live = entry === top && !entry.dead;
    b.textContent = "已替换 · 撤销";
    b.disabled = !live;
    b.title = live ? "" : "之后又改过这行";
  }
}

function killEntry(entry) {
  entry.dead = true;
  clearTimeout(entry.timer);
  entry.timer = 0;
  if (entry.button) {
    entry.button._rewriteUndo = null;
    entry.button.disabled = true;
    entry.button.textContent = "已替换 · 撤销";
    entry.button.title = "之后又改过这行";
  }
  if (active === entry) {
    stopKeepalive();
    paused = false;
    active = null;
    hideBar();
  }
}

function expireEntry(entry) {
  if (!entry || entry.dead) return;
  entry.dead = true;
  clearTimeout(entry.timer);
  entry.timer = 0;
  removeEntry(entry);
  if (entry.button) {
    entry.button._rewriteUndo = null;
    entry.button.disabled = true;
    entry.button.textContent = "已替换";
    entry.button.title = "撤销已过期";
  }
  if (active === entry) {
    stopKeepalive();
    paused = false;
    active = null;
    hideBar();
  }
  syncButtons();
}

function pauseCountdown() {
  if (!active || active.dead || paused || bar?.classList.contains("x-ut-plain")) return;
  paused = true;
  clearTimeout(active.timer);
  active.timer = 0;
  pausedLeft = Math.max(800, active.expiresAt - performance.now());
  const entry = active;
  const refresh = () =>
    invoke("sel_extend_undo", { undoId: entry.undoId, remainingMs: 60000 }).catch(() => {});
  refresh();
  clearInterval(keepalive);
  keepalive = setInterval(refresh, 20000);
}

function resumeCountdown() {
  if (!active || !paused) return;
  paused = false;
  stopKeepalive();
  const entry = active;
  const left = Math.max(800, pausedLeft);
  entry.expiresAt = performance.now() + left;
  invoke("sel_extend_undo", { undoId: entry.undoId, remainingMs: Math.round(left) }).catch(() => {});
  schedule(entry, left);
}

function clickReplace(button, rewrite, candidate) {
  const entry = button._rewriteUndo;
  if (entry) {
    if (!entry.dead && entry === stack[stack.length - 1]) undoEntry(entry);
    return;
  }
  if (button.disabled) return;
  button.disabled = true;
  button.textContent = "正在替换…";
  invoke("sel_replace", { requestId: rewrite.requestId, candidate })
    .then((res) => {
      const undoId = Number(res?.undoId ?? res?.undo_id);
      const expires = Number(res?.expiresInMs ?? res?.expires_in_ms) || UNDO_MS;
      if (!Number.isSafeInteger(undoId) || undoId <= 0) throw new Error("替换结果无效");
      const newEntry = {
        undoId,
        button,
        expiresAt: performance.now() + expires,
        timer: 0,
        dead: false,
        busy: false,
      };
      button._rewriteUndo = newEntry;
      stack.push(newEntry);
      while (stack.length > MAX_STACK) killEntry(stack.shift());
      syncButtons();
      schedule(newEntry, expires);
      showUndoBar(newEntry);
    })
    .catch((e) => {
      const text = errText(e);
      button.disabled = true;
      button.textContent = "替换原文";
      button.title = text;
      toast(text);
    });
}

function undoEntry(entry) {
  if (!entry || entry.dead || entry.busy || entry !== stack[stack.length - 1]) return;
  entry.busy = true;
  clearTimeout(entry.timer);
  entry.timer = 0;
  if (active === entry) {
    stopKeepalive();
    paused = false;
  }
  const button = entry.button;
  if (button) {
    button.disabled = true;
    button.textContent = "正在撤销…";
  }
  invoke("sel_undo_replace", { undoId: entry.undoId })
    .then(() => {
      removeEntry(entry);
      if (button) {
        button._rewriteUndo = null;
        button.disabled = true;
        button.textContent = "替换原文";
        button.title = "这次替换已撤销；需要重新划词改写";
      }
      if (active === entry) active = null;
      syncButtons();
      showPlain("已撤销");
    })
    .catch((e) => {
      entry.dead = true;
      removeEntry(entry);
      if (button) {
        button._rewriteUndo = null;
        button.disabled = true;
        button.textContent = "替换原文";
        button.title = errText(e);
      }
      if (active === entry) {
        active = null;
        hideBar();
      }
      syncButtons();
      toast(errText(e));
    });
}

function onKeydown(e) {
  if (!(e.metaKey || e.ctrlKey) || e.shiftKey || e.altKey || (e.key || "").toLowerCase() !== "z" || e.isComposing)
    return;
  const a = document.activeElement;
  if (a && (a.tagName === "INPUT" || a.tagName === "TEXTAREA" || a.isContentEditable)) return;
  const top = stack[stack.length - 1];
  if (!top || top.dead) return;
  e.preventDefault();
  undoEntry(top);
}
