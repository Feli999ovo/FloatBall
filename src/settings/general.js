import { $, invoke, jslog, mutable, T, toast } from "./state.js";

/* ───────── 通用：更新、悬浮球回收站、诊断包 ───────── */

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

/** 回收站大小：「12 个文件 · 3.4 MB」，没有文件写「空」 */
export function trashSize(t) {
  if (!t || !t.files) return "空";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let n = t.bytes;
  let u = 0;
  while (n >= 1024 && u < units.length - 1) {
    n /= 1024;
    u++;
  }
  const num = u === 0 ? String(n) : n.toFixed(1).replace(/\.0$/, "");
  return `${t.files} 个文件 · ${num} ${units[u]}`;
}

async function renderTrash() {
  try {
    $("trashSize").textContent = trashSize(await invoke("trash_info"));
  } catch (e) {
    jslog(e);
  }
}

export async function renderGeneral() {
  $("updAuto").setAttribute("aria-checked", mutable.cfg ? mutable.cfg.update_check !== false : true);
  renderTrash();
  try {
    renderUpdate(await invoke("update_status"));
  } catch (e) {
    jslog(e);
  }
}

export function initGeneral() {
  info = null;
  let wipeToken = null;
  let wipeBusy = false;
  let wipeStopped = false;
  const wipeStatus = (text, bad) => {
    const el = $("wipeRes");
    el.textContent = text;
    el.classList.toggle("bad", !!bad);
  };
  const resetWipe = () => {
    wipeToken = null;
    wipeBusy = false;
    $("wipeConfirm").hidden = true;
    $("wipeGo").disabled = false;
    $("wipeConfirmGo").disabled = false;
    $("wipeCancel").disabled = false;
    $("wipeExit").disabled = false;
  };
  const showWipeExit = () => {
    $("wipeExitRow").hidden = false;
  };
  resetWipe();
  $("wipeExitRow").hidden = true;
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
  $("trashGo").addEventListener("click", () => {
    invoke("open_trash").catch((e) => toast(`打开失败：${e}`));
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
  $("wipeGo").addEventListener("click", async () => {
    if (wipeBusy) return;
    wipeBusy = true;
    $("wipeGo").disabled = true;
    try {
      const challenge = await invoke("wipe_prepare");
      wipeToken = challenge.token;
      $("wipeConfirm").hidden = false;
      wipeStatus("请再确认一次", false);
      $("wipeCancel").focus({ preventScroll: true });
    } catch (e) {
      wipeStatus(String(e), true);
      wipeToken = null;
      $("wipeConfirm").hidden = true;
    } finally {
      wipeBusy = false;
      $("wipeGo").disabled = false;
    }
  });
  $("wipeCancel").addEventListener("click", () => {
    resetWipe();
    wipeStatus("已取消", false);
  });
  $("wipeConfirmGo").addEventListener("click", async () => {
    if (wipeBusy || !wipeToken) return;
    wipeBusy = true;
    const token = wipeToken;
    wipeToken = null;
    $("wipeConfirmGo").disabled = true;
    $("wipeCancel").disabled = true;
    $("wipeGo").disabled = true;
    $("wipeExitRow").hidden = true;
    wipeStatus("正在清除，完成后可退出应用", false);
    try {
      const report = await invoke("wipe_all_data", { token });
      wipeStopped = true;
      const residual = (report.residual || []).join("；");
      if (report.complete && !residual) {
        $("wipeConfirm").hidden = true;
        wipeStatus("已清除，应用将退出", false);
      } else if (report.complete) {
        resetWipe();
        showWipeExit();
        wipeStatus(`已清除可清除的数据，但以下缓存未清理：${residual}。写入已停止，可重试或退出应用后重新打开。`, true);
      } else {
        const failures = (report.failures || []).concat(report.residual || []).join("；");
        resetWipe();
        showWipeExit();
        wipeStatus(`清除未完成：${failures || "请重试"}。写入已停止，可重试或退出应用后重新打开。`, true);
      }
    } catch (e) {
      const raw = String(e);
      const marked = raw.startsWith("写入已停止：");
      if (marked) wipeStopped = true;
      const stopped = wipeStopped;
      const msg = marked ? raw.replace(/^写入已停止：\s*/, "") : raw;
      resetWipe();
      if (stopped) {
        showWipeExit();
        wipeStatus(`${msg}。写入已停止，可重试或退出应用后重新打开。`, true);
      } else {
        wipeStatus(`${msg}。可重试。`, true);
      }
    }
  });
  $("wipeExit").addEventListener("click", async () => {
    $("wipeExit").disabled = true;
    try {
      await invoke("wipe_exit");
    } catch (e) {
      $("wipeExit").disabled = false;
      wipeStatus(String(e), true);
    }
  });
}
