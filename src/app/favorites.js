import { $, invoke } from "./state.js";
import { toast } from "./toast.js";

// 收藏快照：以后端返回的 { id, conv_id, msg_id, conv_title, content, created, conv_exists, msg_exists } 为准。
// 星标按会话 id + 稳定消息 id（messages.id）定位，不按标题或正文匹配。
let favorites = [];
const favRows = new Set();
let observer = null;

function svgEl(tag) {
  return typeof document.createElementNS === "function"
    ? document.createElementNS("http://www.w3.org/2000/svg", tag)
    : document.createElement(tag);
}

export function starSvg() {
  const svg = svgEl("svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("width", "14");
  svg.setAttribute("height", "14");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "1.8");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  const path = svgEl("path");
  path.setAttribute("d", "M12 3.5l2.6 5.27 5.82.85-4.21 4.1.99 5.8L12 16.77 6.8 19.52l.99-5.8L3.58 9.62l5.82-.85z");
  svg.appendChild(path);
  return svg;
}

export function dropFavoritesForConv(convId) {
  favorites = favorites.filter((f) => f.conv_id !== convId);
  syncFavRows();
}

export function favMessageId(m) {
  return m?.msg_id ?? m?.id ?? null;
}

export function favMessageText(m) {
  const c = m?.content ?? m?.text ?? "";
  return typeof c === "string" ? c : "";
}

export function findFavorite(convId, msgId) {
  return favorites.find((f) => f.conv_id === convId && f.msg_id === msgId) || null;
}

export function getFavorites() {
  return favorites.slice().sort((a, b) => (b.created || 0) - (a.created || 0) || (b.id || 0) - (a.id || 0));
}

export function clearFavoritesCache() {
  favorites = [];
  syncFavRows();
}

export async function loadFavorites() {
  try {
    const list = await invoke("favorite_list");
    favorites = Array.isArray(list) ? list.slice() : [];
  } catch {
    // 命令层未接入或读取失败时保留已有缓存，避免把界面上已有的星标一次清空。
  }
  syncFavRows();
  return favorites;
}

export function previewFavoriteText(text) {
  return String(text || "")
    .split("\n")
    .filter((s) => s.trim())
    .slice(0, 2)
    .join("\n");
}

export function favWhen(ms) {
  const t = Number(ms) || 0;
  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const d = new Date(t);
  const hm = d.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false });
  if (t >= today) return hm;
  if (t >= today - 864e5) return `昨天 ${hm}`;
  return `${d.getMonth() + 1}月${d.getDate()}日`;
}

export async function copyText(text) {
  try {
    if (!navigator.clipboard || typeof navigator.clipboard.writeText !== "function") throw new Error("no clipboard");
    await navigator.clipboard.writeText(String(text ?? ""));
    toast("已复制");
    return true;
  } catch {
    toast("复制失败，请手动选中");
    return false;
  }
}

export function syncFavRow(row) {
  if (!row) return;
  const conv = row._conv;
  const msg = row._msg;
  const star = row.querySelector(".fvs");
  if (!star) return;
  const convId = conv?.id;
  const msgId = favMessageId(msg);
  const tmp = !!(conv?.tmp || conv?.tmpChanging);
  const missing = convId == null || msgId == null;
  const on = !tmp && !missing && !!findFavorite(convId, msgId);
  const disabled = tmp || missing;
  star.setAttribute("aria-pressed", on);
  star.setAttribute("aria-disabled", disabled);
  const span = star.querySelector("span");
  if (span) span.textContent = on ? "已收藏" : "收藏";
  star.title = tmp ? "临时对话不能收藏" : missing ? "回答还没有存入历史" : on ? "取消收藏" : "收藏";
  row.classList.toggle("on", on);
}

export function syncFavRows() {
  for (const row of favRows) syncFavRow(row);
}

async function toggleFavorite(row) {
  if (row._busy) return false;
  const conv = row._conv;
  const msg = row._msg;
  if (conv?.tmp || conv?.tmpChanging) {
    toast("临时对话不能收藏");
    return false;
  }
  const convId = conv?.id;
  const msgId = favMessageId(msg);
  if (convId == null || msgId == null) {
    toast("回答还没有存入历史");
    return false;
  }
  row._busy = true;
  try {
    const existing = findFavorite(convId, msgId);
    if (existing) {
      await invoke("favorite_remove", { convId, msgId });
      favorites = favorites.filter((f) => f !== existing);
      toast("已取消收藏");
    } else {
      const fav = await invoke("favorite_add", { convId, msgId });
      if (fav) {
        favorites = favorites.filter((f) => !(f.conv_id === convId && f.msg_id === msgId));
        favorites.push(fav);
      }
      toast("已收藏");
      const star = row.querySelector(".fvs");
      if (star?.classList) {
        star.classList.remove("fvpop");
        void row.offsetWidth;
        star.classList.add("fvpop");
      }
    }
    syncFavRows();
    return !existing;
  } catch (e) {
    toast(String(e));
    return false;
  } finally {
    row._busy = false;
  }
}

export function attachFavRow(el, conv, msg) {
  if (!el || !conv || !msg) return null;
  let row = el._favRow;
  if (!row) {
    row = document.createElement("div");
    row.className = "fvr";
    const copy = document.createElement("button");
    copy.type = "button";
    copy.className = "fvb";
    copy.dataset.f = "copy";
    copy.textContent = "复制";
    const sep = document.createElement("i");
    sep.setAttribute("aria-hidden", "true");
    sep.textContent = "·";
    const star = document.createElement("button");
    star.type = "button";
    star.className = "fvb fvs";
    star.dataset.f = "star";
    const span = document.createElement("span");
    span.textContent = "收藏";
    star.append(starSvg(), span);
    row.append(copy, sep, star);
    copy.onclick = (e) => {
      if (e?.stopPropagation) e.stopPropagation();
      return copyText(favMessageText(row._msg));
    };
    star.onclick = async (e) => {
      if (e?.stopPropagation) e.stopPropagation();
      await toggleFavorite(row);
    };
    el._favRow = row;
    const meta = el.querySelector(".meta");
    if (meta && typeof meta.after === "function") meta.after(row);
    else el.appendChild(row);
    favRows.add(row);
  }
  row._conv = conv;
  row._msg = msg;
  syncFavRow(row);
  return row;
}

export async function removeFavorite(fav) {
  if (!fav) return false;
  try {
    await invoke("favorite_remove", { convId: fav.conv_id, msgId: fav.msg_id });
    favorites = favorites.filter((f) => !(f.conv_id === fav.conv_id && f.msg_id === fav.msg_id));
    syncFavRows();
    return true;
  } catch (e) {
    toast(String(e));
    return false;
  }
}

// 临时切换、切走会话后刷新星标；后续 conversation.js 也可直接调用 syncFavRows。
export function initFavorites() {
  if (observer) return;
  if (typeof MutationObserver === "undefined") return;
  observer = new MutationObserver(() => syncFavRows());
  const card = $("#card");
  if (card) observer.observe(card, { attributes: true, attributeFilter: ["class"] });
  const msgs = $("#msgs");
  if (msgs) observer.observe(msgs, { childList: true, subtree: true });
}
