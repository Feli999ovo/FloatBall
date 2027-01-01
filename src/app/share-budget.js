// 共享「自动提问」严格金额预算（纯逻辑：不碰 DOM / Tauri，便于离线测试）。
//
// 规则：
// - 单次共享沿用 20 次 / ¥1.00 的总额度；不再用 Token 数量兜底。
// - 每次自动提问前必须先算出一个可靠的「最坏情况」人民币估算；
//   未知价格、缺少输出上限、可能工具多轮、图片/音频估不出、备用模型无价等，
//   都在发请求之前拦下并停止自动提问，不能先发出去再靠事后 cost 事件补。
// - 首请求输入用完整可靠上下文上限（ctx）做保守上界，再加输出上限；有些服务按输入
//   独立限或输入单价更高，不能用 ctx - 输出上限缩小输入。没有可靠 ctx 时必须有明确
//   分项估算，禁止用拍脑袋的图片/上下文数值凑数。
// - 估算只覆盖调用方明确声明的请求数（含已知重试次数）；它是客户端预算保护，
//   不是服务商账单硬限，实际扣费仍以服务商为准。
// - 取消 / 出错 / 没收到费用回报时，按预留估算保守计入并立即停止自动提问。
// - 同一份共享同时只允许一次自动提问在途；换共享或旧回调迟到时按预留 id 忽略。

export const AUTO_LIMIT = Object.freeze({
  asks: 20,
  cny: 1,
});

// 自动提问强制输出上限（后端会真正写进 max_tokens 并在发请求前复核估算）。
export const AUTO_MAX_OUTPUT_TOKENS = 512;
// 仅自动提问请求在 content 数组里携带的标记；后端在发给模型前剥离。
export const AUTO_SHARE_MARKER = "fb_auto_share";

const EPS = 1e-9;
const encoder = new TextEncoder();

export function createAutoBudget() {
  return {
    asks: 0,
    spentCny: 0,
    pending: null, // { id, estimate }
    nextId: 1,
    stopped: null, // { code, reason }
    noticeShown: false,
  };
}

const finiteNumber = (v) => (typeof v === "number" && Number.isFinite(v) ? v : null);

// 价格来自配置里的 input_cost / output_cost（每百万 Token 的美元价），按 usd_cny 换成人民币。
export function modelPrice(model, usdCny) {
  if (!model || typeof model !== "object") return null;
  const input = finiteNumber(model.input_cost);
  const output = finiteNumber(model.output_cost);
  const fx = finiteNumber(usdCny);
  if (input == null || output == null || fx == null) return null;
  if (input < 0 || output < 0 || fx <= 0) return null;
  return { input, output, usdCny: fx };
}

export function utf8Bytes(text) {
  return encoder.encode(String(text ?? "")).length;
}

// 文本 Token 的保守上界：按 UTF-8 字节数算（任何按字节/字符切分的分词器都不会超过它），
// 再给每条消息加一点模板开销。真正的首请求还应加上系统提示词、记忆、历史与图片/音频估算。
export function conservativeTextTokens(parts, overheadPerMessage = 8) {
  const list = Array.isArray(parts) ? parts : [parts];
  let bytes = 0;
  for (const part of list) bytes += utf8Bytes(part);
  return bytes + Math.max(0, list.length) * overheadPerMessage;
}

function estimateCny(price, promptTokens, completionTokens) {
  const p = finiteNumber(promptTokens);
  const c = finiteNumber(completionTokens);
  if (p == null || c == null || p < 0 || c < 0) return null;
  const total = ((p * price.input + c * price.output) / 1_000_000) * price.usdCny;
  return Number.isFinite(total) && total >= 0 ? total : null;
}

const sameModel = (a, b) => {
  if (!b || b === a) return true;
  if (!a) return false;
  if (a === b) return true;
  if (a.id != null && b.id != null && a.id === b.id) return true;
  return (
    String(a.model || "") === String(b.model || "") &&
    String(a.base_url || "") === String(b.base_url || "") &&
    String(a.provider || "") === String(b.provider || "")
  );
};

const fail = (code, reason) => ({ ok: false, code, reason });

// 估算一次自动提问的最坏费用。input 必须由调用方给出可靠的首请求估算与约束：
// {
//   model, usdCny,
//   contextTokens,                // 模型明确支持的上下文上限（含输入+输出）；优先使用
//   promptTokens,                 // 无 contextTokens 时的首请求输入上界（不含图片/音频）
//   imageCount = 0, imageTokens,  // 有图片且不用 contextTokens 时必须给出可核验的图片 Token 估算
//   audioCount = 0, audioTokens,  // 有音频且不用 contextTokens 时必须给出可核验的音频 Token 估算
//   maxOutputTokens,              // 后端实际强制执行的输出上限
//   outputCapEnforced,            // 必须明确为 true，否则输出费用无上限，不可估
//   toolsEnabled,                 // 必须明确为 false；可能工具多轮时无法封顶
//   retries = 0,                  // 已知会发生的额外重试次数（每次按同请求重复计）
//   fallbackModel = null,         // 与主模型不同且配置了备用时，两边的费用都要能估
//   fallbackUsdCny = usdCny,
// }
export function estimateAutoAsk(input) {
  const {
    model,
    usdCny,
    contextTokens,
    promptTokens,
    imageCount = 0,
    imageTokens,
    audioCount = 0,
    audioTokens,
    maxOutputTokens,
    outputCapEnforced,
    toolsEnabled,
    retries = 0,
    fallbackModel = null,
    fallbackUsdCny = usdCny,
  } = input || {};

  if (toolsEnabled !== false) {
    return fail("tools_multiturn", "当前主控可能使用工具或多轮，自动提问费用无法可靠封顶");
  }
  if (outputCapEnforced !== true) {
    return fail("output_unbounded", "没有强制输出上限，估不出这次自动提问最多花多少");
  }
  const out = finiteNumber(maxOutputTokens);
  if (out == null || out <= 0 || !Number.isInteger(out)) {
    return fail("output_unbounded", "没有强制输出上限，估不出这次自动提问最多花多少");
  }
  if (out > AUTO_MAX_OUTPUT_TOKENS) {
    return fail("output_too_large", `自动提问输出上限不能超过 ${AUTO_MAX_OUTPUT_TOKENS}`);
  }
  const price = modelPrice(model, usdCny);
  if (!price) return fail("unknown_price", "当前模型没有可靠价格资料，不能自动提问");
  if (!Number.isInteger(retries) || retries < 0) {
    return fail("bad_retries", "重试次数不明确，算不出费用");
  }
  let promptTotal;
  if (contextTokens != null) {
    const ctx = finiteNumber(contextTokens);
    if (ctx == null || !Number.isInteger(ctx) || ctx <= 0) {
      return fail("context_missing", "模型缺少可靠的上下文上限，算不出自动提问费用");
    }
    // 最坏输入直接用完整 ctx（输入可能独立受限/输入单价更高），输出再另算 maxOut。
    promptTotal = ctx;
  } else {
    const prompt = finiteNumber(promptTokens);
    if (prompt == null || prompt < 0) {
      return fail("prompt_missing", "算不出这次自动提问要发多少输入");
    }
    if (!Number.isInteger(imageCount) || imageCount < 0) {
      return fail("image_unpriced", "算不出图片要花多少");
    }
    if (!Number.isInteger(audioCount) || audioCount < 0) {
      return fail("audio_unpriced", "算不出音频要花多少");
    }
    let extra = 0;
    if (imageCount > 0) {
      const t = finiteNumber(imageTokens);
      if (t == null || t < 0) return fail("image_unpriced", "算不出图片要花多少");
      extra += t * imageCount;
    }
    if (audioCount > 0) {
      const t = finiteNumber(audioTokens);
      if (t == null || t < 0) return fail("audio_unpriced", "算不出音频要花多少");
      extra += t * audioCount;
    }
    promptTotal = prompt + extra;
  }
  const primary = estimateCny(price, promptTotal, out);
  if (primary == null) return fail("estimate_failed", "费用估算失败，不能自动提问");
  const attempts = 1 + retries;
  let total = primary * attempts;
  let fallbackCost = 0;
  if (!sameModel(model, fallbackModel)) {
    const fp = modelPrice(fallbackModel, fallbackUsdCny);
    if (!fp) return fail("fallback_unpriced", "备用模型没有可靠价格资料，不能自动提问");
    const fc = estimateCny(fp, promptTotal, out);
    if (fc == null) return fail("estimate_failed", "备用模型费用估算失败，不能自动提问");
    fallbackCost = fc * attempts;
    total += fallbackCost;
  }
  if (!Number.isFinite(total) || total < 0) {
    return fail("estimate_failed", "费用估算失败，不能自动提问");
  }
  return {
    ok: true,
    cost: total,
    promptTokens: promptTotal,
    outputTokens: out,
    primaryCost: primary * attempts,
    fallbackCost,
  };
}

export function autoLimitReason(state) {
  if (!state) return null;
  if ((state.asks || 0) >= AUTO_LIMIT.asks) {
    return { code: "asks", reason: `自动提问已停：这次共享已自动提问 ${AUTO_LIMIT.asks} 次（上限）` };
  }
  if ((state.spentCny || 0) >= AUTO_LIMIT.cny - EPS) {
    return { code: "cny", reason: `自动提问已停：预估花费已到 ¥${AUTO_LIMIT.cny.toFixed(2)} 上限` };
  }
  return null;
}

// 停止自动提问；球上/胶囊只提示一次。返回本次是否应该提示。
export function stopAuto(state, code, reason) {
  state.stopped = { code, reason };
  const notice = !state.noticeShown;
  state.noticeShown = true;
  return { stopped: true, code, reason, notice };
}

export function remainingCny(state) {
  if (!state) return 0;
  const pending = state.pending?.estimate || 0;
  return Math.max(0, AUTO_LIMIT.cny - (state.spentCny || 0) - pending);
}

export function remainingBeforeAsk(state) {
  if (!state) return 0;
  return Math.max(0, AUTO_LIMIT.cny - (state.spentCny || 0));
}

// 发送自动提问前调用：先检查上限与估算，再占一次次数和预留金额。
// 返回 ok 时，调用方拿到 id，完成后必须用同一 id 调 settleAutoAsk。
export function reserveAutoAsk(state, input) {
  if (!state || typeof state !== "object") return fail("bad_state", "自动提问预算状态无效");
  if (state.pending) {
    return { ...fail("pending", "已有一次自动提问在途"), notice: false };
  }
  if (state.stopped) {
    return { ...fail(state.stopped.code, state.stopped.reason), notice: false };
  }
  const limit = autoLimitReason(state);
  if (limit) {
    return { ...fail(limit.code, limit.reason), ...stopAuto(state, limit.code, limit.reason) };
  }
  const est = estimateAutoAsk(input);
  if (!est.ok) {
    return { ...est, ...stopAuto(state, est.code, est.reason) };
  }
  const remaining = AUTO_LIMIT.cny - (state.spentCny || 0);
  if (est.cost > remaining + EPS) {
    const reason = `自动提问已停：这次预估约 ¥${est.cost.toFixed(2)}，会超过 ¥${AUTO_LIMIT.cny.toFixed(2)} 上限`;
    return { ...fail("estimate_over", reason), ...stopAuto(state, "estimate_over", reason) };
  }
  const id = state.nextId++;
  state.asks = (state.asks || 0) + 1;
  state.pending = { id, estimate: est.cost };
  return {
    ok: true,
    id,
    cost: est.cost,
    promptTokens: est.promptTokens,
    outputTokens: est.outputTokens,
    remainingCny: remaining - est.cost,
  };
}

// 回答结束 / 取消 / 出错时结算。info.cost 是后端 cost 事件折算后的人民币；
// 缺失（null / undefined / 非有限数 / 负数）时按预留估算保守计入并立即停止自动提问。
// 旧共享或已换绑的迟到回调传进来的 id 与当前 pending 不一致，直接忽略。
export function settleAutoAsk(state, id, info) {
  if (!state || !state.pending || state.pending.id !== id) {
    return { ok: false, stale: true };
  }
  const { estimate } = state.pending;
  state.pending = null;
  let notice = false;
  let actualKnown = false;
  let charged = estimate;
  if (info && typeof info === "object") {
    const cost = finiteNumber(info.cost);
    if (cost != null && cost >= 0) {
      actualKnown = true;
      charged = cost;
      state.spentCny = (state.spentCny || 0) + cost;
    }
  }
  if (!actualKnown) {
    state.spentCny = (state.spentCny || 0) + estimate;
    const r = stopAuto(state, "unreported", "自动提问已停：没拿到这次回答的费用，无法继续严格限额");
    notice = notice || r.notice;
  }
  const limit = autoLimitReason(state);
  if (limit) {
    const r = stopAuto(state, limit.code, limit.reason);
    notice = notice || r.notice;
  }
  return {
    ok: true,
    stale: false,
    actualKnown,
    charged,
    spentCny: state.spentCny || 0,
    limit: limit?.reason ?? null,
    reason: state.stopped?.reason ?? null,
    notice,
  };
}

// 判断当前共享是否还适合开启自动提问（不占用次数/金额，只做资格检查）。
// 用于点「自动提问」时先拦下无价/不可靠的配置，避免开启后再每个探测周期反复提示。
export function checkAutoReady(state, input) {
  if (!state || typeof state !== "object") return fail("bad_state", "自动提问预算状态无效");
  if (state.stopped) return { ...fail(state.stopped.code, state.stopped.reason), notice: false };
  const limit = autoLimitReason(state);
  if (limit) return { ...fail(limit.code, limit.reason), ...stopAuto(state, limit.code, limit.reason) };
  const est = estimateAutoAsk(input);
  if (!est.ok) return { ...est, ...stopAuto(state, est.code, est.reason) };
  const remaining = AUTO_LIMIT.cny - (state.spentCny || 0);
  if (est.cost > remaining + EPS) {
    const reason = `自动提问已停：这次预估约 ¥${est.cost.toFixed(2)}，会超过 ¥${AUTO_LIMIT.cny.toFixed(2)} 上限`;
    return { ...fail("estimate_over", reason), ...stopAuto(state, "estimate_over", reason) };
  }
  return { ok: true, cost: est.cost };
}
