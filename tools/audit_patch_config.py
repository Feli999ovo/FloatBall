"""审计用：在程序第一次启动写好的 config.json 上加假模型、小球位置等（tools/audit-windows.ps1 调用）。

用法：python tools/audit_patch_config.py <config.json> <小球窗口左上 x> <y>
程序第一次启动不会写 config.json（只在改设置时才存）：没有就新建一个 v3 的，缺的字段程序按默认值补。
写回时不带 BOM（程序用 serde_json 读，BOM 会读坏）。
"""
import io, json, os, sys

if isinstance(sys.stdout, io.TextIOWrapper):
    sys.stdout.reconfigure(encoding="utf-8")   # Windows 控制台默认 cp1252，打中文会报错

path, x, y = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
c: dict = {"version": 3}
d1 = sys.argv[4:] == ["--d1"]
if d1:
    # 只允许在全新的便携目录里写合成配置。关闭自动联网、选区监听及文件类工具。
    c.update(update_check=False, catalog_auto=False, limits={"tokens": 50000, "steps": 50, "parallel": 3})
elif os.path.exists(path):
    with open(path, encoding="utf-8-sig") as f:
        c = json.load(f)
if not c.get("agents"):   # 照 config/agent.rs 的 default_agents()，主控多给「删除」好触发确认卡
    A = lambda i, n, r, t, tools, p: {"id": i, "name": n, "role": r, "prompt": p, "tint": t, "emoji": "", "tools": tools, "skills": [], "model": 0, "fallback": 0, "auto": False}
    c["agents"] = [A("lead", "主控", "拆解与分派", "#C9B8F2", ["读文件", "写文件"], "你是住在用户桌面上的悬浮球助手。回答简洁、具体，默认用中文。"),
                   A("research", "研究员", "搜索与阅读", "#A9BEDB", ["读文件"], "你是研究员。按要求查找、阅读资料，给出要点和出处；不确定的标明不确定。"),
                   A("organize", "整理员", "文件与表格", "#AECDB6", ["读文件", "写文件"], "你是整理员。把资料整理成清楚的表格、清单或文件；保持数据原样，不编造。"),
                   A("writer", "写手", "起草与润色", "#DCC0A8", ["读文件", "写文件"], "你是写手。根据给你的材料起草或润色文字，结构清楚、语气自然，默认用中文。")]
c["models"] = [{"id": 1, "name": "审计假模型", "base_url": "http://127.0.0.1:8765/v1", "model": "mock", "vision": True, "no_key": True,
                "provider": "自定义", "tools": True, "vision_known": True, "reasoning": False, "ctx": 128000, "caps_src": "manual", "logo": ""}]
c["default_model"] = 1
c["position"] = [x, y]
c["auto_dock"] = True
c["idle_ms"] = 600000
c["sel"] = {**c.get("sel", {}), "on": True, "mode": "instant"}
if d1:
    c["sel"]["on"] = False
    for agent in c["agents"]:
        agent["tools"] = []
elif c.get("agents"):
    tools = c["agents"][0].setdefault("tools", [])
    for t in ("读文件", "写文件", "删除"):
        if t not in tools:
            tools.append(t)
# 技能库：放原型里那 4 个示例技能（文字照抄原型 skills 初值；附带文件只在原型里有，这里不放）。对照 s24
if not d1 and not c.get("skills"):
    import time
    now, day = int(time.time() * 1000), 86400000
    S = lambda i, n, ic, w, h, tools, uses, last: {"id": i, "name": n, "icon": ic, "src": "mine", "when": w, "steps": h, "tools": tools, "files": [], "uses": uses, "last": now - last, "on": True}
    c["skills"] = [
        S("sk1", "周报写法", "write", "按公司格式写周报：本周完成、问题、下周计划；用户说写周报/总结本周时使用。",
          "## 流程\n1. 读本周的日程、邮件和已完成的任务\n2. 按「本周完成 / 问题 / 下周计划」三段起草\n3. 套用 `周报模板.md` 的标题和格式，语气参考 `上周示例.md`\n## 规则\n- 每段最多 5 条，先写结果再写过程\n- 数字写具体值，不写「大幅提升」\n- 拿不准的事标「待确认」，不要编\n## 输出格式\nMarkdown，标题「周报 · 第 N 周」，三段各一个二级标题\n## 检查\n- 三段都有内容，没有空话\n- 发出前先给用户看；发邮件要确认",
          ["读文件", "写文件", "发邮件"], 12, day),
        S("sk2", "PDF 处理", "pdf", "提取 PDF 里的文字和表格、填表单、合并多个文件；遇到 PDF 时使用。",
          "## 流程\n1. 先判断是文字版还是扫描件\n2. 文字版用 `extract.py` 提取文字和表格；扫描件先做文字识别\n3. 填表按 `forms.md` 的字段对照来填\n4. 合并时按文件名顺序\n## 规则\n- 不改原文件，结果另存一份\n- 表格保留行列结构，另存为 CSV\n## 输出格式\n提取的文字用 Markdown，每段注明页码；表格另存 .csv\n## 检查\n- 页数和原文件一致\n- 抽查 3 处表格数字",
          ["读文件", "写文件", "运行脚本"], 27, 0),
        S("sk3", "品牌规范", "palette", "做图、写文案时使用，统一颜色 #17142A、字体、语气。",
          "## 流程\n1. 先读 `语气指南.md`\n2. 颜色只从 `色板.png` 里取\n3. 交付前对照下面的检查项过一遍\n## 规则\n- 主色 #17142A，辅色只用色板里的\n- 字体 Geist，标题用 600 字重\n- 语气直接、友好，不用感叹号\n- 不用「赋能」「抓手」这类词\n## 输出格式\n图给 PNG 并附用到的色值；文案给两版供选\n## 检查\n- 所有色值都在色板里\n- 每句不超过 25 个字",
          ["读文件", "写文件"], 5, 3 * day),
        S("sk4", "代码审查清单", "code", "审查代码时使用：逐项检查安全、可读性、测试。",
          "## 流程\n1. 读改动的文件和 diff\n2. 按 `checklist.md` 逐项检查：安全、可读性、测试\n3. 每个问题标出严重程度\n## 规则\n- 安全问题必须指出，哪怕很小\n- 只评论改动的部分\n- 给出改法，不只说「不好」\n## 输出格式\n表格：文件 · 行号 · 问题 · 严重程度 · 建议\n## 检查\n- 清单每一项都有结论\n- 没问题的项写「通过」",
          ["读文件"], 8, 8 * day),
    ]
    for a in c.get("agents", []):
        a["skills"] = ["sk1", "sk2", "sk4"] + (["sk3"] if a.get("id") == "writer" else [])
os.makedirs(os.path.dirname(path), exist_ok=True)
with open(path, "x" if d1 else "w", encoding="utf-8") as f:
    json.dump(c, f, ensure_ascii=False, indent=2)
print("patched", path, "agents", [a.get("name") for a in c.get("agents", [])], "lead tools", c.get("agents", [{}])[0].get("tools"))
