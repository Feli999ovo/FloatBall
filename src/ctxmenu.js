// 右键菜单窗口（原型 #menu）。Rust 放好位置、截好底图后发 ctx:show；点一项、点别处、Esc 都通过 ctx_act 关掉。
const T = window.__TAURI__;
const invoke = T.core.invoke;
const menu = document.getElementById("menu");
const sub = document.getElementById("hzSub");
let open = false,
  hide;

// 两层共用窗口截到的同一张玻璃底图，位置相对窗口，不随菜单缩放。
function place(box, x, y) {
  box.style.left = x + "px";
  box.style.top = y + "px";
  box.style.setProperty("--bx", -x + "px");
  box.style.setProperty("--by", -y + "px");
}
function openSub(focus) {
  const right = menu.offsetLeft + menu.offsetWidth - 4;
  const x = menu.offsetLeft <= 8 ? right : menu.offsetLeft - sub.offsetWidth + 4;
  const y = menu.offsetTop + hide.offsetTop - 6;
  place(
    sub,
    Math.max(8, Math.min(x, innerWidth - sub.offsetWidth - 8)),
    Math.max(8, Math.min(y, innerHeight - sub.offsetHeight - 8)),
  );
  sub.inert = false;
  sub.classList.add("on");
  hide.setAttribute("aria-expanded", "true");
  if (focus) sub.querySelector("button").focus({ preventScroll: true });
}
function closeSub() {
  sub.classList.remove("on");
  sub.inert = true;
  hide?.setAttribute("aria-expanded", "false");
}
function close(id) {
  if (!open) return;
  open = false;
  closeSub();
  menu.classList.remove("on");
  invoke("ctx_act", { id: id || "" }).catch(() => {});
}
function fill(box, items) {
  box.replaceChildren();
  for (const it of items) {
    if (it.sep) box.appendChild(document.createElement("hr"));
    const b = document.createElement("button");
    b.type = "button";
    b.dataset.id = it.id;
    b.setAttribute("role", it.check == null ? "menuitem" : "menuitemcheckbox");
    b.textContent = it.label;
    if (it.check != null) {
      b.setAttribute("aria-checked", String(!!it.check));
      const ck = document.createElement("i");
      ck.className = "x-ck";
      ck.setAttribute("aria-hidden", "true");
      ck.textContent = "✓";
      b.appendChild(ck);
    }
    box.appendChild(b);
  }
}
T.event.listen("ctx:show", (e) => {
  const { items, bd, origin, menu_left = 8, hide_items = [] } = e.payload;
  closeSub();
  menu.classList.remove("on");
  menu.style.transformOrigin = origin || "0 0";
  place(menu, menu_left, 8);
  fill(menu, items);
  fill(sub, hide_items);
  hide = menu.querySelector('[data-id="toggle_ball"]');
  if (hide && hide_items.length) {
    hide.setAttribute("aria-haspopup", "menu");
    hide.setAttribute("aria-expanded", "false");
    hide.setAttribute("aria-controls", sub.id);
    const arrow = document.createElement("span");
    arrow.className = "x-hzar";
    arrow.setAttribute("aria-hidden", "true");
    arrow.textContent = "›";
    hide.appendChild(arrow);
  }
  document.body.style.setProperty("--bd", bd ? `url("${bd}")` : "none");
  menu.classList.toggle("glassy", !!bd);
  sub.classList.toggle("glassy", !!bd);
  open = true;
  // 照原型 openMenu：先去掉 on、强制回流，再同步加上 on，过渡从收到 ctx:show 的同一刻开始，
  // 不等下一帧（窗口显示前 rAF 会被节流）。
  void menu.offsetWidth;
  menu.classList.add("on");
  menu.focus({ preventScroll: true }); // 焦点放在菜单上（不高亮任何一项，和原型一样）；方向键从第一项开始
});
menu.addEventListener("pointerover", (e) => {
  const b = e.target.closest("button");
  if (!b) return;
  if (b === hide && sub.childElementCount) openSub(false);
  else closeSub();
});
document.addEventListener("pointerdown", (e) => {
  if (!e.target.closest(".x-menu")) close("");
});
document.addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (!b) return;
  if (b === hide && sub.childElementCount) return openSub(e.detail === 0);
  close(b.dataset.id);
});
document.addEventListener("keydown", (e) => {
  if (!open) return;
  if (e.key === "ArrowRight" && e.target === hide && sub.childElementCount) {
    e.preventDefault();
    return openSub(true);
  }
  if (!sub.inert && (e.key === "Escape" || e.key === "ArrowLeft")) {
    e.preventDefault();
    closeSub();
    return hide.focus({ preventScroll: true });
  }
  if (e.key === "Escape") return close("");
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault();
    const box = sub.contains(e.target) ? sub : menu;
    if (box === menu) closeSub();
    const bs = [...box.querySelectorAll("button")];
    if (!bs.length) return;
    const i = bs.indexOf(document.activeElement);
    const n =
      i < 0
        ? e.key === "ArrowDown"
          ? 0
          : bs.length - 1
        : (i + (e.key === "ArrowDown" ? 1 : bs.length - 1)) % bs.length;
    bs[n].focus();
  }
});
// 窗口四周的阴影也在 WebView 内，点那里不会触发失焦。
document.addEventListener("pointerdown", (e) => {
  if (e.target === document.body || e.target === document.documentElement) close("");
});
window.addEventListener("wheel", () => close(""), { passive: true });
// 点到菜单外（窗口失去焦点）就关掉
window.addEventListener("blur", () =>
  setTimeout(() => {
    if (!document.hasFocus()) close("");
  }, 60),
);
document.addEventListener("contextmenu", (e) => e.preventDefault());
