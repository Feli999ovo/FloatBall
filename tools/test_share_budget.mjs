// 共享「自动提问」严格金额预算离线单测：不连网、不调用真实模型、不启动界面。
import assert from "node:assert/strict";
import test from "node:test";
import {
  AUTO_LIMIT,
  AUTO_MAX_OUTPUT_TOKENS,
  AUTO_SHARE_MARKER,
  checkAutoReady,
  conservativeTextTokens,
  createAutoBudget,
  estimateAutoAsk,
  modelPrice,
  remainingBeforeAsk,
  remainingCny,
  reserveAutoAsk,
  settleAutoAsk,
  stopAuto,
} from "../src/app/share-budget.js";

// 有明确价格的离线假模型：每百万输入 $0.15、输出 $0.60，汇率 7.2。
const priced = {
  id: 1,
  model: "fake-priced",
  base_url: "https://api.openai.com/v1",
  provider: "OpenAI",
  input_cost: 0.15,
  output_cost: 0.6,
};
const baseInput = {
  model: priced,
  usdCny: 7.2,
  promptTokens: 1000,
  imageCount: 1,
  imageTokens: 500,
  maxOutputTokens: 500,
  outputCapEnforced: true,
  toolsEnabled: false,
};

test("有价且约束齐全时可估并通过（含图片估算）", () => {
  const est = estimateAutoAsk(baseInput);
  assert.equal(est.ok, true);
  // 输入 1500 tokens * 0.15 + 输出 500 tokens * 0.6 = 0.000525 USD -> * 7.2
  const expected = ((1500 * 0.15 + 500 * 0.6) / 1_000_000) * 7.2;
  assert.ok(Math.abs(est.cost - expected) < 1e-12);
  const state = createAutoBudget();
  const r = reserveAutoAsk(state, baseInput);
  assert.equal(r.ok, true);
  assert.equal(state.asks, 1);
  assert.equal(state.pending.id, r.id);
  assert.ok(Math.abs(remainingCny(state) - (1 - expected)) < 1e-12);
  const done = settleAutoAsk(state, r.id, { cost: 0.0004 });
  assert.equal(done.ok, true);
  assert.equal(done.actualKnown, true);
  assert.equal(state.pending, null);
  assert.ok(Math.abs(state.spentCny - 0.0004) < 1e-12);
  assert.equal(state.stopped, null);
});

test("未知价格一律先拦，不占次数、不发请求，只提示一次", () => {
  for (const bad of [
    { ...priced, input_cost: undefined },
    { ...priced, output_cost: null },
    { ...priced, input_cost: Number.NaN },
    { ...priced, output_cost: -1 },
  ]) {
    const state = createAutoBudget();
    const input = { ...baseInput, model: bad };
    const r = reserveAutoAsk(state, input);
    assert.equal(r.ok, false);
    assert.equal(r.code, "unknown_price");
    assert.equal(r.notice, true);
    assert.equal(state.asks, 0);
    assert.equal(state.pending, null);
    const again = reserveAutoAsk(state, input);
    assert.equal(again.ok, false);
    assert.equal(again.notice, false, "同一个共享只提示一次");
  }
  assert.equal(modelPrice(priced, 0), null, "汇率无效也算不出");
  assert.equal(modelPrice(priced, 7.2).input, 0.15);
});

test("输出上限缺失、未强制执行或超过 512 时先拦；有效时计入费用", () => {
  for (const input of [
    { ...baseInput, outputCapEnforced: false },
    { ...baseInput, maxOutputTokens: undefined },
    { ...baseInput, maxOutputTokens: 0 },
    { ...baseInput, maxOutputTokens: 1.5 },
  ]) {
    const state = createAutoBudget();
    const r = reserveAutoAsk(state, input);
    assert.equal(r.ok, false);
    assert.equal(r.code, "output_unbounded");
    assert.equal(state.pending, null);
  }
  const tooBig = reserveAutoAsk(createAutoBudget(), { ...baseInput, maxOutputTokens: 513 });
  assert.equal(tooBig.ok, false);
  assert.equal(tooBig.code, "output_too_large");
  const cheapOut = estimateAutoAsk({ ...baseInput, maxOutputTokens: 100 });
  const richOut = estimateAutoAsk({ ...baseInput, maxOutputTokens: 512 });
  assert.equal(cheapOut.ok && richOut.ok, true);
  assert.ok(richOut.cost > cheapOut.cost);
});

test("图片/音频估不出时先拦；估得出时计入输入 Token", () => {
  const state = createAutoBudget();
  const noImg = reserveAutoAsk(state, { ...baseInput, imageTokens: undefined });
  assert.equal(noImg.ok, false);
  assert.equal(noImg.code, "image_unpriced");
  assert.equal(state.pending, null);

  const noAudio = reserveAutoAsk(createAutoBudget(), {
    ...baseInput,
    audioCount: 1,
    audioTokens: undefined,
  });
  assert.equal(noAudio.ok, false);
  assert.equal(noAudio.code, "audio_unpriced");

  const noImgCost = estimateAutoAsk({ ...baseInput, imageCount: 0, imageTokens: undefined });
  const withImgCost = estimateAutoAsk(baseInput);
  assert.equal(noImgCost.ok && withImgCost.ok, true);
  assert.ok(withImgCost.cost > noImgCost.cost);

  const audio = estimateAutoAsk({ ...baseInput, audioCount: 1, audioTokens: 200 });
  const imgOnly = estimateAutoAsk(baseInput);
  assert.equal(audio.ok, true);
  assert.ok(audio.cost > imgOnly.cost);
});

test("可能工具多轮时先拦；明确禁用工具时可走通", () => {
  for (const toolsEnabled of [undefined, null, true]) {
    const state = createAutoBudget();
    const r = reserveAutoAsk(state, { ...baseInput, toolsEnabled });
    assert.equal(r.ok, false);
    assert.equal(r.code, "tools_multiturn");
    assert.equal(state.asks, 0);
  }
  assert.equal(estimateAutoAsk({ ...baseInput, toolsEnabled: false }).ok, true);
});

test("重试与不同备用模型都纳入最坏估算；备用无价先拦", () => {
  const base = estimateAutoAsk(baseInput);
  const onceRetry = estimateAutoAsk({ ...baseInput, retries: 1 });
  assert.equal(onceRetry.ok, true);
  assert.ok(Math.abs(onceRetry.cost - base.cost * 2) < 1e-12);

  const fallbackPriced = { ...priced, id: 2, model: "fake-fallback", input_cost: 0.3, output_cost: 1.2 };
  const withFallback = estimateAutoAsk({ ...baseInput, fallbackModel: fallbackPriced });
  assert.equal(withFallback.ok, true);
  assert.ok(withFallback.cost > base.cost && withFallback.fallbackCost > 0);

  const sameFallback = estimateAutoAsk({ ...baseInput, fallbackModel: { ...priced } });
  assert.ok(Math.abs(sameFallback.cost - base.cost) < 1e-12, "同一模型作备用不重复计费");

  const badFallback = reserveAutoAsk(createAutoBudget(), {
    ...baseInput,
    fallbackModel: { ...fallbackPriced, input_cost: undefined },
  });
  assert.equal(badFallback.ok, false);
  assert.equal(badFallback.code, "fallback_unpriced");
});

test("20 次上限：第 20 次仍可发，之后停并只提示一次", () => {
  const state = createAutoBudget();
  const input = { ...baseInput, promptTokens: 1, imageCount: 0, maxOutputTokens: 1 };
  for (let i = 0; i < AUTO_LIMIT.asks; i++) {
    const r = reserveAutoAsk(state, input);
    assert.equal(r.ok, true, `第 ${i + 1} 次应允许`);
    const s = settleAutoAsk(state, r.id, { cost: 0 });
    assert.equal(s.ok, true);
    assert.equal(s.notice, i === AUTO_LIMIT.asks - 1, "第 20 次结束才提示上限");
  }
  assert.equal(state.asks, 20);
  const blocked = reserveAutoAsk(state, input);
  assert.equal(blocked.ok, false);
  assert.equal(blocked.code, "asks");
  assert.equal(blocked.notice, false, "上限提示不重复弹");
});

test("¥1 上限：发送前按预估拦截，刚好到上限可发，超过不发", () => {
  // 构造每次约 ¥0.434 的估算（完整 ctx 40 万输入上限 + 512 输出）
  const unit = { ...baseInput, promptTokens: undefined, imageCount: 0, contextTokens: 400_000, maxOutputTokens: 512 };
  const est = estimateAutoAsk(unit);
  assert.equal(est.ok, true);
  const per = est.cost;
  assert.ok(per > 0.4 && per < 0.5, `每次约 ${per}`);
  const state = createAutoBudget();
  const r1 = reserveAutoAsk(state, unit);
  assert.equal(r1.ok, true);
  settleAutoAsk(state, r1.id, { cost: per });
  const r2 = reserveAutoAsk(state, unit);
  assert.equal(r2.ok, true);
  settleAutoAsk(state, r2.id, { cost: per });
  assert.ok(state.spentCny < 1);
  // 第三次 0.864+0.432 会超过 1，必须在发送前拦住
  const r3 = reserveAutoAsk(state, unit);
  assert.equal(r3.ok, false);
  assert.equal(r3.code, "estimate_over");
  assert.equal(r3.notice, true);
  assert.equal(state.asks, 2);
  assert.equal(state.pending, null);

  // 实际费用刚好累计到 ¥1 后停
  const exact = createAutoBudget();
  const a = reserveAutoAsk(exact, unit);
  assert.equal(a.ok, true);
  settleAutoAsk(exact, a.id, { cost: 0.5 });
  const b = reserveAutoAsk(exact, unit);
  assert.equal(b.ok, true);
  const s = settleAutoAsk(exact, b.id, { cost: 0.5 });
  assert.equal(s.limit !== null, true);
  assert.equal(s.notice, true);
  assert.equal(exact.stopped.code, "cny");
});

test("取消/出错/没收到费用回报：按预留估算保守计入并立即停车，只提示一次", () => {
  for (const info of [null, undefined, {}, { cost: null }, { tokens: 100 }, { cost: NaN }, { cost: -1 }]) {
    const state = createAutoBudget();
    const r = reserveAutoAsk(state, baseInput);
    assert.equal(r.ok, true);
    const s = settleAutoAsk(state, r.id, info);
    assert.equal(s.ok, true);
    assert.equal(s.actualKnown, false);
    assert.equal(s.notice, true);
    assert.ok(Math.abs(state.spentCny - r.cost) < 1e-12);
    assert.equal(state.stopped?.code, "unreported");
    const blocked = reserveAutoAsk(state, baseInput);
    assert.equal(blocked.ok, false);
    assert.equal(blocked.notice, false, "停车提示只出一次");
  }
});

test("可靠上下文上限作为完整输入上界再加输出，图片无需另造 token 数", () => {
  const ctxInput = {
    ...baseInput,
    contextTokens: 2000,
    maxOutputTokens: AUTO_MAX_OUTPUT_TOKENS,
    imageTokens: undefined,
  };
  const est = estimateAutoAsk(ctxInput);
  assert.equal(est.ok, true);
  assert.equal(est.promptTokens, 2000);
  assert.equal(est.outputTokens, AUTO_MAX_OUTPUT_TOKENS);
  // 输入用完整 ctx + 输出另算，不从 ctx 里扣输出
  const expected = ((2000 * 0.15 + AUTO_MAX_OUTPUT_TOKENS * 0.6) / 1_000_000) * 7.2;
  assert.ok(Math.abs(est.cost - expected) < 1e-12);

  for (const contextTokens of [undefined, 0, -1, 1.5]) {
    const input = { ...ctxInput, contextTokens };
    if (contextTokens == null) input.promptTokens = undefined;
    const r = reserveAutoAsk(createAutoBudget(), input);
    assert.equal(r.ok, false, `ctx=${contextTokens} 不能靠伪造值走通`);
    assert.ok(["context_missing", "prompt_missing"].includes(r.code));
  }
  // ctx 小于输出上限仍可估（输入独立限场景），输入/输出各自计入
  const smallCtx = estimateAutoAsk({ ...ctxInput, contextTokens: 100 });
  assert.equal(smallCtx.ok, true);
  assert.equal(smallCtx.promptTokens, 100);
  assert.equal(smallCtx.outputTokens, AUTO_MAX_OUTPUT_TOKENS);
  assert.equal(AUTO_SHARE_MARKER, "fb_auto_share");
  assert.equal(remainingBeforeAsk(createAutoBudget()), 1);
});

test("实际费用高于预估时按实际计入，超过上限就停", () => {
  const state = createAutoBudget();
  const r = reserveAutoAsk(state, baseInput);
  const s = settleAutoAsk(state, r.id, { cost: 1.2 });
  assert.equal(s.actualKnown, true);
  assert.equal(state.spentCny, 1.2);
  assert.equal(s.limit !== null, true);
  assert.equal(s.notice, true);
  assert.equal(state.stopped.code, "cny");
});

test("并发只允许一次在途；旧 id / 换共享后的迟到回调不影响新预算", () => {
  const state = createAutoBudget();
  const r = reserveAutoAsk(state, baseInput);
  assert.equal(r.ok, true);
  const second = reserveAutoAsk(state, baseInput);
  assert.equal(second.ok, false);
  assert.equal(second.code, "pending");
  assert.equal(second.notice, false, "并发跳过不提示");
  assert.equal(state.asks, 1);

  const stale = settleAutoAsk(state, r.id + 999, { cost: 0.1 });
  assert.equal(stale.ok, false);
  assert.equal(stale.stale, true);
  assert.equal(state.pending.id, r.id, "错 id 不释放当前预留");
  assert.equal(state.spentCny, 0);

  // 换共享：旧共享的迟到回调只结算旧 state，新共享预算独立
  const next = createAutoBudget();
  const oldDone = settleAutoAsk(state, r.id, { cost: 0.02 });
  assert.equal(oldDone.ok, true);
  assert.equal(next.spentCny, 0);
  assert.equal(next.asks, 0);
  const fresh = reserveAutoAsk(next, baseInput);
  assert.equal(fresh.ok, true);
  assert.equal(next.asks, 1);
  assert.equal(state.spentCny > 0, true);
});

test("开启前资格检查同样拦截无价/不可靠，但不占用次数；提示只出一次", () => {
  const state = createAutoBudget();
  const bad = checkAutoReady(state, { ...baseInput, model: { ...priced, input_cost: undefined } });
  assert.equal(bad.ok, false);
  assert.equal(bad.code, "unknown_price");
  assert.equal(bad.notice, true);
  assert.equal(state.asks, 0);
  assert.equal(state.pending, null);
  assert.equal(checkAutoReady(state, baseInput).notice, false);
  assert.equal(stopAuto(state, "x", "y").notice, false);

  const okState = createAutoBudget();
  assert.equal(checkAutoReady(okState, baseInput).ok, true);
  assert.equal(okState.asks, 0, "资格检查不消耗次数");
});

test("文本 Token 上界对中文按 UTF-8 字节保守估算，并加消息开销", () => {
  assert.ok(conservativeTextTokens("你好") >= 6);
  assert.ok(conservativeTextTokens(["a", "b"]) > conservativeTextTokens("ab"));
});
