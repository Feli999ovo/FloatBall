// node tools/check-handoff-prefs.mjs：只用内存控件和 mock，不启动应用、选择器或终端。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { initAgentForm } from "../src/settings/agent-form.js";
import { initHandoff, renderHandoffPrefs } from "../src/settings/handoff.js";
import { $, initState, mutable, toastT } from "../src/settings/state.js";

class Control {
  value = "";
  options = [];
  children = [];
  attrs = new Map();
  classList = { add() {}, remove() {} };
  addEventListener() {}
  getAttribute(key) { return this.attrs.get(key); }
  setAttribute(key, value) { this.attrs.set(key, String(value)); }
  focus() { document.activeElement = this; }
  replaceChildren(...items) { this.options = items; this.value = items[0]?.value || ""; }
  append(...items) { this.children.push(...items); }
  appendChild(item) { this.append(item); }
  set textContent(value) { this.text = value; this.children = []; }
  get textContent() { return this.text; }
}
const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const html = read("src/settings.html");
assert.match(html, /<input [^>]*id="hoDefDir"[^>]* readonly\b/);
const elements = new Map(Array.from(html.matchAll(/\bid="([^"]+)"/g), ([, id]) => [id, new Control()]));
globalThis.document = { getElementById: (id) => elements.get(id), createElement: () => new Control() };
globalThis.location = { pathname: "/settings.html" };
globalThis.window = { addEventListener() {} };
await import("./mock-tauri.js");
const { __mock: st, __TAURI__: { core } } = window;
const mock = core.invoke;
const calls = [];
let hold;
core.invoke = async (name, args) => {
  calls.push([name, args]);
  assert.ok(["handoff_scan", "save_handoff_prefs", "handoff_pick_default"].includes(name), name);
  if (hold && name === "save_handoff_prefs") {
    const wait = hold;
    hold = null;
    await wait;
  }
  return structuredClone(await mock(name, args));
};
initState();
initAgentForm();
initHandoff();
const refresh = () => {
  mutable.cfg = structuredClone(st.cfg);
  renderHandoffPrefs();
};
const tool = $("hoDefT"), term = $("hoDefTm"), cmd = $("hoDefCmd"), dir = $("hoDefDir"), pick = $("hoDefDirB");
const save = $("hoDefSave"), hint = $("hoDefHint");
const checked = (el) => el.getAttribute("aria-checked");
refresh();
await new Promise(setImmediate);
assert.deepEqual([checked(save), checked(hint), dir.value], ["true", "true", ""]);
assert.match($("hoScanR").textContent, /未找到/);
assert.equal(st.cfg.handoff, undefined);

// 旧配置、真实扫描的顺序和失效项；刷新不会自动改写偏好。
const h = { tool: "codex", term: "wt", dirs: ["A", "B", "C", "D", "E"], save: false, custom: "旧值" };
st.cfg.handoff = h;
st.hoScan = {
  tools: [{ id: "codex", name: "Codex", direct: true }, { id: "claude", name: "Claude Code", direct: false }],
  terms: [{ id: "wt", name: "Windows Terminal" }, { id: "pwsh", name: "PowerShell 7" }],
};
refresh();
await $("hoReScan").onclick();
assert.deepEqual(tool.options.map((o) => o.value), ["codex", "claude", "custom"]);
assert.deepEqual([tool.value, term.value, dir.value, checked(save), checked(hint)], ["codex", "wt", "A", "false", "true"]);
assert.deepEqual(st.calls, ["handoff_scan", "handoff_scan"]);
const firstOption = term.options[0];
cmd.focus();
cmd.value = "草稿";
h.hint = false;
refresh();
assert.equal(cmd.value, "草稿");
assert.equal(checked(hint), "false");

// 失焦保存与点击相邻；处理中后台更新无关字段。只回滚失败字段，不重试或抢焦点。
const gate = Promise.withResolvers();
hold = gate.promise;
cmd.onchange();
term.focus();
cmd.onblur();
term.value = "pwsh";
const changed = term.onchange();
await new Promise(setImmediate);
h.hint = true;
refresh();
assert.equal(term.options[0], firstOption);
assert.equal(term.value, "pwsh");
assert.equal(checked(hint), "true");
gate.reject(new Error("保存失败"));
await changed;
assert.deepEqual(calls.slice(-2).map(([, args]) => args), [{ custom: "草稿" }, { term: "pwsh" }]);
assert.equal(document.activeElement, term);
assert.match($("toast").textContent, /保存失败/);
assert.deepEqual([cmd.value, h.custom, h.term], ["旧值", "旧值", "pwsh"]);
cmd.value = "已编辑";
cmd.onchange();
await hint.onclick();
tool.value = "claude";
await tool.onchange();
await save.onclick();
assert.deepEqual([h.tool, h.custom, h.hint, h.save, h.term], ["claude", "已编辑", false, true, "pwsh"]);
st.hoPrefsFail = "模拟保存失败";
tool.value = "codex";
tool.onchange();
await save.onclick();
assert.deepEqual([tool.value, checked(save)], ["claude", "true"]);
delete st.hoPrefsFail;

// 系统选择器只在原生侧接收路径；取消、失败、重复点击都不改变历史。
await mock("save_handoff_prefs", { custom: h.custom, hint: false, dirs: ["伪造"], dir: "伪造" });
assert.equal(h.dirs[0], "A");
await pick.onclick();
st.hoPickFail = "选择失败";
await pick.onclick();
assert.match($("toast").textContent, /选择失败/);
delete st.hoPickFail;
st.hoPick = "C";
st.hoPrefsFail = "目录保存失败";
await pick.onclick();
assert.deepEqual([dir.value, ...h.dirs], ["A", "A", "B", "C", "D", "E"]);
delete st.hoPrefsFail;
const before = calls.length;
await Promise.all([pick.onclick(), pick.onclick()]);
assert.deepEqual(calls.slice(before), [["handoff_pick_default", undefined]]);
assert.deepEqual(h.dirs, ["C", "A", "B", "D", "E"]);
st.hoPick = "新项目";
await pick.onclick();
assert.deepEqual(h.dirs, ["新项目", "C", "A", "B", "D"]);
assert.equal(dir.value, h.dirs[0]);
assert.deepEqual(mutable.cfg.handoff, h);

st.hoScanFail = "扫描失败";
await $("hoReScan").onclick();
assert.equal($("hoTools").children.length, 0);
assert.ok(term.disabled && tool.options[0].disabled);
assert.equal(h.tool, "claude");
delete st.hoScanFail;
await $("hoReScan").onclick();
assert.equal($("hoTools").children.length, 2);
assert.equal(term.value, "pwsh");
assert.ok(!term.disabled);
tool.value = "custom";
await tool.onchange();
assert.equal(document.activeElement, cmd);
assert.equal(h.tool, "custom");
assert.equal(h.custom, "已编辑");
await Promise.all([hint.onclick(), hint.onclick()]);
assert.equal(h.hint, false);
assert.equal(checked(hint), "false");
assert.ok(!calls.some(([name]) => name === "handoff_go"));
assert.ok(!st.calls.includes("handoff_go"));
// 只核对既有交接表单的读取契约，不调用交接，也不生成说明。
const form = read("src/app/handoff.js");
for (const expr of ["hoSetTool(h.tool)", "hoSetTm(h.term)", "(h.dirs || [])[0]", "h.save !== false"]) {
  assert.ok(form.includes(expr), expr);
}
clearTimeout(toastT);
console.log("交接偏好合成回归通过");
