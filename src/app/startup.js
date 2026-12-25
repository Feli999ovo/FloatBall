import { applyLook, needsSetup } from "./appearance.js";
import { updateEmpty } from "./conversation.js";
import { screenCheck } from "./monitors.js";
import { mood } from "./orb.js";
import { showPeek } from "./peek.js";
import { initStage } from "./stage.js";
import { body, invoke, jslog, mutable, S } from "./state.js";
import { toast } from "./toast.js";
import { settle, stageCard, syncHover } from "./window.js";

function showConfigNotice(msg) {
  let shownOpen = false;
  const showOpen = () => {
    if (shownOpen) return;
    shownOpen = true;
    toast(msg);
  };
  if (S.open) {
    showOpen();
    return;
  }
  const ob = new MutationObserver(() => {
    if (!body.classList.contains("collapsed")) {
      ob.disconnect();
      showOpen();
    }
  });
  ob.observe(body, { attributes: true, attributeFilter: ["class"] });
  setTimeout(async () => {
    for (let i = 0; mutable.morphing && i < 20; i++) await new Promise((r) => setTimeout(r, 25));
    if (S.open) {
      ob.disconnect();
      showOpen();
    } else {
      showPeek(msg, true);
    }
  }, 100);
}

export function initStartup() {
  /* ───────── 启动 ───────── */
  (async () => {
    // 程序启动时（setup 里登记状态）可能还没准备好，页面就先来要配置了：失败就稍等再要，最多约 3 秒。
    // 要不到时小球照常显示，但贴边、悬停入口这些看配置的功能都不生效（Windows 真机录制里见过）
    for (let i = 0; i < 15 && !S.cfg; i++) {
      try {
        S.cfg = await invoke("get_config");
      } catch (e) {
        if (i === 0 || i === 14) jslog(`读配置失败（第 ${i + 1} 次）：${e}`);
        await new Promise((r) => setTimeout(r, 200));
      }
    }
    await initStage(applyLook, stageCard, syncHover);
    updateEmpty();
    mood("idle");
    settle(); // 上次贴着边：重新压平
    if (S.cfg && S.cfg.screen === "main") setTimeout(screenCheck, 300); // 固定在主屏：上次在副屏也挪回来
    // 还没设置模型：小球露出好奇的表情提醒一下，不自动展开，免得挡住屏幕
    if (needsSetup()) mood("curious", 4000);
    if (S.cfg && S.cfg.config_notice) showConfigNotice(S.cfg.config_notice);
  })();
}
