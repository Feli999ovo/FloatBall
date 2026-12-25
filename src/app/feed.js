import { hv, hvHide } from "./hover.js";
import { mood } from "./orb.js";
import * as stage from "./stage.js";
import { $, appWin, body, LogicalPosition, LogicalSize, mutable, orb, PAD, S } from "./state.js";
import { frame, winPos } from "./window.js";

/* ───────── 拖文件到球上：靠近变大、眼睛盯着文件，放下后文件飞进球心「吞一口」（照原型 startFeed / endFeed / swallow） ─────────
   原型的球 96 像素，这里 72：球上的尺寸（文件卡、「近」的距离、眼睛摆幅）都 ×0.75，时长和曲线照搬。
   收起时窗口只有小球那么大，放不下涟漪和文件卡：文件一进来就把窗口扩成以小球为中心的方块，小球留在原地；结束后缩回。
   不直接用 reshape（悬停入口那样改大小 + 挪位置全程藏着）：只往右下长 / 缩的那一步版面不变、小球不动，不用藏，
   只有「挪窗口 + 版面推回去」这一步要藏，而且窗口大小不变、不用等网页拿到新尺寸 —— 藏着的时间短很多（真机录制里那一帧小球不见）。 */
const FLY = 300, // 文件卡飞到球心
  SHRINK = 150, // 在球里从 1 缩到 0.2
  D = FLY + SHRINK,
  GULP = 800, // 大口吞（.gulp）
  DIGEST = 600, // 消化 + 打嗝（.digest .happy）
  NEAR = 105, // 文件离球心这么近算「靠近」：眼睛摆得更大、文件卡放大一点（原型 140）
  REACH = 120, // 远处眼睛摆幅随距离加到满（原型 160）
  AMP_NEAR = 8.1, // 眼睛摆幅（脸的坐标）：近 / 远（原型 9 / 6，脸按 80 单位画）
  AMP_FAR = 5.4,
  CW = 33, // 文件卡 33×42（原型 44×56）
  CH = 42,
  GROW = 110, // 收起时扩成边长 2×GROW 的方块：放得下 2.4 倍的涟漪
  LEAVE_MS = 120; // 指针在 WebView 的几个子窗口之间移动时会先 leave 再 enter：等一下再算离开

export let fp, busy;
let card, raf, ex, ey, box, growing, leaveT, moving;

const center = () => {
  const r = orb.getBoundingClientRect();
  const c = stage.local({ x: r.left + r.width / 2, y: r.top + r.height / 2 });
  return [c.x, c.y];
};

function tick() {
  raf = 0;
  if (!fp) return;
  const [cx, cy] = center(),
    dx = fp.x - cx,
    dy = fp.y - cy,
    d = Math.hypot(dx, dy) || 1,
    near = d < NEAR;
  const amp = near ? AMP_NEAR : AMP_FAR,
    k = near ? 1 : Math.min(d / REACH, 1);
  ex += ((dx / d) * amp * k - ex) * 0.12;
  ey += ((dy / d) * amp * k - ey) * 0.12;
  orb.style.setProperty("--lx", ex.toFixed(2) + "px");
  orb.style.setProperty("--ly", ey.toFixed(2) + "px");
  card.style.transform = `translate(${fp.x - CW / 2}px,${fp.y - CH / 2}px) rotate(-8deg) scale(${near ? 1.1 : 1})`;
  stage.schedule();
  raf = requestAnimationFrame(tick);
}

// 窗口往左上挪 / 往右下挪，同时把版面反方向推：先藏起来（等两帧，确认藏住的那一帧画出来了），挪完再等一帧显示。
// 窗口大小不变，网页不用等新尺寸，藏着的只有一次挪窗口的时间
async function shift(x, y, relayout) {
  body.classList.add("resizing");
  relayout();
  try {
    await frame();
    await frame();
    await appWin.setPosition(new LogicalPosition(x, y));
    await frame();
  } finally {
    body.classList.remove("resizing");
  }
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
    const f = () => ok() && done();
    const t = setTimeout(done, 300);
    addEventListener("resize", f);
  });
}

async function grow() {
  if (box || S.open || mutable.morphing) return;
  if (hv.shown) await hvHide();
  if (!fp || S.open || mutable.morphing) return;
  if (stage.host) {
    box = { p: stage.ballPos() };
    body.classList.add("feeding");
    stage.schedule();
    return;
  }
  mutable.morphing = true;
  try {
    const p = await winPos(),
      ORB = mutable.SMALL - PAD * 2,
      off = GROW - mutable.SMALL / 2,
      side = GROW * 2;
    box = { p };
    // 1 位置不动只往右下长：版面贴着左上，小球不动，不用藏
    await appWin.setSize(new LogicalSize(side, side));
    await sized(side, side);
    // 2 藏着往左上挪 off、版面往右下推 off：小球回到屏幕上原来的地方。
    // 挪的过程中到的 over 还是旧窗口里的坐标（文件卡会往左上跳一下），先不用，挪完下一个 over 再跟上
    moving = true;
    await shift(p.x - off, p.y - off, () => {
      body.classList.add("feeding");
      $("#app").style.padding = `${GROW - ORB / 2}px 0 0 ${GROW - ORB / 2}px`;
      // 文件位置是旧窗口里的坐标：窗口往左上长了 off，跟着挪
      if (fp) fp = { x: fp.x + off, y: fp.y + off };
    });
  } finally {
    moving = false;
    mutable.morphing = false;
  }
}

// 方块版面换回小球版面
function unfeed() {
  body.classList.remove("feeding");
  $("#app").style.padding = "";
}

async function shrink() {
  await growing;
  if (!box) return;
  const { p } = box;
  box = null;
  if (stage.host) {
    unfeed();
    stage.schedule();
    return;
  }
  mutable.morphing = true;
  try {
    // 1 藏着挪回原位、版面推回左上（窗口还是方块）
    await shift(p.x, p.y, unfeed);
    // 2 位置不动往左上缩回小球大小：只裁掉右下的空白，不用藏
    await appWin.setSize(new LogicalSize(mutable.SMALL, mutable.SMALL));
    await sized(mutable.SMALL, mutable.SMALL);
  } finally {
    mutable.morphing = false;
  }
}

/* 吞完要展开对话：不先缩回小球再展开（两次藏着改窗口，中间小球闪出来一下，真机录制里见过），
   直接把方块交给展开 —— 它从小球原来的位置算卡片放哪、藏着改一次窗口、排版面时顺手换回小球版面。
   展开没用上（被别的动画挡住等）就照常缩回：feedRestore */
function handoff() {
  const { p } = box;
  box = null;
  return { p, relayout: unfeed, used: false };
}

export function feedRestore(from) {
  if (!from || from.used) return;
  box = { p: from.p };
  growing = null;
  return shrink();
}

// 文件进来 / 在窗口里移动（窗口里的 CSS 像素；拿不到位置就当在球的左下方）
export function feedOver(pos) {
  clearTimeout(leaveT);
  leaveT = 0;
  if (busy) return;
  if (!pos) {
    const [cx, cy] = center();
    pos = fp || { x: cx - 40, y: cy + 30 };
  }
  if (!moving || !fp) fp = { x: pos.x, y: pos.y };
  if (orb.classList.contains("s-feed")) return;
  mood("feed");
  card.getAnimations().forEach((a) => a.cancel());
  card.classList.add("on");
  ex = ey = 0;
  if (!raf) raf = requestAnimationFrame(tick);
  growing = grow();
}

function endFeed() {
  fp = null;
  cancelAnimationFrame(raf);
  raf = 0;
  card.classList.remove("on");
  orb.style.removeProperty("--lx");
  orb.style.removeProperty("--ly");
  if (orb.classList.contains("s-feed")) mood("idle");
  return shrink();
}

export function feedLeave() {
  if (busy || !fp || leaveT) return;
  leaveT = setTimeout(() => {
    leaveT = 0;
    endFeed();
  }, LEAVE_MS);
}

/* 放下：文件卡沿弧线飞进球心、在球里缩小消失 → 大口吞 → 消化、打嗝 → 恢复。动画全部放完（窗口也缩回）后返回。
   willOpen：吞完要不要展开对话（读完文件才知道）；要展开就不缩回窗口，返回交给展开的方块（见 handoff），否则返回 null。
   正在吞上一个时又来一次 drop（重复的事件）返回 null，调用方忽略它 */
export function feedSwallow(pos, willOpen) {
  clearTimeout(leaveT);
  leaveT = 0;
  if (busy) return null;
  if (!fp || !orb.classList.contains("s-feed")) return endFeed();
  busy = true;
  if (pos) fp = { x: pos.x, y: pos.y };
  const [cx, cy] = center(),
    { x: sx, y: sy } = fp,
    qx = (sx + cx) / 2 + (cy - sy) * 0.35,
    qy = (sy + cy) / 2 - (cx - sx) * 0.35,
    f = [];
  fp = null;
  cancelAnimationFrame(raf);
  raf = 0;
  orb.style.removeProperty("--lx");
  orb.style.removeProperty("--ly");
  for (let i = 0; i <= 8; i++) {
    const k = i / 8,
      t = k * k * (3 - 2 * k),
      u = 1 - t,
      px = u * u * sx + 2 * u * t * qx + t * t * cx,
      py = u * u * sy + 2 * u * t * qy + t * t * cy;
    f.push({
      offset: (k * FLY) / D,
      transform: `translate(${px - CW / 2}px,${py - CH / 2}px) rotate(${-8 + t * 20}deg) scale(1)`,
      opacity: 1,
    });
  }
  const end = `translate(${cx - CW / 2}px,${cy - CH / 2}px) rotate(40deg) scale(.2)`;
  f.push({ offset: 0.97, transform: end, opacity: 1 });
  f.push({ offset: 1, transform: end, opacity: 0 });
  card.animate(f, { duration: D, easing: "linear", fill: "forwards" });
  const face = $("#face");
  return new Promise((done) => {
    setTimeout(() => {
      card.classList.remove("on");
      mood("idle");
      orb.classList.add("gulp", "eat");
    }, D);
    setTimeout(() => {
      orb.classList.remove("gulp");
      orb.classList.add("digest", "happy");
    }, D + GULP);
    setTimeout(
      async () => {
        face.classList.add("snap");
        orb.classList.remove("digest", "happy", "eat", "gulp");
        void face.offsetWidth;
        face.classList.remove("snap");
        let from = null;
        try {
          await growing;
          if (box && (await willOpen)) from = handoff();
          else await shrink();
        } finally {
          busy = false;
          done(from);
        }
      },
      D + GULP + DIGEST,
    );
  });
}

export function initFeed() {
  fp = null;
  busy = false;
  raf = 0;
  ex = ey = 0;
  box = null;
  growing = null;
  leaveT = 0;
  moving = false;
  card = $("#feedCard");
}
