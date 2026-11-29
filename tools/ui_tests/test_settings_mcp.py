"""设置「Agents」页的「MCP 服务器」：添加（本地命令 / 远程地址）、测试连接、密钥值不回显、编辑沿用、启用 / 只读开关、状态、删除。"""
import os

from ui_support import check, OUT, ROOT


async def open_agents(b, base_url, setup=""):
    ctx = await b.new_context(viewport={"width": 480, "height": 600}, device_scale_factor=2)
    sp = await ctx.new_page()
    errs = []
    sp.on("pageerror", lambda e: errs.append(str(e)))
    sp.on("console", lambda m: m.type == "error" and errs.append(m.text))
    await sp.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
    await sp.add_init_script(
        "window.__mock.cfg.platform = 'windows';"
        "window.__mock.cfg.models = [{ id: 1, name: '', base_url: 'https://api.openai.com/v1', model: 'gpt-4o-mini', vision: true, no_key: false, has_key: true }];"
        "window.__mock.cfg.default_model = 1;" + setup
    )
    await sp.goto(base_url + "/settings.html")
    await sp.add_style_tag(content="html{background:linear-gradient(160deg,#3a4a7a,#1d2244)}")
    await sp.wait_for_timeout(300)
    await sp.click(".x-tabs button:has-text('Agents')")
    await sp.wait_for_timeout(200)
    return ctx, sp, errs


async def fits(sp, sel):
    """sel 里每个元素都在自己的卡片 / 表单里，没有横向溢出、没有挤出边界"""
    return await sp.evaluate(
        """sel => {
            const bad = [];
            for (const box of document.querySelectorAll(sel)) {
                const r = box.getBoundingClientRect();
                if (box.scrollWidth > box.clientWidth + 1) bad.push('溢出 ' + box.className);
                for (const el of box.querySelectorAll('b,p,span,button,input,textarea,svg,.x-seg')) {
                    const e = el.getBoundingClientRect();
                    if (!e.width) continue;
                    if (e.left < r.left - 0.5 || e.right > r.right + 0.5) bad.push((el.id || el.className || el.tagName) + ' ' + (el.textContent || '').trim().slice(0, 12));
                }
            }
            if (document.documentElement.scrollWidth > innerWidth) bad.push('窗口横向滚动');
            const pane = document.querySelector('#paneAgents');
            if (pane.scrollWidth > pane.clientWidth + 1) bad.push('Agents 页横向溢出');
            return bad;
        }""",
        sel,
    )


async def test_mcp_add_test_edit_toggle_delete(b, base_url):
    ctx, sp, errs = await open_agents(b, base_url, "window.__mock.mcpTools = { files: 7 };")
    try:
        mock = lambda: sp.evaluate("__mock")
        txt = lambda s: sp.inner_text(s)
        check(await sp.is_visible("#mcpBox") and "MCP 服务器" in await txt("#mcpT"), "Agents 页有「MCP 服务器」一组")
        check(await sp.is_visible("#mcpEmpty") and "调用前照常询问" in await txt("#mcpEmpty"), "没有服务器时有说明")

        # 添加：本地命令
        await sp.click("#mcpAdd"); await sp.wait_for_timeout(100)
        check(await sp.is_visible("#mcpForm") and not await sp.is_visible("#mcpList") and not await sp.is_visible("#mcpAdd"), "添加时表单替换列表")
        check(await sp.is_visible("#mcpCmd") and not await sp.is_visible("#mcpUrl"), "默认是本地命令")
        check(await sp.get_attribute("#mcpTr [data-v=stdio]", "aria-checked") == "true" and await sp.evaluate("getComputedStyle(document.querySelector('#mcpTr [data-v=stdio]')).backgroundColor") != "rgba(0, 0, 0, 0)", "选中的连接方式有底色")
        await sp.fill("#mcpName", "笔记")
        await sp.fill("#mcpCmd", "npx")
        await sp.click("#mcpSave"); await sp.wait_for_timeout(100)
        check("英文字母" in await txt("#mcpRes") and "bad" in (await sp.get_attribute("#mcpRes", "class")), "名称不合法时在表单里报错，不保存")
        await sp.fill("#mcpName", "files")
        await sp.fill("#mcpArgs", "-y\n@modelcontextprotocol/server-filesystem\nD:\\笔记")
        await sp.fill("#mcpEnv", "LOG_LEVEL=warn\nTOKEN=s3cret-value")
        await sp.click("#mcpRo")
        await sp.click("#mcpTest"); await sp.wait_for_timeout(100)
        check("已连接 · 7 个工具" in await txt("#mcpRes"), f"测试连接显示工具数 {await txt('#mcpRes')!r}")
        t = (await mock())["mcpTests"][-1]
        check(t["old"] is None and t["server"]["env"]["TOKEN"] == "s3cret-value" and t["server"]["read_only"], "测试连接用表单里的内容（新增时 old 为空）")
        check(not await fits(sp, "#mcpForm"), f"表单没有溢出 {await fits(sp, '#mcpForm')}")
        gaps = await sp.evaluate("""() => [...document.querySelectorAll('#mcpForm .x-field, #mcpForm .x-note')].filter(e => e.offsetParent)
            .map(e => e.getBoundingClientRect()).reduce((bad, r, i, a) => i && r.top < a[i - 1].bottom - 0.5 ? bad + 1 : bad, 0)""")
        check(gaps == 0, f"表单里的字段和说明不重叠 {gaps}")
        box = await sp.locator("#mcpBox").bounding_box()
        await sp.screenshot(path=f"{OUT}/40_settings_mcp_form.png", clip={"x": 0, "y": max(0, box["y"] - 8), "width": 480, "height": min(600, box["height"] + 16)})
        await sp.evaluate("document.querySelector('#mcpSave').scrollIntoView({block: 'end'})")
        await sp.screenshot(path=f"{OUT}/40b_settings_mcp_form_test.png")
        await sp.click("#mcpSave"); await sp.wait_for_timeout(200)
        m = await mock()
        s = m["cfg"]["mcp"][0]
        check(s["name"] == "files" and s["transport"] == "stdio" and s["args"][2] == "D:\\笔记" and s["env"] == {"LOG_LEVEL": "warn", "TOKEN": "s3cret-value"} and s["read_only"] and s["enabled"], f"保存了服务器 {s}")
        check(not await sp.is_visible("#mcpForm") and await sp.is_visible("#mcpList"), "保存后回到列表")
        card = sp.locator(".x-mcpc").first
        check("files" in await card.inner_text() and "npx -y @modelcontextprotocol/server-filesystem" in await card.locator(".x-mcpd").inner_text(), "卡片显示名称和命令")
        check("已连接 · 7 个工具" in await card.locator(".x-mcps").inner_text() and "ok" in await card.locator(".x-mcps").get_attribute("class"), "状态：已连接 · N 个工具")
        check(await card.locator("[data-k=read_only] .x-sw").get_attribute("aria-checked") == "true" and await card.locator("[data-k=enabled] .x-sw").get_attribute("aria-checked") == "true", "启用、只读开关反映设置")
        check(await card.locator(".x-mcpi").count() == 1 and await card.locator(".x-mcpi").get_attribute("fill") == "none", "单线图标")

        # 编辑：环境变量只显示名字，留空保存后沿用原来的值
        await card.locator("[data-a=edit]").click(); await sp.wait_for_timeout(100)
        env = await sp.input_value("#mcpEnv")
        check(env == "LOG_LEVEL=\nTOKEN=" and "s3cret" not in await sp.content(), f"编辑时密钥值不回显 {env!r}")
        check("值留空表示不改" in await txt("#mcpSecN"), "说明留空表示不改")
        await sp.click("#mcpSave"); await sp.wait_for_timeout(200)
        s = (await mock())["cfg"]["mcp"][0]
        check(s["env"] == {"LOG_LEVEL": "warn", "TOKEN": "s3cret-value"}, f"没改的密钥值沿用 {s['env']}")

        # 添加：远程地址，测试失败、服务器出错
        await sp.evaluate("__mock.mcpErr = { tracker: '401 未授权：请求头里的令牌不对或者过期了，请到服务商那里重新生成一个令牌再填回来' }")
        await sp.click("#mcpAdd"); await sp.wait_for_timeout(100)
        await sp.fill("#mcpName", "tracker")
        await sp.click("#mcpTr [data-v=http]")
        check(await sp.is_visible("#mcpUrl") and not await sp.is_visible("#mcpCmd"), "切到远程地址")
        await sp.fill("#mcpUrl", "https://bad.example.com/mcp")
        await sp.fill("#mcpHdr", "Authorization: Bearer tok_abc")
        await sp.click("#mcpTest"); await sp.wait_for_timeout(100)
        check("启动不了" in await txt("#mcpRes") and "bad" in await sp.get_attribute("#mcpRes", "class"), "测试失败显示原因")
        await sp.fill("#mcpUrl", "https://mcp.example.com/v1/mcp")
        await sp.click("#mcpSave"); await sp.wait_for_timeout(200)
        s = (await mock())["cfg"]["mcp"][1]
        check(s["transport"] == "http" and s["headers"] == {"Authorization": "Bearer tok_abc"} and s["command"] == "" and s["env"] == {}, f"远程地址保存了请求头 {s}")
        c2 = sp.locator(".x-mcpc").nth(1)
        check("mcp.example.com/v1/mcp" in await c2.locator(".x-mcpd").inner_text(), "远程卡片显示主机和路径")
        st = c2.locator(".x-mcps")
        check("出错：401" in await st.inner_text() and "bad" in await st.get_attribute("class"), "出错时显示原因")
        check("tok_abc" not in await sp.content(), "请求头的值不在页面里")
        check(not await fits(sp, ".x-mcpc"), f"卡片没有溢出或错位 {await fits(sp, '.x-mcpc')}")
        check("…" not in await txt("#mcpBox"), "文字里没有省略号")
        box = await sp.locator("#mcpBox").bounding_box()
        await sp.screenshot(path=f"{OUT}/41_settings_mcp_list.png", clip={"x": 0, "y": max(0, box["y"] - 8), "width": 480, "height": min(600, box["height"] + 16)})

        # 卡片上测试连接：用已保存的那份（old = 名称）
        await c2.locator("[data-a=test]").click(); await sp.wait_for_timeout(150)
        t = (await mock())["mcpTests"][-1]
        check(t["old"] == "tracker" and t["server"]["headers"] == {"Authorization": ""}, "卡片测试连接只带名字，值由后端沿用")

        # 停用
        await card.locator("[data-k=enabled] .x-sw").click(); await sp.wait_for_timeout(200)
        card = sp.locator(".x-mcpc").first
        check((await mock())["cfg"]["mcp"][0]["enabled"] is False and "已停用" in await card.locator(".x-mcps").inner_text(), "停用后状态显示已停用")
        check((await mock())["cfg"]["mcp"][0]["env"]["TOKEN"] == "s3cret-value", "开关保存不丢密钥值")

        # 删除要再点一次确认
        d = card.locator("[data-a=del]")
        await d.click(); await sp.wait_for_timeout(50)
        check(await d.inner_text() == "确认删除" and len((await mock())["cfg"]["mcp"]) == 2, "删除先确认")
        await d.click(); await sp.wait_for_timeout(200)
        names = [x["name"] for x in (await mock())["cfg"]["mcp"]]
        check(names == ["tracker"] and await sp.locator(".x-mcpc").count() == 1, f"删掉了 {names}")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()


async def test_mcp_plain_http_with_secret_warns(b, base_url):
    """远程地址是明文 http://、填了请求头、主机不是本机：表单里提示密钥会明文发送，不拦着保存"""
    ctx, sp, errs = await open_agents(b, base_url, "window.__mock.mcpTools = { lan: 2 };")
    try:
        warn = lambda: sp.is_visible("#mcpPlain")
        await sp.click("#mcpAdd"); await sp.wait_for_timeout(100)
        await sp.fill("#mcpName", "lan")
        await sp.click("#mcpTr [data-v=http]")
        await sp.fill("#mcpUrl", "http://192.168.1.20:8080/mcp")
        check(not await warn(), "没填请求头时不提示")
        await sp.fill("#mcpHdr", "Authorization: Bearer tok_lan")
        check(await warn(), "明文 http:// 加请求头时提示")
        t = await sp.inner_text("#mcpPlain")
        check("不加密" in t and "明文" in t, f"提示是中文、说清楚后果 {t!r}")
        check("…" not in t and "..." not in t, "提示里没有省略号")
        check(not any(ord(ch) > 0x2600 and not ("\u4e00" <= ch <= "\u9fff") and ch not in "，。：、" for ch in t), f"提示里没有表情符号 {t!r}")
        color = await sp.evaluate("getComputedStyle(document.querySelector('#mcpPlain')).color")
        rgb = [int(x) for x in color[color.index("(") + 1:].split(",")[:3]]
        check(not (rgb[0] > 200 and 80 < rgb[1] < 190 and rgb[2] < 90), f"提示不是橙色 {color}")
        check(not await fits(sp, "#mcpForm"), f"提示没有溢出 {await fits(sp, '#mcpForm')}")
        gaps = await sp.evaluate("""() => [...document.querySelectorAll('#mcpForm .x-field, #mcpForm .x-note')].filter(e => e.offsetParent)
            .map(e => e.getBoundingClientRect()).reduce((bad, r, i, a) => i && r.top < a[i - 1].bottom - 0.5 ? bad + 1 : bad, 0)""")
        check(gaps == 0, f"提示和字段不重叠 {gaps}")
        await sp.evaluate("document.querySelector('#mcpPlain').scrollIntoView({block: 'center'})")
        await sp.wait_for_timeout(100)
        await sp.screenshot(path=f"{OUT}/42_settings_mcp_http_warn.png")
        # 本机地址不提示：localhost、127.0.0.0/8、::1
        for u in ["http://localhost:3000/mcp", "http://127.0.0.1:3000/mcp", "http://127.8.9.10/mcp", "http://[::1]:3000/mcp"]:
            await sp.fill("#mcpUrl", u)
            check(not await warn(), f"本机地址不提示 {u}")
        await sp.fill("#mcpUrl", "https://mcp.example.com/mcp")
        check(not await warn(), "https:// 不提示")
        await sp.fill("#mcpUrl", "http://mcp.example.com/mcp")
        check(await warn(), "外网明文地址提示")
        # 切回本地命令时不显示
        await sp.click("#mcpTr [data-v=stdio]")
        check(not await warn(), "本地命令不提示")
        await sp.click("#mcpTr [data-v=http]")
        check(await warn(), "切回远程地址又提示")
        # 不拦着保存
        await sp.click("#mcpSave"); await sp.wait_for_timeout(200)
        s = (await sp.evaluate("__mock"))["cfg"]["mcp"][0]
        check(s["url"] == "http://mcp.example.com/mcp" and s["headers"] == {"Authorization": "Bearer tok_lan"}, f"提示不影响保存 {s}")
        # 编辑已保存的：请求头只显示名字，也算带了密钥
        await sp.locator(".x-mcpc").first.locator("[data-a=edit]").click(); await sp.wait_for_timeout(100)
        check(await sp.input_value("#mcpHdr") == "Authorization:" and await warn(), "编辑已保存的明文地址照样提示")
        check(not errs, f"没有脚本错误 {errs}")
    finally:
        await ctx.close()
