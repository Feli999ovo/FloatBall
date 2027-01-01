// 主 WebView 的输入回忆停写状态。这里只维护明确状态和受信停写事件，
// 不做 Storage.prototype / localStorage monkey patch，也不靠抛异常跳过写入。
// 清除数据时由受信命令派发 stop 事件：置停写并清空已登记的内存输入回忆。
// 下一段允许修改 send.js 后，在 localStorage.setItem("fb.askHistory", ...) 前直接用
// if (canWriteAskHistory()) 分支即可，不需要再靠异常。
export const ASK_HISTORY_STOP_EVENT = "fb-wipe-stop-ask-history";

let stopped = false;
const memory = new Set();

export function canWriteAskHistory() {
  return !stopped;
}

export function stopAskHistoryWrites() {
  if (stopped) return;
  stopped = true;
  for (const arr of memory) {
    if (Array.isArray(arr)) arr.length = 0;
  }
  memory.clear();
}

// 兼容当前 conversation.js 的接入点：只登记内存数组，不做代理、不改原型。
// 下一段接入 send.js 的 canWriteAskHistory() 后，可改为在 conversation.js 注册/清空。
export function guardAskHistory(arr) {
  if (Array.isArray(arr)) {
    if (stopped) arr.length = 0;
    else memory.add(arr);
  }
  return arr;
}

if (typeof window !== "undefined") {
  window.addEventListener(ASK_HISTORY_STOP_EVENT, () => {
    stopAskHistoryWrites();
  });
}
