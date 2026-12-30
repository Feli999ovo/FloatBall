// 划词工具栏窗口（原型的 selBar / selDd / selHint）。
// Rust 认出在别的应用里选中了文字后发 sel:show；这里按设置排好按钮、量好大小，请 Rust 放到选区旁边。
const T = window.__TAURI__;
const invoke = T.core.invoke,
  listen = T.event.listen;
const $ = (id) => document.getElementById(id);
const SEL_ACT = {
  ask: "问问它",
  explain: "解释",
  tr: "翻译",
  sum: "总结",
  rew: "改写",
  copy: "复制",
  read: "朗读",
  search: "搜索",
  expand: "扩写",
  shrink: "缩写",
};
const SEL_MAX = 6;
const bar = $("selBar"),
  dd = $("selDd"),
  hint = $("selHint");
let sel = null,
  skills = [],
  text = "",
  hintT = 0,
  hinted = false;
const mk = (tag, cls, txt) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (txt != null) e.textContent = txt;
  return e;
};
const barActs = () =>
  sel.order
    .filter((o) => o.show)
    .slice(0, SEL_MAX)
    .map((o) => o.id);
const ddActs = () => {
  const b = barActs();
  return sel.order.map((o) => o.id).filter((id) => !b.includes(id));
};
function btn(id) {
  const b = mk("button", "", SEL_ACT[id]);
  b.type = "button";
  b.dataset.a = id;
  return b;
}
function render() {
  bar.innerHTML = "";
  const o = mk("button", "x-selorb");
  o.type = "button";
  o.dataset.a = "ask";
  o.title = "问问它";
  o.setAttribute("aria-label", "悬浮球 · 问问它");
  o.innerHTML = '<span aria-hidden="true"><i></i><i></i></span>';
  bar.appendChild(o);
  barActs().forEach((id) => bar.appendChild(btn(id)));
  if (ddActs().length || skills.length) {
    bar.appendChild(mk("span", "x-selsep"));
    const m = mk("button", "x-selmore", "⋯");
    m.type = "button";
    m.setAttribute("aria-label", "更多");
    m.setAttribute("aria-haspopup", "menu");
    m.setAttribute("aria-expanded", "false");
    bar.appendChild(m);
  }
  dd.innerHTML = "";
  dd.hidden = true;
}
// 毛玻璃：和对话卡片同一种（Rust 截下工具栏后面的桌面、模糊后传回来，垫在一层墨色下面）。拿不到就是不透明的底。
let bd = null;
const glassEls = () => [bar, dd, hint];
function glassOff() {
  bd = null;
  glassEls().forEach((e) => e.classList.remove("glassy"));
}
function glassPlace() {
  if (!bd) return;
  glassEls().forEach((e) => {
    if (e.hidden) return;
    // 用排版位置（不含出场动画的位移），动画结束后底图正好对齐
    const L = e.offsetLeft,
      T = e.offsetTop;
    e.style.setProperty("--bd", 'url("' + bd.url + '")');
    e.style.setProperty("--bd-size", bd.w + "px " + bd.h + "px");
    e.style.setProperty("--bd-pos", -L + "px " + -T + "px");
    e.classList.toggle("glassy", T + e.offsetHeight <= bd.h + 0.5); // 底图不够高（屏幕底部）就别垫，免得露出一截
  });
}
async function place(p) {
  glassOff();
  try {
    bd = await invoke("sel_place", { ...size(), x: p.x, y: p.y });
  } catch (_) {
    bd = null;
  }
  glassPlace();
}
function applyTint(c) {
  document.documentElement.style.setProperty(
    "--tint",
    String(+(0.58 * (1 - Math.min(40, (c && c.glass) || 0) / 100)).toFixed(3)),
  );
} // 同 app.js：原型墨层 0.58
const size = () => {
  const r = $("wrap").getBoundingClientRect();
  return { w: Math.ceil(r.width), h: Math.ceil(r.height) };
};
function ddToggle(open) {
  const m = bar.querySelector(".x-selmore");
  if (!m) return;
  dd.innerHTML = "";
  if (open) {
    ddActs().forEach((id) => {
      const b = btn(id);
      b.setAttribute("role", "menuitem");
      dd.appendChild(b);
    });
    // 原型：其余动作下面一条分隔线，再列主控会的技能（✦ 名字）
    if (skills.length && dd.children.length) dd.appendChild(document.createElement("hr"));
    skills.forEach((k) => {
      const b = mk("button", "", "✦ " + k.name);
      b.type = "button";
      b.setAttribute("role", "menuitem");
      b.dataset.a = "skill:" + k.id;
      dd.appendChild(b);
    });
  }
  dd.hidden = !open;
  m.setAttribute("aria-expanded", String(open));
  invoke("sel_resize", size());
  glassPlace();
}
// 预取配置，普通划词不必等 get_config。冷启动时只保留最后一次选区，交给最新请求显示。
let cfg = null,
  pendingShow = null,
  revision = 0,
  refreshing = false;
function leadSkills(c) {
  const assigned = c.agents?.find((g) => g.id === "lead")?.skills;
  return (c.skills || []).filter((k) => k.name && k.on !== false && assigned?.includes(k.id));
}
async function loadCfg() {
  const request = ++revision;
  refreshing = true;
  const c = await invoke("get_config").catch(() => null);
  if (request !== revision) return;
  refreshing = false;
  // 读取失败时普通入口仍用缓存，技能则等下次成功刷新再显示。
  if (c) cfg = c;
  skills = c ? leadSkills(c) : [];
  if (pendingShow) {
    const payload = pendingShow;
    pendingShow = null;
    if (cfg) show(payload);
  } else if (sel && hint.hidden) {
    // 已展开时原地更新菜单；只剩最后一个技能被删时，可能连「⋯」也不再需要。
    const open = !dd.hidden;
    const more = !!(ddActs().length || skills.length);
    if (more !== !!bar.querySelector(".x-selmore")) {
      render();
      invoke("sel_resize", size());
      glassPlace();
    } else if (open) ddToggle(true);
  }
}
listen("config", loadCfg);
listen("skills:changed", loadCfg);
loadCfg();
listen("sel:show", ({ payload }) => {
  if (cfg) return show(payload);
  pendingShow = payload;
  if (!refreshing) return loadCfg();
});
function show(payload) {
  sel = cfg.sel;
  applyTint(cfg);
  text = payload.text;
  document.body.classList.remove("hint");
  hint.hidden = true;
  clearTimeout(hintT);
  render();
  bar.style.animation = "none";
  void bar.offsetWidth;
  bar.style.animation = "";
  place(payload);
}
// macOS 还没给「辅助功能」权限：本次运行只提示一次，4 秒后自动收起
listen("sel:hint", ({ payload }) => {
  if (hinted) return;
  hinted = true;
  pendingShow = null;
  document.body.classList.add("hint");
  hint.hidden = false;
  dd.hidden = true;
  place(payload);
  hintT = setTimeout(() => invoke("sel_hide"), 4000);
});
$("selHintGo").addEventListener("click", () => {
  invoke("sel_open_privacy");
  invoke("sel_hide");
});
async function go(a, b) {
  if (a.startsWith("skill:") && (refreshing || !skills.some((k) => `skill:${k.id}` === a))) return;
  if (a === "copy") {
    try {
      await invoke("sel_copy", { text });
    } catch (_) {
      b.textContent = "复制失败";
      setTimeout(() => invoke("sel_hide"), 1000);
      return;
    }
    // 按钮原地显示「已复制」1 秒
    const w = b.offsetWidth;
    b.textContent = "已复制";
    b.classList.add("x-selok");
    b.style.minWidth = w + "px";
    setTimeout(() => invoke("sel_hide"), 1000);
    return;
  }
  if (a === "search") {
    invoke("open_url", {
      url: "https://www.bing.com/search?q=" + encodeURIComponent(text.replace(/\s+/g, " ").slice(0, 300)),
    });
    invoke("sel_hide");
    return;
  }
  invoke("sel_act", { act: a, text });
}
bar.addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (!b) return;
  if (b.classList.contains("x-selmore")) return ddToggle(dd.hidden);
  go(b.dataset.a, b);
});
dd.addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (b) go(b.dataset.a, b);
});
