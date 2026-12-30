// node tools/check-attachment-summary.mjs (Node 22.12+)。只用内存桩记录 chat 和 history_append 的入参。
import assert from "node:assert/strict";

const noop = () => {};
function element() {
  const parts = new Map(), children = [];
  return {
    children, childNodes: children, style: {}, dataset: {}, className: "", value: "", hidden: true,
    classList: { add: noop, remove: noop, toggle: noop, contains: () => false },
    addEventListener: noop, setAttribute: noop, removeAttribute: noop, focus: noop, remove: noop,
    set innerHTML(_) { children.length = 0; },
    append(...nodes) { children.push(...nodes); },
    appendChild(child) { children.push(child); child.parentNode = this; },
    querySelectorAll: () => [],
    querySelector(selector) {
      if (selector === ".m.user.stage") return null;
      if (!parts.has(selector)) parts.set(selector, element());
      return parts.get(selector);
    },
  };
}
const writes = [], requests = [];
let channel;
async function invoke(name, args) {
  if (name === "chat") {
    channel = args.onEvent;
    requests.push({ temporary: args.temporary, messages: structuredClone(args.messages) });
  } else if (name === "history_append") {
    writes.push(args);
    return 1;
  } else if (name !== "history_delete") assert.fail(name);
}
Object.assign(globalThis, {
  devicePixelRatio: 1, addEventListener: noop, requestAnimationFrame: noop, cancelAnimationFrame: noop,
  setInterval: noop, setTimeout: noop, matchMedia: element,
  MutationObserver: class { observe() {} }, ResizeObserver: class { observe() {} },
  document: { ...element(), body: element(), createElement: element, createTextNode: element, createDocumentFragment: element },
  window: { addEventListener: noop, __TAURI__: {
    core: { invoke, Channel: class {} }, event: { listen: noop }, dpi: {}, window: { getCurrentWindow: noop },
    webview: { getCurrentWebview: () => ({ onDragDropEvent: noop }) },
  } },
});
Object.defineProperty(globalThis, "localStorage", { value: { getItem: noop, setItem: noop } });
const state = await import("../src/app/state.js");
state.initState();
const { S } = state;
const conv = await import("../src/app/conversation.js");
const { send, sendExplicit, submitPrompt, initSend } = await import("../src/app/send.js");
for (const name of ["appearance", "team", "tasks", "attach", "peek", "receipt", "voice", "chat", "input"]) {
  const mod = await import(`../src/app/${name}.js`);
  mod["init" + name[0].toUpperCase() + name.slice(1)]();
}
initSend();
function finish() {
  channel.onmessage({ type: "delta", text: "已读" });
  channel.onmessage({ type: "done" });
}

const file = { kind: "file", name: "甲.txt", text: "仅模型可见\n```\n内嵌围栏" };
const image = { kind: "image", url: "data:image/png;base64,MOCK" };
const literal = "文件「甲.txt」的内容：\n```\n用户手写，不是附件\n```\n\n[截图] 这行也要保留";
async function exercise(temporary) {
  conv.initConversation();
  const c = S.conv;
  Object.assign(S, { open: true, card: true, cfg: {}, tasks: [], msgs: c.msgs, busy: null, convId: null });
  c.tmp = temporary;
  writes.length = requests.length = 0;
  c.attach = [file];
  await send("提问");
  sendExplicit(c, literal, [image, file, { ...file, name: "乙.txt" }]); // 排队后出队
  finish();
  finish();
  submitPrompt(c, { text: "", attach: [image, image] });
  finish();
  submitPrompt(c, { text: "共享", attach: [], shared: image });
  finish();
  await send(literal);
  finish();
  await c.history;
  assert.equal(requests.length, 5);
  for (const req of requests) {
    assert.equal(req.temporary, temporary);
    for (const m of req.messages) assert.deepEqual(Object.keys(m).sort(), ["content", "role"]);
  }
  assert(requests[0].messages[0].content.includes(file.text));
  const mixed = requests[1].messages.at(-1).content;
  assert(mixed[0].text.includes(file.text) && mixed[0].text.endsWith(literal));
  assert.equal(mixed[1].image_url.url, image.url);
  assert.equal(requests[3].messages.at(-1).content[1].image_url.url, image.url);
  assert.equal(requests[4].messages.at(-1).content, literal);
  const before = structuredClone(c.msgs);
  if (temporary) {
    conv.askTmp(false);
    assert.equal(conv.tmpQ.hidden, false);
    conv.tmpNo.onclick();
    assert(c.tmp);
    assert.deepEqual(writes, []);
    conv.askTmp(false);
    await conv.tmpOk.onclick();
    assert(!c.tmp);
  }
  const saved = writes.slice();
  assert.deepEqual(saved.filter((m) => m.role === "user").map((m) => m.content), [
    "[文件：甲.txt] 提问", `[截图] [文件：甲.txt] [文件：乙.txt] ${literal}`, "[截图] [截图] ", "[截图] 共享", literal,
  ]);
  assert.deepEqual(saved.filter((m) => m.role === "assistant").map((m) => m.content), Array(5).fill("已读"));
  assert(!JSON.stringify(saved).includes("仅模型可见"));
  assert(!JSON.stringify(saved).includes(image.url));
  await conv.setTmp(c, true);
  writes.length = 0;
  await conv.setTmp(c, false);
  assert.deepEqual(writes, saved);
  assert.deepEqual(c.msgs, before);
  return saved;
}
const direct = await exercise(false);
assert.deepEqual(await exercise(true), direct);
console.log("Temporary attachment summaries match direct history; chat messages remain unchanged.");
