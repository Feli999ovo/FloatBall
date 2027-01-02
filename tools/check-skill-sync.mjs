// node --experimental-vm-modules tools/check-skill-sync.mjs
// 两个窗口只共享广播和假配置。加载实际的监听器，不启动浏览器、Tauri 或模型。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = (path) => readFileSync(new URL(`../src/${path}.js`, import.meta.url), "utf8");
const noop = () => {};
const tick = () => new Promise((resolve) => setImmediate(resolve));
function deferred() {
  let resolve;
  const promise = new Promise((r) => { resolve = r; });
  return { promise, resolve };
}
function element() {
  const el = {
    dataset: {}, children: [], style: { setProperty: noop },
    classList: { remove: noop, contains: (name) => name === el.className },
    set innerHTML(_) { this.children.length = 0; },
    append(...items) { this.children.push(...items); },
    appendChild(item) { this.append(item); },
    addEventListener(name, fn) { this[name] = fn; },
    setAttribute(k, v) { this[k] = v; },
    closest() { return this; },
    querySelector(cls) { return this.children.find((b) => `.${b.className}` === cls); },
    getBoundingClientRect: () => ({ width: 200, height: 40 }),
  };
  return el;
}
const nodes = {};
const $ = (id) => nodes[id] ??= element();
const document = { body: element(), documentElement: element(), createElement: element, getElementById: $ };
const handlers = {};
const listen = (name, fn) => (handlers[name] ??= []).push(fn);
const emit = (name, payload) => Promise.all(handlers[name].map((fn) => fn({ payload })));
const initial = deferred();
let snapshot = initial.promise;
const acts = [];
let resizes = 0;
async function invoke(cmd, args) {
  if (cmd === "get_config") return structuredClone(await snapshot);
  if (cmd === "sel_act") return acts.push(args);
  if (cmd === "sel_resize") return resizes++;
  assert.equal(cmd, "sel_place");
}
const window = { __TAURI__: { core: { invoke }, event: { listen } } };
vm.runInNewContext(source("selbar"), { window, document, clearTimeout });

const S = { msgs: [], open: true };
S.conv = { msgs: S.msgs };
let opening, expands = 0, runs = 0, looks = 0, renders = 0;
const mocks = {
  $, S, mutable: {}, invoke, listen, msgsEl: element(), ask: { focus: noop, setSelectionRange: noop },
  expand() {
    expands++;
    return opening?.promise;
  },
  run: () => runs++, applyLook: () => looks++, renderTasks: () => renders++,
  chatTitle: (text) => text, saveMsg: async () => {}, rtRefresh: async () => {}, needsSetup: () => false,
};
const unused = `captureAsk sharingConvs stopSharing toggleShare newChat newTmpChat updateEmpty hv hvHide mood hidePeek
  peekBox appWin jslog orb PhysicalPosition toastErr collapse gliding press setDock settle toggle scrollEnd autosize
  toast showView focusAsk screenCheck showPeek initStage body stageCard syncHover`;
for (const name of unused.split(/\s+/)) mocks[name] = noop;
const context = vm.createContext({ document, setInterval: noop });
const deps = new vm.SyntheticModule(Object.keys(mocks), function () {
  for (const [key, value] of Object.entries(mocks)) this.setExport(key, value);
}, { context });
for (const name of ["Monitors", "Selection", "Startup"]) {
  const mod = new vm.SourceTextModule(source(`app/${name.toLowerCase()}`), { context });
  await mod.link(() => deps);
  await mod.evaluate();
  mod.namespace[`init${name}`]();
}

const active = { id: "a", name: "已保存" }; // 旧配置没有 on，也按启用处理
const disabled = { ...active, on: false };
const other = { id: "b", name: "仅其他 Agent", on: true };
function config(skills, assigned = ["a"]) {
  return {
    skills, agents: [{ id: "other", skills: ["b"] }, { id: "lead", skills: assigned }],
    sel: { order: [{ id: "explain", show: true }, { id: "sum", show: false }] },
  };
}
function change(cfg, event = "skills:changed") {
  snapshot = cfg;
  return emit(event);
}
const act = (act = "skill:a") => emit("sel:act", { act, text: "示例" });
const show = (text) => emit("sel:show", { text, x: 0, y: 0 });
const bar = $("selBar"), dd = $("selDd");
const more = () => bar.querySelector(".x-selmore");
const menu = () => dd.children.map((b) => b.dataset.a).filter(Boolean);

// 启动、设置、技能三份快照倒序到达，设置副作用不丢，旧选区不复活。
await show("旧选区");
await show("新选区");
const slow = deferred();
const old = change(slow.promise, "config");
await change(config([active, other]));
slow.resolve(config([disabled]));
initial.resolve(config([]));
await old;
await tick();
assert.equal(looks, 1);
assert.equal(renders, 1);
assert.equal(S.cfg.skills.length, 2);
bar.click({ target: more() });
assert.deepEqual(menu(), ["sum", "skill:a"]);
const button = dd.children.at(-1);
dd.click({ target: button });
assert.equal(acts[0].text, "新选区");
assert.equal(acts[0].act, "skill:a");
await act("skill:b");
assert.equal(runs, 0);
await act();
assert.match(S.msgs[0].content, /用技能「已保存」/);

// 菜单和主窗均已展开：刷新期间、停用后、晚到的旧按钮均不能再发。
opening = deferred();
const sending = act();
const delayed = deferred();
const stale = change(delayed.promise);
const before = expands;
dd.click({ target: button });
const pending = act();
assert.equal(expands, before);
await change(config([disabled, other]));
opening.resolve();
await Promise.all([sending, pending]);
delayed.resolve(config([active]));
await stale;
assert.deepEqual(menu(), ["sum"]);
assert.equal(more()["aria-expanded"], "true");
dd.click({ target: button });
assert.equal(acts.length, 1);
await act();
assert.equal(runs, 1);
assert.ok(resizes >= 2);
assert.equal(looks, 1);

for (const cfg of [config([]), config([active], []), { ...config([active]), agents: [] }]) {
  await change(config([{ ...active, name: "改名", on: true }]));
  assert.equal(dd.children.at(-1).textContent, "✦ 改名");
  await change(cfg);
  assert.deepEqual(menu(), ["sum"]);
  await act();
  assert.equal(runs, 1);
}
dd.click({ target: dd.children[0] });
assert.equal(acts.at(-1).act, "sum");
await act("ask");
assert.equal(mocks.ask.value, "「示例」 ");
await act("explain");
assert.equal(runs, 2);
assert.match(S.msgs.at(-1).content, /解释下面/);

// 读取失败不沿用旧授权，普通动作仍可用；下一次成功广播后可恢复。
await change(config([active]));
await change(Promise.reject(new Error("mock config error")));
assert.deepEqual(menu(), ["sum"]);
await act();
assert.equal(runs, 2);
await act("sum");
assert.equal(runs, 3);
const older = deferred();
const outdated = change(older.promise);
await change(config([active]), "config");
older.resolve(config([]));
await outdated;
assert.deepEqual(menu(), ["sum", "skill:a"]);
await act();
assert.equal(runs, 4);

// 没有普通下拉项时，增删唯一技能要同步增删「⋯」，不能留下空菜单。
const only = config([]);
only.sel.order.pop();
await change(only, "config");
await show("示例");
assert.ok(!more());
await change({ ...only, skills: [active] });
bar.click({ target: more() });
assert.deepEqual(menu(), ["skill:a"]);
await change(only);
assert.ok(!more() && dd.hidden && !dd.children.length);
console.log("Skill sync mock passed: late snapshots, open menu, lead assignment, dispatch and ordinary actions.");
