import { needOn } from "./agents.js";
import { msgsEl, needsSetup } from "./appearance.js";
import { ASK_HISTORY_STOP_EVENT, canWriteAskHistory } from "./ask-history-guard.js";
import { renderAttach, syncShare } from "./attach.js";
import { dropFavoritesForConv, syncFavRows } from "./favorites.js";
import { autosize } from "./input.js";
import { moreBtn, moreDd } from "./peek.js";
import { closeChange, historyText } from "./receipt.js";
import { $, ask, invoke, mutable, orb, S } from "./state.js";
import { pendingCards } from "./tasks.js";
import { toast, toastErr } from "./toast.js";
import { showView } from "./views.js";
import { expand, focusAsk } from "./window.js";

export const ASK_PH = "有什么可以帮你？";
export let convs, liveById, TMP_PH, PLAN_PH, askHistory, tmpQ, tmpOk, tmpNo, tmpTarget, unseen;
let execToggle;

export function updateEmpty() {
  $("#empty").hidden = msgsEl.children.length > 0;
  // 还没设置模型时，空白页改成提示去设置（不再一启动就强行打开设置页）
  $("#empty").classList.toggle("setup", needsSetup());
  msgsEl.hidden = msgsEl.children.length === 0;
}

// 跟着底部：在底部（或刚被 scrollEnd 拉到底）时，之后内容或可视高度再变（回答完成后用量行露出、「停止生成」那行收起、
// 回执展开、图片加载完）都重新贴底，最后一行不会落在卡片圆角外。用户自己往上翻了就不再拉回去，直到下一次 scrollEnd。
let stick = true,
  stickRaf = 0;

export function scrollEnd() {
  stick = true;
  msgsEl.scrollTop = msgsEl.scrollHeight;
}

function keepEnd() {
  if (stickRaf) return;
  stickRaf = requestAnimationFrame(() => {
    stickRaf = 0;
    if (stick) msgsEl.scrollTop = msgsEl.scrollHeight;
  });
}

export function Conv(id, title) {
  return {
    id,
    title: title || "新对话",
    msgs: [],
    skillSource: null, // 最近一条可存为技能的回复；排队、出错或停止不会覆盖它
    draft: "",
    attach: [], // 未发送附件 {kind: 'image' | 'file', url | name, text}
    dom: document.createDocumentFragment(),
    busy: null,
    stop: null,
    task: null,
    tmp: false,
    tmpChanging: false,
    plan: false,
    queue: [],
    history: Promise.resolve(),
    historyEpoch: 0,
    detached: false,
  };
}

export function setConvId(c, id) {
  if (c.id != null) liveById.delete(c.id);
  c.id = id;
  if (id != null) liveById.set(id, c);
  if (c === S.conv) S.convId = id;
}

// 历史写入串行化：删除/全清/转临时排在此前已发出的写入之后；转临时或删除成功后，旧队列即使迟到也不能重新创建历史。
export let historyWrites = Promise.resolve();
export function enqueueHistory(change) {
  const result = historyWrites.then(change);
  historyWrites = result.catch(() => {});
  return result;
}

// task：这一轮改过文件时传任务 id，后端把改动清单归到这个对话，重启后打开历史还能撤回。
// title：第一条已发送消息确定的卡片标题；只有新建历史时才传。
// msg：把后端返回的稳定消息 id 绑回回答对象，收藏/高亮按它定位。
export function saveMsg(c, role, content, task = null, title = null, msg = null) {
  if (c.tmp || c.detached) return Promise.resolve(null);
  const epoch = c.historyEpoch;
  c.history = enqueueHistory(async () => {
    if (c.tmp || c.detached || epoch !== c.historyEpoch) return null;
    const appended = await invoke("history_append", {
      convId: c.id,
      role,
      content,
      task,
      title: c.id == null ? title : null,
    });
    setConvId(c, appended.conv_id);
    if (msg) msg.msg_id = appended.msg_id;
    return appended.msg_id;
  });
  return c.history;
}

export function syncTmp() {
  const c = S.conv;
  $("#card").classList.toggle("tmp", c.tmp);
  orb.classList.toggle("tmp", c.tmp);
  $("#tmpBanner").hidden = !c.tmp || $("#vChat").hidden;
  const b = moreDd.querySelector("[data-cm=tmp]");
  b.setAttribute("aria-checked", c.tmp);
  b.disabled = c.tmpChanging || (c.busy && !c.tmp);
  $("#planBanner").hidden = !c.plan || $("#vChat").hidden;
  execToggle.setAttribute("aria-pressed", !c.plan);
  const ph = c.plan ? PLAN_PH : c.tmp ? TMP_PH : ASK_PH;
  if ([ASK_PH, TMP_PH, PLAN_PH].includes(ask.placeholder) && ask.placeholder !== ph) ask.placeholder = ph;
  syncFavRows();
}

export function closeTmp() {
  tmpQ.hidden = true;
  tmpTarget = null;
  tmpOk.disabled = tmpNo.disabled = false;
}

export function askTmp(on) {
  const c = S.conv;
  if (c.tmpChanging || c.tmp === on) return;
  if (on && c.busy) {
    toast("正在回答，等回答完再转为临时对话");
    return;
  }
  if (!c.msgs.length) {
    setTmp(c, on);
    return;
  }
  tmpTarget = { conv: c, on };
  $("#tmpQT").textContent = on
    ? "转为临时对话？之前的消息和该对话的收藏会一起删掉。"
    : "改回普通对话？这段对话会存进历史记录。";
  tmpOk.textContent = on ? "转成临时" : "改回普通";
  tmpQ.hidden = false;
  tmpOk.focus({ preventScroll: true });
}

export async function setTmp(c, on) {
  if (c.tmpChanging || c.tmp === on) return;
  if (on && c.busy) {
    toast("正在回答，等回答完再转为临时对话");
    return;
  }
  c.tmpChanging = true;
  if (c === S.conv) syncTmp();
  try {
    if (on) {
      const change = enqueueHistory(async () => {
        const oldId = c.id;
        if (oldId != null) {
          await invoke("history_delete", { convId: oldId, temporary: true });
          if (mutable.openingHistory?.id === oldId) mutable.openingHistory = null;
          dropFavoritesForConv(oldId);
        }
        setConvId(c, null);
        c.tmp = true;
        c.historyEpoch++;
        syncFavRows();
      });
      c.history = change;
      await change;
    } else {
      c.tmp = false;
      c.detached = false;
      await Promise.all(
        c.msgs.map((m, i) =>
          saveMsg(
            c,
            m.role,
            typeof m.content === "string"
              ? m.content
              : historyText(
                  m.content[0].text,
                  m.content.slice(1).map(() => ({ kind: "image" })),
                ),
            null,
            i === 0 && m.role === "user" ? c.title : null,
            m,
          ),
        ),
      );
      syncFavRows();
    }
    if (c === S.conv) {
      syncTmp();
      toast(on ? "已切换为临时对话 · 不会保存" : "已改回普通对话");
    }
  } catch (e) {
    toastErr((on ? "无法转为临时对话，历史未删除：" : "普通对话保存失败：") + e);
  } finally {
    c.tmpChanging = false;
    if (c === S.conv) syncTmp();
  }
}

// 把当前对话的气泡收起来，换上 c 的
export function showConv(c) {
  mutable.openingHistory = null;
  const o = S.conv;
  if (o === c) return;
  closeTmp();
  closeChange();
  mutable.historyIndex = -1;
  if (o) {
    o.msgs = S.msgs;
    // 截图待发时标题临时显示「截图 宽×高」（shotStage），不是对话自己的标题，别存回去
    if (!msgsEl.querySelector(".m.user.stage")) o.title = $("#title").textContent;
    o.draft = ask.value;
    msgsEl.querySelector(".m.user.stage")?.remove(); // 截图待发卡由附件重新渲染，不是已发送消息
    o.dom.append(...msgsEl.childNodes);
  }
  S.conv = c;
  S.convId = c.id;
  S.msgs = c.msgs;
  S.busy = c.busy;
  S.stopFn = c.stop;
  msgsEl.innerHTML = "";
  msgsEl.append(...c.dom.childNodes);
  $("#title").textContent = c.title;
  $("#stopRow").hidden = !c.busy;
  ask.value = c.draft;
  autosize();
  renderAttach();
  needOn(pendingCards.size > 0);
  seen(c);
  syncTmp();
  syncShare();
  syncFavRows();
  scrollEnd();
  mutable.syncSlash?.();
}

export function newChat() {
  showConv(Conv(null));
}

export function newTmpChat() {
  const c = Conv(null);
  c.tmp = true;
  showConv(c);
  expand("chat");
}

export function doneMark(c) {
  unseen.add(c);
  badge();
}

export function seen(c) {
  unseen.delete(c);
  badge();
}

export function badge() {
  const n = unseen.size;
  orb.querySelector(".dn").dataset.n = n;
  if (n) orb.dataset.done = n;
  else delete orb.dataset.done;
}

// 回到某条对话（任务页点一行、点后台任务的小泡）
export function goConv(c, focus = true) {
  showConv(c);
  seen(c);
  if (S.open) showView("chat");
  else expand("chat");
  if (focus) focusAsk();
}

export function addUserBubble(text, attach, conv = S.conv) {
  const el = document.createElement("div");
  el.className = "m user";
  for (const a of attach || []) {
    if (a.kind === "image" && a.label) {
      // 截屏提问的截图：原型 shotChip（40×30 缩略 + 「截图 宽×高」）
      const c = document.createElement("span"),
        q = document.createElement("span"),
        i = document.createElement("img"),
        t = document.createElement("span");
      c.className = "x-grab-q";
      q.className = "x-grab-qi";
      i.src = a.url;
      i.alt = "";
      t.textContent = a.label;
      q.appendChild(i);
      c.append(q, t);
      c.title = a.label;
      el.appendChild(c);
      if (text) {
        const s = document.createElement("span");
        s.className = "x-grab-qt";
        s.textContent = text;
        el.appendChild(s);
        text = "";
      }
    } else if (a.kind === "image") {
      const i = document.createElement("img");
      i.src = a.url;
      i.alt = "截图";
      el.appendChild(i);
    }
    if (a.kind === "file") {
      const f = document.createElement("div");
      f.className = "file";
      f.textContent = "文件：" + a.name;
      el.appendChild(f);
    }
  }
  el.appendChild(document.createTextNode(text));
  (conv === S.conv ? msgsEl : conv.dom).appendChild(el);
  if (conv === S.conv) {
    updateEmpty();
    scrollEnd();
  }
  return el;
}

export function addAiBubble(conv = S.conv) {
  const el = document.createElement("div");
  el.className = "m ai";
  el.innerHTML = '<div class="think" hidden></div><div class="txt cursor"></div><div class="meta" hidden></div>';
  (conv === S.conv ? msgsEl : conv.dom).appendChild(el);
  if (conv === S.conv) {
    updateEmpty();
    scrollEnd();
  }
  return el;
}

export function initConversation() {
  /* 后台任务（B3）：每个对话一份气泡 + 消息 + 正在跑的请求。新对话、打开历史只是换一个显示，
     原来那个对话的请求在后台接着跑，回复写进它自己的气泡（收在 conv.dom 里，不在屏幕上）。 */
  convs = new Set();
  // 有请求在跑的对话（跑完就删掉）
  liveById = new Map();
  S.conv = Conv(null);
  S.msgs = S.conv.msgs;
  TMP_PH = "临时对话…";
  PLAN_PH = "先出方案…";
  execToggle = $("#execToggle");
  execToggle.onclick = (e) => {
    S.conv.plan = !S.conv.plan;
    syncTmp();
    // 鼠标点完继续输入；键盘激活保留焦点，便于获知新状态或再次切换。
    if (e.detail) ask.focus();
  };
  askHistory = [];
  mutable.historyDraft = "";
  if (canWriteAskHistory()) {
    try {
      const saved = JSON.parse(localStorage.getItem("fb.askHistory") || "[]");
      if (Array.isArray(saved)) askHistory = saved.filter((text) => typeof text === "string").slice(0, 50);
    } catch {}
  }
  window.addEventListener(ASK_HISTORY_STOP_EVENT, () => {
    askHistory.length = 0;
    mutable.historyIndex = -1;
  });
  mutable.historyIndex = -1;
  tmpQ = $("#tmpQ");
  tmpOk = $("#tmpOk");
  tmpNo = $("#tmpNo");
  tmpTarget = null;
  // 截屏、附件或听写还原占位文字时，也要保留当前会话的临时标记。
  new MutationObserver(syncTmp).observe(ask, { attributes: true, attributeFilter: ["placeholder"] });
  tmpOk.onclick = async () => {
    const target = tmpTarget;
    if (!target) return;
    tmpOk.disabled = tmpNo.disabled = true;
    await setTmp(target.conv, target.on);
    if (tmpTarget === target) {
      closeTmp();
      moreBtn.focus({ preventScroll: true });
    }
  };
  tmpNo.onclick = () => {
    closeTmp();
    moreBtn.focus({ preventScroll: true });
  };
  tmpQ.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      tmpNo.click();
    }
    if (e.key === "Tab") {
      e.preventDefault();
      (document.activeElement === tmpOk ? tmpNo : tmpOk).focus();
    }
  });
  // 在后台做完、还没看的对话：球角上的数字（照原型），点开那条对话就清掉
  unseen = new Set();
  msgsEl.addEventListener("scroll", () => {
    stick = msgsEl.scrollHeight - msgsEl.scrollTop - msgsEl.clientHeight < 24;
  });
  new ResizeObserver(keepEnd).observe(msgsEl);
  new MutationObserver(keepEnd).observe(msgsEl, {
    childList: true,
    subtree: true,
    characterData: true,
    attributes: true,
    attributeFilter: ["hidden", "class", "open"],
  });
  msgsEl.addEventListener("load", keepEnd, true);
}
