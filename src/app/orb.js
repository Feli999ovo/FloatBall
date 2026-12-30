import { jellyDrivingHl } from "./jelly.js";
import { schedule } from "./stage.js";
import { body, invoke, listen, mutable, orb, orbScale, S } from "./state.js";

export let doneTimer;
let glance = null;

/* 原型 loop 里的 glance：右键菜单开着时，眼睛朝菜单中心偏 3px（睡着时不看） */
export function glanceAt(p) {
  const was = glance;
  glance = p;
  if (raf) {
    cancelAnimationFrame(raf);
    raf = 0;
  }
  if (!p) {
    if (was) {
      cur.ex = 0;
      cur.ey = 0;
      orb.style.setProperty("--lx", "0px");
      orb.style.setProperty("--ly", "0px");
    }
    return;
  }
  if (orb.className.includes("s-sleep")) return;
  const r = orb.getBoundingClientRect();
  const gx = p.x - (r.left + r.width / 2),
    gy = p.y - (r.top + r.height / 2),
    gd = Math.hypot(gx, gy) || 1;
  cur.ex = (gx / gd) * 3;
  cur.ey = (gy / gd) * 3;
  orb.style.setProperty("--lx", cur.ex.toFixed(1) + "px");
  orb.style.setProperty("--ly", cur.ey.toFixed(1) + "px");
}

// 只有右键「睡眠」保留原型的 1.2 秒宽限，免得挪开菜单就醒。自动睡眠一动即醒。
let manualSleepAt = null;

export function mood(name, ms, { automatic = false } = {}) {
  orb.className = orb.className.replace(/\bs-\w+/g, "").trim() + " s-" + name;
  manualSleepAt = name === "sleep" && !automatic ? Date.now() : null;
  clearTimeout(doneTimer);
  if (ms) doneTimer = setTimeout(() => mood("idle"), ms);
  follow();
}

export function poke() {
  orb.classList.remove("poke");
  void orb.offsetWidth;
  orb.classList.add("poke");
}

/* ───────── 眼睛跟随与高光视差（照原型 loop()） ─────────
   指针离球边 300px 以内时：眼睛朝指针偏 ±2.5px、高光反向偏 ±4px，强度在 240–300px 之间渐变、离球心 60px 内渐弱；
   好奇时眼睛按原型的老算法朝指针偏 6px（脸里 5 单位 ×1.2），球朝指针那边歪（lean = 横向距离 / 30，最多 ±8°）。
   这些像素都是原型 96 像素球上的，按球的实际大小等比缩（72 像素球 ×0.75）。
   睡着、展开、拖动、减少动态效果时回到正中。每帧向目标靠 12%（lean 10%）。
   收起时窗口只有小球大小，网页拿不到窗口外的鼠标，所以由 Rust 端读全局光标（cursor.rs），
   发 orb:cursor：相对窗口左上角的逻辑像素，和 clientX/clientY 同一个坐标系。 */
export const EYE = 2.5,
  HL = 4,
  CURIOUS = 6,
  RANGE = 300;
const P = { x: 0, y: 0, have: false },
  cur = { ex: 0, ey: 0, hx: 0, hy: 0, lean: 0 };
let raf = 0;

const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const calm = () =>
  document.documentElement.classList.contains("calm") || matchMedia("(prefers-reduced-motion: reduce)").matches;
// 喂食 / 吞入 / 消化 / 打嗝期间眼睛由喂食动画接管并保持回正，不让常规光标跟随覆盖 --lx/--ly
export const eating = () =>
  orb.classList.contains("s-feed") ||
  orb.classList.contains("gulp") ||
  orb.classList.contains("eat") ||
  orb.classList.contains("digest") ||
  orb.classList.contains("happy");

// 现在该偏多少（屏幕像素）
export function followTarget() {
  const t = { ex: 0, ey: 0, hx: 0, hy: 0, lean: 0 };
  const cls = orb.className;
  if (!P.have || S.open || !body.classList.contains("collapsed") || cls.includes("s-sleep") || calm()) return t;
  if (orb.classList.contains("dragging")) return t;
  const r = orb.getBoundingClientRect(),
    cx = r.left + r.width / 2,
    cy = r.top + r.height / 2,
    f = orbScale();
  const dx = P.x - cx,
    dy = P.y - cy,
    d = Math.hypot(dx, dy) || 1;
  const edge = Math.hypot(P.x - clamp(P.x, r.left, r.right), P.y - clamp(P.y, r.top, r.bottom));
  const prox = clamp((RANGE - edge) / 60, 0, 1) * clamp(d / 60, 0, 1);
  t.hx = -(dx / d) * HL * f * prox;
  t.hy = -(dy / d) * HL * f * prox;
  if (cls.includes("s-curious")) {
    const k = Math.min(d / 160, 1);
    t.ex = (dx / d) * CURIOUS * f * k;
    t.ey = (dy / d) * CURIOUS * f * k;
    t.lean = clamp(dx / 30, -8, 8);
  } else {
    t.ex = (dx / d) * EYE * f * prox;
    t.ey = (dy / d) * EYE * f * prox;
  }
  return t;
}

function paint() {
  orb.style.setProperty("--lx", cur.ex.toFixed(2) + "px");
  orb.style.setProperty("--ly", cur.ey.toFixed(2) + "px");
  if (!jellyDrivingHl()) {
    orb.style.setProperty("--hx", cur.hx.toFixed(2) + "px");
    orb.style.setProperty("--hy", cur.hy.toFixed(2) + "px");
  }
  orb.style.setProperty("--lean", cur.lean.toFixed(2));
}

function step() {
  raf = 0;
  if (glance || eating()) return;
  const t = followTarget(),
    jhl = jellyDrivingHl();
  let moving = false;
  for (const k of ["ex", "ey", "hx", "hy", "lean"]) {
    if (jhl && (k === "hx" || k === "hy")) {
      cur[k] = 0;
      if (Math.abs(t[k]) >= 0.02) moving = true;
      continue;
    }
    const diff = t[k] - cur[k];
    if (Math.abs(diff) < 0.02) cur[k] = t[k];
    else {
      cur[k] += diff * (k === "lean" ? 0.1 : 0.12);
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
  if (moved) {
    S.lastActive = Date.now();
    // 睡着时指针在屏幕上一动就醒（照原型）
    if (orb.classList.contains("s-sleep") && (manualSleepAt === null || S.lastActive - manualSleepAt > 1200)) {
      mood("idle");
    }
  }
  if (glance || eating()) return;
  P.x = x;
  P.y = y;
  P.have = true;
  follow();
}

// 告诉 Rust 什么时候读全局光标：收起且没在拖动时读；睡着时只需要知道动没动，读得更慢
let watching = "";
function syncWatch() {
  const on = body.classList.contains("collapsed") && !orb.classList.contains("dragging"),
    sleeping = on && orb.className.includes("s-sleep"),
    autoSleep = sleeping && manualSleepAt === null,
    key = on + "/" + sleeping + "/" + autoSleep;
  if (key === watching) return;
  watching = key;
  invoke("cursor_watch", autoSleep ? { on, sleeping, autoSleep } : { on, sleeping }).catch(() => {});
}

/* 眨眼（照原型 blink()）：每 3–6 秒看一次，待机、好奇、需要确认时眨 120ms */
function blink() {
  setTimeout(
    () => {
      if (/\bs-(idle|curious|confirm)\b/.test(orb.className) && !eating()) {
        const face = document.getElementById("face");
        if (!face.classList.contains("blink")) {
          face.classList.add("blink");
          setTimeout(() => face.classList.remove("blink"), 120);
        }
      }
      blink();
    },
    3000 + Math.random() * 3000,
  );
}

/* 思考的光点轨迹（照原型 loop() 里 state === "think" 那段）：倾斜 −0.32 弧度的椭圆，脸里半轴 18.33×6.67（80 单位，这里 ×0.9），
   角度匀速、1.6 秒一圈；点的大小 7/9 + 4/9·(sin a + 1)/2，前后遮挡 zIndex = round(f×10)×2（主点 +1）。
   原型每帧算，这里一次生成 72 步的 @keyframes：主点 orbit-m、拖尾 orbit-t，各颗只差延迟（第 i 颗错开 1/3 圈，第 j 个拖尾晚 0.2 弧度） */
export function orbitKeyframes(steps = 72) {
  const TC = Math.cos(-0.32),
    TS = Math.sin(-0.32),
    RX = 18.33 * 0.9,
    RY = 6.67 * 0.9;
  const kf = (main) => {
    let out = "";
    for (let n = 0; n <= steps; n++) {
      const a = (n / steps) * Math.PI * 2,
        ox = Math.cos(a) * RX,
        oy = Math.sin(a) * RY,
        f = (Math.sin(a) + 1) / 2;
      const x = ox * TC - oy * TS,
        y = ox * TS + oy * TC;
      out += `${((n / steps) * 100).toFixed(3)}%{transform:translate(${x.toFixed(2)}px,${y.toFixed(2)}px) scale(${(7 / 9 + (4 / 9) * f).toFixed(3)});z-index:${Math.round(f * 10) * 2 + (main ? 1 : 0)}}`;
    }
    return out;
  };
  let css = `@keyframes orbit-m{${kf(true)}}@keyframes orbit-t{${kf(false)}}`;
  for (let i = 0; i < 3; i++)
    for (let j = 3; j >= 0; j--) {
      const phase = i / 3 - (j * 0.2) / (Math.PI * 2); // 圈数
      css += `.s-think .orbit b:nth-child(${i * 4 + (4 - j)}){animation-delay:${(-(((phase % 1) + 1) % 1) * 1.6).toFixed(3)}s}`;
    }
  return css;
}

// 原型 index.html:2825 只在收起待机时睡；S.busy 不含切到后台的任务。
function canSleep() {
  return (
    !S.open &&
    !S.ctx &&
    !S.busy &&
    !S.sending &&
    !mutable.vc &&
    !mutable.morphing &&
    body.classList.contains("collapsed") &&
    orb.classList.contains("s-idle") &&
    !orb.matches(".dragging, .sharing, .need") &&
    !eating() &&
    !S.tasks.some((t) => t.st === "run")
  );
}

// 设置 → 外观：0 = 从不。保持原来的 5 秒检查上限，最后一次对齐空闲期限。
export function checkIdle() {
  const ms = S.cfg?.idle_ms ?? 60000;
  const remaining = ms - (Date.now() - S.lastActive);
  if (ms && remaining > 0) return Math.min(remaining, 5000);
  if (ms && canSleep()) mood("sleep", 0, { automatic: true });
  return 5000;
}

// 收起换窗 / 重排时，球会移回静止的鼠标下面。只看屏幕坐标，client 坐标会随窗口一起变。
let mouseX, mouseY, collapseHover;
export function rememberCollapsePointer() {
  collapseHover = mouseX === undefined ? null : { x: mouseX, y: mouseY, pending: false };
}

function trackMouse(e) {
  mouseX = e.screenX;
  mouseY = e.screenY;
  if (collapseHover && (mouseX !== collapseHover.x || mouseY !== collapseHover.y)) collapseHover = null;
}

function hoverMood() {
  if (S.open || S.busy || eating() || !orb.classList.contains("s-idle")) return;
  if (collapseHover) collapseHover.pending = true;
  else mood("curious");
}

export function initOrb() {
  /* ───────── 小球表情 ───────── */
  doneTimer = 0;
  const st = document.createElement("style");
  st.textContent = orbitKeyframes();
  document.head.appendChild(st);
  blink();
  let lastScreen;
  document.addEventListener("pointerdown", trackMouse, true);
  document.addEventListener("mousemove", (e) => {
    // 窗口移动也可能触发 mousemove，屏幕坐标不变不算操作。
    const moved = lastScreen
      ? e.screenX !== lastScreen.x || e.screenY !== lastScreen.y
      : !!(e.movementX || e.movementY);
    lastScreen = { x: e.screenX, y: e.screenY };
    const pending = collapseHover?.pending;
    trackMouse(e);
    // 假进入后指针在球内真动了，不会再有 mouseenter，补回这一次悬停。
    if (pending && !collapseHover && !e.buttons && orb.contains(e.target) && orb.classList.contains("s-idle"))
      hoverMood();
    pointer(e.clientX, e.clientY, moved);
  });
  const active = () => {
    S.lastActive = Date.now();
  };
  for (const type of ["pointerdown", "pointerup", "keydown", "wheel"]) {
    document.addEventListener(type, active, { capture: true, passive: true });
  }
  listen("orb:cursor", (e) => {
    const p = e.payload || {};
    if (typeof p.x === "number" && typeof p.y === "number") pointer(p.x, p.y, !!p.moved);
  });
  const sync = () => {
    syncWatch();
    schedule();
    follow();
  };
  new MutationObserver(sync).observe(body, { attributes: true, attributeFilter: ["class"] });
  new MutationObserver(sync).observe(orb, { attributes: true, attributeFilter: ["class"] });
  new MutationObserver(follow).observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });
  syncWatch();
  orb.addEventListener("mouseenter", (e) => {
    trackMouse(e);
    hoverMood();
  });
  orb.addEventListener("mouseleave", (e) => {
    trackMouse(e);
    if (collapseHover) collapseHover.pending = false;
    if (!S.open && orb.className.includes("s-curious")) mood("idle");
  });
  const poll = () => setTimeout(poll, checkIdle());
  poll();
}

/* ───────── 吃东西（截屏提问的缩略图、拖进来的文件）：盯着看 → 大口吞 → 消化、打嗝（原型 startFeed 的眼睛 + swallow） ─────────
   表情的样式（.s-feed / .gulp / .eat / .digest / .happy）和数值同 #80 的 feed.js / style.css，这里只管眼睛跟随和换表情的时间 */
const SW_D = 450, // 卡片飞进球心并缩小（原型 FLY 300 + SHRINK 150）
  SW_GULP = 800, // 大口吞
  SW_DIGEST = 600; // 消化 + 打嗝
let fv = null,
  fraf = 0,
  fex = 0,
  fey = 0;
// 原型 index.html:2669，脸上 9 / 6 单位 ×1.2。--lx/--ly 直接写屏幕像素。
export function feedGaze(d) {
  const scale = orbScale(),
    near = d < 140 * scale;
  return { near, amp: (near ? 9 : 6 * Math.min(d / (160 * scale), 1)) * 1.2 * scale };
}
function feedTick() {
  fraf = 0;
  if (!fv) return;
  const d = Math.hypot(fv.dx, fv.dy) || 1,
    { amp } = feedGaze(d);
  fex += ((fv.dx / d) * amp - fex) * 0.12;
  fey += ((fv.dy / d) * amp - fey) * 0.12;
  orb.style.setProperty("--lx", fex.toFixed(2) + "px");
  orb.style.setProperty("--ly", fey.toFixed(2) + "px");
  fraf = requestAnimationFrame(feedTick);
}
// v = 东西相对球心的位置 {dx, dy}（CSS 像素）；null 停止跟随、眼睛回正
export function feedLook(v) {
  if (!v) {
    fv = null;
    cancelAnimationFrame(fraf);
    fraf = 0;
    fex = fey = 0;
    if (raf) {
      cancelAnimationFrame(raf);
      raf = 0;
    }
    cur.ex = cur.ey = 0;
    orb.style.removeProperty("--lx");
    orb.style.removeProperty("--ly");
    return;
  }
  fv = v;
  if (!fraf) fraf = requestAnimationFrame(feedTick);
}
// 卡片开始往球心飞时调用；表情全部放完（约 1.85 秒）后返回
export function swallowFx() {
  feedLook(null);
  const face = document.getElementById("face");
  return new Promise((done) => {
    setTimeout(() => {
      mood("idle");
      orb.classList.add("gulp", "eat");
    }, SW_D);
    setTimeout(() => {
      orb.classList.remove("gulp");
      orb.classList.add("digest", "happy");
    }, SW_D + SW_GULP);
    setTimeout(
      () => {
        // 吞完眼睛直接回原位，不弹回去（原型 x-snap）
        face.classList.add("snap");
        orb.classList.remove("digest", "happy", "eat", "gulp");
        void face.offsetWidth;
        face.classList.remove("snap");
        done();
      },
      SW_D + SW_GULP + SW_DIGEST,
    );
  });
}
