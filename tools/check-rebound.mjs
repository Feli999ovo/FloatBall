// node tools/check-rebound.mjs [--trace]：重放 record-drag-proto.py / record-drag-windows.ps1 的水平甩动。
// 只代替时钟、DOM 和输入，实际跑 jelly.js。这里量的是两层 scale 的乘积，不是 measure-drag.py 的像素二阶矩。
import assert from "node:assert/strict";
import { initState } from "../src/app/state.js";
import { initJelly, jellyDragStart, jellyGrab, jellyRelease, jellySample, jellyState } from "../src/app/jelly.js";

let now, draw;
const glass = { style: {} };
const orb = {
  querySelector: () => glass,
  classList: { contains: () => false },
  style: { setProperty() {}, removeProperty() {} },
};
globalThis.window = {
  __TAURI__: { core: {}, event: {}, window: { getCurrentWindow() {} }, dpi: {} },
  addEventListener() {},
};
globalThis.document = { querySelector: () => orb };
globalThis.matchMedia = () => ({ matches: false });
globalThis.performance = { now: () => now };
globalThis.requestAnimationFrame = (f) => {
  draw = f;
  return 1;
};
initState();
initJelly();

const frame = 1000 / 60;
const trace = process.argv.includes("--trace");
if (trace) console.log("input,ms,step,st,sv,scale_x,scale_y,ratio");

function replay(native, stall) {
  const name = !native ? "pointer" : stall ? "native-stall" : "native";
  // 原型同帧合并 pointermove，按派发时间测速；程序报原始位移和采样间隔。末步移动和松手在一起。
  const moves = new Map();
  for (let i = 1; i <= 20; i++) {
    const t = 200 + 80 + i * 13;
    moves.set(native ? t : Math.ceil(t / frame) * frame, i * 20);
  }
  const events = [...moves];
  const release = events.at(-1)[0];
  const firstFrame = Math.ceil(events[0][0] / frame);
  const releaseFrame = Math.ceil(release / frame);
  const startSteps = jellyState().steps;
  now = 200;
  jellyGrab();
  let prevAt = now, x = 0, vx = 0, st = 0, sv = 0, min = Infinity;
  // design-reference/index.html:2448–2451、2454–2463、2696–2699。松手帧先清 drag，再算弹簧。
  function step(target) {
    sv = (sv + (target - st) * 0.18) * 0.78;
    st += sv;
  }
  for (let f = firstFrame; f * frame <= 2200; f++) {
    const t = f * frame;
    while (events.length && events[0][0] <= t) {
      const [at, pos] = events.shift();
      const p = { dx: pos - x, dy: 0, dt: at - prevAt, t: at };
      now = prevAt = at;
      if (!x) jellyDragStart([p], at);
      else jellySample(p, at);
      x = pos;
      if (at === release) jellyRelease(true);
      else if (!native || x === 20) vx = vx * 0.6 + (p.dx / p.dt) * 0.4;
    }
    if (t < release) {
      // 真机每 13ms 匀速走 20px，首笔从按下算，之后一拍合并几笔速度都一样。
      if (native && f > firstFrame) vx = vx * 0.6 + (20 / 13) * 0.4;
      step(Math.min(Math.abs(vx) * 0.12, 0.28));
    } else step(0);
    if (stall && f >= releaseFrame - 2 && f < releaseFrame) continue; // 松手前两次绘制缺席，不得吞掉已送达的步子
    now = t;
    const paint = draw;
    draw = null;
    paint?.(t);
    if (t - release >= 650) continue;
    const js = jellyState();
    const scales = [...glass.style.transform.matchAll(/scale\(([^,]+),([^)]+)\)/g)];
    const sx = scales.reduce((v, m) => v * m[1], 1), sy = scales.reduce((v, m) => v * m[2], 1);
    if (trace) console.log([name, t, js.steps - startSteps, js.st, js.sv, sx, sy, sx / sy].join(","));
    assert.ok(Math.abs(js.st - st) < 1e-12, `${name} ${t}ms st=${js.st}，预期 ${st}`);
    assert.ok(Math.abs(js.sv - sv) < 1e-12, `${name} ${t}ms sv=${js.sv}，预期 ${sv}`);
    if (t < release) continue;

    // 原型 2746–2757：外层落定晃动与内层拉伸同相位。原生松手落在帧间，按余下的小数步线性插值。
    const u = (t - release) / 650;
    const a = 0.04 * Math.exp(-4.6 * u) * Math.sin(2 * Math.PI * 2.5 * u);
    const k = (t - release) / frame - (f - releaseFrame);
    const s = st + (sv - st * 0.18) * 0.78 * k;
    assert.equal(scales.length, 2, `${name} ${t}ms`);
    assert.ok(Math.abs(sx - (1 + a) * (1 + s)) < 1e-12, `${name} ${t}ms scaleX=${sx}`);
    assert.ok(Math.abs(sy - (1 - a) * (1 - 0.6 * s)) < 1e-12, `${name} ${t}ms scaleY=${sy}`);
    min = Math.min(min, sx / sy);
  }
  assert.equal(glass.style.transform, "");
  console.error(`${name} 松手 ${release}ms，合成宽高比最低 ${min.toFixed(6)}`);
  return min;
}

replay(false, false);
assert.equal(replay(true, false), replay(true, true));
