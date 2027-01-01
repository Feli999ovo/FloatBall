import assert from "node:assert/strict";

class FakeClassList {
  constructor(initial = "") {
    this.set = new Set(initial.split(/\s+/).filter(Boolean));
  }
  add(...names) {
    for (const n of names) this.set.add(n);
  }
  remove(...names) {
    for (const n of names) this.set.delete(n);
  }
  contains(name) {
    return this.set.has(name);
  }
}

class FakeElement {
  constructor(tag, id = "") {
    this.tagName = tag.toUpperCase();
    this.id = id;
    this.hidden = false;
    this.disabled = false;
    this.textContent = "";
    this.title = "";
    this.className = "";
    this.classList = new FakeClassList();
    this.children = [];
    this.listeners = new Map();
    this.parent = null;
  }
  appendChild(child) {
    this.children.push(child);
    child.parent = this;
    return child;
  }
  addEventListener(type, fn) {
    if (!this.listeners.has(type)) this.listeners.set(type, []);
    this.listeners.get(type).push(fn);
  }
  dispatch(type, event = {}) {
    for (const fn of this.listeners.get(type) || []) fn({ preventDefault() {}, ...event });
  }
}

const elements = new Map();
const make = (tag, id, init = {}) => {
  const el = new FakeElement(tag, id);
  Object.assign(el, init);
  elements.set("#" + id, el);
  return el;
};
const undoToast = make("div", "undoToast", { hidden: true });
undoToast.className = "x-utoast";
undoToast.classList = new FakeClassList("x-utoast");
const undoMsg = make("span", "undoMsg");
const undoBtn = make("button", "undoBtn", { textContent: "撤销" });
const undoKbd = make("kbd", "undoKbd", { textContent: "Ctrl+Z" });
make("div", "toast");
make("div", "orb");
make("textarea", "ask");

const documentListeners = new Map();
globalThis.devicePixelRatio = 1;
globalThis.matchMedia = () => ({ matches: false, addEventListener() {} });
globalThis.requestAnimationFrame = () => 0;
globalThis.cancelAnimationFrame = () => {};
globalThis.localStorage = { getItem: () => null, setItem() {} };
globalThis.document = {
  documentElement: new FakeElement("html"),
  body: new FakeElement("body"),
  activeElement: null,
  querySelector(sel) {
    return elements.get(sel) || null;
  },
  createElement(tag) {
    return new FakeElement(tag);
  },
  addEventListener(type, fn) {
    if (!documentListeners.has(type)) documentListeners.set(type, []);
    documentListeners.get(type).push(fn);
  },
  dispatch(type, event = {}) {
    for (const fn of documentListeners.get(type) || []) fn({ preventDefault() {}, ...event });
  },
};

const calls = [];
const results = new Map();
const invoke = async (cmd, args) => {
  calls.push({ cmd, args });
  if (!results.has(cmd)) throw new Error("unknown command " + cmd);
  return results.get(cmd)(args);
};
globalThis.window = {
  addEventListener() {},
  __TAURI__: {
    core: { invoke, Channel: class {} },
    event: { listen() {} },
    window: { getCurrentWindow: () => ({}) },
    dpi: { LogicalSize: class {}, LogicalPosition: class {}, PhysicalPosition: class {} },
  },
};

const { initState } = await import("../src/app/state.js");
const { bindRewriteMessage, rewriteForMessage, addRewriteAction, initRewriteUndo } = await import(
  "../src/app/rewrite-undo.js"
);

initState();
initRewriteUndo();

const tick = (ms = 0) => new Promise((resolve) => setTimeout(resolve, ms));
const count = (cmd) => calls.filter((c) => c.cmd === cmd).length;

// 绑定归一化与不支持提示
const m1 = {};
const r1 = bindRewriteMessage(m1, { supported: true, requestId: 7, expiresInMs: 6000 });
assert.deepEqual(r1, { supported: true, requestId: 7, expiresInMs: 6000 });
assert.equal(rewriteForMessage(m1), r1);
const m2 = {};
const r2 = bindRewriteMessage(m2, { supported: false, message: "仅 Windows 支持" });
assert.equal(r2.supported, false);
assert.equal(r2.message, "仅 Windows 支持");
const m3 = {};
assert.match(bindRewriteMessage(m3, null).message, /暂不支持/);

// 不支持的回复：明确提示，不出现替换按钮
const meta1 = new FakeElement("div");
addRewriteAction(meta1, r2, "改写结果");
assert.equal(meta1.children.length, 1);
assert.equal(meta1.children[0].className, "rw-hint");
assert.equal(meta1.children[0].textContent, "仅 Windows 支持");

// 跨行改写：只给提示，不激活替换
const meta2 = new FakeElement("div");
addRewriteAction(meta2, { supported: true, requestId: 8 }, "第一行\n第二行");
assert.equal(meta2.children.length, 1);
assert.match(meta2.children[0].textContent, /跨行/);

// 点击前绝不自动替换
results.set("sel_replace", ({ requestId }) => ({ undo_id: requestId === 9 ? 101 : 102, expires_in_ms: 60000 }));
results.set("sel_undo_replace", () => null);
results.set("sel_extend_undo", () => null);
const meta3 = new FakeElement("div");
addRewriteAction(meta3, { supported: true, requestId: 9 }, "  改写后  ");
const button1 = meta3.children.find((c) => c.className === "rw-replace");
assert.ok(button1);
assert.equal(button1.textContent, "替换原文");
assert.equal(count("sel_replace"), 0);

button1.dispatch("click");
await tick(5);
assert.equal(count("sel_replace"), 1);
assert.deepEqual(calls.at(-1), { cmd: "sel_replace", args: { requestId: 9, candidate: "改写后" } });
assert.equal(undoToast.hidden, false);
assert.equal(undoToast.classList.contains("on"), true);
assert.equal(undoMsg.textContent, "已替换原文");
assert.equal(undoBtn.hidden, false);
assert.equal(undoKbd.hidden, false);
assert.equal(button1.textContent, "已替换 · 撤销");
assert.equal(button1.disabled, false);

// 第二次替换：栈顶规则，旧按钮禁用
const meta4 = new FakeElement("div");
addRewriteAction(meta4, { supported: true, requestId: 10 }, "第二段改写");
const button2 = meta4.children.find((c) => c.className === "rw-replace");
button2.dispatch("click");
await tick(5);
assert.equal(button1.disabled, true);
assert.equal(button1.title, "之后又改过这行");
assert.equal(button2.disabled, false);
assert.equal(button2.textContent, "已替换 · 撤销");
button1.dispatch("click");
await tick(5);
assert.equal(count("sel_undo_replace"), 0);

// 撤销条撤销栈顶：显示已撤销，旧按钮恢复为栈顶
undoBtn.dispatch("click");
await tick(5);
assert.equal(count("sel_undo_replace"), 1);
assert.deepEqual(calls.at(-1), { cmd: "sel_undo_replace", args: { undoId: 102 } });
assert.equal(undoMsg.textContent, "已撤销");
assert.equal(undoBtn.hidden, true);
assert.equal(undoKbd.hidden, true);
assert.equal(undoToast.classList.contains("x-ut-plain"), true);
assert.equal(button2.textContent, "替换原文");
assert.equal(button2.disabled, true);
assert.equal(button1.disabled, false);

// 倒计时悬停暂停/恢复；过期后按钮失效
results.set("sel_replace", () => ({ undo_id: 103, expires_in_ms: 80 }));
const meta5 = new FakeElement("div");
addRewriteAction(meta5, { supported: true, requestId: 11 }, "第三段改写");
const button3 = meta5.children.find((c) => c.className === "rw-replace");
button3.dispatch("click");
await tick(10);
assert.equal(undoToast.hidden, false);
undoToast.dispatch("pointerenter");
assert.ok(calls.some((c) => c.cmd === "sel_extend_undo" && c.args.remainingMs === 60000));
await tick(120);
assert.equal(undoToast.hidden, false);
undoToast.dispatch("pointerleave");
assert.ok(calls.some((c) => c.cmd === "sel_extend_undo" && c.args.remainingMs >= 800));
await tick(30);
assert.equal(undoToast.hidden, false);
await tick(850);
assert.equal(undoToast.hidden, true);
assert.equal(button3.disabled, true);
assert.equal(button3.title, "撤销已过期");

// 输入框聚焦时不响应本地 Ctrl+Z；普通焦点下只撤销栈顶
const before = count("sel_undo_replace");
document.activeElement = make("input", "focusInput");
document.dispatch("keydown", { ctrlKey: true, key: "z" });
await tick(5);
assert.equal(count("sel_undo_replace"), before);
document.activeElement = null;
document.dispatch("keydown", { ctrlKey: true, key: "z" });
await tick(5);
assert.equal(count("sel_undo_replace"), before + 1);
assert.deepEqual(calls.at(-1), { cmd: "sel_undo_replace", args: { undoId: 101 } });

// 等待回执时按钮只显示「正在替换」「正在撤销」（不带省略号）
let resolveReplace;
results.set("sel_replace", () => new Promise((resolve) => (resolveReplace = resolve)));
const meta6 = new FakeElement("div");
addRewriteAction(meta6, { supported: true, requestId: 12 }, "第四段改写");
const button4 = meta6.children.find((c) => c.className === "rw-replace");
button4.dispatch("click");
assert.equal(button4.textContent, "正在替换");
resolveReplace({ undo_id: 104, expires_in_ms: 60000 });
await tick(5);
assert.equal(button4.textContent, "已替换 · 撤销");
let resolveUndo;
results.set("sel_undo_replace", () => new Promise((resolve) => (resolveUndo = resolve)));
undoBtn.dispatch("click");
assert.equal(button4.textContent, "正在撤销");
resolveUndo(null);
await tick(5);
assert.equal(button4.textContent, "替换原文");

console.log("rewrite undo UI synthetic tests passed");
process.exit(0);
