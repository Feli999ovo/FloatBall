// node tools/check-selection-page.mjs：用合成节点和指针事件跑实际设置页，保存只记录快照，不启动划词或窗口。
import assert from "node:assert/strict";
import { getEventListeners } from "node:events";
import { readFileSync } from "node:fs";
import { initAgentForm } from "../src/settings/agent-form.js";
import { initAppearance } from "../src/settings/appearance.js";
import { initSelection, renderApps, renderOrd } from "../src/settings/selection.js";
import { initShortcuts } from "../src/settings/shortcuts.js";
import { $, initState, mutable } from "../src/settings/state.js";

class Element extends EventTarget {
  constructor(tag) {
    super();
    this.tag = tag;
  }
  children = [];
  dataset = {};
  classList = Object.assign(new Set(), { remove: Set.prototype.delete });
  style = { setProperty() {} };
  setAttribute(k, v) { this[k] = String(v); }
  getAttribute(k) { return this[k]; }
  set innerHTML(value) {
    assert.equal(value, "");
    this.children = [];
  }
  append(...nodes) { nodes.forEach((n) => this.appendChild(n)); }
  appendChild(n) { this.insertBefore(n, null); }
  insertBefore(n, next) {
    this.children = this.children.filter((child) => child !== n);
    this.children.splice(next ? this.children.indexOf(next) : this.children.length, 0, n);
    n.parentNode = this;
  }
  get nextSibling() {
    const list = this.parentNode.children;
    return list[list.indexOf(this) + 1];
  }
  get lastChild() { return this.children.at(-1); }
  getBoundingClientRect() { return { top: this.parentNode.children.indexOf(this) * 40, height: 40 }; }
  querySelector(selector) {
    const s = selector.replace(":not(:disabled)", "");
    if (s === "input") return this.children[2].children[0];
    return this.children.find((n) => !n.disabled &&
      (s === `[data-id="${n.dataset.id}"]` || s === `[data-d=${n.dataset.d}]` || s === `.${n.className}`));
  }
  focus() { document.activeElement = this; }
}
const nodes = new Map(), calls = [];
const events = new EventTarget();
globalThis.addEventListener = events.addEventListener.bind(events);
globalThis.removeEventListener = events.removeEventListener.bind(events);
Object.defineProperty(globalThis, "navigator", { value: { platform: "test" } });
globalThis.document = {
  addEventListener() {},
  createElement: (tag) => new Element(tag),
  getElementById(id) {
    if (!nodes.has(id)) nodes.set(id, new Element());
    return nodes.get(id);
  },
};
globalThis.window = {
  addEventListener() {},
  __TAURI__: {
    window: { getCurrentWindow: () => ({ onFocusChanged() {} }) },
    core: { invoke(cmd, args) {
      calls.push([cmd, structuredClone(args?.prefs?.sel)]);
      return new Promise(() => {}); // 停在保存边界，重载由下方显式模拟
    } },
  },
};
initState();
initAgentForm();
initAppearance();
initShortcuts();
initSelection();
$("usdCny").value = "7";
mutable.cfg = {};
const ids = "ask explain tr sum rew copy read search expand shrink".split(" ");
mutable.selCfg = { on: false, order: ids.map((id, i) => ({ id, show: i < 6 })), apps: ["W".repeat(128)] };
const list = $("selOrd");
const row = (id) => list.querySelector(`[data-id="${id}"]`);
const handle = (id) => row(id).querySelector(".x-selh");
const order = () => list.children.map((n) => n.dataset.id);
const emit = (target, type, data) => target.dispatchEvent(Object.assign(new Event(type, { cancelable: true }), data));
const start = (id, pointerId) => emit(handle(id), "pointerdown", { button: 0, pointerId });
const pointer = (type, pointerId, clientY) => emit(events, `pointer${type}`, { pointerId, clientY });
function settled(expected, saves) {
  assert.deepEqual(order(), expected);
  assert.deepEqual(mutable.selCfg.order.map((o) => o.id), expected);
  assert.equal(calls.length, saves);
  if (saves) assert.deepEqual(calls.at(-1), ["save_prefs", mutable.selCfg]);
  for (const type of ["pointermove", "pointerup", "pointercancel", "blur"]) {
    assert.equal(getEventListeners(events, type).length, 0);
  }
}
renderOrd();
const shrink = row("shrink");
start("shrink", 1);
assert.ok(shrink.classList.has("drag"));
start("tr", 2);
pointer("move", 2, 0);
pointer("up", 2);
pointer("cancel", 2);
assert.deepEqual(order(), ids);
pointer("move", 1, 0);
assert.equal(order()[0], "shrink");
assert.equal(mutable.selCfg.order[0].id, "ask");
pointer("cancel", 1);
pointer("up", 1);
assert.ok(!shrink.classList.has("drag"));
settled(ids, 0);

// 重画期间替换整个配置，迟来的事件不能把旧行插回或提交旧顺序。
start("ask", 3);
pointer("move", 3, 500);
mutable.selCfg = structuredClone(mutable.selCfg);
mutable.selCfg.order.reverse();
renderOrd();
pointer("move", 3, 0);
pointer("up", 3);
settled([...ids].reverse(), 0);
mutable.selCfg.order.reverse();
renderOrd();
start("ask", 4);
pointer("move", 4, 500);
emit(events, "blur");
settled(ids, 0);
start("ask", 4);
pointer("up", 4);
settled(ids, 0);
start("shrink", 5);
pointer("move", 5, 0);
pointer("up", 5);
pointer("up", 5);
settled(["shrink", ...ids.slice(0, -1)], 1);
assert.equal(document.activeElement, handle("shrink"));

// 未勾选的首行不占工具栏名额；第七个勾选项的提示跟着排序走。
const hint = (id) => row(id).children[1].children[0]?.textContent;
const read = row("read").querySelector("input");
read.checked = true;
emit(read, "change");
settled(["shrink", ...ids.slice(0, -1)], 2);
assert.equal(hint("read"), "放在「⋯」");
assert.equal(hint("copy"), undefined);
emit(handle("read"), "keydown", { key: "ArrowUp" });
settled("shrink ask explain tr sum rew read copy search expand".split(" "), 3);
assert.equal(document.activeElement, handle("read"));
assert.equal(hint("read"), undefined);
assert.equal(hint("copy"), "放在「⋯」");
emit(row("read").querySelector("[data-d=dn]"), "click");
settled(["shrink", ...ids.slice(0, -1)], 4);
assert.equal(document.activeElement.dataset.d, "dn");

renderApps();
const chip = $("selApps").children[0];
assert.equal(chip.textContent, "W".repeat(128));
assert.equal(chip.children[0]["aria-label"], `移除 ${chip.textContent}`);
const css = readFileSync(new URL("../src/settings.css", import.meta.url), "utf8");
const prototype = readFileSync(new URL("../design-reference/index.html", import.meta.url), "utf8");
function rule(source, selector) {
  const body = source.replace(/\s*\{/g, "{").split(`${selector}{`)[1]?.split("}")[0];
  return body?.replace(/\s/g, "").replace(/;$/, "");
}
for (const selector of [".x-selord li.drag", ".x-selord li.drag .x-selh", ".x-selord b small"]) {
  const expected = rule(prototype, selector);
  assert.ok(expected);
  assert.equal(rule(css, selector), expected, selector);
}
assert.match(css, /\.x-selchip\s*\{[^}]*max-width: 100%[^}]*height: auto[^}]*overflow-wrap: anywhere/);
assert.match(css, /\.x-selchip button\s*\{[^}]*flex: none/);
