import { appWin, BIG_W, bigH, body, invoke, jslog, LogicalPosition, LogicalSize, mutable } from "./state.js";

/* ───────── 舞台窗口（Windows / macOS，见 src-tauri/src/stage.rs）─────────
   以前展开、收起、悬停小泡、回复气泡、录音气泡、拖文件都要改窗口的大小和位置。WebView 的下一帧和窗口变化不同步：
   窗口往左上长（缩）的那一帧，画面还是旧的、贴在新窗口的左上角 —— 小球跳到别处，藏起来又是空一帧（Windows 真机录到过）。
   现在小球窗口一直是这些动画要用的最大尺寸，小球放在正中；「窗口」改成网页里的一个框（body 的位置和大小，下面叫虚拟窗口），
   各处照旧按屏幕坐标算虚拟窗口放哪、怎么排版，只是不再改真窗口：每一帧都是网页自己画的，和窗口无关，不会再跳、也不会空帧。
   透明的地方不挡桌面：只有虚拟窗口那一块收鼠标（Windows 设窗口区域，macOS 轮询光标切换忽略鼠标），别处的点击穿到后面的窗口；
   虚拟窗口和以前的真窗口一样大，挡住的范围和以前完全一样。
   不支持的平台（Linux）stage.on = false：各处照旧改真窗口。 */

export const stage = {
  on: false,
  // 真窗口的大小（逻辑像素）
  w: 0,
  h: 0,
  // 虚拟窗口在真窗口里的位置和大小（逻辑像素）
  box: { x: 0, y: 0, w: 0, h: 0 },
  // 最近一次交给程序的收鼠标区域
  hit: "",
  // 展开了但只有胶囊、卡片还没出来时：返回只收胶囊那一条的矩形（窗口里的逻辑坐标）；null = 整个虚拟窗口收鼠标
  only: null,
  // 舞台建好（或确定不用）时完成；启动时等它再吸边、记位置
  ready: Promise.resolve(),
};

// 小球在正中时四周要留的空：卡片（往左 / 右、上 / 下翻都放得下，再加被屏幕边推开的余量）、回复气泡、录音气泡
function margins() {
  const s = mutable.SMALL;
  return {
    mx: Math.ceil(Math.max(BIG_W - s, 260, 380 - s / 2) + 48),
    my: Math.ceil(Math.max(bigH() - s, 132) + 48),
  };
}

async function realPos() {
  const p = await appWin.outerPosition();
  const s = await appWin.scaleFactor();
  return { x: p.x / s, y: p.y / s, s };
}

// 窗口里的逻辑坐标对齐到物理像素（125% / 150% 下不落在半个像素上，免得发虚）
function snap(v, s) {
  return Math.round(v * s) / s;
}

function placeBody() {
  const b = stage.box;
  body.style.left = b.x + "px";
  body.style.top = b.y + "px";
  body.style.width = b.w + "px";
  body.style.height = b.h + "px";
}

function rectStr(r) {
  return [r.x, r.y, r.w, r.h].map((v) => +v.toFixed(2)).join(",");
}

// 收鼠标的区域：一个或几个窗口里的矩形。和上次一样就不再发
function setHit(rects) {
  const s = rects.map(rectStr).join(";");
  if (s === stage.hit) return Promise.resolve();
  stage.hit = s;
  return invoke("stage_hit", { rects: s }).catch((e) => jslog("设收鼠标区域失败：" + e));
}

// 虚拟窗口里该收鼠标的矩形
function boxHit(b) {
  return (stage.only && stage.only()) || [b];
}

// 卡片出来 / 收回、版面挪动后：按现在的虚拟窗口重设收鼠标区域
export function syncHit() {
  if (stage.on) return setHit(boxHit(stage.box));
  return Promise.resolve();
}

// 启动：真窗口扩成舞台、小球放正中，屏幕上的位置不变（程序按上次记住的位置放的是小球那一块）
export async function initStage() {
  try {
    stage.on = !!(await invoke("stage_supported"));
  } catch (_) {
    stage.on = false;
  }
  if (!stage.on) {
    body.classList.remove("boot");
    return;
  }
  try {
    const p = await realPos(),
      { mx, my } = margins();
    stage.w = mutable.SMALL + mx * 2;
    stage.h = mutable.SMALL + my * 2;
    stage.box = { x: mx, y: my, w: mutable.SMALL, h: mutable.SMALL };
    body.classList.add("staged");
    placeBody();
    // 先只让小球那块收鼠标，再把窗口扩大：扩大的那一下透明的地方也不挡
    await setHit([stage.box]);
    await appWin.setSize(new LogicalSize(stage.w, stage.h));
    await appWin.setPosition(new LogicalPosition(p.x - mx, p.y - my));
  } catch (e) {
    jslog("舞台窗口没建成，改回改窗口大小：" + e);
    stage.on = false;
    body.classList.remove("staged");
    body.removeAttribute("style");
    invoke("stage_hit", { rects: "" }).catch(() => {});
    await appWin.setSize(new LogicalSize(mutable.SMALL, mutable.SMALL)).catch(() => {});
  } finally {
    body.classList.remove("boot");
  }
}

// 虚拟窗口左上角在屏幕上的位置（逻辑像素）；没有舞台时就是真窗口的
export async function vPos() {
  const p = await realPos();
  return stage.on ? { x: p.x + stage.box.x, y: p.y + stage.box.y } : { x: p.x, y: p.y };
}

// 把虚拟窗口左上角挪到屏幕上的 (x, y)：挪的是真窗口，虚拟窗口在里面的位置不变
export function setVPos(x, y) {
  return stage.on
    ? appWin.setPosition(new LogicalPosition(x - stage.box.x, y - stage.box.y))
    : appWin.setPosition(new LogicalPosition(x, y));
}

// 虚拟窗口的大小（以前的 innerWidth / innerHeight）
export function vSize() {
  return stage.on ? { w: stage.box.w, h: stage.box.h } : { w: innerWidth, h: innerHeight };
}

// 网页坐标（clientX / clientY，相对真窗口）→ 虚拟窗口里的坐标（position: fixed 的元素在虚拟窗口里定位）
export function toBox(x, y) {
  return stage.on ? { x: x - stage.box.x, y: y - stage.box.y } : { x, y };
}

// 虚拟窗口在真窗口里的偏移（物理像素换算、换屏时用）
export function boxOffset() {
  return stage.on ? { x: stage.box.x, y: stage.box.y } : { x: 0, y: 0 };
}

export function frame() {
  return new Promise((r) => {
    const t = setTimeout(r, 60);
    requestAnimationFrame(() => {
      clearTimeout(t);
      r();
    });
  });
}

// 等网页拿到新的窗口尺寸，最多 300 毫秒（只有改真窗口时用）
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

function within(p, ms) {
  return Promise.race([p.catch(() => {}), new Promise((r) => setTimeout(r, ms))]);
}

// 改真窗口（没有舞台，或者虚拟窗口放不进舞台）：藏着改，改完再显示。resizing 一定会去掉（以前中途出错会一直藏着）
async function reshapeReal(w, h, x, y, hide, relayout) {
  try {
    if (hide) {
      body.classList.add("resizing");
      await frame();
      await frame();
    } // 等两帧：只等一帧时隐藏还没画出来，小球会在新窗口顶上闪一下（真机截图里见过）
    // 窗口调用最多等 1 秒：程序那边卡住时（主线程被占着）版面照样排好、内容照样显示，不会一直藏着
    await within(appWin.setSize(new LogicalSize(w, h)), 1000);
    await within(appWin.setPosition(new LogicalPosition(x, y)), 1000);
    await sized(w, h);
    relayout();
    if (hide) await frame();
  } finally {
    body.classList.remove("resizing");
  }
}

/* 改「窗口」的大小和位置（屏幕上的逻辑坐标），然后排版面（relayout）。
   有舞台时只挪虚拟窗口：先把收鼠标的区域扩到新旧两块的并集，再在同一帧里挪框、排版面，下一帧画完后区域缩成新的那块 ——
   内容出现在区域外的那一帧不存在（区域外的内容会被窗口区域裁掉），透明的地方挡鼠标也只多一帧。
   新的框放不进舞台（离屏幕边太近被推开很远这种少见情况）：把舞台挪过去，这一次照旧藏着改。
   返回网页坐标（clientX / clientY）的平移量：真窗口挪了多少，调用方手里的窗口坐标要跟着改（只有改真窗口时不为 0） */
export async function reshape(w, h, x, y, hide, relayout) {
  if (!stage.on) {
    const p = await realPos();
    await reshapeReal(w, h, x, y, hide, relayout);
    return { dx: p.x - x, dy: p.y - y };
  }
  const p = await realPos(),
    s = p.s || 1;
  const nb = { x: snap(x - p.x, s), y: snap(y - p.y, s), w, h };
  const fits = nb.x >= 0 && nb.y >= 0 && nb.x + w <= stage.w + 0.5 && nb.y + h <= stage.h + 0.5;
  if (!fits) {
    // 舞台挪到新框居中的位置（框比舞台还大时舞台也跟着变大）
    jslog(`虚拟窗口放不进舞台，挪舞台：${w}×${h}`);
    const sw = Math.max(stage.w, Math.ceil(w)),
      sh = Math.max(stage.h, Math.ceil(h));
    const nx = snap((sw - w) / 2, s),
      ny = snap((sh - h) / 2, s);
    try {
      body.classList.add("resizing");
      await frame();
      await frame();
      stage.w = sw;
      stage.h = sh;
      stage.box = { x: nx, y: ny, w, h };
      await setHit([stage.box]);
      await appWin.setSize(new LogicalSize(sw, sh));
      await appWin.setPosition(new LogicalPosition(x - nx, y - ny));
      placeBody();
      relayout();
      await frame();
      await syncHit();
    } finally {
      body.classList.remove("resizing");
    }
    return { dx: p.x - (x - nx), dy: p.y - (y - ny) };
  }
  const ob = stage.box;
  const ux = Math.min(ob.x, nb.x),
    uy = Math.min(ob.y, nb.y);
  await setHit([{ x: ux, y: uy, w: Math.max(ob.x + ob.w, nb.x + w) - ux, h: Math.max(ob.y + ob.h, nb.y + h) - uy }]);
  stage.box = nb;
  placeBody();
  relayout();
  // 画完这一帧（新框里的内容已经在屏幕上）再把区域缩成新框；调用方不用等
  frame()
    .then(frame)
    .then(() => stage.box === nb && setHit(boxHit(nb)));
  return { dx: 0, dy: 0 };
}

// 小球大小改了（设置 → 外观）：舞台按新大小重算，小球回正中，屏幕上的位置不变
export async function restage() {
  if (!stage.on) {
    await appWin.setSize(new LogicalSize(mutable.SMALL, mutable.SMALL)).catch(() => {});
    return;
  }
  const v = await vPos(),
    { mx, my } = margins();
  stage.w = mutable.SMALL + mx * 2;
  stage.h = mutable.SMALL + my * 2;
  stage.box = { x: mx, y: my, w: mutable.SMALL, h: mutable.SMALL };
  try {
    body.classList.add("resizing");
    await frame();
    await setHit([stage.box]);
    await appWin.setSize(new LogicalSize(stage.w, stage.h));
    await appWin.setPosition(new LogicalPosition(v.x - mx, v.y - my));
    placeBody();
    await frame();
  } finally {
    body.classList.remove("resizing");
  }
}
