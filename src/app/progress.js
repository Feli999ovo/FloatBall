import { $, orb, S } from "./state.js";

// 小球进度环：后台有任务在跑时，收起也能看到「在忙、大概到哪了」。
// 显示条件（收起、没睡、有任务在跑）在 CSS 里；这里只算进度、写 data-prog / title。
// 进度不假装精确：有步数上限按 已走/上限 填，最多 90%，完成时补满再淡出；几个任务一起跑取最慢的；
// 有任务拿不到步数（后端没发 step 事件）就转圈，不显示进度。
const CAP = 0.9;
let fadeT = 0;
let budgetT = 0;

export function showBudgetWarning(kind) {
  const badge = $("#orbBudget");
  const label = { tokens: "词元", steps: "步数", parallel: "并行" }[kind];
  badge.textContent = `${label} ≥80%`;
  // 最后一轮才报用量也能看见：预警自己消失，不抢完成气泡、不改任务状态。
  clearTimeout(budgetT);
  budgetT = setTimeout(() => {
    badge.textContent = "";
  }, 6000);
}

export function syncProgress(justDone = false) {
  const ring = orb.querySelector(".prog-v"),
    num = orb.querySelector(".prog-n");
  const run = S.tasks.filter((t) => t.st === "run");
  clearTimeout(fadeT);
  if (!run.length) {
    orb.removeAttribute("title");
    delete orb.dataset.progN;
    if (justDone && orb.dataset.prog) {
      // 补满 → 淡出（和「开心」表情、左上角完成数同时出现，不另加动画）
      orb.dataset.prog = "full";
      ring.style.strokeDashoffset = "0";
      fadeT = setTimeout(() => {
        delete orb.dataset.prog;
      }, 500);
    } else delete orb.dataset.prog;
    return;
  }
  let slow = null;
  for (const t of run) {
    if (!(t.lim > 0)) {
      slow = null;
      break;
    }
    if (!slow || t.step / t.lim < slow.step / slow.lim) slow = t;
  }
  const n = run.length;
  if (slow) {
    orb.dataset.prog = "run";
    ring.style.strokeDashoffset = String(100 - Math.round(Math.min(CAP, slow.step / slow.lim) * 100));
    orb.title = `${n} 个任务在跑 · 第 ${slow.step}/${slow.lim} 步`;
  } else {
    orb.dataset.prog = "spin";
    ring.style.strokeDashoffset = "";
    orb.title = `${n} 个任务在跑`;
  }
  // 任务数放环底部正中：左上 .dn、右上「!」都在上半圈，底部不挤，贴哪边都不用换位置；只有 1 个任务时不写数字
  num.dataset.n = n;
  if (n > 1) orb.dataset.progN = n;
  else delete orb.dataset.progN;
}
