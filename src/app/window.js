import { activeShare } from "./attach.js";
import { hv, hvHide } from "./hover.js";
import { calm, jellyDragStart, jellyGrab, jellyRelease, jellySample } from "./jelly.js";
import { grabCapLens, lensSoon, setCapBackdrop, syncLensWin } from "./lens.js";
import { morph, progress } from "./morph.js";
import { mood, poke } from "./orb.js";
import { hidePeek, peekBox } from "./peek.js";
import * as stage from "./stage.js";
import {
  $,
  appWin,
  ask,
  BIG_W,
  bigH,
  body,
  CAP_W,
  CARD_H,
  CARD_MAX,
  CARD_MIN,
  invoke,
  jslog,
  LogicalPosition,
  LogicalSize,
  listen,
  mutable,
  OVER,
  orb,
  PAD,
  S,
  T,
} from "./state.js";
import { toastErr } from "./toast.js";
import { showView } from "./views.js";
import { VC_HOLD, vcCancel, vcStart } from "./voice.js";
import { vcPressMove, vcRelease } from "./voice-finish.js";

export let docked, tuckShift, frame, press, moveTimer, dragEndAt;

/* 贴边压平（照原型 design-reference/index.html 的 flatPath，第 2377–2383 行；CSS 贴边路径第 104–111 行）：
   路径按原型 96px 的小球写，再按实际小球大小缩放。贴边时接触侧在盒内 10% 处压成一条笔直的竖边（50% 高度），
   两端用与圆相切的二次曲线过渡；不贴边时用同构的大路径（远大于小球，不裁任何东西），两者之间 clip-path 可以过渡。 */
const FREE = {
  r: "M48,-100 A150,150 0 0 # 196,-20 Q200,0 200,30 L200,66 Q200,96 196,116 A150,150 0 0 # 48,196 A150,150 0 0 # 48,-100 Z",
  l: "M48,-100 A150,150 0 0 # -100,-20 Q-104,0 -104,30 L-104,66 Q-104,96 -100,116 A150,150 0 0 # 48,196 A150,150 0 0 # 48,-100 Z",
};
// 原型 flatPath(a, edge)：压平量 a ∈ [0,1]，a = 1 即贴边路径；圆弧的方向标记写成 #，缩放数字后再填
export function flatPath(a, edge) {
  const h = 24 * a,
    py = 48 - h - 12 * a,
    px = Math.sqrt(Math.max(0, 2304 - (48 - py) ** 2)),
    qy = py + 0.49 * (48 - h - py);
  const R = edge !== "l",
    F = R ? 96 - 9.6 * a : 9.6 * a,
    P = R ? 48 + px : 48 - px;
  return `M48,0 A48,48 0 0 # ${P},${py} Q${F},${qy} ${F},${48 - h} L${F},${48 + h} Q${F},${96 - qy} ${P},${96 - py} A48,48 0 0 # 48,96 A48,48 0 0 # 48,0 Z`;
}
// 96px 的路径 → 实际小球大小（size 逻辑像素）的 CSS path()
export function orbPath(d, edge, size) {
  const k = size / 96;
  const s = d.replace(/-?\d+(\.\d+)?(e-?\d+)?/g, (n) => String(+(+n * k).toFixed(2)));
  return `path("${s.replaceAll("#", edge === "l" ? "0" : "1")}")`;
}

export function setDock(side) {
  docked = side;
  orb.dataset.edge = side < 0 ? "l" : side > 0 ? "r" : "";
  orb.classList.toggle("docked", !!side);
  if (side) {
    // 不贴边时保留上一次的边（data-side、--free）：从压平到圆形的过渡要在同一侧的同构路径之间插值，亮线也不换边
    const e = side < 0 ? "l" : "r",
      size = orb.offsetWidth || 72;
    orb.dataset.side = e;
    orb.style.setProperty("--free", orbPath(FREE[e], e, size));
    orb.style.setProperty("--flat", orbPath(flatPath(1, e), e, size));
  }
}

// 指针是否在小球上（pointerenter / pointerleave 记下）。滑出来以后，指针在球和屏幕边之间让出来的那一条里也算
// （见 overPeel）。别的短动画挡掉了一次滑出 / 缩回时，滑动结束后按它补一次，免得指针已经离开、球却一直露在外面
let inside = false;

// 把小球在窗口里的圆告诉程序（收起时；展开时 r = 0 不看）。Windows 上程序据此直接读光标：
// 指针进出小球时发 orb-hover（比网页的 pointerenter 早 1–2 帧），按下时记下时刻（越过 4px 时报 held）
let hoverKey = "";
export function syncHover() {
  const r = S.open ? null : orb.getBoundingClientRect();
  const a =
    r && r.width ? { cx: r.left + r.width / 2, cy: r.top + r.height / 2, r: r.width / 2 } : { cx: 0, cy: 0, r: 0 };
  const key = [a.cx, a.cy, a.r].map((v) => Math.round(v)).join();
  if (key === hoverKey) return;
  hoverKey = key;
  invoke("orb_hover_watch", a).catch(() => {});
}

// CSS cubic-bezier(x1,y1,x2,y2) 缓动：按 x 二分求参数 t，返回 y
function bezier(x1, y1, x2, y2) {
  const c = (a, b, t) => 3 * (1 - t) ** 2 * t * a + 3 * (1 - t) * t * t * b + t ** 3;
  return (u) => {
    if (u <= 0) return 0;
    if (u >= 1) return 1;
    let lo = 0,
      hi = 1,
      t = u;
    for (let i = 0; i < 24; i++) {
      t = (lo + hi) / 2;
      if (c(x1, x2, t) < u) lo = t;
      else hi = t;
    }
    return c(y1, y2, t);
  };
}
// 原型 #orb 的位置过渡：transform .6s cubic-bezier(.34,1.56,.64,1)（滑出、缩回都是它，略冲过头再回来）
const SLIDE_MS = 600,
  slideEase = bezier(0.34, 1.56, 0.64, 1);
// 贴边滑出 / 缩回时窗口的移动动画：{ at 当前 x, to 目标 x, y, out 是否滑出, busy 正在挪的那一步 }
let glide = null;

function moveSmall(x, y) {
  if (!stage.host) return appWin.setPosition(new LogicalPosition(x, y));
  stage.small({ x, y });
  syncHover();
  return Promise.resolve(stage.paint());
}

async function slideTo(from, to, y, out) {
  const g = { at: from, to, y, out, busy: null };
  glide = g;
  // 照浏览器的过渡：样式一改，下一次画出来时已经走了约一帧；所以第一步就挪，不先原地放一次（真机录制里滑出晚一帧）
  const t0 = performance.now() - 1000 / 60,
    quiet = calm();
  while (glide === g) {
    const u = quiet ? 1 : Math.min((performance.now() - t0) / SLIDE_MS, 1);
    g.at = from + (to - from) * slideEase(u);
    g.busy = moveSmall(g.at, y).catch(() => {});
    await g.busy;
    if (u >= 1) break;
    await frame();
  }
  if (glide !== g) return;
  glide = null;
  if (docked && !press && inside !== orb.classList.contains("peel")) peel(inside);
}

// 滑动还没完就要用窗口位置（展开、弹悬停小泡、拖动）：直接放到终点，或者（拖动）就地停下
export async function stopGlide(jump = true) {
  const g = glide;
  if (!g) return;
  glide = null;
  await g.busy;
  if (jump) await moveSmall(g.to, g.y).catch(() => {});
}
export const gliding = () => !!glide;

// 照原型的悬停（pointerenter / pointerleave）：滑出时整颗球露出来，离屏幕边留原型的 14px（按小球大小缩放），
// 窗口按原型的过渡曲线滑过去；同时播一次剥离挤压（.peeling，原型 x-peel 0.6s）。滑到一半反悔就从当前位置折回
export async function peel(out) {
  if (!docked || S.open || mutable.morphing || peekBox || hv.shown) return;
  if (orb.classList.contains("peel") === out) return;
  const was = orb.classList.contains("peel");
  orb.classList.toggle("peel", out);
  if (out && !calm()) {
    orb.classList.remove("peeling");
    void orb.offsetWidth;
    orb.classList.add("peeling");
    clearTimeout(peel.t);
    peel.t = setTimeout(() => orb.classList.remove("peeling"), SLIDE_MS);
  }
  let from, y, tucked;
  if (glide) {
    from = glide.at;
    y = glide.y;
    tucked = glide.out ? glide.to + docked * tuckShift() : glide.to;
  } else {
    const p = await winPos();
    from = p.x;
    y = p.y;
    tucked = was ? p.x + docked * tuckShift() : p.x;
  }
  await slideTo(from, out ? tucked - docked * tuckShift() : tucked, y, out);
}

// 滑出来以后指针还算「在」：在球上，或在球和屏幕边之间让出来的那一条里（指针贴着屏幕边时，
// 球滑开就算离开、缩回又算进来，会来回抖）
function overPeel(e) {
  const r = orb.getBoundingClientRect();
  if (e.clientY < r.top || e.clientY > r.bottom) return false;
  return docked > 0 ? e.clientX >= r.left : e.clientX <= r.right;
}

// 指针事件发生的时刻（系统收到输入时；和 performance.now() 同一时间轴）。拿不到或不合理时用现在
function evTime(e) {
  const now = performance.now(),
    t = e && e.timeStamp;
  return t > now - 500 && t <= now ? t : now;
}

// 拖动结束了却没收到松手（系统拖动时 Windows 会吞掉 pointerup）：按下状态不能留着，
// 否则 pointerleave 看到 press 还在，贴边露出来的球就不会缩回去
function dropStalePress() {
  if (press && press.dragged && !press.own) {
    clearTimeout(press.lt);
    press = null;
    orb.classList.remove("dragging");
  }
}

export async function monitorArea() {
  if (stage.host) return stage.area();
  // 拿不到显示器信息时（个别 Linux 环境）退回到网页的 screen 对象
  const fallback = () => ({
    x: screen.availLeft || 0,
    y: screen.availTop || 0,
    w: Math.max(screen.availWidth || 0, 1280),
    h: Math.max(screen.availHeight || 0, 720),
  });
  try {
    const m = await T.window.currentMonitor();
    if (!m) return fallback();
    const s = m.scaleFactor || 1;
    const a =
      m.workArea && m.workArea.size && m.workArea.size.width ? m.workArea : { position: m.position, size: m.size };
    return {
      x: a.position.x / s,
      y: a.position.y / s,
      w: a.size.width / s,
      h: a.size.height / s,
      mon: { x: m.position.x, y: m.position.y, s },
    };
  } catch (e) {
    jslog("currentMonitor 失败，改用 screen：" + (e && e.message ? e.message : e));
    return fallback();
  }
}

export async function winPos() {
  if (stage.host) return stage.ballPos();
  const p = await appWin.outerPosition();
  const s = await appWin.scaleFactor();
  return { x: p.x / s, y: p.y / s };
}

// 改窗口的大小和位置。窗口往左或往上长（缩）的时候，有一两帧画的还是旧版面，小球会闪到别处；
// 所以这种情况先把内容藏起来，等新版面排好再显示。
export async function reshape(w, h, x, y, hide, relayout) {
  if (stage.host) {
    stage.setBox(w, h, x, y);
    relayout();
    syncHover();
    await stage.paint();
    return;
  }
  if (hide) {
    body.classList.add("resizing");
    await frame();
    await frame();
  } // 等两帧：只等一帧时隐藏还没画出来，小球会在新窗口顶上闪一下（真机截图里见过）
  await appWin.setSize(new LogicalSize(w, h));
  await appWin.setPosition(new LogicalPosition(x, y));
  await new Promise((r) => {
    // 等网页拿到新的窗口尺寸，最多 300 毫秒
    const ok = () => Math.abs(innerWidth - w) < 2 && Math.abs(innerHeight - h) < 2;
    if (ok()) return r();
    const done = () => {
      removeEventListener("resize", f);
      clearTimeout(t);
      r();
    };
    const f = () => {
      if (ok()) done();
    };
    const t = setTimeout(done, 300);
    addEventListener("resize", f);
  });
  relayout();
  if (hide) {
    await frame();
    body.classList.remove("resizing");
  }
}

// 卡片的毛玻璃底：网页画不出窗口后面的桌面，所以在展开之前让程序截下窗口将要盖住的那一块、模糊后垫在卡片下面。
// 只有 Windows 有；拿不到（macOS、超时、出错）就用不透明的底。图只在内存里，不保存、不外传。
// shortcut: 底图是展开那一刻截的，之后后面的窗口变了、或者拖动了悬浮球，就退回不透明的底；要实时的话得换成系统原生的毛玻璃。
export function grabBackdrop(r, a) {
  if (!a.mon) return Promise.resolve(null);
  const s = a.mon.s,
    P = (v) => Math.round(v * s);
  const shot = invoke("backdrop", {
    px: P(r.x + r.w / 2),
    py: P(r.y + r.h / 2),
    x: P(r.x) - a.mon.x,
    y: P(r.y) - a.mon.y,
    w: P(r.w),
    h: P(r.h),
  }).catch(() => null);
  return Promise.race([shot, new Promise((res) => setTimeout(() => res(null), 250))]);
}

// Anchor the orb, not the card box. When growing left, the orb stays at the right end.
let transition = 0,
  cardBox;
export function stageCard(anchor) {
  S.anchor = { ...anchor };
  const v = stage.viewport(),
    side = mutable.SMALL;
  const left = anchor.x - v.x,
    right = v.x + v.w - anchor.x - side;
  const above = anchor.y + side - v.y,
    below = v.y + v.h - anchor.y;
  const flipX = left > right,
    flipY = above >= bigH(CARD_H) + 4 || above > below;
  S.cardMax = Math.min(CARD_MAX, Math.max(1, Math.floor((flipY ? above : below) - bigH(0) - 4)));
  const h = bigH(S.cardMax),
    y = flipY ? anchor.y + side - h : anchor.y;
  const bx = flipX ? anchor.x + side - CAP_W - PAD : anchor.x + PAD;
  const x = Math.min(v.x + v.w - BIG_W, Math.max(v.x, bx - OVER - PAD));
  body.classList.toggle("flip-x", flipX);
  body.classList.toggle("flip-y", flipY);
  body.classList.add("big");
  stage.setBox(BIG_W, h, x, y);
  cardBox = { x, y, h, bx, flipX };
  $("#card").classList.remove("glassy");
  barPosition();
  if (S.open) fitNow();
}

function barPosition() {
  const { x, bx, flipX } = cardBox;
  const width = mutable.SMALL - PAD * 2;
  const shift = (CAP_W - width) * (1 - progress);
  const bar = $("#bar");
  bar.style.left = `${bx - x - PAD + (flipX ? shift : 0)}px`;
  bar.style.setProperty("--span", `${CAP_W - shift}px`);
}

async function stageBackdrop(box) {
  const { x, y, h } = box,
    a = stage.area(),
    k = a.mon.s,
    side = mutable.SMALL;
  const [bd, cl] = await Promise.all([
    grabBackdrop({ x, y, w: BIG_W, h }, a),
    grabCapLens({ x: x - side / 2, y: S.anchor.y - side / 2, w: BIG_W + side, h: side * 2 }, k),
  ]);
  if (!stage.host || !S.open || box !== cardBox) return;
  if (cl) setCapBackdrop(cl.url, { x: cl.x, y: cl.y, w: cl.w, h: cl.h });
  else
    setCapBackdrop(bd, { x: Math.round(x * k), y: Math.round(y * k), w: Math.round(BIG_W * k), h: Math.round(h * k) });
  if (bd) {
    const card = $("#card");
    card.style.setProperty("--bd", `url("${bd}")`);
    card.style.setProperty("--bd-size", `${BIG_W}px ${h}px`);
    card.classList.add("glassy");
    glassPos(card);
  }
}

async function changeStage(open, view, from) {
  if (open && S.open) {
    showView(view || "chat");
    focusAsk();
    return;
  }
  const id = ++transition;
  if (open && !body.classList.contains("big")) {
    const p = from ? from.p : stage.ballPos();
    if (from) {
      from.used = true;
      from.relayout();
    }
    if (docked) {
      if (!orb.classList.contains("peel")) p.x -= docked * tuckShift();
      S.redock = docked;
      orb.classList.remove("peel");
      setDock(0);
    }
    stageCard(p);
  }
  S.open = open;
  syncHover();
  // Both pieces stay mounted until the last frame. No opacity:0 on the container.
  if (open) {
    body.classList.remove("collapsed");
    showView(view || "chat");
    fitNow();
    syncLensWin();
    stageBackdrop(cardBox);
    appWin.setFocus().catch(() => {});
  } else {
    orb.focus({ preventScroll: true });
  }
  const done = await morph(open, () => {
    barPosition();
    stage.paint();
  });
  if (!done || id !== transition || !stage.host) return;
  if (open) {
    focusAsk();
  } else {
    body.classList.add("collapsed");
    body.classList.remove("big", "flip-x", "flip-y");
    $("#card").style.height = "";
    stage.small(S.anchor);
    restMood();
    syncHover();
    lensSoon();
    if (S.redock) {
      S.redock = 0;
      await settle();
    }
  }
  await stage.paint();
}

// from：拖文件吞完时小球窗口还是方块（feed.js 的 handoff）—— 照小球原来的位置算，藏着改窗口，排版面时换回小球版面
export async function expand(view, from) {
  if (hv.shown || hv.hiding) await hvHide();
  if (peekBox) await hidePeek();
  // 贴边的球正在滑出 / 缩回：直接放到终点再按它换算；别的短动画时点下去：等它停稳再展开，不要吞掉这次点击
  await stopGlide();
  if (stage.host) return changeStage(true, view, from);
  for (let i = 0; mutable.morphing && i < 20; i++) await new Promise((r) => setTimeout(r, 25));
  if (mutable.morphing) {
    jslog("展开被动画挡住");
    return;
  }
  if (S.open) {
    showView(view || "chat");
    focusAsk();
    return;
  }
  mutable.morphing = true;
  hoverKey = "";
  invoke("orb_hover_watch", { cx: 0, cy: 0, r: 0 }).catch(() => {});
  if (from) from.used = true;
  try {
    S.anchor = from ? { ...from.p } : await winPos();
    // 贴着边：先换算成完整露出来的位置，收起时再贴回去
    if (docked) {
      if (!orb.classList.contains("peel")) S.anchor.x -= docked * tuckShift();
      S.redock = docked;
      orb.classList.remove("peel");
      setDock(0);
    }
    const a = await monitorArea();
    const cx = S.anchor.x + mutable.SMALL / 2;
    const flipX = cx > a.x + a.w / 2;
    // 卡片放在胶囊上方（照原型）；只有贴着屏幕顶、上面放不下时才翻到下面。两边都放不下就挪窗口。
    // 窗口按卡片在这一侧能长到的最高留好（最高 480），卡片在里面随内容长高（fitCard）：
    // 窗口往上长时 Windows 上有一两帧画的是旧版面，边回答边改窗口大小胶囊会跟着抖
    const above = S.anchor.y + mutable.SMALL - a.y - 4,
      below = a.y + a.h - S.anchor.y - 4;
    const flipY = above >= bigH(CARD_H) || above > below;
    S.cardMax = Math.min(CARD_MAX, Math.max(CARD_H, (flipY ? above : below) - bigH(0)));
    const h = bigH(S.cardMax);
    let x = flipX ? S.anchor.x + mutable.SMALL + OVER - BIG_W : S.anchor.x - OVER;
    let y = flipY ? S.anchor.y + mutable.SMALL - h : S.anchor.y;
    x = Math.max(a.x + 4, Math.min(x, a.x + a.w - BIG_W - 4));
    y = Math.max(a.y + 4, Math.min(y, a.y + a.h - h - 4));
    const card = $("#card");
    card.classList.remove("glassy");
    // 胶囊透出它身后清晰的桌面（照原型）：截胶囊那一行，上下各留约 1 个球的余量（透镜取样最远到胶囊半高的 2.15 倍）。
    // 和卡片的毛玻璃底图同时截；截不到（老系统、macOS 没授权）退回卡片那张（Windows），再不行就是原型的纯色底
    const k = a.mon ? a.mon.s : 1,
      S0 = mutable.SMALL,
      row = flipY ? y + h - S0 : y;
    const [bd, cl] = await Promise.all([
      grabBackdrop({ x, y, w: BIG_W, h }, a),
      grabCapLens({ x: x - S0 / 2, y: row - S0 * 0.5, w: BIG_W + S0, h: S0 * 2 }, k),
    ]);
    if (cl) setCapBackdrop(cl.url, { x: cl.x, y: cl.y, w: cl.w, h: cl.h });
    else
      setCapBackdrop(bd, {
        x: Math.round(x * k),
        y: Math.round(y * k),
        w: Math.round(BIG_W * k),
        h: Math.round(h * k),
      });
    await reshape(BIG_W, h, x, y, flipX || flipY || !!from, () => {
      from?.relayout();
      body.classList.toggle("flip-x", flipX);
      body.classList.toggle("flip-y", flipY);
      body.classList.add("big");
    });
    syncLensWin();
    void body.offsetWidth; // 让小球先在新版面里排好，胶囊才是从小球的位置开始拉长
    S.open = true;
    body.classList.remove("collapsed");
    showView(view || "chat");
    fitNow();
    if (bd) {
      card.style.setProperty("--bd", 'url("' + bd + '")');
      card.style.setProperty("--bd-size", BIG_W + "px " + h + "px");
      card.style.setProperty("--bd-pos", -card.offsetLeft + "px " + -card.offsetTop + "px");
      card.classList.add("glassy");
    }
    await appWin.setFocus();
    focusAsk();
    mood("idle"); // 原型展开后是待机的眼睛（「聆听」的声波条只在按住说话时出现）
  } finally {
    mutable.morphing = false;
  }
}

// 收起后眼睛回待机：只收掉「聆听」「好奇」这种跟着展开 / 悬停来的表情；
// 出错、完成等带计时的表情（mood(name, ms)）留着，到点自己回 idle，不能被收起盖掉（审计 s14）
function restMood() {
  if (/\bs-(listen|curious)\b/.test(orb.className)) mood("idle");
}

export async function collapse() {
  if (stage.host && S.open) return changeStage(false);
  if (!S.open || mutable.morphing) return;
  mutable.morphing = true;
  try {
    S.open = false;
    body.classList.add("collapsed");
    await new Promise((r) => setTimeout(r, 340)); // 等胶囊缩回小球
    setRegion(0, 0); // 收起：整个小窗口都接鼠标
    const flipped = body.classList.contains("flip-x") || body.classList.contains("flip-y");
    const p = S.anchor || (await winPos());
    await reshape(mutable.SMALL, mutable.SMALL, p.x, p.y, flipped, () =>
      body.classList.remove("flip-x", "flip-y", "big"),
    );
    $("#card").style.height = "";
    restMood();
  } finally {
    mutable.morphing = false;
  }
  syncHover();
  lensSoon(); // 收起后重截球身后的桌面（展开期间可能变了）
  if (S.redock) {
    S.redock = 0;
    settle();
  } // 展开前贴着边：缩回后贴回去
}

/* ───────── 卡片随内容长高（照原型 placeChat） ─────────
   对话页：最后一条消息的底 + 12（.x-msgs 的下内边距）+ 卡片在对话区以下的部分；空白页按欢迎语的高度；历史页按列表；
   任务等别的面板始终最高。最矮 160，最高 S.cardMax（展开时按这一侧的空间算好，窗口也按它留好）。
   小窗卡片外面透明的那一截不接鼠标（stage_hit 的 strip）：长高时先放开再长，变矮时先变矮、画完再收。 */
let fitRaf = 0,
  fitSeq = 0,
  region = "";

export function fitCard() {
  if (!fitRaf) fitRaf = requestAnimationFrame(() => ((fitRaf = 0), fitNow()));
}

function shown(el) {
  return !!el && !el.hidden && el.getClientRects().length > 0;
}

function lastShown(el) {
  for (let c = el.lastElementChild; c; c = c.previousElementSibling) if (shown(c)) return c;
  return null;
}

// 卡片要多高才放得下：el 是卡片里会滚动的那一块，last 是它最后一个看得见的子元素，pad 是它的下内边距
function needFor(card, el, last, pad) {
  const below = card.offsetHeight - (el.offsetTop + el.offsetHeight);
  return Math.ceil(last.offsetTop + last.offsetHeight + pad + below);
}

export function cardNeed() {
  const card = $("#card"),
    max = S.cardMax || CARD_H,
    min = Math.min(CARD_MIN, max);
  let h = max;
  const msgs = $("#msgs"),
    empty = $("#empty"),
    list = $("#histList");
  if (shown($("#vChat"))) {
    const last = shown(msgs) && lastShown(msgs);
    if (last) h = needFor(card, msgs, last, 12);
    else if (shown(empty)) {
      const kids = [...empty.children].filter(shown);
      if (kids.length) {
        const top = kids[0].offsetTop,
          bot = kids[kids.length - 1].offsetTop + kids[kids.length - 1].offsetHeight;
        h = Math.ceil(card.offsetHeight - empty.offsetHeight + (bot - top) + 20 + 20); // 欢迎语上下各留 20
      } else h = min;
    } else h = min;
  } else if (shown($("#vHist")) && list) {
    const last = lastShown(list);
    h = last ? needFor(card, list, last, 12) : min;
  }
  return Math.max(min, Math.min(max, h));
}

// 要接鼠标的一段（窗口里的逻辑像素）：卡片 + 胶囊，卡片外留 12 给阴影。
// 生成中卡片一行行往上长：多放开 80，长出来的那一行不用等这边的设置生效就能画出来（照原型每帧跟着内容长，不晚一帧）
const LEAD = 80;
function solid(card, h) {
  const lead = S.busy ? LEAD : 0;
  if (body.classList.contains("flip-y")) {
    const bottom = card.offsetTop + card.offsetHeight;
    return [Math.max(0, bottom - h - PAD - lead), innerHeight];
  }
  return [0, Math.min(innerHeight, card.offsetTop + h + PAD + lead)];
}

function setRegion(top, bottom) {
  const key = top + "/" + bottom;
  if (key === region) return;
  region = key;
  invoke("stage_hit", { frame: null, strip: [top, bottom] }).catch(() => {});
}

function glassPos(card) {
  if (card.classList.contains("glassy"))
    card.style.setProperty("--bd-pos", -card.offsetLeft + "px " + -card.offsetTop + "px");
}

export async function fitNow() {
  if (!S.open) return;
  const card = $("#card"),
    seq = ++fitSeq,
    h = cardNeed(),
    grow = h > card.offsetHeight || !card.style.height;
  if (stage.host) {
    if (card.style.height !== `${h}px`) {
      card.style.height = `${h}px`;
      glassPos(card);
    }
    body.style.setProperty("--dead", `${body.classList.contains("flip-y") ? 0 : S.cardMax - h}px`);
    stage.schedule();
    return;
  }
  const [top, bottom] = solid(card, h);
  body.style.setProperty("--dead", (body.classList.contains("flip-y") ? 0 : innerHeight - bottom) + "px");
  // 长高：先放开再长（同一帧里，原型也是每帧跟着内容长）；变矮：先变矮，画完两帧再收，卡片的边不会被切掉
  if (grow) setRegion(top, bottom);
  if (card.style.height !== h + "px") {
    card.style.height = h + "px";
    glassPos(card);
  }
  if (grow) return;
  await frame();
  await frame();
  if (seq === fitSeq && S.open) setRegion(...solid(card, h));
}

export function toggle() {
  S.open ? collapse() : expand();
}

export function focusAsk() {
  // 30ms 后再看一次：这期间打开了「存为技能」「交给终端」并把光标放进去了，就不抢
  if (!$("#vChat").hidden)
    setTimeout(() => {
      if (S.open && !$("#vChat").hidden && !document.activeElement?.closest?.("#vSkill, #vHo")) ask.focus();
    }, 30);
}

export async function settle() {
  dropStalePress();
  if (mutable.morphing || hv.shown) return;
  if (stage.host) await stage.settled();
  const p = await winPos();
  if (S.open) {
    // 只有用户在展开状态下亲手拖动时才更新收起位置；展开时程序自己挪窗口（贴着屏幕边缩回来）不算
    if (!S.userMoved) return;
    S.userMoved = false;
    if (stage.host) {
      S.anchor = p;
      invoke("save_position", p).catch(() => {});
      return;
    }
    // 展开时拖动了胶囊上的小球：把收起后的位置也跟着挪
    const flipX = body.classList.contains("flip-x"),
      flipY = body.classList.contains("flip-y");
    const size = await appWin.outerSize(),
      s = await appWin.scaleFactor();
    const w = size.width / s,
      h = size.height / s;
    S.anchor = { x: flipX ? p.x + w - mutable.SMALL - OVER : p.x + OVER, y: flipY ? p.y + h - mutable.SMALL : p.y };
    invoke("save_position", S.anchor).catch(() => {});
    return;
  }
  S.userMoved = false;
  const a = await monitorArea();
  let { x, y } = p;
  const SNAP = 24,
    ORB = mutable.SMALL - PAD * 2;
  // 贴边（原型的 dock）：开了「贴边时自动收起」时，小球的一侧压平、平边贴住屏幕边；没开就只是吸到边上
  let side = 0;
  if (x - a.x < SNAP) {
    side = -1;
    x = S.cfg && S.cfg.auto_dock ? a.x - PAD - ORB * 0.1 : a.x - PAD + 2;
  } else if (a.x + a.w - (x + mutable.SMALL) < SNAP) {
    side = 1;
    x = S.cfg && S.cfg.auto_dock ? a.x + a.w - PAD - ORB * 0.9 : a.x + a.w - mutable.SMALL + PAD - 2;
  }
  setDock(S.cfg && S.cfg.auto_dock ? side : 0);
  y = Math.max(a.y - PAD + 2, Math.min(y, a.y + a.h - mutable.SMALL + PAD - 2));
  if (x !== p.x || y !== p.y) {
    mutable.morphing = true;
    await moveSmall(x, y);
    setTimeout(() => (mutable.morphing = false), 60);
  }
  invoke("save_position", { x, y }).catch(() => {});
  lensSoon(); // 停稳了：截一张新位置身后的桌面
}

export function initWindow() {
  /* ───────── 窗口：收起 / 展开 / 拖动 / 贴边 ───────── */
  // 贴边：side -1 左、1 右、0 不贴。贴着时窗口有一截在屏幕外，小球外侧被裁平；指针移上去时滑出来露出整颗球
  docked = 0;
  dragEndAt = 0;
  // 贴边位置 → 完整露出来的位置要挪多少（展开、指针移上来时用）。照原型 dockX 与悬停位置：
  // 贴边时小球盒子有 10% 在屏幕外（平边贴住屏幕边），滑出后盒子离屏幕边 14px（原型 96px 小球的值，按大小缩放）
  tuckShift = () => (mutable.SMALL - PAD * 2) * (0.1 + 14 / 96);
  inside = false;
  glide = null;
  orb.addEventListener("pointerenter", () => {
    inside = true;
    if (docked && !orb.classList.contains("peel") && !press) peel(true);
  });
  // 程序先看到指针进出小球（Windows，见 src-tauri/src/orb_drag.rs）：进来就照 pointerenter 滑出，离开就照 pointerleave
  // 缩回（停在小球和屏幕边之间让出来的那一条里不算离开），都比网页自己的指针事件早 1–2 帧。{ on, x, y }：x、y 是光标在窗口里的位置
  listen("orb-hover", ({ payload: h }) => {
    if (!h) return;
    if (h.on) {
      if (inside || orb.matches(":hover")) return;
      inside = true;
      if (docked && !orb.classList.contains("peel") && !press) peel(true);
      return;
    }
    if (!inside || press) return;
    const peeled = docked && orb.classList.contains("peel");
    if (peeled && overPeel({ clientX: h.x, clientY: h.y })) return;
    inside = false;
    if (peeled) peel(false);
  });
  addEventListener("resize", () => syncHover());
  setTimeout(syncHover, 300);
  orb.addEventListener("pointerleave", (e) => {
    inside = !!docked && orb.classList.contains("peel") && overPeel(e);
    if (!inside && docked && orb.classList.contains("peel") && !press) peel(false);
  });
  // 指针在让出来的那一条里，再离开它（或离开窗口）才缩回
  window.addEventListener("pointermove", (e) => {
    if (!inside || press || !docked || !orb.classList.contains("peel") || orb.contains(e.target)) return;
    if (!overPeel(e)) {
      inside = false;
      peel(false);
    }
  });
  document.documentElement.addEventListener("pointerleave", (e) => {
    if (e.target !== document.documentElement || !inside || orb.matches(":hover")) return;
    inside = false;
    if (docked && orb.classList.contains("peel") && !press) peel(false);
  });
  mutable.morphing = false;
  frame = () =>
    new Promise((r) => {
      const t = setTimeout(r, 60);
      requestAnimationFrame(() => {
        clearTimeout(t);
        r();
      });
    });
  // 点住小球：移动超过 4 像素算拖动，否则算点击。
  // 越过 4 像素由程序判定（src-tauri/src/orb_drag.rs）：按下时就调 orb_drag_begin，程序每 2ms 看一次光标，
  // 越过时发 orb-drag-start（真实时刻），从那一刻起挪窗口、发每一步的位移。网页自己收到越过 4px 的 pointermove
  // 常比光标实际移动晚 30–50ms，等它再起步，弹簧里的拖动就短一截、松手回弹偏深。
  // 程序拿不到光标位置（如 Linux Wayland）时 orb_drag_begin 报错，退回网页判定 + 系统拖动（没有弹性）
  press = null;
  // 不再等程序：没越过就松手、转去长按说话
  const disarm = (p) => {
    if (p && p.arm && p.arm !== "fail" && !p.dragged) {
      p.arm = "off";
      invoke("orb_drag_end").catch(() => {});
    }
  };
  // 开始拖动。firsts / t0：程序报来的越过那一步和时刻（交给弹簧）；sys：退回系统拖动
  function startDrag(p, firsts, t0, sys) {
    p.dragged = true;
    clearTimeout(p.lt);
    clearTimeout(p.wait);
    S.userMoved = true;
    stopGlide(false); // 正在滑出 / 缩回：就地停下，由拖动接管窗口
    if (docked) {
      orb.classList.remove("peel");
      setDock(0);
    }
    orb.classList.add("dragging");
    if (!sys) return jellyDragStart(firsts, t0);
    // 系统拖动：没有速度，也就没有弹性；Windows 上它还会吞掉松手事件，弹簧别一直等着
    p.own = false;
    jellyRelease(false);
    appWin.startDragging().catch(() => {});
  }
  orb.addEventListener("pointerdown", (e) => {
    // 右键：菜单松手才弹，按下时先让程序截好玻璃底图，菜单出来得快
    if (e.button === 2) invoke("ctx_prefetch").catch(() => {});
    if (e.button !== 0) return;
    // cx/cy：按下点在窗口里的位置（逻辑像素）；拖动时程序让光标一直按在小球的这一点上。
    // armAt：调 orb_drag_begin 的时刻，程序报来的毫秒（at，离它开始看光标）加上它就是网页的时间轴
    const p = (press = {
      x: e.screenX,
      y: e.screenY,
      cx: e.clientX,
      cy: e.clientY,
      t: evTime(e),
      dragged: false,
      voice: false,
      lt: 0,
      own: true,
      arm: "pending",
      armAt: performance.now(),
    });
    jellyGrab();
    try {
      orb.setPointerCapture(e.pointerId);
    } catch (_) {}
    invoke("orb_drag_begin", { x: p.cx, y: p.cy })
      .then(() => {
        if (p.arm === "pending") p.arm = "ok";
      })
      .catch(() => {
        p.arm = "fail";
        p.own = false;
        if (press === p && p.crossed && !p.dragged && !p.voice) startDrag(p, null, 0, true);
      });
    // 长按（收起时）：按住说话
    if (!S.open && !mutable.vc)
      p.lt = setTimeout(() => {
        if (press === p && !p.dragged) {
          p.voice = true;
          disarm(p);
          vcStart("press");
        }
      }, VC_HOLD);
  });
  window.addEventListener("pointermove", (e) => {
    if (press && press.voice) return vcPressMove(e);
    if (!press || press.dragged || press.crossed) return;
    if (Math.hypot(e.screenX - press.x, e.screenY - press.y) > 4) {
      const p = press;
      p.crossed = true;
      if (p.arm === "fail") return startDrag(p, null, 0, true);
      // 程序在看光标：等它报越过（通常已经在路上）。万一 200ms 还没来（程序那边出了问题），退回系统拖动
      p.wait = setTimeout(() => {
        if (press === p && !p.dragged && !p.voice) {
          disarm(p);
          startDrag(p, null, 0, true);
        }
      }, 200);
    }
  });
  // 程序判定越过 4 像素：{ dx, dy } 按下点到那一刻光标的位移（逻辑像素），at 那一刻（离开始看光标的毫秒）。
  // 照原型：越过的那一步从按下算起（drag.px / drag.t 是按下时的位置和时间），算进第一次速度
  listen("orb-drag-start", ({ payload: d }) => {
    const p = press;
    if (!p || !p.own || p.dragged) return;
    if (p.voice || p.arm === "off") return void invoke("orb_drag_end").catch(() => {});
    const now = performance.now(),
      t = Math.min(p.armAt + (+d.at || 0), now);
    // 第一步的间隔：程序看到的按下到越过的毫秒（held）；没有时用按下事件的 timeStamp（常晚 30–40ms，间隔偏短）
    const dt = +d.held > 0 ? +d.held : Math.max(t - p.t, 1);
    startDrag(p, [{ dx: +d.dx || 0, dy: +d.dy || 0, dt, t }], t);
  });
  // 程序拖动线程每挪一步发来的位移（逻辑像素、毫秒），at 是读到光标的时刻，按它进到弹簧对应的那一步
  listen("orb-drag", ({ payload: d }) => {
    const p = press;
    if (!p || !p.own || !p.dragged) return;
    const t = d.at === undefined ? undefined : Math.min(p.armAt + d.at, performance.now());
    jellySample(d, t);
  });
  // Windows：程序发现主键已经松开（网页的松手事件丢了）
  listen("orb-drag-end", () => {
    if (press && press.dragged) release();
  });
  function cancelPress() {
    if (press && press.voice && mutable.vc && mutable.vc.mode === "press") vcCancel();
    if (press && press.dragged) return release();
    if (press) {
      clearTimeout(press.lt);
      clearTimeout(press.wait);
      disarm(press);
    }
    press = null;
  }
  window.addEventListener("pointercancel", cancelPress);
  orb.addEventListener("lostpointercapture", cancelPress);
  listen("orb-drag-cancel", cancelPress);
  // 唯一采样者第一次读数失败（例如 Wayland）：仍用网页判定 + 系统拖动。
  listen("orb-drag-unavailable", () => {
    const p = press;
    if (!p || p.dragged || p.voice || p.arm === "off") return;
    p.arm = "fail";
    p.own = false;
    if (p.crossed) startDrag(p, null, 0, true);
  });
  window.addEventListener("pointerup", release);
  async function release() {
    if (!press) return;
    const wasDrag = press.dragged,
      wasVoice = press.voice,
      own = press.own,
      // 网页已经看到越过 4px、程序报的越过还在路上就松手了（极快地一甩）：不算点击，停下程序、照常吸边
      flick = !wasDrag && !wasVoice && press.crossed;
    clearTimeout(press.lt);
    clearTimeout(press.wait);
    disarm(press);
    press = null;
    if (flick) {
      orb.classList.remove("dragging");
      await invoke("orb_drag_end").catch(() => {});
      dragEndAt = performance.now();
      return settle();
    }
    if (wasVoice) {
      orb.classList.remove("dragging");
      if (mutable.vc && mutable.vc.mode === "press") vcRelease();
      return;
    }
    orb.classList.remove("dragging");
    if (!wasDrag) {
      poke();
      toggle();
      return;
    }
    if (!own) return jellyRelease(false); // 系统拖动：照旧等窗口停下 350ms 后吸边（onMoved）
    // 松手：照原型（pointerup 时 drag = null、马上开始落定晃动）先停掉速度拉伸、开始晃动，
    // 再等程序停止跟随，马上吸边、记住位置（照原型：松手即吸附）
    jellyRelease(true);
    try {
      await invoke("orb_drag_end");
    } catch (_) {}
    dragEndAt = performance.now();
    clearTimeout(moveTimer);
    for (let i = 0; mutable.morphing && i < 20; i++) await new Promise((r) => setTimeout(r, 25)); // 贴边滑出等短动画
    settle();
  }
  orb.addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      toggle();
    }
  });
  orb.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    invoke("show_context_menu", { sharing: !!activeShare(S.conv), orb: orbBox() }).catch(toastErr);
  });
  // 卡片随内容长高：消息、横幅、面板一变就重新量。在观察回调里（微任务）当场量、当场改高度，
  // 不等下一帧：等 rAF 的话中间那一下内容已经比卡片高，贴底滚动会把用户气泡顶出去
  const card = $("#card");
  new MutationObserver(() => fitNow()).observe(card, {
    childList: true,
    subtree: true,
    characterData: true,
    attributes: true,
    attributeFilter: ["hidden", "class", "open"],
  });
  card.addEventListener("load", fitCard, true);
  // 拖完停下 350ms 后：贴边吸附 + 记住位置
  moveTimer = 0;
  appWin.onMoved(() => {
    if (stage.host) return;
    if (mutable.morphing || glide || hv.shown || orb.classList.contains("peel")) return; // 贴边滑出 / 缩回、弹出小泡不算拖动
    // 自己接管的拖动：松手时已经吸过边；拖动中和刚松手时程序挪窗口发来的 moved 不再重复处理
    if ((press && press.own) || performance.now() - (dragEndAt || -1e9) < 300) {
      if (S.open) $("#card").classList.remove("glassy");
      return;
    }
    dropStalePress(); // 系统拖动的松手事件被吞了：窗口在动就说明按下已经交给系统，不再留着
    orb.classList.remove("dragging");
    if (S.open) $("#card").classList.remove("glassy"); // 窗口挪了，底图对不上了
    clearTimeout(moveTimer);
    moveTimer = setTimeout(settle, 350);
  });
}

// 小球（展开时连同胶囊）在窗口里的矩形：右键菜单要避开它（原型 orbBox）
export function orbBox() {
  const r = orb.getBoundingClientRect();
  const cap = S.open ? $("#bar .cap") : null;
  const c = cap ? cap.getBoundingClientRect() : null;
  if (!c || !c.width) return { l: r.left, t: r.top, r: r.right, b: r.bottom };
  return { l: Math.min(r.left, c.left), t: r.top, r: Math.max(r.right, c.right), b: r.bottom };
}
