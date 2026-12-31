import { mk } from "./agent-form.js";
import { radio, savePrefs, sw } from "./appearance.js";
import { $, mutable } from "./state.js";

function serviceNote(model, id, count) {
  if (!model) {
    if (id === 0) return "还没有添加模型，请先在「模型」里添加支持语音识别的模型。";
    return count ? "原模型已失效，请重新选择。" : "原模型已失效，请先在「模型」里添加模型，再回来重新选择。";
  }
  const which = id === 0 ? "默认模型" : "所选模型";
  if (!model.no_key && !model.has_key) return `${which}还没填 API Key，请在「模型」里补上，或改选其他模型。`;
  const access = model.no_key ? "接口地址，无需 API Key" : "接口地址和 API Key";
  return `用${which}的${access}。DeepSeek 等没有语音识别的服务商用不了。`;
}

export function renderVoice() {
  const a = document.activeElement && document.activeElement.id;
  $("vcLang").value = mutable.vcCfg.lang;
  radio("vcAfter", mutable.vcCfg.after);
  const prov = mutable.vcCfg.engine === "provider";
  radio("vcEng", prov ? "provider" : "system");
  $("vcSysNote").textContent = prov
    ? "录音会发给下面选的模型服务商识别。"
    : mutable.cfg.platform === "windows"
      ? "用 Windows 自带的听写，不用配模型。要先打开 Windows 设置 → 隐私和安全性 → 语音里的「联机语音识别」，录音可能经微软云端处理。"
      : mutable.cfg.platform === "macos"
        ? "用 macOS 自带的本机识别，不用配模型，录音不离开这台 Mac。第一次用会弹系统授权；没下载对应语言时去 系统设置 → 键盘 → 听写 下载。"
        : "这个系统没有自带语音识别，请改用模型服务商。";
  document.querySelector(".x-vcsvc").hidden = !prov;
  $("vcSvcNote").hidden = !prov;
  renderVoiceModel();
  if (a !== "vcStt") $("vcStt").value = mutable.vcCfg.stt;
  $("vcTts").setAttribute("aria-checked", !!mutable.vcCfg.tts);
  $("vcAltK").textContent = mutable.cfg.platform === "macos" ? "⌥" : "Alt";
}

function renderVoiceModel() {
  const sel = $("vcModel"),
    ms = mutable.cfg.models || [];
  sel.innerHTML = "";
  // 与 vcNotReady 和 Rust transcription_model 一致：只有「默认模型」可以回退到第一项。
  const def = ms.find((m) => m.id === mutable.cfg.default_model) || ms[0];
  const o0 = mk("option", "", "默认模型" + (def ? `（${def.name || def.model}）` : ""));
  o0.value = "0";
  sel.appendChild(o0);
  ms.forEach((m) => {
    const o = mk("option", "", m.name || m.model);
    o.value = String(m.id);
    sel.appendChild(o);
  });
  const id = mutable.vcCfg.model ?? 0;
  const model = id === 0 ? def : ms.find((m) => m.id === id);
  const missing = id !== 0 && !model;
  if (missing) {
    const option = mk("option", "", "原模型已失效，请重新选择");
    option.value = "";
    option.disabled = true;
    sel.appendChild(option);
  }
  sel.value = missing ? "" : String(id);
  sel.disabled = !ms.length;
  $("vcSvcNote").textContent = serviceNote(model, id, ms.length);
}

export function initVoice() {
  // 语音（原型的 vcCfg）：识别语言、松开后、识别用的服务商和模型、朗读回复
  mutable.vcCfg = null;
  $("vcLang").addEventListener("change", (e) => {
    mutable.vcCfg.lang = e.target.value;
    savePrefs();
  });
  $("vcEng").addEventListener("click", (e) => {
    const b = e.target.closest("[role=radio]");
    if (!b) return;
    radio("vcEng", b.dataset.v);
    mutable.vcCfg.engine = b.dataset.v;
    renderVoice();
    savePrefs();
  });
  $("vcEng").addEventListener("keydown", (e) => {
    const bs = [...$("vcEng").querySelectorAll("[role=radio]")],
      i = bs.indexOf(document.activeElement);
    const d =
      e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!d || i < 0) return;
    e.preventDefault();
    const n = bs[(i + d + bs.length) % bs.length];
    n.focus();
    n.click();
  });
  $("vcAfter").addEventListener("click", (e) => {
    const b = e.target.closest("[role=radio]");
    if (!b) return;
    radio("vcAfter", b.dataset.v);
    mutable.vcCfg.after = b.dataset.v;
    savePrefs();
  });
  $("vcAfter").addEventListener("keydown", (e) => {
    const bs = [...$("vcAfter").querySelectorAll("[role=radio]")],
      i = bs.indexOf(document.activeElement);
    const d =
      e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!d || i < 0) return;
    e.preventDefault();
    const n = bs[(i + d + bs.length) % bs.length];
    n.focus();
    n.click();
  });
  $("vcModel").addEventListener("change", (e) => {
    if (e.target.value === "") return;
    mutable.vcCfg.model = +e.target.value;
    renderVoiceModel();
    savePrefs();
  });
  $("vcStt").addEventListener("change", (e) => {
    const v = e.target.value.trim();
    if (!v) e.target.value = mutable.vcCfg.stt;
    else {
      mutable.vcCfg.stt = v;
      savePrefs();
    }
  });
  $("vcStt").addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      e.target.blur();
    }
  });
  $("vcTts").addEventListener("click", () => {
    mutable.vcCfg.tts = !sw("vcTts");
    $("vcTts").setAttribute("aria-checked", mutable.vcCfg.tts);
    savePrefs();
  });
  $("usdCny").addEventListener("change", savePrefs);
}
