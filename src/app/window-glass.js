import { closeShareView } from "./attach.js";
import { closeSkillDraft } from "./handoff.js";
import { glanceAt } from "./orb.js";
import { closeFeedPermission } from "./selection.js";
import { pickedSkill } from "./slash.js";
import { host } from "./stage.js";
import { $, appWin, ask, S, T } from "./state.js";
import { showView } from "./views.js";
import { collapse } from "./window.js";

// 小球和胶囊的玻璃不再按身后亮度加深：材质照原型（lens.js），中心压暗 + 深海军蓝偏色 + 厚边带，白底上也看得清。
// 球身后的桌面由 lens.js 截（lens_backdrop），胶囊用展开卡片的毛玻璃底图（window.js grabBackdrop）。

export function initWindowGlass() {
  // 点别处：没在生成、没固定、输入框是空的 → 收起
  // 右键菜单是另一个小窗口，打开时焦点在它那里：这时别把卡片收起来
  T.event.listen("ctx", (e) => {
    S.ctx = !!e.payload;
    if (!S.ctx) glanceAt(null);
  });
  T.event.listen("ctx:glance", (e) => glanceAt(e.payload));
  appWin.onFocusChanged(({ payload: focused }) => {
    if (focused || !S.open || S.pinned || S.busy || S.ctx || S.sending) return;
    if (ask.value.trim() || S.attach.length || pickedSkill()) return;
    setTimeout(() => {
      if (!document.hasFocus() && !S.ctx) collapse();
    }, 150);
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !e.isComposing && S.open) {
      if (host) return void collapse();
      if (!$("#feedPermission").hidden) closeFeedPermission();
      else if (!$("#vShare").hidden) closeShareView();
      else if (!$("#vSkill").hidden) closeSkillDraft();
      // 生成中 / 等确认时也只收起（照原型）：任务在后台接着跑，球上显示思考 / 工作 / 等确认；停止只走卡片里的「停止生成」
      else if (!$("#vChat").hidden) collapse();
      else showView("chat");
    }
  });
}
