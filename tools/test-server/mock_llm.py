"""OpenAI-compatible mock model for testing. Standalone, stdlib only.
Markers in the last user message (or its history):
  CALL(tool)[{json}]  -> one real tool call, then a short final answer
  LONG                -> ~6 KB markdown reply (Korean, table, code, list)
  SLOW                -> reply streamed at ~20 tokens/s for ~20 s (for interrupt/steer tests)
  THINK               -> reasoning_content first, then the reply
  FAIL                -> HTTP 401
  ECHO                -> the reply is the text after the word ECHO and a line break, for answers with chosen markdown.
                         Other words count only before it: "SLOW ECHO" streams that text slowly.
"""
import json, re, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
LONG = """## 반도체 시장 요약

HBM 수요가 계속 늘고 있어. **메모리 3사** 모두 증설 계획을 발표했고, `HBM4` 양산은 2027년 초로 예상돼.

| 회사 | 점유율 | 전년 대비 |
|---|---:|---:|
| SK하이닉스 | 52% | +4%p |
| 삼성전자 | 31% | -2%p |
| 마이크론 | 17% | -2%p |

1. 첫째 항목은 [링크](https://example.com)를 담고 있어.
2. 둘째 항목
   - 중첩된 목록
   - 하나 더

```python
def dcf(cash_flows, rate):
    \"\"\"현금흐름 할인\"\"\"
    return sum(cf / (1 + rate) ** (i + 1) for i, cf in enumerate(cash_flows))
```

> 인용문은 이렇게 보여야 해.

""" * 3
SHORT = "안녕, 친구. 모의 서버가 보내는 답이야. 한글과 English, 숫자 123이 섞여 있어."
def text_of(c):
    return c if isinstance(c, str) else "\n".join(p.get("text", "") for p in (c or []) if isinstance(p, dict))
class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def _json(self, o, code=200):
        b = json.dumps(o).encode(); self.send_response(code); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        self._json({"object": "list", "data": [{"id": m, "object": "model", "context_length": 64000} for m in ("mock-model", "mock-model-2")]})
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        msgs = body.get("messages", []); ui = max([i for i, m in enumerate(msgs) if m.get("role") == "user"], default=-1)
        user = text_of(msgs[ui].get("content")) if ui >= 0 else ""; done = [m for m in msgs[ui + 1:] if m.get("role") == "tool"]
        user, echo, words = user.partition("ECHO\n")
        if "FAIL" in user: return self._json({"error": {"message": "mock refused on purpose", "type": "invalid_api_key"}}, 401)
        call = None; m = re.findall(r"CALL\((\w+)\)\[(\{.*?\})\](?=\s|$)", user, re.S)
        if len(done) < len(m):
            try: call = (m[len(done)][0], json.dumps(json.loads(m[len(done)][1])))
            except ValueError: pass
        reply = "도구를 실행할게." if call else words if echo else LONG if "LONG" in user else ("천천히 나오는 답변이야. " * 60 if "SLOW" in user else ("도구 실행이 끝났어." if done else SHORT))
        delay = 0.05 if "SLOW" in user else 0.004
        base = {"id": "cmpl-mock", "object": "chat.completion.chunk", "created": int(time.time()), "model": body.get("model", "mock-model")}
        usage = {"prompt_tokens": 1200, "completion_tokens": 300, "total_tokens": 1500}
        if not body.get("stream"):
            msg = {"role": "assistant", "content": reply}
            if call: msg["tool_calls"] = [{"id": "call_%d" % time.time_ns(), "type": "function", "function": {"name": call[0], "arguments": call[1]}}]
            return self._json({**base, "object": "chat.completion", "choices": [{"index": 0, "message": msg, "finish_reason": "tool_calls" if call else "stop"}], "usage": usage})
        self.send_response(200); self.send_header("Content-Type", "text/event-stream"); self.send_header("Connection", "close"); self.end_headers(); self.close_connection = True
        def ev(delta, fin=None, **kw):
            self.wfile.write(b"data: " + json.dumps({**base, "choices": [{"index": 0, "delta": delta, "finish_reason": fin}], **kw}, ensure_ascii=False).encode() + b"\n\n"); self.wfile.flush()
        try:
            ev({"role": "assistant", "content": ""})
            if "THINK" in user and not done:
                for w in ("먼저 질문을 살펴보고, " * 12).split(" "): ev({"reasoning_content": w + " "}); time.sleep(0.02)
            for i in range(0, len(reply), 4): ev({"content": reply[i:i + 4]}); time.sleep(delay)
            if call: ev({"tool_calls": [{"index": 0, "id": "call_%d" % time.time_ns(), "type": "function", "function": {"name": call[0], "arguments": call[1]}}]})
            ev({}, "tool_calls" if call else "stop", usage=usage); self.wfile.write(b"data: [DONE]\n\n"); self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError): pass
if __name__ == "__main__": ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
