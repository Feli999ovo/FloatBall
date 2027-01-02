// The native host is a viewport. The old small-window and card layouts are virtual
// boxes inside it. Screen origins below always mean the *client* origin, not the ball.
import { resetMorph } from "./morph.js";
import { moreOpen } from "./peek.js";
import { $, appWin, body, CAP_H, invoke, listen, mutable, orb, S } from "./state.js";

export let host = null;
let ready = false,
  serial = 0,
  pending,
  writing,
  destination,
  moving,
  observer,
  resize,
  raf,
  lastKey;
let redraw,
  sync,
  drops = [];

export function viewport() {
  const { origin, size, scale } = host;
  return { x: origin[0] / scale, y: origin[1] / scale, w: size[0] / scale, h: size[1] / scale };
}

export function area() {
  const {
    work: [x, y, w, h],
    monitor,
    scale: s,
  } = host;
  return { x: x / s, y: y / s, w: w / s, h: h / s, mon: { x: monitor[0], y: monitor[1], s } };
}

export function ballPos() {
  const v = viewport(),
    r = orb.getBoundingClientRect(),
    half = mutable.SMALL / 2;
  return { x: v.x + r.left + r.width / 2 - half, y: v.y + r.top + r.height / 2 - half };
}

export function screenBall() {
  const p = ballPos(),
    s = host.scale,
    side = Math.round(mutable.SMALL * s);
  return { x: Math.round(p.x * s), y: Math.round(p.y * s), width: side, height: side };
}

// Fixed children such as the feed card are positioned inside the translated body.
export function local(p) {
  if (!host || !p) return p;
  const r = body.getBoundingClientRect();
  return { x: p.x - r.left, y: p.y - r.top };
}

export function setBox(w, h, x, y) {
  const v = viewport();
  ready = true;
  body.style.setProperty("--stage-x", `${x - v.x}px`);
  body.style.setProperty("--stage-y", `${y - v.y}px`);
  body.style.setProperty("--stage-w", `${w}px`);
  body.style.setProperty("--stage-h", `${h}px`);
  schedule();
}

export function small(p) {
  $("#bar").style.removeProperty("left");
  setBox(mutable.SMALL, mutable.SMALL, p.x, p.y);
}

function shape(el, radius, pad = 0) {
  const r = el.getBoundingClientRect();
  return [
    r.left - pad,
    r.top - pad,
    r.width + 2 * pad,
    r.height + 2 * pad,
    Math.min(r.width / 2, r.height / 2, radius) + pad,
  ];
}

function contains([x, y, w, h, r], p) {
  const dx = Math.max(x + r - p.x, 0, p.x - x - w + r),
    dy = Math.max(y + r - p.y, 0, p.y - y - h + r);
  return dx * dx + dy * dy <= r * r;
}
export function acceptsDrop(p) {
  return !host || (!!p && drops.some((v) => contains(v, p)));
}

export function measure() {
  const ball = shape(orb, 999),
    hit = [ball],
    visible = [],
    targets = [ball];
  const capsule = S.open && body.classList.contains("big") && !body.classList.contains("morph");
  // Windows 取 visible 和 hit 的并集，胶囊展开后不再画透明的球。
  if (!capsule) {
    const jelly = shape($("#orb .jelly"), 999, 3);
    visible.push(jelly, shape(orb, 999, orb.matches(".s-feed,.gulp,.eat") ? ball[2] * 0.75 : 6));
  }
  let card = null;
  if (body.classList.contains("big")) {
    // 胶囊条：#bar 和 .cap 的并集（形变前半段 .cap 比 #bar 宽、照原型高 74），留 8 给弹簧过冲和落定晃动
    const a = $("#bar").getBoundingClientRect(),
      c = $("#bar .cap").getBoundingClientRect(),
      l = Math.min(a.left, c.left),
      t = Math.min(a.top, c.top),
      w = Math.max(a.right, c.right) - l,
      h = Math.max(a.bottom, c.bottom) - t,
      m = 8;
    let bar = [l - m, t - m, w + 2 * m, h + 2 * m, Math.min(w, h) / 2 + m];
    // 展开后用胶囊左端圆帽代替透明的 96px 球作为命中和拖放区，不让球挡住上下的空白。
    if (capsule) {
      const top = a.top + (a.height - CAP_H) / 2;
      hit[0] = targets[0] = [a.left, top, CAP_H, CAP_H, CAP_H / 2];
      bar = [a.left - m, top - m, a.width + 2 * m, CAP_H + 2 * m, CAP_H / 2 + m];
    }
    visible.push(bar);
    hit.push(bar);
    if (S.open) targets.push(bar);
    // 卡片照原型只在有内容时出来（body.card，window.js 的 showCard）；只有胶囊时其余透明处点击穿透
    if (body.classList.contains("card")) {
      card = shape($("#card"), 22);
      if (card[2] >= 1 && card[3] >= 1) {
        hit.push(card);
        visible.push(card);
      } else card = null;
    }
  }
  // 独立浮层只纳入自身的圆角矩形，不把虚拟窗口的透明部分变成点击区或拖放区。
  const menu = $("#moreDd.present");
  if (menu) {
    const rect = shape(menu, 14);
    visible.push(rect);
    if (menu.classList.contains("on")) hit.push(rect);
  }
  const slash =
    !body.classList.contains("collapsed") && !body.classList.contains("resizing") && $("#slash:not([hidden])");
  if (slash) {
    const rect = shape(slash, 14);
    visible.push(rect);
    hit.push(rect);
  }
  for (const el of document.querySelectorAll(
    "#peek.on,.x-hvq.on .x-hvb,#hvTip.on,#vcBub.on,#vcRip.on i,#feedCard.on,#toast.on",
  )) {
    const bubble = el.matches(".x-hvb"),
      v = shape(el, bubble || el.matches("#vcRip i") ? 999 : 12);
    if (v[2] < 1 || v[3] < 1) continue;
    visible.push(v);
    // 原型 .x-hvb::before 比可见小泡多 5px 的点击区；不把悬停桥加入原生命中区。
    if (bubble && el.matches(".x-hvq.ready .x-hvb")) hit.push(shape(el, 999, 5));
    else if (el.matches("#peek,#toast:has(.toast-action)")) hit.push(v);
  }
  drops = targets;
  return { generation: host.generation, orb: ball, card, visible, hit, drops: targets };
}

function reset() {
  if (!host) return;
  host = null;
  ready = false;
  drops = [];
  pending = destination = lastKey = null;
  observer?.disconnect();
  resize?.disconnect();
  cancelAnimationFrame(raf);
  resetMorph();
  body.classList.remove(
    "stage",
    "big",
    "card",
    "flip-x",
    "flip-y",
    "resizing",
    "hovering",
    "peeking",
    "feeding",
    "voicing",
  );
  body.style.removeProperty("--dead");
  body.classList.add("collapsed");
  $("#app").style.padding = "";
  $("#bar").style.removeProperty("left");
  $("#card").style.height = "";
  S.open = false;
  S.card = false;
  moreOpen(false);
  S.redock = 0;
  sync();
}

async function fallback(generation) {
  if (generation !== host?.generation) return;
  // Do not let the legacy resize path race a native host that failed to abort.
  try {
    await invoke("stage_abort", { generation });
    if (generation === host?.generation) reset();
  } catch {
    lastKey = null;
  }
}

// At most one IPC in flight and one replacement frame. Frame 0 never leaves JS.
export function paint() {
  if (!host || !ready) return writing;
  const frame = measure(),
    key = JSON.stringify(frame);
  if (key === lastKey) return writing;
  lastKey = key;
  pending = { ...frame, frame: ++serial };
  return write();
}

// 写完最后一帧到放开 writing 之间隔着一次微任务：这期间新排的一帧不能落下（形变每帧都在写，落下的那帧可能就是收起后的最后一帧）
function write() {
  if (writing) return writing;
  writing = (async () => {
    try {
      await flush();
    } finally {
      writing = null;
    }
    if (pending && host) await write();
  })();
  return writing;
}

async function flush() {
  while (pending && host) {
    const frame = pending;
    pending = null;
    try {
      const ok = await invoke("stage_hit", { frame, strip: null });
      if (!ok && frame.generation === host?.generation && !moving) await fallback(frame.generation);
    } catch {
      await fallback(frame.generation);
    }
  }
}

export function schedule() {
  if (!host || raf) return;
  raf = requestAnimationFrame(() => {
    raf = 0;
    paint();
    // Only track finite overlay transitions while they actually run.
    if (
      body.querySelector(
        "#feedCard.on,.x-hvq.on,#vcRip.on,#vcBub.on,#peek.on,#toast.on,#moreDd.present,#slash:not([hidden])",
      ) &&
      document.getAnimations().some((a) => a.playState === "running" && a.effect?.getTiming().iterations !== Infinity)
    )
      schedule();
  });
}

async function reposition() {
  while (host && destination) {
    const center = destination,
      before = host;
    destination = null;
    try {
      const next = await invoke("stage_host", { generation: before.generation, center });
      if (host !== before) return;
      if (!next) throw new Error();
      host = next;
      const p = {
        x: next.center[0] / next.scale - mutable.SMALL / 2,
        y: next.center[1] / next.scale - mutable.SMALL / 2,
      };
      if (body.classList.contains("big")) redraw(p);
      else small(p);
      sync();
      await paint();
    } catch {
      if (host) await fallback(host.generation);
    }
  }
}

export function move(center) {
  destination = center.map(Math.round);
  if (!moving)
    moving = reposition().finally(() => {
      moving = null;
    });
  return moving;
}
export async function settled() {
  await moving;
  await writing;
}

export async function initStage(look, layout, hover) {
  redraw = layout;
  sync = hover;
  host = await invoke("stage_host", { generation: null, center: null }).catch(() => null);
  look();
  if (!host) return;
  const initial = host;
  await listen("stage:reset", reset);
  await listen("stage:drag", ({ payload }) => {
    if (host) move(payload);
  });
  if (host !== initial) return;
  body.classList.add("stage");
  small({ x: host.center[0] / host.scale - mutable.SMALL / 2, y: host.center[1] / host.scale - mutable.SMALL / 2 });
  observer = new MutationObserver(schedule);
  observer.observe(body, {
    subtree: true,
    attributes: true,
    attributeFilter: ["class", "hidden", "data-prog", "data-done"],
  });
  for (const el of [$("#orb .jelly"), $("#feedCard"), $("#app")])
    observer.observe(el, { attributes: true, attributeFilter: ["style", "class"] });
  resize = new ResizeObserver(schedule);
  for (const el of [orb, $("#bar"), $("#card"), $("#vcBub")]) resize.observe(el);
  let reflow;
  const changed = () => {
    if (!host) return;
    clearTimeout(reflow);
    reflow = setTimeout(async () => {
      if (!host || moving) return;
      const before = host;
      const [pos, scale] = await Promise.all([appWin.innerPosition(), appWin.scaleFactor()]);
      if (
        !host ||
        host !== before ||
        moving ||
        (pos.x === host.origin[0] &&
          pos.y === host.origin[1] &&
          scale === host.scale &&
          Math.abs(innerWidth - host.size[0] / scale) < 2 &&
          Math.abs(innerHeight - host.size[1] / scale) < 2)
      )
        return;
      const r = orb.getBoundingClientRect();
      move([pos.x + (r.left + r.width / 2) * scale, pos.y + (r.top + r.height / 2) * scale]);
    }, 80);
  };
  appWin.onMoved(changed);
  appWin.onScaleChanged?.(changed);
  window.addEventListener("resize", changed);
  // A hidden WebView may throttle rAF. Rust's startup watchdog is independent.
  await new Promise((resolve) => {
    requestAnimationFrame(resolve);
    setTimeout(resolve, 60);
  });
  if (host) {
    sync();
    await paint();
  }
}
