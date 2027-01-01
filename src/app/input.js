import { stop } from "./agents.js";
import { openSettings } from "./appearance.js";
import { askHistory } from "./conversation.js";
import { send } from "./send.js";
import { hideSlashMenu, pickedSkill } from "./slash.js";
import { $, ask, mutable, S } from "./state.js";
import { collapse } from "./window.js";

export function autosize() {
  ask.style.height = "auto";
  ask.style.height = Math.min(40, ask.scrollHeight) + "px";
}

export function initInput() {
  $("#stopBtn").onclick = stop;
  $("#capsule").addEventListener("submit", (e) => {
    e.preventDefault();
    hideSlashMenu();
    send();
  });
  ask.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      hideSlashMenu();
      // 照原型（ask 的 keydown）：什么都没写就回车 = 收起；有附件、正在发送时不收
      if (!ask.value.trim() && !S.attach.length && !S.sending) {
        if (pickedSkill()) {
          // 选了技能但没写内容：默认文字先放进可见的输入框，用户再按一次回车才发送
          ask.value = "试一下";
          ask.dispatchEvent(new Event("input", { bubbles: true }));
          ask.setSelectionRange(ask.value.length, ask.value.length);
          return;
        }
        ask.value = "";
        autosize();
        if (S.open) collapse();
        return;
      }
      send();
      return;
    }
    if (ask.selectionStart !== ask.selectionEnd || !askHistory.length) return;
    const caret = ask.selectionStart;
    if (e.key === "ArrowUp" && !ask.value.slice(0, caret).includes("\n")) {
      if (mutable.historyIndex < 0) mutable.historyDraft = ask.value;
      mutable.historyIndex = Math.min(mutable.historyIndex + 1, askHistory.length - 1);
    } else if (e.key === "ArrowDown" && mutable.historyIndex >= 0 && !ask.value.slice(caret).includes("\n")) {
      mutable.historyIndex--;
    } else return;
    e.preventDefault();
    ask.value = mutable.historyIndex < 0 ? mutable.historyDraft : askHistory[mutable.historyIndex];
    ask.setSelectionRange(e.key === "ArrowUp" ? 0 : ask.value.length, e.key === "ArrowUp" ? 0 : ask.value.length);
    autosize();
  });
  ask.addEventListener("input", () => {
    mutable.historyIndex = -1;
    autosize();
    S.lastActive = Date.now();
  });
  $("#setupBtn").onclick = openSettings;
  document.querySelectorAll("#empty .chips button").forEach(
    (b) =>
      (b.onclick = () => {
        ask.value = b.dataset.q;
        autosize();
        ask.focus();
      }),
  );
}
