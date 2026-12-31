// 玻璃透镜着色：照搬原型 design-reference/index.html 的 samp / setBelow / shadeGlass / env / win / lensK / renderOrb / renderCap。
// 原型拿整张壁纸做逐像素折射：取样点 = 球心 − n·R·k(r)，k = 0.55 + 1.6r⁴，所以球里看到的是身后桌面倒过来、
// 边上压缩的影像，再叠中心压暗、深海军蓝偏色、Fresnel 房间反射和边缘色散。
// 程序窗口是透明的、网页拿不到桌面像素，所以底图由程序截（lens_backdrop）：球心周围约 2.3R 见方的一块，
// 截的时候窗口临时不进截图，图只在内存里。胶囊同样：展开前用 lens_backdrop 截胶囊将要盖住的那一条（清晰的桌面，不是卡片的毛玻璃图）。
// 没有底图（macOS 没授权、老系统、截图失败）就退回原型画布被污染时的纯色 #1a1640（26,22,64），即深海军蓝内核。
// 球 core = 1（深色内核），胶囊 core = 0（清透胶囊，同一种材质）。

import * as stage from "./stage.js";
import { appWin, body, invoke, mutable, orb, S } from "./state.js";

const FALL = [26, 22, 64]; // 原型 drawWall() 的退化底色（= WALL_BASE #1a1640）
let SR = FALL[0],
  SG = FALL[1],
  SB = FALL[2]; // 双线性取样结果
let BR = 0,
  BG = 0,
  BB = 0; // setBelow：球下「壁纸色 ×1.6」
const EOX = 0,
  EOY = 0; // 原型的光标视差偏移；程序窗口外拿不到指针，固定为 0
let ER = 0,
  EG = 0,
  EB = 0;

const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const sstep = (a, b, v) => {
  const t = clamp((v - a) / (b - a), 0, 1);
  return t * t * (3 - 2 * t);
};

// 窗户：矩形 [x0,x1]×[y0,y1]，软边 .015；内部天空渐变 上 #EAF2FF → 下 #FFF4E6，乘强度 I；cols×rows 窗格，窗棂宽 .025
function win(rx, ry, x0, x1, y0, y1, I, cols, rows) {
  const m =
    sstep(x0 - 0.015, x0 + 0.015, rx) *
    (1 - sstep(x1 - 0.015, x1 + 0.015, rx)) *
    sstep(y0 - 0.015, y0 + 0.015, ry) *
    (1 - sstep(y1 - 0.015, y1 + 0.015, ry));
  if (m <= 0) return;
  let mull = 1;
  for (let k = 1; k < cols; k++)
    mull = Math.min(mull, sstep(0.008, 0.017, Math.abs(rx - (x0 + ((x1 - x0) * k) / cols))));
  for (let k = 1; k < rows; k++)
    mull = Math.min(mull, sstep(0.008, 0.017, Math.abs(ry - (y0 + ((y1 - y0) * k) / rows))));
  const t = clamp((ry - y0) / (y1 - y0), 0, 1),
    s = 255 * I;
  const wr = (234 / 255 + (1 - 234 / 255) * t) * s,
    wg = (242 / 255 + ((244 - 242) / 255) * t) * s,
    wbl = (1 - (25 / 255) * t) * s;
  const a = m * mull;
  ER += (wr - ER) * a;
  EG += (wg - EG) * a;
  EB += (wbl - EB) * a;
}

// 环境：程序化小房间 —— 地平线（上墙 .12 / 下地 .05）+ 左上高窗 + 右上窄暗窗 + 下方暖色反光
function env(rx, ry) {
  const v = (0.12 + (0.05 - 0.12) * sstep(0.12, 0.18, ry)) * 255;
  ER = EG = EB = v;
  win(rx, ry, -0.8, -0.2, -0.95, -0.35, 1, 2, 3);
  win(rx, ry, 0.35, 0.6, -0.9, -0.5, 0.45, 1, 1);
  const bb = sstep(0.6, 0.72, ry);
  if (bb > 0) {
    ER += (BR - ER) * bb;
    EG += (BG - EG) * bb;
    EB += (BB - EB) * bb;
  }
  ER = Math.min(255, ER * 1.8);
  EG = Math.min(255, EG * 1.8);
  EB = Math.min(255, EB * 1.8);
}

// 统一玻璃材质：中心暗化 0.372·(1−r²)，向深海军蓝 #0E1030 偏 15%·(1−r)·K；Fresnel 混入环境反射
function shadeGlass(p, i, nx, ny, r, ends, alpha, K) {
  const rc = Math.min(r, 1),
    z = Math.sqrt(1 - rc * rc),
    r2 = rc * rc;
  const dkO = 1 - 0.372 * (1 - r2),
    dkC = 0.9 * (1 - 0.13 * sstep(0, 0.95, ny));
  const dk = dkC + (dkO - dkC) * K,
    tn = 0.15 * (1 - rc) * K;
  let cr = SR * dk,
    cg = SG * dk,
    cb = SB * dk;
  cr += (14 - cr) * tn;
  cg += (16 - cg) * tn;
  cb += (48 - cb) * tn;
  const zr = Math.max(z, 0.08),
    rx = 2 * zr * nx - EOX,
    ry = 2 * zr * ny - EOY;
  if (rc > 0.5) {
    env(rx * 1.015, ry * 1.015);
    const er = ER;
    env(rx * 0.985, ry * 0.985);
    const eb = EB;
    env(rx, ry);
    ER = er;
    EB = eb;
  } else env(rx, ry);
  const mC = Math.max(sstep(-0.62, -0.86, ny), sstep(0.45, 0.9, ends)),
    m = mC + (1 - mC) * K;
  const f = (0.6 + 0.4 * K) * m * (0.1 + 0.9 * (1 - z) ** 3);
  cr = cr * (1 - f) + ER * f;
  cg = cg * (1 - f) + EG * f;
  cb = cb * (1 - f) + EB * f;
  p[i] = cr;
  p[i + 1] = cg;
  p[i + 2] = cb;
  p[i + 3] = alpha * 255;
}

// 底图：{ d: 像素, iw, ih: 图的大小, x, y, w, h: 截下的那块在整个桌面上的位置（物理像素） }
let orbBd = null,
  capBd = null,
  ver = 0;
// 窗口左上角（物理像素）和缩放：拖动时跟着 onMoved 更新，取样点 = 窗口位置 + CSS 坐标 × 缩放
let wpos = { x: 0, y: 0 },
  scale = devicePixelRatio || 1;

// 原型 samp：双线性取样，坐标是窗口里的 CSS 像素，结果写入 SR/SG/SB；超出底图取边缘像素
function samp(bd, x, y) {
  if (!bd) {
    SR = FALL[0];
    SG = FALL[1];
    SB = FALL[2];
    return;
  }
  const { d, iw, ih } = bd;
  x = clamp(((wpos.x + x * scale - bd.x) * iw) / bd.w - 0.5, 0, iw - 1);
  y = clamp(((wpos.y + y * scale - bd.y) * ih) / bd.h - 0.5, 0, ih - 1);
  const x0 = x | 0,
    y0 = y | 0,
    x1 = Math.min(x0 + 1, iw - 1),
    y1 = Math.min(y0 + 1, ih - 1),
    fx = x - x0,
    fy = y - y0;
  const a = (y0 * iw + x0) * 4,
    b = (y0 * iw + x1) * 4,
    c = (y1 * iw + x0) * 4,
    e = (y1 * iw + x1) * 4;
  const w0 = (1 - fx) * (1 - fy),
    w1 = fx * (1 - fy),
    w2 = (1 - fx) * fy,
    w3 = fx * fy;
  SR = d[a] * w0 + d[b] * w1 + d[c] * w2 + d[e] * w3;
  SG = d[a + 1] * w0 + d[b + 1] * w1 + d[c + 1] * w2 + d[e + 1] * w3;
  SB = d[a + 2] * w0 + d[b + 2] * w1 + d[c + 2] * w2 + d[e + 2] * w3;
}
function setBelow(bd, x, y) {
  samp(bd, x, y);
  BR = Math.min(255, SR * 1.6);
  BG = Math.min(255, SG * 1.6);
  BB = Math.min(255, SB * 1.6);
}
const lensK = (r) => {
  const rc = Math.min(r, 1),
    r2 = rc * rc;
  return 0.55 + 1.6 * r2 * r2;
};

// 原型 sizeLens：画布像素 = 布局尺寸 × min(dpr, 1.5)
function sizeLens(cv) {
  const dpr = Math.min(devicePixelRatio || 1, 1.5),
    lw = cv.offsetWidth,
    lh = cv.offsetHeight;
  const w = Math.max(1, Math.round(lw * dpr)),
    h = Math.max(1, Math.round(lh * dpr));
  if (cv.width !== w) cv.width = w;
  if (cv.height !== h) cv.height = h;
  return { dpr, lw, lh, w, h };
}

// 球：原型 renderOrb —— 实心玻璃球（n≈1.5），取样点 = 球心 − (nx,ny)·R·k(r)
export function renderOrb(cv, K = 1, bd = orbBd) {
  const { w, h, lw, lh } = sizeLens(cv);
  if (!lw || !lh) return;
  const rb = cv.getBoundingClientRect(),
    cx = rb.left + rb.width / 2,
    cy = rb.top + rb.height / 2,
    Rx = rb.width / 2,
    Ry = rb.height / 2;
  const key = bd
    ? `${w}x${h}|${K}|${ver}|${Math.round(wpos.x + cx * scale)},${Math.round(wpos.y + cy * scale)}|${Math.round(Rx)}`
    : `${w}x${h}|${K}|-`;
  if (cv.dataset.key === key || !Rx || !Ry) return;
  cv.dataset.key = key;
  setBelow(bd, cx, cy + Ry * 1.15);
  const ctx = cv.getContext("2d"),
    img = ctx.createImageData(w, h),
    p = img.data,
    Rp = Math.min(w, h) / 2;
  for (let j = 0; j < h; j++) {
    const ny = ((j + 0.5) / h) * 2 - 1;
    for (let i = 0; i < w; i++) {
      const nx = ((i + 0.5) / w) * 2 - 1,
        r = Math.sqrt(nx * nx + ny * ny),
        o = (j * w + i) * 4;
      const a = clamp((1 - r) * Rp + 0.5, 0, 1);
      if (!a) {
        p[o + 3] = 0;
        continue;
      }
      const k = lensK(r);
      samp(bd, cx - nx * Rx * k, cy - ny * Ry * k);
      shadeGlass(p, o, nx, ny, r, r, a, K);
    }
  }
  ctx.putImageData(img, 0, 0);
}

// 胶囊：原型 renderCap —— 法线 = 到中心线段的距离向量 / 半径（圆帽与直段同一公式）
export function renderCap(cv, K = 0, bd = capBd) {
  const { dpr, lw, lh, w, h } = sizeLens(cv);
  if (!lw || !lh) return;
  const cb = cv.getBoundingClientRect(),
    cx = cb.left + cb.width / 2,
    cy = cb.top + cb.height / 2;
  const key = bd
    ? `${w}x${h}|${K}|${ver}|${Math.round(wpos.x + cx * scale)},${Math.round(wpos.y + cy * scale)}`
    : `${w}x${h}|${K}|-`;
  if (cv.dataset.key === key) return;
  cv.dataset.key = key;
  const Sx = cb.width / lw,
    Sy = cb.height / lh;
  const ctx = cv.getContext("2d"),
    img = ctx.createImageData(w, h),
    p = img.data;
  const rr = Math.min(lh, lw) / 2,
    Ryc = rr * Sy,
    Rxc = rr * Sx,
    segA = rr,
    segB = Math.max(rr, lw - rr),
    my0 = lh / 2;
  setBelow(bd, cx, cy + (cb.height / 2) * 1.15);
  for (let j = 0; j < h; j++) {
    const ly = (j + 0.5) / dpr,
      dy = ly - my0;
    for (let i = 0; i < w; i++) {
      const lx = (i + 0.5) / dpr,
        ccx = clamp(lx, segA, segB);
      const ddx = lx - ccx,
        dist = Math.sqrt(ddx * ddx + dy * dy),
        o = (j * w + i) * 4;
      const r = dist / rr,
        nx = ddx / rr,
        ny = dy / rr;
      const a = clamp((rr - dist) * dpr + 0.5, 0, 1);
      if (!a) {
        p[o + 3] = 0;
        continue;
      }
      if (bd) {
        const k = lensK(r),
          bx = cx + (ccx - lw / 2) * Sx * 0.9;
        samp(bd, bx - nx * Rxc * k, cy - ny * Ryc * k);
      } else samp(null);
      shadeGlass(p, o, nx, ny, r, Math.abs(ddx) / rr, a, K);
    }
  }
  ctx.putImageData(img, 0, 0);
}

// 底图 data URL 解码成像素
function decode(url, rect) {
  return new Promise((res) => {
    const im = new Image();
    im.onload = () => {
      try {
        const c = document.createElement("canvas");
        c.width = im.naturalWidth;
        c.height = im.naturalHeight;
        const g = c.getContext("2d", { willReadFrequently: true });
        g.drawImage(im, 0, 0);
        res({ d: g.getImageData(0, 0, c.width, c.height).data, iw: c.width, ih: c.height, ...rect });
      } catch (_) {
        res(null);
      }
    };
    im.onerror = () => res(null);
    im.src = url;
  });
}

let orbCv,
  capCv,
  drawQ = 0,
  core = null; // 形变途中的材质参数（原型 coreK，球 1 → 胶囊 0），null = 不在形变里
const draw = () => {
  drawQ = 0;
  if (core !== null) {
    if (orbCv && core.xf < 1) renderOrb(orbCv, core.k);
    if (capCv && core.xf > 0) renderCap(capCv, core.k);
    return;
  }
  if (orbCv && !S.open) renderOrb(orbCv, 1);
  if (capCv && S.open) renderCap(capCv, 0);
};

// 展开 / 收起形变（morph.js）每帧报来 coreK 和胶囊淡入量 xf：照原型球和胶囊都按同一个 coreK 画（球拉伸时由暗心渐清）。
// 逐像素重画不便宜，k 按 0.05 取整，一次形变最多重画二十来次；k = null 形变结束，回到球 1 / 胶囊 0
export function lensCore(k, xf = 0) {
  if (k === null) {
    if (core === null) return;
    core = null;
    draw();
    return;
  }
  const q = Math.round(k * 20) / 20,
    was = core;
  core = { k: q, xf };
  if (!was || was.k !== q || was.xf > 0 !== xf > 0 || was.xf < 1 !== xf < 1) draw();
}
// 拖动中：用最后一张底图加上窗口的偏移，一帧最多画一次
const drawSoon = () => {
  if (!drawQ) drawQ = requestAnimationFrame(draw);
};

// 取球心周围一块：原型取样最远约 2.15R（k(1)·R），留到 2.3R；窗口自己的矩形不算进指纹
let sig = null,
  busy = false,
  movedAt = 0,
  run = 0, // 连续几次检查都发现桌面变了（视频、动画）：检查间隔从 3 秒翻倍退到 24 秒，少让别人录屏里的小球闪
  nextAt = 0;
export async function refreshLens(force, keepVisible = false) {
  if (busy || !orbCv || S.open || mutable.morphing) return;
  busy = true;
  try {
    const gen = stage.host?.generation;
    const [p, s, sz] = stage.host
      ? [{ x: stage.host.origin[0], y: stage.host.origin[1] }, stage.host.scale, stage.screenBall()]
      : await Promise.all([appWin.outerPosition(), appWin.scaleFactor(), appWin.outerSize()]);
    // 启动时的停稳刷新可能还在等窗口几何，用户就已松手展开。不要再发过期的稳态请求。
    if (gen !== stage.host?.generation || S.open || mutable.morphing) return;
    wpos = { x: p.x, y: p.y };
    scale = s || 1;
    // 用 #orb 的位置和画布的布局尺寸：小球在呼吸、漂浮，量里面那层会每次差一两个像素，指纹就对不上了
    const r = orb.getBoundingClientRect(),
      half = Math.ceil(2.3 * (orbCv.offsetWidth / 2)) + 2;
    const cx = p.x + (r.left + r.width / 2) * scale,
      cy = p.y + (r.top + r.height / 2) * scale,
      side = Math.round(half * 2 * scale);
    const res = await invoke("lens_backdrop", {
      x: Math.round(cx - side / 2),
      y: Math.round(cy - side / 2),
      w: side,
      h: side,
      wx: sz.x ?? p.x,
      wy: sz.y ?? p.y,
      ww: sz.width,
      wh: sz.height,
      hint: [force || !orbBd ? null : sig, keepVisible],
    });
    if (gen !== stage.host?.generation || S.open || mutable.morphing) return;
    if (!res) {
      // 刚收起时不为刷新而隐去录屏里的球。补不上就留到空闲时再截。
      if (keepVisible) return;
      if (orbBd) {
        orbBd = null;
        sig = null;
        ver++;
        draw();
      }
      return;
    }
    sig = res.sig;
    if (!res.url) {
      run = 0; // 桌面没变（或只变了零星一点，程序端按变化面积判断）
      return;
    }
    if (!force) run++;
    const bd = await decode(res.url, { x: res.x, y: res.y, w: res.w, h: res.h });
    if (!bd || gen !== stage.host?.generation || S.open) return;
    orbBd = bd;
    ver++;
    draw();
  } catch (_) {
    // 拿不到就保持现在的底（没有底图时是原型的纯色）
  } finally {
    busy = false;
  }
}

let soonT = 0;
// 停稳（settle）、收起（collapse）之后：等吸边动画停下再强制截一次
export function lensSoon(ms = 150, force = true) {
  clearTimeout(soonT);
  soonT = setTimeout(() => refreshLens(force, !force && (!S.cfg || S.cfg.platform === "windows")), ms);
}

// 胶囊的底图：展开前截胶囊将要盖住的那一条（r 是桌面上的逻辑像素，k 是缩放），和小球一样用 lens_backdrop：
// Windows 展开时只用干净缓存补图，不为底图把窗口排除出录屏；补不上就用卡片底。
// 上一次胶囊底图截的哪块（物理像素）、它的指纹：同一块、桌面没变就不再截（不用把窗口设成不进截图，别人的录屏里小球不闪），
// 这时返回 { same: true }，接着用手上那张
let capShot = null;
export async function grabCapLens(r, k, before) {
  try {
    // 展开即将改真窗口，沿用换窗前的小球矩形，避免异步量到大窗口。
    const ball = before || (stage.host && stage.screenBall());
    const [p, sz] = ball ? [ball, ball] : await Promise.all([appWin.outerPosition(), appWin.outerSize()]);
    const rect = [r.x, r.y, r.w, r.h].map((v) => Math.round(v * k)).join(),
      known = capShot && capShot.rect === rect && capBd ? capShot.sig : null;
    const shot = invoke("lens_backdrop", {
      x: Math.round(r.x * k),
      y: Math.round(r.y * k),
      w: Math.round(r.w * k),
      h: Math.round(r.h * k),
      wx: p.x,
      wy: p.y,
      ww: sz.width,
      wh: sz.height,
      // 配置尚未返回时也保守处理；舞台同样不应为展开而排除整扇 Windows 窗口。
      hint: [known, !!before || !S.cfg || S.cfg.platform === "windows"],
    }).catch(() => null);
    // 平常 100ms 左右；截屏提问正占着截图锁之类的情况别让展开干等
    const res = await Promise.race([shot, new Promise((ok) => setTimeout(() => ok(null), 500))]);
    if (res && !res.url && known !== null && res.sig === known) return { same: true };
    if (res && res.url) capShot = { rect, sig: res.sig };
    return res && res.url ? res : null;
  } catch (_) {
    return null;
  }
}

// 胶囊的底图（rect 是它在桌面上的位置，物理像素）；没有就用纯色
export async function setCapBackdrop(url, rect) {
  capBd = url ? await decode(url, rect) : null;
  ver++;
  if (capCv) capCv.dataset.key = "";
  draw();
}

// 窗口换了位置和大小（展开 / 收起）之后：取样点按新的窗口位置算
export async function syncLensWin() {
  try {
    const [p, s] = stage.host
      ? [{ x: stage.host.origin[0], y: stage.host.origin[1] }, stage.host.scale]
      : await Promise.all([appWin.outerPosition(), appWin.scaleFactor()]);
    wpos = { x: p.x, y: p.y };
    scale = s || 1;
    drawSoon();
  } catch (_) {}
}

// 尺寸一变（设置里改小球大小、胶囊拉长 / 缩回）就重画；收起时每 3 秒看一眼身后变没变（指纹 + 变化面积，见 lens_backdrop），
// 连续变（视频、动画）就把间隔退到 6、12、24 秒
export function initLens() {
  orbCv = document.querySelector("#orb .lens");
  capCv = document.querySelector(".cap-lens");
  draw();
  if (typeof ResizeObserver === "function") {
    const ro = new ResizeObserver(draw);
    if (orbCv) ro.observe(orbCv);
    if (capCv) ro.observe(capCv);
  }
  matchMedia(`(resolution: ${devicePixelRatio || 1}dppx)`).addEventListener?.("change", draw);
  appWin.onMoved?.((e) => {
    if (!e || !e.payload) return;
    wpos = { x: e.payload.x, y: e.payload.y };
    movedAt = performance.now();
    drawSoon();
  });
  // 展开 / 收起时换画布：展开画胶囊，收起画球
  new MutationObserver(drawSoon).observe(body, { attributes: true, attributeFilter: ["class"] });
  setInterval(() => {
    if (document.hidden || S.open || !body.classList.contains("collapsed")) return;
    if (mutable.morphing || orb.classList.contains("dragging") || performance.now() - movedAt < 1000) return;
    const now = performance.now();
    if (now < nextAt) return;
    nextAt = now + (run >= 2 ? Math.min(3000 * 2 ** (run - 1), 24000) : 0) - 100;
    refreshLens(false);
  }, 3000);
}
