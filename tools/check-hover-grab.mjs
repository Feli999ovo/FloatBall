// node tools/check-hover-grab.mjs：只模拟时钟、窗口和事件，运行真实悬停、按下、松手及吸边逻辑。
import assert from "node:assert/strict";
import { mock } from "node:test";
import { setImmediate } from "node:timers/promises";

mock.timers.enable({ apis: ["Date", "setTimeout"], now: 1000 });
globalThis.performance = { now: () => Date.now() };
globalThis.requestAnimationFrame = (f) => setTimeout(() => f(Date.now()), 16);
globalThis.matchMedia = () => ({ matches: false });
function deferred() {
  let resolve;
  const promise = new Promise((done) => { resolve = done; });
  return { promise, resolve };
}
const tick = async (ms) => {
  mock.timers.tick(ms);
  await setImmediate();
};
const paint = async () => {
  await tick(0);
  await tick(16);
  await tick(16);
};
function element() {
  const classes = new Set(), events = new Map();
  return {
    className: "", dataset: {}, children: [],
    addEventListener(k, fn, capture) {
      if (!events.has(k)) events.set(k, []);
      // 同一个目标上，悬停的捕获监听先于窗口的冒泡监听。
      events.get(k)[capture ? "unshift" : "push"](fn);
    },
    emit(k, event = {}) { for (const f of events.get(k)) f(event); },
    classList: {
      add: (...keys) => keys.forEach((k) => classes.add(k)),
      remove: (...keys) => keys.forEach((k) => classes.delete(k)),
      contains: (k) => classes.has(k),
      toggle: (k, on) => on ? classes.add(k) : classes.delete(k),
    },
    style: { setProperty() {}, removeProperty() {} },
    setPointerCapture() {}, setAttribute() {}, appendChild() {},
    contains: () => false, matches: () => true, querySelector: element, getAnimations: () => [],
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 96, height: 96 }),
  };
}
const orb = element(), app = element(), nodes = new Map([["#orb", orb], ["#app", app]]);
globalThis.document = Object.assign(element(), {
  body: element(), documentElement: element(), createElement: element,
  querySelector: (s) => nodes.get(s) ?? element(),
});
globalThis.getComputedStyle = () => ({ opacity: "1" });
globalThis.MutationObserver = class { observe() {} };
globalThis.devicePixelRatio = 1;
globalThis.innerWidth = globalThis.innerHeight = 120;
orb.getBoundingClientRect = () => {
  const left = parseFloat(app.style.padding) || 12;
  return { left, top: left, width: 96, height: 96 };
};
let pos = { x: 300, y: 240 }, grab, saved, end, onMoved, waitMove, unavailable = false;
const events = new Map(), moves = [];
const win = {
  onMoved(fn) { onMoved = fn; },
  scaleFactor: async () => 1,
  outerPosition: async () => pos,
  startDragging: async () => {},
  async setPosition({ x, y }) {
    if (waitMove) await waitMove.promise;
    moves.push({ x, y });
    pos = { x, y };
  },
  async setSize({ x, y }) { globalThis.innerWidth = x; globalThis.innerHeight = y; },
};
class Pair { constructor(x, y) { Object.assign(this, { x, y }); } }
globalThis.window = element();
globalThis.addEventListener = window.addEventListener;
window.__TAURI__ = {
  core: { async invoke(k, args) {
    if (k === "orb_drag_begin") {
      grab = args;
      if (unavailable) throw new Error("mock: system drag");
    }
    if (k === "orb_drag_end") {
      const ack = end?.promise;
      end = null; // 和 OrbDrag::end 一样，重复结束没有第二次末步回执。
      return ack;
    }
    if (k === "save_position") saved = args;
    if (k === "stage_hit") return true;
    if (k === "stage_host") return {
      generation: 1, center: args.center || [360, 300], origin: [0, 0], scale: 1,
      size: [1920, 1080], work: [0, 0, 1920, 1080], monitor: [0, 0],
    };
  } },
  event: { listen: (k, f) => events.set(k, f) },
  window: {
    getCurrentWindow: () => win,
    currentMonitor: async () => ({ scaleFactor: 1, position: { x: 0, y: 0 }, size: { width: 1920, height: 1080 } }),
  },
  dpi: { LogicalPosition: Pair, LogicalSize: Pair },
};
const state = await import("../src/app/state.js");
const winLogic = await import("../src/app/window.js");
const hover = await import("../src/app/hover.js");
state.initState();
state.S.cfg = { platform: "windows", hover: { on: true, delay: 350, order: [{ id: "shot", show: true }] } };
winLogic.initWindow();
(await import("../src/app/voice.js")).initVoice();
(await import("../src/app/jelly.js")).initJelly();
hover.initHover();
const { hv } = hover;
async function show() {
  hover.hvTrack(false);
  hover.hvTrack(true);
  await tick(350);
  await paint();
  assert.ok(hv.shown && innerWidth === 200);
  moves.length = 0;
  grab = saved = null;
}
function down() {
  orb.emit("pointerdown", { button: 0, clientX: 111, clientY: 93, screenX: pos.x + 111, screenY: pos.y + 93 });
}
function drag() {
  assert.deepEqual(grab, { x: 111, y: 93, small: 0 }, "按下即交给原生，保留偏心抓点");
  events.get("orb-drag-start")({ payload: { dx: 10, dy: 5, held: 20 } });
  assert.ok(winLogic.press.dragged && !hv.shown && hv.block);
  // orb_drag.rs: drag_target；光标在 (711,493)，窗口左上角为 (600,400)。
  pos = { x: 711 - grab.x, y: 493 - grab.y };
}
function restored(x, y) {
  assert.deepEqual(moves, [{ x, y }], "只在最终球心缩窗，不能回到悬停前的原点");
  assert.deepEqual(saved, { x, y });
  assert.ok(!hv.hiding && !winLogic.press && !state.mutable.morphing && hv.block);
  assert.equal(innerWidth, 120);
  assert.equal(app.style.padding, "");
}

await show();
down();
drag();
await tick(220);
await paint();
assert.deepEqual(moves, [], "拖动中跨过 200ms，不允许悬停逻辑抢写窗口位置");
assert.equal(innerWidth, 200);
const last = deferred();
end = last;
window.emit("pointerup");
await paint();
assert.deepEqual(moves, [], "松手还要等原生最后一步");
pos = { x: 620, y: 390 };
last.resolve(0);
await paint();
restored(660, 430);

// 移出已开始收回，按住到 200ms 后才越线；以及快拖在 200ms 前就松手。
for (const delay of [0, 120]) {
  await show();
  hover.hvHide();
  await tick(100);
  down();
  await tick(delay);
  assert.deepEqual(moves, []);
  drag();
  events.get("orb-drag-end")();
  await paint();
  await tick(250);
  await paint();
  restored(640, 440);
}

// 系统拖动吞掉 pointerup：移动中不能缩，按既有 350ms 停稳逻辑收边。
await show();
unavailable = true;
down();
await tick(0);
window.emit("pointermove", { pointerType: "touch", screenX: 900, screenY: 500 });
assert.ok(winLogic.press.dragged && !winLogic.press.own);
pos = { x: 530, y: 330 };
onMoved();
await tick(250);
assert.deepEqual(moves, []);
await tick(100);
await paint();
restored(570, 370);

// 未越线就取消：不能留下锁，也不能改变普通收回动画的时长。
await show();
unavailable = false;
down();
window.emit("pointercancel");
await tick(199);
assert.deepEqual(moves, []);
await tick(1);
await paint();
assert.deepEqual(pos, { x: 570, y: 370 });
assert.ok(!hv.hiding && !winLogic.press && innerWidth === 120);

// 已进入真正的缩窗，不能再取消：按下点随版面偏移，原生只在完成后接管一次。
await show();
waitMove = deferred();
hover.hvHide();
await tick(200);
assert.ok(state.mutable.morphing);
down();
assert.equal(grab, null);
waitMove.resolve();
await paint();
assert.deepEqual(grab, { x: 71, y: 53, small: 120 });
window.emit("pointercancel");

// 快甩时网页已越线但原生起拖事件还没送达，也要等末步，再把扩窗原点换回小窗原点。
await show();
down();
window.emit("pointermove", { pointerType: "touch", screenX: 920, screenY: 530 });
const flick = deferred();
end = flick;
window.emit("pointerup");
await paint();
assert.deepEqual(moves, []);
pos = { x: 690, y: 410 };
flick.resolve(0);
await paint();
restored(730, 450);

// 舞台的抓点相对于宿主窗口：首次 stage:drag 已按小窗定位，不能残留 40px 的悬停留白。
const stage = await import("../src/app/stage.js");
const box = {};
document.body.style.setProperty = (k, v) => { box[k] = parseFloat(v); };
document.body.querySelector = () => null;
document.querySelectorAll = () => [];
globalThis.ResizeObserver = MutationObserver;
orb.getBoundingClientRect = () => {
  const pad = parseFloat(app.style.padding) || 12;
  return { left: box["--stage-x"] + pad, top: box["--stage-y"] + pad, width: 96, height: 96 };
};
const ready = stage.initStage(() => {}, () => {}, winLogic.syncHover);
await paint();
await ready;
moves.length = 0;
hover.hvTrack(false);
hover.hvTrack(true);
await tick(350);
assert.ok(hv.shown && box["--stage-w"] === 200);
orb.emit("pointerdown", { button: 0, clientX: 371, clientY: 293, screenX: 371, screenY: 293 });
assert.deepEqual(grab, { x: 371, y: 293, small: 0 });
events.get("orb-drag-start")({ payload: { dx: 12, dy: 0, held: 20 } });
events.get("stage:drag")({ payload: [600, 400] });
await paint();
assert.deepEqual(stage.ballPos(), { x: 540, y: 340 });
await tick(220);
window.emit("pointerup");
await paint();
assert.deepEqual(saved, { x: 540, y: 340 });
assert.deepEqual(moves, [], "不能挪宿主窗口");
mock.timers.reset();
