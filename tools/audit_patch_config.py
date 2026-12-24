"""审计用：在程序第一次启动写好的 config.json 上加假模型、小球位置等（tools/audit-windows.ps1 调用）。

用法：python tools/audit_patch_config.py <config.json> <小球窗口左上 x> <y>
程序第一次启动不会写 config.json（只在改设置时才存）：没有就新建一个 v3 的，缺的字段程序按默认值补。
写回时不带 BOM（程序用 serde_json 读，BOM 会读坏）。
"""
import json, os, sys

sys.stdout.reconfigure(encoding="utf-8")   # Windows 控制台默认 cp1252，打中文会报错

path, x, y = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
c = {"version": 3}
if os.path.exists(path):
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
if c.get("agents"):
    tools = c["agents"][0].setdefault("tools", [])
    for t in ("读文件", "写文件", "删除"):
        if t not in tools:
            tools.append(t)
os.makedirs(os.path.dirname(path), exist_ok=True)
with open(path, "w", encoding="utf-8") as f:
    json.dump(c, f, ensure_ascii=False, indent=2)
print("patched", path, "agents", [a.get("name") for a in c.get("agents", [])], "lead tools", c.get("agents", [{}])[0].get("tools"))
