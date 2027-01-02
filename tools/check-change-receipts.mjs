// node tools/check-change-receipts.mjs (Node 22.12+)。真实聊天、历史和收据模块，事件、存储和元素仅用内存桩。
import assert from "node:assert/strict";

const noop = () => {};
function element() {
  const children = [], parts = new Map();
  return {
    className: "", value: "", hidden: true, dataset: {}, style: {}, children, childNodes: children,
    classList: { add: noop, remove: noop, toggle: noop, contains: () => false },
    setAttribute: noop, removeAttribute: noop, addEventListener: noop, querySelectorAll: () => [],
    get innerHTML() { return this.html; },
    set innerHTML(value) { this.html = value; children.length = 0; },
    append(...nodes) { children.push(...nodes); },
    appendChild(node) { children.push(node); },
    after(node) { this.following = node; },
    remove() { this.removed = true; },
    querySelector(selector) {
      if (selector === ".m.user.stage") return null;
      if (!parts.has(selector)) parts.set(selector, element());
      return parts.get(selector);
    },
  };
}
const db = new Map(), changes = new Map(), loads = [], writes = [], unexpected = [];
let chat, nextId = 1, nextMsgId = 1;
async function invoke(name, args) {
  switch (name) {
    case "chat": chat = args; return;
    case "cancel_chat": return;
    case "history_append": {
      writes.push(args);
      const convId = args.convId ?? nextId++;
      const { role, content, task } = args;
      const msg = { id: nextMsgId++, role, content, task };
      db.set(convId, [...(db.get(convId) || []), msg]);
      return { conv_id: convId, msg_id: msg.id };
    }
    case "history_load": return structuredClone(db.get(args.convId));
    case "list_changes": loads.push(args.task); return structuredClone(changes.get(args.task));
    default: unexpected.push(name); throw new Error(name);
  }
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
const { openConv } = await import("../src/app/history.js");
const { run } = await import("../src/app/chat.js");
for (const name of ["appearance", "team", "tasks", "attach", "peek", "receipt", "voice", "chat", "send"]) {
  const mod = await import(`../src/app/${name}.js`);
  mod["init" + name[0].toUpperCase() + name.slice(1)]();
}
function restart() {
  $("#msgs").innerHTML = "";
  conv.initConversation();
  Object.assign(S, { open: true, cfg: {}, tasks: [], msgs: S.conv.msgs, busy: null, convId: null });
  chat = null;
  return S.conv;
}
const drain = () => new Promise(setImmediate);
const bubble = () => $("#msgs").children.at(-1);
const question = "整理资料";
const change = { id: "item", path: "PRIVATE_PATH", backup: "PRIVATE_BACKUP", kind: "修改", status: "active" };
const error = { type: "error", message: "RAW_ERROR PRIVATE_PATH PRIVATE_CONTENT" };
function start(c, changed = true) {
  c.msgs.push({ role: "user", content: question });
  run(undefined, c);
  const { id, onEvent } = chat;
  if (changed) {
    changes.set(id, [change]);
    onEvent.onmessage({ type: "change", change });
  }
  return onEvent;
}

// 首次提问还未拿到历史 id 就结束；迟到事件和旧停止回调不能重复追加。
for (const [st, partial] of [
  ["err", ""], ["err", "已完成一半"], ["stop", ""], ["stop", " \n"], ["stop", "部分正文"], ["done", "完整正文"],
]) {
  const c = restart();
  const first = conv.saveMsg(c, "user", question);
  const channel = start(c), id = c.busy, stop = c.stop, user = c.msgs[0];
  if (partial) channel.onmessage({ type: "delta", text: partial });
  if (st === "stop") stop();
  else channel.onmessage(st === "err" ? error : { type: "done" });
  channel.onmessage(error);
  stop();
  await first;
  await drain();
  const rows = db.get(c.id);
  assert.equal(rows.length, 2);
  assert.equal(rows[0].task, null);
  const reply = rows[1];
  assert.equal(reply.role, "assistant");
  assert.equal(reply.task, id);
  assert.equal(c.task.st, st);
  if (partial.trim()) assert(reply.content.startsWith(partial));
  assert.doesNotMatch(reply.content, /PRIVATE|RAW_ERROR/);
  if (st === "done") assert.equal(reply.content, partial);
  else assert.match(reply.content, /\n\n（已停止）$/);
  if (st === "stop") assert.equal(reply.content, `${partial.trim() || "文件已有改动。"}\n\n（已停止）`);
  if (st === "err") {
    assert.match(reply.content, /出错/);
    assert.equal(c.msgs.at(-1), user);
    const failed = bubble(), text = failed.querySelector(".txt");
    assert(text.innerHTML.includes(partial));
    assert.match(text.following.textContent, /出错/);
    assert.doesNotMatch(`${text.innerHTML} ${text.textContent} ${text.following.textContent}`, /PRIVATE|RAW_ERROR/);
    const retry = failed.querySelector(".meta").children.find((button) => button.textContent === "重试");
    retry.onclick({ currentTarget: retry });
    assert(!failed.removed && retry.removed);
    assert.notEqual(chat.id, id);
    assert.deepEqual(chat.messages, [user]);
    chat.onEvent.onmessage(error);
    await drain();
    assert.deepEqual(db.get(c.id), rows);
  }
  restart();
  loads.length = 0;
  await openConv({ id: c.id, title: question });
  assert.deepEqual(loads, [id]);
  assert.equal(S.conv.skillSource !== null, st === "done");
  const list = bubble().children.find((node) => node.className === "file-changes");
  const undo = list.children[0].children[1];
  assert.equal(undo.textContent, "撤回");
  assert(!undo.disabled && typeof undo.onclick === "function"); // 仅检查入口，不触发撤回
}

// 当前气泡保留可操作的提示，服务端诊断、模型名不展示；提示也不进历史和模型上下文。
for (const [message, hint, settings] of [
  ["API Key 不对或没有权限（401）：<b>RAW_ERROR PRIVATE_PATH</b>", "API Key 不对或没有权限（401）", true],
  ["模型「PRIVATE_MODEL」还没有填 API Key。右键小球 → 设置 → 模型。", "还没有填 API Key。右键小球 → 设置 → 模型。", true],
  ["已用 50000 tokens，到了单个任务的上限（设置 → Agents → 预算），已停止", "设置 → Agents → 预算", true],
  ["连接中断：RAW_ERROR PRIVATE_PATH", "连接中断", false],
  ["连接超时", "连接超时", false],
]) {
  const c = restart();
  await conv.saveMsg(c, "user", question);
  const channel = start(c), partial = "已完成一半";
  channel.onmessage({ type: "delta", text: partial });
  channel.onmessage({ type: "error", message });
  await drain();
  const text = bubble().querySelector(".txt"), status = text.following;
  assert(text.innerHTML.includes(partial));
  assert(status.textContent.includes(hint));
  assert.doesNotMatch(status.textContent, /PRIVATE|RAW_ERROR|<b>/);
  assert(!status.innerHTML);
  assert.equal(bubble().querySelector(".meta").children.some((b) => b.textContent === "去设置"), settings);
  assert.deepEqual(c.msgs, [{ role: "user", content: question }]);
  assert.equal(db.get(c.id)[1].content, `${partial}\n\n本轮出错，文件已有改动。\n\n（已停止）`);
}

// 未改文件、临时任务、已删除/换代、没有对应普通历史均不能新增回执或新建孤立历史。
for (const mode of ["unchanged", "temporary", "switching", "detached", "deleted", "epoch", "missing"]) {
  for (const stop of [false, true]) {
    const c = restart();
    if (mode === "temporary") c.tmp = true;
    else if (mode === "switching") c.tmpChanging = true;
    else if (mode !== "missing") await conv.saveMsg(c, "user", question);
    const before = writes.length;
    const channel = start(c, mode !== "unchanged");
    if (mode === "detached") c.detached = true;
    if (mode === "deleted") conv.setConvId(c, null);
    if (mode === "epoch") c.historyEpoch++;
    if (stop) c.stop();
    else channel.onmessage(error);
    await drain();
    assert.equal(writes.length, before, mode);
  }
}
assert.deepEqual(unexpected, []);
console.log("Change receipts, restart lookup, retry and history exclusions passed.");
