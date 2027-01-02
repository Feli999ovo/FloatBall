// 主 WebView 输入历史停写状态；清除数据时由受信命令派发事件，send.js 写入前直接判断。
export const ASK_HISTORY_STOP_EVENT = "fb-wipe-stop-ask-history";

let stopped = false;

export function canWriteAskHistory() {
  return !stopped;
}

export function stopAskHistoryWrites() {
  stopped = true;
}

if (typeof window !== "undefined") {
  window.addEventListener(ASK_HISTORY_STOP_EVENT, stopAskHistoryWrites);
}
