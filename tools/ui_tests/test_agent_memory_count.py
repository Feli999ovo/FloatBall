"""任务页 Agent 弹卡：只查条数，手动控制各次请求的完成顺序。"""
import asyncio
from pathlib import Path

from ui_support import ROOT, check


async def test_agent_memory_count(b, base_url):
    pg = await b.new_page(viewport={"width": 120, "height": 120}, device_scale_factor=2)
    errors = []
    pg.on("pageerror", lambda e: errors.append(str(e)))
    try:
        await pg.expose_function("__resize", lambda w, h: asyncio.ensure_future(
            pg.set_viewport_size({"width": int(w), "height": int(h)})))
        mock = Path(ROOT, "tools", "mock-tauri.js").read_text(encoding="utf-8")
        await pg.add_init_script(mock + """
        ;(() => {
            const cfg = __mock.cfg, lead = cfg.agents[0], invoke = __TAURI__.core.invoke;
            cfg.models = [{id: 1, model: 'mock', no_key: true}];
            cfg.default_model = 1;
            cfg.agents.push({...lead, id: 'research', name: '研究员', role: '搜索'},
                            {...lead, id: 'writer', name: '写手', role: '写作'});
            window.countRequests = [];
            __TAURI__.core.invoke = (cmd, args) => {
                if (cmd !== 'agent_memory_counts') return invoke(cmd, args);
                return new Promise((resolve, reject) => countRequests.push({resolve, reject}));
            };
        })();""")
        await pg.goto(base_url + "/index.html")
        await pg.wait_for_function("window.S?.cfg?.ready && !morphing")
        await pg.evaluate("__emit('menu', 'new_chat')")
        await pg.wait_for_function("S.open && !morphing")
        await pg.fill("#ask", "还没发送的草稿")
        await pg.click("#tabTask")
        pop = pg.locator("#tasks .x-agp")
        memory = pop.locator(".memory-count")
        await pg.click("#tasks .x-ag[data-ag=research]")
        check(await memory.inner_text() == "独立记忆 · 读取中…", "首次请求尚未完成，不显示假 0")
        await pg.evaluate("countRequests[0].reject('读取失败')")
        check(await memory.inner_text() == "独立记忆 · 读取失败", "没有成功读到计数，不能当作空记忆")

        await pg.evaluate("__emit('memory:changed', 'research')")
        await pg.click("#tasks .x-ag[data-ag=writer]")
        await pg.evaluate("countRequests[2].resolve({research: 7, writer: 3})")
        await pg.evaluate("countRequests[1].resolve({research: 6, writer: 1})")
        check(await pop.locator('b').inner_text() == "写手" and
              await memory.inner_text() == "独立记忆 · 3 条", "快速切换 Agent，迟到的旧结果不覆盖当前弹卡")
        check(await memory.evaluate("p => p.previousElementSibling.matches('.x-agm') && p.nextElementSibling.textContent === '空闲'"),
              "与原型一致：记忆条数在模型和忙闲状态之间")

        await pop.locator(".x-agx").focus()
        await pg.evaluate("__emit('memory:changed', 'writer')")
        await pg.evaluate("__emit('memory:changed', 'writer')")
        await pg.evaluate("countRequests[4].resolve({research: 7})")
        await pg.evaluate("countRequests[3].reject('旧请求失败')")
        check(await memory.inner_text() == "独立记忆 · 0 条", "成功查询缺少该 Agent 才显示 0，旧失败不覆盖")
        check(await pg.evaluate("document.activeElement.matches('.x-agx')"), "刷新条数保留更换按钮的焦点")
        await pg.evaluate("__emit('memory:changed', 'writer')")
        await pg.evaluate("countRequests[5].reject('读取失败')")
        check(await memory.inner_text() == "独立记忆 · 读取失败", "刷新失败不沿用之前的 0 条")
        await pg.evaluate("__emit('memory:changed', 'writer')")
        await pg.keyboard.press("Escape")
        await pg.evaluate("countRequests[6].resolve({writer: 4})")
        check(await pop.is_hidden() and await pg.input_value("#ask") == "还没发送的草稿", "迟到的响应不重开弹卡或改写草稿")
        check(await pg.evaluate("!__mock.calls.includes('agent_memory_list')"), "弹卡没有读取记忆内容")
        check(not errors, f"弹卡刷新没有脚本错误 {errors}")
    finally:
        await pg.close()
