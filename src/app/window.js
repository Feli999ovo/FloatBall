import { msgsEl, needsSetup } from "./appearance.js";
import { activeShare } from "./attach.js";
import { hv, hvHide, hvTrack, pauseHover } from "./hover.js";
import { calm, jellyDragStart, jellyGrab, jellyKick, jellyNow, jellyRelease, jellySample } from "./jelly.js";
import { grabCapLens, lensSoon, setCapBackdrop, syncLensWin } from "./lens.js";
import { barWidth, morph, morphing as morphRunning, morphTo } from "./morph.js";
import { mood, poke } from "./orb.js";
import {
  dismissPendingPeek,
  hidePeek,
  moreDd,
  moreOpen,
  peekBox,
  placeMore,
  releasePendingPeek,
  syncPendingCards,
  waitPendingPeek,
} from "./peek.js";
import { placeSlash, slashOpen } from "./slash.js";
import * as stage from "./stage.js";
import {
  $,
  appWin,
  ask,
  BIG_W,
  bigH,
  body,
  CAP_H,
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
  ORB_SIZE,
  OVER,
  orb,
  orbScale,
  PAD,
  S,
  T,
} from "./state.js";
import { pendingCards } from "./tasks.js";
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
  const k = size / ORB_SIZE;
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
      size = orb.offsetWidth || ORB_SIZE;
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
  const [p, s] = await Promise.all([appWin.outerPosition(), appWin.scaleFactor()]);
  return { x: p.x / s, y: p.y / s };
}

// 程序主线程被占住时（等确认的卡片、截图锁）窗口调用可能迟迟不返回：最多等 ms，过了就当已经生效，别让内容一直藏着
// 返回 true = 调用真的回来了（成功或出错），false = 超时
function soon(p, ms = 400) {
  return Promise.race([
    p.then(
      () => true,
      () => true,
    ),
    new Promise((r) => setTimeout(() => r(false), ms)),
  ]);
}

// 等网页拿到新的窗口尺寸，最多 300 毫秒
function sized(w, h) {
  return new Promise((r) => {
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
}

// 改窗口的大小和位置。窗口往左或往上长（缩）的时候，有一两帧画的还是旧版面，小球会闪到别处；
// 所以这种情况先挡掉旧版面，等新版面排好再显示。Windows 在原位临时画球（stage/bridge.rs）。
// Windows 改尺寸会重建 WebView 表面，第一次改尺寸前就得托住原位球。其它系统仍先原地长、最后原地缩。
// 藏起来的 resizing 放在 finally 里去掉：
// 窗口调用出错或迟迟不返回（等确认时收起，审计 s15b）也不会把小球一直藏着
export async function reshape(w, h, x, y, hide, relayout) {
  if (stage.host) {
    stage.setBox(w, h, x, y);
    relayout();
    syncHover();
    await stage.paint();
    return;
  }
  if (!hide) {
    await soon(appWin.setSize(new LogicalSize(w, h)));
    await soon(appWin.setPosition(new LogicalPosition(x, y)));
    await sized(w, h);
    relayout();
    return;
  }
  // 从 380×180 的小泡到 364×426 的卡片：挪窗前保留旧宽度，免得右侧锚点被挤走 16px。
  const grow = w >= innerWidth && h >= innerHeight,
    mixed = !grow && (w > innerWidth || h > innerHeight),
    // Windows：用窗口区域（SetWindowRgn，系统合成那一层当场生效）藏，不等网页把 opacity: 0 画出来（要两帧），藏着的时间短一大截；
    // 也不会像以前那样整块窗口没了区域、透明内容外露出一圈窗口边框（真机 s04 / s14 / s15b 收起时录到过）
    viaRegion = S.cfg?.platform === "windows",
    keep = regionTB;
  let shrinkAfter = !grow && !mixed;
  try {
    if (!viaRegion && (grow || mixed)) {
      const width = Math.max(w, innerWidth),
        height = Math.max(h, innerHeight);
      await soon(appWin.setSize(new LogicalSize(width, height)));
      await sized(width, height);
    }
    if (viaRegion) await regionNow(0, 1);
    else {
      body.classList.add("resizing");
      await frame();
      await frame(); // 等两帧：只等一帧时隐藏还没画出来，小球会在新窗口顶上闪一下（真机截图里见过）
    }
    const move = appWin.setPosition(new LogicalPosition(x, y));
    // 程序主线程被占住（真机 s14 → s15b：等确认时收起，窗口调用、区域、日志都迟迟不回）：窗口还没挪就不换版面 ——
    // 换了的话小球被排到还没挪动的大窗口左上角，看起来就是消失了、一直不回来。等挪动真的回来再换（窗口一直不动就一直是原来的版面，小球留在原处看得见）
    const moved = await soon(move);
    if (!moved) {
      jslog("挪窗口 400ms 没回：等它回来再换版面");
      if (viaRegion) await regionNow(...keep);
      body.classList.remove("resizing");
      await move.catch(() => {});
      // 窗口已经挪了，此时旧版面在错误位置，不再复制它。
      if (viaRegion) await regionNow(0, 1, false);
      else {
        body.classList.add("resizing");
        await frame();
        await frame();
      }
    }
    if (viaRegion && (moved || !shrinkAfter)) {
      // 已在旧锚点托住：只改一次最终尺寸，不先露着球长高再藏起来缩窄（s03）。
      // 慢挪窗时已撤过临时层，纯缩窗仍先露新版面再缩。
      await soon(appWin.setSize(new LogicalSize(w, h)).then(() => sized(w, h)));
      shrinkAfter = false;
    } else if (mixed) {
      await soon(appWin.setSize(new LogicalSize(w, h)));
      await sized(w, h);
    }
    relayout();
    await frame();
    if (viaRegion) await frame(); // 新版面画出来再露
  } finally {
    body.classList.remove("resizing");
    if (viaRegion) await regionNow(...keep);
  }
  if (shrinkAfter) {
    await soon(appWin.setSize(new LogicalSize(w, h)));
    await sized(w, h);
  }
}

// 卡片的毛玻璃底：网页画不出窗口后面的桌面，所以在展开之前让程序截下窗口将要盖住的那一块、模糊后垫在卡片下面。
// 只有 Windows 有；拿不到（macOS、超时、出错）就用不透明的底。图只在内存里，不保存、不外传。
// shortcut: 底图是展开那一刻截的，之后后面的窗口变了、或者拖动了悬浮球，就退回不透明的底；要实时的话得换成系统原生的毛玻璃。
export function grabBackdrop(r, a, wait = 250) {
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
  return Promise.race([shot, new Promise((res) => setTimeout(() => res(null), wait))]);
}

// 按收起后小球的位置（anchor）摆舞台。照原型往左长时胶囊以右端为锚、小球跟着胶囊左端走，收起时回到右端的 anchor。
// 展开着被拖动（stage.js 的 reposition 调进来，这时已经是 big）：传进来的是小球现在的位置，往左长时收起位置在它右边
// 「胶囊现在宽 − 球宽」处；换边了（拖过屏幕中线）就按新的一边重算，小球始终在胶囊左端、跟着光标不跳
let transition = 0,
  cardBox;
const flipOf = (a, v) => a.x - v.x > v.x + v.w - a.x - mutable.SMALL;
// 展开时小球在左端，往左长时收起后的位置在右边这么远
const ballOff = () => Math.max(0, barWidth() - (orb.offsetWidth || ORB_SIZE));
export function stageCard(p) {
  const v = stage.viewport(),
    side = mutable.SMALL;
  let anchor = { ...p };
  if (body.classList.contains("big")) {
    const off = ballOff(),
      at = (f) => ({ x: p.x + (f ? off : 0), y: p.y });
    anchor = at(flipOf(at(!!cardBox?.flipX), v));
  }
  S.anchor = { ...anchor };
  const above = anchor.y + side - v.y,
    below = v.y + v.h - anchor.y;
  const flipX = flipOf(anchor, v),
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

// 舞台里 #bar 按形变时间轴的宽度摆（morph.js 每帧写宽度）：往左长时右端（小球）不动
function barPosition() {
  if (!cardBox) return;
  const { x, bx, flipX } = cardBox;
  const bar = $("#bar");
  bar.style.left = `${bx - x - PAD + (flipX ? CAP_W - barWidth() : 0)}px`;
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
  if (cl?.same) {
    // 胶囊身后的桌面和上次一样：接着用手上那张
  } else if (cl) setCapBackdrop(cl.url, { x: cl.x, y: cl.y, w: cl.w, h: cl.h });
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
    if (wantsCard(view, from)) showCard();
    focusAsk();
    return;
  }
  const id = ++transition,
    reopen = open && body.classList.contains("big"); // 收起倒放途中又展开：从当前的样子正放回去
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
    hideCard();
    stageCard(p);
  }
  S.open = open;
  syncHover();
  // Both pieces stay mounted until the last frame. No opacity:0 on the container.
  if (open) {
    if (wantsCard(view, from)) showCard();
    else if (!reopen || !S.card) cardLater();
    body.classList.remove("collapsed");
    showView(view || "chat");
    fitNow();
    syncLensWin();
    if (!reopen) stageBackdrop(cardBox);
    appWin.setFocus().catch(() => {});
    eyesIdle();
  } else {
    clearTimeout(cardT);
    if (document.activeElement === ask) ask.blur();
    orb.focus({ preventScroll: true });
  }
  const done = morph(open, () => {
    barPosition();
    stage.paint();
  });
  jellyKick(open ? 0.06 : 0.07); // 原型 expand() 里 sv += 0.06、collapse() 里 sv += 0.07
  if (!(await done) || id !== transition || !stage.host) return;
  if (open) {
    focusAsk();
  } else {
    body.classList.add("collapsed");
    body.classList.remove("big", "flip-x", "flip-y");
    hideCard();
    $("#card").style.height = "";
    stage.small(S.anchor);
    restMood();
    syncHover();
    lensSoon(150, false);
    if (S.redock) {
      S.redock = 0;
      await settle(false);
    }
  }
  await stage.paint();
  if (!open && !S.open && pendingCards?.size) await syncPendingCards(pendingCards, S.conv);
}

/* ───────── 对话卡片（原型 openChat 的 .x-chat.on） ─────────
   照原型，点小球（和唤起快捷键、托盘「打开」）只把球拉成胶囊；有内容时卡片才从胶囊那一侧裁切着长出来 ——
   发送消息（文字飞进眼睛后 680ms，send.js）、点开时这条对话已经有消息（750ms，原型输入框聚焦时）、
   有等你确认的事、没配模型（卡片里是「先去设置」）、从菜单 / 小泡 / 快捷键打开某一页、拖进文件、截屏、划词、交给终端等（马上）。
   只有胶囊时只有胶囊那一条收鼠标，卡片那块透明的地方点到后面的窗口（舞台见 stage.js 的 measure，改真窗口见 fitNow）。 */
let cardT = 0;
export function showCard() {
  clearTimeout(cardT);
  if (!S.open || S.card) return;
  S.card = true;
  body.classList.add("card");
  fitNow();
  if (stage.host) stage.schedule();
}

// 收起后（或这次展开不要卡片）：卡片回到没出来的样子
function hideCard() {
  clearTimeout(cardT);
  S.card = false;
  body.classList.remove("card");
}

// 过 ms 毫秒打开卡片（发送后等字飞进眼睛）；这期间收起了就不开
export function showCardIn(ms) {
  clearTimeout(cardT);
  if (!ms) return showCard();
  cardT = setTimeout(showCard, ms);
}

// 这条对话里已经有消息（原型 msgs.length）
const hasMsgs = () => !!(msgsEl && msgsEl.children.length);

// 这次展开要不要马上出卡片：要打开某一页、拖进来的文件、有等你确认的事、还没设置模型 → 要；只是点开 → 只有胶囊
function wantsCard(view, from) {
  return !!view || !!from || !!(pendingCards && pendingCards.size) || needsSetup();
}

// 只开了胶囊：照原型点开后 750ms 时输入框聚焦，这条对话已经有消息就打开卡片（t0：点开的时刻，换版面花掉的时间算在里面）
function cardLater(t0 = performance.now()) {
  clearTimeout(cardT);
  cardT = setTimeout(
    () => {
      if (S.open && !S.card && hasMsgs()) showCard();
    },
    Math.max(0, 750 - (performance.now() - t0)),
  );
}

// 当前对话是否正在执行团队任务（只有团队事件给 task.team 置位；别的对话、单 Agent、普通工具都不算）
function teamRunning() {
  const t = S.conv?.task;
  return !!(t && t.st === "run" && t.team);
}

// 展开时眼睛照原型是待机的样子（原型「聆听」只给按住说话用、展开后没有悬停「好奇」）；出错、完成、等你这些有自己的计时，不在这里盖掉
function eyesIdle() {
  if (mutable.vc) return;
  if (/\bs-(sleep|curious|listen)\b/.test(orb.className) || (teamRunning() && /\bs-work\b/.test(orb.className)))
    mood("idle");
}

/* 展开（照原型 expand()）：先把窗口换成展开的版面 —— 小球留在屏幕上原来的地方、还是收起的样子（有舞台窗口时只是网页里挪个框，
   没有时改一次真窗口，往左 / 往上长时藏着换），再从小球开始走形变时间轴（morph.js）：压扁 + 腮红 → 拉伸 → 胶囊弹开；
   卡片有内容时才从胶囊那一侧裁切着长出来（见 showCard）。卡片被屏幕边推开、小球在新版面里不在原处时，先把整块版面反着推回去，
   照原型 250ms 后再用 0.6s 的弹簧曲线滑到位。
   from：拖文件吞完时小球窗口还是方块（feed.js 的 handoff）—— 照小球原来的位置算，排版面时换回小球版面。 */
let opening = null,
  dragRestore = null,
  pushed = null;
export async function expand(view, from, releasedAt) {
  // 上一次展开还在取位置、换版面（这时 S.open 还没设上）：等它排好，再切到要的页面，不再排一次版面
  if (opening) {
    await opening;
    if (S.open) {
      showView(view || "chat");
      if (wantsCard(view, from)) showCard();
      focusAsk();
    }
    return;
  }
  const p = expandNow(view, from, releasedAt);
  opening = p;
  try {
    await p;
  } finally {
    if (opening === p) opening = null;
  }
}

async function expandNow(view, from, releasedAt) {
  if (dragRestore) await dragRestore;
  dismissPendingPeek();
  const pendingGrow = waitPendingPeek();
  if (pendingGrow) await pendingGrow;
  const t0 = releasedAt ?? performance.now();
  const peek = !stage.host && !from && !S.open ? peekBox?.take() : null;
  if (peek?.kind === "pending") releasePendingPeek();
  // 形变的头一段 —— 压扁 + 腮红 + 眯眼，只动小球本身，
  // 和往哪边长、版面都无关 —— 在这里就开始，不等下面取窗口位置、显示器、换版面这几次程序调用（真机上约 20–35ms）；
  // 换好版面后 morphTo(true, dir) 只校正方向，同一个时钟走到 900ms
  const early =
    !stage.host &&
    !from &&
    !S.open &&
    !mutable.morphing &&
    !hv.showing &&
    !hv.shown &&
    !hv.hiding &&
    !peekBox &&
    !glide &&
    !docked &&
    !calm();
  if (early) {
    mutable.morphing = true;
    morphTo(true, undefined, undefined, t0);
    jellyKick(0.06);
  }
  if (hv.t || hv.showing || hv.shown || hv.hiding) await hvHide();
  if (peekBox) await hidePeek();
  // 贴边的球正在滑出 / 缩回：直接放到终点再按它换算；别的短动画时点下去：等它停稳再展开，不要吞掉这次点击
  await stopGlide();
  if (stage.host) return changeStage(true, view, from);
  // 收起还在倒放（版面还是展开的）：从当前的样子正放回去
  if (!S.open && morphRunning() && body.classList.contains("big")) {
    S.open = true;
    if (wantsCard(view, from)) showCard();
    else if (!S.card) cardLater();
    $("#app").style.transform = "";
    body.classList.remove("collapsed");
    showView(view || "chat");
    fitNow();
    focusAsk();
    eyesIdle();
    morphTo(true).then((ok) => {
      if (!ok) return;
      mutable.morphing = false;
      if (!S.card) fitNow();
    });
    jellyKick(0.06);
    return;
  }
  for (let i = 0; mutable.morphing && !morphRunning() && i < 20; i++) await new Promise((r) => setTimeout(r, 25));
  if (mutable.morphing && !morphRunning()) {
    jslog("展开被动画挡住");
    return;
  }
  if (S.open) {
    showView(view || "chat");
    if (wantsCard(view, from)) showCard();
    focusAsk();
    return;
  }
  mutable.morphing = true;
  hoverKey = "";
  invoke("orb_hover_watch", { cx: 0, cy: 0, r: 0 }).catch(() => {});
  const withCard = wantsCard(view, from);
  if (from) from.used = true;
  let started = false;
  try {
    const [anchor, a] = await Promise.all([from?.p || peek?.p || winPos(), monitorArea()]);
    S.anchor = { ...anchor };
    // 贴着边：先换算成完整露出来的位置，收起时再贴回去
    if (docked) {
      if (!orb.classList.contains("peel")) S.anchor.x -= docked * tuckShift();
      S.redock = docked;
      orb.classList.remove("peel");
      setDock(0);
    }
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
    // 小球在展开版面里的位置（收起的样子）和它现在的位置差多少：被屏幕边推开了
    const ORB = mutable.SMALL - PAD * 2,
      ox = flipX ? x + BIG_W - PAD - OVER - ORB : x + PAD + OVER,
      oy = flipY ? y + h - PAD - ORB : y + PAD,
      push = { x: S.anchor.x + PAD - ox, y: S.anchor.y + PAD - oy };
    const card = $("#card"),
      app = $("#app");
    card.classList.remove("glassy");
    // 截底图（卡片的毛玻璃底 + 胶囊透镜身后清晰的那一条，真机几十到几百毫秒）不等：以前等它，松手到形变第一帧要一百多毫秒。
    // 先发出截图再动：截到的还是展开前的桌面。卡片的底图到之前是不透明的底，到了再淡入毛玻璃；形变走完还没到、或者这期间又收起 / 拖动了，就不用它。
    // 胶囊截不到（老系统、macOS 没授权）退回卡片那张（Windows），再不行就是原型的纯色底
    const k = a.mon ? a.mon.s : 1,
      S0 = mutable.SMALL,
      row = flipY ? y + h - S0 : y,
      tok = (S.bdTok = {});
    const windows = S.cfg?.platform === "windows",
      side = Math.round(S0 * k),
      before = windows ? { x: Math.round(anchor.x * k), y: Math.round(anchor.y * k), width: side, height: side } : null;
    const bdP = grabBackdrop({ x, y, w: BIG_W, h }, a, 900),
      clP = grabCapLens({ x: x - S0 / 2, y: row - S0 * 0.5, w: BIG_W + S0, h: S0 * 2 }, k, before);
    hideCard();
    const shifted = windows && (x !== anchor.x || y !== anchor.y);
    await reshape(BIG_W, h, x, y, shifted || flipX || flipY || !!from || !!peek, () => {
      from?.relayout();
      peek?.relayout();
      body.classList.toggle("flip-x", flipX);
      body.classList.toggle("flip-y", flipY);
      body.classList.add("big");
      if (push.x || push.y) {
        app.style.transition = "none";
        app.style.transform = `translate(${push.x}px,${push.y}px)`;
      }
    });
    pushed = push.x || push.y ? { anchor: S.anchor, ...push } : null;
    syncLensWin();
    void body.offsetWidth; // 让小球先在新版面里排好，形变才是从小球原来的样子开始
    S.open = true;
    if (withCard) showCard();
    else cardLater(t0);
    body.classList.add("morph");
    // 输入区 620ms 渐显、推边 250ms 启动，都从松手计，不再叠加换窗耗时。
    const elapsed = early ? performance.now() - t0 : 0;
    $("#capsule").style.transitionDelay = early ? `${620 - elapsed}ms` : "";
    body.classList.remove("collapsed");
    showView(view || "chat");
    fitNow();
    Promise.all([bdP, clP]).then(([bd, cl]) => {
      if (S.bdTok !== tok || !S.open) return;
      if (cl?.same) {
        // 胶囊身后的桌面和上次一样：接着用手上那张
      } else if (cl) setCapBackdrop(cl.url, { x: cl.x, y: cl.y, w: cl.w, h: cl.h });
      else
        setCapBackdrop(bd, {
          x: Math.round(x * k),
          y: Math.round(y * k),
          w: Math.round(BIG_W * k),
          h: Math.round(h * k),
        });
      if (!bd || performance.now() - t0 > 900) return; // 形变走完还没到：卡片已经展开好了，底不再突然变
      card.style.setProperty("--bd", 'url("' + bd + '")');
      card.style.setProperty("--bd-size", BIG_W + "px " + h + "px");
      card.style.setProperty("--bd-pos", -card.offsetLeft + "px " + -card.offsetTop + "px");
      card.classList.add("glassy");
    });
    if (push.x || push.y)
      setTimeout(
        () => {
          if (!S.open || S.bdTok !== tok) return;
          app.style.transition = calm() ? "none" : "transform 0.6s cubic-bezier(0.34, 1.56, 0.64, 1)";
          app.style.transform = "";
          setTimeout(fitNow, 620);
        },
        Math.max(0, 250 - elapsed),
      );
    const done = morphTo(true, flipX ? -1 : 1);
    if (!early) jellyKick(0.06);
    started = true;
    // 不等形变走完就返回：调用方（发送、填输入框）马上能用展开的版面；走完时再放开别的动画
    done.then((ok) => {
      if (!ok) return;
      mutable.morphing = false;
      if (!S.card) fitNow(); // 形变结束，只留固定 74px 胶囊的命中区域
    });
    await appWin.setFocus().catch(() => {});
    if (S.open) {
      focusAsk();
      eyesIdle();
    }
  } finally {
    if (!started) {
      peek?.relayout();
      if (early && morphRunning()) morphTo(false); // 先开始的那一段倒回去
      mutable.morphing = false;
    }
  }
}

// 收起后眼睛回待机：只收掉「聆听」「好奇」这种跟着展开 / 悬停来的表情；
// 出错、完成等带计时的表情（mood(name, ms)）留着，到点自己回 idle，不能被收起盖掉（审计 s14）
function restMood() {
  if (/\bs-(listen|curious)\b/.test(orb.className)) mood("idle");
  else if (/\bs-idle\b/.test(orb.className) && teamRunning()) mood("work");
}

/* 收起（照原型 collapse()）：形变时间轴按 1.5 倍速倒放（约 600ms），卡片同时裁切着收回去；
   都放完后窗口再换回小球大小（有舞台窗口时只是网页里挪框，屏幕上什么都不动）。倒放途中又展开：由展开接着正放，这里不再换版面。 */
export async function collapse() {
  moreOpen(false);
  if (!S.open || (!stage.host && mutable.morphing && !morphRunning())) return;
  if (stage.host) return changeStage(false);
  mutable.morphing = true;
  S.open = false;
  S.bdTok = null; // 还没到的底图不再用
  clearTimeout(cardT);
  const t0 = performance.now();
  pauseHover();
  $("#capsule").style.transitionDelay = "";
  body.classList.add("morph", "collapsed");
  if (document.activeElement === ask) ask.blur();
  const app = $("#app");
  // 被工作区推开过：和倒放一起回到原位，不等最后一帧跳回去。用户拖过则用新锚点。
  const back = pushed?.anchor === S.anchor ? pushed : null;
  app.style.transition = back && !calm() ? "transform 0.6s cubic-bezier(0.34, 1.56, 0.64, 1)" : "none";
  app.style.transform = back ? `translate(${back.x}px,${back.y}px)` : "";
  // 倒放时胶囊会长回整颗球，别拿终态 74px 的裁区切掉上下沿。
  if (!S.card) {
    const [top, bottom] = solid($("#card"), 0, true),
      dy = back?.y || 0;
    setRegion(Math.max(0, top + Math.min(0, dy)), Math.min(innerHeight, bottom + Math.max(0, dy)));
  }
  const done = morphTo(false);
  jellyKick(0.07); // 原型 collapse() 里 sv += 0.07
  if (!(await done)) return; // 又展开了：展开接手
  // 卡片的裁切收回 0.38s（展开到一半就收起时形变比它短）
  const rest = 380 - (performance.now() - t0);
  if (rest > 0) await new Promise((r) => setTimeout(r, rest));
  if (S.open || morphRunning()) return;
  try {
    setRegion(0, 0); // 收起：整个小窗口都接鼠标
    const flipped = body.classList.contains("flip-x") || body.classList.contains("flip-y");
    // 展开时大窗口可能被工作区边界推开。先把球补回收起锚点，挪窗迟迟不回时也留在原位。
    const pos = await winPos();
    app.style.transition = "none";
    const p = S.anchor || pos,
      r = orb.getBoundingClientRect(),
      dx = p.x + PAD - (pos.x + r.left),
      dy = p.y + PAD - (pos.y + r.top);
    if (dx || dy) {
      const t = getComputedStyle(app).transform,
        m = t === "none" ? new DOMMatrix() : new DOMMatrix(t);
      app.style.transform = `translate(${m.m41 + dx}px,${m.m42 + dy}px)`;
    }
    const shifted = S.cfg?.platform === "windows" && (pos.x !== p.x || pos.y !== p.y);
    await reshape(mutable.SMALL, mutable.SMALL, p.x, p.y, shifted || flipped || !!dx || !!dy, () => {
      app.style.transform = "";
      pushed = null;
      hideCard();
      body.classList.remove("flip-x", "flip-y", "big");
      app.style.transition = "";
    });
    $("#card").style.height = "";
    restMood();
  } finally {
    mutable.morphing = false;
  }
  syncHover();
  // 收起后看一眼球身后的桌面变没变（展开期间可能变了）：不强制重截 —— 回到原位、桌面没变时只比指纹，
  // 不用把窗口设成「不进截图」，别人的录屏 / 共享屏幕里小球不会闪没一下（真机 s14 / s15b 收起后 +800ms 那一帧）
  lensSoon(150, false);
  if (S.redock) {
    S.redock = 0;
    settle(false);
  } // 展开前贴着边：缩回后贴回去
  if (!S.open && !morphRunning() && pendingCards?.size) await syncPendingCards(pendingCards, S.conv);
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
  } else if (shown($("#vHist"))) {
    const ro = $("#favRo");
    if (ro && shown(ro)) {
      const last = lastShown(ro);
      h = last ? needFor(card, ro, last, 14) : min;
    } else if (list) {
      const last = lastShown(list);
      h = last ? needFor(card, list, last, 12) : min;
    }
  }
  return Math.max(min, Math.min(max, h));
}

// 要接鼠标的一段（窗口里的逻辑像素）：卡片 + 胶囊，卡片外留 12 给阴影。
// 生成中卡片一行行往上长：多放开 80，长出来的那一行不用等这边的设置生效就能画出来（照原型每帧跟着内容长，不晚一帧）
const LEAD = 80;
function solid(card, h, closing = false) {
  // 只有胶囊（卡片还没出来）：只收胶囊那一条。胶囊照原型 74 高、和小球同一条中线，弹簧过冲、落定晃动留 6；
  // 卡片被屏幕边推开、整块版面正反着推回去时（#app 的 transform），推回前后两处都收
  if (!S.card) {
    const r = $("#bar").getBoundingClientRect(),
      half = (closing || morphRunning() ? Math.max(r.height, CAP_H) : CAP_H) / 2 + 6,
      mid = (r.top + r.bottom) / 2,
      t = getComputedStyle($("#app")).transform,
      dy = t && t !== "none" ? new DOMMatrix(t).m42 : 0;
    return [Math.max(0, Math.min(mid, mid - dy) - half), Math.min(innerHeight, Math.max(mid, mid - dy) + half)];
  }
  const lead = S.busy ? LEAD : 0;
  if (body.classList.contains("flip-y")) {
    const bottom = card.offsetTop + card.offsetHeight;
    return [Math.max(0, bottom - h - PAD - lead), innerHeight];
  }
  return [0, Math.min(innerHeight, card.offsetTop + h + PAD + lead)];
}

let cardRegion = "",
  regionTB = [0, 0];
function setRegion(top, bottom) {
  const key = top + "/" + bottom;
  cardRegion = S.card ? key : "";
  regionTB = [top, bottom];
  if (key === region) return;
  region = key;
  sendRegion(top, bottom);
}

// 区域一个一个设：上一个在程序里真正设完（不是等超时）才发下一个，排着队的只留最新的。
// 程序主线程被占住时（等确认的卡片）几个调用会攒着一起到，不排队的话「藏」可能落在「露」后面，小球就一直藏着（真机审计 s15b）
let regionBusy = null,
  regionNext = null;
function sendRegion(top, bottom, hold = false) {
  // 换窗时临时托住原位小球；普通命中条更新不需要。
  let bridge = null;
  if (hold) {
    const r = orb.getBoundingClientRect(),
      g = orb.querySelector(".glass").getBoundingClientRect(),
      need = orb.querySelector(".need").getBoundingClientRect(),
      alpha = (part) => Number(getComputedStyle(orb.querySelector(part)).opacity),
      // 读目标眼形，不把 CSS 交叉过渡中的两种透明度画成两副完整的眼睛。
      arc = orb.matches(".opening, .s-done, .s-sleep, .happy") || !!orb.querySelector(".face.squint"),
      eye = !arc && !orb.matches(".s-listen, .s-think, .s-work");
    let eyes = eye ? alpha(".face") : 0,
      arcs = arc ? alpha(".face") : 0;
    if (!arc && orb.matches(".s-think")) {
      // 眼和弧互斥；两项都正时传 [脸的透明度, 思考圈相位]。第一颗主点无延迟，直接读 CSS 时钟。
      const main = orb
        .querySelector(".orbit b:not([class])")
        ?.getAnimations?.()
        .find((a) => a.animationName === "orbit-m");
      eyes = alpha(".face");
      // 刚开始（或动画还没就绪）用 1 圈表示 0，不能误画成眼睛。
      if (eyes) arcs = main?.effect?.getComputedTiming().progress || 1;
    }
    bridge = [
      r.left,
      r.top,
      r.width,
      g.width,
      g.height,
      alpha(".ofade"),
      eyes,
      arcs,
      // 角标在漂浮 / 压扁的玻璃之外，位置和显隐都按实际 DOM，不随球面缩放。
      need.left + need.width / 2 - r.left,
      need.top + need.height / 2 - r.top,
      need.width,
      alpha(".need"),
    ];
  }
  regionNext = { strip: [top, bottom], bridge };
  if (!regionBusy)
    regionBusy = (async () => {
      while (regionNext) {
        const { strip, bridge } = regionNext;
        regionNext = null;
        // 一直不回话（程序卡死）也别把后面的都堵住：最多等 3 秒
        await soon(invoke("stage_hit", { frame: null, strip, bridge }), 3000);
      }
      regionBusy = null;
    })();
  return regionBusy;
}

// 等程序设好区域再往下走（reshape 拿它藏 / 露窗口；藏用的 0/1 不记成「原来的区域」）
function regionNow(top, bottom, hold = top === 0 && bottom === 1) {
  region = top + "/" + bottom;
  cardRegion = S.card ? region : "";
  return soon(sendRegion(top, bottom, hold), 200);
}

// 拖文件时不能像 reshape 那样裁到 1px。仍走同一条队列，保证撤层不会早于托球。
export function feedBridge(hold) {
  return regionNow(0, 0, hold);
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
    grow = h > card.offsetHeight || !card.style.height || (S.card && region !== cardRegion),
    menu = moreDd.classList.contains("present"),
    slash = slashOpen(),
    popupOpen = menu || slash,
    strip = stage.host ? null : solid(card, h);
  // 长高：先放开再长（同一帧里，原型也是每帧跟着内容长）；变矮：先变矮，画完两帧再收，卡片的边不会被切掉
  if (strip && grow && !popupOpen) setRegion(...strip);
  if (card.style.height !== h + "px") {
    card.style.height = h + "px";
    glassPos(card);
  }
  // 向上长的卡片每次变高都会移动按钮。按新位置排菜单，不能只在点开时量一次。
  const popups = [menu && placeMore(), slash && placeSlash()].filter(Boolean);
  if (stage.host) {
    body.style.setProperty("--dead", `${body.classList.contains("flip-y") ? 0 : S.cardMax - h}px`);
    stage.schedule();
    return;
  }
  const [top, bottom] = strip;
  body.style.setProperty("--dead", (body.classList.contains("flip-y") ? 0 : innerHeight - bottom) + "px");
  if (popups.length) {
    // 小窗的 strip 同时控制裁切和命中，合并菜单实际需要的那一段；不改变卡片高度。
    setRegion(
      Math.min(top, Math.floor(Math.min(...popups.map((p) => p.top)))),
      Math.max(bottom, Math.ceil(Math.max(...popups.map((p) => p.bottom)))),
    );
    return;
  }
  if (grow && !popupOpen) return;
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
      if (S.open && !$("#vChat").hidden && !document.activeElement?.closest?.("#vSkill, #vHo, #moreDd, #hideQ"))
        ask.focus();
    }, 30);
}

export async function settle(forceLens = true) {
  if (dragRestore || press?.resize) return; // 临时拖动窗口的左上角不是保存位置
  if (press?.dragged && !press.own && press.releaseHover) {
    // 系统拖动吞掉松手时，等窗口停稳再按最后的位置收边。
    const closing = press.releaseHover(true);
    dropStalePress();
    await closing;
    if (press) return;
  } else dropStalePress();
  if (mutable.morphing || hv.shown) return;
  if (stage.host) await stage.settled();
  const p = await winPos();
  if (S.open) {
    // 只有用户在展开状态下亲手拖动时才更新收起位置；展开时程序自己挪窗口（贴着屏幕边缩回来）不算
    if (!S.userMoved) return;
    S.userMoved = false;
    if (stage.host) {
      // p 是展开时小球（胶囊左端）的位置；往左长时收起位置在胶囊右端
      S.anchor = { x: p.x + (body.classList.contains("flip-x") ? ballOff() : 0), y: p.y };
      invoke("save_position", S.anchor).catch(() => {});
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
  lensSoon(150, forceLens); // 收起后重新贴边不能覆盖刚排好的可见刷新
}

export function initWindow() {
  /* ───────── 窗口：收起 / 展开 / 拖动 / 贴边 ───────── */
  mutable.fitNow = fitNow;
  // 贴边：side -1 左、1 右、0 不贴。贴着时窗口有一截在屏幕外，小球外侧被裁平；指针移上去时滑出来露出整颗球
  docked = 0;
  dragEndAt = 0;
  // 贴边位置 → 完整露出来的位置要挪多少（展开、指针移上来时用）。照原型 dockX 与悬停位置：
  // 贴边时小球盒子有 10% 在屏幕外（平边贴住屏幕边），滑出后盒子离屏幕边 14px（原型 96px 小球的值，按大小缩放）
  tuckShift = () => (mutable.SMALL - PAD * 2) * 0.1 + 14 * orbScale();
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
    if (!press) hvTrack(h.on);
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
    if (p?.arm === "waiting") p.arm = "off";
    else if (p && p.arm && p.arm !== "fail" && !p.dragged) {
      p.arm = "off";
      return invoke("orb_drag_end").catch(() => {});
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
    // 舞台按球心摆虚拟小窗，首个 stage:drag 前就要卸掉悬停留白，不挪宿主窗口。
    if (stage.host && hv.hiding) hv.box.finish?.();
    if (!sys) {
      if (p.margin) {
        const side = mutable.SMALL + p.margin * 2;
        p.resize = appWin.setSize(new LogicalSize(side, side)).then(
          () => {
            body.style.setProperty("--pad", `${PAD + p.margin}px`);
            return true;
          },
          () => false,
        );
      }
      return jellyDragStart(firsts, t0);
    }
    // 系统拖动：没有速度，也就没有弹性；Windows 上它还会吞掉松手事件，弹簧别一直等着
    p.own = false;
    jellyRelease(false);
    appWin.startDragging().catch(() => {});
  }
  orb.addEventListener("pointerdown", async (e) => {
    // 右键：菜单松手才弹，按下时先让程序截好玻璃底图，菜单出来得快
    if (e.button === 2) invoke("ctx_prefetch").catch(() => {});
    if (e.button !== 0) return;
    // cx/cy：按下点在窗口里的位置（逻辑像素）；拖动时程序让光标一直按在小球的这一点上。
    // armAt：调 orb_drag_begin 的时刻，程序报来的毫秒（at，离它开始看光标）加上它就是网页的时间轴
    const oldMargin = dragRestore && body.style.getPropertyValue("--pad") ? 16 : 0;
    const p = (press = {
      x: e.screenX,
      y: e.screenY,
      cx: e.clientX - oldMargin,
      cy: e.clientY - oldMargin,
      // 原型弹簧过冲约 38%，叠加玻璃、呼吸与晃动。普通小窗口临时每边再留 16px；
      // 舞台按变形后的边界绘制，胶囊、悬停等已扩窗，不改变抓取点。
      margin: 0,
      t: evTime(e),
      dragged: false,
      voice: false,
      lt: 0,
      own: true,
      arm: "waiting",
      armAt: performance.now(),
    });
    jellyGrab();
    try {
      orb.setPointerCapture(e.pointerId);
    } catch (_) {}
    // 前一轮已松手但还没收边：先接住这次按下，等原窗口复位后再让程序接管。
    if (dragRestore) await dragRestore;
    if (hv.showing || (hv.hiding && !hv.box.finish)) {
      // 已在换版面，等这一步结束，用球在窗口里的位移换算原按下点，不用移动后的光标。
      const before = orb.getBoundingClientRect();
      await (hv.showing || hv.hiding);
      const after = orb.getBoundingClientRect();
      p.cx += after.left - before.left;
      p.cy += after.top - before.top;
    }
    if (press !== p || p.arm !== "waiting") return;
    if (hv.hiding && !stage.host) {
      const box = hv.box;
      box.grab = new Promise((resolve) => {
        p.releaseHover = (moved = false, end) => {
          // 快拖松手也立即封住这次收边；连按要等复位，不能覆盖还在等原生末步的抓点。
          if (moved) box.finish?.();
          resolve(end ? end.then(() => moved) : moved);
          return hv.hiding;
        };
      });
    } else if (!stage.host && !S.open && !calm() && Math.abs(innerWidth - mutable.SMALL) < 2) p.margin = 16;
    p.arm = "pending";
    p.armAt = performance.now();
    invoke("orb_drag_begin", { x: p.cx, y: p.cy, small: p.margin ? mutable.SMALL : 0 })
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
          p.releaseHover?.();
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
        if (press === p && !p.dragged && !p.voice && p.arm !== "waiting") {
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
    if (!p || !p.own || p.dragged || p.arm === "waiting") return;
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
      press.releaseHover?.();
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
    // 点击以松手实际派发为准；事件 timeStamp 可能比上一帧还早，不能拿来回填形变。
    const releasedAt = performance.now();
    const wasDrag = press.dragged,
      wasVoice = press.voice,
      own = press.own,
      resize = press.resize,
      releaseHover = press.releaseHover,
      // 网页已经看到越过 4px、程序报的越过还在路上就松手了（极快地一甩）：不算点击，停下程序、照常吸边
      flick = !wasDrag && !wasVoice && press.crossed;
    clearTimeout(press.lt);
    clearTimeout(press.wait);
    const stopped = disarm(press);
    press = null;
    if (flick) {
      orb.classList.remove("dragging");
      // 只有第一笔 end 等原生放完最后一步；重复调用会立即返回，不能用来判断缩窗时机。
      const end = stopped || invoke("orb_drag_end").catch(() => {});
      await (releaseHover ? releaseHover(true, end) : end);
      dragEndAt = performance.now();
      if (!press) return settle();
      return;
    }
    if (!wasDrag) releaseHover?.();
    if (wasVoice) {
      orb.classList.remove("dragging");
      if (mutable.vc && mutable.vc.mode === "press") vcRelease();
      return;
    }
    orb.classList.remove("dragging");
    if (!wasDrag) {
      if (S.open) collapse();
      else {
        poke(); // 腮红；压扁、拉伸、弹开都从松手时刻起算
        expand(undefined, undefined, releasedAt);
      }
      return;
    }
    if (!own) {
      releaseHover?.(true);
      return jellyRelease(false); // 系统拖动：照旧等窗口停下 350ms 后吸边（onMoved）
    }
    // 松手：照原型（pointerup 时 drag = null、马上开始落定晃动）先停掉速度拉伸、开始晃动，
    // 再等程序停止跟随，马上吸边、记住位置（照原型：松手即吸附）
    jellyRelease(true);
    const end = invoke("orb_drag_end").catch(() => null);
    let restored = true;
    if (resize) {
      dragRestore = (async () => {
        try {
          // 程序只返回实际挪动过的边距；扩窗没赶上松手或失败时不补位置。
          const [margin, grew] = await Promise.all([end, resize]);
          restored = margin !== null;
          if (!grew) return;
          const deadline = performance.now() + 100;
          while (!press && jellyNow() > 0.12 && performance.now() < deadline) await frame();
          const pos = await winPos();
          if (S.open || stage.host || body.classList.contains("big")) {
            restored = false;
            return;
          }
          body.style.removeProperty("--pad");
          if (margin) await appWin.setPosition(new LogicalPosition(pos.x + margin, pos.y + margin));
          await appWin.setSize(new LogicalSize(mutable.SMALL, mutable.SMALL));
          syncHover();
        } catch (e) {
          restored = false;
          toastErr(e);
        } finally {
          body.style.removeProperty("--pad");
          dragRestore = null;
        }
      })();
      await dragRestore;
    } else await (releaseHover ? releaseHover(true, end) : end);
    dragEndAt = performance.now();
    clearTimeout(moveTimer);
    if (press || !restored) return;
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
    if (e.pointerType === "touch") return;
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
    if (press?.own || (!press?.releaseHover && performance.now() - (dragEndAt || -1e9) < 300)) {
      if (S.open) $("#card").classList.remove("glassy");
      return;
    }
    if (!press?.releaseHover) dropStalePress(); // 悬停扩窗的系统拖动要等停稳才能交还窗口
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
