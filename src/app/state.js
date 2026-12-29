export const mutable = {};
export const ORB_SIZE = 96; // 原型基准直径；只有自选尺寸需要等比换算
export const orbScale = () => (S.cfg?.orb_size || ORB_SIZE) / ORB_SIZE;

// 对话卡片标题（原型 syncChat）：按码位截取，最多 16 个字，只有真的截断才加「…」
export const chatTitle = (s) => {
  const a = Array.from(s || "");
  return a.length > 16 ? a.slice(0, 16).join("") + "…" : s || "";
};

export let T,
  invoke,
  Channel,
  listen,
  appWin,
  LogicalSize,
  LogicalPosition,
  PhysicalPosition,
  jslog,
  $,
  body,
  orb,
  ask,
  PAD,
  CARD_W,
  CARD_H,
  CARD_MIN,
  CARD_MAX,
  CAP_W,
  CAP_H,
  OVER,
  BIG_W,
  bigH,
  S;

export function initState() {
  T = window.__TAURI__;
  ({ invoke, Channel } = T.core);
  ({ listen } = T.event);
  appWin = T.window.getCurrentWindow();
  ({ LogicalSize, LogicalPosition, PhysicalPosition } = T.dpi);
  // 前端出错时打到终端
  jslog = (m) => invoke("js_log", { msg: String(m) }).catch(() => {});
  window.addEventListener("error", (e) => jslog(e.message + " @" + e.lineno));
  window.addEventListener("unhandledrejection", (e) =>
    jslog(
      "promise: " +
        (e.reason && e.reason.message ? e.reason.message + " " : "") +
        ((e.reason && e.reason.stack) || e.reason),
    ),
  );
  $ = (s) => document.querySelector(s);
  body = document.body;
  orb = $("#orb");
  ask = $("#ask");
  // 尺寸（逻辑像素）
  PAD = 12;
  mutable.SMALL = ORB_SIZE + PAD * 2;
  // 收起时的窗口边长 = 小球直径 + 两边留白；小球大小在设置里能改（见 applyLook）
  // 展开后照原型：卡片 340 宽，胶囊 288 长；卡片在胶囊上居中，所以小球那一侧多出 OVER。
  // 卡片高度照原型 placeChat 随内容长：最矮 160，最高 min(480, 这一侧放得下的)；选上下方向时按 260 算放不放得下
  CARD_W = 340;
  CARD_H = 260;
  CARD_MIN = 160;
  CARD_MAX = 480;
  CAP_W = 288;
  CAP_H = 74; // 照原型胶囊 288×74，不随小球大小变（= style.css 的 --caph）
  OVER = (CARD_W - CAP_W) / 2;
  BIG_W = CARD_W + PAD * 2;
  // 留白 + 小球那一条 + 胶囊比小球多出的那半截（卡片从胶囊边算，见 style.css 的 #card margin）+ 间距 + 卡片
  bigH = (c = CARD_H) => PAD * 2 + (mutable.SMALL - PAD * 2) + (CAP_H - (mutable.SMALL - PAD * 2)) / 2 + 8 + c;
  S = {
    open: false,
    card: false, // 展开时对话卡片在不在（照原型：点小球只开胶囊，有内容才出卡片，见 window.js 的 showCard）
    pinned: false,
    busy: null, // 当前对话里正在生成的请求 id（别的对话在后台跑的不算）
    convId: null, // 历史里的对话 id
    msgs: [], // 发给模型的消息 {role, content}
    conv: null, // 当前对话（见 Conv，启动时建一个空的）。切走时它的气泡收进 conv.dom，在后台接着生成
    get attach() {
      return this.conv.attach; // 当前会话的附件（供窗口失焦判断等只读调用）
    },
    anchor: null, // 收起时小球窗口左上角（逻辑坐标）
    cfg: null,
    lastActive: Date.now(),
    tasks: [], // 这次打开以来发出的请求 {title, st: run|done|err|stop, t0, t1}
  };
}
