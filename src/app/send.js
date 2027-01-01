import { isScreenPermission } from "../error-message.js";
import { canWriteAskHistory } from "./ask-history-guard.js";
import { activeShare, renderAttach, sharePermission } from "./attach.js";
import { run } from "./chat.js";
import { addUserBubble, askHistory, saveMsg, scrollEnd } from "./conversation.js";
import { autosize } from "./input.js";
import { calm } from "./jelly.js";
import { buildContent, historyText } from "./receipt.js";
import { availableSkill, clearPickedSkill, pickedSkill } from "./slash.js";
import { $, ask, chatTitle, invoke, mutable, orb, S } from "./state.js";
import { toast, toastErr } from "./toast.js";
import { showView } from "./views.js";
import { showCardIn } from "./window.js";

export let HO_RE;

export function renderQueue(conv) {
  for (const item of conv.queue) {
    const { meta } = item;
    meta.textContent = item.paused ? "没发出" : "等它说完再发";
    if (item.skippedShare) meta.textContent += " · 不含共享画面";
    const remove = () => {
      conv.queue.splice(conv.queue.indexOf(item), 1);
      item.el.remove();
    };
    if (item.paused) {
      const retry = document.createElement("button");
      retry.textContent = "重新发送";
      retry.disabled = !!conv.busy;
      retry.onclick = () => {
        if (!conv.busy) {
          remove();
          submitPrompt(conv, item);
        }
      };
      meta.appendChild(retry);
    }
    const cancel = document.createElement("button");
    cancel.textContent = item.paused ? "删除" : "×";
    cancel.setAttribute("aria-label", "删除待发消息");
    cancel.onclick = remove;
    meta.appendChild(cancel);
  }
}

export function submitPrompt(conv, { text, attach, shared, plan, temporary, onDone, marker }) {
  const shown = shared ? [...attach, shared] : attach;
  addUserBubble(text, shown, conv);
  conv.msgs.push({ role: "user", content: buildContent(text, attach) });
  if (!temporary && !conv.tmp && !conv.tmpChanging && text && canWriteAskHistory()) {
    askHistory.unshift(text);
    askHistory.length = Math.min(askHistory.length, 50);
    mutable.historyIndex = -1;
    try {
      localStorage.setItem("fb.askHistory", JSON.stringify(askHistory));
    } catch {}
  }
  const first = conv.msgs.length === 1;
  // 队列/重试可能在配置变化后才出队：按当前配置重新校验独立技能 id，交给 chat.js 读取。
  // biome-ignore lint/complexity/noArguments: 保持函数签名，和预算分支新增的 marker 参数合并时不冲突
  const asked = arguments[1]?.skill;
  conv.forcedSkill = asked ? availableSkill(asked)?.id || null : null;
  if (first) {
    // 原型 syncChat：第一条是截图消息时标题用它的 um.title（「截图 宽×高」/ 窗口标题），提问文字不进标题
    const shot = attach.find((a) => a.label);
    conv.title = chatTitle(shot?.head || shot?.label || text) || "截图提问";
    if (conv === S.conv) $("#title").textContent = conv.title;
  }
  saveMsg(conv, "user", historyText(text, shown), null, first ? conv.title : null).catch(() => {});
  const content = shared ? buildContent(text, shown) : undefined;
  // 仅本轮请求临时附加标记，不写进 conv.msgs / 保存的历史。
  const current = marker
    ? Array.isArray(content)
      ? [...content, marker]
      : [{ type: "text", text: content ?? "" }, marker]
    : content;
  run(current, conv, plan, null, null, onDone);
}

function canSend(conv) {
  if (!conv.busy || conv.queue.length < 3) return true;
  toast("最多排队 3 条消息");
  return false;
}

function dispatchPrompt(conv, prompt) {
  if (conv === S.conv) showView("chat");
  if (!conv.busy) {
    submitPrompt(conv, prompt);
    return;
  }
  const el = addUserBubble(prompt.text, prompt.attach, conv);
  el.classList.add("queued");
  const meta = document.createElement("div");
  meta.className = "meta";
  el.appendChild(meta);
  conv.queue.push({ ...prompt, el, meta, paused: false });
  renderQueue(conv);
  if (conv === S.conv) scrollEnd();
}

// 截图提取/翻译只提交显式内容：不读取、清空草稿，也不自动附加共享画面。
export function sendExplicit(conv, text, attach) {
  if (!canSend(conv)) return;
  dispatchPrompt(conv, { text, attach, plan: conv.plan, temporary: conv.tmp || conv.tmpChanging });
}

/* 发送（照原型 send()，design-reference/index.html 约 2607 行）：输入框里的字飞向胶囊左端的眼睛
   （550ms，缩到 0.2、淡出、轻微模糊），眼睛咽一口（120ms）；卡片这时还没出来的话，回车后 680ms 打开（原型的 openChat） */
const FLY_MS = 550,
  GULP_MS = 120,
  CARD_MS = 680;
function flyAsk(text) {
  if (!S.open || calm() || !text) return;
  const bar = $("#bar"),
    br = bar.getBoundingClientRect(),
    ar = ask.getBoundingClientRect(),
    eyes = [...orb.querySelectorAll(".face .eye")].map((e) => e.getBoundingClientRect()).filter((r) => r.width);
  if (!ar.width || !eyes.length) return;
  const ex = (Math.min(...eyes.map((r) => r.left)) + Math.max(...eyes.map((r) => r.right))) / 2 - br.left,
    ey = (Math.min(...eyes.map((r) => r.top)) + Math.max(...eyes.map((r) => r.bottom))) / 2 - br.top;
  const fly = document.createElement("span");
  fly.className = "fly";
  fly.textContent = text.replace(/\s+/g, " ");
  bar.appendChild(fly);
  const w = Math.max(1, Math.min(fly.scrollWidth, ask.clientWidth - 28)),
    x0 = ar.left - br.left,
    y0 = ar.top - br.top + Math.max(0, (ask.clientHeight - 20) / 2);
  fly.style.width = w + "px";
  const dx = ex - (x0 + w / 2),
    dy = ey - (y0 + 10);
  fly.animate(
    [
      { transform: `translate(${x0}px,${y0}px) scale(1)`, opacity: 1, filter: "blur(0px)" },
      { offset: 0.7, opacity: 0.8 },
      { transform: `translate(${x0 + dx}px,${y0 + dy}px) scale(.2)`, opacity: 0, filter: "blur(1.5px)" },
    ],
    { duration: FLY_MS, easing: "cubic-bezier(.55,0,.75,.4)", fill: "forwards" },
  );
  ask.classList.add("sending");
  const face = $("#face");
  setTimeout(() => {
    fly.remove();
    face.classList.add("gulpE");
    setTimeout(() => {
      face.classList.remove("gulpE");
      ask.classList.remove("sending");
    }, GULP_MS);
  }, FLY_MS);
}

export async function send(textArg) {
  const c = S.conv,
    draft = ask.value,
    text = (textArg ?? draft).trim(),
    attach = c.attach,
    plan = c.plan,
    temporary = c.tmp || c.tmpChanging;
  if ((!text && !attach.length) || S.sending || !canSend(c)) return;
  let share = activeShare(c);
  if (share?.paused) share = null; // 暂停共享：这次不截图，照常回答
  const skippedShare = !!(c.busy && share); // 排队不截图，出队或重发也不补截。
  // 在途时只允许提交用户点发送时确认的草稿（包括附件）。
  const unchanged = () => S.conv === c && ask.value === draft && c.attach === attach && !c.busy;
  let shared;
  if (share && !c.busy) {
    if (S.cfg?.lead_vision !== true) toast("当前模型不支持图片，这次不会截图");
    else {
      S.sending = true;
      try {
        const epoch = share.epoch;
        const url = await invoke("capture_shared", { target: share.target });
        if (!unchanged()) return;
        if (!url) toast("当前模型不支持图片，这次不会截图");
        else if (activeShare(c) === share && !share.paused && share.epoch === epoch) shared = { kind: "image", url };
      } catch (e) {
        if (!unchanged()) return;
        if (isScreenPermission(e)) {
          await sharePermission();
          return;
        }
        toastErr(e);
      } finally {
        S.sending = false;
      }
    }
  }
  const skill = pickedSkill(c)?.id || null;
  c.attach = [];
  if (textArg === undefined) flyAsk(text);
  // 只开了胶囊：字飞进眼睛后卡片才出来（原型回车后 680ms openChat）
  if (S.open && !S.card) showCardIn(calm() ? 0 : CARD_MS);
  ask.value = "";
  if (skill) clearPickedSkill(c);
  autosize();
  renderAttach();
  mutable.historyIndex = -1;
  dispatchPrompt(c, { text, attach, shared, skippedShare, plan, temporary, skill });
}

export function initSend() {
  HO_RE = /改代码|写代码|重构|脚本|bug|报错/i;
}
