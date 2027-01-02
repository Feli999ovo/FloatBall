"""s33 独立便携配置：合成主控技能与本地假模型；录制过程不向模型发问。

用法：python tools/audit_s33_config.py <config.json> <小球窗口左上 x> <y>
只写隔离目录里的 config.json（UTF-8 无 BOM）；不读取或写入任何真实配置/数据。
"""
import json
import os
import sys

SKILLS = [
    {
        "id": "sk1",
        "name": "周报写法",
        "icon": "write",
        "src": "mine",
        "when": "按公司格式写周报：本周完成、问题、下周计划；用户说写周报/总结本周时使用。",
        "steps": "## 流程\n1. 汇总本周完成、问题和下周计划\n2. 按三段起草并核对数字",
        "tools": [],
        "files": [],
        "uses": 0,
        "last": None,
        "on": True,
    },
    {
        "id": "sk2",
        "name": "PDF 处理",
        "icon": "pdf",
        "src": "mine",
        "when": "提取 PDF 里的文字和表格、填表单、合并多个文件；遇到 PDF 时使用。",
        "steps": "## 流程\n1. 判断文字版或扫描件\n2. 提取文字和表格并另存结果",
        "tools": [],
        "files": [],
        "uses": 0,
        "last": None,
        "on": True,
    },
    {
        "id": "sk3",
        "name": "品牌规范",
        "icon": "palette",
        "src": "mine",
        "when": "做图、写文案时使用，统一颜色 #17142A、字体、语气。",
        "steps": "## 流程\n1. 读语气指南\n2. 颜色从色板取并检查",
        "tools": [],
        "files": [],
        "uses": 0,
        "last": None,
        "on": True,
    },
    {
        "id": "sk4",
        "name": "代码审查清单",
        "icon": "code",
        "src": "mine",
        "when": "审查代码时使用：逐项检查安全、可读性、测试。",
        "steps": "## 流程\n1. 读改动和 diff\n2. 按安全、可读性、测试逐项检查",
        "tools": [],
        "files": [],
        "uses": 0,
        "last": None,
        "on": True,
    },
]


def build_config(x, y):
    """返回只含本地假模型与主控已分配技能的配置；不接触真实模型。"""
    skill_ids = [s["id"] for s in SKILLS]
    agent = lambda i, n, r, t, tools, p, skills=None: {
        "id": i,
        "name": n,
        "role": r,
        "prompt": p,
        "tint": t,
        "emoji": "",
        "tools": tools,
        "skills": list(skill_ids if skills is None and i == "lead" else (skills or [])),
        "model": 0,
        "fallback": 0,
        "auto": False,
    }
    return {
        "version": 3,
        "models": [
            {
                "id": 1,
                "name": "审计假模型",
                "base_url": "http://127.0.0.1:8765/v1",
                "model": "mock",
                "vision": True,
                "no_key": True,
                "provider": "自定义",
                "tools": True,
                "vision_known": True,
                "reasoning": False,
                "ctx": 128000,
                "caps_src": "manual",
                "logo": "",
            }
        ],
        "default_model": 1,
        "agents": [
            agent("lead", "主控", "拆解与分派", "#C9B8F2", ["读文件", "写文件"], "你是住在用户桌面上的悬浮球助手。回答简洁、具体，默认用中文。"),
            agent("research", "研究员", "搜索与阅读", "#A9BEDB", ["读文件"], "你是研究员。按要求查找、阅读资料，给出要点和出处；不确定的标明不确定。"),
            agent("organize", "整理员", "文件与表格", "#AECDB6", ["读文件", "写文件"], "你是整理员。把资料整理成清楚的表格、清单或文件；保持数据原样，不编造。"),
            agent("writer", "写手", "起草与润色", "#DCC0A8", ["读文件", "写文件"], "你是写手。根据给你的材料起草或润色文字，结构清楚、语气自然，默认用中文。"),
        ],
        "skills": [dict(s, files=list(s["files"]), tools=list(s["tools"])) for s in SKILLS],
        "position": [x, y],
        "auto_dock": True,
        "idle_ms": 600000,
        "update_check": False,
        "catalog_auto": False,
        "permission_mode": "ask",
    }


def main():
    path, x, y = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(build_config(x, y), f, ensure_ascii=False, indent=2)


if __name__ == "__main__":
    main()
