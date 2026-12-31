// node tools/check-peek-capture.mjs：内存窗口、虚拟时钟；跑实际的快捷键、回复泡和选区请求逻辑。
import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate as flush } from "node:timers/promises";

test("回复泡缩回小球后才能交给 grab_start 取中心", async ({ mock }) => {
  mock.timers.enable({ apis: ["setTimeout", "setInterval"] });
  const tick = async (ms) => {
    mock.timers.tick(ms);
    await flush();
  };
  const events = new Map(),
    centers = [];
  const emit = (name, payload) => events.get(name)({ payload });
  const capture = () => emit("menu", "capture");
  const pos = { x: 100, y: 10 }; // 左上角，泡向右下扩，不需要藏窗
  let resize, move;
  const appWin = {
    outerPosition: () => ({ ...pos }),
    scaleFactor: () => 1,
    async setSize({ width, height }) {
      if (resize) await resize.promise;
      globalThis.innerWidth = width;
      globalThis.innerHeight = height;
    },
    async setPosition(p) {
      if (move) await move.promise;
      Object.assign(pos, p);
    },
  };
  const invoke = async (cmd) => {
    assert.equal(cmd, "grab_start");
    // capture.rs 无舞台分支：当前窗口原点 + 半个窗口大小。
    centers.push([pos.x + innerWidth / 2, pos.y + innerHeight / 2]);
  };
  const noop = () => {};
  const el = { style: {}, classList: { add: noop, remove: noop }, addEventListener: noop };
  globalThis.devicePixelRatio = 1;
  globalThis.addEventListener = noop;
  globalThis.document = { body: el, documentElement: el, querySelector: () => el, addEventListener: noop };
  globalThis.window = {
    addEventListener: noop,
    __TAURI__: {
      core: { invoke },
      event: { listen: (name, fn) => events.set(name, fn) },
      window: {
        getCurrentWindow: () => appWin,
        currentMonitor: () => ({ position: { x: 0, y: 0 }, size: { width: 1600, height: 900 } }),
      },
      dpi: {
        LogicalSize: class {
          constructor(width, height) {
            Object.assign(this, { width, height });
          }
        },
        LogicalPosition: class {
          constructor(x, y) {
            Object.assign(this, { x, y });
          }
        },
      },
      webview: { getCurrentWebview: () => ({ onDragDropEvent: noop }) },
    },
  };
  const state = await import("../src/app/state.js");
  state.initState();
  const { S, mutable } = state;
  const a = { attach: [] },
    b = { attach: [] };
  S.conv = a;
  const center = [pos.x + mutable.SMALL / 2, pos.y + mutable.SMALL / 2];
  const peek = await import("../src/app/peek.js");
  (await import("../src/app/hover.js")).initHover();
  peek.initPeek();
  (await import("../src/app/attach.js")).initAttach();
  (await import("../src/app/monitors.js")).initMonitors();

  await peek.showPeek("完成");
  resize = Promise.withResolvers();
  await capture();
  await capture();
  await tick(219);
  assert.deepEqual(centers, [], "淡出期间不能用扩大后的窗口取中心");
  await tick(1);
  assert.deepEqual(centers, [], "220ms 后还需等实际缩窗");
  resize.resolve();
  await flush();
  assert.deepEqual(centers, [center]);
  await emit("grab:cancelled");

  // 自动收起已经进入异步缩窗，快捷键必须复用这次收起，不能自己再等 220ms 就继续。
  await peek.showPeek("完成");
  resize = Promise.withResolvers();
  await tick(6000);
  await tick(220);
  await capture();
  S.conv = b;
  const done = (url) => emit("grab:done", { act: "ask", url, w: 1, h: 1 });
  await done("late"); // 取消的旧请求晚到，尚未启动的新选区不能认领它
  assert.deepEqual(a.attach, []);
  await tick(220);
  assert.deepEqual(centers, [center]);
  resize.resolve();
  await flush();
  await capture(); // B 不得接管 A 的选区
  assert.deepEqual(centers, [center, center]);
  await done("retry");
  assert.deepEqual(a.attach.map((item) => item.url), ["retry"]);
  assert.deepEqual(b.attach, []);

  // 扩窗的尺寸已改、定位还没完成；此时 morphing 仍为真，不能跳过缩窗。
  move = Promise.withResolvers();
  const showing = peek.showPeek("完成");
  await flush();
  assert.equal(innerWidth, mutable.SMALL + peek.PEEK_W);
  await capture();
  await tick(220);
  assert.deepEqual(centers, [center, center]);
  move.resolve();
  await showing;
  await flush();
  await tick(220);
  assert.deepEqual(centers, [center, center, center]);
  await emit("grab:cancelled");

  // 没有回复泡时可以立即重试，不额外等待动画时间。
  await capture();
  await flush();
  assert.deepEqual(centers, [center, center, center, center]);
  await emit("grab:cancelled");
});
