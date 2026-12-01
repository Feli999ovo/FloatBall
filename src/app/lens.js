// 玻璃透镜着色：照搬原型 design-reference/index.html 的 shadeGlass / env / win / lensK / renderOrb / renderCap。
// 原型拿整张壁纸做逐像素折射；拿不到底图时（画布被污染）退回纯色 #1a1640（26,22,64）当「身后」，
// 得到的就是原型那颗近乎不透明的深海军蓝内核。程序窗口是透明的、网页里拿不到桌面像素，
// 所以这里一律用原型的这个退化外观：身后 = 纯色 26,22,64，其余公式逐字照搬。
// 球 core = 1（深色内核），胶囊 core = 0（清透胶囊，同一种材质）。

const SR = 26,
  SG = 22,
  SB = 64; // 原型 drawWall() 的退化底色（= WALL_BASE #1a1640）
const BR = Math.min(255, SR * 1.6),
  BG = Math.min(255, SG * 1.6),
  BB = Math.min(255, SB * 1.6); // setBelow：球下「壁纸色 ×1.6」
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

// 球：原型 renderOrb（底色均匀，折射取样点不影响颜色，只保留着色）
export function renderOrb(cv, K = 1) {
  const { w, h, lw, lh } = sizeLens(cv);
  if (!lw || !lh) return;
  const key = `${w}x${h}|${K}`;
  if (cv.dataset.key === key) return;
  cv.dataset.key = key;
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
      shadeGlass(p, o, nx, ny, r, r, a, K);
    }
  }
  ctx.putImageData(img, 0, 0);
}

// 胶囊：原型 renderCap —— 法线 = 到中心线段的距离向量 / 半径（圆帽与直段同一公式）
export function renderCap(cv, K = 0) {
  const { dpr, lw, lh, w, h } = sizeLens(cv);
  if (!lw || !lh) return;
  const key = `${w}x${h}|${K}`;
  if (cv.dataset.key === key) return;
  cv.dataset.key = key;
  const ctx = cv.getContext("2d"),
    img = ctx.createImageData(w, h),
    p = img.data;
  const rr = Math.min(lh, lw) / 2,
    segA = rr,
    segB = Math.max(rr, lw - rr),
    my0 = lh / 2;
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
      shadeGlass(p, o, nx, ny, r, Math.abs(ddx) / rr, a, K);
    }
  }
  ctx.putImageData(img, 0, 0);
}

// 尺寸一变（设置里改小球大小、胶囊拉长 / 缩回）就重画
export function initLens() {
  const orbCv = document.querySelector("#orb .lens"),
    capCv = document.querySelector(".cap-lens");
  const draw = () => {
    if (orbCv) renderOrb(orbCv, 1);
    if (capCv) renderCap(capCv, 0);
  };
  draw();
  if (typeof ResizeObserver === "function") {
    const ro = new ResizeObserver(draw);
    if (orbCv) ro.observe(orbCv);
    if (capCv) ro.observe(capCv);
  }
  matchMedia(`(resolution: ${devicePixelRatio || 1}dppx)`).addEventListener?.("change", draw);
}
