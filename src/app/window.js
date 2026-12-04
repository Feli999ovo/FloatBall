import { msgsEl, needsSetup } from "./appearance.js";
import { activeShare } from "./attach.js";
import { hv, hvHide } from "./hover.js";
import { calm, jellyDragStart, jellyGrab, jellyKick, jellyRelease, jellySample } from "./jelly.js";
import { morphing as morphRunning, morphTo } from "./morph.js";
import { mood, poke } from "./orb.js";
import { hidePeek, peekBox } from "./peek.js";
import { boxOffset, frame, reshape, setVPos, stage, syncHit, vPos } from "./stage.js";
import {
  $,
  appWin,
  ask,
  BIG_W,
  bigH,
  body,
  CAP_W,
  invoke,
  jslog,
  listen,
  mutable,
  OVER,
  orb,
  PAD,
  S,
  T,
} from "./state.js";
import { pendingCards } from "./tasks.js";
import { toastErr } from "./toast.js";
import { showView } from "./views.js";
import { VC_HOLD, vcCancel, vcStart } from "./voice.js";
import { vcPressMove, vcRelease } from "./voice-finish.js";
import { measureCap, measureOrb } from "./window-glass.js";

export { frame, reshape };
export let docked, tuckShift, press, moveTimer, dragEndAt;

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

async function slideTo(from, to, y, out) {
  const g = { at: from, to, y, out, busy: null };
  glide = g;
  const t0 = performance.now(),
    quiet = calm();
  while (glide === g) {
    const u = quiet ? 1 : Math.min((performance.now() - t0) / SLIDE_MS, 1);
    g.at = from + (to - from) * slideEase(u);
    g.busy = setVPos(g.at, y).catch(() => {});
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
  if (jump) await setVPos(g.to, g.y).catch(() => {});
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
  // 拿不到显示器信息时（个别 Linux 环境）退回到网页的 screen 对象
  const fallback = () => ({
    x: screen.availLeft || 0,
    y: screen.availTop || 0,
    w: Math.max(screen.availWidth || 0, 1280),
    h: Math.max(screen.availHeight || 0, 720),
  });
  try {
    // 舞台窗口比小球大得多，贴着屏幕边时大半在别的屏上：按小球（虚拟窗口）的中心找它在哪块屏
    let m = null;
    if (stage.on && T.window.availableMonitors) {
      const p = await appWin.outerPosition(),
        s = await appWin.scaleFactor(),
        o = boxOffset(),
        cx = p.x + (o.x + stage.box.w / 2) * s,
        cy = p.y + (o.y + stage.box.h / 2) * s;
      const all = await T.window.availableMonitors();
      m = all.find(
        (x) =>
          cx >= x.position.x &&
          cx < x.position.x + x.size.width &&
          cy >= x.position.y &&
          cy < x.position.y + x.size.height,
      );
    }
    if (!m) m = await T.window.currentMonitor();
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

// 「窗口」左上角在屏幕上的位置（逻辑像素）。有舞台窗口时是小球那块虚拟窗口的（见 stage.js）
export async function winPos() {
  return vPos();
}

// 卡片的毛玻璃底：网页画不出窗口后面的桌面，所以在展开之前让程序截下窗口将要盖住的那一块、模糊后垫在卡片下面。
// 只有 Windows 有；拿不到（macOS、超时、出错）就用不透明的底。图只在内存里，不保存、不外传。
// wait：最多等多少毫秒，过了就当拿不到。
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

/* 展开（照原型 expand()）：先把「窗口」换成展开的版面 —— 小球留在屏幕上原来的地方、还是收起的样子（有舞台窗口时只是网页里挪个框，
   没有时藏着改一次真窗口），再从小球开始走形变时间轴（morph.js）：压扁 + 腮红 → 拉伸 → 胶囊弹开；卡片同时从胶囊那一侧裁切着长出来
   （原型 openChat 的 .x-chat.on）。卡片被屏幕边推开、小球在新版面里不在原处时，先把整块版面反着推回去，
   照原型 250ms 后再用 0.6s 的弹簧曲线滑到位。
   from：拖文件吞完时「窗口」还是方块（feed.js 的 handoff）—— 照小球原来的位置算，排版面时换回小球版面。 */
let opening = null,
  cardT = 0;

/* 对话卡片（原型 openChat 的 .x-chat.on）：照原型，点小球（和唤起快捷键、托盘「打开」）只把球拉成胶囊；
   有内容时卡片才从胶囊那一侧裁切着长出来 —— 发送消息（文字吞进眼睛后 680ms）、点开时这条对话已经有消息（750ms，原型输入框聚焦时）、
   有等你确认的事（马上）、从菜单 / 小泡 / 快捷键打开某一页、拖进文件、截屏、划词、交给终端等（和展开同时）。
   只有胶囊时，卡片那块透明的地方不收鼠标（点到后面的窗口），见 barHit。 */
export function showCard() {
  clearTimeout(cardT);
  if (!S.open || S.card) return;
  S.card = true;
  body.classList.add("card");
  stage.only = null;
  syncHit();
}

// 收起后（或这次展开不要卡片）：卡片回到没出来的样子
function hideCard() {
  clearTimeout(cardT);
  S.card = false;
  body.classList.remove("card");
}

// 过 ms 毫秒打开卡片（发送后等字吞进眼睛）；这期间收起了就不开
export function showCardIn(ms) {
  clearTimeout(cardT);
  if (!ms) return showCard();
  cardT = setTimeout(showCard, ms);
}

// 这条对话里已经有消息（原型 msgs.length）
const hasMsgs = () => !!(msgsEl && msgsEl.children.length);

// 只有胶囊时收鼠标的那一条：胶囊展开后的全长（往左长时右端不动，往右长时左端不动）。胶囊弹开带过冲（宽到约 297）、
// 落定晃动和收起那一下弹簧都以不动的一端为支点往外伸，长的那一头多留胶囊长的 12%，其余各边留 6 像素；
// 卡片被屏幕边推开、整块版面正反着推回去时（#app 的 transform），推回前后两处都收
function barHit() {
  const r = $("#bar").getBoundingClientRect(),
    flip = body.classList.contains("flip-x"),
    m = 6,
    o = CAP_W * 0.12,
    x = flip ? r.right - CAP_W - o : r.left;
  const t = getComputedStyle($("#app")).transform,
    k = t && t !== "none" ? new DOMMatrix(t) : null;
  const rects = [{ x: x - m, y: r.top - m, w: CAP_W + o + m * 2, h: r.height + m * 2 }];
  if (k && (k.m41 || k.m42)) rects.push({ ...rects[0], x: rects[0].x - k.m41, y: rects[0].y - k.m42 });
  return rects;
}

// 这次展开要不要卡片：要打开某一页、拖进来的文件、有等你确认的事、还没设置模型（卡片里是「先去设置」）→ 要；只是点开 → 只有胶囊
function wantsCard(view, from) {
  return !!view || !!from || !!(pendingCards && pendingCards.size) || needsSetup();
}

// 只开了胶囊：照原型 750ms 时输入框聚焦，这条对话已经有消息就打开卡片
function cardLater() {
  clearTimeout(cardT);
  cardT = setTimeout(() => {
    if (S.open && !S.card && hasMsgs()) showCard();
  }, 750);
}

export async function expand(view, from) {
  // 上一次展开还在取位置、换版面（这时 S.open 还没设上）：等它排好，再切到要的页面，不再排一次版面
  if (opening) {
    await opening;
    if (S.open) {
      showView(view || "chat");
      if (wantsCard(view)) showCard();
      focusAsk();
    }
    return;
  }
  const p = expandNow(view, from);
  opening = p;
  try {
    await p;
  } finally {
    if (opening === p) opening = null;
  }
}

async function expandNow(view, from) {
  // 最常见的点开（收起着、没在动、没有小泡 / 气泡、没贴边）：形变的头一段 —— 压扁 + 腮红 + 眯眼，只动小球本身，
  // 和往哪边长、版面都无关 —— 在这里就开始，不等下面取窗口位置、显示器、换版面这几次程序调用（真机上约 20–35ms）；
  // 换好版面后 morphTo(true, dir) 从当前的 T 接着走，不跳
  const early =
    !from && !S.open && !mutable.morphing && !hv.shown && !hv.hiding && !peekBox && !glide && !docked && !calm();
  if (early) {
    mutable.morphing = true;
    morphTo(true);
    jellyKick(0.06); // 在形变之后排进下一帧：先算形变、再算弹簧
  }
  if (hv.shown || hv.hiding) await hvHide();
  if (peekBox) await hidePeek();
  // 贴边的球正在滑出 / 缩回：直接放到终点再按它换算；别的短动画时点下去：等它停稳再展开，不要吞掉这次点击
  await stopGlide();
  // 收起还在倒放（版面还是展开的）：从当前的样子正放回去
  if (!S.open && morphRunning() && body.classList.contains("big")) {
    S.open = true;
    if (wantsCard(view, from)) showCard();
    else {
      hideCard();
      stage.only = barHit;
      syncHit();
      cardLater();
    }
    body.classList.remove("collapsed");
    showView(view || "chat");
    focusAsk();
    mood("listen");
    morphTo(true).then((ok) => ok && (mutable.morphing = false));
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
  const withCard = wantsCard(view, from);
  if (from) from.used = true;
  let started = false;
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
    // 卡片放在胶囊上方（照原型）；只有贴着屏幕顶、上面放不下时才翻到下面。两边都放不下就挪窗口
    const h = bigH(),
      above = S.anchor.y + mutable.SMALL - a.y - 4,
      below = a.y + a.h - S.anchor.y - 4;
    const flipY = above >= h || above > below;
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
    // 截底图（整块屏幕截图 + 模糊，真机约 30–60ms，最多等 250ms）不等它：以前等它，松手到形变第一帧 103ms，现在约 14ms（压扁那段先开始）。
    // 先发出截图再动：截到的还是展开前的桌面。卡片照原型的时刻裁切着长出来，底图到之前是卡片同款的不透明底，到了再淡入毛玻璃；
    // 形变走完（900ms）还没到、或者这期间又收起 / 拖动了，就一直用不透明的底
    const bdP = grabBackdrop({ x, y, w: BIG_W, h }, a, 900),
      tok = (S.bdTok = {});
    // 只开胶囊：换版面时收鼠标的区域就只给胶囊那一条
    hideCard();
    stage.only = withCard ? null : barHit;
    await reshape(BIG_W, h, x, y, !stage.on && (flipX || flipY || !!from), () => {
      from?.relayout();
      body.classList.toggle("flip-x", flipX);
      body.classList.toggle("flip-y", flipY);
      body.classList.add("big");
      if (push.x || push.y) {
        app.style.transition = "none";
        app.style.transform = `translate(${push.x}px,${push.y}px)`;
      }
    });
    void body.offsetWidth; // 让小球先在新版面里排好，形变才是从小球原来的样子开始
    S.open = true;
    if (withCard) showCard();
    else cardLater();
    body.classList.add("morph");
    body.classList.remove("collapsed");
    showView(view || "chat");
    bdP.then((bd) => {
      if (S.bdTok !== tok || !S.open) return;
      measureCap(bd, BIG_W);
      if (!bd) return;
      card.style.setProperty("--bd", 'url("' + bd + '")');
      card.style.setProperty("--bd-size", BIG_W + "px " + h + "px");
      card.style.setProperty("--bd-pos", -card.offsetLeft + "px " + -card.offsetTop + "px");
      card.classList.add("glassy");
    });
    if (push.x || push.y)
      setTimeout(() => {
        if (!S.open) return;
        app.style.transition = calm() ? "none" : "transform 0.6s cubic-bezier(0.34, 1.56, 0.64, 1)";
        app.style.transform = "";
      }, 250);
    const done = morphTo(true, flipX ? -1 : 1);
    if (!early) jellyKick(0.06);
    started = true;
    await appWin.setFocus();
    focusAsk();
    mood("listen");
    // 不等形变走完就返回：调用方（发送、填输入框）马上能用展开的版面；走完时再放开别的动画
    done.then((ok) => ok && (mutable.morphing = false));
  } finally {
    if (!started) {
      if (early && morphRunning()) morphTo(false); // 先开始的那一段倒回去
      if (!S.open) stage.only = null;
      mutable.morphing = false;
    }
  }
}

/* 收起（照原型 collapse()）：形变时间轴按 1.5 倍速倒放（约 600ms），卡片同时裁切着收回去；
   都放完后「窗口」再换回小球大小（有舞台窗口时只是网页里挪框，屏幕上什么都不动）。
   倒放途中又展开：由展开接着正放，这里不再换版面。 */
export async function collapse() {
  if (!S.open || (mutable.morphing && !morphRunning())) return;
  mutable.morphing = true;
  S.open = false;
  S.bdTok = null; // 还没到的底图不再用
  clearTimeout(cardT);
  const t0 = performance.now();
  body.classList.add("morph", "collapsed");
  if (document.activeElement === ask) ask.blur();
  const app = $("#app");
  app.style.transition = "none";
  app.style.transform = "";
  const done = morphTo(false);
  jellyKick(0.07); // 原型 collapse() 里 sv += 0.07
  if (!(await done)) return; // 又展开了：展开接手
  // 卡片的裁切收回 0.38s（展开到一半就收起时形变比它短）
  const rest = 380 - (performance.now() - t0);
  if (rest > 0) await new Promise((r) => setTimeout(r, rest));
  if (S.open || morphRunning()) return;
  try {
    const flipped = body.classList.contains("flip-x") || body.classList.contains("flip-y");
    const p = S.anchor || (await winPos());
    stage.only = null;
    await reshape(mutable.SMALL, mutable.SMALL, p.x, p.y, !stage.on && flipped, () => {
      hideCard();
      body.classList.remove("flip-x", "flip-y", "big");
      app.style.transition = "";
    });
    // 展开时的「在听 / 好奇」回到待机；出错、完成、等你这些有自己的计时，不在这里盖掉（以前出错表情只露 0.3 秒）
    if (!S.busy && /\bs-(listen|curious)\b/.test(orb.className)) mood("idle");
  } finally {
    mutable.morphing = false;
  }
  if (S.redock) {
    S.redock = 0;
    settle();
  } // 展开前贴着边：缩回后贴回去
}

export function toggle() {
  S.open ? collapse() : expand();
}

export function focusAsk() {
  if (!$("#vChat").hidden) setTimeout(() => ask.focus(), 30);
}

export async function settle() {
  dropStalePress();
  if (mutable.morphing || hv.shown) return;
  const p = await winPos();
  if (S.open) {
    // 只有用户在展开状态下亲手拖动时才更新收起位置；展开时程序自己挪窗口（贴着屏幕边缩回来）不算
    if (!S.userMoved) return;
    S.userMoved = false;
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
    await setVPos(x, y);
    setTimeout(() => (mutable.morphing = false), 60);
  }
  invoke("save_position", { x, y }).catch(() => {});
  setTimeout(() => measureOrb({ x, y }), 400); // 等吸边动画停下再量身后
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
    startDrag(p, [{ dx: +d.dx || 0, dy: +d.dy || 0, dt: Math.max(t - p.t, 1), t }], t);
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
  window.addEventListener("pointercancel", () => {
    if (press && press.voice && mutable.vc && mutable.vc.mode === "press") vcCancel();
    if (press && press.dragged) return release();
    if (press) {
      clearTimeout(press.lt);
      clearTimeout(press.wait);
      disarm(press);
    }
    press = null;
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
      if (!S.open) poke(); // 点开：腮红（原型 poke()；压扁由形变时间轴做）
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
    invoke("show_context_menu", { sharing: !!activeShare(S.conv) }).catch(toastErr);
  });
  // 拖完停下 350ms 后：贴边吸附 + 记住位置
  moveTimer = 0;
  appWin.onMoved(() => {
    if (mutable.morphing || glide || hv.shown || orb.classList.contains("peel")) return; // 贴边滑出 / 缩回、弹出小泡不算拖动
    // 自己接管的拖动：松手时已经吸过边；拖动中和刚松手时程序挪窗口发来的 moved 不再重复处理
    if ((press && press.own) || performance.now() - (dragEndAt || -1e9) < 300) {
      if (S.open) {
        $("#card").classList.remove("glassy");
        S.bdTok = null;
      }
      return;
    }
    dropStalePress(); // 系统拖动的松手事件被吞了：窗口在动就说明按下已经交给系统，不再留着
    orb.classList.remove("dragging");
    // 窗口挪了，底图对不上了（还没到的也不用了）
    if (S.open) {
      $("#card").classList.remove("glassy");
      S.bdTok = null;
    }
    clearTimeout(moveTimer);
    moveTimer = setTimeout(settle, 350);
  });
}
