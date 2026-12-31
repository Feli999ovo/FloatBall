// node tools/check-history-dom.mjs (Node 22.12+)。真实前端模块，只有内存里的历史、DOM 和剪贴板。
import assert from "node:assert/strict";

const noop = () => {};
const observers = new Set();
class Observer {
  records = [];
  constructor(callback) { this.callback = callback; }
  observe(root, opts) {
    this.root = root;
    if (opts?.subtree && !opts.attributeFilter) observers.add(this);
  }
  takeRecords() { return this.records.splice(0); }
  disconnect() { observers.delete(this); this.takeRecords(); }
}
function change(target, type) {
  for (const ob of observers) {
    for (let n = target; n; n = n.parentNode) {
      if (n === ob.root) ob.records.push({ target, type });
    }
  }
}
let layouts = 0;
function element() {
  const children = [], parts = new Map();
  let html = "", hidden = true;
  return {
    value: "", className: "", style: {}, dataset: {}, children, childNodes: children,
    classList: { add: noop, remove: noop, toggle: noop, contains: () => false },
    setAttribute: noop, removeAttribute: noop, focus: noop, querySelectorAll: () => [],
    addEventListener(name, fn) { this[name] = fn; },
    get hidden() { return hidden; },
    set hidden(v) { hidden = v; change(this, "attributes"); },
    get scrollHeight() { layouts++; return 1; },
    get innerHTML() { return html; },
    set innerHTML(v) {
      html = v;
      for (const child of children.splice(0)) child.parentNode = null;
      change(this, "childList");
    },
    remove() {
      if (!this.parentNode) return;
      const siblings = this.parentNode.children;
      siblings.splice(siblings.indexOf(this), 1);
      change(this.parentNode, "childList");
      this.parentNode = null;
    },
    append(...nodes) {
      for (const child of nodes) {
        child.remove();
        child.parentNode = this;
        children.push(child);
      }
      change(this, "childList");
    },
    appendChild(child) { this.append(child); },
    querySelector(selector) {
      if (selector === ".m.user.stage") return null;
      if (!parts.has(selector)) parts.set(selector, Object.assign(element(), { parentNode: this }));
      return parts.get(selector);
    },
  };
}
const db = new Map(), calls = [];
const requested = Promise.withResolvers(), changes = Promise.withResolvers();
async function invoke(name, args) {
  calls.push(name);
  if (name === "history_load") return structuredClone(db.get(args.convId));
  if (name === "list_changes") {
    requested.resolve(args.task);
    return changes.promise;
  }
  if (name === "history_delete") return db.delete(args.convId);
  assert.fail(name);
}
let copied;
Object.assign(globalThis, {
  devicePixelRatio: 1, addEventListener: noop, requestAnimationFrame: noop, cancelAnimationFrame: noop,
  setInterval: noop, setTimeout: noop, matchMedia: element,
  ResizeObserver: class { observe() {} }, MutationObserver: Observer,
  document: Object.assign(element(), {
    body: element(), createElement: element, createDocumentFragment: element,
    createTextNode: (textContent) => Object.assign(element(), { textContent }),
  }),
  window: { addEventListener: noop, __TAURI__: {
    core: { invoke }, event: { listen: noop }, dpi: {}, window: { getCurrentWindow: noop },
    webview: { getCurrentWebview: () => ({ onDragDropEvent: noop }) },
  } },
});
Object.defineProperty(globalThis, "localStorage", { value: { getItem: noop, setItem: noop } });
Object.defineProperty(globalThis, "navigator", { value: { clipboard: { writeText: (s) => { copied = s; } } } });

const state = await import("../src/app/state.js");
state.initState();
const { S, $, ask } = state;
const conv = await import("../src/app/conversation.js");
const { openConv } = await import("../src/app/history.js");
for (const name of ["appearance", "team", "tasks", "attach", "peek", "receipt", "input", "conversation"]) {
  const mod = await import(`../src/app/${name}.js`);
  mod["init" + name[0].toUpperCase() + name.slice(1)]();
}
const { sharingConvs } = await import("../src/app/attach.js");
const { pendingCards } = await import("../src/app/tasks.js");
Object.assign(S, { open: true, cfg: {}, msgs: S.conv.msgs });
const msgs = $("#msgs");
let nextMsgId = 100;
const sample = [
  { id: nextMsgId++, role: "user", content: "第一问" },
  { id: nextMsgId++, role: "assistant", content: "**答案**" },
  { id: nextMsgId++, role: "user", content: "第二问" },
  { id: nextMsgId++, role: "assistant", content: "部分回答\n\n（已停止）" },
];
const freshSample = () => sample.map((r) => ({ ...r, id: nextMsgId++ }));
const repeatSample = () => [0, 1, 2].flatMap(() => freshSample());
let nextId = 0;
async function open(rows = freshSample()) {
  db.set(++nextId, rows);
  await openConv({ id: nextId, title: String(nextId) });
  return S.conv;
}

// 未读过历史的会话，即便有 id、内容相同，也必须保持原节点。
const local = S.conv;
conv.setConvId(local, 999);
const bubble = conv.addUserBubble("第一问");
local.msgs.push(sample[0]);
const firstRows = repeatSample();
const first = await open(firstRows);
assert.equal(local.dom.children[0], bubble);
const messages = first.msgs, original = messages.slice(), source = first.skillSource;
for (let i = 1; i < 120; i++) await open(repeatSample());
conv.newChat();
for (let id = 1; id <= 120; id++) assert.equal(conv.liveById.get(id).dom.children.length, 0);
assert.equal(S.tasks.length, 0);
assert.equal(observers.size, 0);
for (let i = 0; i < 2; i++) {
  layouts = 0;
  await openConv({ id: first.id });
  assert(layouts < 5);
  assert.equal(S.conv, first);
  assert.equal(S.msgs, messages);
  assert.equal(messages.length, 12);
  original.forEach((m, j) => assert.equal(messages[j], m));
  firstRows.forEach((r, j) => assert.equal(messages[j].msg_id, r.id));
  assert.equal(first.skillSource, source);
  assert.equal(msgs.children.length, 12);
  assert.equal(msgs.children[1].querySelector(".txt").innerHTML, "<p><b>答案</b></p>");
  assert.equal(msgs.children[1].querySelector(".meta").children.length, 1);
  assert.equal(msgs.children[3].querySelector(".meta").children.length, 0);
  for (const j of [1, 3]) {
    assert.equal(msgs.children[j]._msgId, firstRows[j].id);
    assert.equal(msgs.children[j]._favRow._conv, first);
    assert.equal(msgs.children[j]._favRow._msg.msg_id, firstRows[j].id);
    assert.equal(msgs.children[j]._favRow.children.filter((x) => x.textContent === "复制").length, 1);
  }
  if (!i) conv.newChat();
}
assert.deepEqual(calls, Array(120).fill("history_load"));
const [skill] = msgs.children[1].querySelector(".meta").children;
const copy = msgs.children[1]._favRow.children.find((x) => x.textContent === "复制");
await copy.onclick({ stopPropagation: noop });
assert.equal(copied, "**答案**");
skill.onclick();
assert.equal($("#skillName").value, "第一问");
assert.equal($("#skillSteps").value, copied);

// 离屏后追加的标签和气泡在历史之后，保留本地事件和新技能来源，不再回收。
const bgRows = freshSample();
const bg = await open(bgRows);
conv.newChat();
const tag = element();
bg.dom.append(tag);
const user = conv.addUserBubble("后台", [], bg), ai = conv.addAiBubble(bg);
const latest = { question: "后台", answer: "新回复" };
bg.skillSource = latest;
bg.msgs.push({ role: "user", content: "后台" }, { role: "assistant", content: "新回复" });
conv.showConv(bg);
assert.equal(msgs.children.length, 7);
assert.equal(msgs.children[1]._msgId, bgRows[1].id);
assert.equal(msgs.children[1]._favRow._conv, bg);
assert.equal(msgs.children[1]._favRow._msg.msg_id, bgRows[1].id);
assert.equal(msgs.children[4], tag);
assert.equal(msgs.children[5], user);
assert.equal(msgs.children[6], ai);
assert.equal(bg.skillSource, latest);
conv.newChat();
assert.equal(bg.dom.children.length, 7);

for (const alter of [
  (c) => { c.tmp = true; }, (c) => { c.tmpChanging = true; }, (c) => { c.busy = "busy"; },
  (c) => { c.task = {}; }, (c) => S.tasks.push({ conv: c }), (c) => pendingCards.set(1, { conv: c }),
  (c) => c.queue.push({ paused: true }), () => { ask.value = "草稿"; }, (c) => c.attach.push({ kind: "file" }),
  (c) => sharingConvs.set(c, { paused: true }), (c) => sharingConvs.set(c, { paused: false }),
  (c) => { c.msgs[0].content = "本地变更"; },
  () => msgs.click({ target: { closest: () => true } }),
  () => msgs.scroll({ target: msgs.children[1] }),
  () => { msgs.children[1].querySelector(".txt").innerHTML = "本地变更"; },
  () => {
    msgs.children[1].querySelector(".meta").append(element());
    for (const ob of observers) ob.callback(ob.takeRecords());
  },
]) {
  const c = await open(), el = msgs.children[1];
  alter(c);
  conv.newChat();
  assert.equal(c.dom.children[1], el, String(alter));
  sharingConvs.delete(c);
  pendingCards.clear();
}
// 回执仍在读取时切走，取回后写入的必须是原气泡。
const [taskUser, taskAnswer] = freshSample();
const loading = open([taskUser, { ...taskAnswer, task: "有回执" }]);
assert.equal(await requested.promise, "有回执");
const task = S.conv, answer = msgs.children[1];
conv.newChat();
changes.resolve([{ id: 1, path: "a.txt", kind: "新建" }]);
await loading;
await openConv({ id: task.id });
assert.equal(msgs.children[1], answer);
assert.equal(answer._msgId, taskAnswer.id);
assert.equal(answer._favRow._msg.msg_id, taskAnswer.id);
assert.equal(answer.children.at(-1).className, "file-changes");
assert.equal(calls.filter((x) => x === "list_changes").length, 1);
const removed = await open();
conv.newChat();
const id = removed.id;
await conv.deleteHistory(id);
assert(!conv.liveById.has(id));
assert(removed.detached);
assert.deepEqual(calls.slice(-2), ["history_load", "history_delete"]);
console.log("History DOM release, reconstruction, background appends and guarded sessions passed.");
