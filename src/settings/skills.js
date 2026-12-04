import { mk } from "./agent-form.js";
import { invoke, mutable } from "./state.js";

// 技能的增删改在技能库窗口（skills.html）；这里只有 Agent 编辑页「会的技能」，和技能库「谁能用」是同一份数据
export let skills;

export function renderAgentSkills(group, draft) {
  group.replaceChildren();
  if (!skills().length) group.append(mk("span", "x-aelk", "技能库里还没有技能"));
  for (const skill of skills()) {
    const button = mk("button", "x-lbtl", skill.name);
    button.type = "button";
    button.setAttribute("aria-pressed", draft.skills.includes(skill.id));
    button.onclick = () => {
      const selected = !draft.skills.includes(skill.id);
      if (selected) draft.skills.push(skill.id);
      else draft.skills = draft.skills.filter((id) => id !== skill.id);
      button.setAttribute("aria-pressed", selected);
    };
    group.append(button);
  }
  // 原型：「会的技能」末尾一个「技能库 ›」，打开技能库（有勾上的就选中第一个）
  const go = mk("button", "x-agx", "技能库 ›");
  go.type = "button";
  go.style.marginLeft = "4px";
  go.onclick = () => invoke("open_skills", { id: draft.skills[0] || null }).catch(() => {});
  group.append(go);
}

export function initSkills() {
  mutable.agEd = null;
  skills = () => mutable.cfg?.skills || [];
}
