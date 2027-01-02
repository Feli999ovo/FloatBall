"""审计用的假模型服务（OpenAI 兼容、流式），让真程序在 Windows 上走出各种小球状态，不用改程序代码。

用法：python tools/audit_mock_llm.py [端口] [要删的文件路径]
第二参数为 --d1 时只走隔离的预算/历史补录，不执行以下通用分派。
按用户最后一句话里的英文关键词决定怎么回（SendKeys 打中文不稳，所以用英文）：
  slow    先停 2 秒（小球「思考」），再用 3 秒慢慢吐字，结束时「完成」
  fail    直接回 500（小球「出错」）
  delete  调 delete_file（风险高，弹确认卡，小球「等你」+「!」）
  team    先说一句，再并行交给 研究员、写手（多 Agent 卡、小球「工作中」、后台进度环）；子 Agent 各慢吐 5 秒
  其他    正常 2 秒吐完
不是流式的请求（起标题、测试连接）一律回 pong。每个请求记一行到 audit_mock_llm.log。
"""
import json, os, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8765
D1 = sys.argv[2:] == ["--d1"]
DEL_PATH = sys.argv[2] if len(sys.argv) > 2 else r"C:\audit\重复的文件.txt"
LOG = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "audit_mock_llm.log")


def text_of(m):
    c = m.get("content")
    if isinstance(c, str):
        return c
    if isinstance(c, list):
        return " ".join(p.get("text", "") for p in c if isinstance(p, dict))
    return ""


class H(BaseHTTPRequestHandler):
    def log_message(self, format, *a):
        pass

    def do_GET(self):  # 获取模型列表
        out = json.dumps({"data": [{"id": "mock"}]}).encode()
        self.send_response(200); self.send_header("content-type", "application/json"); self.send_header("content-length", str(len(out))); self.end_headers(); self.wfile.write(out)

    def sse(self, obj):
        self.wfile.write(("data: " + json.dumps(obj, ensure_ascii=False) + "\n\n").encode()); self.wfile.flush()

    def stream(self, text, secs):
        n = max(1, len(text) // 3)
        for i in range(0, len(text), 3):
            self.sse({"choices": [{"index": 0, "delta": {"content": text[i:i + 3]}}]})
            time.sleep(secs / n)

    def end(self, reason="stop", prompt=120):
        self.sse({"choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
        self.wfile.write(b'data: {"choices":[],"usage":{"prompt_tokens":%d,"completion_tokens":60}}\n\ndata: [DONE]\n\n' % prompt); self.wfile.flush()

    def calls(self, calls, prompt=120):
        for i, (name, args) in enumerate(calls):
            self.sse({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": i, "id": f"call_{int(time.time()*1000)}_{i}", "type": "function", "function": {"name": name, "arguments": json.dumps(args, ensure_ascii=False)}}]}}]})
        self.end("tool_calls", prompt)

    def d1_reply(self, q, role):
        # 只有下一次模型调用前才检查预算。主控先计满 5 万，再委派给本机的研究员；
        # 子任务在真正发出请求前暂停，「再给 2万」之后才会跑到后两条回复。
        if q == "d1 budget" and role == "user":
            self.stream("我把整理工作交给研究员。", 0.8)
            return self.calls([("delegate", {"agent": "研究员", "task": "d1 summary"})], prompt=49940)
        if q == "d1 summary":
            time.sleep(1)
            self.stream("已整理三款耳机的对比数据。", 0.6)
        elif q == "d1 budget" and role == "tool":
            self.stream("D1 budget resumed", 0.6)
        elif q == "d1 history":
            self.stream("D1 history answer", 0.6)
        else:
            self.stream("不支持的补录请求", 0.3)
        self.end()

    def do_POST(self):
        n = int(self.headers.get("content-length", 0))
        body = json.loads(self.rfile.read(n) or b"{}")
        msgs = body.get("messages", [])
        last = msgs[-1] if msgs else {}
        users = [text_of(m) for m in msgs if m.get("role") == "user"]
        q = (users[-1] if users else "").lower()
        sysmsg = " ".join(text_of(m) for m in msgs if m.get("role") == "system")
        sub = any(k in sysmsg for k in ("你是研究员", "你是整理员", "你是写手"))
        with open(LOG, "a", encoding="utf-8") as f:
            f.write(json.dumps({"t": time.time(), "stream": body.get("stream"), "q": q[:80], "last_role": last.get("role"), "sub": sub, "tools": [t.get("function", {}).get("name") for t in body.get("tools", [])]}, ensure_ascii=False) + "\n")
        if not body.get("stream"):
            out = json.dumps({"choices": [{"message": {"role": "assistant", "content": "pong"}}]}).encode()
            self.send_response(200); self.send_header("content-type", "application/json"); self.send_header("content-length", str(len(out))); self.end_headers(); self.wfile.write(out); return
        if not D1 and "fail" in q and not sub:
            out = json.dumps({"error": {"message": "audit mock: 服务器出错（故意的）"}}).encode()
            self.send_response(500); self.send_header("content-type", "application/json"); self.send_header("content-length", str(len(out))); self.end_headers(); self.wfile.write(out); return
        self.send_response(200); self.send_header("content-type", "text/event-stream"); self.end_headers()
        try:
            if D1:
                return self.d1_reply(q, last.get("role"))
            if sub:
                time.sleep(0.6)
                self.stream("收到，我先查一下资料，再整理成要点：一、续航；二、降噪；三、佩戴舒适度。每项都标了出处。", 5.0)
                return self.end()
            first = last.get("role") == "user"
            if "改写下面这段文字" in q and first:
                time.sleep(0.2)
                self.stream("S32 SYNTHETIC REWRITE", 0.2)
                return self.end()
            if "delete" in q and first:
                time.sleep(0.6)
                return self.calls([("delete_file", {"path": DEL_PATH})])
            if "team" in q and first:
                time.sleep(0.6)
                self.stream("我把它拆成两步，分给研究员和写手。", 0.6)
                return self.calls([("delegate", {"agent": "研究员", "task": "调研三款降噪耳机的续航、降噪和价格"}), ("delegate", {"agent": "写手", "task": "把调研结果写成对比报告"})])
            if "slow" in q and first:
                time.sleep(2.0)
                self.stream("好的，我慢慢说：这是一段用来观察「思考」和「完成」动效的回答，大约要三秒才能吐完。最后一句。", 3.0)
                return self.end()
            self.stream("你好！这是审计用的本地假模型。\n\n1. 第一项\n2. 第二项" if first else "都办好了：结果已经整理在上面。", 2.0)
            self.end()
        except (BrokenPipeError, ConnectionResetError):
            pass


ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
