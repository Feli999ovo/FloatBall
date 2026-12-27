import { isScreenPermission } from "../error-message.js";
import { activeShare, renderAttach, sharePermission } from "./attach.js";
import { run } from "./chat.js";
import { addUserBubble, askHistory, saveMsg, scrollEnd } from "./conversation.js";
import { autosize } from "./input.js";
import { buildContent, historyText } from "./receipt.js";
import { $, ask, invoke, mutable, S } from "./state.js";
import { toast, toastErr } from "./toast.js";
import { showView } from "./views.js";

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

export function submitPrompt(conv, { text, attach, shared, plan, temporary, onDone }) {
  const shown = shared ? [...attach, shared] : attach;
  addUserBubble(text, shown, conv);
  conv.msgs.push({ role: "user", content: buildContent(text, attach) });
  saveMsg(conv, "user", historyText(text, shown)).catch(() => {});
  if (!temporary && !conv.tmp && !conv.tmpChanging && text) {
    askHistory.unshift(text);
    askHistory.length = Math.min(askHistory.length, 50);
    mutable.historyIndex = -1;
    try {
      localStorage.setItem("fb.askHistory", JSON.stringify(askHistory));
    } catch {}
  }
  if (conv.msgs.length === 1) {
    conv.title = text.slice(0, 24) || attach.find((a) => a.label)?.label || "截图提问";
    if (conv === S.conv) $("#title").textContent = conv.title;
  }
  run(shared ? buildContent(text, shown) : undefined, conv, plan, [], null, onDone);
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
  c.attach = [];
  ask.value = "";
  autosize();
  renderAttach();
  mutable.historyIndex = -1;
  dispatchPrompt(c, { text, attach, shared, skippedShare, plan, temporary });
}

export function initSend() {
  HO_RE = /改代码|写代码|重构|脚本|bug|报错/i;
}
