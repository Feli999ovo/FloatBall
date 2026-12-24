// 共享控制胶囊窗口（照原型 shStart 里的 .x-shpill 和 shAutoPop 的 .x-shpop）。
// 小球窗口（app/sharecap.js）发：cap:show（玻璃底图）、cap:state（文字 / 暂停 / 提问方式）、cap:place（胶囊放在窗口里哪）、
// cap:at（窗口挪到哪，玻璃底跟着对）、cap:in（淡入）、cap:bye（缩进球心）。
// 这里发回：cap:size（胶囊和浮窗量好的大小）、cap:act（点了什么）、cap:gone（缩完了）。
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
  bye = null;

function report() {
  emit("cap:size", {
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
  // 重新开始共享：上一次缩进球里的样子和模式状态清掉（自动提问每次默认关）
  st.mode = "ask";
  bye = null;
  pill.getAnimations().forEach((a) => a.cancel());
  pill.style.pointerEvents = "";
  document.body.classList.remove("in");
  popClose(false);
  report();
});

T.event.listen("cap:state", (e) => {
  const p = e.payload || {};
  st.mode = p.mode;
  st.paused = !!p.paused;
  if (p.instr) st.instr = p.instr;
  txt.textContent = p.text || "";
  txt.title = p.title || p.text || "";
  pill.classList.toggle("x-shpause", st.paused);
  pauseB.textContent = st.paused ? "继续" : "暂停";
  for (const b of pill.querySelectorAll("[data-m]")) b.setAttribute("aria-checked", String(b.dataset.m === st.mode));
});

T.event.listen("cap:place", (e) => {
  Object.assign(lay, e.payload);
  put();
});
T.event.listen("cap:at", (e) => {
  lay.x = e.payload.x;
  lay.y = e.payload.y;
  glass();
});
T.event.listen("cap:in", () => requestAnimationFrame(() => document.body.classList.add("in")));

// 停止：药丸缩进球心（原型 shStop：380ms cubic-bezier(.5,0,.75,0)，缩到 .12、淡出）
T.event.listen("cap:bye", (e) => {
  const { x, y, cx, cy } = e.payload;
  popClose(false);
  const ax = lay.x + lay.ox,
    ay = lay.y + lay.oy; // 药丸左上角在屏幕上的位置
  const w = pill.offsetWidth,
    h = pill.offsetHeight;
  bye = { x, y, ax, ay };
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
    if (!bye) return;
    const moved = Math.abs(window.screenX - bye.x) < 2 && Math.abs(window.screenY - bye.y) < 2;
    const ox = bye.ax - (moved ? bye.x : lay.x),
      oy = bye.ay - (moved ? bye.y : lay.y);
    pill.style.left = ox + "px";
    pill.style.top = oy + "px";
    if (an.playState === "running") requestAnimationFrame(follow);
  };
  requestAnimationFrame(follow);
  an.onfinish = () => {
    document.body.classList.remove("in");
    emit("cap:gone", {});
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
  if (!b) return;
  if (b.dataset.m) {
    if (b.dataset.m === "auto") popOpen();
    else {
      popClose(false);
      if (st.mode !== "ask") emit("cap:act", { a: "ask" });
    }
    return;
  }
  emit("cap:act", { a: b.dataset.a });
});
pop.querySelector("[data-b=no]").addEventListener("click", () => popClose(true));
pop.querySelector("[data-b=go]").addEventListener("click", () => {
  const v = ta.value.trim();
  if (v) st.instrSet = true;
  emit("cap:act", { a: "auto", instr: v });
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
