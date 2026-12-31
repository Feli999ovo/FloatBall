// node tools/check-skill-atomic.mjs：只在内存中重放保存逻辑，不加载窗口或用户配置。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const source = read("src/skills-main.js");
const window = {};
const pending = [];
runInNewContext(read("tools/mock-tauri.js"), {
  window,
  location: { pathname: "" },
  btoa,
  setTimeout: (fn) => pending.push(fn),
});
const st = window.__mock;
const { invoke } = window.__TAURI__.core;
st.cfg.agents = [{ id: "lead" }, { id: "research" }];
const owners = (id) => st.cfg.agents.filter((a) => a.skills?.includes(id)).map((a) => a.id);
const events = [];
window.__emit = (name) => events.push(name);
function changedOnce() {
  assert.equal(pending.length, 1);
  pending.shift()();
  assert.deepEqual(events.splice(0), ["skills:changed"]);
}

// 只取实际的序列化和提交函数；错误时保留原草稿。
const ctx = {
  invoke,
  agents: () => st.cfg.agents,
  skOf: (id) => ctx.fresh ?? st.cfg.skills.find((s) => s.id === id),
  reload() {},
  toast() {},
  lbRender() {},
  err: (e) => (ctx.error = String(e)),
};
const toSaved = source.match(/^const toSaved = [\s\S]*?^\}\);/m)[0];
const save = source.match(/^async function lbSave\(\) \{[\s\S]*?^\}/m)[0];
runInNewContext(`${toSaved}\nlet saving = false;\n${save}`, ctx);
const draft = { name: "校对", how: "核对出处", desc: "", tools: [], files: [] };
ctx.fresh = { _new: true, id: "_new", on: true, src: "mine" };
ctx.lbSel = ctx.fresh.id;
for (const agents of [[], ["deleted"]]) {
  const before = structuredClone(st.cfg);
  const edit = { ...draft, agents };
  ctx.lbEd = edit;
  ctx.error = null;
  await ctx.lbSave();
  assert.match(ctx.error, /至少留一个 Agent/);
  assert.equal(ctx.lbEd, edit);
  assert.deepEqual(structuredClone(st.cfg), before);
  assert.equal(pending.length, 0);
  assert.deepEqual(Array.from(st.calls.splice(0)), ["save_skill"]);
}
ctx.lbEd = { ...draft, agents: ["research"] };
await ctx.lbSave();
const id = ctx.lbSel;
assert.deepEqual(Array.from(st.calls.splice(0)), ["save_skill"]);
assert.deepEqual(owners(id), ["research"]);
changedOnce();

// 编辑时分配失败同样不能提前保存技能内容。
const beforeEdit = structuredClone(st.cfg);
ctx.error = null;
ctx.lbEd = { ...draft, name: "不能保存", agents: [] };
await ctx.lbSave();
assert.match(ctx.error, /至少留一个 Agent/);
assert.deepEqual(structuredClone(st.cfg), beforeEdit);
assert.equal(pending.length, 0);

// 旧调用：开关不重置名单，新建默认全部；编辑可恢复全部，说明书仍可单独收窄。
await invoke("save_skill", { skill: { ...st.cfg.skills[0], on: false } });
assert.deepEqual(owners(id), ["research"]);
changedOnce();
const other = await invoke("save_skill", { skill: { id: "", name: "摘录", steps: "摘录原文" } });
assert.deepEqual(owners(other), ["lead", "research"]);
changedOnce();
ctx.lbEd = { ...draft, agents: null };
await ctx.lbSave();
assert.deepEqual(owners(id), ["lead", "research"]);
changedOnce();
await invoke("set_skill_agents", { id, agents: ["lead"] });
assert.deepEqual(owners(id), ["lead"]);
assert.deepEqual(owners(other), ["lead", "research"]);
changedOnce();

// 离线检查 Rust 事务边界和声明参数顺序；check-ipc.mjs 本身只核对命令名。
const command = read("src-tauri/src/commands/config.rs").match(/^pub fn save_skill\([\s\S]*?^\}/m)[0];
assert.match(command, /skill: config::Skill,\s*agents: Option<Vec<String>>/);
let pos = -1;
for (const step of [
  "next = cfg.clone()",
  "next.save_skill(skill)?",
  "if let Some(agents) = agents",
  "next.set_skill_agents(&id, &agents)?",
  "next.save(&state.cfg_dir)?",
  "*cfg = next",
  'app.emit("skills:changed"',
]) {
  const at = command.indexOf(step);
  assert.ok(at > pos, `save_skill 缺少或乱序：${step}`);
  pos = at;
}
assert.equal(command.match(/\.save\(/g).length, 1);
assert.equal(command.match(/app\.emit\("skills:changed"/g).length, 1);
const declaration = read("src/ipc.d.ts").match(/saveSkill: .*/)[0];
assert.ok(declaration.includes("(skill: Skill_Deserialize, agents: string[] | null, options?: InvokeOptions)"));
assert.ok(declaration.includes('__TAURI_INVOKE<string>("save_skill", { skill, agents }, options)'));
console.log("技能保存与分配：单次提交、失败不生效、旧调用与声明检查通过。");
