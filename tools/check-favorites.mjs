// node tools/check-favorites.mjs (Node 22.12+)。真实前端模块，只有内存里的历史、收藏、DOM 和剪贴板。
import assert from "node:assert/strict";

const noop = () => {};
const created = new Set();
function classTokens(el) {
  return String(el._className || "")
    .split(/\s+/)
    .filter(Boolean);
}
function matches(el, selector) {
  if (selector.startsWith(".")) {
    const need = selector.slice(1).split(".");
    return need.every((c) => classTokens(el).includes(c));
  }
  if (selector === "[data-fv]") return el.dataset.fv != null;
  if (selector.startsWith("[data-f=")) {
    const v = selector.match(/^\[data-f="?([^"\]]+)"?\]$/)?.[1];
    return el.dataset.f === v;
  }
  return String(el.tagName || "").toLowerCase() === selector.toLowerCase();
}
function descendants(root, out = []) {
  for (const c of root.children || []) {
    if (!c || !c.children) continue;
    out.push(c);
    descendants(c, out);
  }
  return out;
}
function element(tag = "div") {
  const parts = new Map();
  const el = {
    tagName: tag.toUpperCase(),
    children: [],
    childNodes: [],
    parentNode: null,
    dataset: {},
    style: {},
    attrs: {},
    _className: "",
    _text: "",
    _html: "",
    hidden: false,
    tabIndex: 0,
    scrollTop: 0,
    offsetTop: 0,
    offsetWidth: 0,
    get className() {
      return this._className;
    },
    set className(v) {
      this._className = String(v || "");
    },
    get textContent() {
      return this._text;
    },
    set textContent(v) {
      this._text = String(v ?? "");
    },
    get innerHTML() {
      return this._html;
    },
    set innerHTML(v) {
      this._html = String(v ?? "");
      this.children.length = 0;
      this.childNodes.length = 0;
      parts.clear();
    },
    classList: {
      add(...cs) {
        const set = new Set(classTokens(el));
        for (const c of cs) set.add(c);
        el._className = [...set].join(" ");
      },
      remove(...cs) {
        const set = new Set(classTokens(el));
        for (const c of cs) set.delete(c);
        el._className = [...set].join(" ");
      },
      toggle(c, force) {
        const has = classTokens(el).includes(c);
        const on = force === undefined ? !has : !!force;
        if (on) el.classList.add(c);
        else el.classList.remove(c);
        return on;
      },
      contains(c) {
        return classTokens(el).includes(c);
      },
    },
    setAttribute(k, v) {
      this.attrs[k] = String(v);
      if (k === "id") this.id = String(v);
    },
    getAttribute(k) {
      return this.attrs[k] ?? null;
    },
    removeAttribute(k) {
      delete this.attrs[k];
    },
    append(...nodes) {
      for (const n of nodes) {
        const node = typeof n === "string" ? Object.assign(element("span"), { textContent: n }) : n;
        if (!node) continue;
        if (node.parentNode?.children) {
          const i = node.parentNode.children.indexOf(node);
          if (i >= 0) node.parentNode.children.splice(i, 1);
        }
        node.parentNode = this;
        this.children.push(node);
        this.childNodes = this.children;
      }
    },
    appendChild(node) {
      this.append(node);
      return node;
    },
    insertBefore(node, ref) {
      if (node.parentNode?.children) {
        const i = node.parentNode.children.indexOf(node);
        if (i >= 0) node.parentNode.children.splice(i, 1);
      }
      node.parentNode = this;
      const i = this.children.indexOf(ref);
      if (i >= 0) this.children.splice(i, 0, node);
      else this.children.push(node);
      this.childNodes = this.children;
      return node;
    },
    after(node) {
      const parent = this.parentNode;
      if (!parent) return;
      const i = parent.children.indexOf(this);
      node.parentNode = parent;
      if (i >= 0) parent.children.splice(i + 1, 0, node);
      else parent.children.push(node);
      parent.childNodes = parent.children;
    },
    remove() {
      const parent = this.parentNode;
      if (!parent) return;
      const i = parent.children.indexOf(this);
      if (i >= 0) parent.children.splice(i, 1);
      this.parentNode = null;
    },
    querySelector(selector) {
      if (selector === ".m.user.stage") return null;
      if (parts.has(selector)) return parts.get(selector);
      const found = descendants(this).find((n) => matches(n, selector));
      if (found) return found;
      const lazy = element(selector.startsWith(".") ? "div" : selector);
      if (selector.startsWith(".")) lazy.className = selector.slice(1);
      if (selector.startsWith("[data-f=")) lazy.dataset.f = selector.match(/="?([^"\]]+)"?/)?.[1];
      lazy.parentNode = this;
      parts.set(selector, lazy);
      return lazy;
    },
    querySelectorAll(selector) {
      return descendants(this).filter((n) => matches(n, selector));
    },
    addEventListener(name, fn) {
      this[name] = fn;
    },
    focus: noop,
    scrollIntoView: noop,
    closest: () => null,
  };
  el.childNodes = el.children;
  created.add(el);
  return el;
}

const noopObserver = class {
  observe() {}
  disconnect() {}
  takeRecords() {
    return [];
  }
};
const dom = element("html");
Object.assign(dom, {
  body: element("body"),
  createElement: (tag) => element(tag),
  createDocumentFragment: () => element("fragment"),
  createTextNode: (textContent) => Object.assign(element("span"), { textContent }),
  querySelector(selector) {
    if (selector.startsWith("#")) {
      const id = selector.slice(1);
      for (const el of created) if (el.id === id) return el;
      if (id.startsWith("fav")) return null;
      const el = element("div");
      el.id = id;
      return el;
    }
    return element("div");
  },
  querySelectorAll: () => [],
});

const db = new Map();
const favoritesDb = new Map();
const calls = [];
let nextConv = 1;
let nextMsg = 1;
let nextFav = 1;
let copied = "";
let failFavorites = false;
let tmpDeleteFail = null;
let blocked = null;
let favoriteListHold = null;
let favoriteAddHold = null;
function pause(name) {
  const started = Promise.withResolvers(),
    gate = Promise.withResolvers();
  blocked = { name, started, gate };
  return { started: started.promise, resume: gate.resolve, fail: () => gate.reject(new Error("模拟失败")) };
}
function holdResponse(kind) {
  const started = Promise.withResolvers(),
    gate = Promise.withResolvers();
  const hold = { started, gate };
  if (kind === "favorite_list") favoriteListHold = hold;
  else favoriteAddHold = hold;
  return { started: started.promise, resume: gate.resolve };
}
function addConv(title, rows) {
  const id = nextConv++;
  const msgs = rows.map((r) => ({ id: nextMsg++, role: r.role, content: r.content }));
  db.set(id, { title, updated: Date.now(), msgs });
  return { id, msgs };
}
const conv1 = addConv("会话一", [
  { role: "user", content: "问题一" },
  { role: "assistant", content: "相同的回答" },
]);
const conv2 = addConv("会话二", [
  { role: "user", content: "问题二" },
  { role: "assistant", content: "相同的回答" },
]);

function appendHistory(args) {
  let convId = args.convId;
  if (convId == null) {
    convId = nextConv++;
    db.set(convId, { title: args.title || String(args.content).slice(0, 16), updated: Date.now(), msgs: [] });
  }
  const c = db.get(convId);
  if (!c) throw new Error("这个对话已不存在，不能再写入历史");
  const msg = { id: nextMsg++, role: args.role, content: args.content };
  c.msgs.push(msg);
  c.updated = Date.now();
  return { conv_id: convId, msg_id: msg.id };
}

function deleteHistory(args) {
  if (args.temporary === true) {
    if (tmpDeleteFail) throw new Error(tmpDeleteFail);
    for (const [key, f] of favoritesDb) if (f.conv_id === args.convId) favoritesDb.delete(key);
  }
  db.delete(args.convId);
  return null;
}

async function invoke(name, args = {}) {
  calls.push([name, args]);
  if (blocked?.name === name) {
    const b = blocked;
    blocked = null;
    b.started.resolve();
    await b.gate.promise;
  }
  switch (name) {
    case "js_log":
      return null;
    case "history_list":
      return [...db.entries()].map(([id, c]) => ({ id, title: c.title, updated: c.updated, count: c.msgs.length }));
    case "history_load":
      return structuredClone(db.get(args.convId)?.msgs || []);
    case "history_append":
      return appendHistory(args);
    case "history_delete":
      return deleteHistory(args);
    case "history_clear":
      db.clear();
      favoritesDb.clear();
      return null;
    case "list_changes":
      return [];
    case "favorite_list": {
      if (failFavorites) throw new Error("收藏读取失败");
      const result = [...favoritesDb.values()].map((f) => ({
        ...f,
        conv_exists: db.has(f.conv_id),
        msg_exists: !!db.get(f.conv_id)?.msgs.some((m) => m.id === f.msg_id && m.role === "assistant"),
      }));
      if (favoriteListHold) {
        const hold = favoriteListHold;
        favoriteListHold = null;
        hold.started.resolve();
        await hold.gate.promise;
      }
      return result;
    }
    case "favorite_add": {
      const c = db.get(args.convId);
      const m = c?.msgs.find((x) => x.id === args.msgId && x.role === "assistant");
      if (!m) throw new Error("只能收藏已保存的助手回答");
      const key = `${args.convId}:${args.msgId}`;
      let f = favoritesDb.get(key);
      if (!f) {
        f = {
          id: nextFav++,
          conv_id: args.convId,
          msg_id: args.msgId,
          conv_title: c.title,
          content: m.content,
          created: 1000 + nextFav,
        };
        favoritesDb.set(key, f);
      }
      const snapshot = { ...f, conv_exists: true, msg_exists: true };
      if (favoriteAddHold) {
        const hold = favoriteAddHold;
        favoriteAddHold = null;
        hold.started.resolve();
        await hold.gate.promise;
      }
      return snapshot;
    }
    case "favorite_remove":
      favoritesDb.delete(`${args.convId}:${args.msgId}`);
      return null;
    default:
      throw new Error(`unknown command ${name}`);
  }
}

Object.assign(globalThis, {
  devicePixelRatio: 1,
  addEventListener: noop,
  requestAnimationFrame: noop,
  cancelAnimationFrame: noop,
  setInterval: noop,
  setTimeout: noop,
  matchMedia: () => ({ matches: false, addEventListener: noop }),
  ResizeObserver: noopObserver,
  MutationObserver: noopObserver,
  document: dom,
  window: {
    addEventListener: noop,
    __TAURI__: {
      core: { invoke, Channel: class {} },
      event: { listen: noop },
      dpi: {},
      window: { getCurrentWindow: noop },
      webview: { getCurrentWebview: () => ({ onDragDropEvent: noop }) },
    },
  },
});
Object.defineProperty(globalThis, "localStorage", { value: { getItem: () => null, setItem: noop } });
Object.defineProperty(globalThis, "navigator", {
  value: {
    clipboard: {
      writeText: async (text) => {
        copied = text;
      },
    },
  },
});

const state = await import("../src/app/state.js");
state.initState();
const { S, $ } = state;
const hist = await import("../src/app/history.js");
const fav = await import("../src/app/favorites.js");
for (const name of ["appearance", "team", "tasks", "attach", "peek", "receipt", "input", "conversation"]) {
  const mod = await import(`../src/app/${name}.js`);
  const init = mod["init" + name[0].toUpperCase() + name.slice(1)];
  if (typeof init === "function") init();
}
Object.assign(S, { open: true, cfg: {}, msgs: S.conv.msgs, busy: null });
hist.initHistory();

const click = (el) => el.onclick({ stopPropagation: noop });
const aiBubble = (msgId) => $("#msgs").querySelectorAll(".m.ai").find((el) => el._msgId === msgId);
const starOf = (msgId) => aiBubble(msgId).querySelector(".fvr").querySelector(".fvs");
const copyCount = (msgId) =>
  aiBubble(msgId)
    .querySelectorAll("button")
    .filter((b) => b.textContent === "复制").length;
const favButton = (key) => $("#favSeg").querySelectorAll("[data-fv]").find((b) => b.dataset.fv === key);

// 历史列表和收藏筛选标签初始化
await hist.loadHistory();
assert.equal($("#histList").children.length, 2);
assert.ok($("#favSeg"));
assert.ok(favButton("all") && favButton("fav"));

// 打开历史会话：回答下有收藏行；同文不同消息按稳定 id 各自收藏
await hist.openConv({ id: conv1.id, title: "会话一" });
assert.equal(S.conv.id, conv1.id);
const msg1 = conv1.msgs[1].id;
assert.equal(copyCount(msg1), 1, "历史回答只有一份复制按钮");
const star1 = starOf(msg1);
assert.equal(star1.getAttribute("aria-pressed"), "false");
await click(star1);
assert.deepEqual(calls.at(-1)[0], "favorite_add");
assert.deepEqual(calls.at(-1)[1], { convId: conv1.id, msgId: msg1 });
assert.equal(star1.getAttribute("aria-pressed"), "true");
assert.equal(star1.querySelector("span").textContent, "已收藏");
assert.equal(favoritesDb.size, 1);
const snapshot = [...favoritesDb.values()][0];
assert.equal(snapshot.content, "相同的回答");
assert.equal(snapshot.conv_title, "会话一");
await click(star1.parentNode.querySelector("[data-f=copy]"));
assert.equal(copied, "相同的回答");
assert.equal($("#toast").textContent, "已复制");

await hist.openConv({ id: conv2.id, title: "会话二" });
assert.equal(S.conv.id, conv2.id);
const msg2 = conv2.msgs[1].id;
assert.equal(copyCount(msg2), 1, "每条历史回答只保留一个复制按钮");
const star2 = starOf(msg2);
assert.equal(star2.getAttribute("aria-pressed"), "false", "同文回答不串星标");
await click(star2);
assert.equal(favoritesDb.size, 2);
assert.equal(star2.getAttribute("aria-pressed"), "true");

// 取消收藏
await click(star2);
assert.equal(favoritesDb.size, 1);
assert.equal(star2.getAttribute("aria-pressed"), "false");
assert.equal($("#toast").textContent, "已取消收藏");
await click(star2);
assert.equal(favoritesDb.size, 2);

// 临时对话禁用收藏，点击不改后端
S.conv.tmp = true;
fav.syncFavRows();
assert.equal(star2.getAttribute("aria-disabled"), "true");
assert.equal(star2.title, "临时对话不能收藏");
const addCalls = calls.filter(([name]) => name === "favorite_add").length;
await click(star2);
assert.equal(calls.filter(([name]) => name === "favorite_add").length, addCalls);
assert.equal($("#toast").textContent, "临时对话不能收藏");
S.conv.tmp = false;
fav.syncFavRows();
assert.equal(star2.getAttribute("aria-disabled"), "false");

// 点收藏切换会话并高亮；当前对话显示只读卡
const favs = fav.getFavorites();
const fav1 = favs.find((f) => f.conv_id === conv1.id);
const fav2 = favs.find((f) => f.conv_id === conv2.id);
await hist.openFavorite(fav1);
assert.equal(S.conv.id, conv1.id);
assert.ok(aiBubble(msg1).classList.contains("fvflash"), "切到原会话并高亮对应回答");
await hist.openFavorite(fav2);
assert.equal(S.conv.id, conv2.id);
assert.ok(aiBubble(msg2).classList.contains("fvflash"));
await hist.openFavorite(fav2);
assert.equal($("#favRo").hidden, false);
assert.equal($("#histList").hidden, true);
assert.equal($("#favSeg").hidden, true);
assert.match($("#favRoSrc").textContent, /来自「会话二」/);
assert.match($("#favRoSrc").textContent, /当前对话/);
assert.equal($("#favRoTxt").textContent, "相同的回答");
await $("#favRoCopy").onclick();
assert.equal(copied, "相同的回答");
$("#favRoBack").onclick();
assert.equal($("#favRo").hidden, true);
assert.equal($("#histList").hidden, false);
assert.equal($("#favSeg").hidden, false);

// 收藏视图：快照列表、筛选和只读回退
favButton("fav").onclick();
await Promise.resolve();
await Promise.resolve();
assert.equal($("#clearHist").hidden, true);
assert.equal($("#histList").children.length, 2);
assert.equal($("#histList").children[0].querySelector("small").textContent, "来自「会话二」");
assert.equal($("#histList").children[0].querySelector(".t").textContent, "相同的回答");

// 普通删除原对话后快照仍在；不是当前会话时回退只读卡（原对话已不在历史记录里）
await hist.openConv({ id: conv1.id, title: "会话一" });
db.delete(conv2.id);
await hist.loadHistory({ keepView: true });
const fav2Gone = fav.getFavorites().find((f) => f.conv_id === conv2.id);
assert.equal(fav2Gone.conv_exists, false);
assert.equal(fav2Gone.msg_exists, false);
assert.equal(fav2Gone.content, "相同的回答");
const loadCallsBefore = calls.filter(([name]) => name === "history_load").length;
await hist.openFavorite(fav2Gone);
assert.equal(S.conv.id, conv1.id, "原对话已删时不切走");
assert.equal(calls.filter(([name]) => name === "history_load").length, loadCallsBefore);
assert.match($("#favRoSrc").textContent, /原对话已不在历史记录里/);
assert.equal($("#favRoTxt").textContent, "相同的回答");
await $("#favRoUn").onclick();
assert.equal(favoritesDb.size, 1);
assert.equal($("#favRo").hidden, true);
assert.equal($("#histList").children.length, 1);

// 读取收藏失败时保留已有缓存，不把界面星标一次清空
failFavorites = true;
await fav.loadFavorites();
assert.equal(fav.getFavorites().length, 1);
failFavorites = false;

// 切回全部历史
favButton("all").onclick();
await Promise.resolve();
await Promise.resolve();
assert.equal($("#histList").children.length, 1);

// 全部删除清空历史和收藏缓存；确认文案说清包含收藏
await $("#clearHist").onclick();
assert.match($("#clearHist").textContent, /含收藏/);
await $("#clearHist").onclick();
await Promise.resolve();
await Promise.resolve();
assert.equal(db.size, 0);
assert.equal(favoritesDb.size, 0);
assert.equal(fav.getFavorites().length, 0);

// 新契约：history_append 返回 {conv_id,msg_id}；history_delete 普通删除保留收藏，temporary:true 同事务清收藏
const contractConv = await invoke("history_append", { convId: null, role: "user", content: "契约问题" });
assert.ok(contractConv.conv_id && contractConv.msg_id);
const contractReply = await invoke("history_append", {
  convId: contractConv.conv_id,
  role: "assistant",
  content: "契约回答",
});
assert.equal(contractReply.conv_id, contractConv.conv_id);
const contractFav = await invoke("favorite_add", {
  convId: contractConv.conv_id,
  msgId: contractReply.msg_id,
});
assert.equal(contractFav.msg_id, contractReply.msg_id);
await invoke("history_delete", { convId: contractConv.conv_id });
assert.equal(favoritesDb.size, 1, "普通 history_delete 保留收藏快照");
await invoke("history_delete", { convId: contractConv.conv_id, temporary: true });
assert.equal(favoritesDb.size, 0, "temporary:true 同事务清掉该会话收藏");

// 回答保存后绑定稳定 msg id；转临时同事务清收藏，失败保留 UI/快照
const convMod = await import("../src/app/conversation.js");
convMod.newChat();
const c = S.conv;
const answer = { role: "assistant", content: "新回答" };
c.msgs.push(answer);
const msgId = await convMod.saveMsg(c, "assistant", "新回答", null, "新对话", answer);
assert.equal(answer.msg_id, msgId);
assert.ok(c.id != null);
assert.ok(db.get(c.id).msgs.some((m) => m.id === msgId && m.content === "新回答"));
favoritesDb.set(`${c.id}:${msgId}`, {
  id: nextFav++,
  conv_id: c.id,
  msg_id: msgId,
  conv_title: db.get(c.id).title,
  content: "新回答",
  created: 9000,
});
await fav.loadFavorites();
assert.equal(fav.getFavorites().length, 1);
const oldId = c.id;
tmpDeleteFail = "模拟失败";
await convMod.setTmp(c, true);
assert.equal(c.tmp, false);
assert.equal(c.id, oldId);
assert.ok(db.has(oldId));
assert.equal(fav.getFavorites().length, 1);
assert.match($("#toast").textContent, /模拟失败/);
tmpDeleteFail = null;
await convMod.setTmp(c, true);
assert.equal(c.tmp, true);
assert.equal(c.id, null);
assert.equal(db.has(oldId), false);
assert.equal(favoritesDb.size, 0);
assert.equal(fav.getFavorites().length, 0);

// 过期历史打开在切换后不能迟到挂回
const race = addConv("竞态会话", [{ role: "user", content: "竞态问题" }]);
const read = pause("history_load");
const opening = hist.openConv({ id: race.id, title: "竞态会话" });
await read.started;
convMod.newChat();
read.resume();
await opening;
assert.notEqual(S.conv.id, race.id);

// 切走再切回，星标由当前缓存重新同步；取消按稳定 conv_id+msg_id，不依赖对象引用
const switchConv = addConv("切回星标", [
  { role: "user", content: "切回问题" },
  { role: "assistant", content: "切回回答" },
]);
const switchMsg = switchConv.msgs[1].id;
favoritesDb.set(`${switchConv.id}:${switchMsg}`, {
  id: nextFav++,
  conv_id: switchConv.id,
  msg_id: switchMsg,
  conv_title: switchConv.title,
  content: "切回回答",
  created: 9100,
});
await hist.loadHistory();
await fav.loadFavorites();
await hist.openConv({ id: switchConv.id, title: switchConv.title });
assert.equal(starOf(switchMsg).getAttribute("aria-pressed"), "true");
convMod.newChat();
assert.equal(S.conv.id, null);
await hist.openConv({ id: switchConv.id, title: switchConv.title });
assert.equal(starOf(switchMsg).getAttribute("aria-pressed"), "true", "切走再切回星标保持");
const removeHold = pause("favorite_remove");
const removing = click(starOf(switchMsg));
await removeHold.started;
await fav.loadFavorites();
removeHold.resume();
await removing;
assert.equal(fav.getFavorites().length, 0, "取消按稳定 id 删除，缓存对象被替换也清干净");
assert.equal(favoritesDb.size, 0);
assert.equal(starOf(switchMsg).getAttribute("aria-pressed"), "false");

// 迟到 favorite_add 不能在转临时/清空后把快照塞回缓存
const lateAddConv = addConv("迟到收藏", [
  { role: "user", content: "迟到问题" },
  { role: "assistant", content: "迟到回答" },
]);
const lateAddMsg = lateAddConv.msgs[1].id;
await hist.loadHistory();
await fav.loadFavorites();
await hist.openConv({ id: lateAddConv.id, title: lateAddConv.title });
const lateStar = starOf(lateAddMsg);
const addHold = holdResponse("favorite_add");
const adding = click(lateStar);
await addHold.started;
await convMod.setTmp(S.conv, true);
assert.equal(S.conv.tmp, true);
assert.equal(S.conv.id, null);
addHold.resume();
await adding;
assert.equal(fav.getFavorites().some((f) => f.conv_id === lateAddConv.id), false, "迟到 favorite_add 不复活临时已删快照");
assert.equal(favoritesDb.size, 0);
assert.equal(lateStar.getAttribute("aria-pressed"), "false");
assert.equal(lateStar.getAttribute("aria-disabled"), "true");

const clearAddConv = addConv("清空迟到收藏", [
  { role: "user", content: "清空迟到问题" },
  { role: "assistant", content: "清空迟到回答" },
]);
const clearAddMsg = clearAddConv.msgs[1].id;
await hist.loadHistory();
await hist.openConv({ id: clearAddConv.id, title: clearAddConv.title });
const clearAddStar = starOf(clearAddMsg);
const clearAddHold = holdResponse("favorite_add");
const clearAdding = click(clearAddStar);
await clearAddHold.started;
favoritesDb.clear();
fav.clearFavoritesCache();
clearAddHold.resume();
await clearAdding;
assert.equal(fav.getFavorites().length, 0, "迟到 favorite_add 不复活清空后的快照");
assert.equal(clearAddStar.getAttribute("aria-pressed"), "false");

// 迟到 favorite_list 不能在转临时/清空后复活旧快照
const lateListConv = addConv("迟到列表", [
  { role: "user", content: "列表问题" },
  { role: "assistant", content: "列表回答" },
]);
const lateListMsg = lateListConv.msgs[1].id;
favoritesDb.set(`${lateListConv.id}:${lateListMsg}`, {
  id: nextFav++,
  conv_id: lateListConv.id,
  msg_id: lateListMsg,
  conv_title: lateListConv.title,
  content: "列表回答",
  created: 9200,
});
await hist.loadHistory();
await fav.loadFavorites();
assert.equal(fav.getFavorites().length, 1);
await hist.openConv({ id: lateListConv.id, title: lateListConv.title });
const listHold = holdResponse("favorite_list");
const loading = fav.loadFavorites();
await listHold.started;
await convMod.setTmp(S.conv, true);
assert.equal(S.conv.tmp, true);
listHold.resume();
await loading;
assert.equal(fav.getFavorites().length, 0, "迟到 favorite_list 不在转临时后复活快照");
assert.equal(favoritesDb.size, 0);
assert.equal(starOf(lateListMsg).getAttribute("aria-pressed"), "false");

const clearListConv = addConv("清空迟到列表", [
  { role: "user", content: "清空列表问题" },
  { role: "assistant", content: "清空列表回答" },
]);
const clearListMsg = clearListConv.msgs[1].id;
favoritesDb.set(`${clearListConv.id}:${clearListMsg}`, {
  id: nextFav++,
  conv_id: clearListConv.id,
  msg_id: clearListMsg,
  conv_title: clearListConv.title,
  content: "清空列表回答",
  created: 9300,
});
await fav.loadFavorites();
const clearListHold = holdResponse("favorite_list");
const clearingLoad = fav.loadFavorites();
await clearListHold.started;
db.clear();
favoritesDb.clear();
fav.clearFavoritesCache();
clearListHold.resume();
await clearingLoad;
assert.equal(fav.getFavorites().length, 0, "迟到 favorite_list 不在清空后复活快照");

console.log("Favorites snapshot, stable id, switching, highlight, temp disable, read-only fallback and async guards passed.");
