// node tools/check-voice-status.mjs：只跑语音设置的渲染和事件，模拟 DOM 和保存，不加载应用或语音接口。
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

const controls = new Map();
function $(id) {
  if (!controls.has(id)) {
    controls.set(id, {
      addEventListener(type, handler) { this[type] = handler; },
      setAttribute(name, value) { this[name] = value; },
      set innerHTML(value) { assert.equal(value, ""); this.options = []; },
      appendChild(option) { this.options.push(option); },
    });
  }
  return controls.get(id);
}
const missingKey = { id: 1, model: "甲", has_key: false };
const keyed = { id: 2, name: "乙", has_key: true };
const keyless = { id: 3, name: "丙", no_key: true, has_key: false };
const cfg = { platform: "windows", models: [], default_model: 0 };
const mutable = { cfg };
const saved = [];
const source = readFileSync(new URL("../src/settings/voice.js", import.meta.url), "utf8");
const { initVoice, renderVoice } = runInNewContext(
  source.replace(/^import .*;$/gm, "").replace(/^export /gm, "") + "\n({ initVoice, renderVoice })",
  {
    $, mutable, document: { querySelector: $ },
    mk: (_, __, textContent) => ({ textContent }),
    radio: (id, value) => { $(id).value = value; },
    savePrefs: () => saved.push({ ...mutable.vcCfg }),
  },
);
initVoice();
const voice = { engine: "system", model: 0, stt: "whisper-1", lang: "auto", after: "send" };
mutable.vcCfg = voice;
const select = $("vcModel");
const note = $("vcSvcNote");
const privacy = $("vcSysNote");
function engine(v) {
  $("vcEng").click({ target: { closest: () => ({ dataset: { v } }) } });
  assert.equal(saved.at(-1).engine, v);
  assert.equal(note.hidden, v === "system");
  assert.equal($(".x-vcsvc").hidden, note.hidden);
}
function choose(id) {
  select.value = String(id);
  select.change({ target: select });
  assert.equal(saved.at(-1).model, id);
  assert.equal(select.value, String(id));
}

renderVoice();
assert.equal(note.hidden, true);
assert.match(privacy.textContent, /联机语音识别.*微软云端/);
engine("provider");
assert.match(privacy.textContent, /录音会发给.*模型服务商/);
assert.equal(select.disabled, true);
assert.match(note.textContent, /「模型」.*添加/);

cfg.models = [missingKey, keyed, keyless];
cfg.default_model = 2;
renderVoice();
assert.equal(select.disabled, false);
assert.equal(select.value, "0");
assert.match(select.options[0].textContent, /默认模型.*乙/);
assert.match(note.textContent, /默认模型.*API Key.*DeepSeek/);
// 保存桩不触发 reload：改选后提示必须立即更新。
choose(1);
assert.match(note.textContent, /还没填 API Key.*「模型」/);
cfg.models[0] = { ...missingKey, has_key: true };
renderVoice();
assert.match(note.textContent, /接口地址和 API Key/);
cfg.models[0] = missingKey;
choose(3);
assert.match(note.textContent, /无需 API Key/);
assert.doesNotMatch(note.textContent, /还没填|补上/);
choose(2);
assert.match(note.textContent, /接口地址和 API Key/);
cfg.default_model = 99;
renderVoice();
assert.equal(select.value, "2");
assert.match(note.textContent, /接口地址和 API Key/);
choose(0);
assert.match(select.options[0].textContent, /默认模型.*甲/);
assert.match(note.textContent, /默认模型.*还没填 API Key/);
cfg.default_model = 3;
renderVoice();
assert.match(note.textContent, /默认模型.*无需 API Key/);

// 删除时 Rust 写入失效标记。默认变化、模型编号复用和重绘都不得代用户重新选择。
const count = saved.length;
voice.model = 0xffffffff;
for (const models of [[], [keyed], [missingKey, keyless]]) {
  cfg.models = models;
  cfg.default_model = models.at(-1)?.id ?? 0;
  renderVoice();
  assert.equal(select.value, "");
  assert.equal(select.options.find((o) => o.value === "").disabled, true);
  assert.match(note.textContent, /失效.*重新选择/);
  select.change({ target: select });
  assert.equal(voice.model, 0xffffffff);
  assert.equal(saved.length, count);
}
voice.model = 42;
renderVoice();
assert.match(note.textContent, /失效.*重新选择/);
cfg.platform = "macos";
engine("system");
assert.match(privacy.textContent, /本机.*不离开.*授权/);
engine("provider");
assert.equal(saved.at(-1).model, 42);
assert.match(note.textContent, /失效.*重新选择/);
choose(0);
assert.match(note.textContent, /默认模型.*无需 API Key/);
assert.equal(select.options.length, cfg.models.length + 1);
assert.equal(controls.has("vcWake"), false);
console.log("语音设置：模型选择、配置提示、失效重选和隐私提示通过");
