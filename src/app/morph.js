import { calm, jellyNow, jellyWobble } from "./jelly.js";
import { lensCore } from "./lens.js";
import { $, body, CAP_H, CAP_W, mutable, ORB_SIZE, orb } from "./state.js";

/* ───────── 展开 / 收起的形变（照原型 design-reference/index.html 的形变时间轴 T，约 2318、2543–2570、2705–2760 行）─────────
   T 是毫秒，0 = 球，900 = 胶囊：
     0–250   压扁（整块 scale(1 + 0.14q, 1 − 0.16q)，q = sin(πT/250)）+ 腮红，眼睛眯成 ^^
     250–550 球横向拉伸（宽到胶囊起始宽 0.55·288、高压到胶囊高 74，二次缓入缓出），430–550 交叉淡入胶囊（120ms）
     550–900 胶囊带过冲弹到全宽（back 曲线），眼睛跟着胶囊左端、缩到胶囊里的大小
     250–900 玻璃的暗心按 ease 淡到 0（原型 coreK，球的材质 → 清透胶囊），看得见的是 250–550 球拉伸时由暗心渐清
   展开按 1 倍速正放（900ms），收起按 1.5 倍速倒放（600ms）；中途反向就从当前 T 接着走。走到头后照原型落定晃动一下。
   往左长（小球在屏幕右半边）时以右端为锚，往右长以左端为锚。减少动态效果时直接跳到头。
   两条路径共用：改真窗口（默认）时 window.js 的 expand / collapse 调 morphTo；舞台窗口（FLOATBALL_STAGE_V2=1）时 changeStage 调 morph，
   每帧再把版面告诉程序（paint）。两条路径往左长时都照原型：胶囊以右端为锚往左长，小球（眼睛）跟着胶囊左端走、停在左端圆帽里
   （#88 的舞台原来是镜像胶囊、小球留在右端，和原型不一致，已改掉）。
   程序的结构和原型不同（胶囊是 #bar 里单独的 .cap，球的底和玻璃是 .body / .glass），这里每帧把同样的数值写到对应的元素上；
   走到头后去掉这些行内样式，交给 CSS 的展开 / 收起终态（两者数值相同，不会跳）。 */

const T_END = 900,
  RATE_IN = 1,
  RATE_OUT = -1.5;
// 眼睛按 72 单位画（style.css .eye 9.07×21.17，两眼中心 (36, 33.755)），.face 再整体乘 k = S/72。
// 胶囊里照原型 8×18：缩放 = 8/9.07 ÷ k、18/21.17 ÷ k（= style.css 展开终态的 --fx / --fy）；两眼中心落到胶囊竖直中线上
export const EYE_W = 9.07,
  EYE_H = 21.17,
  EYE_CX = 36,
  EYE_CY = 33.755;
export const eyeK = (S) => [8 / EYE_W / (S / 72), 18 / EYE_H / (S / 72)];

const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const ease = (u) => (u < 0.5 ? 2 * u * u : 1 - (-2 * u + 2) ** 2 / 2);
const back = (u) => 1 + 2.4 * (u - 1) ** 3 + 1.4 * (u - 1) ** 2;
const v0 = (t) => clamp((t - 550) / 350, 0, 1);

export const M = { T: 0, anim: null, dir: 1 };
// 舞台窗口里的进度（0 球 … 1 胶囊），stage.js 量版面时用
export let progress = 0;
let raf = 0,
  els = null,
  wob = 0,
  wobRaf = 0,
  painter = null;

function parts() {
  if (els) return els;
  els = {
    bar: $("#bar"),
    cap: $("#bar .cap"),
    shape: [orb.querySelector(".shade"), orb.querySelector(".body"), orb.querySelector(".glass")],
    breath: orb.querySelector(".breath"),
    face: $("#face"),
  };
  return els;
}

// 这一帧的数值（导出给测试核对曲线）
export function frameAt(T, S, dir) {
  const Wt = CAP_W,
    moving = T > 0;
  const q = T < 250 ? Math.sin((Math.PI * T) / 250) : 0;
  const cw0 = Wt * 0.55,
    v = v0(T),
    cw = v > 0 ? Wt * (0.55 + 0.45 * back(v)) : S;
  // 原型：球（96）横向拉到胶囊起始宽 cw0、纵向压到胶囊高 74（sy → 0.8，乘上 0.97 正好 74/96），交叉淡入时两者外形一样。
  // 胶囊照原型定死 74 高，小球大小可调（默认 96），所以纵向压到 74 / (0.97·S)：球 96 时正好是原型的 0.8，72 时略微拉高到 74
  const e1 = ease(clamp((T - 250) / 300, 0, 1)),
    sx = 1 + (cw0 / (1.02 * S) - 1) * e1,
    sy = 1 + (CAP_H / (0.97 * S) - 1) * e1;
  const xf = clamp((T - 430) / 120, 0, 1),
    mm = 1 - (1 - v) ** 3;
  // 眼睛跟着玻璃左端：往左长时，球拉伸后的左端 → 胶囊起始宽的左端（交叉淡入时插值）；之后小球本身就在胶囊左端，
  // 胶囊弹开时两眼中心随 mm 挪到左端圆帽中心（原型 37 = 胶囊高 / 2；小球中心在 S / 2）
  const oEdge = S - S * sx,
    cEdge = S - cw0,
    cap = (CAP_H / 2 - S / 2) * mm;
  const fdx = (moving && dir < 0 && v === 0 ? oEdge + (cEdge - oEdge) * xf : 0) + cap;
  const [EKX, EKY] = eyeK(S);
  return {
    moving,
    q,
    gw: v > 0 ? cw : S,
    capW: v > 0 ? null : cw0,
    sx,
    sy,
    xf,
    kx: 1 - (1 - EKX) * mm,
    ky: 1 - (1 - EKY) * mm,
    fdx,
    // 两眼中心（72 单位里 33.755）落到小球 / 胶囊的竖直中线（36）
    fdy: (EYE_CX - EYE_CY) * (S / 72) * mm,
    squint: moving && T < 550,
    // 原型 coreK：球的暗心 1 → 胶囊的清透 0（T 250–900，收起时同一曲线倒放）
    core: 1 - ease(clamp((T - 250) / 650, 0, 1)),
  };
}

// 现在胶囊（#bar）该多宽：舞台按它摆 #bar 的位置（往左长时右端不动）
export function barWidth() {
  if (!M.anim && !body.classList.contains("morph")) return M.T >= T_END ? CAP_W : orb.offsetWidth || ORB_SIZE;
  return frameAt(M.T, orb.offsetWidth || ORB_SIZE, M.dir).gw;
}

function apply() {
  const e = parts(),
    S = orb.offsetWidth || ORB_SIZE,
    dir = M.dir,
    f = frameAt(M.T, S, dir),
    right = dir < 0,
    org = right ? "100% 50%" : "0 50%";
  progress = M.T / T_END;
  e.bar.style.width = f.gw + "px";
  e.cap.style.opacity = String(f.xf);
  // 原型的展开 / 收起那一下弹簧形变作用在整块玻璃上：球由 jelly.js 压，看得见的胶囊在这里跟着压（以不动的那一端为支点）
  const st = f.xf > 0 ? jellyNow() : 0;
  e.cap.style.transform = Math.abs(st) > 1e-4 ? `scale(${1 + st},${1 - st * 0.6})` : "";
  e.cap.style.transformOrigin = org;
  if (f.capW != null) {
    e.cap.style.width = f.capW + "px";
    e.cap.style.left = right ? "auto" : "0";
    e.cap.style.right = right ? "0" : "auto";
  } else e.cap.style.width = e.cap.style.left = e.cap.style.right = "";
  // 原型 oimg：动起来时球的玻璃按 (1.02·sx, 0.97·sy) 缩放（暗底、折射层照抄同一个），压扁一开始就略扁
  for (const el of e.shape) {
    el.style.opacity = String(1 - f.xf);
    el.style.transform = f.moving ? `scale(${1.02 * f.sx},${0.97 * f.sy})` : "";
    el.style.transformOrigin = org;
  }
  e.breath.style.transform = f.q ? `scale(${1 + 0.14 * f.q},${1 - 0.16 * f.q})` : "";
  orb.style.setProperty("--fx", f.kx.toFixed(4));
  orb.style.setProperty("--fy", f.ky.toFixed(4));
  orb.style.setProperty("--fdx", f.fdx.toFixed(2) + "px");
  orb.style.setProperty("--fdy", f.fdy.toFixed(2) + "px");
  orb.style.setProperty("--core", f.core.toFixed(3));
  e.face.classList.toggle("squint", f.squint);
  lensCore(f.core, f.xf);
  painter?.();
}

// 走到头：去掉行内样式，交给 CSS 终态
function clear() {
  const e = parts();
  progress = M.T / T_END;
  e.bar.style.width = "";
  for (const k of ["opacity", "width", "left", "right", "transform", "transformOrigin"]) e.cap.style[k] = "";
  for (const el of e.shape) el.style.opacity = el.style.transform = el.style.transformOrigin = "";
  e.breath.style.transform = "";
  for (const k of ["--fx", "--fy", "--fdx", "--fdy", "--core"]) orb.style.removeProperty(k);
  e.face.classList.remove("squint");
  body.classList.remove("morph");
  lensCore(null);
}

// 落定晃动（原型 settle → wob）：scaleX / scaleY 反相，4%、650ms 内约 2.5 周、指数衰减。
// 球由 jelly.js 晃（和拖动落定同一个）；展开后的胶囊在这里晃
function wobble(open) {
  if (calm()) return;
  jellyWobble();
  if (!open) return;
  wob = performance.now();
  const cap = parts().cap;
  cap.style.transformOrigin = M.dir < 0 ? "100% 50%" : "0 50%"; // 原型展开后的晃动以不动的那一端为支点
  cancelAnimationFrame(wobRaf);
  const step = (now) => {
    const u = (now - wob) / 650;
    if (u >= 1 || !wob) {
      cap.style.transform = cap.style.transformOrigin = "";
      wobRaf = 0;
      return;
    }
    const a = 0.04 * Math.exp(-4.6 * u) * Math.sin(2 * Math.PI * 2.5 * u);
    cap.style.transform = `scale(${1 + a},${1 - a})`;
    wobRaf = requestAnimationFrame(step);
  };
  wobRaf = requestAnimationFrame(step);
}

function stopWobble() {
  wob = 0;
  cancelAnimationFrame(wobRaf);
  wobRaf = 0;
  parts().cap.style.transform = parts().cap.style.transformOrigin = "";
}

// 真窗口准备期间只在原地做压扁，避免还在小窗里时横向拉伸被裁掉。
// 接手时按同一个时钟追上 T，不从最后一个 rAF 采样重新起表。
function resumeOpening(a) {
  a.preparing = false;
  cancelAnimationFrame(raf);
  a.tick(performance.now());
  return a.done;
}

/* 朝展开（open = true）或收起走。dir：往哪边长（-1 往左）。paint：每帧写完后调一次（舞台把版面告诉程序）。
   返回的 Promise 在走到头时为 true；中途被反方向的一次接手时为 false（接手的那一次负责收尾）。 */
export function morphTo(open, dir, paint, prepareAt) {
  if (dir) M.dir = dir;
  if (open && dir && M.anim?.preparing) return resumeOpening(M.anim);
  painter = paint || null;
  orb.classList.toggle("opening", open); // 原型 #orb.open → .x-ofade 淡出暗底和透镜（style.css .ofade）
  const target = open ? T_END : 0;
  if (M.anim) M.anim.resolve(false);
  stopWobble();
  if (M.T === target && !M.anim) {
    progress = M.T / T_END;
    painter?.();
    return Promise.resolve(true);
  }
  body.classList.add("morph");
  const done = new Promise((resolve) => {
    const a = {
      t0: prepareAt ?? performance.now(),
      T0: M.T,
      rate: open ? RATE_IN : RATE_OUT,
      resolve,
      preparing: prepareAt != null,
    };
    M.anim = a;
    const finish = () => {
      cancelAnimationFrame(raf);
      raf = 0;
      M.anim = null;
      M.T = target;
      clear();
      painter?.();
      wobble(open);
      resolve(true);
    };
    if (calm()) return finish();
    const tick = (now) => {
      if (M.anim !== a) return;
      const t = a.T0 + a.rate * (now - a.t0);
      // 同帧里恢复后，rAF 的帧时刻可能比刚才的 performance.now() 早。
      M.T = open ? clamp(t, M.T, a.preparing ? 250 : T_END) : clamp(t, 0, M.T);
      if ((a.rate > 0 && M.T >= T_END) || (a.rate < 0 && M.T <= 0)) return finish();
      apply();
      raf = requestAnimationFrame(tick);
    };
    a.tick = tick;
    // 第一帧同步写上（这一帧就是 T0 的样子），之后每帧推进
    apply();
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(tick);
  });
  if (M.anim) M.anim.done = done;
  return done;
}

export const morphing = () => !!M.anim;

// 舞台窗口（stage.js / window.js 的 changeStage）用：同一条时间轴，往哪边长由 flip-x 定；动着的时候 mutable.morphing 为真
export function morph(open, paint) {
  mutable.morphing = true;
  const p = morphTo(open, body.classList.contains("flip-x") ? -1 : 1, paint);
  if (!M.anim)
    mutable.morphing = false; // 减少动态效果：当场走到头
  else
    p.then((done) => {
      if (done) mutable.morphing = false;
    });
  return p;
}

// 舞台窗口被程序收回（stage:reset）：停在球的样子
export function resetMorph() {
  if (M.anim) M.anim.resolve(false);
  M.anim = null;
  cancelAnimationFrame(raf);
  raf = 0;
  painter = null;
  stopWobble();
  M.T = 0;
  orb.classList.remove("opening");
  clear();
  mutable.morphing = false;
}

// 停在时间轴的某一刻（界面测试拼逐帧对照图用；程序里不调用）
export function morphSeek(T, dir) {
  if (M.anim) M.anim.resolve(false);
  M.anim = null;
  cancelAnimationFrame(raf);
  M.T = clamp(T, 0, T_END);
  if (dir) M.dir = dir;
  body.classList.add("morph");
  apply();
}
