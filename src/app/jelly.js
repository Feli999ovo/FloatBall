import { jslog, mutable, orb, PAD, S } from "./state.js";

// 临时诊断（录制后删）
const DBG = { t0: 0, back: 0, tr: 0, s: [] };

/* ───────── 拖动弹性（照原型 design-reference/index.html 的动画循环）─────────
   拖动时：按速度沿运动方向拉长、垂直方向变窄（弹簧跟随，有过冲），高光按速度反向滞后；
   松手吸边后：落定晃动（scaleX / scaleY 反相，4%、650ms、约 2.5 周、指数衰减，贴边时以平边为支点）。
   速度来自程序的拖动线程（orb-drag 事件：逻辑像素位移 + 间隔毫秒）。
   原型的弹簧和速度平滑是按帧写的（60Hz 下调的参数），这里固定按 60Hz 的步长推进，
   高刷屏（120/144Hz）上手感和原型一样，渲染时在两步之间插值。
   减少动态效果（设置或系统）：不拉伸、不晃动、高光不滞后。 */

const STEP = 1000 / 60;
// 玻璃球图的可见半径占小球边长的比例（orb.png 360px 里不透明部分 4–354）、呼吸动画最大放大 1.025
const R_VIS = 0.486,
  BREATH = 1.025;

let jel,
  RM,
  raf = 0,
  last = 0,
  acc = 0,
  st = 0,
  sv = 0,
  stPrev = 0,
  ang = 0,
  hx = 0,
  hy = 0,
  hxPrev = 0,
  hyPrev = 0,
  wob = 0,
  drag = null;

const clamp = (v, a, b) => Math.max(a, Math.min(b, v));

export function calm() {
  return !!(S.cfg && S.cfg.calm) || (RM && RM.matches);
}

// 按下小球：停掉还在进行的落定晃动（原型 pointerdown 时 wob = 0）
export function jellyGrab() {
  wob = 0;
}

// 越过 4 像素开始拖动。firsts：程序报来的越过那一步（从按下点、按下时刻算起，带它在网页时间轴上的时刻 t），
// 和原型一样算进第一次速度（原型 drag.px / drag.t 记的是按下时的位置和时间）。t0：越过的时刻。
// 程序几毫秒内就报来（见 src-tauri/src/orb_drag.rs），松手也由程序报；弹簧从 t0 算起，补跑报来之前的这几毫秒，
// 拖动在弹簧里和实际一样长，松手时弹簧所处的相位和原型相同
export function jellyDragStart(firsts, t0) {
  const now = performance.now();
  drag = { vx: 0, vy: 0, t: now, dx: 0, dy: 0, dt: 0, q: [] };
  const back = t0 > now - 120 && t0 < now ? now - t0 : 0;
  DBG.t0 = t0;
  DBG.back = now - t0;
  DBG.s = [];
  DBG.f = (firsts || []).map((p) => [Math.round(p.dx), Math.round(p.dt)]);
  for (const p of firsts || []) jellySample(p, p.t);
  if (raf) acc += back;
  else {
    kick();
    acc = back;
  }
}

// 一步移动（逻辑像素、毫秒）。带时刻 t 的（程序报来读到光标的时刻）进到 t 所在的那一步；
// 没有 t 的先攒着，下一个 60Hz 步里当作一次 pointermove 用
export function jellySample(p, t) {
  if (!drag || !p) return;
  if (t !== undefined) drag.q.push({ dx: +p.dx || 0, dy: +p.dy || 0, dt: +p.dt || 0, t });
  else {
    drag.dx += +p.dx || 0;
    drag.dy += +p.dy || 0;
    drag.dt += +p.dt || 0;
    drag.t = performance.now();
  }
}

// 松手：形变弹回 0；吸边后的落定晃动
export function jellyRelease(settled) {
  if (drag && DBG.t0) {
    DBG.tr = performance.now();
    setTimeout(() => {
      const r = DBG.tr;
      jslog(
        `DRAGDBG ${JSON.stringify({ t0: Math.round(DBG.t0 - r), back: Math.round(DBG.back), f: DBG.f, s: DBG.s.filter((x) => x[0] < r + 900).map((x) => [Math.round(x[0] - r), +x[1].toFixed(3), +x[2].toFixed(3)]) })}`,
      );
      DBG.t0 = 0;
    }, 1000);
  }
  drag = null;
  if (settled && !calm() && !S.open) wob = performance.now();
  kick();
}

// 展开 / 收起走到头时的落定晃动（原型形变时间轴走完后 settle()）
export function jellyWobble() {
  if (calm()) return;
  wob = performance.now();
  kick();
}

// 展开 / 收起的那一下（原型 expand() 里 sv += 0.06、collapse() 里 sv += 0.07，ang = 0）：
// 弹簧被横向踢一下，和形变时间轴的压扁叠在一起 —— 约 50–80ms 到峰值（宽 +9%），250ms 内弹回
export function jellyKick(dv) {
  if (calm()) return;
  ang = 0;
  sv += dv;
  const fresh = !raf;
  kick();
  // 原型的动画循环每帧走一步，点下去的下一帧就有这一下；这里按 60Hz 攒步，刚起的循环第一帧常攒不满一步，
  // 弹簧要晚一帧（真机录制和原型并排时看得出）：先记上一步，第一帧就走
  if (fresh) last -= STEP;
}

// 这一刻弹簧的形变量（胶囊收起时跟着压扁，见 morph.js）
export const jellyNow = () => st;

export function jellyState() {
  return { st, sv, ang, hx, hy, wob, drag: !!drag };
}

function kick() {
  if (raf) return;
  last = performance.now();
  acc = 0;
  raf = requestAnimationFrame(loop);
}

// 原型一帧的计算（速度平滑、弹簧、高光缓动）
function step(now) {
  stPrev = st;
  hxPrev = hx;
  hyPrev = hy;
  const quiet = calm() || S.open;
  while (drag && drag.q.length && drag.q[0].t <= now + 0.5) {
    const p = drag.q.shift();
    drag.dx += p.dx;
    drag.dy += p.dy;
    drag.dt += p.dt;
    drag.t = p.t;
  }
  if (drag && drag.dt > 0) {
    const dt = Math.max(drag.dt, 1);
    drag.vx = drag.vx * 0.6 + (drag.dx / dt) * 0.4;
    drag.vy = drag.vy * 0.6 + (drag.dy / dt) * 0.4;
    drag.dx = drag.dy = drag.dt = 0;
  }
  // 高光：拖动时按速度反向滞后 ±5px（80ms 内有新的一步才算在动）
  let thx = 0,
    thy = 0;
  if (drag && !quiet) {
    const fresh = now - drag.t < 80;
    thx = fresh ? clamp(-drag.vx * 4, -5, 5) : 0;
    thy = fresh ? clamp(-drag.vy * 4, -5, 5) : 0;
  }
  hx += (thx - hx) * 0.12;
  hy += (thy - hy) * 0.12;
  // 速度拉伸：目标 = min(|v|·0.12, 0.28)，方向 = 速度方向；弹簧 sv = (sv + (目标 − st)·0.18)·0.78
  const target = drag && !quiet ? Math.min(Math.hypot(drag.vx, drag.vy) * 0.12, 0.28) : 0;
  if (drag && target > 0.02) ang = Math.atan2(drag.vy, drag.vx);
  sv = (sv + (target - st) * 0.18) * 0.78;
  st += sv;
  if (DBG.t0) DBG.s.push([now, st, drag ? Math.hypot(drag.vx, drag.vy) : -1]);
}

// 窗口四周只有 PAD 宽的透明边：过冲的峰值超出时柔和地压一下，不让玻璃被窗口边裁掉
function fit(v) {
  // 小球边长 = 窗口边长 − 两边留白（不读 offsetWidth：展开那一帧样式刚改过，读它会多排一次版）
  const size = mutable.SMALL - PAD * 2,
    half = mutable.SMALL / 2 - 0.5;
  const lim = half / (size * R_VIS * BREATH) - 1,
    knee = lim - 0.05;
  if (v <= knee) return v;
  return knee + (lim - knee) * Math.tanh((v - knee) / (lim - knee));
}

function render(now, k) {
  const s = fit(stPrev + (st - stPrev) * k),
    x = hxPrev + (hx - hxPrev) * k,
    y = hyPrev + (hy - hyPrev) * k;
  orb.style.setProperty("--hx", x.toFixed(2) + "px");
  orb.style.setProperty("--hy", y.toFixed(2) + "px");
  // 落定晃动：作为最外层变换；贴边时以平边（距中心 0.4 个小球）为支点，平边不离开屏幕边
  let w = "";
  if (wob) {
    const u = (now - wob) / 650;
    if (u >= 1) wob = 0;
    else {
      const a = 0.04 * Math.exp(-4.6 * u) * Math.sin(2 * Math.PI * 2.5 * u);
      const p = orb.classList.contains("docked")
        ? (orb.dataset.edge === "r" ? 1 : -1) * 0.4 * (orb.offsetWidth || 72)
        : 0;
      w = `translate(${p}px,0) scale(${1 + a},${1 - a}) translate(${-p}px,0) `;
    }
  }
  jel.style.transform = w + `rotate(${ang}rad) scale(${1 + s},${1 - s * 0.6}) rotate(${-ang}rad)`;
}

function loop(now) {
  raf = 0;
  acc += Math.min(now - last, 100);
  last = now;
  let n = 0;
  while (acc >= STEP && n < 10) {
    acc -= STEP;
    step(now - acc);
    n++;
  }
  if (acc >= STEP) acc = 0;
  const idle =
    !drag && !wob && Math.abs(st) < 5e-4 && Math.abs(sv) < 5e-4 && Math.abs(hx) < 0.02 && Math.abs(hy) < 0.02;
  if (idle) {
    st = sv = stPrev = hx = hy = hxPrev = hyPrev = 0;
    jel.style.transform = "";
    orb.style.removeProperty("--hx");
    orb.style.removeProperty("--hy");
    return;
  }
  render(now, acc / STEP);
  raf = requestAnimationFrame(loop);
}

export function initJelly() {
  jel = orb.querySelector(".jelly");
  RM = matchMedia("(prefers-reduced-motion: reduce)");
}
