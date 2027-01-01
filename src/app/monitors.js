import { applyLook } from "./appearance.js";
import { captureAsk, sharingConvs, stopSharing, toggleShare } from "./attach.js";
import { newChat, newTmpChat, updateEmpty } from "./conversation.js";
import { hv, hvHide } from "./hover.js";
import { mood } from "./orb.js";
import { hidePeek, peekBox } from "./peek.js";
import { rtRefresh } from "./routines.js";
import * as stage from "./stage.js";
import { $, appWin, ask, invoke, jslog, listen, mutable, orb, PhysicalPosition, S } from "./state.js";
import { renderTasks } from "./tasks.js";
import { toastErr } from "./toast.js";
import { collapse, expand, gliding, press, setDock, settle, toggle } from "./window.js";

export let inScr, scrBusy;

export async function showRoutines() {
  await expand("task");
  // 原型只切到任务页、不滚动。真机上 expand 返回时网页视口可能还是小球大小（#tasks 只有几十像素高），
  // 这时滚到组标题会把顶上的 Agents 头像条滚出去、窗口长大后也回不来：等 #tasks 有了卡片高度，
  // 从顶上开始，组标题确实在可见区域下面时才滚
  for (let i = 0; $("#tasks").clientHeight < 120 && i < 30; i++) await new Promise((r) => setTimeout(r, 20));
  $("#tasks").scrollTop = 0;
  $("#routineHead").scrollIntoView({ block: "nearest" });
  // 审计第一、二轮真机上任务页没有 Agents 头像条（配了 4 个 Agent），浏览器里复现不了：记一行查原因
  jslog(
    `定时任务：Agents ${((S.cfg && S.cfg.agents) || []).length} 个，头像条 ${!!$("#tasks .x-ags")}，任务区高 ${$("#tasks").clientHeight}，滚动 ${$("#tasks").scrollTop}`,
  );
}

export async function screenCheck() {
  const mode = S.cfg && S.cfg.screen;
  if (
    !mode ||
    mode === "last" ||
    scrBusy ||
    S.open ||
    mutable.morphing ||
    hv.shown ||
    peekBox ||
    press ||
    orb.classList.contains("dragging") ||
    orb.classList.contains("peel") ||
    gliding()
  )
    return;
  scrBusy = true;
  try {
    const sc = await invoke("screens");
    if (!sc || !sc.list || sc.list.length < 2) return;
    const p = stage.host ? stage.screenBall() : await appWin.outerPosition(),
      z = stage.host ? p : await appWin.outerSize();
    const cx = p.x + z.width / 2,
      cy = p.y + z.height / 2;
    const from = sc.list.find((m) => inScr(m, cx, cy)) || sc.list.find((m) => m.primary) || sc.list[0];
    const to =
      mode === "main"
        ? sc.list.find((m) => m.primary)
        : sc.cursor && sc.list.find((m) => inScr(m, sc.cursor[0], sc.cursor[1]));
    if (!to || (to.x === from.x && to.y === from.y)) return;
    // 在原屏的相对位置 → 新屏；窗口在新屏上的物理尺寸按新屏的缩放算
    const fx = (cx - from.x) / from.w,
      fy = (cy - from.y) / from.h,
      half = (mutable.SMALL * to.scale) / 2;
    const tx = Math.round(Math.max(to.x, Math.min(to.x + fx * to.w - half, to.x + to.w - half * 2)));
    const ty = Math.round(Math.max(to.y, Math.min(to.y + fy * to.h - half, to.y + to.h - half * 2)));
    mutable.morphing = true;
    orb.classList.remove("peel");
    setDock(0);
    try {
      const slide = S.cfg.screen_slide && !S.cfg.calm && !matchMedia("(prefers-reduced-motion: reduce)").matches;
      const n = slide ? 8 : 1;
      for (let i = 1; i <= n; i++) {
        const k = n === 1 ? 1 : 1 - (1 - i / n) ** 3; // 缓出
        const x = Math.round(p.x + (tx - p.x) * k),
          y = Math.round(p.y + (ty - p.y) * k);
        if (stage.host) await stage.move([x + half, y + half]);
        else await appWin.setPosition(new PhysicalPosition(x, y));
        if (i < n) await new Promise((r) => setTimeout(r, 30));
      }
    } finally {
      mutable.morphing = false;
    }
    await settle(); // 新屏上照常吸边/贴边，并记住位置
  } catch (e) {
    jslog("换屏失败：" + (e && e.message ? e.message : e));
  } finally {
    scrBusy = false;
  }
}

// 共享可能属于后台对话或处于暂停状态。只有明确选择「继续」才能结束它们。
function askHide() {
  const box = $("#hideQ");
  return new Promise((resolve) => {
    const events = new AbortController();
    const opts = { signal: events.signal, capture: true };
    function finish(ok) {
      events.abort();
      box.hidden = true;
      resolve(ok);
    }
    $("#hideNo").addEventListener("click", () => finish(false), opts);
    $("#hideOk").addEventListener("click", () => finish(true), opts);
    window.addEventListener("blur", () => finish(false), { signal: events.signal });
    window.addEventListener("pointerdown", (e) => !box.contains(e.target) && finish(false), opts);
    window.addEventListener(
      "keydown",
      (e) => {
        if (e.key !== "Escape") return;
        e.preventDefault();
        e.stopImmediatePropagation();
        finish(false);
      },
      opts,
    );
    box.hidden = false;
    $("#hideOk").focus();
  });
}

let hiding = false;
async function hideBall(mode) {
  if (hiding) return;
  hiding = true;
  try {
    if (sharingConvs.size) {
      const wasOpen = S.open;
      await expand("chat");
      if (!S.open) return;
      await appWin.setFocus();
      if (!(await askHide())) {
        if (!wasOpen) await collapse();
        return;
      }
      for (const conv of [...sharingConvs.keys()]) stopSharing(conv);
    }
    await hvHide();
    if (peekBox) await hidePeek();
    await collapse();
    // 收起途中用户又展开或开始共享，不把刚打开的内容藏掉。
    if (!S.open && !sharingConvs.size) await invoke("hide_ball", { mode });
  } finally {
    hiding = false;
  }
}

export function initMonitors() {
  /* ───────── 菜单、快捷键 ───────── */
  // 设置窗口里改了东西
  // 设置窗口里「测试连接」成功时，小球开心一下（原型里的行为）
  listen("ball-state", ({ payload }) => mood(String(payload), 1800));
  /* ───────── 多显示器（原型的 mdsSet）─────────
     mouse：小球跟着鼠标去它所在的屏幕；main：固定在主屏；last：待在上次的位置（拖到哪就是哪）。
     换屏时按小球在原屏幕上的相对位置放到新屏幕，开了「滑过去」就几帧滑过去，减少动态时直接跳。全程用物理像素，免得两块屏缩放不同时算错。 */
  inScr = (m, x, y) => x >= m.x && x < m.x + m.w && y >= m.y && y < m.y + m.h;
  scrBusy = false;
  setInterval(() => {
    if (S.cfg && S.cfg.screen === "mouse") screenCheck();
  }, 700);
  // 两种广播读的是同一份快照。只认最后一次请求，但不能让技能更新吞掉尚未应用的设置。
  let revision = 0,
    settingsChanged = false;
  async function refreshConfig(settings) {
    const request = ++revision;
    settingsChanged ||= settings;
    mutable.skillsStale = true;
    const was = S.cfg ? S.cfg.auto_dock + "|" + S.cfg.orb_size : "";
    const skillCount = S.cfg?.skills?.length;
    try {
      const cfg = await invoke("get_config");
      if (request !== revision) return;
      S.cfg = cfg;
    } catch (_) {
      return;
    }
    mutable.skillsStale = false;
    mutable.syncSlash?.();
    if (!settingsChanged) {
      // 技能使用次数变化也会广播；只有库的总数变了才需重画任务页入口。
      if (skillCount !== S.cfg.skills?.length && !$("#vTask").hidden) renderTasks();
      return;
    }
    settingsChanged = false;
    applyLook();
    updateEmpty();
    if (!$("#vTask").hidden) rtRefresh().then(renderTasks);
    // 改了贴边开关或小球大小：重新贴一次
    if (was !== S.cfg.auto_dock + "|" + S.cfg.orb_size && !S.open) setTimeout(settle, 60);
    if (S.cfg.screen === "main") setTimeout(() => screenCheck(), 120);
  }
  listen("config", () => refreshConfig(true));
  listen("skills:changed", () => refreshConfig(false));
  // 技能库「在对话里试试」：保持原有可见预填入口（药丸另有 / 触发，不替代这个入口）
  listen("skill:try", async ({ payload }) => {
    newChat();
    await expand("chat");
    ask.value = `用技能「${payload}」：`;
    ask.dispatchEvent(new Event("input", { bubbles: true }));
    ask.focus();
    ask.setSelectionRange(ask.value.length, ask.value.length);
  });
  listen("menu", async ({ payload }) => {
    switch (payload) {
      case "toggle":
        toggle();
        break;
      case "open":
        expand();
        break;
      case "new_chat":
        newChat();
        expand("chat");
        break;
      case "new_tmp":
        newTmpChat();
        break;
      case "capture":
        captureAsk();
        break;
      case "capture_window":
        captureAsk("capture_window");
        break;
      case "share":
        await toggleShare();
        break;
      case "history":
        expand("hist");
        break;
      case "tasks":
        expand("task");
        break;
      case "routines":
        await showRoutines();
        break;
      case "wake":
        // 移到菜单途中指针可能已经把小球唤醒；别再切回睡眠，也不覆盖刚完成的任务表情。
        S.lastActive = Date.now();
        if (orb.classList.contains("s-sleep")) mood("idle");
        break;
      case "hide_hour":
      case "hide_today":
      case "hide_boot":
      case "hide_call":
        await hideBall(payload).catch(toastErr);
        break;
      case "sleep": {
        const wake = orb.classList.contains("s-sleep");
        await collapse();
        S.lastActive = Date.now();
        mood(wake ? "idle" : "sleep");
        break;
      }
    }
  });
}
