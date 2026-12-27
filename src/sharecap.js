// 共享控制胶囊窗口（照原型 shStart 里的 .x-shpill 和 shAutoPop 的 .x-shpop）。
// 小球窗口（app/sharecap.js）发：cap:show（玻璃底图）、cap:state（文字 / 暂停 / 提问方式）、cap:place（胶囊放在窗口里哪）、
// cap:at（窗口挪到哪，玻璃底跟着对）、cap:in（淡入）、cap:bye（缩进球心）。
// 这里发回：cap:size（大小）、cap:ready（本次换绑已显示）、cap:act（按钮）、cap:gone（缩完了）。
const T = window.__TAURI__;
const emit = (name, payload) => T.event.emitTo("main", name, payload).catch(() => {});
const $ = (s) => document.querySelector(s);
const pill = $("#pill"),
  txt = $("#pillT"),
  pop = $("#pop"),
  ta = $("#shInstr"),
  pauseB = pill.querySelector("[data-a=pause]");
const st = { mode: "ask", paused: false, instr: "", instrSet: false };
const lay = { ox: 0, oy: 0, qx: 0, qy: 0, x: 0, y: 0 };
let bd = null,
  bye = null,
  binding = 0,
  laid = 0,
  revealed = 0;

const act = (a, payload) => emit("cap:act", { a, ...payload, binding });

function report() {
  if (!binding || bye) return;
  emit("cap:size", {
    binding,
    pw: pill.offsetWidth,
    ph: pill.offsetHeight,
    qw: pop.hidden ? 0 : pop.offsetWidth,
    qh: pop.hidden ? 0 : pop.offsetHeight,
  });
}
new ResizeObserver(report).observe(pill);

// 玻璃底：整块屏幕的模糊图按胶囊在屏幕上的位置露出对应的那块
function glass() {
  if (!bd) return;
  for (const [el, x, y] of [
    [pill, lay.ox, lay.oy],
    [pop, lay.qx, lay.qy],
  ]) {
    el.style.setProperty("--bd-pos", `${bd.x - (lay.x + x)}px ${bd.y - (lay.y + y)}px`);
  }
}

function put() {
  pill.style.left = lay.ox + "px";
  pill.style.top = lay.oy + "px";
  pop.style.left = lay.qx + "px";
  pop.style.top = lay.qy + "px";
  glass();
}

T.event.listen("cap:show", (e) => {
  const p = e.payload || {};
  bd = p.bd || null;
  document.body.classList.toggle("glassy", !!bd);
  if (p.tint) document.documentElement.style.setProperty("--tint", p.tint);
  for (const el of [pill, pop]) {
    el.style.setProperty("--bd", bd ? `url("${bd.url}")` : "none");
    el.style.setProperty("--bd-size", bd ? `${bd.w}px ${bd.h}px` : "auto");
  }
  glass();
});

T.event.listen("cap:state", (e) => {
  const p = e.payload || {};
  if (!p.binding || p.binding < binding || (bye && p.binding === binding)) return;
  if (p.binding !== binding) {
    binding = p.binding;
    // 原位交接：保留可见状态，但放弃上一条共享的动画和指令草稿。
    bye = null;
    pill.getAnimations().forEach((a) => a.cancel());
    pill.style.pointerEvents = "";
    popClose(false);
    ta.value = p.instr || "";
    st.instrSet = ta.value !== "";
  }
  st.mode = p.mode;
  st.paused = p.paused;
  st.instr = p.instr || "";
  txt.textContent = p.text || "";
  txt.title = p.title || p.text || "";
  pill.classList.toggle("x-shpause", st.paused);
  pauseB.textContent = st.paused ? "继续" : "暂停";
  for (const b of pill.querySelectorAll("[data-m]")) b.setAttribute("aria-checked", String(b.dataset.m === st.mode));
  if (revealed !== binding) report();
});

T.event.listen("cap:place", (e) => {
  if (e.payload.binding !== binding || bye) return;
  laid = binding;
  Object.assign(lay, e.payload);
  put();
});
T.event.listen("cap:at", (e) => {
  if (e.payload.binding !== binding || bye) return;
  lay.x = e.payload.x;
  lay.y = e.payload.y;
  glass();
});
T.event.listen("cap:in", (e) => {
  const id = e.payload.binding;
  requestAnimationFrame(() => {
    if (id !== binding || laid !== id || bye) return;
    document.body.classList.add("in");
    const ready = () => {
      if (id !== binding || bye || Number(getComputedStyle(pill).opacity) <= 0) return;
      revealed = id;
      emit("cap:ready", { binding: id });
    };
    // 原位交接时已可见；首次淡入则等过 .2s，不依赖可能不触发的 transitionend。
    if (Number(getComputedStyle(pill).opacity) > 0) ready();
    else setTimeout(ready, 220);
  });
});

// 停止：药丸缩进球心（原型 shStop：380ms cubic-bezier(.5,0,.75,0)，缩到 .12、淡出）
T.event.listen("cap:bye", (e) => {
  const { binding: id, x, y, cx, cy } = e.payload;
  if (!id || id !== binding || bye) return;
  const exit = { x, y, ax: lay.x + lay.ox, ay: lay.y + lay.oy };
  bye = exit;
  popClose(false);
  const { ax, ay } = exit; // 药丸左上角在屏幕上的位置
  const w = pill.offsetWidth,
    h = pill.offsetHeight;
  pill.style.pointerEvents = "none";
  if (document.activeElement && pill.contains(document.activeElement)) document.activeElement.blur();
  const an = pill.animate(
    [
      { transform: "translate(0,0) scale(1)", opacity: 1 },
      { transform: `translate(${cx - (ax + w / 2)}px,${cy - (ay + h / 2)}px) scale(.12)`, opacity: 0 },
    ],
    { duration: 380, easing: "cubic-bezier(.5,0,.75,0)", fill: "forwards" },
  );
  // 窗口先长大再挪左上角：看着窗口真的挪了，就把药丸往回补，屏幕上的位置不跳
  const follow = () => {
    if (bye !== exit) return;
    const moved = Math.abs(window.screenX - x) < 2 && Math.abs(window.screenY - y) < 2;
    const ox = ax - (moved ? x : lay.x),
      oy = ay - (moved ? y : lay.y);
    pill.style.left = ox + "px";
    pill.style.top = oy + "px";
    if (an.playState === "running") requestAnimationFrame(follow);
  };
  requestAnimationFrame(follow);
  an.onfinish = () => {
    if (bye !== exit) return;
    document.body.classList.remove("in");
    emit("cap:gone", { binding: id });
  };
});

function popOpen() {
  if (!pop.hidden) return;
  if (st.instrSet) ta.value = st.instr;
  pop.hidden = false;
  pop.classList.remove("on");
  report();
  requestAnimationFrame(() => pop.classList.add("on"));
  T.window
    .getCurrentWindow()
    .setFocus()
    .catch(() => {});
  ta.focus({ preventScroll: true });
}
function popClose(refocus) {
  if (pop.hidden) return;
  pop.hidden = true;
  pop.classList.remove("on");
  report();
  if (refocus) pill.querySelector(`[data-m=${st.mode}]`).focus({ preventScroll: true });
}

pill.addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (!b || bye || revealed !== binding) return;
  if (b.dataset.m) {
    if (b.dataset.m === "auto") popOpen();
    else {
      popClose(false);
      if (st.mode !== "ask") act("ask");
    }
    return;
  }
  act(b.dataset.a);
});
pop.querySelector("[data-b=no]").addEventListener("click", () => popClose(true));
pop.querySelector("[data-b=go]").addEventListener("click", () => {
  const v = ta.value.trim();
  if (v) st.instrSet = true;
  act("auto", { instr: v });
  popClose(true);
});
pop.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    e.preventDefault();
    e.stopPropagation();
    popClose(true);
  }
});
// 点到窗口外面（窗口失去焦点）：浮窗收起（原型点浮窗和药丸以外的地方就关）
window.addEventListener("blur", () => popClose(false));
document.addEventListener("contextmenu", (e) => e.preventDefault());
