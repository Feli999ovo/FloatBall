"""s34b 独立便携配置：只含本次 127.0.0.1 假模型桩与主控；不读取或写入任何真实配置/数据。

用法：python tools/audit_s34b_config.py <config.json> <小球窗口左上 x> <y> <端口>
只写隔离目录里的 config.json（UTF-8 无 BOM）。
"""
import json
import os
import sys


def build_config(x, y, port):
    """返回只指向本次 127.0.0.1 桩的最小可用配置；不接触真实模型。"""
    return {
        "version": 3,
        "models": [
            {
                "id": 1,
                "name": "s34b 假模型",
                "base_url": f"http://127.0.0.1:{int(port)}/v1",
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
            {
                "id": "lead",
                "name": "主控",
                "role": "拆解与分派",
                "prompt": "你是住在用户桌面上的悬浮球助手。回答简洁、具体，默认用中文。",
                "tint": "#C9B8F2",
                "emoji": "",
                "tools": [],
                "skills": [],
                "model": 0,
                "fallback": 0,
                "auto": False,
            }
        ],
        "skills": [],
        "position": [x, y],
        "auto_dock": True,
        "idle_ms": 600000,
        "update_check": False,
        "catalog_auto": False,
        "permission_mode": "ask",
        "sel": {"on": False},
    }


def main():
    path, x, y, port = sys.argv[1], float(sys.argv[2]), float(sys.argv[3]), int(sys.argv[4])
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(build_config(x, y, port), f, ensure_ascii=False, indent=2)


if __name__ == "__main__":
    main()
