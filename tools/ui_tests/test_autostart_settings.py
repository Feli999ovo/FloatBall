"""外观页开机启动：只用浏览器内存里的 Tauri mock，不接触系统启动项。"""
from pathlib import Path

import pytest_asyncio
from playwright.async_api import expect

from ui_support import OUT, ROOT


@pytest_asyncio.fixture
async def appearance(b, base_url):
    ctx = await b.new_context(viewport={"width": 480, "height": 600})
    try:
        page = await ctx.new_page()
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        mock = (Path(ROOT) / "tools" / "mock-tauri.js").read_text(encoding="utf-8")
        await page.add_init_script(mock + """
        ;__mock.cfg.autostart = true;
        __mock.cfg.models = [{id: 1, model: 'test', base_url: '', no_key: true}];
        __mock.cfg.default_model = 1;
        __mock.requests = [];
        const invoke = __TAURI__.core.invoke;
        __TAURI__.core.invoke = async (cmd, args) => {
          if (cmd === 'get_config' && __mock.readFail) throw '暂时无法读取';
          if (cmd === 'set_autostart') {
            __mock.requests.push(args.on);
            if (__mock.hold) await new Promise(resolve => { __mock.release = resolve; });
            if (__mock.reject) throw '系统拒绝修改';
            if (__mock.unchanged) return __mock.cfg.autostart;
          }
          return invoke(cmd, args);
        };
        """)
        await page.goto(base_url + "/settings.html")
        await page.wait_for_function("__mock.calls.includes('catalog_refresh')")
        # 未提交的其他页草稿，若调用全量 reload() 会被还原为 7.2。
        await page.locator("#usdCny").evaluate("el => el.value = '6.8'")
        await page.click('[data-tab="look"]')
        switch = page.get_by_role("switch", name="开机启动", exact=True)
        await expect(switch).to_have_attribute("aria-checked", "true")
        await expect(switch).to_be_enabled()
        assert await page.evaluate("__mock.requests") == []
        yield page, switch
        assert await page.input_value("#usdCny") == "6.8"
        assert "save_prefs" not in await page.evaluate("__mock.calls")
        assert not errors
    finally:
        await ctx.close()


async def test_autostart_toggle_and_menu_sync(appearance):
    page, switch = appearance
    await switch.scroll_into_view_if_needed()
    await page.screenshot(path=f"{OUT}/settings_autostart.png")
    await switch.click()
    await expect(switch).to_have_attribute("aria-checked", "false")
    assert await page.evaluate("__mock.cfg.autostart") is False
    await switch.click()
    await expect(switch).to_have_attribute("aria-checked", "true")
    assert await page.evaluate("__mock.cfg.autostart") is True
    await page.evaluate("__mock.cfg.autostart = false; __mock.focus.forEach(f => f({payload: true}))")
    await expect(switch).to_have_attribute("aria-checked", "false")
    await page.click('[data-tab="model"]')
    await page.evaluate("__mock.cfg.autostart = true")
    await page.click('[data-tab="look"]')
    await expect(switch).to_have_attribute("aria-checked", "true")
    assert await page.evaluate("__mock.requests") == [False, True]


async def test_autostart_pending_and_actual_result(appearance):
    page, switch = appearance
    await page.evaluate("__mock.hold = __mock.unchanged = true")
    await switch.evaluate("el => { el.click(); el.click(); }")
    await expect(switch).to_be_disabled()
    await page.evaluate("__mock.release()")
    await expect(switch).to_be_enabled()
    await expect(switch).to_have_attribute("aria-checked", "true")
    await expect(page.locator("#toast.on")).to_contain_text("开机启动")
    assert await page.evaluate("__mock.requests") == [False]


async def test_autostart_refocus_during_write_and_read_retry(appearance):
    page, switch = appearance
    await page.evaluate("__mock.hold = true")
    await switch.click()
    await page.evaluate("__mock.focus.forEach(f => f({payload: true}))")
    await expect(switch).to_be_disabled()
    await page.evaluate("__mock.readFail = true; __mock.release()")
    await expect(page.locator("#toast.on")).to_contain_text("暂时无法读取")
    await expect(switch).to_be_disabled()
    await page.evaluate("__mock.readFail = false; __mock.focus.forEach(f => f({payload: true}))")
    await expect(switch).to_have_attribute("aria-checked", "false")
    await expect(switch).to_be_enabled()
    assert await page.evaluate("__mock.requests") == [False]


async def test_autostart_failure_reads_back_then_retries(appearance):
    page, switch = appearance
    # 请求失败时，模拟菜单已经改过系统状态，不能简单回滚到点击前的值。
    await page.evaluate("__mock.reject = true; __mock.cfg.autostart = false")
    reads = (await page.evaluate("__mock.calls")).count("get_config")
    await switch.click()
    await expect(page.locator("#toast.on")).to_contain_text("系统拒绝修改")
    await expect(switch).to_have_attribute("aria-checked", "false")
    assert (await page.evaluate("__mock.calls")).count("get_config") > reads
    await page.evaluate("__mock.reject = false")
    await switch.click()
    await expect(switch).to_have_attribute("aria-checked", "true")
    assert await page.evaluate("__mock.requests") == [False, True]
