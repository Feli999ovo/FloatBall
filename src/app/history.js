import {
  addAiBubble,
  addUserBubble,
  Conv,
  enqueueHistory,
  historyWrites,
  liveById,
  newChat,
  scrollEnd,
  setConvId,
  showConv,
} from "./conversation.js";
import {
  attachFavRow,
  clearFavoritesCache,
  copyText,
  favWhen,
  getFavorites,
  initFavorites,
  loadFavorites,
  previewFavoriteText,
  removeFavorite,
  starSvg,
} from "./favorites.js";
import { addSkillAction } from "./handoff.js";
import { md } from "./markdown.js";
import { renderChanges, setMeta } from "./receipt.js";
import { $, invoke, mutable, S } from "./state.js";
import { toast } from "./toast.js";
import { showView } from "./views.js";

/* ───────── 历史 ───────── */
export function fmtTime(ms) {
  const d = new Date(ms),
    now = new Date();
  if (d.toDateString() === now.toDateString()) return d.toTimeString().slice(0, 5);
  return `${d.getMonth() + 1}月${d.getDate()}日`;
}

let historyList = [];
let favView = false;
let favRoF = null;
let listVersion = 0;

function makeEl(tag, cls, text) {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (text != null) el.textContent = text;
  return el;
}

async function selectFavTab(b) {
  favView = b.dataset.fv === "fav";
  favRoF = null;
  await loadFavorites();
  renderHistoryView();
}

function wireFavTabs(tabs) {
  if (!tabs || tabs._favWired) return;
  tabs._favWired = true;
  const buttons = () => [...tabs.querySelectorAll("[data-fv]")];
  for (const b of buttons()) b.onclick = () => selectFavTab(b);
  tabs.onkeydown = (e) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    const bs = buttons();
    if (!bs.length) return;
    const i = bs.indexOf(document.activeElement);
    const n = bs[(i + (e.key === "ArrowRight" ? 1 : bs.length - 1)) % bs.length];
    e.preventDefault();
    n.focus();
    selectFavTab(n);
  };
}

function ensureFavUi() {
  const vHist = $("#vHist");
  if (!vHist) return;
  let seg = $("#favSeg");
  if (!seg) {
    seg = makeEl("div", "fvseg");
    seg.id = "favSeg";
    const tabs = makeEl("div", "seg");
    tabs.setAttribute("role", "tablist");
    tabs.setAttribute("aria-label", "历史筛选");
    for (const [key, label] of [
      ["all", "全部"],
      ["fav", "收藏"],
    ]) {
      const b = makeEl("button");
      b.type = "button";
      b.setAttribute("role", "tab");
      b.setAttribute("aria-controls", "histList");
      b.dataset.fv = key;
      if (key === "fav") b.append(starSvg(), document.createTextNode(label));
      else b.textContent = label;
      tabs.appendChild(b);
    }
    seg.appendChild(tabs);
    const list = $("#histList");
    if (list && typeof vHist.insertBefore === "function") vHist.insertBefore(seg, list);
    else vHist.appendChild(seg);
  }
  const tabs = (typeof seg.querySelector === "function" && seg.querySelector(".seg")) || seg;
  wireFavTabs(tabs);
  let ro = $("#favRo");
  if (!ro) {
    ro = makeEl("div", "fvro");
    ro.id = "favRo";
    ro.setAttribute("aria-label", "收藏的回答");
    ro.hidden = true;
    const src = makeEl("small");
    src.id = "favRoSrc";
    const txt = makeEl("p", "ma");
    txt.id = "favRoTxt";
    const bar = makeEl("div", "tmpqb");
    const back = makeEl("button", "x-sb", "‹ 返回收藏");
    back.type = "button";
    back.id = "favRoBack";
    const copy = makeEl("button", "x-sb", "复制");
    copy.type = "button";
    copy.id = "favRoCopy";
    const un = makeEl("button", "x-sb", "取消收藏");
    un.type = "button";
    un.id = "favRoUn";
    bar.append(back, copy, un);
    ro.append(src, txt, bar);
    vHist.appendChild(ro);
    back.onclick = () => {
      favRoF = null;
      renderHistoryView();
    };
    copy.onclick = () => favRoF && copyText(favRoF.content);
    un.onclick = async () => {
      const f = favRoF;
      if (!f) return;
      if (await removeFavorite(f)) toast("已取消收藏");
      favRoF = null;
      renderHistoryView();
    };
  } else if (!ro._favWired) {
    ro._favWired = true;
    const back = $("#favRoBack");
    if (back) {
      back.onclick = () => {
        favRoF = null;
        renderHistoryView();
      };
    }
    const copy = $("#favRoCopy");
    if (copy) copy.onclick = () => favRoF && copyText(favRoF.content);
    const un = $("#favRoUn");
    if (un) {
      un.onclick = async () => {
        const f = favRoF;
        if (!f) return;
        if (await removeFavorite(f)) toast("已取消收藏");
        favRoF = null;
        renderHistoryView();
      };
    }
  }
}

function renderHistoryList(ul) {
  if (!ul) return;
  ul.innerHTML = "";
  for (const c of historyList) {
    const li = document.createElement("li");
    li.tabIndex = 0;
    li.innerHTML =
      '<span class="t"></span><span class="d"></span><button class="x" aria-label="删除"><svg viewBox="0 0 24 24"><path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"/></svg></button>';
    li.querySelector(".t").textContent = c.title;
    li.querySelector(".d").textContent = fmtTime(c.updated);
    li.onclick = () => openConv(c);
    li.onkeydown = (e) => {
      if (e.key === "Enter") openConv(c);
    };
    li.querySelector(".x").onclick = async (e) => {
      e.stopPropagation();
      await removeHistory(c.id);
    };
    ul.appendChild(li);
  }
}

function renderFavoritesList(ul, empty) {
  if (!ul) return;
  ul.innerHTML = "";
  const list = getFavorites();
  if (!list.length) {
    if (empty) {
      empty.textContent = "还没有收藏。\n回答下面点「收藏」就能收藏。";
      empty.hidden = false;
    }
    return;
  }
  if (empty) empty.hidden = true;
  for (const f of list) {
    const li = document.createElement("li");
    li.className = "fvh";
    li.tabIndex = 0;
    li.setAttribute("role", "button");
    const title = makeEl("span", "t", previewFavoriteText(f.content));
    const src = makeEl("small", null, `来自「${f.conv_title}」`);
    const time = makeEl("span", "d", favWhen(f.created));
    const un = makeEl("button", "x");
    un.type = "button";
    un.setAttribute("aria-label", "取消收藏");
    un.title = "取消收藏";
    un.appendChild(starSvg());
    un.onclick = async (e) => {
      e.stopPropagation();
      if (await removeFavorite(f)) toast("已取消收藏");
      renderHistoryView();
    };
    li.onclick = () => openFavorite(f);
    li.onkeydown = (e) => {
      if (e.target === li && (e.key === "Enter" || e.key === " ")) {
        e.preventDefault();
        openFavorite(f);
      }
    };
    li.append(title, src, time, un);
    ul.appendChild(li);
  }
}

function renderHistoryView() {
  ensureFavUi();
  const seg = $("#favSeg");
  const list = $("#histList");
  const empty = $("#histEmpty");
  const clear = $("#clearHist");
  const ro = $("#favRo");
  if (seg) {
    if (typeof seg.querySelectorAll === "function") {
      for (const b of seg.querySelectorAll("[data-fv]")) {
        const on = (b.dataset.fv === "fav") === favView;
        b.setAttribute("aria-selected", on);
        b.tabIndex = on ? 0 : -1;
      }
    }
    seg.hidden = !!favRoF;
  }
  if (ro) ro.hidden = !favRoF;
  if (favRoF) {
    if (list) list.hidden = true;
    if (empty) empty.hidden = true;
    if (clear) clear.hidden = true;
    return;
  }
  if (list) list.hidden = false;
  if (favView) {
    if (clear) clear.hidden = true;
    renderFavoritesList(list, empty);
  } else {
    if (clear) clear.hidden = historyList.length === 0;
    if (empty) {
      empty.hidden = historyList.length > 0;
      empty.textContent = "还没有对话。";
    }
    renderHistoryList(list);
  }
}

async function removeHistory(id) {
  try {
    await enqueueHistory(async () => {
      await invoke("history_delete", { convId: id });
      if (mutable.openingHistory?.id === id) mutable.openingHistory = null;
      const live = liveById.get(id);
      if (live) {
        live.detached = true;
        live.historyEpoch++;
        setConvId(live, null);
        if (live === S.conv && !S.busy) newChat();
      }
    });
    await loadHistory();
  } catch (e) {
    toast("删除历史失败：" + e);
  }
}

export async function loadHistory(opts = {}) {
  const version = ++listVersion;
  if (!opts.keepView) favView = false;
  favRoF = null;
  ensureFavUi();
  let list = [];
  try {
    list = await invoke("history_list");
  } catch (e) {
    toast(String(e));
  }
  await loadFavorites();
  if (version !== listVersion) return;
  historyList = Array.isArray(list) ? list : [];
  renderHistoryView();
}

function showFavRo(f, note) {
  ensureFavUi();
  favRoF = f;
  const src = $("#favRoSrc");
  if (src) src.textContent = `来自「${f.conv_title}」 · ${favWhen(f.created)} · ${note}`;
  const txt = $("#favRoTxt");
  if (txt) txt.textContent = f.content;
  renderHistoryView();
  const back = $("#favRoBack");
  if (back && typeof back.focus === "function") back.focus({ preventScroll: true });
}

function highlightFavorite(f) {
  const msgs = $("#msgs");
  if (!msgs || typeof msgs.querySelectorAll !== "function") return;
  let el = null;
  for (const node of msgs.querySelectorAll(".m.ai")) {
    const id = node._msgId ?? node.dataset?.msgId;
    if (id != null && String(id) === String(f.msg_id)) {
      el = node;
      break;
    }
  }
  if (!el) return;
  if (typeof el.scrollIntoView === "function") {
    try {
      el.scrollIntoView({ block: "nearest" });
    } catch {}
  }
  const top = typeof el.offsetTop === "number" ? Math.max(0, el.offsetTop - 12) : 0;
  if (typeof msgs.scrollTop === "number" && top) msgs.scrollTop = top;
  if (el.classList) {
    el.classList.remove("fvflash");
    void el.offsetWidth;
    el.classList.add("fvflash");
  }
}

export async function openFavorite(f) {
  if (!f) return;
  ensureFavUi();
  const cur = S.conv && S.conv.id != null && S.conv.id === f.conv_id;
  if (cur) {
    showFavRo(f, "当前对话");
    return;
  }
  const exists =
    f.conv_exists === false
      ? false
      : f.conv_exists === true
        ? true
        : historyList.some((c) => c.id === f.conv_id) || liveById.has(f.conv_id);
  if (!exists) {
    showFavRo(f, "原对话已不在历史记录里");
    return;
  }
  const summary = historyList.find((c) => c.id === f.conv_id);
  await openConv({ id: f.conv_id, title: summary?.title || f.conv_title });
  if (!S.conv || S.conv.id !== f.conv_id) {
    showFavRo(f, "原对话已不在历史记录里");
    return;
  }
  showView("chat");
  highlightFavorite(f);
}

export async function openConv(c) {
  const request = { id: c.id };
  mutable.openingHistory = request;
  await historyWrites;
  if (mutable.openingHistory !== request) return;
  let rows;
  if (!liveById.has(c.id)) {
    try {
      rows = await invoke("history_load", { convId: c.id });
    } catch (e) {
      if (mutable.openingHistory === request) {
        mutable.openingHistory = null;
        toast(String(e));
      }
      return;
    }
    await historyWrites;
    if (mutable.openingHistory !== request) return;
  }
  mutable.openingHistory = null;
  const live = liveById.get(c.id);
  if (live) {
    showConv(live);
    showView("chat");
    return;
  }
  if (!rows.length) return;
  const conv = Conv(null, c.title);
  setConvId(conv, c.id);
  showConv(conv);
  const receipts = [];
  let question = "";
  for (const r of rows) {
    if (r.role === "user") {
      question = r.content;
      addUserBubble(r.content);
      S.msgs.push({ role: "user", content: r.content, msg_id: r.id });
    } else {
      const el = addAiBubble();
      const t = el.querySelector(".txt");
      t.classList.remove("cursor");
      t.innerHTML = md(r.content);
      setMeta(el, "", { copy: r.content });
      if (r.id != null) el._msgId = r.id;
      attachFavRow(el, conv, { msg_id: r.id, content: r.content });
      // 旧存档以这段后缀标记停止的部分回复，没有单独的状态字段。
      if (!r.content.endsWith("\n\n（已停止）")) addSkillAction(conv, el.querySelector(".meta"), question, r.content);
      S.msgs.push({ role: "assistant", content: r.content, msg_id: r.id });
      if (r.task) receipts.push([el, r.task]);
    }
  }
  showView("chat");
  scrollEnd();
  // 这一轮改过文件：从后端取回改动清单（重启后仍在），收据里照样能撤回
  for (const [el, task] of receipts) {
    try {
      renderChanges(el, await invoke("list_changes", { task }), conv);
    } catch (e) {
      toast(String(e));
    }
  }
}

export function initHistory() {
  initFavorites();
  ensureFavUi();
  $("#clearHist").onclick = async () => {
    const b = $("#clearHist");
    if (b.dataset.sure !== "1") {
      b.dataset.sure = "1";
      b.textContent = "再点一次确认删除（含收藏）";
      setTimeout(() => {
        if (b.dataset.sure === "1") {
          b.dataset.sure = "";
          b.textContent = "全部删除";
        }
      }, 3000);
      return;
    }
    b.dataset.sure = "";
    b.textContent = "全部删除";
    try {
      await enqueueHistory(async () => {
        await invoke("history_clear");
        mutable.openingHistory = null;
        const targets = new Set([...liveById.values(), S.conv]);
        for (const c of targets) {
          if (!c || c.tmp) continue;
          c.detached = true;
          c.historyEpoch++;
          setConvId(c, null);
        }
        clearFavoritesCache();
      });
      newChat();
      await loadHistory();
    } catch (e) {
      toast("清除历史失败：" + e);
    }
  };
}
