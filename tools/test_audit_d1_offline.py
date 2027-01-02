"""离线检查 D1 审计修复：同源路由回调和真实历史行 UIA 落点约束（不启动 GUI/网络/浏览器）。"""
import ast
import asyncio
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOOLS = ROOT / "tools"
sys.path.insert(0, str(TOOLS))

import audit_proto  # noqa: E402


class FakeRequest:
    def __init__(self, url):
        self.url = url


class FakeRoute:
    def __init__(self, url):
        self.request = FakeRequest(url)
        self.continued = 0
        self.aborted = 0

    async def continue_(self):
        self.continued += 1

    async def abort(self):
        self.aborted += 1


async def check_same_origin_route():
    origin = "http://127.0.0.1:8000/"
    handler = audit_proto._same_origin_route(origin)
    # Playwright 路由回调可能传第二个位置参数 Request；它不能覆盖闭包里的 origin。
    same = FakeRoute("http://127.0.0.1:8000/index.html")
    await handler(same, FakeRequest("http://127.0.0.1:8000/index.html"))
    assert same.continued == 1 and same.aborted == 0

    # 只传 route 的调用形式也必须保持同源放行。
    same_one_arg = FakeRoute("http://127.0.0.1:8000/style.css")
    await handler(same_one_arg)
    assert same_one_arg.continued == 1 and same_one_arg.aborted == 0

    for url in (
        "https://fonts.googleapis.com/css2",
        "http://127.0.0.1:8000.evil.test/x",
        "http://127.0.0.1:8001/x",
        "https://example.com/",
    ):
        outside = FakeRoute(url)
        await handler(outside, FakeRequest(url))
        assert outside.continued == 0 and outside.aborted == 1, url


def main():
    asyncio.run(check_same_origin_route())

    for name in ("audit_proto.py", "audit-windows.ps1", "audit_compose.py"):
        path = TOOLS / name
        if name.endswith(".py"):
            ast.parse(path.read_text(encoding="utf-8"), filename=name)

    proto_src = (TOOLS / "audit_proto.py").read_text(encoding="utf-8")
    assert "def _same_origin_route(origin: str):" in proto_src
    assert "async def d1_route(route, origin=origin):" not in proto_src
    assert 'await ctx.route("**/*", _same_origin_route(origin))' in proto_src
    assert 'D1_PREP = {"s31": prep_s31, "s34": prep_s34}' in proto_src
    assert '"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"' in proto_src
    assert "s34b_route(route):" in proto_src and "s33_route(route):" in proto_src
    assert 'EV_MARK.update({"star": ("pointerup", 0), "history": ("pointerup", 0), "favorites": ("pointerup", 0), "read_fav": ("pointerup", 0)})' in proto_src

    win_src = (TOOLS / "audit-windows.ps1").read_text(encoding="utf-8-sig")
    for token in (
        "function D1HistoryPick(",
        "function D1HistoryHitCheck(",
        "function D1HistoryPoint {",
        "D1HistoryHitCheck $hit $item $window $walker $merged",
        "[System.Windows.Automation.ControlType]::List",
        "D1HistoryPick @{ left = $rect.Left",
        "[Audit.W]::RootAt($pick.x, $pick.y) -ne $hw",
        "[System.Windows.Automation.AutomationElement]::FromPoint($pt)",
        "if (-not $Hit.Equals($Item) -and $hitName -cne 'd1 history' -and $hitName -cnotmatch $Merged)",
        "if ($node.Equals($Item)) { $inside = $true; break }",
        "if ($node.Current.ControlType.ProgrammaticName -eq 'ControlType.Button')",
        "if (-not $inside) { return @{ ok = $false;",
        "M 'listed'",
        "M 'reopen'",
        "M 'restored'",
        "Initialize-S32UndoAlias $Only $Wallpaper $PSScriptRoot",
        "Initialize-S34bFavAlias $Only $Wallpaper $PSScriptRoot",
        "Initialize-S33SlashAlias $Only $Wallpaper $PSScriptRoot",
        "$d1Keys = @('s31', 's34')",
        "if ($script:S32UndoOnly) { Invoke-S32UndoAudit }",
        "if ($script:S34bOnly) { Invoke-S34bFavAudit }",
        "if ($script:S33SlashOnly) { Invoke-S33SlashAudit }",
    ):
        assert token in win_src, token
    assert "$d1Only = $Only -match '(^|,)\\s*(s31|s34)(,|$)'" in win_src
    assert "未验：原型划词" not in win_src and "未验：产品无" not in win_src
    print("ok audit_d1_offline")


if __name__ == "__main__":
    main()
