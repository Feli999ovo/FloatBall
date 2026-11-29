import { $, invoke, jslog, mutable, T, toast } from "./state.js";

/* ───────── 通用：更新、诊断包 ───────── */

let info = null;

function sw(id) {
  return $(id).getAttribute("aria-checked") === "true";
}

/** 按更新状态画「有新版本 x.y.z · 更新说明 · 立即更新」和下面那行小字 */
export function renderUpdate(next) {
  if (next) info = next;
  const i = info || { state: "idle", current: "" };
  const cur = i.current ? `当前版本 ${i.current}` : "";
  const res = $("updRes");
  res.classList.toggle("bad", i.state === "failed");
  const line = {
    checking: "正在检查…",
    latest: `已是最新版本${i.current ? ` ${i.current}` : ""}`,
    // 关了自动检查就不会再自己试，不说「稍后会自动再试」
    failed: sw("updAuto") ? "检查失败，可能没联网。稍后会自动再试" : "检查失败，可能没联网",
    installing: i.progress == null ? "正在下载新版本…" : `正在下载新版本 ${i.progress}%`,
  }[i.state];
  res.textContent = line || cur;
  const has = (i.state === "available" || i.state === "installing" || i.state === "failed") && !!i.version;
  $("updNew").hidden = !has;
  if (has) $("updVer").textContent = i.version;
  $("updGo").disabled = i.state === "installing";
  $("updGo").textContent = i.state === "installing" ? "正在更新…" : "立即更新";
  $("updCheck").disabled = i.state === "checking" || i.state === "installing";
  $("updNotes").hidden = !i.page && !i.notes;
}

export async function renderGeneral() {
  $("updAuto").setAttribute("aria-checked", mutable.cfg ? mutable.cfg.update_check !== false : true);
  try {
    renderUpdate(await invoke("update_status"));
  } catch (e) {
    jslog(e);
  }
}

export function initGeneral() {
  info = null;
  T.event.listen("update", (e) => renderUpdate(e.payload));
  $("updAuto").addEventListener("click", async () => {
    const on = !sw("updAuto");
    $("updAuto").setAttribute("aria-checked", on);
    try {
      await invoke("save_update_prefs", { updateCheck: on });
      if (mutable.cfg) mutable.cfg.update_check = on;
    } catch (e) {
      $("updAuto").setAttribute("aria-checked", !on);
      toast(String(e));
    }
  });
  $("updCheck").addEventListener("click", async () => {
    renderUpdate({ ...(info || {}), state: "checking" });
    try {
      renderUpdate(await invoke("update_check"));
    } catch (e) {
      renderUpdate({ ...(info || {}), state: "failed" });
      jslog(e);
    }
  });
  $("updNotes").addEventListener("click", () => {
    if (info && info.page) invoke("open_url", { url: info.page }).catch((e) => toast(String(e)));
    else if (info && info.notes) toast(info.notes.slice(0, 80));
  });
  $("updGo").addEventListener("click", async () => {
    if (!info || !info.version) return;
    renderUpdate({ ...info, state: "installing", progress: 0 });
    try {
      // 成功时程序会重启，这里不会回来
      await invoke("update_install");
    } catch (e) {
      renderUpdate({ ...info, state: "available", progress: null });
      toast(String(e));
    }
  });
  $("diagGo").addEventListener("click", async () => {
    const b = $("diagGo");
    b.disabled = true;
    try {
      const path = await invoke("diag_export");
      $("diagRes").hidden = false;
      $("diagRes").textContent = `已保存：${path}`;
      toast("诊断包已导出");
    } catch (e) {
      toast(`导出失败：${e}`);
    } finally {
      b.disabled = false;
    }
  });
}
