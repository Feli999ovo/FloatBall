import { goConv } from "./conversation.js";
import { moreBtn, moreDd, moreOpen, setPin } from "./peek.js";
import { $, invoke, jslog, S } from "./state.js";
import { toast, toastErr } from "./toast.js";
import { showView } from "./views.js";
import { focusAsk } from "./window.js";

export let hoS, hoH, hoClose;
let skillDraft = null;

/* ───────── 交给终端（B4，照原型 #ho）───────── */
// 交接说明：从这次对话整理（要做什么、讨论过什么、最后的结论、下一步），用户可以先改再交
export function hoMd() {
  const ms = S.msgs.filter((m) => typeof m.content === "string" && m.content.trim());
  const u = ms.filter((m) => m.role === "user"),
    a = ms.filter((m) => m.role === "assistant");
  const cut = (s, n) => {
    s = s.replace(/\s+/g, " ").trim();
    return s.length > n ? s.slice(0, n) + "…" : s;
  };
  const lines = [
    "# 交接说明",
    "",
    "## 要做什么",
    u.length ? cut(u[u.length - 1].content, 600) : "（还没说要做什么）",
    "",
  ];
  if (ms.length > 1) {
    lines.push("## 讨论过什么");
    ms.slice(-10, -1).forEach((m) => lines.push(`- ${m.role === "user" ? "我" : "悬浮球"}：${cut(m.content, 200)}`));
    lines.push("");
  }
  if (a.length) lines.push("## 最后的结论", cut(a[a.length - 1].content, 1200), "");
  lines.push("## 下一步", "在这个项目里接着做上面「要做什么」。动手前先看一遍代码，有不清楚的先问我。");
  return lines.join("\n");
}

// ── 面板 #vHo：照原型 openHo / hoRenderTo / hoSetTool / hoSetTm / pk*（下拉）。数据是真的：本机扫描到的工具和终端 ──
let hoTool = "",
  hoTm = "",
  hoTBs = [],
  hoScanning = false;
const hoCus = () => ((hoH().custom || "").trim() ? { id: "custom", name: "自定义命令", direct: true } : null);
// 「交给」只列本机找到的；设置里填了自定义命令就加在最后（原型 hoFound）
const hoFound = () => [...((hoS && hoS.tools) || []), ...(hoCus() ? [hoCus()] : [])];
const hoTerms = () => (hoS && hoS.terms) || [];

// 下拉：按钮照 select.x-in，列表照 .x-mlist（原型 pkFill / pkOpen / pkClose）
let pkCur = null;
function pkSide(el, it) {
  if (!it.side) return;
  const sm = document.createElement("small");
  sm.textContent = it.side;
  el.appendChild(sm);
}
function pkFill(btn, it) {
  btn.textContent = "";
  const v = document.createElement("span");
  v.className = "x-pkv";
  v.textContent = it.name;
  btn.appendChild(v);
  pkSide(btn, it);
}
export function pkClose(back) {
  if (!pkCur) return false;
  const c = pkCur;
  pkCur = null;
  $("#hoPkL").hidden = true;
  c.btn.setAttribute("aria-expanded", "false");
  if (back && c.btn.isConnected) c.btn.focus({ preventScroll: true });
  return true;
}
function pkOpen(btn, items, val, on) {
  pkClose();
  pkCur = { btn, on };
  const pkL = $("#hoPkL");
  pkL.textContent = "";
  pkL.setAttribute("aria-label", btn.getAttribute("aria-label") || "选择");
  for (const it of items) {
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "option");
    b.dataset.v = it.id;
    b.setAttribute("aria-selected", it.id === val);
    const n = document.createElement("span");
    n.textContent = it.name;
    b.appendChild(n);
    pkSide(b, it);
    pkL.appendChild(b);
  }
  const r = btn.getBoundingClientRect();
  const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi);
  pkL.style.width = Math.max(r.width, 180) + "px";
  pkL.hidden = false;
  const w = pkL.offsetWidth,
    h = pkL.offsetHeight;
  let top = r.bottom + 4;
  if (top + h > innerHeight - 8 && r.top - h - 4 >= 8) top = r.top - h - 4;
  pkL.style.left = clamp(r.left, 8, Math.max(8, innerWidth - w - 8)) + "px";
  pkL.style.top = clamp(top, 8, Math.max(8, innerHeight - h - 8)) + "px";
  btn.setAttribute("aria-controls", pkL.id);
  btn.setAttribute("aria-expanded", "true");
  (pkL.querySelector('[aria-selected="true"]') || pkL.querySelector("button"))?.focus({ preventScroll: true });
}
function pkBind(btn, get) {
  btn.addEventListener("click", () => {
    if (pkCur && pkCur.btn === btn) {
      pkClose(true);
      return;
    }
    const g = get();
    pkOpen(btn, g.items, g.val, g.on);
  });
  btn.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const g = get();
    pkOpen(btn, g.items, g.val, g.on);
  });
}

const hoTmItems = () => hoTerms().map((t, i) => ({ id: t.id, name: t.name, side: i === 0 ? "默认" : "" }));
function hoSetTm(id) {
  const l = hoTerms();
  if (!l.some((t) => t.id === id)) id = (l[0] || {}).id || "";
  hoTm = id;
  const i = l.findIndex((t) => t.id === id);
  pkFill($("#hoTm"), i < 0 ? { name: "没找到终端" } : { name: l[i].name, side: i === 0 ? "默认" : "" });
  hoReady();
}
function hoRenderTo() {
  const l = hoFound(),
    to = $("#hoTo"),
    toP = $("#hoToP"),
    dd = l.length > 4;
  to.hidden = dd || !l.length;
  toP.hidden = !dd;
  to.textContent = "";
  hoTBs = dd
    ? []
    : l.map((a) => {
        const b = document.createElement("button");
        b.type = "button";
        b.setAttribute("role", "radio");
        b.dataset.t = a.id;
        b.textContent = a.name;
        to.appendChild(b);
        return b;
      });
  // 一行放不下也换成下拉，不让按钮挤出面板
  if (!dd && l.length && to.scrollWidth > to.parentElement.clientWidth + 1) {
    to.hidden = true;
    toP.hidden = false;
    to.textContent = "";
    hoTBs = [];
  }
}
// 选了哪个工具：要粘贴的先说清楚；一个都没找到时说一声
export function hoSetTool(id) {
  const l = hoFound();
  if (!l.some((a) => a.id === id)) id = (l[0] || {}).id || "";
  hoTool = id;
  for (const b of hoTBs) {
    const on = b.dataset.t === id;
    b.setAttribute("aria-checked", on);
    b.tabIndex = on ? 0 : -1;
  }
  const t = l.find((a) => a.id === id);
  if (!$("#hoToP").hidden && t) pkFill($("#hoToP"), { name: t.name });
  const n = $("#hoToN");
  n.textContent = !l.length
    ? "本机没找到常见的编程工具（Claude Code、Codex、Gemini CLI 等），可以在设置里填一条自定义命令"
    : t && !t.direct
      ? "终端打开后按 Ctrl+V（Mac 上 ⌘V）再回车"
      : "";
  n.hidden = !n.textContent;
  hoReady();
}

export function hoReady() {
  $("#hoGo").disabled = hoScanning || !hoTool || !hoTm || !$("#hoDir").value || !$("#hoMd").value.trim();
}

export async function hoScan() {
  const scans = [...document.querySelectorAll("#vHo .x-hoscan")];
  hoScanning = true;
  for (const x of scans) x.hidden = false;
  $("#hoTo").hidden = $("#hoToP").hidden = $("#hoTm").hidden = $("#hoToN").hidden = true;
  hoReady();
  try {
    hoS = await invoke("handoff_scan");
  } catch (e) {
    hoS = { tools: [], terms: [] };
    jslog("handoff_scan 失败：" + e);
  }
  hoScanning = false;
  for (const x of scans) x.hidden = true;
  $("#hoTm").hidden = false;
  const h = hoH();
  hoRenderTo();
  hoSetTool(h.tool);
  hoSetTm(h.term);
}

export function hoOpen() {
  const h = hoH();
  if ($("#vChat").hidden) showView("chat");
  pkClose();
  $("#hoMd").value = hoMd();
  $("#hoMd").scrollTop = 0;
  $("#hoDir").value = (h.dirs || [])[0] || "";
  $("#hoSave").setAttribute("aria-checked", h.save !== false);
  $("#vHo").hidden = false;
  $("#vHo .x-skbd").scrollTop = 0;
  hoScan().then(() => {
    const v = $("#vHo");
    if (v.hidden || v.contains(document.activeElement)) return;
    (hoTBs.find((b) => b.tabIndex === 0) || ($("#hoToP").hidden ? $("#hoTm") : $("#hoToP"))).focus({
      preventScroll: true,
    });
  });
}

// 原型 skBtn / openSk：回复末尾打开可编辑草稿，保留该轮问题和回答。
export function addSkillAction(conv, meta, question, answer) {
  if (!answer.trim()) return;
  const source = { question, answer };
  conv.skillSource = source;
  const button = document.createElement("button");
  button.type = "button";
  button.className = "skill-add";
  button.textContent = "存为技能";
  button.onclick = () => draftSkill(conv, button, source);
  meta.appendChild(button);
}

export function openConversationSkillDraft(button) {
  draftSkill(S.conv, button, S.conv.skillSource);
}

function draftSkill(conv, button, source) {
  // 不让 goConv 延时聚焦胶囊，把光标从「名称」抢走。
  goConv(conv, false);
  skillDraft = { button };
  const { question = "", answer = "" } = source || {};
  const request = typeof question === "string" ? question : question.find((x) => x.type === "text")?.text || "";
  const title = request.trim().replace(/\s+/g, " ").slice(0, 40);
  $("#skillName").value = title || (source ? "未命名技能" : "");
  $("#skillWhen").value = title ? "用户提出「" + title + "」这类请求时" : "";
  $("#skillSteps").value = answer.trim().slice(0, 6000);
  showView("skill");
  $("#skillName").focus();
}

export function closeSkillDraft() {
  showView("chat");
  skillDraft?.button.focus({ preventScroll: true });
  skillDraft = null;
}

export function initHandoff() {
  hoS = null;
  // 扫描结果 {tools, terms}
  hoH = () => (S.cfg && S.cfg.handoff) || { tool: "", term: "", dirs: [], save: true, custom: "" };
  $("#hoTo").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (b && !b.disabled) hoSetTool(b.dataset.t);
  });
  $("#hoTo").addEventListener("keydown", (e) => {
    if (!/^Arrow(Left|Right|Up|Down)$/.test(e.key) || !hoTBs.length) return;
    e.preventDefault();
    const i = hoTBs.findIndex((b) => b.dataset.t === hoTool);
    const n = hoTBs[(i + (e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : hoTBs.length - 1)) % hoTBs.length];
    hoSetTool(n.dataset.t);
    n.focus();
  });
  pkBind($("#hoTm"), () => ({ items: hoTmItems(), val: hoTm, on: hoSetTm }));
  pkBind($("#hoToP"), () => ({
    items: hoFound().map((a) => ({ id: a.id, name: a.name })),
    val: hoTool,
    on: hoSetTool,
  }));
  const pkL = $("#hoPkL");
  pkL.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || !pkCur) return;
    const c = pkCur;
    pkClose(true);
    c.on(b.dataset.v);
  });
  pkL.addEventListener("keydown", (e) => {
    const bs = [...pkL.querySelectorAll("button")],
      i = bs.indexOf(document.activeElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      bs[(i + (e.key === "ArrowDown" ? 1 : bs.length - 1)) % bs.length].focus();
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      bs[e.key === "Home" ? 0 : bs.length - 1].focus();
    } else if (e.key === "Tab") pkClose(true);
    else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      pkClose(true);
    }
  });
  document.addEventListener(
    "pointerdown",
    (e) => {
      if (pkCur && !pkL.contains(e.target) && !pkCur.btn.contains(e.target)) pkClose();
    },
    true,
  );
  document.addEventListener(
    "scroll",
    (e) => {
      if (pkCur && !pkL.contains(e.target)) pkClose();
    },
    true,
  );
  addEventListener("resize", () => pkClose());
  $("#hoMd").oninput = hoReady;
  $("#hoSave").onclick = () => {
    const b = $("#hoSave");
    b.setAttribute("aria-checked", b.getAttribute("aria-checked") !== "true");
  };
  $("#hoDirB").onclick = async () => {
    try {
      const d = await invoke("handoff_pick", { start: $("#hoDir").value || "" });
      if (d) {
        $("#hoDir").value = d;
        hoReady();
      }
    } catch (e) {
      toastErr(e);
    }
  };
  $("#skillCancel").onclick = closeSkillDraft;
  $("#vSkill").onsubmit = async (e) => {
    e.preventDefault();
    const save = $("#skillSave"),
      draft = skillDraft;
    if (save.disabled) return;
    save.disabled = true;
    try {
      const skill = {
        name: $("#skillName").value,
        when: $("#skillWhen").value,
        steps: $("#skillSteps").value,
        src: "chat",
      };
      const id = await invoke("save_skill", { skill });
      if (skillDraft === draft && !$("#vSkill").hidden) closeSkillDraft();
      toast("已存为技能");
      // 原型：存好后打开技能库，选中这一条，可以接着细改
      invoke("open_skills", { id }).catch(() => {});
    } catch (err) {
      toastErr(err);
    } finally {
      save.disabled = false;
    }
  };
  hoClose = () => {
    if ($("#vHo").hidden) return;
    pkClose();
    $("#vHo").hidden = true;
    focusAsk();
  };
  $("#hoCancel").onclick = hoClose;
  $("#vHo").addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      hoClose();
    }
  });
  $("#hoGo").onclick = async () => {
    const b = $("#hoGo");
    b.disabled = true;
    try {
      const [file, paste] = await invoke("handoff_go", {
        md: $("#hoMd").value,
        tool: hoTool,
        term: hoTm,
        dir: $("#hoDir").value,
        save: $("#hoSave").getAttribute("aria-checked") === "true",
        custom: hoH().custom || "",
      });
      jslog("交接说明：" + file);
      if (!paste) toast("终端已打开，由它接手");
      else {
        try {
          await navigator.clipboard.writeText(paste);
          toast("已复制，在终端里按 Ctrl+V（Mac 上 ⌘V）再回车");
        } catch (e) {
          jslog("剪贴板写不进去：" + e);
          toast("请在终端里输入：" + paste);
        }
      }
      hoClose();
    } catch (e) {
      toastErr(e);
      b.disabled = false;
    }
  };
  addEventListener(
    "keydown",
    (e) => {
      if (e.key !== "Escape" || !moreDd.classList.contains("on")) return;
      e.preventDefault();
      e.stopPropagation();
      moreOpen(false);
      moreBtn.focus({ preventScroll: true });
    },
    true,
  );
  addEventListener("pointerdown", (e) => {
    if (moreDd.classList.contains("on") && !e.target.closest("#moreDd,#moreBtn")) moreOpen(false);
  });
  $("#pinMark").onclick = () => setPin(false);
}
