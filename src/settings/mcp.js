// 设置「Agents」页的「MCP 服务器」：列表、添加 / 编辑 / 删除、启用和只读开关、状态、测试连接。
// 环境变量和请求头的值存在系统钥匙串（config.json 里只有引用）：get_config 只给名字（值是空的），发回空值表示沿用原来存的。
import { mk } from "./agent-form.js";
import { reload } from "./startup.js";
import { $, invoke, mutable, T, toast } from "./state.js";

export let mcpEditing, mcpStatus;

const servers = () => mutable.cfg?.mcp || [];

// 单线图标：本地命令（终端）/ 远程地址（地球）
const ICON = {
  stdio:
    '<svg class="x-mcpi" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4.5" width="18" height="15" rx="3"/><path d="M7.5 10l3 2.5-3 2.5M12.5 15h4"/></svg>',
  http: '<svg class="x-mcpi" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.4 2.3 3.6 5.1 3.6 8.5s-1.2 6.2-3.6 8.5c-2.4-2.3-3.6-5.1-3.6-8.5S9.6 5.8 12 3.5z"/></svg>',
};

function statusText(s, st) {
  if (!s.enabled) return ["off", "已停用"];
  if (!st || st.state === "connecting") return ["wait", st?.error || "正在连接"];
  if (st.state === "ok") return ["ok", `已连接 · ${st.tools} 个工具`];
  if (st.state === "error") return ["bad", "出错：" + (st.error || "没有连上")];
  return ["off", "已停用"];
}

function detail(s) {
  if (s.transport === "http") {
    try {
      const u = new URL(s.url);
      return u.host + (u.pathname === "/" ? "" : u.pathname);
    } catch (_) {
      return s.url;
    }
  }
  return [s.command, ...(s.args || [])].join(" ");
}

function paintStatus(li, s) {
  const st = (mcpStatus || []).find((x) => x.name === s.name);
  const [cls, text] = statusText(s, st);
  const p = li.querySelector(".x-mcps");
  p.className = "x-mcps " + cls;
  p.lastChild.textContent = text;
  p.title = text;
}

export async function refreshMcpStatus() {
  try {
    mcpStatus = await invoke("mcp_status");
  } catch (_) {
    mcpStatus = [];
  }
  for (const li of $("mcpList").children) {
    const s = servers().find((x) => x.name === li.dataset.name);
    if (s) paintStatus(li, s);
  }
}

async function save(server, old, done) {
  await invoke("save_mcp_server", { server, old: old || null });
  await reload();
  toast(done);
}

export function renderMcp() {
  if (mcpEditing !== undefined && mcpEditing !== null) return;
  const ul = $("mcpList");
  ul.replaceChildren();
  $("mcpEmpty").hidden = servers().length > 0;
  for (const s of servers()) {
    const li = mk("li", "x-mcpc");
    li.dataset.name = s.name;
    li.innerHTML =
      (ICON[s.transport] || ICON.stdio) +
      '<div class="x-mcpb"><p class="x-mcpn"><b></b><button type="button" class="x-sb" data-a="edit">编辑</button></p>' +
      '<p class="x-mcpd"></p><p class="x-mcps" role="status"><i aria-hidden="true"></i><span></span></p>' +
      '<div class="x-mcpk"><span class="x-mcpt" data-k="enabled">启用<button type="button" class="x-sw" role="switch"></button></span>' +
      '<span class="x-mcpt" data-k="read_only">只读<button type="button" class="x-sw" role="switch"></button></span>' +
      '<button type="button" class="x-sb" data-a="test">测试连接</button><button type="button" class="x-sb x-mcpx" data-a="del">删除</button></div></div>';
    li.querySelector("b").textContent = s.name;
    li.querySelector(".x-mcpd").textContent = detail(s);
    li.querySelector(".x-mcpd").title = detail(s);
    for (const t of li.querySelectorAll(".x-mcpt")) {
      const k = t.dataset.k,
        sw = t.querySelector(".x-sw");
      sw.setAttribute("aria-checked", !!s[k]);
      sw.setAttribute("aria-label", `${t.firstChild.textContent} ${s.name}`);
      sw.onclick = async () => {
        if (sw.disabled) return;
        const on = sw.getAttribute("aria-checked") !== "true";
        sw.disabled = true;
        sw.setAttribute("aria-checked", on);
        try {
          await save(
            { ...s, [k]: on },
            s.name,
            k === "enabled" ? (on ? `已启用 ${s.name}` : `已停用 ${s.name}`) : "已保存",
          );
          await refreshMcpStatus();
        } catch (e) {
          sw.setAttribute("aria-checked", !on);
          toast(String(e));
        } finally {
          sw.disabled = false;
        }
      };
    }
    li.querySelectorAll("button[data-a]").forEach((b) => b.setAttribute("aria-label", `${b.textContent} ${s.name}`));
    li.querySelector("[data-a=edit]").onclick = () => openMcpForm(s);
    const test = li.querySelector("[data-a=test]");
    test.onclick = async () => {
      if (test.disabled) return;
      test.disabled = true;
      const p = li.querySelector(".x-mcps");
      p.className = "x-mcps wait";
      p.lastChild.textContent = "正在测试";
      try {
        const r = await invoke("test_mcp_server", { server: s, old: s.name });
        p.className = "x-mcps ok";
        p.lastChild.textContent = r;
        toast(`${s.name}：${r}`);
      } catch (e) {
        p.className = "x-mcps bad";
        p.lastChild.textContent = "出错：" + e;
      } finally {
        test.disabled = false;
      }
    };
    const del = li.querySelector("[data-a=del]");
    del.onclick = async () => {
      if (del.dataset.sure !== "1") {
        del.dataset.sure = "1";
        del.textContent = "确认删除";
        setTimeout(() => {
          if (del.isConnected) {
            del.dataset.sure = "";
            del.textContent = "删除";
          }
        }, 3000);
        return;
      }
      try {
        await invoke("delete_mcp_server", { name: s.name });
        await reload();
        toast(`已删除 ${s.name}`);
        $("mcpAdd").focus({ preventScroll: true });
      } catch (e) {
        toast(String(e));
      }
    };
    paintStatus(li, s);
    ul.append(li);
  }
  refreshMcpStatus();
}

// 本机地址：localhost、127.0.0.0/8、::1（明文也不出这台电脑）
function isLocalHost(host) {
  const h = String(host || "")
    .toLowerCase()
    .replace(/^\[|\]$/g, "");
  return h === "localhost" || h === "::1" || /^127(\.\d{1,3}){3}$/.test(h);
}

// 远程地址是明文 http://、带了请求头（值是密钥，已保存的只有名字也算），主机又不是本机：要提示
function plainSecret(url, hasSecret) {
  if (!hasSecret) return false;
  let u;
  try {
    u = new URL(String(url || "").trim());
  } catch (_) {
    return false;
  }
  return u.protocol === "http:" && !isLocalHost(u.hostname);
}

// 只提示，不拦着保存
function paintPlain() {
  const http = transport() === "http";
  const hdr = Object.keys(parsePairs($("mcpHdr").value, ":")).length > 0;
  $("mcpPlain").hidden = !(http && plainSecret($("mcpUrl").value, hdr));
}

function setTransport(v) {
  for (const b of $("mcpTr").querySelectorAll("button")) {
    const on = b.dataset.v === v;
    b.setAttribute("aria-checked", on);
    b.tabIndex = on ? 0 : -1;
  }
  $("mcpStdio").hidden = v !== "stdio";
  $("mcpHttp").hidden = v !== "http";
  paintPlain();
}

const transport = () => $("mcpTr").querySelector('[aria-checked="true"]').dataset.v;

// 名字=值（每行一个）；只写名字表示「沿用已保存的值」
function parsePairs(text, sep) {
  const out = {};
  for (const line of text.split("\n")) {
    const l = line.trim();
    if (!l) continue;
    const i = l.indexOf(sep);
    const k = (i < 0 ? l : l.slice(0, i)).trim(),
      v = i < 0 ? "" : l.slice(i + 1).trim();
    if (k) out[k] = v;
  }
  return out;
}

const pairsText = (m, sep) =>
  Object.keys(m || {})
    .map((k) => k + sep + (m[k] ? (sep === ":" ? " " : "") + m[k] : ""))
    .join("\n");

export function openMcpForm(s) {
  mcpEditing = s ? s.name : "";
  const f = $("mcpForm");
  $("mcpList").hidden = $("mcpEmpty").hidden = $("mcpAdd").hidden = true;
  f.hidden = false;
  $("mcpFormT").textContent = s ? `编辑 ${s.name}` : "添加 MCP 服务器";
  $("mcpName").value = s?.name || "";
  setTransport(s?.transport === "http" ? "http" : "stdio");
  $("mcpCmd").value = s?.command || "";
  $("mcpArgs").value = (s?.args || []).join("\n");
  $("mcpEnv").value = pairsText(s?.env, "=");
  $("mcpUrl").value = s?.url || "";
  $("mcpHdr").value = pairsText(s?.headers, ":");
  $("mcpRo").setAttribute("aria-checked", !!s?.read_only);
  paintPlain();
  $("mcpSecN").textContent =
    s && (Object.keys(s.env || {}).length || Object.keys(s.headers || {}).length)
      ? "值存在系统钥匙串：不显示、不进诊断包。已保存的只显示名字，值留空表示不改"
      : "值存在系统钥匙串：不显示、不进诊断包";
  const r = $("mcpRes");
  r.className = "x-res";
  r.textContent = "";
  $("mcpName").focus({ preventScroll: true });
  f.scrollIntoView({ block: "nearest" });
}

export function closeMcpForm() {
  mcpEditing = null;
  $("mcpForm").hidden = true;
  $("mcpList").hidden = $("mcpAdd").hidden = false;
  renderMcp();
}

function formServer() {
  const old = servers().find((x) => x.name === mcpEditing);
  const http = transport() === "http";
  return {
    name: $("mcpName").value.trim(),
    transport: http ? "http" : "stdio",
    command: http ? "" : $("mcpCmd").value.trim(),
    args: http
      ? []
      : $("mcpArgs")
          .value.split("\n")
          .map((a) => a.trim())
          .filter(Boolean),
    env: http ? {} : parsePairs($("mcpEnv").value, "="),
    url: http ? $("mcpUrl").value.trim() : "",
    headers: http ? parsePairs($("mcpHdr").value, ":") : {},
    enabled: old ? old.enabled : true,
    read_only: $("mcpRo").getAttribute("aria-checked") === "true",
  };
}

function result(text, bad) {
  const r = $("mcpRes");
  r.className = "x-res" + (bad ? " bad" : "");
  r.innerHTML = bad ? '<span class="t"></span>' : '<i class="x-ok"></i><span class="t"></span>';
  r.querySelector(".t").textContent = text;
}

export function initMcp() {
  mcpEditing = null;
  mcpStatus = [];
  $("mcpAdd").onclick = () => openMcpForm(null);
  $("mcpCancel").onclick = closeMcpForm;
  for (const b of $("mcpTr").querySelectorAll("button")) b.onclick = () => setTransport(b.dataset.v);
  $("mcpTr").addEventListener("keydown", (e) => {
    if (!["ArrowLeft", "ArrowRight"].includes(e.key)) return;
    e.preventDefault();
    const v = transport() === "http" ? "stdio" : "http";
    setTransport(v);
    $("mcpTr").querySelector(`[data-v=${v}]`).focus();
  });
  $("mcpUrl").addEventListener("input", paintPlain);
  $("mcpHdr").addEventListener("input", paintPlain);
  $("mcpRo").onclick = () => {
    const b = $("mcpRo");
    b.setAttribute("aria-checked", b.getAttribute("aria-checked") !== "true");
  };
  $("mcpTest").onclick = async () => {
    const b = $("mcpTest");
    if (b.disabled) return;
    b.disabled = true;
    result("正在测试");
    try {
      result(await invoke("test_mcp_server", { server: formServer(), old: mcpEditing || null }));
    } catch (e) {
      result(String(e), true);
    } finally {
      b.disabled = false;
    }
  };
  $("mcpForm").onsubmit = async (e) => {
    e.preventDefault();
    const b = $("mcpSave");
    if (b.disabled) return;
    b.disabled = true;
    try {
      const s = formServer();
      await invoke("save_mcp_server", { server: s, old: mcpEditing || null });
      mcpEditing = null;
      await reload();
      closeMcpForm();
      toast(`已保存 ${s.name}`);
    } catch (err) {
      result(String(err), true);
    } finally {
      b.disabled = false;
    }
  };
  T.event.listen("mcp", () => {
    if (!$("paneAgents").hidden) refreshMcpStatus();
  });
}
