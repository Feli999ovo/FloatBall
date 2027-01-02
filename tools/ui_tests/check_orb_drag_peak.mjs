// 离线检查：未改的 jelly.js 在「每 60Hz 步明确喂一步」时峰值等于原型；
// 若像旧 UI 夹具那样用真实 timer 节奏喂无时间戳样本，调度变慢会改变速度平滑次数，峰值掉出原 8% 断言。
// 只跑纯逻辑（stub DOM/时钟），不启动浏览器。
import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "../..");
const { initState } = await import(pathToFileURL(path.join(root, "src/app/state.js")));
let now = 0;
let rafQ = [];
const glass = { style: {} };
const orb = {
  querySelector: () => glass,
  classList: { contains: () => false },
  style: { setProperty() {}, removeProperty() {} },
  offsetWidth: 72,
};
globalThis.window = {
  __TAURI__: { core: {}, event: {}, window: { getCurrentWindow() {} }, dpi: {} },
  addEventListener() {},
};
globalThis.document = { querySelector: () => orb };
globalThis.matchMedia = () => ({ matches: false });
globalThis.performance = { now: () => now };
globalThis.requestAnimationFrame = (f) => {
  rafQ.push(f);
  return rafQ.length;
};
initState();

const STEP = 1000 / 60;
function protoPeak(v_px_ms, frames = 90) {
  let v = 0, st = 0, sv = 0, peak = 0;
  for (let i = 0; i < frames; i++) {
    v = v * 0.6 + v_px_ms * 0.4;
    const target = Math.min(v * 0.12, 0.28);
    sv = (sv + (target - st) * 0.18) * 0.78;
    st += sv;
    peak = Math.max(peak, st);
  }
  return { peak, st };
}

async function run(name, { frameMs, sampleMs, samples = 45, totalMs = 900 }) {
  now = 100;
  rafQ = [];
  const j = await import(`${pathToFileURL(path.join(root, "src/app/jelly.js"))}?case=${encodeURIComponent(name)}`);
  j.initJelly();
  j.jellyGrab();
  j.jellyDragStart([], now);
  const t0 = now;
  let nextSample = t0 + sampleMs;
  let left = samples;
  let t = t0;
  let peak = 0;
  while (t - t0 < totalMs) {
    t += frameMs;
    now = t;
    while (left > 0 && nextSample <= t) {
      j.jellySample({ dx: 24, dy: 0, dt: 16 });
      left--;
      nextSample += sampleMs;
    }
    const q = rafQ;
    rafQ = [];
    for (const f of q) f(t);
    peak = Math.max(peak, j.jellyState().st);
  }
  return { peak, st: j.jellyState().st };
}

const { peak: expected } = protoPeak(1.5);
const tol = 0.08 * expected;
const fixed = await run("fixed-60hz", { frameMs: 16, sampleMs: 16 });
assert.ok(Math.abs(fixed.peak - expected) < tol, `每帧一步应命中原型峰值：${fixed.peak} vs ${expected}`);
const ciLike = await run("slow-timer", { frameMs: STEP, sampleMs: 28 });
assert.ok(Math.abs(ciLike.peak - expected) >= tol, `timer 变慢应复现原断言失败：${ciLike.peak} vs ${expected}`);
console.log(
  JSON.stringify({
    expected: +expected.toFixed(6),
    tolerance: +tol.toFixed(6),
    perFramePeak: +fixed.peak.toFixed(6),
    slowTimerPeak: +ciLike.peak.toFixed(6),
  }),
);
