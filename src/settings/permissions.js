import { mk } from "./agent-form.js";
import { radio } from "./appearance.js";
import { reload } from "./startup.js";
import { $, invoke, mutable, toast } from "./state.js";

/* ───────── 权限（原型的 renderPerm）：权限模式、撤销总是允许、离开电脑时暂停 ───────── */
let saving = false;
async function savePerm(patch, success = "已保存") {
  if (saving) return false;
  saving = true;
  try {
    await invoke("save_perm", patch);
    await reload();
    toast(success);
    return true;
  } catch (e) {
    toast(String(e));
    return false;
  } finally {
    saving = false;
  }
}

export function renderPerm() {
  const stored = mutable.cfg.permission_mode;
  const mode = stored === "read_only" || stored === "auto" ? stored : "ask";
  radio("permMode", mode);
  for (const part of $("permRules").querySelectorAll("[data-mode]")) {
    part.hidden = !part.dataset.mode.split(" ").includes(mode);
  }
  $("permFolder").hidden = mode !== "auto";
  const dir = mutable.cfg.auto_write_dir;
  $("permFolderPath").textContent = dir ? `可写范围：${dir}` : "未选择可写文件夹，写入仍会询问。";
  $("permClear").hidden = !dir;
  const ul = $("alList"),
    list = mutable.cfg.always_allow || [];
  ul.innerHTML = "";
  $("alEmpty").hidden = list.length > 0;
  list.forEach((v, i) => {
    const li = mk("li");
    li.innerHTML = '<span><b></b><small></small></span><button type="button" class="x-sb">撤销</button>';
    li.querySelector("b").textContent = v.kind;
    li.querySelector("small").textContent = `范围：${v.scope || "全部"}`;
    const b = li.querySelector("button");
    b.setAttribute("aria-label", `撤销 ${v.kind} · ${v.scope}`);
    b.addEventListener("click", async () => {
      if (await savePerm({ alwaysAllow: list.filter((_, j) => j !== i) }, `已撤销：${v.kind} · ${v.scope}`)) {
        $("awaySw").focus({ preventScroll: true });
      }
    });
    ul.appendChild(li);
  });
  $("awaySw").setAttribute("aria-checked", !!mutable.cfg.pause_away);
}

export function initPermissions() {
  const group = $("permMode");
  group.addEventListener("click", (e) => {
    const b = e.target.closest("[role=radio]");
    if (b && b.getAttribute("aria-checked") !== "true") savePerm({ permissionMode: b.dataset.v });
  });
  group.addEventListener("keydown", (e) => {
    const d =
      e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!d) return;
    e.preventDefault();
    if (saving) return;
    const buttons = [...group.querySelectorAll("[role=radio]")];
    const i = buttons.indexOf(document.activeElement);
    const next = buttons[(i + d + buttons.length) % buttons.length];
    next.focus();
    next.click();
  });
  $("permChoose").addEventListener("click", () => savePerm({ writeFolder: "choose" }));
  $("permClear").addEventListener("click", async () => {
    if (await savePerm({ writeFolder: "clear" })) $("permChoose").focus({ preventScroll: true });
  });
  $("awaySw").addEventListener("click", () => savePerm({ pauseAway: !mutable.cfg.pause_away }));
}
