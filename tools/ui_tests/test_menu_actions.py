from ui_support import check, enable_model


async def test_menu_actions(orb_page):
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(300)
    await pg.evaluate("orb.dispatchEvent(new PointerEvent('contextmenu', { pointerType: 'touch', cancelable: true }))")
    check(await pg.evaluate("!__mock.menuShown"), "触摸长按不误开小球右键菜单")
    # 「交给终端」照原型不在右键菜单里，在对话卡片标题栏的「⋯」里
    await pg.evaluate("__emit('menu', 'new_chat')"); await pg.wait_for_timeout(1000)
    await pg.click("#moreBtn"); await pg.wait_for_timeout(200)
    await pg.click("#moreDd [data-cm=ho]"); await pg.wait_for_timeout(300)
    check(await pg.is_visible("#vHo") and await pg.is_visible("#vChat"), "「⋯」→ 交给终端：显示交接面板（照原型 #ho 浮在对话上，对话留在下面）")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(300)
    # 技能库「在对话里试试」：展开对话，输入框里写好用哪个技能
    await pg.evaluate("__emit('skill:try', '周报写法')"); await pg.wait_for_timeout(1000)
    check(await pg.is_visible("#vChat") and await pg.input_value("#ask") == "用技能「周报写法」：" and await pg.evaluate("document.activeElement.id") == "ask", "技能库「在对话里试试」：展开对话，输入框带上技能")
    await pg.fill("#ask", "")
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(300)
    # 配了多个 Agent：任务页顶上有 Agents 头像条，右键「定时任务」不能把它滚出去（原型只切页不滚动）
    await pg.evaluate("""() => { const L = __mock.cfg.agents[0]; __mock._ag = __mock.cfg.agents;
        __mock.cfg.agents = [L, ...[['research','研究员'],['organize','整理员'],['writer','写手']].map(([id, name]) => ({ ...L, id, name, role: '' }))]; __emit('config'); }""")
    await pg.wait_for_timeout(200)
    await pg.evaluate("__emit('menu', 'routines')"); await pg.wait_for_timeout(1000)
    a = await pg.evaluate("(() => { const r = document.querySelector('#tasks .x-ags'), t = document.querySelector('#tasks').getBoundingClientRect(); if (!r) return null; const b = r.getBoundingClientRect(); return [b.top, b.bottom, t.top, t.bottom, r.querySelectorAll('.x-ag').length]; })()")
    check(a is not None and a[0] >= a[2] - 1 and a[1] <= a[3] + 1 and a[4] == 3, f"右键「定时任务」：Agents 头像条在可见区域 {a}")
    g = await pg.evaluate("(() => { const h = document.querySelector('#routineHead').getBoundingClientRect(), t = document.querySelector('#tasks').getBoundingClientRect(); return [h.top, h.bottom, t.top, t.bottom]; })()")
    check(await pg.is_visible("#vTask") and await pg.inner_text("#routineHead") == "定时任务" and g[0] >= g[2] - 1 and g[1] <= g[3] + 1, f"右键「定时任务」：任务页展开，组标题在可见区域 {g}")
    await shot("14b_ctx_routines")
    await pg.evaluate("__mock.cfg.agents = __mock._ag; __emit('config')"); await pg.wait_for_timeout(200)
    await pg.evaluate("__emit('menu', 'sleep')"); await pg.wait_for_timeout(1000)
    check(await pg.evaluate("document.body.classList.contains('collapsed') && document.querySelector('#orb').classList.contains('s-sleep')"), "右键「睡眠」：先收起卡片，收起动画结束后仍是睡眠表情")
    await shot("14c_ctx_sleep")
    check(await pg.evaluate("__mock.cursorWatch.sleeping"), "小球入睡后同步菜单打开时读取的睡眠状态")
    await pg.evaluate("__emit('menu', 'sleep')"); await pg.wait_for_timeout(100)
    check(await pg.evaluate("document.body.classList.contains('collapsed') && document.querySelector('#orb').classList.contains('s-idle')"), "睡着时再点「睡眠」：唤醒但不展开")
    await pg.evaluate("__emit('menu', 'sleep')")
    check(await pg.evaluate("__mock.cursorWatch.sleeping"), "再次入睡，菜单应显示唤醒")
    await pg.evaluate("__emit('menu', 'wake')")
    check(await pg.evaluate("!S.open && orb.classList.contains('s-idle') && !__mock.cursorWatch.sleeping"), "右键「唤醒」：恢复待机，不展开")
    await pg.evaluate("__emit('menu', 'wake')")
    check(await pg.evaluate("!S.open && orb.classList.contains('s-idle')"), "指针先唤醒后再点「唤醒」不会重新睡着")
    await pg.evaluate("__emit('menu', 'sleep')"); await pg.wait_for_timeout(100)
    await pg.click("#orb"); await pg.wait_for_timeout(1000)
    st = await pg.evaluate("[document.body.classList.contains('collapsed'), document.body.classList.contains('card'), document.querySelector('#orb').classList.contains('s-sleep'), document.activeElement.id]")
    check(st == [False, False, False, "ask"], f"点睡着的悬浮球：醒来并只开胶囊（照原型，有内容才出卡） {st}")
    await pg.mouse.move(0, 0)  # 光标移出球，避免收起后既有的 hover 唤醒干扰睡眠检查
    await pg.evaluate("__mock.slow = true; __mock.cancelled = null")
    await pg.fill("#ask", "睡眠时后台继续工作"); await pg.press("#ask", "Enter"); await pg.wait_for_timeout(300)
    await pg.evaluate("__emit('menu', 'new_chat')"); await pg.wait_for_timeout(100)
    await pg.evaluate("__emit('menu', 'sleep')"); await pg.wait_for_timeout(1000)
    check(await pg.evaluate("document.querySelector('#orb').classList.contains('s-sleep') && document.querySelector('#tBadge').textContent === '1' && !__mock.cancelled"), "后台任务在跑时也能睡眠，不会停止任务")
    await pg.evaluate("__mock.slow = false")
    await pg.wait_for_function("document.querySelector('#tBadge').hidden", timeout=15000)
    await pg.wait_for_selector("#peek.on", timeout=3000)  # 完成角标先更新，小泡还要等窗口动画
    check(await pg.evaluate("document.querySelector('#orb').classList.contains('s-done') && +document.querySelector('#orb').dataset.done > 0 && document.querySelector('#peek').classList.contains('on')"), "后台完成：唤醒表情，完成小泡和角标照常显示")
    check(not errs, "右键新增入口无 JS 错误 " + "; ".join(errs))
