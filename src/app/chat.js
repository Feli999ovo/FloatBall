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
      txt.textContent = ev.message;
      const noKey = /API Key|设置/.test(ev.message);
      setMeta(el, "", {
        retry: routineRun
          ? null // 定时派发已去重；需要重试时从任务详情「立即测试」发起。
          : () => {
              if (conv.busy || conv.msgs.at(-1) !== userMessage) return;
              el.remove();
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
    invoke("cancel_chat", { id }).catch(() => {});
    finish("stop");
    txt.classList.remove("cursor");
    el.querySelectorAll(".x-ap button, .x-ap input").forEach((b) => (b.disabled = true));
    let answer = null,
      saved = null;
    if (out) {
      txt.innerHTML = md(seg);
      answer = { role: "assistant", content: out };
      conv.msgs.push(answer);
      saved = saveMsg(conv, "assistant", out + "\n\n（已停止）", changes.length ? id : null, null, answer).catch(
        () => null,
      );
    } else txt.textContent = "（已停止）";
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
    temporary: conv.tmp || conv.tmpChanging,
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
