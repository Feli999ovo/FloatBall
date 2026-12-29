// 技能库窗口：照搬原型的 openLib / lbList / lbDoc / lbFoot / lbEdit / lbSave / lbNew / lbImport / lbTry。
// 数据是真的：技能存在配置里（Rust：save_skill / delete_skill / set_skill_agents / skill_file_put），
// 「谁能用」就是各个 Agent 的「会的技能」，附带文件复制一份放进数据目录，Agent 用 read_skill 读。
const T = window.__TAURI__;
const { invoke } = T.core;
const win = T.window.getCurrentWindow();
const $ = (id) => document.getElementById(id);
const jslog = (m) => invoke("js_log", { msg: "[技能库] " + String(m) }).catch(() => {});
window.addEventListener("error", (e) => jslog(e.message + " @" + e.lineno));

let cfg = null;
let toastT = 0;
function toast(t) {
  const el = $("toast");
  el.textContent = t;
  el.classList.add("on");
  clearTimeout(toastT);
  toastT = setTimeout(() => el.classList.remove("on"), 1800);
}
const err = (e) => toast(String((e && e.message) || e));

// ── 单线图标（原型 ICONS / setIco / icoSvg 里技能库用到的那几个）──
const ICONS = {
  doc: '<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><path d="M9 13h6M9 16.5h4"/>',
  write: '<path d="M15 4.5a2.1 2.1 0 0 1 3 3L8.5 17l-4 1 1-4z"/><path d="M13 20h7M16.5 16h3.5"/>',
  pages:
    '<path d="M8 7V5a2 2 0 0 1 2-2h6l4 4v10a2 2 0 0 1-2 2h-2"/><rect x="4" y="7" width="12" height="14" rx="2"/><path d="M7.5 12h5M7.5 15.5h3"/>',
  code: '<path d="m8 7-5 5 5 5M16 7l5 5-5 5M13.5 5l-3 14"/>',
  palette:
    '<path d="M12 3a9 9 0 1 0 0 18c1 0 1.7-.8 1.7-1.7 0-.5-.2-.9-.5-1.2-.3-.3-.5-.7-.5-1.2 0-1 .8-1.7 1.7-1.7H16a5 5 0 0 0 5-5c0-4-4-7.2-9-7.2z"/><circle cx="7.5" cy="12" r=".9" fill="currentColor" stroke="none"/><circle cx="9.5" cy="7.8" r=".9" fill="currentColor" stroke="none"/><circle cx="14.5" cy="7.8" r=".9" fill="currentColor" stroke="none"/>',
  pdf: '<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/><rect x="8" y="12" width="8" height="5" rx="1"/>',
  warn: '<path d="M10.3 4.2 2.8 17.5a2 2 0 0 0 1.7 3h15a2 2 0 0 0 1.7-3L13.7 4.2a2 2 0 0 0-3.4 0z"/><path d="M12 9.5V14"/><circle cx="12" cy="17.2" r=".9" fill="currentColor" stroke="none"/>',
};
const svg = (n, cls) =>
  `<svg class="x-ico${cls ? " " + cls : ""}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${ICONS[n]}</svg>`;
function setIco(el, v) {
  if (ICONS[v]) el.innerHTML = svg(v);
  else el.textContent = v || "✦";
  return el;
}

const SRC = { mine: "我创建的", chat: "从对话保存", imp: "导入" };
const KIND = { tpl: "模板", ex: "示例", script: "脚本" };
// 技能可写「需要的工具」：Agent 的工具 + 运行脚本；删除、发邮件、浏览器、运行脚本每次都要你确认（原型 SK_TOOLS）
const SK_TOOLS = [
  ["搜索网页", false],
  ["读文件", false],
  ["写文件", false],
  ["删除", true],
  ["发邮件", true],
  ["浏览器", true],
  ["运行脚本", true],
];
const MAX_FILES = 10;
const esc = (v) => String(v).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const mk = (tag, cls, txt) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (txt != null) e.textContent = txt;
  return e;
};
const avHTML = (a) =>
  `<span class="x-av${a.emoji ? " x-ave" : ""}" style="--t:${esc(a.tint || "#C9B8F2")}" aria-hidden="true">${a.emoji ? esc(a.emoji) : ""}</span>`;

// ── 数据：配置里的技能 + 一条还没保存的「新技能」（原型 _new）──
let fresh = null;
const agents = () => (cfg && cfg.agents) || [];
const saved = () => ((cfg && cfg.skills) || []).map(view);
const skills = () => (fresh ? [fresh, ...saved()] : saved());
const skOf = (id) => skills().find((s) => s.id === id);
// 配置里的技能 → 原型的样子（desc = 说明 when，how = 做法 steps，agents = 哪些 Agent 会；全部会时为 null）
function view(s) {
  const ids = agents().map((a) => a.id);
  const who = ids.filter((id) =>
    agents()
      .find((a) => a.id === id)
      .skills?.includes(s.id),
  );
  return {
    id: s.id,
    name: s.name,
    desc: s.when || "",
    how: s.steps || "",
    icon: s.icon || "✦",
    src: s.src || "mine",
    on: s.on !== false,
    tools: s.tools || [],
    files: s.files || [],
    uses: s.uses || 0,
    last: s.last || null,
    agents: who.length === ids.length ? null : who,
  };
}
const canUse = (s, id) => !s.agents || s.agents.includes(id);
// 上次用的时间：刚刚 / 今天 / 昨天 / N 天前 / 上周 / M 月 D 日（原型的写法）
function ago(ms) {
  if (!ms) return "刚刚";
  const now = new Date(),
    d = new Date(ms);
  if (now - d < 10 * 60000) return "刚刚";
  const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const n = Math.round((day(now) - day(d)) / 86400000);
  if (n <= 0) return "今天";
  if (n === 1) return "昨天";
  if (n < 7) return `${n} 天前`;
  if (n < 14) return "上周";
  return `${d.getMonth() + 1} 月 ${d.getDate()} 日`;
}
const useLine = (s) => (s.uses ? `用过 ${s.uses} 次 · 上次 ${ago(s.last)}` : "还没用过");
const fsize = (b) => (b >= 1024 * 1024 ? `${(b / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(b / 1024))} KB`);

// ── 技能库窗口：左栏列表，右栏是选中技能的「说明书」，可切换编辑 ──
const lbListEl = $("lbList"),
  lbRight = $("lbRight"),
  lbSearch = $("lbSearch"),
  lbCount = $("lbCount");
let lbSel = null,
  lbEd = null,
  lbMode = "";

// 新建后没保存就离开：丢掉这条空技能
function dropNew() {
  if (fresh && lbSel === fresh.id) lbSel = saved()[0] && saved()[0].id;
  fresh = null;
}
let lbRenderedAt = 0;
function lbRender() {
  lbRenderedAt = Date.now();
  lbList();
  lbDoc();
}
function lbList() {
  const q = lbSearch.value.trim().toLowerCase();
  const all = skills(),
    list = all.filter((s) => !q || [s.name, s.desc].join(" ").toLowerCase().includes(q));
  const n = saved().length;
  lbCount.textContent = n ? `${n} 个` : "";
  lbListEl.innerHTML = "";
  if (!list.length) {
    lbListEl.appendChild(mk("li", "x-lbz", all.length ? "没有匹配的技能" : "还没有技能"));
    return;
  }
  list.forEach((s) => {
    const li = mk("li"),
      b = mk("button", "x-lbi" + (s.on ? "" : " off"));
    b.type = "button";
    b.setAttribute("aria-current", s.id === lbSel);
    b.innerHTML = '<span class="x-lbic" aria-hidden="true"></span><span><b></b><em></em><small></small></span>';
    setIco(b.firstChild, s.icon);
    b.querySelector("b").textContent = s.name || "新技能";
    b.querySelector("em").textContent = s.desc || "还没写说明";
    const sm = b.querySelector("small");
    sm.appendChild(srcTag(s));
    sm.appendChild(document.createTextNode(s.on ? useLine(s) : "已停用"));
    b.addEventListener("click", () => {
      if (s.id === lbSel && !lbMode) return;
      if (s.id !== lbSel) dropNew();
      lbSel = s.id;
      lbEd = null;
      lbMode = "";
      lbRender();
      const c = lbListEl.querySelector("[aria-current=true]");
      if (c) c.focus({ preventScroll: true });
    });
    li.appendChild(b);
    lbListEl.appendChild(li);
  });
}
const dim = (t) => mk("p", "x-lbv dim", t);
function lbDoc() {
  lbRight.innerHTML = "";
  const s = skOf(lbSel);
  if (!s) {
    const e = mk("div", "x-lbe");
    e.innerHTML =
      '<span class="x-lbic" aria-hidden="true">✦</span><b>还没有技能</b><p>技能是一份做法说明书。写清楚「做什么、什么时候用」，Agent 遇到对的事就会自己用上。</p>';
    const nb = mk("button", "x-sb x-pri", "新建技能");
    nb.type = "button";
    nb.addEventListener("click", lbNew);
    e.appendChild(nb);
    lbRight.appendChild(e);
    return;
  }
  const ed = lbEd,
    d = ed || s,
    doc = mk("div", "x-lbd");
  // 头部：图标 · 名称 · 来源
  const h = mk("div", "x-lbh"),
    hc = mk("div");
  h.appendChild(setIco(mk("span", "x-lbic"), s.icon));
  h.firstChild.setAttribute("aria-hidden", "true");
  hc.appendChild(mk("h3", "", ed ? (s._new ? "新建技能" : "编辑技能") : s.name));
  const meta = mk("p");
  meta.appendChild(srcTag(s));
  const hint = s._new ? "使用时跟随当前对话的模型" : "说明写清楚，Agent 才知道什么时候用";
  meta.appendChild(document.createTextNode(ed ? hint : useLine(s)));
  hc.appendChild(meta);
  h.appendChild(hc);
  if (!ed) {
    const eb = mk("button", "x-sb", "编辑");
    eb.type = "button";
    eb.setAttribute("aria-label", `编辑「${s.name}」`);
    eb.addEventListener("click", lbEdit);
    h.appendChild(eb);
  }
  doc.appendChild(h);
  if (s.src === "imp") {
    const wn = mk("p", "x-lbno", "只安装信任来源的技能，脚本会在你电脑上运行。");
    wn.insertAdjacentHTML("afterbegin", svg("warn", "x-ico--in"));
    doc.appendChild(wn);
  }
  const hintRow = (label, id, hint, extra) => {
    const r = mk("div", "x-lbkr"),
      k = mk(id ? "label" : "span", "x-lbk", label);
    if (id) k.htmlFor = id;
    r.appendChild(k);
    if (hint) r.appendChild(mk("small", "x-lbhint", hint));
    if (extra) r.appendChild(extra);
    return r;
  };
  const grp = (head, ...kids) => {
    const g = mk("div", "x-lbg");
    g.appendChild(head);
    kids.forEach((n) => n && g.appendChild(n));
    return g;
  };
  if (ed) {
    const nm = mk("input", "x-in");
    nm.id = "lbfName";
    nm.value = d.name;
    nm.placeholder = "比如：周报写法";
    nm.maxLength = 60;
    nm.spellcheck = false;
    nm.addEventListener("input", () => (d.name = nm.value));
    doc.appendChild(grp(hintRow("名称", "lbfName"), nm));
    const ds = mk("textarea", "x-in");
    ds.id = "lbfDesc";
    ds.rows = 3;
    ds.maxLength = 1024;
    ds.spellcheck = false;
    ds.value = d.desc;
    ds.placeholder = "做什么、什么时候用。比如：按公司格式写周报；用户说写周报时使用。";
    const cc = mk("small", "x-lbcc"),
      cnt = () => {
        cc.textContent = `${ds.value.length} / 1024`;
        cc.classList.toggle("over", ds.value.length >= 1024);
      };
    ds.addEventListener("input", () => {
      d.desc = ds.value;
      cnt();
    });
    cnt();
    doc.appendChild(grp(hintRow(s._new ? "何时用" : "说明", "lbfDesc", "Agent 靠这段话判断什么时候用它", cc), ds));
    const hw = mk("textarea", "x-in x-lbmd");
    hw.id = "lbfHow";
    hw.rows = 14;
    hw.maxLength = 6000;
    hw.spellcheck = false;
    hw.value = d.how;
    hw.placeholder = "## 流程\n1. …\n## 规则\n- …\n## 输出格式\n…\n## 检查\n- …";
    hw.addEventListener("input", () => (d.how = hw.value));
    doc.appendChild(grp(hintRow(s._new ? "步骤" : "做法", "lbfHow", "Markdown：流程 / 规则 / 输出格式 / 检查"), hw));
    const fl = mk("div");
    filesEd(fl, d);
    doc.appendChild(grp(hintRow("附带文件", null, "用到时才读取"), fl));
  } else {
    doc.appendChild(
      grp(
        hintRow("说明", null, "Agent 靠这段话判断什么时候用它"),
        s.desc ? mk("p", "x-lbv", s.desc) : dim("还没写说明，Agent 不会主动用它"),
      ),
    );
    const md = mk("div", "x-md");
    if (s.how) md.innerHTML = mdHTML(s.how);
    else md.appendChild(dim("还没写做法"));
    doc.appendChild(grp(hintRow("做法"), md));
    doc.appendChild(
      grp(hintRow("附带文件", null, "用到时才读取"), s.files.length ? fileList(s.files) : dim("没有附带文件")),
    );
  }
  const who = mk("div", "x-lbcs x-lbwho");
  who.setAttribute("role", "group");
  who.setAttribute("aria-label", "谁能用");
  whoPick(who, d, ed ? null : (v) => setAgents(s, v));
  doc.appendChild(grp(hintRow("谁能用"), who));
  if (ed) {
    const tl = mk("div", "x-lbcs");
    toolPick(tl, d.tools);
    doc.appendChild(grp(hintRow("需要的工具", null, "需确认的工具每次用前先问你"), tl));
  } else {
    let tl = dim("不需要工具");
    if (s.tools.length) {
      tl = mk("div", "x-lbcs");
      s.tools.forEach((t) => {
        const c = mk("span", "x-lbtl");
        c.innerHTML = `<span>${esc(t)}</span>` + (toolNeeds(t) ? '<span class="x-lbcf">需确认</span>' : "");
        tl.appendChild(c);
      });
    }
    doc.appendChild(grp(hintRow("需要的工具"), tl));
  }
  lbRight.appendChild(doc);
  lbRight.appendChild(lbFoot(s));
}
const toolNeeds = (t) => !!(SK_TOOLS.find(([n]) => n === t) || [])[1];
function srcTag(s) {
  return mk("span", "x-lbsrc" + (s.src === "imp" ? " imp" : ""), SRC[s.src] || SRC.mine);
}
function toolPick(box, sel) {
  box.innerHTML = "";
  SK_TOOLS.forEach(([n, ap]) => {
    const b = mk("button", "x-lbtl");
    b.type = "button";
    b.setAttribute("aria-pressed", sel.includes(n));
    b.innerHTML = `<span>${n}</span>` + (ap ? '<span class="x-lbcf">需确认</span>' : "");
    b.addEventListener("click", () => {
      const i = sel.indexOf(n);
      if (i < 0) sel.push(n);
      else sel.splice(i, 1);
      b.setAttribute("aria-pressed", i < 0);
    });
    box.appendChild(b);
  });
}
// 做法：简易 Markdown（## 标题、1. 有序、- 无序、`代码`）
function mdHTML(src) {
  const inl = (t) => esc(t).replace(/`([^`]+)`/g, "<code>$1</code>");
  let out = "",
    list = "";
  const close = () => {
    if (list) {
      out += `</${list}>`;
      list = "";
    }
  };
  src.split("\n").forEach((ln) => {
    const t = ln.trim();
    let m;
    if (!t) return close();
    if ((m = t.match(/^#{1,4}\s+(.*)/))) {
      close();
      out += `<h4>${inl(m[1])}</h4>`;
    } else if ((m = t.match(/^\d+[.、)]\s*(.*)/))) {
      if (list !== "ol") {
        close();
        out += "<ol>";
        list = "ol";
      }
      out += `<li>${inl(m[1])}</li>`;
    } else if ((m = t.match(/^[-*•]\s+(.*)/))) {
      if (list !== "ul") {
        close();
        out += "<ul>";
        list = "ul";
      }
      out += `<li>${inl(m[1])}</li>`;
    } else {
      close();
      out += `<p>${inl(t)}</p>`;
    }
  });
  close();
  return out;
}
const FIC = {
  doc: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true"><path d="M6 3h8l4 4v14H6z"/><path d="M14 3v4h4M9 12h6M9 16h6"/></svg>',
  img: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true"><rect x="4" y="4" width="16" height="16" rx="3"/><circle cx="9" cy="9" r="1.6"/><path d="M20 15l-5-5-9 9"/></svg>',
  code: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 8l-4 4 4 4M15 8l4 4-4 4"/></svg>',
};
function fileRow(f, onDel) {
  const li = mk("li"),
    ic = mk("span", "x-fic"),
    kind = f.kind === "script" ? "code" : /\.(png|jpe?g|svg|gif|webp)$/i.test(f.name) ? "img" : "doc";
  ic.innerHTML = FIC[kind];
  li.appendChild(ic);
  const tx = mk("div");
  tx.appendChild(mk("b", "", f.name));
  if (f.kind === "script") tx.appendChild(mk("small", "x-fnote", "脚本在你电脑上运行"));
  li.appendChild(tx);
  li.appendChild(mk("span", "x-fk" + (f.kind === "script" ? " script" : ""), KIND[f.kind] || "示例"));
  li.appendChild(mk("span", "x-fsz", fsize(f.size || 0)));
  if (onDel) {
    const x = mk("button", "x-fdel", "×");
    x.type = "button";
    x.setAttribute("aria-label", `移除「${f.name}」`);
    x.addEventListener("click", onDel);
    li.appendChild(x);
  }
  return li;
}
function fileList(files) {
  const ul = mk("ul", "x-lbfl");
  files.forEach((f) => ul.appendChild(fileRow(f)));
  return ul;
}
// 附带文件编辑：+ 添加文件（系统的选文件框，复制一份进技能），× 移除
let pickFor = null;
function filesEd(box, d) {
  box.innerHTML = "";
  const ul = mk("ul", "x-lbfl");
  d.files.forEach((f, i) =>
    ul.appendChild(
      fileRow(f, () => {
        d.files.splice(i, 1);
        filesEd(box, d);
        box.querySelector(".x-lbadd").focus();
      }),
    ),
  );
  if (d.files.length) box.appendChild(ul);
  const add = mk("button", "x-lbadd", "+ 添加文件");
  add.type = "button";
  add.addEventListener("click", () => {
    if (d.files.length >= MAX_FILES) return toast(`附带文件最多 ${MAX_FILES} 个`);
    pickFor = { box, d };
    $("lbFilePick").value = "";
    $("lbFilePick").click();
  });
  box.appendChild(add);
}
const b64 = (buf) => {
  const u = new Uint8Array(buf);
  let s = "";
  for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode.apply(null, u.subarray(i, i + 0x8000));
  return btoa(s);
};
async function putFile(file) {
  if (file.size > 2 * 1024 * 1024) throw `「${file.name}」超过 2 MB`;
  return invoke("skill_file_put", { name: file.name, data: b64(await file.arrayBuffer()) });
}
$("lbFilePick").addEventListener("change", async (e) => {
  const p = pickFor;
  pickFor = null;
  if (!p) return;
  for (const file of [...e.target.files]) {
    if (p.d.files.length >= MAX_FILES) {
      toast(`附带文件最多 ${MAX_FILES} 个`);
      break;
    }
    try {
      p.d.files.push(await putFile(file));
      toast(`已添加：${file.name}`);
    } catch (x) {
      err(x);
    }
  }
  if (p.box.isConnected) {
    filesEd(p.box, p.d);
    p.box.querySelector(".x-lbadd").focus();
  }
});
// 谁能用：默认全部 Agent；点某个 Agent 收窄范围，再点「全部 Agent」恢复
function whoPick(box, d, live) {
  box.innerHTML = "";
  const ids = agents().map((a) => a.id);
  const set = (v) => {
    d.agents = v && v.length < ids.length ? v : null;
    whoPick(box, d, live);
    if (live) live(d.agents);
  };
  const all = mk("button", "x-lbtl", "全部 Agent");
  all.type = "button";
  all.setAttribute("aria-pressed", !d.agents);
  all.addEventListener("click", () => {
    if (d.agents) {
      set(null);
      box.firstChild.focus();
    }
  });
  box.appendChild(all);
  agents().forEach((a) => {
    const on = canUse(d, a.id),
      b = mk("button", "x-lbtl");
    b.type = "button";
    b.setAttribute("aria-pressed", on);
    b.innerHTML = avHTML(a) + "<span></span>";
    b.lastChild.textContent = a.name;
    b.setAttribute("aria-label", `${a.name}${on ? "，能用" : "，不能用"}`);
    b.addEventListener("click", () => {
      const cur = d.agents ? d.agents.slice() : ids.slice(),
        i = cur.indexOf(a.id);
      if (i > -1) {
        if (cur.length === 1) return toast("至少留一个 Agent");
        cur.splice(i, 1);
      } else cur.push(a.id);
      set(cur);
      const nb = box.querySelector(`[data-who="${a.id}"]`);
      if (nb) nb.focus();
    });
    b.dataset.who = a.id;
    box.appendChild(b);
  });
}
// 看说明书时改「谁能用」：马上存
async function setAgents(s, v) {
  try {
    await invoke("set_skill_agents", { id: s.id, agents: v || agents().map((a) => a.id) });
    await reload();
    lbList();
  } catch (x) {
    err(x);
    await reload();
    lbRender();
  }
}
const toSaved = (s, d) => ({
  id: s._new ? "" : s.id,
  name: d.name.trim() || "未命名技能",
  when: d.desc.trim().slice(0, 1024),
  steps: d.how.trim(),
  on: s.on,
  icon: s.icon === "✦" ? "" : s.icon,
  src: s.src,
  tools: d.tools.slice(),
  files: d.files.map((f) => ({ ...f })),
  uses: 0,
  last: null,
});
// 启用开关：停用后 Agent 不会再用它
function lbFoot(s) {
  const f = mk("div", "x-lbf"),
    btn = (t, cls, fn) => {
      const b = mk("button", "x-sb" + (cls ? " " + cls : ""), t);
      b.type = "button";
      b.addEventListener("click", fn);
      f.appendChild(b);
      return b;
    };
  if (lbMode === "del") {
    f.appendChild(mk("p", "", `删除「${s.name || "新技能"}」？`));
    btn("取消", "x-lbq x-sp", () => {
      lbMode = "";
      lbDoc();
    });
    btn("删除", "x-lbx", () => lbDelete(s)).focus();
    return f;
  }
  if (lbEd) {
    btn("删除", "x-lbq", () => {
      lbMode = "del";
      lbDoc();
    });
    btn("取消", "x-lbq x-sp", lbCancel);
    btn("保存", "x-pri", lbSave);
    return f;
  }
  const on = mk("div", "x-lbon"),
    lab = mk("span", "", "启用"),
    sw = mk("button", "x-sw");
  lab.id = "lbOnL";
  sw.type = "button";
  sw.setAttribute("role", "switch");
  sw.setAttribute("aria-checked", s.on);
  sw.setAttribute("aria-labelledby", "lbOnL");
  sw.addEventListener("click", async () => {
    const want = !s.on,
      raw = ((cfg && cfg.skills) || []).find((x) => x.id === s.id);
    if (!raw) return;
    sw.setAttribute("aria-checked", want);
    try {
      await invoke("save_skill", { skill: { ...raw, on: want } });
      await reload();
      lbRender();
      toast(want ? `已启用：${s.name}` : `已停用：${s.name}`);
    } catch (x) {
      sw.setAttribute("aria-checked", s.on);
      err(x);
    }
  });
  on.appendChild(lab);
  on.appendChild(sw);
  f.appendChild(on);
  const t = btn("在对话里试试", "x-pri x-sp", () => invoke("skill_try", { name: s.name }).catch(err));
  if (!s.on) t.disabled = true;
  return f;
}
async function lbDelete(s) {
  if (s._new) {
    dropNew();
    lbMode = "";
    lbEd = null;
    lbRender();
    return;
  }
  try {
    await invoke("delete_skill", { id: s.id });
    await reload();
    lbSel = saved()[0] && saved()[0].id;
    lbMode = "";
    lbEd = null;
    toast(`已删除：${s.name}`);
    lbRender();
  } catch (x) {
    err(x);
  }
}
function lbEdit() {
  const s = skOf(lbSel);
  if (!s) return;
  lbEd = {
    ...s,
    files: s.files.map((f) => ({ ...f })),
    agents: s.agents ? s.agents.slice() : null,
    tools: s.tools.slice(),
  };
  lbMode = "";
  lbDoc();
  setTimeout(() => {
    const n = $("lbfName");
    if (n) n.focus();
  }, 0);
}
function lbCancel() {
  const s = skOf(lbSel);
  if (s && s._new) {
    dropNew();
    lbEd = null;
    lbRender();
    return;
  }
  lbEd = null;
  lbDoc();
  const eb = lbRight.querySelector(".x-lbh .x-sb");
  if (eb) eb.focus();
}
let saving = false;
async function lbSave() {
  const s = skOf(lbSel);
  if (!s || !lbEd || saving) return;
  const d = lbEd,
    isNew = !!s._new;
  saving = true;
  try {
    const id = await invoke("save_skill", { skill: toSaved(s, d) });
    // 新建的技能程序默认给所有 Agent；收窄过「谁能用」再改一次
    if (d.agents || !isNew) await invoke("set_skill_agents", { id, agents: d.agents || agents().map((a) => a.id) });
    if (isNew) fresh = null;
    lbSel = id;
    lbEd = null;
    await reload();
    toast(isNew ? `已新建技能：${d.name.trim() || "未命名技能"}` : "已保存");
    lbRender();
  } catch (x) {
    err(x);
  } finally {
    saving = false;
  }
}
function lbNew() {
  dropNew();
  fresh = {
    id: "_new",
    _new: true,
    name: "",
    desc: "",
    how: "## 流程\n1. \n## 规则\n- \n## 输出格式\n\n## 检查\n- ",
    icon: "✦",
    src: "mine",
    on: true,
    tools: [],
    files: [],
    uses: 0,
    last: null,
    agents: null,
  };
  lbSel = fresh.id;
  lbSearch.value = "";
  lbList();
  lbEdit();
}
// 导入：选一个 SKILL.md（开头 --- name / description --- 的那种技能包），可连同它的附带文件一起选；
// 只装信任来源的技能，所以导入的技能上一直挂着提醒
function parseSkillMd(text) {
  let name = "",
    desc = "",
    body = text.replace(/^\uFEFF/, "");
  const m = body.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n?/);
  if (m) {
    body = body.slice(m[0].length);
    for (const ln of m[1].split(/\r?\n/)) {
      const kv = ln.match(/^(\w+)\s*:\s*(.*)$/);
      if (!kv) continue;
      const v = kv[2].trim().replace(/^["']|["']$/g, "");
      if (kv[1] === "name") name = v;
      if (kv[1] === "description") desc = v;
    }
  }
  if (!name) {
    const h = body.match(/^#\s+(.+)$/m);
    if (h) name = h[1].trim();
  }
  return { name, desc, how: body.trim() };
}
async function lbImport(files) {
  const md = files.find((f) => /^skill\.md$/i.test(f.name)) || files.find((f) => /\.(md|markdown)$/i.test(f.name));
  if (!md) return toast("导入要选一个 SKILL.md，可以连同它的附带文件一起选");
  const p = parseSkillMd(await md.text());
  const name = (p.name || md.name.replace(/\.(md|markdown)$/i, "")).slice(0, 60);
  const have = saved().find((x) => x.src === "imp" && x.name === name);
  if (have) {
    lbSel = have.id;
    lbSearch.value = "";
    lbRender();
    return toast(`「${name}」已经导入过`);
  }
  const out = [];
  for (const f of files.filter((x) => x !== md).slice(0, MAX_FILES)) {
    try {
      out.push(await putFile(f));
    } catch (x) {
      err(x);
    }
  }
  try {
    const id = await invoke("save_skill", {
      skill: {
        id: "",
        name,
        when: p.desc.slice(0, 1024),
        steps: p.how.slice(0, 6000) || "（没有做法）",
        on: true,
        icon: "pages",
        src: "imp",
        tools: [],
        files: out,
        uses: 0,
        last: null,
      },
    });
    await reload();
    lbSel = id;
    lbSearch.value = "";
    toast(`已导入：${name}`);
    lbRender();
  } catch (x) {
    err(x);
  }
}
$("lbImpPick").addEventListener("change", (e) => {
  const files = [...e.target.files];
  if (files.length) lbImport(files);
});

async function reload() {
  cfg = await invoke("get_config");
}
// 存好后 skills:goto / skills:open 可能比 skills:changed 的配置刷新更早到。
async function refreshTarget(id) {
  if (id && !skOf(id)) await reload();
}
async function select(id) {
  if (lbEd || lbMode) return; // 正在编辑：不打断
  await refreshTarget(id);
  if (lbEd || lbMode) return;
  if (id && skOf(id)) {
    dropNew();
    lbSel = id;
    lbSearch.value = "";
  }
  lbRender();
  const c = lbListEl.querySelector("[aria-current=true]");
  (c || lbSearch).focus({ preventScroll: true });
}

// ── Windows 的玻璃：同设置窗口（settings/startup.js 的 placeBackdrop）──
let sbd = null;
async function placeBackdrop(pos, sf) {
  if (!sbd) return;
  const s = sf || (await win.scaleFactor());
  const p = pos || (await win.outerPosition());
  const inside = p.x >= sbd.x - 4 && p.y >= sbd.y - 4 && p.x < sbd.x + sbd.w && p.y < sbd.y + sbd.h;
  document.body.classList.toggle("bd", inside);
  const st = document.documentElement.style;
  st.setProperty("--sbx", (sbd.x - p.x) / s + "px");
  st.setProperty("--sby", (sbd.y - p.y) / s + "px");
  st.setProperty("--sbw", sbd.w / s + "px");
  st.setProperty("--sbh", sbd.h / s + "px");
}
let movedOn = false;
// got：打开时和配置一起并行取好的 [底图, 缩放, 窗口位置]（省掉一来一回）；没有就自己取
async function initBackdrop(got) {
  if (got) sbd = got[0];
  else {
    try {
      sbd = await invoke("skills_backdrop");
    } catch (_) {
      sbd = null;
    }
  }
  if (!sbd) {
    document.body.classList.remove("bd");
    return;
  }
  document.documentElement.style.setProperty("--sbd", `url("${sbd.url}")`);
  await placeBackdrop(got?.[2], got?.[1]);
  if (!movedOn) {
    movedOn = true;
    Promise.resolve(win.onMoved((e) => placeBackdrop(e.payload))).catch(() => {});
  }
}

$("lbClose").addEventListener("click", closeLib);
$("lbNew").addEventListener("click", lbNew);
$("lbImp").addEventListener("click", () => {
  dropNew();
  lbEd = null;
  lbMode = "";
  $("lbImpPick").value = "";
  $("lbImpPick").click();
});
lbSearch.addEventListener("input", lbList);
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || e.defaultPrevented) return;
  e.preventDefault();
  if (lbMode) {
    lbMode = "";
    lbDoc();
  } else if (lbEd) lbCancel();
  else win.close();
});
document.addEventListener("contextmenu", (e) => {
  if (!e.target.closest("input, textarea")) e.preventDefault();
});
T.event.listen("skills:changed", async () => {
  await reload();
  if (lbEd || lbMode) lbList();
  else {
    if (!skOf(lbSel)) lbSel = skills()[0] && skills()[0].id;
    lbRender();
  }
});
T.event.listen("config", async () => {
  await reload();
  if (!lbEd && !lbMode) lbRender();
});
T.event.listen("skills:goto", (e) => select(e.payload).catch(err));
T.event.listen("skills:open", (e) => openLib(e.payload || null));
T.event.listen("skills:hide", () => closeLib());
// Alt+F4 / 系统关闭：同「×」，只藏起来
try {
  Promise.resolve(
    win.onCloseRequested((e) => {
      e.preventDefault();
      closeLib();
    }),
  ).catch(() => {});
} catch (_) {}

// ── 打开 / 关闭：照原型 openLib / closeLib。窗口预先建好藏着（Rust prewarm_skills_window），
// 打开时 Rust 挪好位置、垫好底图发 skills:open；页面复位、重排，再照原型 .x-win 的 scale(.94)→1 淡入 ──
const frame = () =>
  new Promise((r) => {
    let done = false;
    const go = () => {
      if (!done) (done = true), r();
    };
    // body 一直停在 .off（加载时、上次关掉时），样式早就算好了：等一帧排好版就能开始淡入，不必等两帧
    requestAnimationFrame(go);
    setTimeout(go, 34); // 藏着的窗口不出帧，别干等
  });
let opening = null;
let shown = false;
// ev：Rust 在 skills:open 里带来的 { bd, goto, x, y, scale }；没有（页面刚加载完）就自己去取
function openLib(ev) {
  // 正在预排或打开：等它完了再处理这次（页面刚加载时取「要打开」可能早于 Rust 发事件）
  if (opening) return ev ? opening.then(() => openLib(ev)) : opening;
  if (ev && shown) return null;
  opening = doOpen(ev).finally(() => (opening = null));
  return opening;
}
// 藏着的时候先按配置把列表和第一个技能排好，打开时就不用现排
async function prepare() {
  if (!cfg) {
    try {
      await reload();
    } catch (e) {
      jslog("预排：" + e);
      return;
    }
  }
  document.body.classList.toggle("fx", cfg.fx === true);
  document.body.classList.toggle("win", cfg.platform === "windows");
  dropNew();
  lbEd = null;
  lbMode = "";
  lbSearch.value = "";
  if (!skOf(lbSel)) lbSel = saved()[0] && saved()[0].id;
  lbRender();
}
async function doOpen(ev) {
  const t0 = performance.now();
  let d = ev;
  if (d) {
    // 事件里都带齐了：Rust 为「页面还没加载完」留的那份顺手清掉，不用等
    for (const c of ["skills_take_open", "skills_backdrop", "skills_goto"]) invoke(c).catch(() => {});
  } else {
    // 没有要打开的（只是预先建好）：先排好，等打开
    const want = await invoke("skills_take_open").catch(() => true);
    if (!want) return prepare();
    const ok = (p) => Promise.resolve(p).catch(() => null);
    const [bd, goto, scale, pos] = await Promise.all([
      ok(invoke("skills_backdrop")),
      ok(invoke("skills_goto")),
      ok(win.scaleFactor()),
      ok(win.outerPosition()),
    ]);
    d = { bd, goto, scale, x: pos?.x, y: pos?.y };
  }
  const t1 = performance.now();
  try {
    if (!cfg) await prepare();
    else await refreshTarget(d.goto);
    if (!cfg.fx) await initBackdrop([d.bd, d.scale, d.x == null ? null : { x: d.x, y: d.y }]);
    else document.body.classList.remove("bd");
    const sel = (d.goto && skOf(d.goto) ? d.goto : null) || (skOf(lbSel) ? lbSel : saved()[0] && saved()[0].id);
    // 关掉时已经复位排好（closeLib）；只有要换选中的、或排好超过一分钟（「上次 昨天」这类时间会变）才重排
    if (sel !== lbSel || lbEd || lbMode || fresh || lbSearch.value || Date.now() - lbRenderedAt > 60000) {
      dropNew();
      lbEd = null;
      lbMode = "";
      lbSearch.value = "";
      lbSel = sel;
      lbRender();
    }
    const c = lbListEl.querySelector("[aria-current=true]");
    (c || lbSearch).focus({ preventScroll: true });
  } catch (e) {
    jslog("打开：" + e);
  }
  const t2 = performance.now();
  try {
    // Windows 上 Rust 已经先显示了窗口（页面淡入前是透明的），不用再问一次
    if (cfg?.platform !== "windows" && !(await win.isVisible())) {
      await win.show();
      await win.setFocus();
    }
  } catch (_) {}
  await frame();
  document.body.classList.remove("off");
  shown = true;
  jslog(
    `打开：取数据 ${Math.round(t1 - t0)} ms，排好 ${Math.round(t2 - t0)} ms，淡入 ${Math.round(performance.now() - t0)} ms`,
  );
  // 淡入以后再对一次配置（用过几次、上次什么时候），有变化且没在编辑就重排
  const before = JSON.stringify(cfg);
  try {
    await reload();
  } catch (_) {
    return;
  }
  if (JSON.stringify(cfg) !== before && !lbEd && !lbMode) lbRender();
}
async function closeLib() {
  if (!shown) return;
  shown = false;
  dropNew();
  lbEd = null;
  lbMode = "";
  // 照原型：淡出缩回（.18s）再藏；藏之前已经是透明的，下次显示时不会先闪一帧旧内容
  document.body.classList.add("off");
  await new Promise((r) => setTimeout(r, 200));
  if (shown) return; // 淡出途中又被打开
  try {
    await win.hide();
  } catch (_) {}
  // 藏好以后复位排好，下次打开直接淡入
  if (!shown && !opening) prepare();
}
// 页面加载完：Rust 可能已经发过 skills:open（预先建窗口之前就点了）
openLib();
