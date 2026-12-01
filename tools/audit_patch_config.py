"""审计用：在程序第一次启动写好的 config.json 上加假模型、小球位置等（tools/audit-windows.ps1 调用）。

用法：python tools/audit_patch_config.py <config.json> <小球窗口左上 x> <y>
写回时不带 BOM（程序用 serde_json 读，BOM 会读坏）。
"""
import json, sys

path, x, y = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
with open(path, encoding="utf-8-sig") as f:
    c = json.load(f)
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
with open(path, "w", encoding="utf-8") as f:
    json.dump(c, f, ensure_ascii=False, indent=2)
print("patched", path, "agents", [a.get("name") for a in c.get("agents", [])], "lead tools", c.get("agents", [{}])[0].get("tools"))
