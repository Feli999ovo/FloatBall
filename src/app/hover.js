import { captureAsk } from "./attach.js";
import { newChat } from "./conversation.js";
import { showRoutines } from "./monitors.js";
import { eating } from "./orb.js";
import { peekBox } from "./peek.js";
import { $, body, invoke, listen, mutable, orb, PAD, S } from "./state.js";
import { vcBox, vcStart } from "./voice.js";
import { docked, expand, monitorArea, peel, press, reshape, stopGlide, winPos } from "./window.js";

export let HV_ACT, hv, hvQ, hvTip, hvIds, hvOk;

// 收起、换窗会合成 enter/leave，甚至 pointermove；只有屏幕坐标真的变化才重新计时。
let lastPointer, stationary;
export function pauseHover() {
  stationary = lastPointer;
  clearTimeout(hv.t);
  hv.t = 0;
}

function trackPointer(e) {
  if (e.pointerType === "touch") return;
  lastPointer = { x: e.screenX, y: e.screenY };
  if (!stationary || (stationary.x === e.screenX && stationary.y === e.screenY)) return;
  stationary = null;
  if (orb.contains(e.target) && !e.buttons) hvTrack(true);
}

// 原型 design-reference/index.html:5792–5799、5881–5897：从进球开始计时，贴边滑出不另加等待。
// Windows 的 orb-hover 比网页早一两帧；两边共用一次计时，到点仍要命中球。
export function hvTrack(on) {
  if (!on) {
    clearTimeout(hv.t);
    hv.t = 0;
    if (!mutable.morphing && !press) hv.block = false;
    return;
  }
  clearTimeout(hv.hideT);
  hv.hideT = 0;
  if (hv.shown || hv.hiding || hv.t || !hvOk()) return;
  hv.t = setTimeout(() => {
    hv.t = 0;
    if (hvOk() && orb.matches(":hover")) hv.showing = hvShow().finally(() => (hv.showing = null));
  }, S.cfg.hover.delay || 350);
}

// 原型的悬停桥：球、小泡及连接它们的扇形。这里只保活，不把空白区变成点击目标。
function hvInZone(x, y) {
  const r = orb.getBoundingClientRect();
  if (Math.hypot(x - r.left - r.width / 2, y - r.top - r.height / 2) <= r.width / 2 + 2) return true;
  const { left, top } = hvQ.getBoundingClientRect(),
    { E, R, ring, step, mid, pts } = hv.box,
    dx = x - left - E,
    dy = y - top - E;
  if (pts.some((p) => Math.hypot(dx - p.x, dy - p.y) <= 25)) return true;
  const d = Math.hypot(dx, dy),
    da = Math.atan2(dy, dx) - mid;
  return (
    d >= R - 4 && d <= ring + 21 && Math.abs(Math.atan2(Math.sin(da), Math.cos(da))) <= (pts.length / 2) * step + 0.1
  );
}

function hvBridge(x, y) {
  if (!hv.shown) return;
  if (hvInZone(x, y)) {
    clearTimeout(hv.hideT);
    hv.hideT = 0;
  } else if (!hv.hideT) hv.hideT = setTimeout(hvHide, 400);
}

function showTip(label, x, y, { left, top, right, bottom }) {
  hvTip.textContent = label;
  const w = hvTip.offsetWidth,
    h = hvTip.offsetHeight,
    gap = 24,
    before = x - gap - w,
    after = x + gap,
    side = x < hv.box.E ? [before, after] : [after, before],
    tx = side.find((p) => p >= left && p + w <= right);
  // 窗口只为弧线留了空间，朝外放不下时翻到另一侧；两侧都放不下就换到上下。
  const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
  const ty = tx === undefined ? (y + gap + h <= bottom ? y + gap : y - gap - h) : y - h / 2;
  hvTip.style.left = (tx ?? clamp(x - w / 2, left, right - w)) + "px";
  hvTip.style.top = clamp(ty, top, bottom - h) + "px";
  hvTip.classList.add("on");
}

export async function hvShow() {
  const ids = hvIds();
  if (!ids.length) return;
  mutable.morphing = true;
  try {
    await stopGlide(); // 贴边的球还在滑出：先放到终点，小泡以它为中心
    const p = await winPos(),
      a = await monitorArea();
    const ORB = mutable.SMALL - PAD * 2,
      BS = 34,
      R = ORB / 2,
      ring = R + 12 + BS / 2,
      E = Math.ceil(ring + BS / 2 + 6);
    const side = E * 2,
      cxs = p.x + mutable.SMALL / 2,
      cys = p.y + mutable.SMALL / 2; // 小球中心（屏幕坐标）
    // 原型 hvLayout：弧线朝屏幕中间；放不下就旋转。边界用球所在显示器的工作区。
    const right = cxs < a.x + a.w / 2,
      base = right ? 0 : Math.PI,
      sg = right ? 1 : -1,
      n = ids.length;
    const step = 2 * Math.asin(Math.min(1, (BS + 8) / 2 / ring));
    const tilts = [0];
    for (let k = 1; k <= 7; k++) {
      const t = k * 0.18;
      tilts.push(cys < a.y + a.h / 2 ? t : -t, cys < a.y + a.h / 2 ? -t : t);
    }
    let pts, mid;
    for (const t of tilts) {
      mid = base + sg * t;
      pts = [];
      let fit = true;
      for (let i = 0; i < n; i++) {
        const ang = base + sg * (t + (i - (n - 1) / 2) * step),
          bx = Math.cos(ang) * ring,
          by = Math.sin(ang) * ring;
        if (cys + by < a.y + 44 || cys + by > a.y + a.h - 24 || cxs + bx < a.x + 25 || cxs + bx > a.x + a.w - 25)
          fit = false;
        pts.push({ x: bx, y: by });
      }
      if (fit) break;
    }
    const box = (hv.box = { p, E, R, ring, step, mid, pts });
    const x = cxs - E,
      y = cys - E,
      tipArea = {
        left: Math.max(0, a.x - x) + 2,
        top: Math.max(0, a.y - y) + 2,
        right: Math.min(side, a.x + a.w - x) - 2,
        bottom: Math.min(side, a.y + a.h - y) - 2,
      };
    let tipOwner, focusTip;
    await reshape(side, side, x, y, true, () => {
      body.classList.add("hovering");
      $("#app").style.padding = `${E - ORB / 2}px 0 0 ${E - ORB / 2}px`;
      hvQ.innerHTML = "";
      ids.forEach((id, i) => {
        const [label, path, run] = HV_ACT[id],
          b = document.createElement("button");
        b.type = "button";
        b.className = "x-hvb";
        b.dataset.id = id;
        b.setAttribute("aria-label", label);
        b.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${path}</svg>`;
        b.style.left = E + "px";
        b.style.top = E + "px";
        b.style.setProperty("--dx", pts[i].x.toFixed(1) + "px");
        b.style.setProperty("--dy", pts[i].y.toFixed(1) + "px");
        b.style.setProperty("--dl", i * 40 + "ms");
        b.addEventListener("click", async (e) => {
          if (!hv.shown || (e.detail && !hvQ.classList.contains("ready"))) return;
          hv.block = true;
          await hvHide(true);
          run();
        });
        const tip = () => {
          if (tipOwner === b || !hv.shown || !hvQ.classList.contains("ready")) return;
          tipOwner = b;
          showTip(label, E + pts[i].x, E + pts[i].y, tipArea);
        };
        const untip = () => {
          if (tipOwner !== b) return;
          tipOwner = null;
          hvTip.classList.remove("on");
        };
        // 扩窗和动画也会产生 pointerenter；只有主动移动指针或键盘聚焦才显示提示。
        b.addEventListener("pointermove", (e) => {
          if (e.pointerType !== "touch") tip();
        });
        b.addEventListener("focus", () => {
          if (!b.matches(":focus-visible")) return;
          focusTip = tip;
          tip();
        });
        b.addEventListener("pointerleave", () => {
          if (!b.matches(":focus-visible")) untip();
        });
        b.addEventListener("blur", () => {
          if (focusTip === tip) focusTip = null;
          untip();
        });
        hvQ.appendChild(b);
      });
    });
    void hvQ.offsetWidth;
    hvQ.classList.add("on");
    hvQ.setAttribute("aria-hidden", "false");
    hv.shown = true;
    // 小泡飞过球心期间只画、不接点击；等当前过渡结束才启用命中。
    const opening = hvQ.getAnimations({ subtree: true });
    Promise.allSettled(opening.map((a) => a.finished)).then(() => {
      if (!hv.shown || hv.box !== box) return;
      hvQ.classList.add("ready");
      focusTip?.();
    });
  } finally {
    mutable.morphing = false;
  }
}

// 正在收起时再调用，返回同一个收起过程：点小球展开时要等小泡收完，
// 否则收起晚 200ms 才把窗口缩回小球大小，会把刚展开的卡片截掉（Windows 真机截图里见过）
export function hvHide(picked = false) {
  clearTimeout(hv.t);
  hv.t = 0;
  // 到点的同一帧移开、按下或展开：即使扩窗还没完成，也不能漏掉这次收起。
  if (hv.showing) return hv.showing.then(() => hvHide(picked));
  if (!hv.shown) return hv.hiding || Promise.resolve();
  hv.shown = false;
  clearTimeout(hv.hideT);
  hv.hideT = 0;
  if (hvQ.contains(document.activeElement)) {
    if (picked) document.activeElement.blur();
    else orb.focus({ preventScroll: true });
  }
  hvQ.classList.remove("on", "ready");
  hvQ.setAttribute("aria-hidden", "true");
  hvTip.classList.remove("on");
  const box = hv.box;
  hv.hiding = (async () => {
    // 小泡照常淡出，但原生拖动用的是按下时的窗口坐标。等最后一步落下再换回小窗。
    await new Promise((resolve) => {
      const timer = setTimeout(resolve, 200);
      box.finish = () => {
        box.finish = null;
        clearTimeout(timer);
        resolve();
      };
    });
    box.finish = null;
    const moved = box.grab && (await box.grab);
    mutable.morphing = true;
    try {
      const p = moved ? await winPos() : box.p,
        inset = moved ? box.E - mutable.SMALL / 2 : 0;
      await reshape(mutable.SMALL, mutable.SMALL, p.x + inset, p.y + inset, true, () => {
        body.classList.remove("hovering");
        $("#app").style.padding = "";
        hvQ.innerHTML = "";
      });
    } finally {
      mutable.morphing = false;
    }
    // 贴边时露出来的球：指针已经不在球上就贴回去
    if (!press && docked && orb.classList.contains("peel") && !orb.matches(":hover")) peel(false);
  })().finally(() => {
    hv.hiding = null;
  });
  return hv.hiding;
}

export function initHover() {
  /* ───────── 悬停快捷入口（原型的 hoverEntries）：指针停在球上，旁边沿弧线弹出几个小泡 ─────────
     收起时窗口只有小球那么大，放不下小泡：弹出时把窗口扩成以小球为中心的方块，小球留在原地；收起时缩回。 */
  HV_ACT = {
    shot: [
      "截屏提问",
      '<path d="M4 8V5.5A1.5 1.5 0 0 1 5.5 4H8M16 4h2.5A1.5 1.5 0 0 1 20 5.5V8M20 16v2.5a1.5 1.5 0 0 1-1.5 1.5H16M8 20H5.5A1.5 1.5 0 0 1 4 18.5V16"/><circle cx="12" cy="12" r="2.6"/>',
      () => captureAsk(),
    ],
    win: [
      "发送当前窗口",
      '<rect x="3" y="4.5" width="18" height="15" rx="2.5"/><path d="M3 8.5h18M12 17v-5.5M9.5 14 12 11.5l2.5 2.5"/>',
      // 和右键入口一样，由原生端先锁定前台窗口，再交回既有截图附件流程。
      () => invoke("ctx_act", { id: "capture_window" }),
    ],
    voice: [
      "语音输入",
      '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21M8.5 21h7"/>',
      () => vcStart("auto"),
    ],
    new: [
      "新对话",
      '<path d="M5 4.5h14a2 2 0 0 1 2 2v8.5a2 2 0 0 1-2 2h-7l-4.5 3.5V17H5a2 2 0 0 1-2-2V6.5a2 2 0 0 1 2-2z"/><path d="M12 8v5.5M9.25 10.75h5.5"/>',
      () => {
        newChat();
        expand("chat");
      },
    ],
    hist: ["历史记录", '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>', () => expand("hist")],
    skills: [
      "技能库",
      '<path d="M12 3.5l1.9 5.6 5.6 1.9-5.6 1.9L12 18.5l-1.9-5.6L4.5 11l5.6-1.9z"/>',
      () => invoke("open_skills", { id: null }),
    ],
    cron: [
      "定时任务",
      '<rect x="4" y="5" width="16" height="15" rx="2.5"/><path d="M4 9.5h16M8.5 3v4M15.5 3v4M12 12.5v3l2 1.2"/>',
      showRoutines,
    ],
    tasks: [
      "任务列表",
      '<path d="M10 6.5h10M10 12h10M10 17.5h10M3.8 6.5l1.2 1.2 2.2-2.4M3.8 12l1.2 1.2 2.2-2.4M3.8 17.5l1.2 1.2 2.2-2.4"/>',
      async () => {
        await expand("task");
        $("#tasks").scrollTop = 0;
      },
    ],
  };
  hv = { shown: false, showing: null, block: false, t: 0, hideT: 0, box: null };
  hvQ = $("#hvq");
  hvTip = $("#hvTip");
  hvIds = () => {
    const h = S.cfg && S.cfg.hover;
    return h && h.on
      ? h.order
          .filter((o) => o.show && HV_ACT[o.id])
          .slice(0, 4)
          .map((o) => o.id)
      : [];
  };
  hvOk = () =>
    hvIds().length &&
    !stationary &&
    !hv.block &&
    !hv.hiding &&
    !mutable.vc &&
    !vcBox &&
    !S.open &&
    !S.busy &&
    !S.ctx &&
    !mutable.morphing &&
    !peekBox &&
    !press &&
    !eating() &&
    !orb.className.includes("s-sleep");
  for (const type of ["pointerdown", "pointermove", "pointerover", "pointerout"]) {
    document.addEventListener(type, trackPointer, true);
  }
  orb.addEventListener("pointerenter", (e) => {
    if (e.pointerType === "touch") return;
    if (hv.shown) hvBridge(e.clientX, e.clientY);
    hvTrack(true);
  });
  orb.addEventListener("pointerleave", () => hvTrack(false));
  orb.addEventListener(
    "pointerdown",
    () => {
      hv.block = true;
      hvHide();
    },
    true,
  );
  // 照原型 hvBlock：按下小球或点完小泡后，指针移出小球（再移回来）才允许再次弹出
  window.addEventListener("pointermove", (e) => {
    if (e.pointerType === "touch") return;
    if (!press && !(e.target instanceof Node && orb.contains(e.target))) hv.block = false;
    hvBridge(e.clientX, e.clientY);
  });
  document.documentElement.addEventListener("pointerleave", (e) => {
    hvTrack(false);
    if (hv.shown) hvBridge(e.clientX, e.clientY);
    else if (hv.showing) {
      clearTimeout(hv.hideT);
      hv.hideT = setTimeout(hvHide, 400);
    }
  });
  // 舞台窗口的透明间隙可点穿，此时仍用原生光标位置判断悬停桥。
  listen("orb:cursor", ({ payload: p }) => {
    if (p && typeof p.x === "number" && typeof p.y === "number") hvBridge(p.x, p.y);
  });
  addEventListener("keydown", (e) => {
    if (e.key === "Escape") hvHide();
  });
}
