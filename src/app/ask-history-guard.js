// 清除数据时在 fb.askHistory 的实际写入点停写：
// send.js 在 try 里执行 localStorage.setItem("fb.askHistory", JSON.stringify(askHistory))；
// 停写后序列化 askHistory 会抛错并被 send.js 自己的 catch 吞掉，setItem 不会执行。
// 不修改 Storage.prototype，也不修改 send.js。
let stopped = false;

if (typeof window !== "undefined") {
  window.addEventListener("fb-wipe-stop-ask-history", () => {
    stopped = true;
  });
}

export function guardAskHistory(arr) {
  return new Proxy(arr, {
    get(target, prop, receiver) {
      if (stopped && prop === "toJSON") {
        throw new Error("ask history writes stopped");
      }
      return Reflect.get(target, prop, receiver);
    },
  });
}
