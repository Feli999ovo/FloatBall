import { ask, body, invoke, listen, orb, S } from "./state.js";

export let doneTimer;

// 什么时候睡着的：刚睡下的 1.2 秒里指针动了不算（照原型 sleptAt），免得右键「睡眠」后挪开鼠标就醒
let sleptAt = 0;

export function mood(name, ms) {
  orb.className = orb.className.replace(/\bs-\w+/g, "").trim() + " s-" + name;
  if (name === "sleep") sleptAt = Date.now();
  clearTimeout(doneTimer);
  if (ms)
    doneTimer = setTimeout(() => mood(S.open ? (document.activeElement === ask ? "listen" : "idle") : "idle"), ms);
  follow();
}

export function poke() {
  orb.classList.remove("poke");
  void orb.offsetWidth;
  orb.classList.add("poke");
}

/* ───────── 眼睛跟随与高光视差（照原型 loop()） ─────────
   指针离球边 300px 以内时：眼睛朝指针偏 ±2.5px、高光反向偏 ±4px，强度在 240–300px 之间渐变、离球心 60px 内渐弱；
   好奇时眼睛按原型的老算法朝指针偏 5px。睡着、展开、拖动、减少动态效果时回到正中。每帧向目标靠 12%。
   收起时窗口只有 96×96，网页拿不到窗口外的鼠标，所以由 Rust 端读全局光标（cursor.rs），
   发 orb:cursor：相对窗口左上角的逻辑像素，和 clientX/clientY 同一个坐标系。 */
export const EYE = 2.5,
  HL = 4,
  RANGE = 300;
const P = { x: 0, y: 0, have: false },
  cur = { ex: 0, ey: 0, hx: 0, hy: 0 };
let raf = 0;

const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const calm = () =>
  document.documentElement.classList.contains("calm") || matchMedia("(prefers-reduced-motion: reduce)").matches;

// 现在该偏多少（屏幕像素）
export function followTarget() {
  const t = { ex: 0, ey: 0, hx: 0, hy: 0 };
  const cls = orb.className;
  if (!P.have || S.open || !body.classList.contains("collapsed") || cls.includes("s-sleep") || calm()) return t;
  if (orb.classList.contains("dragging")) return t;
  const r = orb.getBoundingClientRect(),
    cx = r.left + r.width / 2,
    cy = r.top + r.height / 2;
  const dx = P.x - cx,
    dy = P.y - cy,
    d = Math.hypot(dx, dy) || 1;
  const edge = Math.hypot(P.x - clamp(P.x, r.left, r.right), P.y - clamp(P.y, r.top, r.bottom));
  const prox = clamp((RANGE - edge) / 60, 0, 1) * clamp(d / 60, 0, 1);
  t.hx = -(dx / d) * HL * prox;
  t.hy = -(dy / d) * HL * prox;
  if (cls.includes("s-curious")) {
    const k = Math.min(d / 160, 1);
    t.ex = (dx / d) * 5 * k;
    t.ey = (dy / d) * 5 * k;
  } else {
    t.ex = (dx / d) * EYE * prox;
    t.ey = (dy / d) * EYE * prox;
  }
  return t;
}

function paint() {
  orb.style.setProperty("--lx", cur.ex.toFixed(2) + "px");
  orb.style.setProperty("--ly", cur.ey.toFixed(2) + "px");
  orb.style.setProperty("--hx", cur.hx.toFixed(2) + "px");
  orb.style.setProperty("--hy", cur.hy.toFixed(2) + "px");
}

function step() {
  raf = 0;
  const t = followTarget();
  let moving = false;
  for (const k of ["ex", "ey", "hx", "hy"]) {
    const diff = t[k] - cur[k];
    if (Math.abs(diff) < 0.02) cur[k] = t[k];
    else {
      cur[k] += diff * 0.12;
      moving = true;
    }
  }
  paint();
  if (moving) raf = requestAnimationFrame(step); // 到位就停，不空转
}

export function follow() {
  if (!raf && orb) raf = requestAnimationFrame(step);
}

// 指针位置（窗口内的 mousemove 或 Rust 发来的全局光标）。moved = 真的动了（Rust 刚开始读时的第一下不算）
export function pointer(x, y, moved) {
  P.x = x;
  P.y = y;
  P.have = true;
  if (moved) {
    S.lastActive = Date.now();
    // 睡着时指针在屏幕上一动就醒（照原型）
    if (orb.className.includes("s-sleep") && Date.now() - sleptAt > 1200) mood("idle");
  }
  follow();
}

// 告诉 Rust 什么时候读全局光标：收起且没在拖动时读；睡着时只需要知道动没动，读得更慢
let watching = "";
function syncWatch() {
  const on = body.classList.contains("collapsed") && !orb.classList.contains("dragging"),
    sleeping = on && orb.className.includes("s-sleep"),
    key = on + "/" + sleeping;
  if (key === watching) return;
  watching = key;
  invoke("cursor_watch", { on, sleeping }).catch(() => {});
}

export function initOrb() {
  /* ───────── 小球表情 ───────── */
  doneTimer = 0;
  document.addEventListener("mousemove", (e) => pointer(e.clientX, e.clientY, true));
  listen("orb:cursor", (e) => {
    const p = e.payload || {};
    if (typeof p.x === "number" && typeof p.y === "number") pointer(p.x, p.y, !!p.moved);
  });
  const sync = () => {
    syncWatch();
    follow();
  };
  new MutationObserver(sync).observe(body, { attributes: true, attributeFilter: ["class"] });
  new MutationObserver(sync).observe(orb, { attributes: true, attributeFilter: ["class"] });
  new MutationObserver(follow).observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });
  syncWatch();
  orb.addEventListener("mouseenter", () => {
    if (!S.open && !S.busy && /s-(idle|sleep)/.test(orb.className)) mood("curious");
  });
  orb.addEventListener("mouseleave", () => {
    if (!S.open && orb.className.includes("s-curious")) mood("idle");
  });
  // 没动静一段时间就睡觉（设置 → 外观「空闲多久后睡觉」，0 = 从不）
  setInterval(() => {
    const ms = S.cfg ? S.cfg.idle_ms : 600000;
    if (ms && !S.open && !S.busy && !orb.className.includes("s-sleep") && Date.now() - S.lastActive > ms) mood("sleep");
  }, 5000);
}
