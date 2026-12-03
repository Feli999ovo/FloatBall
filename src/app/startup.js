import { applyLook, needsSetup } from "./appearance.js";
import { updateEmpty } from "./conversation.js";
import { screenCheck } from "./monitors.js";
import { mood } from "./orb.js";
import { stage } from "./stage.js";
import { invoke, jslog, S } from "./state.js";
import { settle } from "./window.js";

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
    await stage.ready;
    applyLook();
    updateEmpty();
    mood("idle");
    settle(); // 上次贴着边：重新压平
    if (S.cfg && S.cfg.screen === "main") setTimeout(screenCheck, 300); // 固定在主屏：上次在副屏也挪回来
    // 还没设置模型：小球露出好奇的表情提醒一下，不自动展开，免得挡住屏幕
    if (needsSetup()) mood("curious", 4000);
  })();
}
