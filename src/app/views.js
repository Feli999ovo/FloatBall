import { syncShare } from "./attach.js";
import { syncTmp, updateEmpty } from "./conversation.js";
import { loadHistory } from "./history.js";
import { rtRefresh } from "./routines.js";
import { $ } from "./state.js";
import { pendingCards, renderTasks } from "./tasks.js";
import { focusAsk } from "./window.js";

/* ───────── 视图 ───────── */
// hidden 仍同步告诉卡片测高、输入框和快捷键当前视图；滑出中的内容不能再被点击或聚焦。
function switchHistory(v) {
  const hist = $("#vHist"),
    open = v === "hist",
    button = $("#histBtn");
  button.setAttribute("aria-pressed", open);
  if (hist.hidden === !open) return;
  const restore = v === "chat" && hist.contains(document.activeElement);
  hist.hidden = hist.inert = !open;
  $("#card").classList.toggle("hist", open);
  const chatHead = $("#card > header"),
    histHead = $("#vHist > header");
  // 不复制按钮或事件。原历史入口在历史页就是返回键；新对话、钉住、停止和更多仍可用。
  const actions = [$("#pinMark"), $("#stopRow"), $("#newBtn")];
  if (open) {
    histHead.prepend(button);
    histHead.append(...actions, $("#moreBtn"));
  } else chatHead.append(...actions, button, $("#moreBtn"));
  chatHead.inert = $(".ctab").inert = $("#vChat").inert = open;
  button.title = open ? "返回对话" : "历史记录";
  button.setAttribute("aria-label", button.title);
  if (open || restore) button.focus({ preventScroll: true });
}

export function showView(v) {
  $("#feedPermission").hidden = true;
  $("#vChat").hidden = v !== "chat";
  const openingTasks = v === "task" && $("#vTask").hidden;
  $("#vTask").hidden = v !== "task";
  $("#tabChat").setAttribute("aria-selected", v !== "task");
  $("#tabTask").setAttribute("aria-selected", v === "task");
  $("#tabChat").tabIndex = v === "task" ? -1 : 0;
  $("#tabTask").tabIndex = v === "task" ? 0 : -1;
  $("#title").hidden = v === "task";
  // 交给终端是浮在对话上的面板（原型 #ho）：切到别的视图就关掉（原型：点「对话 | 任务」、历史、新对话都关）
  $("#vHo").hidden = true;
  $("#hoPkL").hidden = true;
  $("#vShare").hidden = v !== "share";
  $("#vSkill").hidden = v !== "skill";
  $("#card").classList.toggle("ho", v === "skill"); // 存为技能打开时把「对话 | 任务」和标题栏让给它：卡片只有 260 高
  $("#card").classList.toggle("task", v === "task"); // 原型 .x-taskon：任务页收起对话标题栏
  switchHistory(v);
  if (v === "hist") loadHistory();
  if (v === "task") {
    if (openingTasks && pendingCards.size) $("#tasks").scrollTop = 0;
    renderTasks();
    rtRefresh().then(renderTasks);
  }
  if (v === "chat") updateEmpty();
  syncTmp();
  syncShare();
}

export function initViews() {
  $("#tabChat").onclick = () => {
    showView("chat");
    focusAsk();
  };
  $("#tabTask").onclick = () => showView("task");
  $(".seg").addEventListener("keydown", (e) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    const toTask = $("#vTask").hidden;
    showView(toTask ? "task" : "chat");
    $(toTask ? "#tabTask" : "#tabChat").focus();
  });
}
