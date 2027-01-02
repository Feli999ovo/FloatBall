// node tools/check-history-delete.mjs (Node 22.12+)。只加载真实前端模块；存储、事件和元素全在内存。
import assert from "node:assert/strict";

const noop = () => {};
function element() {
  const children = [], parts = new Map();
  return {
    className: "", value: "", hidden: true, dataset: {}, style: {}, children, childNodes: children,
    classList: { add: noop, remove: noop, toggle: noop, contains: () => false },
    setAttribute: noop, removeAttribute: noop, remove: noop, focus: noop, querySelectorAll: () => [],
    set innerHTML(_) { children.length = 0; },
    append(...nodes) { children.push(...nodes); },
    appendChild(child) { children.push(child); child.parentNode = this; },
    querySelector(selector) {
      if (selector === ".m.user.stage") return null;
      if (!parts.has(selector)) parts.set(selector, element());
      return parts.get(selector);
    },
    addEventListener(event, fn) { this[event] = fn; },
    setSelectionRange(a, b) { this.selectionStart = a; this.selectionEnd = b; },
  };
}
const dom = element(), storage = new Map(), db = new Map(), chats = new Map(), calls = [];
const favorites = [];
let nextId = 1, nextMsgId = 1, nextFavId = 1, blocked;
function pause(name) {
  const started = Promise.withResolvers(), gate = Promise.withResolvers();
  blocked = { name, started, gate };
  return { started: started.promise, resume: gate.resolve, fail: () => gate.reject(new Error("模拟失败")) };
}
function favoriteView() {
  return favorites
    .map((f) => {
      const msgs = db.get(f.conv_id) || [];
      return {
        ...f,
        conv_exists: db.has(f.conv_id),
        msg_exists: msgs.some((m) => m.id === f.msg_id && m.role === "assistant"),
      };
    })
    .sort((a, b) => (b.created || 0) - (a.created || 0) || (b.id || 0) - (a.id || 0));
}
async function invoke(name, args = {}) {
  calls.push(name);
  const stored = db.get(args.convId);
  if (stored) for (const m of stored) if (m.id == null) m.id = nextMsgId++;
  const rows = stored?.slice();
  const favRows = favoriteView();
  if (blocked?.name === name) {
    const { started, gate } = blocked;
    blocked = null;
    started.resolve();
    await gate.promise;
  }
  switch (name) {
    case "chat": return chats.set(args.id, args.onEvent);
    case "history_append": {
      if (args.convId != null && !db.has(args.convId)) throw new Error("这个对话已不存在，不能再写入历史");
      const convId = args.convId ?? nextId++;
      const msg = { id: nextMsgId++, role: args.role, content: args.content };
      if (args.task != null) msg.task = args.task;
      db.set(convId, [...(db.get(convId) || []), msg]);
      return { conv_id: convId, msg_id: msg.id };
    }
    case "history_list": return [...db.keys()].map((id) => ({ id, title: String(id), updated: 1 }));
    case "history_load": return rows || [];
    case "history_delete":
      if (args.temporary === true) {
        for (let i = favorites.length - 1; i >= 0; i--)
          if (favorites[i].conv_id === args.convId) favorites.splice(i, 1);
      }
      db.delete(args.convId);
      return null;
    case "history_clear":
      db.clear();
      favorites.length = 0;
      return null;
    case "favorite_list": return favRows;
    case "favorite_add": {
      const msgs = db.get(args.convId) || [];
      const msg = msgs.find((m) => m.id === args.msgId && m.role === "assistant");
      if (!msg) throw new Error("只能收藏已保存的助手回答");
      let f = favorites.find((x) => x.conv_id === args.convId && x.msg_id === args.msgId);
      if (!f) {
        f = {
          id: nextFavId++, conv_id: args.convId, msg_id: args.msgId, conv_title: String(args.convId),
          content: msg.content, created: Date.now(),
        };
        favorites.push(f);
      }
      return { ...f, conv_exists: true, msg_exists: true };
    }
    case "favorite_remove":
      for (let i = favorites.length - 1; i >= 0; i--)
        if (favorites[i].conv_id === args.convId && favorites[i].msg_id === args.msgId) favorites.splice(i, 1);
      return null;
    default: assert.fail(name);
  }
}
const windowListeners = new Map();
const win = {
  addEventListener(type, fn) {
    const list = windowListeners.get(type) || [];
    list.push(fn);
    windowListeners.set(type, list);
  },
  removeEventListener: noop,
  dispatchEvent(event) {
    for (const fn of windowListeners.get(event?.type) || []) fn(event);
  },
  __TAURI__: {
    core: { invoke, Channel: class {} }, event: { listen: noop }, dpi: {}, window: { getCurrentWindow: noop },
    webview: { getCurrentWebview: () => ({ onDragDropEvent: noop }) },
  },
};
Object.assign(globalThis, {
  devicePixelRatio: 1, addEventListener: noop, requestAnimationFrame: noop, cancelAnimationFrame: noop,
  setInterval: noop, setTimeout: noop, matchMedia: element,
  ResizeObserver: class { observe() {} }, MutationObserver: class { observe() {} },
  document: Object.assign(dom, { body: element(), createElement: element, createTextNode: element, createDocumentFragment: element }),
  window: win,
});
Object.defineProperty(globalThis, "localStorage", {
  value: {
    getItem: (k) => storage.get(k), setItem: (k, v) => storage.set(k, v),
    removeItem: (k) => storage.delete(k), clear: () => storage.clear(),
  },
});
const dispatchWindow = (type) => win.dispatchEvent({ type });

const state = await import("../src/app/state.js");
state.initState();
const { S, $, ask, mutable } = state;
const conv = await import("../src/app/conversation.js");
const hist = await import("../src/app/history.js");
const fav = await import("../src/app/favorites.js");
const { submitPrompt, sendExplicit, initSend } = await import("../src/app/send.js");
for (const name of ["appearance", "team", "tasks", "attach", "peek", "receipt", "voice", "chat", "input"]) {
  const mod = await import(`../src/app/${name}.js`);
  mod["init" + name[0].toUpperCase() + name.slice(1)]();
}
function reload() {
  conv.initConversation();
  Object.assign(S, { open: true, cfg: {}, tasks: [], msgs: S.conv.msgs, busy: null, convId: null });
  ask.value = "";
}
initSend();
reload();
hist.initHistory();
const saved = () => JSON.parse(storage.get("fb.askHistory"));
const up = () => ask.keydown({ key: "ArrowUp", preventDefault: noop });
const start = (c, text) => submitPrompt(c, { text, attach: [] });
function finish(c) {
  const channel = chats.get(c.busy);
  channel.onmessage({ type: "delta", text: "迟到的回复" });
  channel.onmessage({ type: "done" });
}
async function remove(id) {
  await hist.loadHistory();
  const row = $("#histList").children.find((node) => node.querySelector(".t").textContent === String(id));
  return row.querySelector(".x").onclick({ stopPropagation: noop });
}
async function clearAll() {
  await $("#clearHist").onclick();
  return $("#clearHist").onclick();
}

// 单删要等正在追加的消息；同文的另一会话、原业务任务和排队发送都还在。
const a = S.conv;
start(a, "同一句");
await a.history;
sendExplicit(a, "排队消息", []);
conv.newChat();
const b = S.conv;
start(b, "同一句");
await b.history;
const writing = pause("history_append");
const append = conv.saveMsg(a, "user", "在途");
await writing.started;
const deletion = remove(a.id);
await new Promise(setImmediate);
assert(!calls.includes("history_delete"));
writing.resume();
await Promise.all([append, deletion]);
assert.equal(S.conv, b);
assert.equal(a.task.st, "run");
finish(a);
assert.equal(a.msgs.at(-1).content, "排队消息");
finish(a);
await conv.historyWrites;
assert.deepEqual([...db.keys()], [b.id]);
assert.deepEqual(saved(), ["同一句"]);
assert.deepEqual(JSON.parse(storage.get("fb.askHistoryIds")), [b.id]);
assert.equal(a.id, null);

// 删除失败不改归属；删除期间完成的回复仍落到原会话。
const failed = pause("history_delete");
const removing = remove(b.id);
await failed.started;
finish(b);
failed.fail();
await removing;
await conv.historyWrites;
assert.match($("#toast").textContent, /模拟失败/);
assert.equal(conv.liveById.get(b.id), b);
assert.equal(db.get(b.id).length, 2);
assert.deepEqual(saved(), ["同一句"]);

// 全清等待首写；确认后新建的会话与输入不属于清理范围。
conv.newChat();
const old = S.conv, first = pause("history_append");
start(old, "尚无 id");
await first.started;
const clearing = clearAll();
await new Promise(setImmediate);
assert(!calls.includes("history_clear"));
const clearingGate = pause("history_clear");
first.resume();
await clearingGate.started;
conv.newChat();
const fresh = S.conv;
start(fresh, "新输入");
clearingGate.resume();
await clearing;
finish(old);
await conv.saveMsg(b, "assistant", "旧任务");
await conv.historyWrites;
assert.equal(S.conv, fresh);
assert.deepEqual([...db.keys()], [fresh.id]);
assert.deepEqual(saved(), ["新输入"]);
up();
assert.equal(ask.value, "新输入");

const badClear = pause("history_clear"), rejected = clearAll();
await badClear.started;
finish(fresh);
badClear.fail();
await rejected;
await conv.historyWrites;
assert.equal(db.get(fresh.id).length, 2);
assert.deepEqual(saved(), ["新输入"]);
await clearAll();
assert.equal(db.size, 0);
assert.deepEqual(saved(), []);
assert.equal(mutable.historyIndex, -1);
up();
assert.equal(ask.value, "");

// 已拿到旧快照的异步打开，不能在单删、全清或切换会话后迟到挂回去。
for (const action of ["delete", "clear", "switch"]) {
  const id = nextId++;
  db.set(id, [{ role: "user", content: "过期快照" }]);
  const read = pause("history_load"), open = hist.openConv({ id });
  await read.started;
  if (action === "delete") await remove(id);
  else if (action === "clear") await clearAll();
  else conv.newChat();
  const current = S.conv;
  read.resume();
  await open;
  assert(!conv.liveById.has(id));
  assert.equal(S.conv, current);
}

// 删除当前已完成会话时，不应取消另一个会话的打开请求；读取时切换到新对话则不同。
const original = nextId - 1;
const other = nextId++;
db.set(other, [{ role: "user", content: "其它历史" }]);
await hist.openConv({ id: other });
const pending = pause("history_load"), loading = hist.openConv({ id: original });
await pending.started;
await remove(other);
pending.resume();
await loading;
assert.equal(S.conv.id, original);

// 转临时跨过首写与切换：保留同文旧输入、后来发送的新输入，拦截旧一代的迟到写入。
storage.set("fb.askHistory", JSON.stringify(["同文旧输入"]));
reload();
const switching = S.conv, firstWrite = pause("history_append");
start(switching, "同文旧输入");
await firstWrite.started;
finish(switching);
const change = conv.setTmp(switching, true);
const late = conv.saveMsg(switching, "assistant", "旧一代");
conv.newChat();
const newer = S.conv;
start(newer, "后来发送");
firstWrite.resume();
await Promise.all([change, late, newer.history]);
assert(switching.tmp);
assert.equal(S.conv, newer);
assert.equal(db.size, 2);
assert.deepEqual(saved(), ["后来发送", "同文旧输入"]);
finish(newer);
await newer.history;
reload();
await remove(newer.id);
assert.deepEqual(saved(), ["同文旧输入"]);

// 模拟旧版字符串记录，转临时只清对应问题；删除失败也不能假切换。
storage.set("fb.askHistory", JSON.stringify(["过期快照", "其它"]));
reload();
await hist.openConv({ id: original });
const target = S.conv;
const failTmp = pause("history_delete"), toggle = conv.setTmp(target, true);
await failTmp.started;
failTmp.fail();
await toggle;
assert(!target.tmp);
assert.equal(saved().length, 2);
ask.value = "草稿";
up();
assert.equal(ask.value, "过期快照");
await conv.setTmp(target, true);
assert(target.tmp);
assert.equal(ask.value, "草稿");
assert.deepEqual(saved(), ["其它"]);
up();
assert.equal(ask.value, "其它");
assert(!calls.includes("cancel_chat"));

// 转临时删收藏后，迟到的 favorite_list 快照不能把已删收藏挂回来。
storage.clear();
reload();
conv.newChat();
const fc = S.conv;
start(fc, "收藏测试");
await fc.history;
finish(fc);
await conv.historyWrites;
const favMsgId = await conv.saveMsg(fc, "assistant", "值得收藏");
assert(Number.isInteger(favMsgId));
favorites.push({
  id: nextFavId++, conv_id: fc.id, msg_id: favMsgId, conv_title: String(fc.id),
  content: "值得收藏", created: Date.now(),
});
await fav.loadFavorites();
assert.equal(fav.getFavorites().length, 1);
const staleFav = pause("favorite_list");
const staleRead = fav.loadFavorites();
await staleFav.started;
await conv.setTmp(fc, true);
assert(fc.tmp);
assert.equal(favorites.length, 0);
staleFav.resume();
await staleRead;
assert.equal(fav.getFavorites().length, 0);

// 清除停写事件后，输入回忆和异步归属更新都不再回写 localStorage。
storage.clear();
reload();
conv.newChat();
const wc = S.conv;
const pendingWipe = pause("history_append");
start(wc, "清除前");
await pendingWipe.started;
assert.deepEqual(saved(), ["清除前"]);
dispatchWindow("fb-wipe-stop-ask-history");
storage.delete("fb.askHistory");
storage.delete("fb.askHistoryIds");
pendingWipe.resume();
await wc.history;
assert(!storage.has("fb.askHistory"));
assert(!storage.has("fb.askHistoryIds"));
conv.rememberAsk(wc, "直接记");
conv.newChat();
const afterWipe = S.conv;
start(afterWipe, "清除后");
await afterWipe.history;
assert(!storage.has("fb.askHistory"));
assert(!storage.has("fb.askHistoryIds"));
ask.value = "草稿";
up();
assert.equal(ask.value, "草稿");
reload();
assert.deepEqual(conv.askHistory, []);
start(S.conv, "重载后");
await S.conv.history;
assert(!storage.has("fb.askHistory"));
assert(!storage.has("fb.askHistoryIds"));
console.log("History deletion, late replies, stale opens, failures and input recall passed.");
