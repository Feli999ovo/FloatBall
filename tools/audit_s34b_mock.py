"""s34b 专用本地假模型（只监听 127.0.0.1）：仅在 d1fav 录制时由驱动启动。

返回固定单行合成回答，不连接真实模型；可选把请求摘要写到指定日志。
用法：python tools/audit_s34b_mock.py [端口] [日志路径]
"""
import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ANSWER = "S34b synthetic favorite answer"
LOG = None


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

    def do_GET(self):
        if not self.path.rstrip("/").endswith("/models"):
            self.send_error(404)
            return
        out = json.dumps({"data": [{"id": "mock"}]}).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)

    def sse(self, obj):
        self.wfile.write(("data: " + json.dumps(obj, ensure_ascii=False) + "\n\n").encode())
        self.wfile.flush()

    def do_POST(self):
        n = int(self.headers.get("content-length", 0))
        body = json.loads(self.rfile.read(n) or b"{}")
        msgs = body.get("messages", [])
        users = [text_of(m) for m in msgs if m.get("role") == "user"]
        q = (users[-1] if users else "").strip()
        if LOG:
            with open(LOG, "a", encoding="utf-8") as f:
                f.write(
                    json.dumps(
                        {"t": time.time(), "stream": bool(body.get("stream")), "q": q[:80]},
                        ensure_ascii=False,
                    )
                    + "\n"
                )
        if not body.get("stream"):
            out = json.dumps({"choices": [{"message": {"role": "assistant", "content": "pong"}}]}).encode()
            self.send_response(200)
            self.send_header("content-type", "application/json")
            self.send_header("content-length", str(len(out)))
            self.end_headers()
            self.wfile.write(out)
            return
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        try:
            for i in range(0, len(ANSWER), 8):
                self.sse({"choices": [{"index": 0, "delta": {"content": ANSWER[i : i + 8]}}]})
                time.sleep(0.05)
            self.sse({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]})
            self.wfile.write(
                b'data: {"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":12}}\n\ndata: [DONE]\n\n'
            )
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass


def main():
    global LOG
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8766
    LOG = sys.argv[2] if len(sys.argv) > 2 else None
    ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()


if __name__ == "__main__":
    main()
