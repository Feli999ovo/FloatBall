// 截屏选区窗口（原型 openGrab）。Rust 截下鼠标所在的整块屏幕后发 grab:show（截图 + 这块屏幕上各窗口的位置），
// 这里铺满屏幕显示截图（小球也在图里，照原型留在遮罩下一起变暗）、变暗、十字光标：悬停窗口高亮，单击截整个窗口；拖动框选（≥24×24）；选好后弹「问问它 / 提取文字 / 翻译 / 取消」，点了缩略图飞进小球（原型 shoot）。
// 坐标都是这个窗口里的 CSS 像素（= 这块屏幕的逻辑像素），裁剪交给 Rust 按缩放换算成物理像素。
const T = window.__TAURI__;
const invoke = T.core.invoke,
  listen = T.event.listen,
  // 告诉小球：缩略图在哪（眼睛跟着看）、什么时候开始吞（小球的表情在它自己的窗口里放）
  tell = (n, p) => T.event.emitTo("main", n, p).catch(() => {});
const $ = (id) => document.getElementById(id);
const L = $("grab"),
  shotEl = $("shot"),
  hint = $("hint"),
  box = $("box"),
  sz = $("sz"),
  bar = $("bar");
const clamp = (v, a, b) => Math.min(Math.max(v, a), b);
const sizeTxt = (r) => `${Math.round(r.w)}×${Math.round(r.h)}`;
const SHOT_TIMEOUT_MS = 3000;
let wins = [],
  shot = "",
  // 截图到了没有（Windows 上窗口先露出来、截图随后才到）
  shotReady = Promise.resolve(true),
  gotShot = () => {},
  shotErr = "",
  grabSeq = 0,
  waitingShot = false,
  orb = null,
  p0 = null,
  sel = null,
  isWin = false,
  winTitle = "",
  on = false;

function show(r, win) {
  L.classList.add("x-grab-hole");
  box.hidden = false;
  box.classList.toggle("x-grab-win", win);
  Object.assign(box.style, { left: r.l + "px", top: r.t + "px", width: r.w + "px", height: r.h + "px" });
  sz.hidden = win;
  sz.textContent = sizeTxt(r).replace("×", " × ");
  sz.classList.toggle("x-grab-in", r.t < 64);
}
function clear() {
  L.classList.remove("x-grab-hole");
  box.hidden = true;
}
// 指针下最上面的窗口（Rust 按前后顺序给的，第一个在最上面）
function overWin(e) {
  return (
    wins.find((m) => e.clientX >= m.l && e.clientX <= m.l + m.w && e.clientY >= m.t && e.clientY <= m.t + m.h) || null
  );
}
function reset() {
  L.classList.remove("x-grab-flying");
  for (const n of L.querySelectorAll(".x-grab-fly,.x-grab-card,.x-grab-rip")) n.remove();
  p0 = sel = null;
  isWin = false;
  winTitle = "";
  bar.hidden = true;
  hint.hidden = false;
  L.style.cursor = "";
  clear();
}
async function cancelGrab(message) {
  grabSeq++;
  on = false;
  waitingShot = false;
  reset();
  // 主窗收到结束通知就能开始下一次选区，先等旧选区收起。
  try {
    await invoke("grab_cancel");
  } catch (e) {
    message ||= `取消截屏失败：${e?.message || e}`;
  }
  return message ? tell("grab:error", { message }) : tell("grab:cancelled");
}
async function done(act) {
  if (!on && !waitingShot) return;
  if (!act || act === "no" || !sel) return cancelGrab();
  if (waitingShot) return;
  const seq = grabSeq,
    r = sel,
    win = isWin,
    title = isWin ? winTitle : "";
  const fin = async () => {
    try {
      await invoke("grab_finish", { x: r.l, y: r.t, w: r.w, h: r.h, act, title });
    } catch (e) {
      return tell("grab:error", { message: `截屏失败：${e?.message || e}` });
    }
  };
  // 小球原本藏着（或系统要求少动画）就不飞，直接交给小球
  if (!orb || matchMedia("(prefers-reduced-motion: reduce)").matches) {
    on = false;
    reset();
    return fin();
  }
  waitingShot = true;
  bar.hidden = true;
  let timer = 0;
  const ok = await Promise.race([
    shotReady,
    new Promise((res) => {
      timer = setTimeout(() => res("timeout"), SHOT_TIMEOUT_MS);
    }),
  ]);
  clearTimeout(timer);
  if (seq !== grabSeq) return; // 等待期间已被 Esc / 失焦 / 新选区取消
  waitingShot = false;
  if (ok !== true) {
    return cancelGrab(ok === "timeout" ? "截屏失败：等待截图超时，已取消" : shotErr || "截屏失败，已取消");
  }
  on = false;
  reset();
  shoot(r, win).then(fin, fin);
}

const frame = () => new Promise((f) => requestAnimationFrame(f));
const wait = (ms) => new Promise((f) => setTimeout(f, ms));
// 缩略图飞向小球（原型 shoot）：遮罩撤掉，选区缩成缩略图沿弧线飞到球边，换成小卡片沿弯道吞进球里（原型 swallow）。
// 小球这时已经回来（grab_fly 让它显示并张嘴），窗口底图撤掉后看到的就是真桌面和真小球
// 垫底截图里的一块（k 倍大小）：用背景图裁，不用等程序
function crop(r, k) {
  const d = document.createElement("div");
  d.style.cssText = `width:${r.w * k}px;height:${r.h * k}px;background-image:url("${shot}");background-repeat:no-repeat;background-size:${innerWidth * k}px ${innerHeight * k}px;background-position:${-r.l * k}px ${-r.t * k}px`;
  return d;
}
async function shoot(r, win) {
  L.classList.add("x-grab-hole");
  hint.hidden = true; // 原型 shoot 前遮罩已经撤掉，提示不再出现
  // 缩略图先从垫底的截图里取（同一张，不用等程序裁），点下去立刻开始飞（原型点了就飞）；
  // 同时请程序裁好正式的那张、叫回小球（grab_fly），小球画上来再撤掉截图底
  const fly = invoke("grab_fly", { x: r.l, y: r.t, w: r.w, h: r.h });
  const W = innerWidth,
    H = innerHeight,
    th = document.createElement("div"),
    im = crop(r, 1);
  th.className = "x-grab-fly";
  th.setAttribute("aria-hidden", "true");
  th.style.width = r.w + "px";
  th.style.height = r.h + "px";
  im.className = "x-grab-snap";
  th.appendChild(im);
  if (!win) {
    const lb = document.createElement("span");
    lb.className = "x-grab-lbl x-glassy";
    lb.textContent = "截图 " + sizeTxt(r);
    th.appendChild(lb);
  }
  th.style.transform = `translate(${r.l}px,${r.t}px)`;
  L.appendChild(th);
  // 球周围的两圈涟漪（原型 #orb.feed .x-float::before/::after）：小球窗口只有 96 像素放不下，画在这个铺满屏幕的窗口里
  const rip = document.createElement("div");
  rip.className = "x-grab-rip";
  rip.setAttribute("aria-hidden", "true");
  rip.style.transform = `translate(${orb.x}px,${orb.y}px)`;
  rip.innerHTML = "<i></i><i></i>";
  // 等真小球画上来再撤掉截图底（#shot）：之后看到的是活的桌面，
  // 不然冻住的截图挡在真小球上面，看不到它的表情
  const live = fly.then(async () => {
    await frame();
    await frame();
    await wait(60);
    L.classList.add("x-grab-flying");
    L.appendChild(rip);
  });
  const cx = orb.x,
    cy = orb.y,
    sx = r.l + r.w / 2,
    sy = r.t + r.h / 2,
    d = Math.hypot(sx - cx, sy - cy) || 1;
  const P = { x: clamp(cx + ((sx - cx) / d) * 110, 30, W - 30), y: clamp(cy + ((sy - cy) / d) * 110, 60, H - 40) };
  const k1 = Math.min(44 / r.w, 56 / r.h),
    DUR = 620;
  await new Promise((end) => {
    const t0 = performance.now();
    (function step(t) {
      const q = Math.min(Math.max((t - t0) / DUR, 0), 1),
        e = q < 0.5 ? 4 * q * q * q : 1 - (-2 * q + 2) ** 3 / 2;
      const sc = 1 + (k1 - 1) * e,
        px = sx + (P.x - sx) * e,
        py = sy + (P.y - sy) * e - Math.sin(q * Math.PI) * 40;
      th.style.transform = `translate(${px - (r.w * sc) / 2}px,${py - (r.h * sc) / 2}px) scale(${sc})`;
      tell("grab:look", { dx: px - cx, dy: py - cy }); // 原型 fp：眼睛盯着缩略图
      if (q < 1) requestAnimationFrame(step);
      else end();
    })(t0);
  });
  th.remove();
  // 小卡片（原型 #card.x-grab-card + .x-grab-mini）：44×56，缩略图按比例放在中间
  const card = document.createElement("div"),
    mini = document.createElement("div"),
    k = Math.min(44 / r.w, 56 / r.h),
    mi = crop(r, k);
  card.className = "x-grab-card";
  card.setAttribute("aria-hidden", "true");
  mini.className = "x-grab-mini";
  mi.style.flex = "none";
  mini.appendChild(mi);
  card.appendChild(mini);
  L.appendChild(card);
  const { x: fx, y: fy } = P,
    qx = (fx + cx) / 2 + (cy - fy) * 0.35,
    qy = (fy + cy) / 2 - (cx - fx) * 0.35,
    f = [];
  // 飞行 300ms 到球心（保持原大小），随后 150ms 在球内从 1 缩到 0.2，再消失
  const FLY = 300,
    SHRINK = 150,
    D = FLY + SHRINK;
  for (let i = 0; i <= 8; i++) {
    const kk = i / 8,
      t = kk * kk * (3 - 2 * kk),
      u = 1 - t,
      px = u * u * fx + 2 * u * t * qx + t * t * cx,
      py = u * u * fy + 2 * u * t * qy + t * t * cy;
    f.push({
      offset: (kk * FLY) / D,
      transform: `translate(${px - 22}px,${py - 28}px) rotate(${-8 + t * 20}deg) scale(1)`,
      opacity: 1,
    });
  }
  f.push({ offset: 0.97, transform: `translate(${cx - 22}px,${cy - 28}px) rotate(40deg) scale(.2)`, opacity: 1 });
  f.push({ offset: 1, transform: `translate(${cx - 22}px,${cy - 28}px) rotate(40deg) scale(.2)`, opacity: 0 });
  await live; // 小球还没回来（程序慢）就等它，吞的表情要在真小球上放
  tell("grab:swallow"); // 原型 swallow：小球 450ms 后大口吞、再消化打嗝
  await card.animate(f, { duration: D, easing: "linear", fill: "forwards" }).finished.catch(() => {});
  card.remove();
  rip.remove();
}
function pick(r, win, title) {
  sel = r;
  isWin = win;
  winTitle = title || "";
  show(r, win);
  hint.hidden = true;
  L.style.cursor = "default";
  bar.hidden = false;
  const W = innerWidth,
    H = innerHeight,
    bw = bar.offsetWidth,
    bh = bar.offsetHeight;
  let top = r.t + r.h + 8;
  if (top + bh > H - 8) top = r.t - bh - 8;
  if (top < 8) top = r.t + r.h - bh - 8;
  bar.style.left = clamp(r.l + r.w - bw, 8, Math.max(8, W - bw - 8)) + "px";
  bar.style.top = top + "px";
  // 焦点给「问问它」（回车就是问），但不画焦点框：真机上窗口刚拿到焦点，Chromium 会当成键盘操作画框，原型里没有
  bar.querySelector(".x-pri").focus({ preventScroll: true, focusVisible: false });
}
L.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  done();
});
L.addEventListener("pointerdown", (e) => {
  if (waitingShot || e.button !== 0 || bar.contains(e.target)) return;
  e.preventDefault();
  bar.hidden = true;
  hint.hidden = false;
  sel = null;
  L.style.cursor = "";
  p0 = { x: e.clientX, y: e.clientY, drag: false };
  L.setPointerCapture(e.pointerId);
});
L.addEventListener("pointermove", (e) => {
  if (waitingShot || sel) return;
  if (!p0) {
    const m = overWin(e);
    if (m) show(m, true);
    else clear();
    return;
  }
  const dx = e.clientX - p0.x,
    dy = e.clientY - p0.y;
  if (!p0.drag && Math.hypot(dx, dy) < 4) return;
  p0.drag = true;
  show({ l: Math.min(p0.x, e.clientX), t: Math.min(p0.y, e.clientY), w: Math.abs(dx), h: Math.abs(dy) }, false);
});
L.addEventListener("pointerup", (e) => {
  if (waitingShot || !p0 || e.button !== 0) return;
  const q = p0;
  p0 = null;
  const r = {
    l: Math.min(q.x, e.clientX),
    t: Math.min(q.y, e.clientY),
    w: Math.abs(e.clientX - q.x),
    h: Math.abs(e.clientY - q.y),
  };
  if (q.drag && r.w >= 24 && r.h >= 24) return pick(r, false);
  const m = overWin(e);
  if (m) pick(m, true, m.title);
  else clear(); // 点在空白处：继续等你选
});
L.addEventListener("pointercancel", () => {
  p0 = null;
  if (!sel) clear();
});
bar.addEventListener("pointerdown", (e) => e.stopPropagation());
bar.addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (b) done(b.dataset.g);
});
addEventListener(
  "keydown",
  (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      done();
    }
  },
  true,
);
// 失去焦点（切到别的程序）就当取消，免得一块冻住的截图挡在屏幕上
addEventListener("blur", () => setTimeout(() => (on || waitingShot) && !document.hasFocus() && done(), 150));

// 垫上截图（解码好再换，免得闪一下空白）
async function setShot(url) {
  const img = new Image();
  img.src = url;
  try {
    await img.decode();
  } catch (_) {}
  shot = url;
  shotEl.style.backgroundImage = `url("${shot}")`;
}
// 程序截好屏幕发 grab:show：windows = 这块屏幕上的窗口，orb = 小球中心。
// url 有值：截图已经在里面（macOS 等：先截再露出窗口）；live：Windows 上先露出窗口压暗真桌面，截图随后用 grab:shot 送来，
// 那张截图里没有小球，球那一圈挖空透出真小球（原型里球留在遮罩下面一起变暗）
listen("grab:show", async ({ payload }) => {
  const seq = ++grabSeq;
  waitingShot = false;
  shotErr = "";
  reset();
  wins = (payload.windows || []).filter((m) => m.w > 0 && m.h > 0);
  orb = payload.orb || null;
  shot = "";
  shotEl.style.backgroundImage = "none";
  const hole = payload.live && orb ? `radial-gradient(circle at ${orb.x}px ${orb.y}px,transparent 47px,#000 49px)` : "";
  shotEl.style.webkitMask = shotEl.style.mask = hole;
  if (payload.url) {
    shotReady = Promise.resolve(true);
    await setShot(payload.url);
  } else shotReady = new Promise((f) => (gotShot = f));
  if (seq !== grabSeq) return;
  // 等画好再露出窗口，免得闪一下上一次的截图
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  if (seq !== grabSeq) return;
  on = true;
  invoke("grab_shown");
});
listen("grab:shot", async ({ payload }) => {
  const seq = grabSeq;
  const url = payload?.url;
  if (!url || payload?.error) {
    shotErr = payload?.error ? `截屏失败：${payload.error}` : "截屏失败，已取消";
    gotShot(false);
    if (on && !waitingShot) return cancelGrab(shotErr);
    return;
  }
  await setShot(url);
  if (seq === grabSeq) gotShot(true);
});
