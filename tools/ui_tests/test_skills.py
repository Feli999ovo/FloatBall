import os

from ui_support import check, OUT, ROOT


async def test_skills_window(b, base_url, tmp_path):
    # ───────── 技能库窗口（原型右键「技能」→ #lbScrim .x-lbw，这里是单独的系统窗口，780×560） ─────────
    ctx = await b.new_context(viewport={"width": 780, "height": 560}, device_scale_factor=2)
    pg = await ctx.new_page()
    errs = []
    pg.on("pageerror", lambda e: errs.append(str(e)))
    pg.on("console", lambda m: m.type == "error" and errs.append(m.text))
    await pg.add_init_script(path=os.path.join(ROOT, "tools", "mock-tauri.js"))
    await pg.add_init_script("""window.__mock.cfg.fx = false;
        window.__mock.cfg.agents.push({id:'research', name:'研究员', role:'搜索与阅读', tint:'#A9BEDB', emoji:'', tools:['读文件'], prompt:'查找资料', model:0, fallback:0, auto:false, skills:[]});""")
    await pg.goto(base_url + "/skills.html")
    await pg.wait_for_timeout(400)
    shot = lambda n: pg.screenshot(path=f"{OUT}/{n}.png")
    mock = lambda: pg.evaluate("__mock")

    # 空库：原型的空状态
    check(await pg.inner_text(".x-lbz") == "还没有技能" and "还没有技能" in await pg.inner_text(".x-lbe"), "空技能库：左栏和右栏都是原型的空状态")
    check(await pg.inner_text("#lbCount") == "", "空库不显示个数")
    await shot("40_skills_empty")

    # 新建：直接进编辑，名称获得焦点；做法预填原型的四段骨架
    await pg.click("#lbNew"); await pg.wait_for_timeout(150)
    check(await pg.evaluate("document.activeElement.id") == "lbfName" and "## 流程" in await pg.input_value("#lbfHow"), "新建技能：进入编辑，名称获得焦点，做法预填骨架")
    check(await pg.inner_text(".x-lbh h3") == "新建技能" and await pg.inner_text(".x-lbi b") == "新技能", "列表顶上出现一条「新技能」")
    await pg.fill("#lbfName", "周报写法")
    await pg.fill("#lbfDesc", "按公司格式写周报：本周完成、问题、下周计划；用户说写周报时使用。")
    check(await pg.inner_text(".x-lbcc") == "32 / 1024", "说明字数计数")
    await pg.fill("#lbfHow", "## 流程\n1. 读本周的日程\n2. 按三段起草，参考 `周报模板.md`\n## 规则\n- 每段最多 5 条")
    f = tmp_path / "周报模板.md"; f.write_text("# 周报 · 第 N 周\n", encoding="utf-8")
    await pg.click(".x-lbadd")
    await pg.set_input_files("#lbFilePick", str(f)); await pg.wait_for_timeout(200)
    check("周报模板.md" in await pg.inner_text(".x-lbfl") and "模板" in await pg.inner_text(".x-lbfl .x-fk"), "添加附带文件：复制进技能，按名字认出是模板")
    await pg.locator(".x-lbg .x-lbtl", has_text="读文件").first.click()
    await pg.locator(".x-lbg .x-lbtl", has_text="发邮件").click()
    await shot("41_skills_edit")
    await pg.get_by_role("button", name="保存").click(); await pg.wait_for_timeout(300)
    m = await mock()
    sk = m["cfg"]["skills"][0]
    check(sk["name"] == "周报写法" and sk["when"].startswith("按公司格式") and sk["steps"].startswith("## 流程") and sk["tools"] == ["读文件", "发邮件"] and sk["files"][0]["name"] == "周报模板.md", f"保存：名称 / 说明 / 做法 / 工具 / 附带文件都存进配置 {sk}")
    check(all(sk["id"] in (g.get("skills") or []) for g in m["cfg"]["agents"]), "新建的技能默认所有 Agent 都会（原型「全部 Agent」）")
    check(await pg.inner_text(".x-lbh h3") == "周报写法" and await pg.inner_text("#lbCount") == "1 个", "保存后回到说明书，标题栏显示 1 个")
    md = await pg.evaluate("[document.querySelectorAll('.x-md h4').length, document.querySelectorAll('.x-md ol li').length, document.querySelector('.x-md code').textContent]")
    check(md == [2, 2, "周报模板.md"], f"做法按 Markdown 显示（标题、有序列表、代码）{md}")
    check(await pg.inner_text(".x-lbi small") == "我创建的还没用过", "列表行：来源 + 还没用过")
    check(await pg.locator(".x-lbtl .x-lbcf").count() == 1, "需确认的工具带「需确认」")
    await shot("42_skills_doc")

    # 谁能用：看说明书时点掉主控，马上存到各个 Agent 的「会的技能」
    await pg.locator(".x-lbwho [data-who=lead]").click(); await pg.wait_for_timeout(200)
    m = await mock()
    check(m["skillAgents"]["agents"] == ["research"] and sk["id"] not in m["cfg"]["agents"][0]["skills"], f"谁能用：只留研究员 {m['skillAgents']}")
    await pg.locator(".x-lbwho [data-who=research]").click(); await pg.wait_for_timeout(150)
    check("至少留一个 Agent" in await pg.inner_text("#toast"), "至少留一个 Agent")
    await pg.locator(".x-lbwho .x-lbtl", has_text="全部 Agent").click(); await pg.wait_for_timeout(200)
    check(await pg.get_attribute(".x-lbwho .x-lbtl >> nth=0", "aria-pressed") == "true", "点「全部 Agent」恢复")

    # 停用：列表行变「已停用」，「在对话里试试」不能点
    await pg.click(".x-lbon .x-sw"); await pg.wait_for_timeout(300)
    check((await mock())["cfg"]["skills"][0]["on"] is False and "已停用" in await pg.inner_text(".x-lbi small"), "停用后 Agent 不再用它")
    check(await pg.is_disabled(".x-lbf .x-pri"), "停用时不能在对话里试")
    await shot("43_skills_off")
    await pg.click(".x-lbon .x-sw"); await pg.wait_for_timeout(300)
    await pg.get_by_role("button", name="在对话里试试").click(); await pg.wait_for_timeout(100)
    check((await mock()).get("skillTry") == "周报写法", "在对话里试试：交给小球")

    # 编辑 → 取消不改；编辑 → 删除要确认
    await pg.get_by_role("button", name="编辑「周报写法」").click(); await pg.wait_for_timeout(100)
    await pg.fill("#lbfName", "不要保存")
    await pg.keyboard.press("Escape"); await pg.wait_for_timeout(100)
    check(await pg.inner_text(".x-lbh h3") == "周报写法", "编辑时 Esc 取消，不保存")
    check((await mock()).get("closed") is None, "编辑时 Esc 不关窗口")

    # 导入：选 SKILL.md 和它的脚本；导入的技能一直挂着提醒
    d = tmp_path / "pack"; d.mkdir()
    (d / "SKILL.md").write_text("---\nname: 合同审阅\ndescription: 审阅合同条款，找出风险条款；用户发来合同时使用。\n---\n## 流程\n1. 读合同全文\n", encoding="utf-8")
    (d / "compare.py").write_text("print('ok')\n", encoding="utf-8")
    await pg.click("#lbImp")
    await pg.set_input_files("#lbImpPick", [str(d / "SKILL.md"), str(d / "compare.py")]); await pg.wait_for_timeout(400)
    sk2 = (await mock())["cfg"]["skills"][1]
    check(sk2["name"] == "合同审阅" and sk2["src"] == "imp" and sk2["when"].startswith("审阅合同") and sk2["steps"].startswith("## 流程") and sk2["files"][0]["kind"] == "script", f"导入 SKILL.md：名称、说明、做法、脚本都进来了 {sk2}")
    check("只安装信任来源的技能" in await pg.inner_text(".x-lbno") and "脚本在你电脑上运行" in await pg.inner_text(".x-lbfl"), "导入的技能提醒只装信任来源，脚本标出来")
    await shot("44_skills_import")

    # 搜索
    await pg.fill("#lbSearch", "合同"); await pg.wait_for_timeout(100)
    check(await pg.locator(".x-lbi").count() == 1, "搜索按名称和说明过滤")
    await pg.fill("#lbSearch", "没有这个"); await pg.wait_for_timeout(100)
    check(await pg.inner_text(".x-lbz") == "没有匹配的技能", "搜不到：没有匹配的技能")
    await pg.fill("#lbSearch", ""); await pg.wait_for_timeout(100)

    # 删除：编辑 → 删除 → 确认
    await pg.get_by_role("button", name="编辑「合同审阅」").click(); await pg.wait_for_timeout(100)
    await pg.locator(".x-lbf .x-lbq", has_text="删除").click(); await pg.wait_for_timeout(100)
    check("删除「合同审阅」？" in await pg.inner_text(".x-lbf"), "删除前先问")
    await shot("45_skills_delete")
    await pg.locator(".x-lbf .x-lbx").click(); await pg.wait_for_timeout(300)
    check(len((await mock())["cfg"]["skills"]) == 1 and await pg.inner_text("#lbCount") == "1 个", "确认后删掉")

    # 别处要打开某个技能（对话里存为技能、Agent 编辑页「技能库 ›」）
    await pg.evaluate("__emit('skills:goto', __mock.cfg.skills[0].id)"); await pg.wait_for_timeout(100)
    check(await pg.get_attribute(".x-lbi", "aria-current") == "true", "skills:goto 选中那个技能")
    await pg.keyboard.press("Escape"); await pg.wait_for_timeout(100)
    check((await mock()).get("closed") == 1, "看说明书时 Esc 关掉窗口")
    # 窗口预先建好、关掉只藏起来：× 淡出（.off）后藏；Rust 发 skills:open（带底图、位置、要选中的技能）就复位淡入
    await pg.click("#lbClose"); await pg.wait_for_timeout(50)
    check(await pg.evaluate("document.body.classList.contains('off')"), "× 关闭：先淡出（body.off）")
    await pg.wait_for_timeout(300)
    check((await mock()).get("hidden") == 1, "淡出后藏起来，不销毁窗口")
    await pg.evaluate("__emit('skills:open', { bd: null, goto: __mock.cfg.skills[0].id, x: 0, y: 0, scale: 2 })"); await pg.wait_for_timeout(150)
    g = await pg.evaluate("[document.body.classList.contains('off'), document.querySelector('.x-lbi').getAttribute('aria-current'), document.activeElement.classList.contains('x-lbi')]")
    check(g == [False, "true", True], f"skills:open：淡入、选中要打开的技能、光标在列表上 {g}")
    check(not errs, "技能库无 JS 错误 " + "; ".join(errs))
    await ctx.close()
