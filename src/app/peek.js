// biome-ignore-all lint/suspicious/noFunctionAssign: 保留 #156 的 showPeek/hidePeek 原文，普通气泡优先的包装在文件末尾
import { askTmp, newChat } from "./conversation.js";
import { hoOpen, openConversationSkillDraft } from "./handoff.js";
import { hv } from "./hover.js";
import * as stage from "./stage.js";
import { $, body, mutable, PAD, S } from "./state.js";
import { toast } from "./toast.js";
import { showView } from "./views.js";
import { expand, fitNow, focusAsk, monitorArea, reshape, winPos } from "./window.js";

export let PEEK_W, PEEK_H, peekTimer, peekBox, peekFull, peekGo, moreDd, moreBtn;

let showing = null;

// 点小泡时要回到的对话（后台任务的提示）
export async function showPeek(text, err, go) {
  const t = String(text).replace(/\s+/g, " ").trim();
  if (!t || S.open || mutable.morphing || peekBox || hv.shown) return;
  peekFull = err && t.length > 20 ? t : "";
  peekGo = go || null;
  showing = growPeek(t);
  return showing;
}

async function growPeek(t) {
  mutable.morphing = true;
  try {
    const p = await winPos(),
      a = await monitorArea();
    const toL = p.x + mutable.SMALL / 2 > a.x + a.w / 2,
      below = p.y - PEEK_H < a.y + 8;
    const w = mutable.SMALL + PEEK_W,
      h = mutable.SMALL + PEEK_H;
    const x = toL ? p.x - PEEK_W : p.x,
      y = below ? p.y : p.y - PEEK_H;
    peekBox = { p, toL, below, take: takePeek, relayout: clearPeekLayout };
    const el = $("#peek");
    el.textContent = t.length <= 20 ? t : t.slice(0, 20) + "…";
    await reshape(w, h, x, y, toL || !below, () => {
      // 小球留在原来的位置：窗口往哪边长，小球就靠哪边
      body.classList.add("peeking");
      $("#app").style.padding =
        `${below ? PAD : PAD + PEEK_H}px ${toL ? PAD : PAD + PEEK_W}px ${below ? PAD + PEEK_H : PAD}px ${toL ? PAD + PEEK_W : PAD}px`;
      el.style.left = toL ? "auto" : mutable.SMALL - 4 + "px";
      el.style.right = toL ? mutable.SMALL - 4 + "px" : "auto";
      el.style.top = below ? mutable.SMALL - 4 + "px" : "auto";
      el.style.bottom = below ? "auto" : mutable.SMALL - 4 + "px";
      el.style.borderRadius = below
        ? toL
          ? "14px 4px 14px 14px"
          : "4px 14px 14px 14px"
        : toL
          ? "14px 14px 4px 14px"
          : "14px 14px 14px 4px";
      el.style.transformOrigin = (toL ? "100% " : "0 ") + (below ? "0" : "100%");
    });
    el.classList.add("on");
  } finally {
    mutable.morphing = false;
    showing = null;
  }
  clearTimeout(peekTimer);
  peekTimer = setTimeout(hidePeek, 6000);
}

// 从小泡直接换到展开版面：直到挪窗那一帧才撤 padding，球一直留在原锚点。
// 作废正在等 220ms 淡出的那次 hidePeek，不能让它晚些时候把窗口缩回去。
function takePeek() {
  const box = peekBox;
  if (!box || mutable.morphing) return null;
  clearTimeout(peekTimer);
  // 窗口即将变高，不能让定位在 bottom 的小泡跟着跑到底部。
  const el = $("#peek");
  el.style.top = `${el.offsetTop}px`;
  el.style.bottom = "auto";
  el.classList.remove("on");
  peekBox = null;
  return box;
}

function clearPeekLayout() {
  body.classList.remove("peeking");
  $("#app").style.padding = "";
}

export async function hidePeek() {
  // 窗口可能已经变大但还没定位完；等本次扩窗结束，再收起它。
  if (showing) await showing;
  clearTimeout(peekTimer);
  if (!peekBox) return;
  // 自动收起与快捷键可能重叠：复用正在进行的缩窗，不能让第二次收起因 morphing 提前返回。
  if (!peekBox.hiding) peekBox.hiding = shrinkPeek(peekBox);
  return peekBox.hiding;
}

async function shrinkPeek(box) {
  $("#peek").classList.remove("on");
  await new Promise((r) => setTimeout(r, 220));
  if (peekBox !== box) return;
  if (S.open || mutable.morphing) {
    peekBox = null;
    return;
  } // 已经点开了：展开会自己排版
  mutable.morphing = true;
  try {
    await reshape(mutable.SMALL, mutable.SMALL, box.p.x, box.p.y, box.toL || !box.below, clearPeekLayout);
  } finally {
    mutable.morphing = false;
    peekBox = null;
  }
}

/* ───────── 待确认气泡（原型 design-reference/index.html:3196-3214 的 sticky x-pkc） ─────────
   常驻在球上方，不自动消失；当前对话有待确认先显示它，否则显示最新一条。普通气泡优先，不让位；
   内容只放安全摘要（最多 60 字，换行后最多 3 行），点击回到对应的待确认对话，不弹出完整说明。 */
const PENDING_W = 300,
  PENDING_H = 88,
  PENDING_MAX = 60;
let pendingWanted = null, // 期望显示的 { text, go }
  pendingShown = null, // 当前正在显示的待确认请求
  pendingRetry = 0,
  pendingRetries = 0;

function pendingText(desc) {
  const raw = String(desc ?? "")
    .replace(/\s+/g, " ")
    .trim();
  const s = "需要你确认：" + raw;
  const chars = Array.from(s);
  return chars.length <= PENDING_MAX ? s : chars.slice(0, PENDING_MAX).join("") + "…";
}

function cancelPendingRetry() {
  clearTimeout(pendingRetry);
  pendingRetry = 0;
  pendingRetries = 0;
}

function cleanupPendingShown() {
  pendingShown = null;
  const el = $("#peek");
  if (el) el.classList.remove("x-pkc");
}

function pendingIsShowing() {
  return !!pendingShown || peekBox?.kind === "pending";
}

export function pendingPeekBusy() {
  return !!(pendingShown && showing) || !!(peekBox?.kind === "pending" && peekBox.hiding);
}

export function dismissPendingPeek() {
  pendingWanted = null;
  cancelPendingRetry();
}

// 展开时 takePeek 已把待确认小泡从 peekBox 拿走，清掉它的样式和状态。
export function releasePendingPeek() {
  cleanupPendingShown();
}

async function growPending(req) {
  mutable.morphing = true;
  try {
    const p = await winPos(),
      a = await monitorArea();
    const toL = p.x + mutable.SMALL / 2 > a.x + a.w / 2,
      below = p.y - PENDING_H < a.y + 8;
    const w = mutable.SMALL + PENDING_W,
      h = mutable.SMALL + PENDING_H;
    const x = toL ? p.x - PENDING_W : p.x,
      y = below ? p.y : p.y - PENDING_H;
    const el = $("#peek");
    el.classList.add("x-pkc");
    el.textContent = req.text;
    const box = { p, toL, below, take: takePeek, relayout: clearPeekLayout, kind: "pending", req };
    peekBox = box;
    await reshape(w, h, x, y, toL || !below, () => {
      body.classList.add("peeking");
      $("#app").style.padding =
        `${below ? PAD : PAD + PENDING_H}px ${toL ? PAD : PAD + PENDING_W}px ${below ? PAD + PENDING_H : PAD}px ${toL ? PAD + PENDING_W : PAD}px`;
      el.style.left = toL ? "auto" : mutable.SMALL - 4 + "px";
      el.style.right = toL ? mutable.SMALL - 4 + "px" : "auto";
      el.style.top = below ? mutable.SMALL - 4 + "px" : "auto";
      el.style.bottom = below ? "auto" : mutable.SMALL - 4 + "px";
      el.style.borderRadius = below
        ? toL
          ? "14px 4px 14px 14px"
          : "4px 14px 14px 14px"
        : toL
          ? "14px 14px 4px 14px"
          : "14px 14px 14px 4px";
      el.style.transformOrigin = (toL ? "100% " : "0 ") + (below ? "0" : "100%");
    });
    const wanted = pendingWanted;
    if (!wanted) return; // 扩窗途中被清掉：等 hidePeek 收回去
    if (wanted !== req) {
      pendingShown = wanted;
      box.req = wanted;
      peekGo = wanted.go || null;
      peekFull = "";
      el.textContent = wanted.text;
      stage.schedule();
    }
    el.classList.add("on");
    clearTimeout(peekTimer);
    peekTimer = 0;
  } catch {
    if (pendingShown === req) cleanupPendingShown();
  } finally {
    mutable.morphing = false;
    showing = null;
  }
}

function showPendingNow(req) {
  if (!req || S.open || mutable.morphing || peekBox || hv.shown || showing) return;
  cancelPendingRetry();
  peekFull = "";
  peekGo = req.go || null;
  pendingShown = req;
  showing = growPending(req);
}

function flushPending() {
  if (!pendingWanted) return;
  if (S.open) return;
  if (hv.shown) {
    queuePendingRetry();
    return;
  }
  if (showing) {
    queuePendingRetry();
    return;
  }
  if (peekBox) {
    if (peekBox.kind !== "pending" || peekBox.hiding || !pendingShown) return; // 普通气泡/收起中：等它结束
    if (pendingShown !== pendingWanted) {
      peekBox.req = pendingWanted;
      pendingShown = pendingWanted;
      peekGo = pendingWanted.go || null;
      peekFull = "";
      const el = $("#peek");
      el.textContent = pendingWanted.text;
      stage.schedule();
    }
    return;
  }
  if (mutable.morphing) {
    queuePendingRetry();
    return;
  }
  showPendingNow(pendingWanted);
}

function queuePendingRetry() {
  if (pendingRetry || pendingRetries >= 80) return;
  pendingRetry = setTimeout(() => {
    pendingRetry = 0;
    pendingRetries++;
    flushPending();
  }, 120);
}

export function syncPendingPeek(desc, go) {
  if (S.open) {
    dismissPendingPeek();
    return Promise.resolve();
  }
  const text = pendingText(desc);
  if (!text) return clearPendingPeek();
  const next = { text, go: go || null };
  if (!pendingWanted || pendingWanted.text !== next.text || pendingWanted.go !== next.go) pendingWanted = next;
  flushPending();
  return showing || Promise.resolve();
}

export function syncPendingCards(cards, currentConv) {
  if (S.open) {
    dismissPendingPeek();
    if (pendingIsShowing()) return hidePeek();
    return Promise.resolve();
  }
  let cur = null,
    latest = null;
  if (cards) {
    for (const p of cards.values()) {
      latest = p;
      if (p.conv === currentConv) cur = p;
    }
  }
  const p = cur || latest;
  if (!p) return clearPendingPeek();
  return syncPendingPeek(p.desc, p.go);
}

export function clearPendingPeek() {
  pendingWanted = null;
  cancelPendingRetry();
  if (pendingIsShowing()) return hidePeek();
  return Promise.resolve();
}

export function setPin(v) {
  S.pinned = v;
  $("#pinMark").hidden = !v;
  moreDd.querySelector("[data-cm=pin]").setAttribute("aria-checked", v);
  toast(v ? "已钉住，点别处不会收起" : "取消钉住");
}

// 原型 cmOpen（design-reference/index.html:6580）：按视口翻转。两边都不够时只滚菜单。
// 用 scrollHeight 取完整高度，不让上一次的限高影响翻转；缩放动效不参与布局和小窗裁切。
export function placeMore() {
  const b = moreBtn.getBoundingClientRect();
  if (!b.height || !S.card) {
    moreOpen(false);
    return null;
  }
  const above = b.top - 6 - 8,
    below = innerHeight - 8 - b.bottom - 6,
    full = moreDd.scrollHeight,
    up = below < full && above > below,
    height = Math.min(full, Math.max(0, up ? above : below)),
    width = moreDd.offsetWidth,
    left = Math.max(8, Math.min(b.right - width, innerWidth - width - 8)),
    top = up ? b.top - 6 - height : b.bottom + 6;
  // 舞台的 body 是平移过的虚拟窗口；只有写 CSS 时才换回局部坐标。
  const p = stage.local({ x: left, y: top });
  moreDd.style.left = `${p.x}px`;
  moreDd.style.top = `${p.y}px`;
  moreDd.style.maxHeight = `${height}px`;
  moreDd.style.transformOrigin = up ? "100% 100%" : "100% 0";
  return { top, bottom: top + height };
}

export function moreOpen(v) {
  if (moreDd.classList.contains("on") === v) return;
  moreDd.classList.toggle("on", v);
  moreBtn.setAttribute("aria-expanded", v);
  if (v) {
    moreDd.classList.add("present");
    fitNow();
    moreDd.scrollTop = 0;
    moreDd.querySelector("button").focus({ preventScroll: true });
  } else {
    // 立刻放开点击，淡出结束才收回额外的原生可见区域。
    Promise.allSettled(moreDd.getAnimations().map((a) => a.finished)).then(() => {
      if (moreDd.classList.contains("on")) return;
      moreDd.classList.remove("present");
      fitNow();
    });
  }
}

export function initPeek() {
  /* ───────── 气泡：卡片收起时回复完成，在小球旁冒一句（取自参考版本） ─────────
     收起时窗口只有小球那么大，放不下气泡：冒泡时临时把窗口扩大，小球留在原地，消失后再缩回。 */
  PEEK_W = 260;
  PEEK_H = 60;
  peekTimer = 0;
  peekBox = null;
  // err：出错提示。小泡只放得下 20 个字，点开后把整句（去哪设置）完整显示出来
  peekFull = "";
  peekGo = null;
  $("#peek").onclick = async () => {
    const box = peekBox;
    const pendingClick = box?.kind === "pending";
    clearTimeout(peekTimer);
    $("#peek").classList.remove("on");
    if (pendingClick) {
      dismissPendingPeek();
      cleanupPendingShown();
    }
    // 无自定义操作时 expand 自己接手小泡，不要先缩一次窗。
    if (box && peekGo) {
      mutable.morphing = true;
      try {
        await reshape(mutable.SMALL, mutable.SMALL, box.p.x, box.p.y, box.toL || !box.below, clearPeekLayout);
      } finally {
        mutable.morphing = false;
        peekBox = null;
      }
    }
    const full = peekFull,
      go = peekGo;
    peekFull = "";
    peekGo = null;
    if (go) go();
    else await expand("chat");
    if (full) toast(full);
  };
  $("#newBtn").onclick = () => {
    newChat();
    showView("chat");
    focusAsk();
  };
  $("#histBtn").onclick = () => showView($("#vHist").hidden ? "hist" : "chat");
  // 「⋯」下拉（照原型 chatMoreDd）：钉住。钉住后标题旁出现实心图钉，点它取消
  moreDd = $("#moreDd");
  moreBtn = $("#moreBtn");
  addEventListener("resize", () => moreOpen(false));
  moreBtn.onclick = (e) => {
    e.stopPropagation();
    moreOpen(!moreDd.classList.contains("on"));
  };
  moreDd.addEventListener("click", (e) => {
    const b = e.target.closest("[data-cm]");
    if (!b) return;
    moreOpen(false);
    if (b.dataset.cm === "pin") setPin(!S.pinned);
    if (b.dataset.cm === "tmp") askTmp(!S.conv.tmp);
    if (b.dataset.cm === "ho") hoOpen();
    if (b.dataset.cm === "skill") openConversationSkillDraft(moreBtn);
  });
}

// 普通气泡优先：待确认气泡让出位置；普通气泡消失后待确认气泡再回来。
// 用包装保持 08ada83 / #156 的 showPeek / hidePeek 竞态修复原文不动，合并时可直接复用。
const baseShowPeek = showPeek;
const baseHidePeek = hidePeek;

showPeek = async (text, err, go) => {
  if (pendingIsShowing()) {
    try {
      await baseHidePeek();
    } finally {
      cleanupPendingShown();
    }
  }
  const el = $("#peek");
  if (el) el.classList.remove("x-pkc");
  return baseShowPeek(text, err, go);
};

hidePeek = async () => {
  const wasPending = pendingIsShowing();
  try {
    await baseHidePeek();
  } finally {
    if (wasPending) cleanupPendingShown();
    if (!S.open && pendingWanted) flushPending();
  }
};
