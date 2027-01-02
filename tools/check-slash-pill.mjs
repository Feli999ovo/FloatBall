// node tools/check-slash-pill.mjs：不启动浏览器，加载真实的 state.js / slash.js，检查 / 菜单与药丸的关键行为。
import assert from "node:assert/strict";
import { initState, mutable, S, ask } from "../src/app/state.js";
import {
  availableSkill,
  availableSkills,
  clearPickedSkill,
  initSlash,
  pickedSkill,
  placeSlash,
  slashOpen,
  syncSlash,
} from "../src/app/slash.js";

class Event {
  constructor(type, init = {}) {
    this.type = type;
    this.key = init.key || "";
    this.isComposing = !!init.isComposing;
    this.bubbles = !!init.bubbles;
    this.cancelable = !!init.cancelable;
    this.defaultPrevented = false;
    this.propagationStopped = false;
  }
  preventDefault() {
    this.defaultPrevented = true;
  }
  stopPropagation() {
    this.propagationStopped = true;
  }
  stopImmediatePropagation() {
    this.propagationStopped = true;
  }
}

class El {
  constructor(tag) {
    this.tagName = String(tag).toUpperCase();
    this.children = [];
    this.parentNode = null;
    this.style = {};
    this.dataset = {};
    this.attrs = {};
    this.listeners = {};
    this.hidden = false;
    this.className = "";
    this.classes = new Set();
    this.classList = {
      contains: (name) => this.classes.has(name),
      add: (...names) => names.forEach((name) => this.classes.add(name)),
      remove: (...names) => names.forEach((name) => this.classes.delete(name)),
    };
    this.id = "";
    this._text = "";
    this.selectionStart = 0;
    this.selectionEnd = 0;
    this.value = "";
    this.scrollHeight = 20;
    this.offsetWidth = 280;
    this.scrollTop = 0;
  }
  get isConnected() {
    let n = this;
    while (n.parentNode) n = n.parentNode;
    return n === document.body || n === document.head;
  }
  set textContent(v) {
    this._text = String(v);
    this.children = [];
  }
  get textContent() {
    return this._text + this.children.map((c) => c.textContent).join("");
  }
  append(...nodes) {
    for (const n of nodes) {
      n.parentNode = this;
      this.children.push(n);
    }
  }
  appendChild(n) {
    this.append(n);
    return n;
  }
  insertBefore(n, ref) {
    n.parentNode = this;
    const i = this.children.indexOf(ref);
    if (i < 0) this.children.push(n);
    else this.children.splice(i, 0, n);
    return n;
  }
  replaceChildren(...nodes) {
    this.children = [];
    this.append(...nodes);
  }
  remove() {
    if (!this.parentNode) return;
    this.parentNode.children = this.parentNode.children.filter((c) => c !== this);
    this.parentNode = null;
  }
  contains(n) {
    return n === this || this.children.some((c) => c.contains(n));
  }
  setAttribute(k, v) {
    this.attrs[k] = String(v);
    if (k === "id") this.id = String(v);
  }
  getAttribute(k) {
    return Object.hasOwn(this.attrs, k) ? this.attrs[k] : null;
  }
  removeAttribute(k) {
    delete this.attrs[k];
  }
  addEventListener(type, fn) {
    (this.listeners[type] ??= []).push(fn);
  }
  dispatchEvent(e) {
    e.target = this;
    for (const fn of this.listeners[e.type] || []) fn(e);
    return !e.defaultPrevented;
  }
  focus() {
    document.activeElement = this;
  }
  blur() {
    if (document.activeElement === this) document.activeElement = null;
  }
  setSelectionRange(a, b) {
    this.selectionStart = a;
    this.selectionEnd = b;
  }
  scrollIntoView() {}
  getBoundingClientRect() {
    return { left: 20, top: 30, right: 120, bottom: 50, width: 100, height: 20 };
  }
  querySelector(sel) {
    if (sel.startsWith("#")) {
      const id = sel.slice(1);
      const hit = walk(this).find((e) => e.id === id);
      return hit || null;
    }
    if (sel === "button") return walk(this).find((e) => e.tagName === "BUTTON") || null;
    return null;
  }
}

function walk(el, out = []) {
  for (const c of el.children) {
    out.push(c);
    walk(c, out);
  }
  return out;
}

const registry = new Map();
function make(tag, id) {
  const el = new El(tag);
  if (id) {
    el.id = id;
    registry.set(id, el);
  }
  return el;
}
const head = make("head");
const body = make("body");
const capsule = make("form", "capsule");
const attach = make("div", "attach");
const msgs = make("div", "msgs");
const title = make("div", "title");
const orb = make("div", "orb");
const askEl = make("textarea", "ask");
capsule.append(attach, askEl);
body.append(capsule, msgs, title);
head.appendChild(make("style"));

const document = {
  head,
  body,
  activeElement: null,
  createElement: (tag) => new El(tag),
  createElementNS: (_ns, tag) => new El(tag),
  getElementById: (id) => registry.get(id) || walk(body).find((e) => e.id === id) || walk(head).find((e) => e.id === id) || null,
  querySelector: (sel) => {
    if (sel.startsWith("#")) return registry.get(sel.slice(1)) || null;
    return null;
  },
  addEventListener() {},
};
class MutationObserver {
  observe() {}
}
const window = {
  __TAURI__: {
    core: { invoke: async () => null, Channel: class {} },
    event: { listen: () => {} },
    window: { getCurrentWindow: () => ({}) },
    dpi: {},
  },
  addEventListener() {},
};
globalThis.window = window;
globalThis.document = document;
globalThis.MutationObserver = MutationObserver;
globalThis.Event = Event;
globalThis.innerWidth = 364;
globalThis.innerHeight = 377;

initState();
let fitCalls = 0;
mutable.fitNow = () => {
  fitCalls++;
};
initSlash();
assert.equal(ask, askEl);
const css = document.getElementById("fbSlashStyles").textContent;
assert.ok(!css.includes("@container (width < 210px)"), "默认胶囊不再套用 88px 窄容器上限");
assert.ok(!/\.fb-skpill\{[^}]*max-width:88px/.test(css), "药丸不再被固定 88px 截半名");
assert.ok(/\.fb-skpill\{[^}]*flex:0 1 auto/.test(css), "药丸可随窄容器收缩而不撑出胶囊");
assert.ok(/\.fb-skpill\{[^}]*max-width:132px/.test(css), "药丸保留长名省略上限");
assert.ok(css.includes(".fb-skpill-name{min-width:0;overflow:hidden;text-overflow:ellipsis}"), "药丸名字单行省略");
assert.ok(css.includes(".fb-skpill-x::after{content:\"\";position:absolute;inset:-11px}"), "移除按钮保留 44px 命中区");
assert.ok(css.includes("#ask.fb-has-pill{min-width:16px}"), "有药丸时给输入框保留最小宽度");
assert.ok(css.includes("#ask.fb-has-pill:placeholder-shown{height:20px;max-height:20px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}"), "有药丸且空输入时占位提示单行裁切");
assert.ok(css.includes("#ask.fb-has-pill:placeholder-shown{") && !css.includes("#ask{white-space:nowrap"), "不改有文字输入的换行");
assert.equal(ask.classList.contains("fb-has-pill"), false, "初始没有药丸时不加输入框窄样式");

const cfg = {
  agents: [{ id: "lead", skills: ["s1", "s2", "s4"] }, { id: "research", skills: ["s3"] }],
  skills: [
    { id: "s1", name: "周报写法", when: "写周报时", on: true, icon: "write" },
    { id: "s2", name: "停用技能", when: "停用", on: false, icon: "doc" },
    { id: "s3", name: "仅研究员", when: "研究员用", on: true, icon: "pdf" },
    { id: "s4", name: "代码审查", when: "审查代码时", on: true, icon: "code" },
  ],
};
S.cfg = cfg;
S.open = true;
const convA = { id: 1 };
const convB = { id: 2 };
S.conv = convA;
syncSlash();
assert.deepEqual(
  availableSkills().map((s) => s.name),
  ["周报写法", "代码审查"],
  "只列已启用且主控有权用的技能",
);
assert.equal(availableSkill("s1")?.name, "周报写法");
assert.equal(availableSkill("s2"), null, "停用技能不通过发送校验");
assert.equal(availableSkill("s3"), null, "未分配给主控的技能不通过发送校验");
assert.equal(availableSkill("unknown"), null);

ask.focus();
ask.classList.add("sending");
S.sending = true;
ask.value = "/";
ask.dispatchEvent(new Event("input", { bubbles: true }));
const menu = document.getElementById("slash");
assert.equal(menu.hidden, false, "发送动画或截图请求期间仍能立即打开候选菜单");
ask.classList.remove("sending");
S.sending = false;
assert.equal(slashOpen(), true);
const menuRect = placeSlash();
assert.ok(menuRect && menuRect.bottom > menuRect.top, "菜单定位返回命中区上下边");
assert.ok(fitCalls > 0, "菜单展开后通知窗口重算命中区");
assert.equal(menu.children.length, 3);
const labels = () => menu.children.slice(1).map((b) => b.children[1].children[0].textContent);
assert.deepEqual(labels(), ["周报写法", "代码审查"]);
assert.equal(menu.children[1].getAttribute("aria-selected"), "true");
assert.ok(menu.children[1].children[0].children[0].tagName === "SVG", "菜单图标是单线 SVG");

const key = (k, extra = {}) => {
  const e = new Event("keydown", { key: k, cancelable: true, ...extra });
  ask.dispatchEvent(e);
  return e;
};
let e = key("ArrowDown");
assert.equal(e.defaultPrevented, true);
assert.equal(menu.children[1].getAttribute("aria-selected"), "false");
assert.equal(menu.children[2].getAttribute("aria-selected"), "true");
e = key("Enter");
assert.equal(e.defaultPrevented, true);
assert.equal(menu.hidden, true);
assert.equal(ask.value, "");
const pill = document.getElementById("skillPill");
assert.ok(pill && pill.isConnected, "选中后药丸放进胶囊");
assert.equal(pill.children[0].textContent, "✦ 代码审查");
assert.equal(ask.getAttribute("aria-label"), "输入问题（用技能：代码审查）");
assert.equal(ask.classList.contains("fb-has-pill"), true, "有药丸时输入框加上窄样式类");

pill.children[1].dispatchEvent(new Event("click", { cancelable: true }));
assert.equal(pill.isConnected, false, "点 × 移除药丸");
assert.equal(ask.getAttribute("aria-label"), "输入问题");
assert.equal(ask.classList.contains("fb-has-pill"), false, "移除药丸后去掉输入框窄样式类");

ask.value = "/";
ask.dispatchEvent(new Event("input", { bubbles: true }));
e = key("ArrowDown", { isComposing: true });
assert.equal(e.defaultPrevented, false);
e = key("Escape", { isComposing: true });
assert.equal(e.defaultPrevented, false);
assert.equal(menu.hidden, false, "输入法组字期间不抢方向键和 Esc");
e = key("Escape");
assert.equal(e.defaultPrevented, true);
assert.equal(menu.hidden, true, "Esc 只关候选菜单");
assert.equal(slashOpen(), false);
assert.equal(placeSlash(), null);
assert.equal(ask.value, "/", "Esc 不改输入文字");

ask.value = "/";
ask.dispatchEvent(new Event("input", { bubbles: true }));
e = key("Enter");
assert.equal(e.defaultPrevented, true);
assert.equal(pill.isConnected, true);
assert.equal(pill.children[0].textContent, "✦ 周报写法");
ask.selectionStart = 0;
ask.selectionEnd = 0;
e = key("Backspace");
assert.equal(e.defaultPrevented, true);
assert.equal(pill.isConnected, false, "开头退格移除药丸");

// 按会话保存：切到新会话不显示旧药丸，切回来恢复。
ask.value = "/";
ask.dispatchEvent(new Event("input", { bubbles: true }));
key("Enter");
assert.equal(pill.children[0].textContent, "✦ 周报写法");
S.conv = convB;
syncSlash();
assert.equal(pill.isConnected, false, "新会话不继承药丸");
ask.value = "/";
ask.dispatchEvent(new Event("input", { bubbles: true }));
key("ArrowDown");
key("Enter");
assert.equal(pill.children[0].textContent, "✦ 代码审查");
S.conv = convA;
syncSlash();
assert.equal(pill.isConnected, true);
assert.equal(pill.children[0].textContent, "✦ 周报写法", "切回原会话恢复该会话的药丸");

// 停用/改分配：监听刷新后药丸和菜单都按最新配置重算。
S.conv = convB;
S.cfg = {
  ...cfg,
  skills: cfg.skills.map((s) => (s.id === "s4" ? { ...s, on: false } : s)),
};
syncSlash();
assert.equal(pill.isConnected, false, "技能被停用后清除药丸");
assert.equal(pickedSkill(convB), null);
ask.value = "/";
ask.dispatchEvent(new Event("input", { bubbles: true }));
assert.deepEqual(labels(), ["周报写法"], "停用技能从菜单消失");
assert.equal(pickedSkill(convA)?.name, "周报写法");
clearPickedSkill(convA);
assert.equal(pickedSkill(convA), null);

// 未知/emoji 图标使用单线 SVG 回退，不回显任意字符或彩色 emoji。
ask.focus();
for (const icon of ["🔥", "toString", "<b>X</b>"]) {
  S.cfg = {
    ...cfg,
    agents: [{ ...cfg.agents[0], skills: [...cfg.agents[0].skills, "s5"] }, cfg.agents[1]],
    skills: [...cfg.skills, { id: "s5", name: "未知图标", when: "测试", on: true, icon }],
  };
  syncSlash();
  ask.value = "/未知";
  ask.dispatchEvent(new Event("input", { bubbles: true }));
  assert.equal(menu.hidden, false);
  const ic = menu.children[1].children[0];
  assert.equal(ic.children.length, 1);
  assert.equal(ic.children[0].tagName, "SVG", `未知图标 ${icon} 使用单线 SVG 回退`);
  assert.equal(ic.children[0].getAttribute("fill"), "none");
  assert.equal(ic.children[0].getAttribute("stroke"), "currentColor");
  assert.ok(ic.children[0].children.length > 0, "回退图标有单线路径");
  assert.equal(ic.textContent.includes(icon), false, "不回显原始图标字符");
}
console.log("slash pill checks passed");
