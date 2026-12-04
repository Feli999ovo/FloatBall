import { ask, orb, S } from "./state.js";

export let doneTimer;

export function mood(name, ms) {
  orb.className = orb.className.replace(/\bs-\w+/g, "").trim() + " s-" + name;
  clearTimeout(doneTimer);
  if (ms)
    doneTimer = setTimeout(() => mood(S.open ? (document.activeElement === ask ? "listen" : "idle") : "idle"), ms);
}

export function poke() {
  orb.classList.remove("poke");
  void orb.offsetWidth;
  orb.classList.add("poke");
}

export function initOrb() {
  /* ───────── 小球表情 ───────── */
  doneTimer = 0;
  // 眼睛跟着鼠标（只在窗口范围内能拿到鼠标）
  document.addEventListener("mousemove", (e) => {
    S.lastActive = Date.now();
    if (orb.className.includes("s-sleep")) mood("idle");
    const r = orb.getBoundingClientRect();
    const dx = Math.max(-1, Math.min(1, (e.clientX - (r.left + r.width / 2)) / 160));
    const dy = Math.max(-1, Math.min(1, (e.clientY - (r.top + r.height / 2)) / 160));
    orb.style.setProperty("--lx", (dx * 3).toFixed(1) + "px");
    orb.style.setProperty("--ly", (dy * 2).toFixed(1) + "px");
  });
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

/* ───────── 吃东西（截屏提问的缩略图、拖进来的文件）：盯着看 → 大口吞 → 消化、打嗝（原型 startFeed 的眼睛 + swallow） ─────────
   表情的样式（.s-feed / .gulp / .eat / .digest / .happy）和数值同 #80 的 feed.js / style.css，这里只管眼睛跟随和换表情的时间 */
const SW_D = 450, // 卡片飞进球心并缩小（原型 FLY 300 + SHRINK 150）
  SW_GULP = 800, // 大口吞
  SW_DIGEST = 600; // 消化 + 打嗝
let fv = null,
  fraf = 0,
  fex = 0,
  fey = 0;
function feedTick() {
  fraf = 0;
  if (!fv) return;
  // 原型：近（140/96×72 ≈ 105 内）眼睛摆得大，远处摆幅随距离加到满；脸按 72 单位，摆幅 ×0.9
  const d = Math.hypot(fv.dx, fv.dy) || 1,
    near = d < 105,
    amp = near ? 8.1 : 5.4,
    k = near ? 1 : Math.min(d / 120, 1);
  fex += ((fv.dx / d) * amp * k - fex) * 0.12;
  fey += ((fv.dy / d) * amp * k - fey) * 0.12;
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
