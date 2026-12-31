import { agEdit } from "./agent-editor.js";
import { AG_TPL, mk } from "./agent-form.js";
import { $, invoke, mutable, toast } from "./state.js";

export let hoScanned, hoSaveQueue;
let scan, saveFailed;
const pending = new Map();

// 沿用交接表单的扫描顺序。失效的旧选择只标记，不用回退项覆盖偏好。
function renderChoices(select, items, value, empty) {
  const options = [...items];
  if (!value || !items.some((item) => item.id === value)) {
    options.unshift({ id: value, name: value ? `${value}（未找到）` : empty, disabled: true });
  }
  // 其他字段失焦保存或后台刷新时，不重建正在点选的下拉框。
  if (
    select.options.length !== options.length ||
    options.some((item, i) => select.options[i].value !== item.id || select.options[i].textContent !== item.name)
  ) {
    select.replaceChildren(
      ...options.map((item) => {
        const option = mk("option", "", item.name);
        option.value = item.id;
        option.disabled = !!item.disabled;
        return option;
      }),
    );
  }
  if (select.value !== value) select.value = value;
  select.disabled = !items.length;
}

export function renderHandoffPrefs() {
  const h = { ...mutable.cfg.handoff };
  for (const patch of pending.values()) Object.assign(h, patch);
  const cmd = $("hoDefCmd");
  if (document.activeElement !== cmd) cmd.value = h.custom || "";
  $("hoDefHint").setAttribute("aria-checked", h.hint !== false);
  $("hoDefSave").setAttribute("aria-checked", h.save !== false);
  $("hoDefDir").value = h.dirs?.[0] || "";
  const tools = scan.tools.map((t) => ({ id: t.id, name: `${t.name}（已找到）` }));
  const terms = scan.terms.map((t, i) => ({ id: t.id, name: t.name + (i ? "（已找到）" : "（默认）") }));
  const tool = h.tool || tools[0]?.id || (h.custom?.trim() ? "custom" : "");
  tools.push({ id: "custom", name: tool === "custom" && !h.custom?.trim() ? "自定义命令（未填写）" : "自定义命令" });
  renderChoices($("hoDefT"), tools, tool, "未找到工具");
  renderChoices($("hoDefTm"), terms, h.term || terms[0]?.id || "", "未找到终端");
  if (!hoScanned) scanHandoffTools();
}

export async function scanHandoffTools() {
  const b = $("hoReScan"),
    status = $("hoScanR"),
    list = $("hoTools");
  if (b.disabled) return;
  hoScanned = true;
  b.disabled = true;
  status.textContent = "正在扫描";
  list.textContent = "";
  try {
    const { tools = [], terms = [] } = await invoke("handoff_scan");
    scan = { tools, terms };
    tools.forEach((t) => {
      const row = mk("li", "x-hotool"),
        name = mk("b", ""),
        bin = mk("code", ""),
        direct = mk("small", "");
      name.textContent = t.name;
      bin.textContent = t.bin;
      direct.textContent = t.direct ? "可直接带入说明" : "打开后粘贴说明";
      row.append(name, direct, bin);
      list.appendChild(row);
    });
    status.textContent = tools.length ? `找到 ${tools.length} 个工具` : "未找到工具，可用自定义命令";
  } catch (e) {
    scan = { tools: [], terms: [] };
    status.textContent = "扫描失败：" + e;
  } finally {
    b.disabled = false;
    renderHandoffPrefs();
  }
}

// 每次只排入发生变化的字段。前一次失败不会被下一次点击夹带重试。
function saveHandoffPrefs(key, value) {
  const prefs = { [key]: value };
  if (!pending.size) saveFailed = false;
  pending.set(key, prefs);
  hoSaveQueue = hoSaveQueue
    .catch(() => {})
    .then(async () => {
      try {
        await invoke("save_handoff_prefs", prefs);
        mutable.cfg.handoff = { ...mutable.cfg.handoff, ...prefs };
      } catch (e) {
        saveFailed = true;
        toast(String(e));
      } finally {
        if (pending.get(key) === prefs) pending.delete(key);
        if (!pending.size && !saveFailed) toast("已保存");
        renderHandoffPrefs();
      }
    });
  return hoSaveQueue;
}

export function initHandoff() {
  // 交给终端：扫描只读；编辑偏好走专门的保存命令，不复用 handoff_go。
  hoScanned = false;
  scan = { tools: [], terms: [] };
  hoSaveQueue = Promise.resolve();
  $("hoReScan").onclick = scanHandoffTools;
  $("hoDefCmd").onchange = () => saveHandoffPrefs("custom", $("hoDefCmd").value);
  $("hoDefCmd").onblur = renderHandoffPrefs;
  $("hoDefT").onchange = () => {
    const tool = $("hoDefT").value;
    if (tool === "custom") $("hoDefCmd").focus({ preventScroll: true });
    return saveHandoffPrefs("tool", tool);
  };
  $("hoDefTm").onchange = () => saveHandoffPrefs("term", $("hoDefTm").value);
  for (const [id, key] of [
    ["hoDefHint", "hint"],
    ["hoDefSave", "save"],
  ]) {
    const b = $(id);
    b.onclick = () => {
      const on = b.getAttribute("aria-checked") !== "true";
      b.setAttribute("aria-checked", on);
      return saveHandoffPrefs(key, on);
    };
  }
  const pick = $("hoDefDirB");
  pick.onclick = async () => {
    if (pick.getAttribute("aria-disabled") === "true") return;
    pick.setAttribute("aria-disabled", "true");
    try {
      const dirs = await invoke("handoff_pick_default");
      if (dirs) {
        mutable.cfg.handoff = { ...mutable.cfg.handoff, dirs };
        renderHandoffPrefs();
        toast("已保存");
      }
    } catch (e) {
      toast(String(e));
    } finally {
      pick.setAttribute("aria-disabled", "false");
    }
  };
  $("agAdd").addEventListener("click", () => {
    const box = $("agTpl"),
      on = box.hidden;
    box.hidden = !on;
    $("agAdd").setAttribute("aria-expanded", on);
    if (!on) return;
    box.innerHTML = "<p>从模板开始</p>";
    AG_TPL.forEach((t) => {
      const b = mk("button", "x-agtb");
      b.type = "button";
      b.innerHTML = "<b></b><small></small>";
      b.firstChild.textContent = t.k;
      b.lastChild.textContent = t.d;
      b.addEventListener("click", () => agEdit(null, t.a));
      box.appendChild(b);
    });
    box.querySelector("button").focus({ preventScroll: true });
  });
}
