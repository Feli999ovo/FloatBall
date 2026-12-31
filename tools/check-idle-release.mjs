// Node 22.12+：node --expose-gc tools/check-idle-release.mjs [轮数]。只用合成消息和内存桩。
import assert from "node:assert/strict";

const noop = () => {};
function element() {
  const children = [], parts = new Map();
  return {
    children, childNodes: children, className: "", hidden: true, value: "", dataset: {}, style: {},
    classList: { add: noop, remove: noop, toggle: noop, contains: () => false },
    setAttribute: noop, removeAttribute: noop, addEventListener: noop, querySelectorAll: () => [],
    append(...nodes) { children.push(...nodes); },
    appendChild(node) { children.push(node); node.parentNode = this; },
    remove() { this.removed = true; },
    querySelector(selector) {
      if (!parts.has(selector)) parts.set(selector, element());
      return parts.get(selector);
    },
  };
}
let chat;
const cancelled = [], unexpected = [];
async function invoke(name, args) {
  if (name === "chat") chat = args;
  else if (name === "cancel_chat") cancelled.push(args.id);
  else if (name === "history_append") return args.convId;
  else unexpected.push(name);
}
Object.assign(globalThis, {
  devicePixelRatio: 1, addEventListener: noop, requestAnimationFrame: () => 1, cancelAnimationFrame: noop,
  setInterval: noop, setTimeout: noop, matchMedia: element,
  MutationObserver: class { observe() {} }, ResizeObserver: class { observe() {} },
  document: Object.assign(element(), { body: element(), createElement: element, createTextNode: element, createDocumentFragment: element }),
  window: { addEventListener: noop, __TAURI__: {
    core: { invoke, Channel: class {} }, event: { listen: noop }, dpi: {}, window: { getCurrentWindow: noop },
    webview: { getCurrentWebview: () => ({ onDragDropEvent: noop }) },
  } },
});
Object.defineProperty(globalThis, "localStorage", { value: { getItem: () => null, setItem: noop } });
const state = await import("../src/app/state.js");
state.initState();
const { S, $ } = state;
const conv = await import("../src/app/conversation.js");
const { run } = await import("../src/app/chat.js");
const { sendExplicit } = await import("../src/app/send.js");
for (const name of ["appearance", "team", "tasks", "attach", "peek", "receipt", "voice", "chat", "send", "conversation"]) {
  const mod = await import(`../src/app/${name}.js`);
  mod["init" + name[0].toUpperCase() + name.slice(1)]();
}
const c = S.conv, bubbles = $("#msgs").children;
Object.assign(S, { open: true, cfg: {}, msgs: c.msgs });
conv.setConvId(c, 1);
const rounds = Number(process.argv[2] ?? 100);
assert(Number.isSafeInteger(rounds) && rounds > 0);
const refs = [];
function complete(i) {
  const callback = () => assert.equal(c.task.st, "done");
  refs.push(new WeakRef(callback));
  c.msgs.push({ role: "user", content: `问题 ${i}` });
  run(undefined, c, false, null, null, callback);
  assert.equal(typeof c.stop, "function");
  assert.equal(S.stopFn, c.stop);
  chat.onEvent.onmessage({ type: "delta", text: `回答 ${i}` });
  chat.onEvent.onmessage({ type: "done" });
  assert.equal(c.stop, null);
  assert.equal(S.stopFn, null);
}
for (let i = 0; i < rounds; i++) complete(i);
await c.history;
chat = null;
await new Promise(setImmediate);
globalThis.gc?.();
// 只断言确定性的引用边；WeakRef 存活数只是观察值，不对回收时机作假设。
const retainedStops = bubbles.filter((el) => typeof el._stop === "function").length;
console.log({ rounds, retainedStops, liveCallbacks: refs.filter((ref) => ref.deref()).length, tasks: S.tasks.length });
assert.equal(retainedStops, 0);
assert.equal(bubbles.length, rounds);
assert.equal(c.msgs.length, rounds * 2);
assert.equal(S.tasks.length, rounds);
assert.equal(conv.liveById.get(1), c);

// 出错可重试；旧回调不能停止新一轮，完成后继续出队。
state.ask.value = "草稿";
sendExplicit(c, "重试我", []);
const failed = bubbles.at(-1), old = chat.onEvent, staleStop = c.stop;
old.onmessage({ type: "error", message: "模拟失败" });
assert(!failed._stop);
failed.querySelector(".meta").children.find((b) => b.textContent === "重试").onclick();
const retry = bubbles.at(-1), active = chat;
assert.notEqual(retry, failed);
old.onmessage({ type: "done" });
staleStop();
assert.equal(c.busy, active.id);
sendExplicit(c, "排队", []);
active.onEvent.onmessage({ type: "change", change: { id: "mock", path: "mock", kind: "修改" } });
active.onEvent.onmessage({ type: "done" });
assert(!retry._stop);
const undo = retry.children.find((node) => node.className === "file-changes").children[0].children[1];
assert.equal(undo.textContent, "撤回");
assert.equal(typeof undo.onclick, "function");
assert.equal(c.queue.length, 0);
assert.equal(c.msgs.at(-1).content, "排队");
const queued = bubbles.at(-1), id = chat.id;
assert.notEqual(id, active.id);
sendExplicit(c, "保留待发", []);

// 任务页停止后台对话，不影响前台的停止入口。
const background = conv.Conv(null);
background.tmp = true;
sendExplicit(background, "后台", []);
const backgroundId = chat.id;
background.stop();
assert(!background.dom.children.at(-1)._stop);
assert.equal(background.stop, null);
assert.equal(S.busy, id);
assert.equal(S.stopFn, c.stop);
S.stopFn();
assert(!queued._stop);
assert.equal(c.queue[0].paused, true);
assert.equal(state.ask.value, "草稿");
assert.deepEqual(cancelled, [backgroundId, id]);
await c.history;
assert.deepEqual(unexpected, []);
