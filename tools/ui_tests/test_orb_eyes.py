from ui_support import check, enable_model

# 小球窗口 96×96，球心在 (48, 48)，球 72px（边在 12 / 84）
EYES = """(() => { const o = document.querySelector('#orb'), f = o.querySelector('.face'), hl = o.querySelector('.body .hl');
    const num = (v) => v.split(' ').map(parseFloat).concat([0, 0]).slice(0, 2);
    return { face: num(getComputedStyle(f).translate === 'none' ? '0px 0px' : getComputedStyle(f).translate),
             hl: num(getComputedStyle(hl).translate === 'none' ? '0px 0px' : getComputedStyle(hl).translate),
             cls: o.className }; })()"""


async def cursor(pg, x, y, moved=True):
    await pg.evaluate(f"__emit('orb:cursor', {{ x: {x}, y: {y}, moved: {'true' if moved else 'false'} }})")


async def settle(pg):
    await pg.wait_for_timeout(900)
    return await pg.evaluate(EYES)


async def test_global_cursor_drives_eyes(orb_page):
    """Rust 发来的全局光标（窗口外）让眼睛朝指针偏 ±2.5px、高光反向 ±4px，300px 外不动；展开、拖动时停读"""
    pg, shot, errs = orb_page
    await pg.wait_for_timeout(300)
    # 还没设置模型时启动会好奇 4 秒：好奇时照原型的老算法，眼睛朝指针偏 5px × min(距离 / 160, 1)
    await cursor(pg, 48 + 150, 48)
    g = await settle(pg)
    check("s-curious" in g["cls"] and abs(g["face"][0] - 5 * 150 / 160) < 0.05, f"好奇时眼睛偏得更多 {g}")
    await enable_model(pg)
    await pg.evaluate("mood('idle')")
    log = await pg.evaluate("__mock.cursorWatchLog || []")
    check(log and log[-1] == {"on": True, "sleeping": False}, f"收起时请 Rust 读全局光标 {log}")

    # 窗口右边 150px（球边外 114px）：满幅，眼睛向右 2.5、高光向左 4
    await cursor(pg, 48 + 150, 48)
    g = await settle(pg)
    check(abs(g["face"][0] - 2.5) < 0.05 and abs(g["face"][1]) < 0.05, f"指针在窗口外右侧：眼睛向右 2.5px {g}")
    check(abs(g["hl"][0] + 4) < 0.05 and abs(g["hl"][1]) < 0.05, f"高光反向偏 4px {g}")
    await shot("eyes_follow_right")

    # 左上方 45°
    await cursor(pg, 48 - 120, 48 - 120)
    g = await settle(pg)
    k = 2.5 / 2 ** 0.5
    check(abs(g["face"][0] + k) < 0.05 and abs(g["face"][1] + k) < 0.05, f"指针在左上：眼睛朝左上 {g}")

    # 离球边 270px：强度一半（原型 (300 − 边距) / 60）
    await cursor(pg, 84 + 270, 48)
    g = await settle(pg)
    check(abs(g["face"][0] - 1.25) < 0.05 and abs(g["hl"][0] + 2) < 0.05, f"240–300px 之间渐弱 {g}")

    # 离球边 400px：不动
    await cursor(pg, 84 + 400, 48)
    g = await settle(pg)
    check(abs(g["face"][0]) < 0.05 and abs(g["hl"][0]) < 0.05, f"300px 外眼睛回正 {g}")

    # 展开：不再读，眼睛回正
    await cursor(pg, 48 + 150, 48)
    await settle(pg)
    await pg.evaluate("expand()")
    await pg.wait_for_timeout(700)
    log = await pg.evaluate("__mock.cursorWatchLog")
    g = await pg.evaluate(EYES)
    check(log[-1] == {"on": False, "sleeping": False}, f"展开后停止读全局光标 {log[-2:]}")
    check(abs(g["face"][0]) < 0.05, f"展开后眼睛在胶囊里回正（照原型） {g}")
    await pg.evaluate("collapse()")
    await pg.wait_for_function("document.body.classList.contains('collapsed') && !morphing")
    await pg.wait_for_timeout(200)
    check((await pg.evaluate("__mock.cursorWatchLog"))[-1] == {"on": True, "sleeping": False}, "收起后重新开始读")

    # 拖动中不读
    await pg.evaluate("orb.classList.add('dragging')")
    await pg.wait_for_timeout(100)
    check((await pg.evaluate("__mock.cursorWatchLog"))[-1]["on"] is False, "拖动时停止读全局光标")
    await pg.evaluate("orb.classList.remove('dragging')")
    await pg.wait_for_timeout(100)
    check((await pg.evaluate("__mock.cursorWatchLog"))[-1]["on"] is True, "拖完接着读")

    # 减少动态效果：眼睛不动
    await pg.evaluate("document.documentElement.classList.add('calm')")
    g = await settle(pg)
    check(abs(g["face"][0]) < 0.05, f"减少动态效果时眼睛不跟 {g}")
    await pg.evaluate("document.documentElement.classList.remove('calm')")
    check(not errs, f"没有前端报错 {errs}")


async def test_global_cursor_wakes_sleeping_orb(orb_page):
    """睡着时光标在屏幕上一动就醒（刚睡下 1.2 秒内不算；Rust 刚开始读的第一下不算动）"""
    pg, shot, errs = orb_page
    await pg.evaluate("mood('sleep')")
    await pg.wait_for_timeout(200)
    check((await pg.evaluate("__mock.cursorWatchLog"))[-1] == {"on": True, "sleeping": True}, "睡着时告诉 Rust 慢点读")
    await cursor(pg, 900, 700)
    await pg.wait_for_timeout(100)
    check("s-sleep" in await pg.get_attribute("#orb", "class"), "刚睡下 1.2 秒内指针动了不醒（照原型 sleptAt）")
    await pg.wait_for_timeout(1200)
    await cursor(pg, 905, 700, moved=False)
    await pg.wait_for_timeout(100)
    check("s-sleep" in await pg.get_attribute("#orb", "class"), "Rust 刚开始读时的第一下不算动，不叫醒")
    before = await pg.evaluate("S.lastActive")
    await cursor(pg, 1400, 20)
    await pg.wait_for_timeout(100)
    cls = await pg.get_attribute("#orb", "class")
    check("s-idle" in cls and "s-sleep" not in cls, f"离球很远的地方动一下也醒 ({cls})")
    check(await pg.evaluate("S.lastActive") > before, "全局光标动了算有动静（空闲计时重来）")
    check((await pg.evaluate("__mock.cursorWatchLog"))[-1] == {"on": True, "sleeping": False}, "醒了恢复正常频率")
    check(not errs, f"没有前端报错 {errs}")


SLEEP = """(() => { const o = document.querySelector('#orb'), cs = (s) => getComputedStyle(o.querySelector(s));
    const a = o.querySelector('.arc.l').getBoundingClientRect(), b = o.querySelector('.arc.r').getBoundingClientRect();
    return { eye: cs('.eye').opacity, arcOp: cs('.arc.l').opacity, border: cs('.arc.l').borderTopWidth, radius: cs('.arc.l').borderTopLeftRadius,
             clip: cs('.arc.l').clipPath, scale: cs('.arc.l').scale, path: getComputedStyle(o.querySelector('.arc.l path')).opacity,
             face: cs('.face').opacity, bub: getComputedStyle(o.querySelector('.face'), '::after').animationName, glass: cs('.glass').filter, breath: cs('.breath').animationName,
             l: [a.left, a.top, a.width, a.height], r: [b.left, b.top, b.width, b.height] }; })()"""


async def test_sleep_looks_like_prototype(orb_page):
    """睡眠照原型：闭眼是两道向下弯的弧线（不是短横）、脸变淡、玻璃压暗，球往下沉慢慢呼吸；眼睛不跟指针"""
    pg, shot, errs = orb_page
    await shot("sleep_before")
    await cursor(pg, 48 + 150, 48)
    await pg.wait_for_timeout(300)
    await pg.evaluate("mood('sleep')")
    await pg.wait_for_timeout(900)
    g = await pg.evaluate(SLEEP)
    check(float(g["eye"]) < 0.05, f"睡着时睁着的眼睛收起来 {g['eye']}")
    check(float(g["arcOp"]) == 1 and g["path"] == "0", f"换成闭眼弧线 {g}")
    check(g["border"] == "3px" and g["scale"] == "0.9" and g["radius"] == "50%" and "inset(50%" in g["clip"],
          f"弧线 = 圆环只留下半（向下弯），3px × .9 = 2.7px 粗 {g}")
    # 弧线是宽 9、只露下半的 4.5px：比原来的短横（3px 高）高，左右两只对称
    check(abs(g["l"][2] - 9) < 0.3 and abs(g["l"][1] - g["r"][1]) < 0.01 and abs((g["l"][0] + g["r"][0]) / 2 + 4.5 - 48) < 2.5,
          f"两道弧线一样高、大致左右对称 {g['l']} {g['r']}")
    check(abs(float(g["face"]) - 0.6) < 0.01, f"脸变淡到 .6 {g['face']}")
    check(g["glass"] == "brightness(0.55)", f"玻璃压暗到 .55 {g['glass']}")
    check(g["breath"] == "sleep", f"睡觉的呼吸（下沉 6px） {g['breath']}")
    check(g["bub"] == "sleep-bub", f"两眼之间升起小气泡 {g['bub']}")
    e = await pg.evaluate(EYES)
    check(abs(e["face"][0]) < 0.05, f"睡着时眼睛不跟指针 {e}")
    await shot("sleep_arcs")
    await pg.evaluate("mood('idle')")
    await pg.wait_for_timeout(700)
    g = await pg.evaluate(SLEEP)
    check(float(g["eye"]) > 0.95 and float(g["arcOp"]) < 0.05 and g["glass"] == "none", f"醒来恢复 {g}")
    check(not errs, f"没有前端报错 {errs}")


CARD = """(() => { const c = document.querySelector('#card').getBoundingClientRect(), m = document.querySelector('#msgs'), mm = m.getBoundingClientRect();
    const meta = [...document.querySelectorAll('.m.ai .meta')].at(-1), mr = meta.getBoundingClientRect(), u = [...document.querySelectorAll('.m.user')].at(-1).getBoundingClientRect();
    const radius = parseFloat(getComputedStyle(document.querySelector('#card')).borderBottomLeftRadius);
    return { card: [c.left, c.top, c.right, c.bottom], radius, msgs: [mm.top, mm.bottom], meta: [mr.left, mr.top, mr.bottom], metaHidden: meta.hidden,
             user: [u.top, u.bottom], gap: m.scrollHeight - m.scrollTop - m.clientHeight, over: m.scrollHeight - m.clientHeight }; })()"""


def corner_clear(g):
    # 用量行左下角那个点在卡片圆角里面（离圆角圆心不超过半径）
    r = g["radius"]
    cx, cy = g["card"][0] + r, g["card"][3] - r
    x, y = g["meta"][0], g["meta"][2]
    return y <= cy or ((x - cx) ** 2 + (y - cy) ** 2) ** 0.5 <= r - 2


async def ask_and_finish(pg, q):
    await pg.fill("#ask", q)
    await pg.press("#ask", "Enter")
    await pg.wait_for_function("!S.busy && document.querySelector('.m.ai .meta') && !document.querySelector('.m.ai:last-of-type .meta').hidden", timeout=15000)
    await pg.wait_for_timeout(400)
    return await pg.evaluate(CARD)


async def test_answer_card_bottom_fully_visible(orb_page):
    """回答完成后最后一行（复制 · 用量 · 存为技能）完整在卡片里、不落到圆角外；短回答时一问一答都看得见"""
    pg, shot, errs = orb_page
    await enable_model(pg)
    # 审计假模型的回答（Windows 真机上这一段的用量行一半在卡片外）
    await pg.evaluate("__mock.replyText = '你好！这是审计用的本地假模型。\\n\\n1. 第一项\\n2. 第二项'; __mock.slow = true")
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_timeout(600)
    g = await ask_and_finish(pg, "hello")
    check(not g["metaHidden"] and g["meta"][2] <= g["msgs"][1] - 8 and g["meta"][2] <= g["card"][3] - 12,
          f"用量行完整在卡片里，离底边至少 12px {g}")
    check(corner_clear(g), f"用量行不落在圆角外 {g}")
    check(g["user"][0] >= g["msgs"][0] - 0.5, f"短回答：用户气泡还在视野里 {g}")
    check(g["gap"] <= 1, f"滚到底 {g}")
    await shot("card_answer_short")

    # 长回答：超出卡片，完成后贴底，用量行完整可见
    await pg.evaluate("__mock.replyText = ''; __mock.slow = false")
    g = await ask_and_finish(pg, "再来一个长的")
    check(g["over"] > 0 and g["gap"] <= 1, f"长回答完成后贴底 {g}")
    check(g["meta"][2] <= g["msgs"][1] - 8 and corner_clear(g), f"长回答的用量行也完整可见 {g}")
    await shot("card_answer_long")

    # 用户往上翻了：之后内容再变也不把人拉回去
    await pg.evaluate("document.querySelector('#msgs').scrollTop = 0")
    await pg.wait_for_timeout(100)
    await pg.evaluate("document.querySelector('.m.ai .meta').hidden = true")
    await pg.wait_for_timeout(100)
    await pg.evaluate("document.querySelector('.m.ai .meta').hidden = false")
    await pg.wait_for_timeout(200)
    check(await pg.evaluate("document.querySelector('#msgs').scrollTop") == 0, "用户自己往上翻时不被拉回底部")
    check(not errs, f"没有前端报错 {errs}")


async def test_esc_collapses_without_stopping(orb_page):
    """生成中、等确认时按 Esc 只收起（照原型），任务在后台接着跑；停止只走「停止生成」按钮"""
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("__mock.slow = true")
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_timeout(600)
    await pg.fill("#ask", "hello")
    await pg.press("#ask", "Enter")
    await pg.wait_for_timeout(900)
    check(await pg.evaluate("!!S.busy"), "生成中")
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("document.body.classList.contains('collapsed') && !morphing")
    g = await pg.evaluate("[!!S.busy, __mock.calls.includes('cancel_chat'), __mock.cancelled || null, orb.className]")
    check(g[0] and not g[1] and not g[2], f"生成中按 Esc：收起，任务没停 {g}")
    check("s-think" in g[3] or "s-work" in g[3], f"收起后球上是思考 / 工作表情 {g[3]}")
    await pg.evaluate("__mock.slow = false")
    await pg.wait_for_function("!S.busy", timeout=15000)
    txt = await pg.evaluate("document.querySelector('.m.ai .txt').textContent")
    check("三个要点" in txt and "停止" not in txt, f"任务在后台跑完，回答完整 {txt[:30]!r}")

    # 等确认：Esc 也只收起，确认卡还在、请求没被取消
    await pg.evaluate("async () => { await expand('chat'); }")
    await pg.wait_for_timeout(600)
    await pg.evaluate("__mock.progressProbe = { limit: 10 }")
    await pg.fill("#ask", "等确认")
    await pg.press("#ask", "Enter")
    await pg.wait_for_timeout(300)
    await pg.evaluate("__mock.progressRuns.at(-1).ask()")
    await pg.wait_for_timeout(300)
    await pg.keyboard.press("Escape")
    await pg.wait_for_function("document.body.classList.contains('collapsed') && !morphing")
    g = await pg.evaluate("[!!S.busy, __mock.calls.includes('cancel_chat'), orb.classList.contains('need')]")
    check(g[0] and not g[1] and g[2], f"等确认时按 Esc：收起，任务还在等确认（球上「!」） {g}")

    # 停止按钮照常能停
    await pg.evaluate("async () => { await expand('chat'); }")
    await pg.wait_for_timeout(600)
    await pg.click("#stopBtn")
    await pg.wait_for_timeout(300)
    check(await pg.evaluate("__mock.calls.includes('cancel_chat') && !S.busy"), "「停止生成」照常停止")
    check(not errs, f"没有前端报错 {errs}")


GROW = """async () => { const w = await import('./app/window.js'); const c = document.querySelector('#card'), cr = c.getBoundingClientRect();
    const m = document.querySelector('#msgs').getBoundingClientRect(), u = [...document.querySelectorAll('.m.user')].at(-1), s = document.querySelector('#stopBtn').getBoundingClientRect();
    const hd = document.querySelector('#card header').getBoundingClientRect();
    return { h: c.offsetHeight, need: w.cardNeed(), max: S.cardMax, top: cr.top, bottom: cr.bottom, win: innerHeight, region: __mock.hitRegion, busy: !!S.busy,
             msgsTop: m.top, userTop: u ? u.getBoundingClientRect().top : null, stopShown: !document.querySelector('#stopRow').hidden,
             stopInHeader: s.top >= hd.top - 0.5 && s.bottom <= hd.bottom + 0.5, flip: document.body.classList.contains('flip-y') }; }"""


async def test_card_grows_with_content(orb_page):
    """卡片照原型随内容长高（最矮 160、最高 S.cardMax），窗口按最高留好、透明部分不接鼠标；「停止生成」在卡片头里，不占对话区"""
    pg, shot, errs = orb_page
    await enable_model(pg)
    await pg.evaluate("__mock.pos = {x: 300, y: 700}")
    await pg.evaluate("__mock.replyText = '你好！这是审计用的本地假模型。\\n\\n1. 第一项\\n2. 第二项\\n3. 第三项\\n4. 第四项'; __mock.slow = true")
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_timeout(600)
    g0 = await pg.evaluate(GROW)
    check(g0["flip"] and g0["max"] == 480 and g0["win"] == 584, f"窗口按卡片最高 480 留好 {g0}")
    check(160 <= g0["h"] < 300 and g0["h"] == g0["need"], f"空白页：卡片按欢迎语的高度 {g0}")
    check(g0["region"] == {"top": g0["top"] - 12, "bottom": g0["win"]}, f"卡片上面透明的那一截不接鼠标 {g0}")

    await pg.fill("#ask", "hello"); await pg.press("#ask", "Enter")
    seen = []
    for _ in range(14):
        await pg.wait_for_timeout(250)
        seen.append(await pg.evaluate(GROW))
    busy = [s for s in seen if s["busy"]]
    check(busy and all(s["stopShown"] and s["stopInHeader"] for s in busy), f"生成中「停止生成」在卡片头里 {busy[:1]}")
    check(all(s["userTop"] is not None and s["userTop"] >= s["msgsTop"] - 0.5 for s in busy), f"生成中用户气泡不被顶出卡片 {[(s['userTop'], s['msgsTop']) for s in busy]}")
    hs = [s["h"] for s in seen]
    check(hs == sorted(hs) and hs[-1] > g0["h"] - 60, f"边回答边长高，不回缩 {hs}")
    check(all(s["region"]["top"] <= s["top"] - 12 + 0.5 for s in seen), f"长出来的部分先接鼠标再画 {[(s['region'], s['top']) for s in seen][-3:]}")
    await pg.wait_for_function("!S.busy", timeout=15000); await pg.wait_for_timeout(400)
    g1 = await pg.evaluate(GROW)
    check(g1["h"] == g1["need"] and g1["h"] < 480 and not g1["stopShown"], f"短回答：卡片刚好放下一问一答 {g1}")
    check(g1["userTop"] >= g1["msgsTop"] - 0.5, f"短回答：用户气泡完整可见 {g1}")
    await shot("card_grow_short")

    # 长回答：长到最高 480 后在卡片里滚动
    await pg.evaluate("__mock.replyText = ''; __mock.slow = false")
    await pg.fill("#ask", "长一点"); await pg.press("#ask", "Enter")
    await pg.wait_for_function("!S.busy", timeout=15000); await pg.wait_for_timeout(400)
    await pg.evaluate("__mock.replyText = ''")
    await pg.fill("#ask", "再长一点"); await pg.press("#ask", "Enter")
    await pg.wait_for_function("!S.busy", timeout=15000); await pg.wait_for_timeout(400)
    g2 = await pg.evaluate(GROW)
    check(g2["h"] == 480 and g2["region"] == {"top": g2["top"] - 12, "bottom": g2["win"]}, f"长回答：卡片长到最高 480 为止 {g2}")
    await shot("card_grow_max")

    # 新对话：缩回空白页的高度，接鼠标的那一段跟着缩
    await pg.evaluate("newChat()"); await pg.wait_for_timeout(300)
    g3 = await pg.evaluate(GROW)
    check(g3["h"] == g0["h"] and g3["region"] == g0["region"], f"新对话：卡片缩回去 {g3}")
    # 任务页照原型始终最高
    await pg.click("#tabTask"); await pg.wait_for_timeout(300)
    check((await pg.evaluate(GROW))["h"] == 480, "任务页用最高")
    await pg.click("#tabChat"); await pg.wait_for_timeout(300)
    # 收起：整个小窗口都接鼠标
    await pg.evaluate("collapse()"); await pg.wait_for_timeout(900)
    check(await pg.evaluate("__mock.hitRegion") == {"top": 0, "bottom": 0}, "收起后去掉限制")
    check(not errs, f"没有前端报错 {errs}")
