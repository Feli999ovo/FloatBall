import { errorMessage, isScreenPermission } from "../error-message.js";
import { msgsEl } from "./appearance.js";
import { ASK_PH, PLAN_PH, scrollEnd, TMP_PH, updateEmpty } from "./conversation.js";
import { feedLeave, feedOver, feedRestore, feedSwallow } from "./feed.js";
import { feedLook, mood, swallowFx } from "./orb.js";
import { hidePeek, peekBox, showPeek } from "./peek.js";
import { sendExplicit } from "./send.js";
import { capStop, syncCap } from "./sharecap.js";
import * as stage from "./stage.js";
import { $, appWin, ask, chatTitle, invoke, listen, orb, S, T } from "./state.js";
import { toast, toastErr } from "./toast.js";
import { showView } from "./views.js";
import { collapse, expand, focusAsk } from "./window.js";

// 原型截屏提问「问问它」之后输入框的提示语
const SHOT_PH = "问点什么…关于这张截图";
const FILE_PH = "拿它做什么？";

export let SHARE_MS, sharingConvs, shareList, shareStatus, shareSettings, sharePicker;

/* ───────── 附件：截图、拖进来的文件 ───────── */
function removeAttach(conv, a) {
  conv.attach = conv.attach.filter((item) => item !== a);
  if (conv === S.conv) renderAttach();
}

export function renderAttach() {
  const conv = S.conv;
  const box = $("#attach");
  box.innerHTML = "";
  let chips = 0;
  for (const a of conv.attach) {
    // 截屏提问的截图不占胶囊（288 宽放不下）：照原型 afterShot 放进对话里，等你写问题（见 shotStage）
    if (a.kind === "image" && a.label) continue;
    chips++;
    const c = document.createElement("div");
    c.className = "chip";
    if (a.kind === "image") {
      const im = document.createElement("img");
      im.src = a.url;
      im.alt = "截图";
      c.appendChild(im);
    }
    const sp = document.createElement("span");
    sp.textContent = a.kind === "image" ? "截图" : a.name;
    c.appendChild(sp);
    const x = document.createElement("button");
    x.type = "button";
    x.textContent = "×";
    x.setAttribute("aria-label", "移除");
    x.onclick = () => removeAttach(conv, a);
    c.appendChild(x);
    box.appendChild(c);
  }
  box.hidden = chips === 0;
  const shot = conv.attach.find((a) => a.kind === "image" && a.label);
  shotStage(conv, shot);
  if (conv.attach.some((a) => a.kind === "file")) ask.placeholder = FILE_PH;
  else if (shot) ask.placeholder = SHOT_PH;
  else if (conv.plan) ask.placeholder = PLAN_PH;
  else ask.placeholder = conv.tmp ? TMP_PH : ASK_PH;
}

// 截图小卡（原型 shotChip）先摆在对话末尾，发出问题时换成带问题的那条消息；× 不要这张截图
function shotStage(conv, a) {
  msgsEl.querySelector(".m.user.stage")?.remove();
  // 卡片标题照原型 syncChat：截图等着提问时标题就是「截图 宽×高」/ 窗口标题（不是「新对话」），× 不要了回到原标题
  if (!conv.msgs.length) $("#title").textContent = a ? chatTitle(a.head || a.label) : conv.title;
  if (a) {
    const el = document.createElement("div"),
      c = document.createElement("span"),
      q = document.createElement("span"),
      im = document.createElement("img"),
      t = document.createElement("span"),
      x = document.createElement("button");
    el.className = "m user stage";
    c.className = "x-grab-q";
    q.className = "x-grab-qi";
    im.src = a.url;
    im.alt = "";
    t.textContent = a.label;
    c.title = a.label;
    x.type = "button";
    x.className = "x-grab-x";
    x.textContent = "×";
    x.setAttribute("aria-label", "不要这张截图");
    x.onclick = () => removeAttach(conv, a);
    q.appendChild(im);
    c.append(q, t, x);
    el.appendChild(c);
    msgsEl.appendChild(el);
    scrollEnd();
  }
  updateEmpty();
}

function imageRequest() {
  const conv = S.conv;
  return { conv, previousImage: conv.attach.find((a) => a.kind === "image") };
}

function attachImage({ conv, previousImage }, image) {
  // 等截图时可以继续编辑：别盖掉另一张截图，也别恢复已经移除/发出的那张。
  if (conv.attach.find((a) => a.kind === "image") !== previousImage) return false;
  conv.attach = [...conv.attach.filter((a) => a.kind !== "image"), image];
  if (conv === S.conv) renderAttach();
  return true;
}

function warnVision() {
  if (S.cfg?.lead_vision === false) toast("当前模型设置为不支持图片，截图不会发给它（设置里可改）");
}

let grabRequest = null,
  grabStarting = false;

// 截屏提问（原型 openGrab）：先收成小球（原型 grabPrep），Rust 截屏，铺满屏幕的选区窗口里框选，球留在遮罩下面一起变暗；
// 选好后缩略图飞进小球（grab:feed 时张嘴），飞完发 grab:done 回来（见 initAttach）
export async function startGrab() {
  // grab:done 不带请求编号，必须等选区明确完成、取消或失败才能受理下一次。
  if (S.sending || grabStarting || grabRequest) return;
  const request = imageRequest();
  grabStarting = true;
  try {
    // 无舞台时 grab_start 直接读窗口中心，须等回复泡淡出并缩回小球。
    await hidePeek();
    if (S.open) await collapse();
    if (stage.host) await stage.settled();
    // 准备期间只锁住重入，不能把旧选区迟到的结果交给尚未启动的新请求。
    grabRequest = request;
    await invoke("grab_start");
  } catch (e) {
    if (grabRequest === request) grabRequest = null;
    if (request.conv === S.conv && isScreenPermission(e)) await sharePermission();
    else {
      if (request.conv === S.conv) await expand("chat");
      toastErr(e);
    }
  } finally {
    grabStarting = false;
  }
}

let swallowing = null,
  swallowAt = null;
// 选区选好了：截图放进输入框（标签「截图 宽×高」，单击窗口时是「窗口 · 标题」）。
// 问问它：等你写问题；提取文字 / 翻译：直接发出去（原型 afterShot）
async function grabDone({ url, act, w, h, title, fly }) {
  const request = grabRequest;
  grabRequest = null;
  if (!request) return;
  const { conv } = request;
  const label = title ? "窗口 · " + title : `截图 ${w}×${h}`;
  // 吞下去了：等大口吞、消化、打嗝放完再打开对话（原型 afterShot 在 swallow 开始后 1950 毫秒）
  if (fly) {
    const t0 = swallowAt || performance.now();
    const animation = swallowing;
    swallowing = swallowAt = null;
    await animation;
    await new Promise((r) => setTimeout(r, Math.max(0, 1950 - (performance.now() - t0))));
  }
  // head：卡片标题（原型 afterShot 的 um.title）——截屏是「截图 宽×高」，单击窗口是窗口标题本身
  const image = { kind: "image", url, label, head: title || `截图 ${w}×${h}` };
  if (act === "ocr" || act === "tr") {
    if (conv === S.conv) await expand("chat");
    if (conv !== S.conv) {
      const msg = "已切换对话，未发送截图提问";
      if (S.open) toast(msg);
      else showPeek(msg, false);
      return;
    }
    warnVision(); // 实际裁掉不支持的图片仍由 chat 的模型能力检查负责
    sendExplicit(conv, act === "ocr" ? "提取文字" : "翻译成英文", [image]);
    return;
  }
  if (!attachImage(request, image) || conv !== S.conv) return;
  await expand("chat");
  if (conv !== S.conv) return;
  warnVision();
  // 原型 afterShot 只聚焦输入框、不改状态：胶囊左侧是待机的点 / 眼，聆听声波只在按住说话时出现（审计 s18b）。
  // 截屏飞入没走完吞咽（没有 fly）时留下的「吃」表情收回待机
  if (/\bs-(feed|listen)\b/.test(orb.className)) mood("idle");
  ask.focus();
}

export async function captureAsk(command = "capture_screen") {
  if (command === "capture_screen") return startGrab();
  if (S.sending) return;
  const request = imageRequest();
  const { conv } = request;
  try {
    mood("think");
    const url = await invoke(command);
    const added = attachImage(request, { kind: "image", url });
    if (conv !== S.conv) return;
    if (added) await expand("chat");
    if (conv !== S.conv) return;
    mood("idle");
    if (!added) return;
    warnVision();
    ask.focus();
  } catch (e) {
    if (conv === S.conv && isScreenPermission(e)) await sharePermission();
    else {
      if (conv === S.conv) await expand("chat");
      toastErr(e);
    }
  }
}

export function activeShare(conv) {
  const share = sharingConvs.get(conv);
  return share && share.until > Date.now() ? share : null;
}

export function syncShare() {
  const share = activeShare(S.conv);
  orb.classList.toggle("sharing", [...sharingConvs.keys()].some(activeShare));
  $("#shareBanner").hidden = !share || $("#vChat").hidden;
  $("#shareName").textContent = share ? (share.paused ? "已暂停：" : "正在共享：") + share.title : "";
  syncCap();
}

// 共享了多久（照原型药丸上的「共享中 · 备忘录 0:12」）：暂停期间不走
export function shareElapsed(share) {
  return SHARE_MS - (share.paused ? share.left : share.until - Date.now());
}

// 暂停 / 继续（照原型 shPause）：暂停时提问不截图、自动提问停下、10 分钟的计时也停住，继续后接着算
export function pauseShare(conv) {
  const share = sharingConvs.get(conv);
  if (!share) return;
  share.epoch++; // 即使立刻恢复，暂停前发起的截图也不能再附上。
  if (share.paused) {
    share.paused = false;
    share.until = Date.now() + share.left;
    share.timer = setTimeout(() => stopSharing(conv, true), share.left);
  } else {
    clearTimeout(share.timer);
    share.left = Math.max(0, share.until - Date.now());
    share.until = Infinity;
    share.paused = true;
  }
  syncShare();
}

export function startSharing(conv, source) {
  clearTimeout(sharingConvs.get(conv)?.timer);
  const timer = setTimeout(() => stopSharing(conv, true), SHARE_MS);
  sharingConvs.set(conv, {
    target: source.target,
    title: source.title,
    until: Date.now() + SHARE_MS,
    timer,
    paused: false,
    epoch: 0,
    left: 0,
    mode: "ask", // 每次开始共享默认关闭自动提问（ask = 我问才看；不记住上一次开启状态）
    instr: "",
    autoAsks: 0,
    autoCny: 0,
    autoTokens: 0,
    autoHasCost: false,
    autoUnpriced: false,
  });
  syncShare();
}

export function stopSharing(conv, expired = false) {
  clearTimeout(sharingConvs.get(conv)?.timer);
  capStop(conv);
  sharingConvs.delete(conv);
  syncShare();
  if (!expired) toast("已停止共享");
  else if (S.open) toast("共享已满 10 分钟，已自动结束");
  else if (!peekBox) showPeek("共享已满 10 分钟，已自动结束", false);
}

export function closeShareView() {
  sharePicker++;
  shareList.replaceChildren();
  showView("chat");
  focusAsk();
}

export function showSharePermission() {
  shareList.replaceChildren();
  shareStatus.textContent =
    "请在系统设置 → 隐私与安全性 → 屏幕与系统录音（旧版 macOS 叫屏幕录制）中允许悬浮球，然后重启应用。";
  shareSettings.hidden = false;
  shareSettings.focus();
}

export async function sharePermission() {
  await expand("share");
  showSharePermission();
}

export async function toggleShare() {
  const conv = S.conv;
  if (activeShare(conv)) {
    stopSharing(conv);
    return;
  }
  if (!$("#vShare").hidden) {
    closeShareView();
    return;
  }
  const request = ++sharePicker;
  await expand("share");
  await appWin.setFocus();
  const visible = () => sharePicker === request && S.open && conv === S.conv && !$("#vShare").hidden;
  if (!visible()) return;
  shareSettings.hidden = true;
  shareList.replaceChildren();
  shareStatus.textContent = "正在查找可共享的窗口和屏幕";
  $("#shareCancel").focus();
  try {
    const sources = await invoke("share_sources");
    if (!visible()) return;
    shareStatus.textContent = sources.length
      ? "默认我问才看（提问时截一张），可在胶囊里开启自动提问；10 分钟后自动停止。"
      : "没有找到可共享的窗口或屏幕";
    for (const source of sources) {
      const b = document.createElement("button");
      b.type = "button";
      b.title = source.title;
      if (source.thumbnail) {
        const img = document.createElement("img");
        img.alt = "";
        img.src = source.thumbnail;
        b.appendChild(img);
      }
      const title = document.createElement("span");
      title.textContent = source.title;
      b.appendChild(title);
      b.onclick = () => {
        if (!visible()) return;
        startSharing(conv, source);
        shareList.replaceChildren();
        closeShareView();
      };
      shareList.appendChild(b);
    }
    shareList.querySelector("button")?.focus();
  } catch (e) {
    if (!visible()) return;
    if (isScreenPermission(e)) showSharePermission();
    else shareStatus.textContent = errorMessage(e);
  }
}

// 拖放事件的位置是窗口里的物理像素，换成 CSS 像素
function dropPos(p) {
  const r = devicePixelRatio || 1;
  return p.position ? { x: p.position.x / r, y: p.position.y / r } : null;
}

async function onDrop(p) {
  const pos = dropPos(p);
  if (!stage.acceptsDrop(pos)) return feedLeave();
  if (p.type === "enter" || p.type === "over") return feedOver(stage.local(pos));
  if (p.type === "leave") return feedLeave();
  if (p.type !== "drop") return;
  const conv = S.conv;
  // 吞一口的动画和读文件一起开始；动画放完再把文件放进附件（读文件、附件、展开对话和以前一样）
  const local = stage.local(pos);
  // A native target can first become eligible at drop. Arm the same busy gate for
  // this path too, so a duplicate WebView/OLE delivery cannot enqueue twice.
  if (stage.host) feedOver(local);
  let opening;
  const swallowed = feedSwallow(local, new Promise((r) => (opening = r)));
  if (!swallowed) return; // 正在吞上一个：重复的事件
  const read = [];
  for (const path of p.paths || []) {
    try {
      const { name, text } = await invoke("read_text_file", { path });
      read.push({ kind: "file", name, text });
    } catch (err) {
      toastErr(err);
    }
  }
  opening(read.length > 0 && conv === S.conv && !S.open); // 要展开：吞完不缩回窗口，直接从方块展开（少藏一次）
  const from = await swallowed;
  try {
    if (read.length) conv.attach = [...conv.attach, ...read];
    if (conv !== S.conv) return;
    if (!read.length) {
      mood("idle");
      return;
    }
    renderAttach();
    mood("done", 1200);
    await expand("chat", from);
  } finally {
    await feedRestore(from); // 展开没用上方块（被别的动画挡住等）：照常缩回小球
  }
}

export function initAttach() {
  listen("grab:done", ({ payload }) => grabDone(payload));
  listen("grab:cancelled", () => {
    grabRequest = null;
  });
  listen("grab:error", ({ payload }) => {
    grabRequest = null;
    const msg = payload?.message || "截屏失败，请重试";
    if (S.open) toast(msg);
    else showPeek(msg, true);
  });
  // 缩略图正飞过来：变大睁圆眼等着（原型 startFeed），眼睛跟着缩略图（选区窗口每帧发它离球心多远）；
  // 换成小卡片往球心飞时开始吞（原型 swallow）
  listen("grab:feed", () => mood("feed"));
  listen("grab:look", ({ payload }) => orb.className.includes("s-feed") && feedLook(payload));
  listen("grab:swallow", () => {
    swallowAt = performance.now();
    swallowing = swallowFx();
  });
  SHARE_MS = 10 * 60 * 1000;
  sharingConvs = new Map();
  shareList = $("#shareList");
  shareStatus = $("#shareStatus");
  shareSettings = $("#shareSettings");
  sharePicker = 0;
  $("#shareCancel").onclick = closeShareView;
  $("#shareStop").onclick = () => stopSharing(S.conv);
  shareSettings.onclick = () => invoke("open_screen_privacy").catch(toastErr);
  // 拖文件进来：macOS 走 Tauri 自带的拖放事件；Windows 上 Tauri 的接不住，程序自己挂 OLE 拖放发 filedrop（src-tauri/src/filedrop.rs），载荷同形
  T.webview.getCurrentWebview().onDragDropEvent((e) => onDrop(e.payload));
  listen("filedrop", (e) => onDrop(e.payload));
}
