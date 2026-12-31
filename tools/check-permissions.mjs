// node tools/check-permissions.mjs：只给 renderPerm 注入合成配置和页面节点，不启动窗口或调用系统选择器。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { initAppearance } from "../src/settings/appearance.js";
import { renderPerm } from "../src/settings/permissions.js";
import { initState, mutable } from "../src/settings/state.js";

const html = readFileSync(new URL("../src/settings.html", import.meta.url), "utf8");
const rules = html.match(/<ul [^>]*id="permRules"[^>]*>(.*?)<\/ul>/s)[1];
const rows = [...rules.matchAll(/<li>(.*?)<\/li>/gs)].map(([, row]) =>
  [...row.matchAll(/<(b|span|em)([^>]*)>(.*?)<\/\1>/gs)].map(([, tag, attrs, content]) => ({
    tag,
    dataset: { mode: attrs.match(/data-mode="([^"]+)"/)?.[1] },
    hidden: attrs.includes("hidden"),
    text: content.replace(/<\/?small>/g, ""),
  })),
);
const group = html.match(/<div [^>]*id="permMode"[^>]*>(.*?)<\/div>/s)[1];
const radios = [...group.matchAll(/<button [^>]*role="radio"[^>]*data-v="([^"]+)"/g)].map(([, v]) => ({
  dataset: { v },
  setAttribute(key, value) {
    this[key] = String(value);
  },
}));
assert.deepEqual(radios.map((b) => b.dataset.v), ["read_only", "ask", "auto"]);
const nodes = {
  permRules: { querySelectorAll: (s) => (s === "[data-mode]" ? rows.flat().filter((p) => p.dataset.mode) : []) },
  permMode: { querySelectorAll: () => radios },
};
function node() {
  return { dataset: {}, style: { setProperty() {} }, setAttribute() {}, appendChild() {}, addEventListener() {} };
}
globalThis.window = {
  __TAURI__: {
    core: { invoke: () => assert.fail("展示权限说明不能调用后端") },
    window: { getCurrentWindow: () => ({ onFocusChanged: async () => () => {} }) },
  },
  addEventListener() {},
};
globalThis.document = { createElement: node, getElementById: (id) => (nodes[id] ??= node()) };
initState();
initAppearance();

function show(mode, folder = null) {
  mutable.cfg = Object.freeze({ permission_mode: mode, auto_write_dir: folder, pause_away: false });
  renderPerm();
  assert.deepEqual(radios.filter((b) => b["aria-checked"] === "true").map((b) => b.dataset.v), [mode]);
  assert.equal(nodes.permFolder.hidden, mode !== "auto");
  assert.equal(nodes.permClear.hidden, !folder);
  const visible = rows.map((r) => r.filter((p) => !p.hidden));
  assert.deepEqual(visible.map(([title]) => title.text), ["只读", "写入与联网", "高风险"]);
  for (const row of visible) assert.deepEqual(row.map((p) => p.tag), ["b", "span", "em"]);
  const labels = visible.map((r) => r[2].text);
  assert.deepEqual(labels, [
    "范围外询问",
    { ask: "按范围询问", read_only: "仅可查阅", auto: "范围外询问" }[mode],
    mode === "read_only" ? "每次询问" : "通常每次问",
  ]);
  const descriptions = visible.map((r) => r[1].text);
  assert.match(descriptions[0], /搜索.*文件/);
  assert.match(
    descriptions[2],
    mode === "read_only" ? /敏感读取.*可能外发.*不能删除文件或发邮件/ : /删除文件.*发邮件.*敏感路径.*外发风险.*必问/,
  );
  return descriptions[1];
}
assert.equal(show("ask"), "改本地文件、打开网页");
assert.match(show("read_only"), /不改文件.*不写记忆.*不打开外部应用.*不调用 MCP/);
assert.match(show("auto"), /仅自动写入所选文件夹.*可撤回的普通写入.*打开网页和 MCP 照常审批/);
assert.match(nodes.permFolderPath.textContent, /未选择.*仍会询问/);
show("auto", "模拟项目");
assert.equal(nodes.permFolderPath.textContent, "可写范围：模拟项目");
assert.equal(show("ask", "模拟项目"), "改本地文件、打开网页");
