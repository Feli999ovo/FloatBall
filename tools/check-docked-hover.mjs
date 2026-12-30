// node tools/check-docked-hover.mjs：只替换系统窗口、时钟与 DOM，重放 s07 的进球、滑出过冲和停留。
import assert from "node:assert/strict";
import { mock } from "node:test";
import { setImmediate } from "node:timers/promises";

mock.timers.enable({ apis: ["Date", "setTimeout"] });
globalThis.performance = { now: () => Date.now() };
globalThis.requestAnimationFrame = (fn) => setTimeout(fn, 16);
globalThis.devicePixelRatio = 1;
globalThis.innerWidth = globalThis.innerHeight = 120;
const tick = async (ms) => {
  mock.timers.tick(ms);
  await setImmediate();
};
const element = () => {
  const classes = new Set();
  return Object.assign(new EventTarget(), {
    className: "",
    dataset: {},
    style: { setProperty() {} },
    setAttribute() {},
    getAnimations: () => [],
    classList: {
      contains: (k) => classes.has(k),
      add: (k) => classes.add(k),
      remove: (k) => classes.delete(k),
      toggle: (k, on) => (on ? classes.add(k) : classes.delete(k)),
    },
  });
};
const ball = element(), queue = element(), ids = [];
queue.appendChild = (b) => ids.push(b.dataset.id);
queue.getBoundingClientRect = () => ({ left: 0, top: 0 });
ball.matches = () => false; // 滑出后光标在点击圆外，不再有 :hover
// Windows 换窗时读取玻璃和眼睛的外观；本测试不绘制临时底图。
ball.querySelector = () => ball;
globalThis.getComputedStyle = () => ({ opacity: "1" });
ball.getBoundingClientRect = () => {
  const left = innerWidth / 2 - 48;
  return { left, top: left, right: left + 96, bottom: left + 96, width: 96, height: 96 };
};
globalThis.document = Object.assign(new EventTarget(), {
  body: element(),
  documentElement: element(),
  createElement: element,
  querySelector: (s) => (s === "#orb" ? ball : s === "#hvq" ? queue : element()),
});
globalThis.MutationObserver = class { observe() {} };
const events = new Map();
let pos = { x: 926, y: 320 };
const app = {
  onMoved() {},
  scaleFactor: async () => 1,
  outerPosition: async () => pos,
  async setPosition({ x, y }) {
    pos = { x: Math.round(x), y: Math.round(y) };
  },
  async setSize({ x, y }) {
    globalThis.innerWidth = x;
    globalThis.innerHeight = y;
  },
};
class Pair { constructor(x, y) { Object.assign(this, { x, y }); } }
const monitor = { scaleFactor: 1, position: { x: 0, y: 0 }, size: { width: 1024, height: 768 } };
globalThis.window = new EventTarget();
window.__TAURI__ = {
  core: { invoke: async () => {} },
  event: { listen: (k, f) => events.set(k, f) },
  window: { getCurrentWindow: () => app, currentMonitor: async () => monitor },
  dpi: { LogicalPosition: Pair, LogicalSize: Pair },
};
globalThis.addEventListener = window.addEventListener.bind(window);
const state = await import("../src/app/state.js");
const { initWindow, setDock } = await import("../src/app/window.js");
const shortcuts = await import("../src/app/hover.js");
state.initState();
const { S, mutable } = state;
const expected = ["shot", "win", "voice", "new"];
S.cfg = { platform: "windows", hover: { on: true, delay: 350, order: expected.map((id) => ({ id, show: true })) } };
initWindow();
shortcuts.initHover();
const { hv } = shortcuts;
const hover = (on, x) => events.get("orb-hover")({ payload: { on, x: x - pos.x, y: 380 - pos.y } });
const cursor = (x, y = 380, moved = true) => events.get("orb:cursor")({ payload: { x: x - pos.x, y: y - pos.y, moved } });
const leave = (clientX, clientY) => ball.dispatchEvent(Object.assign(new Event("pointerleave"), { clientX, clientY }));

// 松手仍在球上、仅在边缘空隙里动，都不能自己开始计时。
hv.block = true;
hover(true, 1016);
assert.equal(hv.t, 0);
hover(false, 824);
assert.equal(hv.block, false);
setDock(1);
cursor(1012);
assert.equal(hv.t, 0);

// 过了原生边界、还没到点就真的移出（含对角线），必须取消，不能等到扩窗再补收起。
S.cfg.calm = true;
hover(true, 944);
await tick(0);
hover(false, 1012);
assert.ok(hv.t);
// 旧窗口位置采的坐标晚到，屏幕指针没移动，不能误取消。
events.get("orb:cursor")({ payload: { x: 112, y: 60, moved: false } });
assert.ok(hv.t);
cursor(1012, 381);
assert.equal(hv.t, 0);
hover(true, 962);
hover(false, 1013);
assert.equal(hv.t, 0);
S.cfg.hover.delay = 200;
hover(true, 962);
hover(false, 1012);
await tick(199);
assert.ok(hv.t);
S.busy = "test";
await tick(1);
assert.ok(!hv.t && !mutable.morphing && !hv.shown, "到点仍须检查能否悬停");
S.busy = null;
S.cfg.hover.delay = 350;
leave(2, 2);
await tick(0);
assert.equal(pos.x, 926);

// 正常滑出：原生先报离开，网页随后派发 pointerleave；过冲期间屏幕坐标始终没变。
S.cfg.calm = false;
hover(true, 944);
await tick(0);
for (let i = 0; i < 12; i++) await tick(16);
assert.ok(pos.x + 60 < 964, "已经滑离原生圆");
hover(false, 1012);
leave(1012 - pos.x, 380 - pos.y);
for (let i = 0; i < 9; i++) {
  await tick(16);
  cursor(1012, 380, false);
}
assert.ok(pos.x + 60 < 962, "回弹过冲，指针未动");
await tick(13);
assert.ok(hv.t && !mutable.morphing && !hv.shown);
await tick(1);
assert.ok(!hv.t && mutable.morphing, "从首次进球算 350ms，不重启计时");
await tick(16);
await tick(16);
assert.deepEqual(ids, expected);
assert.equal(pos.x + innerWidth / 2, 962);
cursor(1012);
assert.ok(hv.shown && !hv.hideT);
cursor(1013);
assert.ok(hv.hideT, "超出原型的 R+2，不能把整条屏幕边当悬停桥");
mock.timers.reset();
