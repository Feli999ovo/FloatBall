from pathlib import Path

from ui_support import ROOT, check


async def test_selection_toolbar_renders_dom_before_backdrop(b, base_url):
    """浏览器 mock 只验证页面 DOM 与调用顺序：按钮先画好并调用 sel_place，底图晚到不挡 DOM；
    不代表 Windows 窗口此时已可见（窗口显示由原生侧负责）。"""
    ctx = await b.new_context(viewport={"width": 420, "height": 200}, device_scale_factor=2)
    bp = await ctx.new_page()
    errs = []
    bp.on("pageerror", lambda e: errs.append(str(e)))
    mock = (Path(ROOT) / "tools" / "mock-tauri.js").read_text(encoding="utf-8")
    # 在 mock 之后、selbar.js 之前包住 invoke：sel_place 先记下调用，等测试放行才返回底图。
    extra = """
(() => {
  const core = window.__TAURI__.core, orig = core.invoke, st = window.__mock;
  st.cfgCalls = 0; st.placeCalls = 0;
  core.invoke = async (cmd, args, opts) => {
    if (cmd === "get_config") st.cfgCalls++;
    if (cmd === "sel_place") {
      st.placeCalls++; st.selPlace = args; st.selShown = true;
      await new Promise((r) => { st.releasePlace = r; });
      return st.selBackdrop || null;
    }
    return orig(cmd, args, opts);
  };
})();
"""
    await bp.add_init_script(mock + "\n" + extra)
    await bp.goto(base_url + "/selbar.html")
    await bp.wait_for_timeout(300)
    cfg0 = await bp.evaluate("__mock.cfgCalls")
    check(cfg0 == 1, f"启动时取一次配置缓存起来 {cfg0}")

    await bp.evaluate("__emit('sel:show', {text: '下季度重点：海外支付', app: 'Word', x: 300, y: 300})")
    await bp.wait_for_function("__mock.placeCalls === 1 && document.querySelectorAll('#selBar button').length > 0", timeout=1000)
    labels = await bp.eval_on_selector_all("#selBar button", "x => x.map(b => b.textContent || b.getAttribute('aria-label'))")
    check(labels == ["悬浮球 · 问问它", "问问它", "解释", "翻译", "总结", "改写", "复制", "⋯"], f"底图还没回来，DOM 按钮已按缓存配置画好 {labels}")
    check(await bp.evaluate("__mock.cfgCalls") == cfg0, "选中后不再多取一次配置")
    check(not await bp.evaluate("document.querySelector('#selBar').classList.contains('glassy')"), "底图未到：先用不透明底")
    pl = (await bp.evaluate("__mock")).get("selPlace") or {}
    check(pl.get("x") == 300 and pl.get("y") == 300 and 300 < pl.get("w", 0) < 420 and 36 < pl.get("h", 0) < 50, f"先请程序按量好的大小摆放 {pl}")

    # 放行底图：按钮不受影响，毛玻璃随后垫上
    await bp.evaluate("""() => {
        const c = document.createElement('canvas'); c.width = 40; c.height = 30;
        const g = c.getContext('2d'); g.fillStyle = '#4b6cb7'; g.fillRect(0, 0, 40, 30);
        __mock.selBackdrop = { url: c.toDataURL('image/jpeg'), w: 420, h: 300 };
        __mock.releasePlace();
    }""")
    await bp.wait_for_function("document.querySelector('#selBar').classList.contains('glassy')", timeout=1000)
    check(await bp.inner_text("#selBar [data-a=copy]") == "复制" and not errs, "底图回来垫上毛玻璃，页面 DOM 正常 " + "; ".join(errs))
    await ctx.close()
