// 共享控制胶囊（照原型 shareToggle 的 .x-shpill「共享中 · 备忘录 0:12 | 我问才看 / 自动提问 | 暂停 | 停止」）。
// 收起时小球窗口只有球那么大，放不下胶囊：胶囊画在单独的透明小窗口 sharecap（sharecap.html）里，
// 这里（小球窗口）算它该在哪、把状态发过去，它点了什么再发回来。
// 位置照原型 shPlace：球旁离屏幕边远的一侧、垂直居中；悬停小泡 / 回复气泡弹出时让到球下方（贴底时上方）；
// 卡片展开时到屏幕上方中间。小球拖动时胶囊跟着走（原型是 transform .28s 的过渡，这里按同一条曲线挪窗口）。
// 停止时胶囊缩进球心（380ms）。眼睛每 5.2 秒瞥一眼被共享的内容（1.5 秒）。
// 「自动提问」：每 1.5 秒看一眼共享的内容（Rust share_probe：缩成 32×18 的灰度，不编码、不外传），
// 画面变了并且停稳了，就按你写的指令自动问一次（截一张，和手动提问同一条路）；最多 5 秒一次。
import { msgsEl } from "./appearance.js";
import { activeShare, pauseShare, shareElapsed, sharingConvs, stopSharing } from "./attach.js";
import { run } from "./chat.js";
import { addUserBubble, askHistory, saveMsg } from "./conversation.js";
import { hv } from "./hover.js";
import { mood } from "./orb.js";
import { peekBox, showPeek } from "./peek.js";
import { buildContent, historyText } from "./receipt.js";
import {
  AUTO_LIMIT,
  AUTO_MAX_OUTPUT_TOKENS,
  AUTO_SHARE_MARKER,
  checkAutoReady,
  createAutoBudget,
  remainingBeforeAsk,
  reserveAutoAsk,
  settleAutoAsk,
  stopAuto,
} from "./share-budget.js";
import * as stage from "./stage.js";
import { $, appWin, chatTitle, invoke, LogicalPosition, LogicalSize, mutable, orb, orbScale, S, T } from "./state.js";
import { toast } from "./toast.js";
import { monitorArea, winPos } from "./window.js";

const LABEL = "sharecap";
const DEF_INSTR = "画面变了，看看有没有要提醒我的";
// 单次共享的自动提问硬上限（只累计自动提问触发的回答，不计用户手动提问）
// 严格金额模式：20 次 / ¥1；无价格或估算不可靠时在发送前拦截，不再用 100k Token 兜底。
export { AUTO_LIMIT };
const M = 36, // 窗口比胶囊大出的一圈，放得下 0 18px 44px 的影子
  NEAR = 8; // 朝小球那一边只留 8px，窗口的透明边不能盖到球上（会挡住点击和拖动）
// hark.css --ease-out: cubic-bezier(.23, 1, .32, 1)
const ease = bezier(0.23, 1, 0.32, 1);

export const cap = {
  conv: null, // 胶囊管的是哪个对话的共享
  share: null,
  binding: 0, // 每次换绑唯一；胶囊回报尺寸、就绪和按钮动作时带回来
  ready: false,
  frame: 0, // 窗口显示 / 退出的代次，不随原位换绑变化
  shown: false,
  visible: false,
  decorated: false,
  win: null,
  size: null, // 胶囊（和指令小浮窗）的大小，胶囊窗口量好发回来
  rect: null, // 胶囊窗口现在的位置大小（逻辑像素）
  sent: "", // 上一次发过去的状态（没变就不再发）
  tween: 0,
  poll: 0,
  tick: 0,
  probe: 0,
  run: 0, // 自动探测/截图在途时，暂停、停止或换绑会废掉这个代次
  glance: 0,
  bye: 0,
  byeTimer: 0,
};

function bezier(x1, y1, x2, y2) {
  const f = (a, b, t) => 3 * a * t * (1 - t) ** 2 + 3 * b * t * t * (1 - t) + t ** 3;
  return (x) => {
    let lo = 0,
      hi = 1,
      t = x;
    for (let i = 0; i < 20; i++) {
      t = (lo + hi) / 2;
      if (f(x1, x2, t) < x) lo = t;
      else hi = t;
    }
    return f(y1, y2, t);
  };
}

async function capWin() {
  if (cap.win) return cap.win;
  const W = T.window.Window;
  cap.win = W && W.getByLabel ? await W.getByLabel(LABEL) : null;
  return cap.win;
}

const emit = (name, payload) => T.event.emitTo(LABEL, name, payload).catch(() => {});

// 胶囊管哪个共享：当前对话在共享就管它，否则管别的还在共享的对话
function capConv(except = null) {
  if (S.conv !== except && activeShare(S.conv)) return S.conv;
  for (const c of sharingConvs.keys()) if (c !== except && activeShare(c)) return c;
  return null;
}

const fmt = (ms) => {
  const s = Math.max(0, Math.floor(ms / 1000));
  return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0");
};

// 原型药丸上只写应用的短名（「备忘录」「Safari」）：窗口标题「季度复盘 - 记事本」取最后一段
export const shortName = (title) => {
  const parts = String(title)
    .split(/\s+[-—–·|]\s+/)
    .map((x) => x.trim())
    .filter(Boolean);
  return parts.at(-1) || String(title);
};

function stateOf(share) {
  return {
    text: `${share.paused ? "已暂停" : "共享中"} · ${shortName(share.title)} ${fmt(shareElapsed(share))}`,
    title: share.title,
    paused: share.paused,
    mode: share.mode,
    instr: share.instr,
  };
}

function say(t, err = false) {
  if (S.open) toast(t);
  else showPeek(t, err);
}

function autoBudgetOf(share) {
  if (!share.autoBudget) share.autoBudget = createAutoBudget();
  return share.autoBudget;
}

// 和后端 Task::model 一样：Agent 开了自动省钱且库里有免 Key 本地模型时实际用它，否则用所选/默认模型。
function autoModel() {
  const cfg = S.cfg || {};
  const lead = (cfg.agents || [])[0] || {};
  const models = cfg.models || [];
  const cheap = lead.auto ? models.find((m) => m.no_key && m.tools !== false) : null;
  return cheap || models.find((m) => m.id === lead.model) || models.find((m) => m.id === cfg.default_model) || null;
}

function autoEstimateInput() {
  const cfg = S.cfg || {};
  const model = autoModel();
  const ctx = Number(model?.ctx);
  return {
    model,
    usdCny: Number(cfg.usd_cny),
    // 用模型明确支持的上下文上限做最坏输入上界；没有可靠 ctx 时由模块拦下，不伪造图片/上下文数字。
    contextTokens: Number.isFinite(ctx) && ctx > 0 ? ctx : undefined,
    maxOutputTokens: AUTO_MAX_OUTPUT_TOKENS,
    outputCapEnforced: true, // 后端自动路径会真正写入 max_tokens
    toolsEnabled: false, // 后端自动路径不带工具、不重试、不换备用模型
    retries: 0,
  };
}

function stopAutoMode(share, result) {
  const budget = autoBudgetOf(share);
  if (budget.stopped) share.mode = "ask";
  cap.sent = "";
  syncCap();
  if (result?.notice && result.reason) say(result.reason, true);
}

function recordAutoSettlement(conv, share, budget, id, info) {
  const result = settleAutoAsk(budget, id, info);
  if (sharingConvs.get(conv) !== share || result.stale) return;
  // info === null 是取消/出错（chat.js 只有正常 done 才传对象）；费用无法确认，保守计入后停止自动提问。
  if (info === null && !budget.stopped) {
    const stopped = stopAuto(budget, "cancelled", "自动提问已停：这次自动提问被取消或出错，无法确认费用");
    result.notice = result.notice || stopped.notice;
    result.reason = result.reason || stopped.reason;
  }
  if (result.notice && result.reason) say(result.reason, true);
  if (budget.stopped && share.mode !== "ask") {
    share.mode = "ask";
    cap.sent = "";
    syncCap();
  }
}

// 自动提问沿用 submitPrompt 的界面/历史流程，但请求里带 fb_auto_share 标记：
// 后端据此只对这条请求强制输出上限、禁用工具/重试/备用，并在真正发请求前复核最终 payload 费用。
function submitAutoPrompt(conv, share, budget, reserved, { text, shared, plan, temporary }) {
  const shown = [shared];
  addUserBubble(text, shown, conv);
  conv.msgs.push({ role: "user", content: buildContent(text, []) });
  if (!temporary && !conv.tmp && !conv.tmpChanging && text) {
    askHistory.unshift(text);
    askHistory.length = Math.min(askHistory.length, 50);
    mutable.historyIndex = -1;
    try {
      localStorage.setItem("fb.askHistory", JSON.stringify(askHistory));
    } catch {}
  }
  const first = conv.msgs.length === 1;
  if (first) {
    conv.title = chatTitle(text) || "截图提问";
    if (conv === S.conv) $("#title").textContent = conv.title;
  }
  saveMsg(conv, "user", historyText(text, shown), null, first ? conv.title : null).catch(() => {});
  const content = buildContent(text, shown);
  const marker = {
    type: AUTO_SHARE_MARKER,
    remaining_cny: remainingBeforeAsk(budget),
    max_output_tokens: AUTO_MAX_OUTPUT_TOKENS,
  };
  const marked = Array.isArray(content) ? [...content, marker] : [{ type: "text", text: content }, marker];
  run(marked, conv, plan, null, null, (info) => recordAutoSettlement(conv, share, budget, reserved.id, info));
}

export function syncCap() {
  const conv = capConv();
  const share = conv && activeShare(conv);
  if (!share) {
    stopProbe();
    cap.conv = cap.share = null;
    if (cap.shown && !cap.bye) hideCap();
    return;
  }
  if (cap.bye) {
    // 最后一条退场尚未结束时又开启共享：让旧动画、布局和兜底全部失效。
    cap.bye = 0;
    clearTimeout(cap.byeTimer);
    cap.frame++;
    cap.visible = false;
    cap.rect = null;
  }
  if (conv !== cap.conv || share !== cap.share) {
    stopProbe();
    cap.conv = conv;
    cap.share = share;
    cap.binding++;
    cap.ready = false;
    cap.size = null;
    cap.to = null;
    cancelAnimationFrame(cap.tween);
  }
  const st = { ...stateOf(share), binding: cap.binding };
  const key = JSON.stringify(st);
  // 事件发送成功不代表另一窗口已经监听。未就绪时随计时重发状态，不盲目开探测。
  if (!cap.ready || key !== cap.sent) {
    cap.sent = key;
    emit("cap:state", st);
  }
  if (!cap.shown) showCap();
  syncProbe();
}

async function showCap() {
  cap.shown = true;
  const frame = ++cap.frame;
  cap.rect = null;
  cap.pill = null;
  clearInterval(cap.tick);
  cap.tick = setInterval(syncCap, 1000); // 计时一秒走一格
  clearInterval(cap.poll);
  cap.poll = setInterval(place, 300); // 展开 / 收起 / 贴边 / 冒气泡都会挪小球：跟着量
  clearInterval(cap.glance);
  cap.glance = setInterval(glance, 5200);
  // 玻璃底：先截一次整块屏幕（胶囊还没出来），胶囊按自己的位置露出对应的那块；拖到别处也对得上
  const backdrop = async () => {
    const m = await T.window.currentMonitor();
    if (!m || cap.frame !== frame || cap.decorated) return null;
    const s = m.scaleFactor || 1;
    const url = await invoke("backdrop", {
      px: Math.round(m.position.x + m.size.width / 2),
      py: Math.round(m.position.y + m.size.height / 2),
      x: 0,
      y: 0,
      w: m.size.width,
      h: m.size.height,
    });
    return url ? { url, x: m.position.x / s, y: m.position.y / s, w: m.size.width / s, h: m.size.height / s } : null;
  };
  const bd = await Promise.race([backdrop().catch(() => null), new Promise((r) => setTimeout(() => r(null), 400))]);
  if (cap.frame !== frame) return;
  cap.decorated = true;
  emit("cap:show", { bd, tint: getComputedStyle(document.documentElement).getPropertyValue("--tint").trim() });
  place();
}

function hideCap() {
  cap.frame++;
  cap.shown = cap.visible = cap.ready = cap.decorated = false;
  clearInterval(cap.tick);
  clearInterval(cap.poll);
  clearInterval(cap.glance);
  cancelAnimationFrame(cap.tween);
  stopProbe();
  cap.sent = "";
  cap.win?.hide().catch(() => {});
}

function finishBye(binding) {
  if (!binding || cap.bye !== binding) return;
  if (capConv()) {
    syncCap();
    return;
  }
  cap.bye = 0;
  clearTimeout(cap.byeTimer);
  hideCap();
}

// attach.js 在删除记录前调用：仍有共享就让随后的 syncCap 原位换绑；最后一条才播放退场。
export async function capStop(conv) {
  if (!cap.visible || cap.bye || cap.conv !== conv || capConv(conv)) return;
  const binding = (cap.bye = cap.binding);
  cap.frame++;
  cap.ready = false;
  cancelAnimationFrame(cap.tween);
  stopProbe();
  cap.byeTimer = setTimeout(() => finishBye(binding), 520);
  const o = await orbRect(),
    r = cap.rect;
  if (cap.bye !== binding) return;
  if (!r || !o) {
    finishBye(binding);
    return;
  }
  // 窗口长到把球心包进来，胶囊才能一路缩进球里
  const x = Math.min(r.x, o.cx - 4),
    y = Math.min(r.y, o.cy - 4),
    w = Math.max(r.x + r.w, o.cx + 4) - x,
    h = Math.max(r.y + r.h, o.cy + 4) - y;
  emit("cap:bye", { binding, x, y, cx: o.cx, cy: o.cy });
  // 先改大小（左上角不动，胶囊不跳），再挪左上角：胶囊页面看着窗口挪了就把胶囊往回补
  await cap.win.setSize(new LogicalSize(w, h)).catch(() => {});
  if (cap.bye !== binding) return;
  await cap.win.setPosition(new LogicalPosition(x, y)).catch(() => {});
}

async function orbRect() {
  try {
    const p = stage.host ? stage.viewport() : await winPos(),
      r = orb.getBoundingClientRect();
    return {
      l: p.x + r.left,
      t: p.y + r.top,
      r: p.x + r.right,
      b: p.y + r.bottom,
      cx: p.x + r.left + r.width / 2,
      cy: p.y + r.top + r.height / 2,
    };
  } catch (_) {
    return null;
  }
}

const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const succeeded = (p) => p.then(() => true).catch(() => false);

let placing = false;
export async function place() {
  if (placing || !cap.shown || !cap.decorated || cap.bye || !cap.size) return;
  const { frame, binding } = cap;
  const current = () => cap.frame === frame && cap.binding === binding;
  placing = true;
  try {
    await placeCap(current, binding);
  } finally {
    placing = false;
  }
}

// 照原型 shPlace 算胶囊（和指令小浮窗）该放哪，再把透明窗口摆过去
async function placeCap(current, binding) {
  const o = await orbRect(),
    a = await monitorArea();
  if (!o || !current()) return;
  const { pw, ph, qw, qh } = cap.size;
  const H = a.y + a.h,
    top = a.y + 10;
  let px,
    py,
    side = "";
  if (S.open) {
    px = a.x + (a.w - pw) / 2;
    py = a.y + 14;
  } else if (hv.shown || peekBox) {
    px = o.cx - pw / 2;
    if (o.b + ph + 20 > H) {
      py = o.t - ph - 10;
      side = "b";
    } else {
      py = o.b + 10;
      side = "t";
    }
  } else {
    const right = o.cx < a.x + a.w / 2;
    px = right ? o.r + 10 : o.l - 10 - pw;
    py = o.cy - ph / 2;
    side = right ? "l" : "r";
    if (px < a.x + 8 || px + pw > a.x + a.w - 8) {
      px = o.cx - pw / 2;
      const upR = o.t - 10 - top,
        dnR = H - 8 - (o.b + 10);
      if (dnR >= ph && (dnR >= upR || upR < ph)) {
        py = o.b + 10;
        side = "t";
      } else {
        py = o.t - 10 - ph;
        side = "b";
      }
    }
  }
  px = clamp(px, a.x + 8, Math.max(a.x + 8, a.x + a.w - pw - 8));
  py = clamp(py, top, Math.max(top, H - ph - 8));
  // 指令小浮窗：胶囊上方 8px，放不下就放下方
  let qx = 0,
    qy = 0;
  if (qw) {
    qx = clamp(px + pw / 2 - qw / 2, a.x + 8, Math.max(a.x + 8, a.x + a.w - qw - 8));
    qy = py - qh - 8 >= top ? py - qh - 8 : Math.min(py + ph + 8, Math.max(top, H - qh - 8));
  }
  const L = Math.min(px, qw ? qx : px),
    Tp = Math.min(py, qw ? qy : py),
    R = Math.max(px + pw, qw ? qx + qw : 0),
    B = Math.max(py + ph, qw ? qy + qh : 0);
  const m = {
    l: side === "l" ? NEAR : M,
    r: side === "r" ? NEAR : M,
    t: side === "t" ? NEAR : M,
    b: side === "b" ? NEAR : M,
  };
  const rect = {
    x: Math.round(L - m.l),
    y: Math.round(Tp - m.t),
    w: Math.round(R - L + m.l + m.r),
    h: Math.round(B - Tp + m.t + m.b),
  };
  const lay = {
    ox: px - rect.x,
    oy: py - rect.y,
    qx: qx - rect.x,
    qy: qy - rect.y,
    x: rect.x,
    y: rect.y,
  };
  const win = await capWin().catch(() => null);
  if (!win || !current()) return;
  const old = cap.rect,
    from = cap.pill;
  const apply = async (x, y) => {
    const moved = await succeeded(win.setPosition(new LogicalPosition(x, y)));
    if (!moved || !current()) return false;
    cap.rect = { ...rect, x, y, ox: lay.ox, oy: lay.oy };
    emit("cap:at", { x, y, binding });
    return true;
  };
  if (!old || old.w !== rect.w || old.h !== rect.h || old.ox !== lay.ox || old.oy !== lay.oy) {
    // 大小或胶囊在窗口里的位置变了（打开指令小浮窗、换到球的另一侧）：先换好，窗口左上角按胶囊现在的位置算，胶囊不跳
    cancelAnimationFrame(cap.tween);
    cap.to = null;
    emit("cap:place", { ...lay, binding });
    const sized = await succeeded(win.setSize(new LogicalSize(rect.w, rect.h)));
    if (!sized || !current()) return;
    const at = cap.visible && from ? from : { x: px, y: py };
    if (!(await apply(Math.round(at.x - lay.ox), Math.round(at.y - lay.oy))) || !current()) return;
  }
  if (!cap.visible) {
    if (!(await appWin.isVisible().catch(() => false)) || !current()) return;
    const shown = await succeeded(win.show());
    if (!shown || !current()) return;
    cap.visible = true;
    cap.pill = { x: px, y: py };
  }
  if (!cap.ready) {
    // 即使尺寸和上一次相同，也要让新绑定确认当前布局已应用、按钮可点。
    emit("cap:place", { ...lay, x: cap.rect.x, y: cap.rect.y, binding });
    emit("cap:in", { binding });
  }
  if (cap.pill.x === px && cap.pill.y === py) return;
  if (cap.to && cap.to.x === px && cap.to.y === py) return;
  // 挪位置：照原型 transform .28s var(--ease-out) 的过渡，胶囊按同一条曲线挪过去
  cancelAnimationFrame(cap.tween);
  const p0 = { ...cap.pill },
    t0 = performance.now();
  cap.to = { x: px, y: py };
  const step = () => {
    if (!current()) return;
    const k = clamp((performance.now() - t0) / 280, 0, 1),
      e = ease(k);
    cap.pill = { x: p0.x + (px - p0.x) * e, y: p0.y + (py - p0.y) * e };
    apply(Math.round(cap.pill.x - lay.ox), Math.round(cap.pill.y - lay.oy));
    if (k < 1) cap.tween = requestAnimationFrame(step);
    else cap.to = null;
  };
  cap.tween = requestAnimationFrame(step);
}

// 眼睛瞥一眼被共享的内容（原型：每 5.2 秒，看 1.5 秒；暂停、展开、拖动、睡觉时不瞥）
async function glance() {
  const share = cap.conv && activeShare(cap.conv);
  if (!share || share.paused || S.open || orb.classList.contains("dragging") || orb.className.includes("s-sleep"))
    return;
  const o = await orbRect();
  if (!o) return;
  let pt;
  if (share.at) pt = share.at;
  else {
    const a = await monitorArea();
    pt = { x: a.x + a.w / 2, y: a.y + a.h / 2 };
  }
  const gx = pt.x - o.cx,
    gy = pt.y - o.cy,
    d = Math.hypot(gx, gy) || 1,
    k = 3 * orbScale(); // --lx/--ly 是屏幕像素，默认瞥 3px
  const keep = [orb.style.getPropertyValue("--lx"), orb.style.getPropertyValue("--ly")];
  orb.style.setProperty("--lx", ((gx / d) * k).toFixed(1) + "px");
  orb.style.setProperty("--ly", ((gy / d) * k).toFixed(1) + "px");
  clearTimeout(cap.glT);
  cap.glT = setTimeout(() => {
    orb.style.setProperty("--lx", keep[0] || "0px");
    orb.style.setProperty("--ly", keep[1] || "0px");
  }, 1500);
}

/* ───────── 自动提问 ───────── */
export const differ = (a, b) => {
  if (!a || !b || a.length !== b.length) return 0;
  let n = 0;
  // Either frame's occluded cells are excluded from both sides of this comparison.
  for (let i = 0; i < a.length; i++) if (a[i] != null && b[i] != null && Math.abs(a[i] - b[i]) > 12) n++;
  return n;
};
export const CHANGED = 6; // 32×18 里有 6 格以上明显变了才算画面变了（光标闪、时钟跳一下不算）

function canAuto(conv, share, run) {
  return (
    cap.ready &&
    cap.visible &&
    cap.conv === conv &&
    cap.run === run &&
    share &&
    activeShare(conv) === share &&
    share.mode === "auto" &&
    !share.paused
  );
}

function syncProbe() {
  if (!canAuto(cap.conv, cap.share, cap.run)) {
    stopProbe();
  } else if (!cap.probe) {
    cap.probe = setInterval(probe, 1500);
    probe();
  }
}

function stopProbe() {
  if (!cap.probe) return;
  clearInterval(cap.probe);
  cap.probe = 0;
  cap.run++;
  cap.share.base = cap.share.last = null;
}

const capIsVisible = () => cap.win?.isVisible?.().catch(() => false);

async function probe() {
  const { conv, share, run } = cap;
  if (!canAuto(conv, share, run) || share.probing) return;
  share.probing = true;
  let got, s;
  try {
    if (!(await capIsVisible()) || !canAuto(conv, share, run)) return;
    got = await invoke("share_probe", { target: share.target });
    s = await appWin.scaleFactor().catch(() => 1);
  } catch (_) {
    return;
  } finally {
    share.probing = false;
  }
  if (!got || !canAuto(conv, share, run)) return;
  share.at = { x: (got.x + got.w / 2) / s, y: (got.y + got.h / 2) / s };
  const prev = share.last;
  const now = got.sig.map((v, i) => (got.mask?.[i] ? null : v));
  share.last = now;
  if (!share.base) {
    share.base = now.slice();
    return;
  }
  // Newly uncovered cells acquire a fresh baseline instead of remaining blind until the next question.
  for (let i = 0; i < now.length; i++) if (now[i] == null || share.base[i] == null) share.base[i] = now[i];
  // 画面和上次比已经停稳（不在滚动、动画中途），又和上次自动提问时不一样：问一次
  if (differ(prev, now) >= CHANGED || differ(share.base, now) < CHANGED) return;
  if (Date.now() - (share.lastAuto || 0) < 5000 || conv.busy || S.sending) return;
  const ready = checkAutoReady(autoBudgetOf(share), autoEstimateInput());
  if (!ready.ok) {
    stopAutoMode(share, ready);
    return;
  }
  share.base = now.slice();
  share.lastAuto = Date.now();
  autoAsk(conv, share);
}

export async function autoAsk(conv, share) {
  const { run: runId } = cap;
  const current = () => canAuto(conv, share, runId) && !conv.busy;
  if (!current() || !(await capIsVisible()) || !current()) return;
  const budget = autoBudgetOf(share);
  if (budget.pending) return;
  const ready = checkAutoReady(budget, autoEstimateInput());
  if (!ready.ok) {
    stopAutoMode(share, ready);
    return;
  }
  if (conv === S.conv) mood("think");
  let url = null;
  try {
    url = await invoke("capture_shared", { target: share.target });
  } catch (_) {
    url = null;
  }
  let visible = url && current() && (await capIsVisible());
  // 整屏截图临时藏起小球和胶囊；ball:shown 与截图结果没有固定到达顺序。
  if (!visible && url && current() && share.target.kind === "screen") {
    await new Promise((r) => setTimeout(r, 150));
    visible = await capIsVisible();
  }
  if (!visible || !current()) {
    if (conv === S.conv && !conv.busy) mood("idle");
    return;
  }
  const reserved = reserveAutoAsk(budget, autoEstimateInput());
  if (!reserved.ok) {
    if (conv === S.conv && !conv.busy) mood("idle");
    if (reserved.code !== "pending") stopAutoMode(share, reserved);
    return;
  }
  const tag = document.createElement("p");
  tag.className = "shauto";
  tag.textContent = "自动 · 画面变化";
  (conv === S.conv ? msgsEl : conv.dom).appendChild(tag);
  submitAutoPrompt(conv, share, budget, reserved, {
    text: share.instr || DEF_INSTR,
    shared: { kind: "image", url },
    plan: conv.plan,
    temporary: conv.tmp || conv.tmpChanging,
  });
}

function setMode(mode, instr) {
  const share = cap.conv && sharingConvs.get(cap.conv);
  if (!share) return;
  if (mode === "auto") {
    if (S.cfg?.lead_vision !== true) {
      say("当前模型不支持图片，用不了自动提问");
      cap.sent = "";
      syncCap();
      return;
    }
    const ready = checkAutoReady(autoBudgetOf(share), autoEstimateInput());
    if (!ready.ok) {
      stopAutoMode(share, ready);
      return;
    }
    stopProbe(); // 重新确认指令时，不沿用旧指令在途的截图。
    share.mode = "auto";
    share.instr = instr || DEF_INSTR;
    share.base = share.last = null;
    say("自动提问已开启 · 画面变化时按你的指令回答");
  } else if (share.mode !== "ask") {
    share.mode = "ask";
    say("自动提问已关闭 · 你问它才看");
  }
  syncCap();
}

export function initShareCap() {
  T.event.listen("cap:size", (e) => {
    const { binding, pw, ph } = e.payload || {};
    if (binding !== cap.binding || !cap.share || cap.bye || !(pw > 0 && ph > 0)) return;
    cap.size = e.payload;
    place();
  });
  T.event.listen("cap:ready", (e) => {
    if (e.payload?.binding !== cap.binding || !cap.visible || !cap.share || cap.bye) return;
    cap.ready = true;
    syncProbe();
  });
  T.event.listen("cap:act", (e) => {
    const { a, instr, binding } = e.payload || {};
    const conv = cap.conv;
    if (!conv || activeShare(conv) !== cap.share || binding !== cap.binding || cap.bye) return;
    if (a === "stop") stopSharing(conv);
    else if (a === "pause") pauseShare(conv);
    else if (a === "auto") setMode("auto", (instr || "").trim());
    else if (a === "ask") setMode("ask");
  });
  T.event.listen("cap:gone", (e) => finishBye(e.payload?.binding));
  // 小球被藏起来又回来（隐藏小球、截图时让开）：胶囊跟着回来
  T.event.listen("ball:shown", () => {
    if (cap.visible && !cap.bye) cap.win?.show().catch(() => {});
    else place();
  });
  appWin.onMoved(() => place());
}
