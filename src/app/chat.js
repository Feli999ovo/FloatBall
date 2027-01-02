import { agSync, needOn } from "./agents.js";
import { msgsEl } from "./appearance.js";
import { askCard, budgetCard, fmtTok, lastText, leadModelName, toolPill } from "./approval.js";
import { addAiBubble, convs, doneMark, goConv, saveMsg, syncTmp } from "./conversation.js";
import { attachFavRow, syncFavRows } from "./favorites.js";
import { addSkillAction, hoOpen } from "./handoff.js";
import { autosize } from "./input.js";
import { md } from "./markdown.js";
import { mood, poke } from "./orb.js";
import { showPeek, syncPendingCards } from "./peek.js";
import { showBudgetWarning, syncProgress } from "./progress.js";
import { agentModel, renderChanges, renderReceipt, setMeta } from "./receipt.js";
import { addRewriteAction, rewriteForMessage } from "./rewrite-undo.js";
import { HO_RE, renderQueue, submitPrompt } from "./send.js";
import { availableSkill } from "./slash.js";
import { $, ask, Channel, invoke, mutable, orb, S } from "./state.js";
import { pendingCards, renderTasks, syncPending } from "./tasks.js";
import { fmtCny, handoffRow, teamRow } from "./team.js";
import { vcSpeak } from "./voice-finish.js";
import { showCard } from "./window.js";

export let chatSeq;

// 仅给当前气泡用。llm 的友好提示后可跟服务端原文，流式错误甚至可能整条都是原始诊断。
function changeErrorHint(message) {
  if (typeof message !== "string") return "";
  const [hint] = message.split("：", 1);
  const http = /^(API Key 不对或没有权限|接口地址或模型名不对|请求太频繁或额度用完了|模型服务那边出错了|请求失败)$/;
  if (http.test(hint.replace(/（\d{3}）$/, ""))) return hint;
  if (/^(连不上接口地址|连接超时|连接中断|读不懂返回内容|模型 90 秒没有回应，已停止)$/.test(hint)) return hint;
  const missingKey = "还没有填 API Key。右键小球 → 设置 → 模型。";
  if (message.endsWith(missingKey)) return missingKey;
  if (message === "还没有设置模型。右键小球 → 设置，添加一个模型。") return message;
  if (message === "定时任务的批准已失效") return message;
  const budget = /^(已用 \d+ tokens，到了单个任务的上限|已经走了 \d+ 步，到了最多步数)$/;
  return budget.test(message.replace(/（设置 → Agents → 预算），已停止$/, "")) ? message : "";
}

export function run(
  currentContent,
  conv = S.conv,
  plan = conv.plan,
  routineRun = null,
  reviewAgent = null,
  onDone = null,
  skill = null,
) {
  const id = "c" + Date.now() + "-" + ++chatSeq;
  // 独立技能只属于这一轮主控普通提问；审查、定时任务和后续轮次不继承。
  const forcedSkill = !routineRun && !reviewAgent && skill ? availableSkill(skill)?.id || null : null;
  const userMessage = conv.msgs.at(-1);
  const rewrite = rewriteForMessage(userMessage);
  const temporary = conv.tmp || conv.tmpChanging;
  const historyEpoch = conv.historyEpoch;
  const prompt = currentContent ?? userMessage.content;
  const codeTask = HO_RE.test(typeof prompt === "string" ? prompt : prompt[0].text);
  const here = () => conv === S.conv; // 这个对话是不是正显示在卡片里
  conv.busy = id;
  convs.add(conv);
  if (here()) {
    S.busy = id;
    syncTmp();
    $("#stopRow").hidden = false;
    mood("think");
  }
  const task = {
    title: routineRun?.title ?? (reviewAgent ? `审查 · ${reviewAgent.name}` : lastText(conv)),
    st: "run",
    t0: Date.now(),
    conv,
    rt: routineRun,
  };
  conv.task = task;
  S.tasks.unshift(task);
  renderTasks();
  syncProgress();
  const el = addAiBubble(conv);
  if (reviewAgent) {
    const title = document.createElement("strong");
    title.className = "review-title";
    title.textContent = task.title;
    el.prepend(title);
  }
  for (const item of conv.queue) el.parentNode.appendChild(item.el);
  renderQueue(conv);
  const scrollEnd = () => {
    if (here()) msgsEl.scrollTop = msgsEl.scrollHeight;
  };
  scrollEnd();
  let txt = el.querySelector(".txt");
  // out：整条回复（存历史、复制）；seg：当前这段文字。工具药丸把回复分成几段，药丸后面的字另起一段
  let out = "",
    seg = "",
    usage = null,
    raf = 0;
  const tools = new Map(),
    confirmations = new Map(),
    changes = [];
  const reviewModel = reviewAgent && agentModel(reviewAgent);
  const model = reviewAgent ? reviewModel?.name || reviewModel?.model || "" : leadModelName();
  const receipt = () => {
    renderReceipt(el, tools, confirmations, task, usage, model, changes);
    renderChanges(el, changes, conv);
  };
  // 只补历史，不把失败回执塞进模型上下文，重试仍认原来的 userMessage。
  async function saveChangeReceipt(text) {
    if (!changes.length || temporary) return;
    // 首条提问可能还在入库；没有对应历史时绝不凭回执新建对话。
    if (conv.id == null) await conv.history;
    if (conv.id == null || conv.tmp || conv.tmpChanging || conv.detached || conv.historyEpoch !== historyEpoch) return;
    // 沿用历史里未完成回复的后缀，重开时不会被当作完整回答存为技能。
    await saveMsg(conv, "assistant", `${text}\n\n（已停止）`, id);
  }
  const clearPending = (ask) => {
    if (pendingCards.delete(ask)) {
      syncPending();
      syncPendingCards(pendingCards, S.conv);
    }
  };
  const addPending = (ev, card, desc, safe) => {
    pendingCards.set(ev.ask, { conv, card, desc, call: ev.call, safe, go: () => goConv(conv) });
    if (S.open && conv === S.conv) showCard(); // 只开了胶囊时有等你确认的事：卡片出来
    syncPending();
    mood("wait");
  };
  const paint = () => {
    raf = 0;
    const live = conv.busy === id;
    txt.innerHTML =
      live && !seg ? "" : live ? md(seg + "\uE000").replace("\uE000", '<span class="cur"></span>') : md(seg);
    scrollEnd();
  };
  const ch = new Channel();
  ch.onmessage = (ev) => {
    if (conv.busy !== id) return;
    if (ev.type === "delta") {
      out += ev.text;
      seg += ev.text; // 说话时保持思考的光点（照原型：流式输出时是 think）
      if (!raf) raf = requestAnimationFrame(paint);
    } else if (ev.type === "step") {
      task.step = ev.used;
      task.lim = ev.limit;
      syncProgress();
    } else if (ev.type === "change") {
      changes.push(ev.change);
    } else if (ev.type === "tool") {
      tools.set(ev.call, ev);
      if (ev.status !== "wait") {
        for (const [ask, pending] of pendingCards) {
          if (pending.conv !== conv || pending.call !== ev.call) continue;
          pending.card.querySelectorAll("button,input").forEach((control) => (control.disabled = true));
          clearPending(ask);
        }
      }
      toolPill(el, ev);
      if (seg) {
        txt.classList.remove("cursor");
        txt.innerHTML = md(seg);
        seg = "";
        out += "\n\n";
        const t2 = document.createElement("div");
        t2.className = "txt cursor";
        txt = t2;
      }
      el.insertBefore(txt, el.querySelector(".meta"));
      if (ev.status === "run" && here()) mood("work");
      scrollEnd();
    } else if (ev.type === "team") {
      tools.set(ev.call, { name: `交给 ${ev.agent}`, status: ev.status });
      teamRow(el, ev);
      if (seg) {
        txt.classList.remove("cursor");
        txt.innerHTML = md(seg);
        seg = "";
        out += "\n\n";
        const t2 = document.createElement("div");
        t2.className = "txt cursor";
        txt = t2;
      }
      el.insertBefore(txt, el.querySelector(".meta"));
      task.teamCalls ||= new Map();
      task.teamCalls.set(ev.call, ev.status);
      task.team = [...task.teamCalls.values()].some((s) => s === "run" || s === "wait");
      if (here()) {
        if (!S.open) {
          if (/\bs-(idle|think)\b/.test(orb.className)) mood("work");
        } else if (/\bs-(think|work)\b/.test(orb.className)) mood("idle");
      }
      scrollEnd();
    } else if (ev.type === "handoff") {
      handoffRow(el, ev);
      scrollEnd();
    } else if (ev.type === "budgetWarning") {
      showBudgetWarning(ev.kind);
    } else if (ev.type === "budget") {
      const card = budgetCard(el, ev, task, () => clearPending(ev.ask));
      addPending(ev, card, "预算用完，已暂停", "预算用完，已暂停");
      if (!S.open || !here()) showPeek(`预算用完，已暂停：${task.title}`, false, () => goConv(conv));
      scrollEnd();
    } else if (ev.type === "ask") {
      confirmations.set(ev.ask, null);
      const card = askCard(el, ev, (allow) => {
        confirmations.set(ev.ask, allow);
        clearPending(ev.ask);
      });
      addPending(ev, card, ev.desc, [ev.hi ? "高风险" : "", ev.kind || "操作"].filter(Boolean).join(" · "));
      syncPendingCards(pendingCards, S.conv);
      scrollEnd();
    } else if (ev.type === "usage") {
      usage = ev;
    } else if (ev.type === "cost") {
      usage = { ...(usage || {}), cost: ev.amount };
    } else if (ev.type === "done") {
      finish();
      txt.classList.remove("cursor");
      paint();
      out = out.replace(/\n\n$/, "");
      if (!out) {
        txt.textContent = "（模型没有返回内容）";
      }
      const answer = { role: "assistant", content: out };
      conv.msgs.push(answer);
      const saved = saveMsg(conv, "assistant", out, changes.length ? id : null, null, answer).catch(() => null);
      const used = usage && usage.prompt + usage.completion;
      const cost = Number.isFinite(usage?.cost)
        ? ` · 约 ${fmtCny(usage.cost)}${Number(S.cfg?.usd_cny) === 7.2 ? "（默认汇率）" : ""}`
        : "";
      const usageLine = used ? `${model} · ${fmtTok(used)} tokens${cost}` : `${model}${cost}`;
      setMeta(el, tools.size ? "" : usageLine);
      receipt();
      const meta = el.querySelector(".meta");
      addRewriteAction(meta, rewrite, out);
      if (plan && !reviewAgent) {
        const execute = document.createElement("button");
        execute.textContent = "改成执行";
        execute.onclick = () => {
          conv.plan = false;
          goConv(conv);
          syncTmp();
          ask.value = "按上面的方案执行";
          autosize();
          ask.focus();
          mutable.historyIndex = -1;
        };
        meta.appendChild(execute);
      }
      if (!reviewAgent && codeTask && (S.cfg.handoff || {}).hint !== false) {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "ho-hint";
        b.textContent = "交给终端";
        b.onclick = () => {
          goConv(conv, false); // 光标交给面板，不让输入框随后抢走
          hoOpen();
        };
        meta.appendChild(b);
      }
      addSkillAction(conv, meta, prompt, out);
      attachFavRow(el, conv, answer);
      saved.then((msgId) => {
        if (msgId != null) el._msgId = msgId;
        syncFavRows();
      });
      // 尾帧 rAF 已取消，终态 DOM 装完后必须再贴底一次，避免新增 meta、回执和收藏行后停在旧底部。
      scrollEnd();
      mood("done", 1500);
      if (here()) vcSpeak(el, out);
      if (onDone) onDone({ tokens: used || 0, cost: Number.isFinite(usage?.cost) ? usage.cost : null });
      // 在后台做完的：球角上记一个数，点开回到那条对话（照原型：完成时小球开心 + 角标）
      if (!S.open || !here()) {
        if (!here()) doneMark(conv);
        poke();
        showPeek(out || "回复好了", false, here() ? null : () => goConv(conv));
      }
      const next = conv.queue.findIndex((item) => !item.paused);
      if (next >= 0) {
        const [item] = conv.queue.splice(next, 1);
        item.el.remove();
        submitPrompt(conv, item);
      }
    } else if (ev.type === "error") {
      finish("err");
      txt.classList.remove("cursor");
      el.classList.add("err");
      if (changes.length) {
        const note = "本轮出错，文件已有改动。";
        paint();
        const status = document.createElement("div");
        const hint = changeErrorHint(ev.message);
        status.textContent = hint ? `${note} ${hint}` : note;
        txt.after(status);
        saveChangeReceipt(out.trim() ? `${out}\n\n${note}` : note).catch(() => {});
      } else txt.textContent = ev.message;
      const noKey = /API Key|设置/.test(ev.message);
      setMeta(el, "", {
        retry: routineRun
          ? null // 定时派发已去重；需要重试时从任务详情「立即测试」发起。
          : (event) => {
              if (conv.busy || conv.msgs.at(-1) !== userMessage) return;
              if (changes.length)
                event.currentTarget.remove(); // 保留原任务的改动清单，只移除重试按钮
              else el.remove();
              goConv(conv);
              run(currentContent, conv, plan, null, reviewAgent, null, skill);
            },
        settings: noKey,
      });
      receipt();
      if (onDone) onDone(null);
      mood("error", 4000);
      if (!here()) doneMark(conv);
    }
  };
  function finish(st = "done") {
    if (raf) cancelAnimationFrame(raf);
    if (conv.busy === id) {
      conv.busy = conv.stop = null;
      convs.delete(conv);
    }
    for (const [ask, pending] of pendingCards) if (pending.conv === conv) pendingCards.delete(ask);
    if (st !== "done") for (const item of conv.queue) item.paused = true;
    renderQueue(conv);
    if (here()) {
      S.busy = S.stopFn = null;
      $("#stopRow").hidden = true;
      syncTmp();
    }
    if (Object.keys(S.agBusy).length && !convs.size) {
      S.agBusy = {};
      agSync();
    }
    needOn(pendingCards.size > 0);
    syncPendingCards(pendingCards, S.conv);
    if (task.st === "run") {
      task.st = st;
      task.t1 = Date.now();
      renderTasks();
      syncProgress(st === "done");
      if (task.rt)
        invoke("routine_done", {
          id: task.rt.id,
          approval: task.rt.approval,
          ok: st === "done",
          note: { done: task.rt.note, err: "运行失败，下次按时重试", stop: "已停止" }[st] || "",
        }).catch(() => {});
    }
  }
  el._stop = () => {
    if (conv.busy !== id) return;
    invoke("cancel_chat", { id }).catch(() => {});
    finish("stop");
    txt.classList.remove("cursor");
    el.querySelectorAll(".x-ap button, .x-ap input").forEach((b) => (b.disabled = true));
    let answer = null,
      saved = null;
    if (changes.length && !out.trim()) out = "";
    if (out) {
      txt.innerHTML = md(seg);
      answer = { role: "assistant", content: out };
      conv.msgs.push(answer);
      saved = saveMsg(conv, "assistant", out + "\n\n（已停止）", changes.length ? id : null, null, answer).catch(
        () => null,
      );
    } else {
      txt.textContent = "（已停止）";
      saveChangeReceipt("文件已有改动。").catch(() => {});
    }
    setMeta(el, tools.size ? "" : "已停止");
    receipt();
    if (answer) {
      attachFavRow(el, conv, answer);
      saved.then((msgId) => {
        if (msgId != null) el._msgId = msgId;
        syncFavRows();
      });
    }
    if (onDone) onDone(null);
    if (here() || !convs.size) mood("idle");
  };
  conv.stop = el._stop;
  if (here()) S.stopFn = el._stop;
  const messages =
    currentContent === undefined ? conv.msgs : [...conv.msgs.slice(0, -1), { role: "user", content: currentContent }];
  invoke("chat", {
    id,
    messages: messages.map(({ role, content }) => ({ role, content })),
    temporary,
    plan,
    routineRun: routineRun && { id: routineRun.id, approval: routineRun.approval, due: routineRun.due },
    reviewAgent: reviewAgent?.id ?? null,
    skill: forcedSkill,
    onEvent: ch,
  }).catch((e) => ch.onmessage({ type: "error", message: String(e) }));
}

export function initChat() {
  chatSeq = 0;
}
