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


async def test_global_cursor_drives_eyes(orb_page_72):
    """Rust 发来的全局光标（窗口外）让眼睛朝指针偏、高光反向偏（原型 96 像素球上 ±2.5 / ±4px，72 像素球 ×0.75），300px 外不动；展开、拖动时停读"""
    pg, shot, errs = orb_page_72
    await pg.wait_for_timeout(300)
    # 还没设置模型时启动会好奇 4 秒：好奇时照原型的老算法，眼睛朝指针偏 6px（96 球）×0.75 × min(距离 / 160, 1)，球朝指针歪 min(距离 / 30, 8)°
    await pg.mouse.move(48, 48)
    await pg.mouse.move(2, 2)  # 移出不能取消真正的首次配置提醒
    await cursor(pg, 48 + 150, 48)
    g = await settle(pg)
    check("s-curious" in g["cls"] and abs(g["face"][0] - 4.5 * 150 / 160) < 0.05, f"好奇时眼睛偏得更多 {g}")
    lean = await pg.evaluate("getComputedStyle(document.querySelector('#orb .breath')).rotate")
    check(lean.startswith("5deg") or abs(float(lean.replace("deg", "")) - 5) < 0.05, f"好奇时球朝指针歪 150 / 30 = 5° {lean}")
    await enable_model(pg)
    await pg.evaluate("mood('idle')")
    log = await pg.evaluate("__mock.cursorWatchLog || []")
    check(log and log[-1] == {"on": True, "sleeping": False}, f"收起时请 Rust 读全局光标 {log}")

    # 窗口右边 150px（球边外 114px）：满幅，眼睛向右 1.875、高光向左 3
    await cursor(pg, 48 + 150, 48)
    g = await settle(pg)
    check(abs(g["face"][0] - 1.875) < 0.05 and abs(g["face"][1]) < 0.05, f"指针在窗口外右侧：眼睛向右 1.875px {g}")
    check(abs(g["hl"][0] + 3) < 0.05 and abs(g["hl"][1]) < 0.05, f"高光反向偏 3px {g}")
    await shot("eyes_follow_right")

    # 左上方 45°
    await cursor(pg, 48 - 120, 48 - 120)
    g = await settle(pg)
    k = 1.875 / 2 ** 0.5
    check(abs(g["face"][0] + k) < 0.05 and abs(g["face"][1] + k) < 0.05, f"指针在左上：眼睛朝左上 {g}")

    # 离球边 270px：强度一半（原型 (300 − 边距) / 60）
    await cursor(pg, 84 + 270, 48)
    g = await settle(pg)
    check(abs(g["face"][0] - 0.9375) < 0.05 and abs(g["hl"][0] + 1.5) < 0.05, f"240–300px 之间渐弱 {g}")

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


async def upright_eyes(pg):
    # 姿势看双眼各自的 transform；眨眼走独立的 scale，跟随走整张脸的 translate。
    pose = await pg.evaluate("""() => ({
        cls: orb.className, lean: parseFloat(getComputedStyle(orb.querySelector('.breath')).rotate),
        eyes: [...orb.querySelectorAll('.eye')].map(e => {
            const cs = getComputedStyle(e);
            return [cs.transform, +cs.opacity];
        })
    })""")
    assert 's-idle' in pose['cls'] and 's-curious' not in pose['cls'], pose
    assert pose['eyes'] == [['none', 1], ['none', 1]] and pose['lean'] == 0, pose


async def test_hover_keeps_eyes_upright(orb_page):
    """s17：真实进球、停留 300ms、悬停入口弹出，均不触发好奇。"""
    pg, _, errs = orb_page
    await enable_model(pg)
    await to(pg, 'idle')  # 结束测试页未配置启动时的好奇提醒
    await pg.mouse.move(2, 2)
    await pg.mouse.move(60, 60)
    await pg.wait_for_timeout(300)
    await upright_eyes(pg)
    await pg.wait_for_function("hv.shown && document.querySelector('#hvq.on .x-hvb')", timeout=3000)
    await upright_eyes(pg)
    assert not errs, errs


async def test_drag_keeps_eyes_upright_and_resumes_follow(orb_page):
    """s05：真实按下、越过阈值、持续拖动、松手，跟随回中再恢复，不把姿势和位移混为一谈。"""
    pg, _, errs = orb_page
    await enable_model(pg)
    await to(pg, 'idle')
    await pg.evaluate('__mock.pos = {x: 700, y: 400}')
    await pg.mouse.move(60, 60)
    await pg.mouse.down()
    await upright_eyes(pg)
    await pg.mouse.move(68, 60)
    await pg.wait_for_function("orb.classList.contains('dragging') && !__mock.cursorWatch.on")
    await upright_eyes(pg)
    await pg.mouse.move(40, 60, steps=12)  # 扩窗留边期间和还原后都在球内，松手不产生额外进出
    await upright_eyes(pg)
    g = await settle(pg)
    await upright_eyes(pg)
    # 原型 index.html:2685–2695：drag.moved 时 eA = 0；松手后 96px 球内 dx = -30，
    # prox = 30 / 60，眼睛偏 -2.5 × prox，高光反向偏 4 × prox。
    assert 'dragging' in g['cls'] and all(abs(v) < 0.05 for v in g['face']), g
    await pg.mouse.up()
    await pg.wait_for_function("__mock.dragEnded && __mock.cursorWatch.on && innerWidth === 120 && !morphing")
    await upright_eyes(pg)
    await pg.mouse.move(30, 60)
    g = await settle(pg)
    await upright_eyes(pg)
    assert abs(g['face'][0] + 1.25) < 0.05 and abs(g['hl'][0] - 2) < 0.05, g
    assert not errs, errs


async def test_idle_sleep_and_first_real_move(orb_page):
    """时钟桩直接走空闲检查，不真等一分钟；自动睡眠没有右键睡眠的宽限。"""
    pg, _, errs = orb_page
    g = await pg.evaluate("""async () => {
        const { checkIdle } = await import('./app/orb.js');
        const realNow = Date.now, start = realNow();
        let now = start;
        Date.now = () => now;
        try {
            mood('idle');
            const move = (x, moved) => __emit('orb:cursor', { x, y: 700, moved });
            const sleeping = () => orb.classList.contains('s-sleep');
            move(900, true);
            now += 59999;
            move(900, false);
            const remaining = checkIdle(), early = sleeping();
            move(901, true);
            now += 59999;
            checkIdle();
            const reset = !sleeping() && S.lastActive === start + 59999;
            now++;
            checkIdle();
            await Promise.resolve();
            const watch = __mock.cursorWatch;
            move(902, false);
            const asleep = sleeping() && S.lastActive === start + 59999;
            move(903, true);
            return { remaining, early, reset, watch, asleep, woke: !sleeping() && S.lastActive === now };
        } finally {
            Date.now = realNow;
            S.lastActive = realNow();
        }
    }""")
    check(g["remaining"] == 1 and not g["early"] and g["reset"], f"59,999 毫秒不睡，真移动重新计时 {g}")
    check(g["asleep"] and g["watch"] == {"on": True, "sleeping": True, "autoSleep": True},
          f"满 60 秒自动睡，位置同步不重置计时也不唤醒 {g}")
    check(g["woke"], f"自动睡眠后第一下真移动立刻醒 {g}")
    check(not errs, f"没有前端报错 {errs}")


async def test_idle_sleep_does_not_override_work(orb_page):
    pg, _, errs = orb_page
    states = await pg.evaluate("""async () => {
        const { checkIdle } = await import('./app/orb.js');
        mood('idle');
        S.lastActive = Date.now() - 61000;
        const check = () => { checkIdle(); return orb.classList.contains('s-sleep'); };
        S.busy = 'request';
        const busy = check();
        S.busy = null;
        S.tasks.push({ st: 'run' });
        const background = check();
        S.tasks.pop();
        orb.classList.add('sharing');
        const sharing = check();
        orb.classList.remove('sharing');
        mood('listen');
        const listen = check();
        mood('idle');
        return { busy, background, sharing, listen, idle: check() };
    }""")
    check(states == {"busy": False, "background": False, "sharing": False, "listen": False, "idle": True},
          f"忙碌、后台任务、共享、聆听中不自动睡眠 {states}")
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
             clip: cs('.arc.l').clipPath, scale: cs('.arc.l').scale, svg: cs('.arc.l svg').display,
             face: cs('.face').opacity, bub: cs('.bub').animationName, glass: cs('.glass').filter, lens: cs('.body .lens').opacity, breath: cs('.breath').animationName,
             l: [a.left, a.top, a.width, a.height], r: [b.left, b.top, b.width, b.height] }; })()"""


async def test_sleep_looks_like_prototype(orb_page_72):
    """睡眠照原型：闭眼是两道向下弯的弧线（不是短横）、脸变淡、玻璃压暗、折射层降到一半，球往下沉慢慢呼吸；眼睛不跟指针"""
    pg, shot, errs = orb_page_72
    await shot("sleep_before")
    await cursor(pg, 48 + 150, 48)
    await pg.wait_for_timeout(300)
    await pg.evaluate("mood('sleep')")
    await pg.wait_for_timeout(900)
    g = await pg.evaluate(SLEEP)
    check(float(g["eye"]) < 0.05, f"睡着时睁着的眼睛收起来 {g['eye']}")
    check(float(g["arcOp"]) == 1 and g["svg"] == "none", f"换成闭眼弧线 {g}")
    check(g["border"] == "3px" and g["scale"] == "0.9" and g["radius"] == "50%" and "inset(50%" in g["clip"],
          f"弧线 = 圆环只留下半（向下弯），原型 3px × .9 = 2.7px 粗 {g}")
    # 原型 .x-arc 10×10 + 3px 边（content-box）、left 21 / 43、睡觉 top 22（80 单位的脸）→ 72 单位 ×0.9：外径 14.4，左上 (18.9, 19.8) / (38.7, 19.8)；
    # 球在窗口 (12,12)、脸 72 单位 = 72 像素；球的漂浮、睡觉下沉、呼吸缩放都在，留 7px 余量，只比左右
    check(abs(g["l"][2] - 14.4 * 0.99) < 0.6 and abs(g["l"][1] - g["r"][1]) < 0.01 and abs((g["r"][0] - g["l"][0]) - 19.8 * 0.99) < 0.6,
          f"两道弧线一样高，间距照原型 {g['l']} {g['r']}")
    check(abs(float(g["face"]) - 0.6) < 0.01, f"脸变淡到 .6 {g['face']}")
    check(g["glass"] == "brightness(0.55)" and abs(float(g["lens"]) - 0.5) < 0.01, f"玻璃压暗到 .55、折射层 .5 {g}")
    check(g["breath"] == "sleep", f"睡觉的呼吸（下沉 8px × 72/96） {g['breath']}")
    check(g["bub"] == "bub", f"两眼之间升起小气泡 {g['bub']}")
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


async def test_card_grows_with_content(orb_page_72):
    """卡片照原型随内容长高（最矮 160、最高 S.cardMax），窗口按最高留好、透明部分不接鼠标；「停止生成」在卡片头里，不占对话区"""
    pg, shot, errs = orb_page_72
    await enable_model(pg)
    await pg.evaluate("__mock.pos = {x: 300, y: 700}")
    await pg.evaluate("__mock.replyText = '你好！这是审计用的本地假模型。\\n\\n1. 第一项\\n2. 第二项\\n3. 第三项\\n4. 第四项'; __mock.slow = true")
    await pg.evaluate("async () => { newChat(); await expand('chat'); }")
    await pg.wait_for_timeout(600)
    g0 = await pg.evaluate(GROW)
    check(g0["flip"] and g0["max"] == 480 and g0["win"] == 585, f"窗口按卡片最高 480 留好（胶囊照原型 74 高，比小球多 1） {g0}")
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


STATE = """(() => { const o = document.querySelector('#orb'), q = (s) => o.querySelector(s), cs = (s) => getComputedStyle(q(s));
    const op = (s) => +cs(s).opacity, rect = (s) => { const r = q(s).getBoundingClientRect(); return [r.left, r.top, r.width, r.height].map((v) => +v.toFixed(2)); };
    return { eyeL: cs('.eye.l').transform, eyeR: cs('.eye.r').transform, eyeOp: op('.eye.l'), scale: cs('.eye.l').scale, eyeAnim: cs('.eye.l').animationName,
             w: [...o.querySelectorAll('.w')].map((e) => getComputedStyle(e).animationName), wOp: op('.w'),
             orbit: op('.orbit'), pbar: op('.pbar'), fill: getComputedStyle(q('.pbar i')).animationName, arcOp: op('.arc.l'), svg: cs('.arc.l svg').display,
             spark: op('.spark'), sparkAnim: cs('.spark').animationName, breath: cs('.breath').animationName, halo: [cs('.halo').width, cs('.halo').height] }; })()"""


async def to(pg, s, ms=900):
    await pg.evaluate(f"mood('{s}')")
    await pg.wait_for_timeout(ms)
    return await pg.evaluate(STATE)


async def test_states_match_prototype(orb_page):
    """各表情照原型（design-reference 的「状态」一段，80 单位的脸 ×0.9）：好奇歪眼、聆听声波条、思考光点、工作进度胶囊、完成 ^ ^ + 星星、等你慢眨、眨眼"""
    pg, shot, errs = orb_page
    await enable_model(pg)
    g = await to(pg, "idle")
    check(g["eyeOp"] == 1 and g["eyeL"] == "none" and g["arcOp"] == 0 and g["wOp"] == 0 and g["orbit"] == 0 and g["pbar"] == 0, f"待机：只有两只眼睛 {g}")
    check([round(float(v[:-2]), 1) for v in g["halo"]] == [50.5, 39.2], f"待机的暗晕 = 眼睛包围盒外扩（原型 +30 / +24 ×0.75） {g['halo']}")
    # 好奇：rotate(28deg) translate(-2,-3) / rotate(28deg) translate(1,3) scale(1.18)（平移 ×0.9）
    g = await to(pg, "curious")
    c, s_ = 0.882948, 0.469472
    check(g["eyeL"].startswith(f"matrix({c:.6f}, {s_:.6f}, {-s_:.6f}, {c:.6f}") and g["eyeR"].startswith(f"matrix({c * 1.18:.5f}"), f"好奇：两眼歪 28°、右眼 ×1.18 {g['eyeL']} {g['eyeR']}")
    await shot("state_curious")
    g = await to(pg, "listen")
    check(g["eyeOp"] < 0.05 and g["wOp"] == 1 and g["w"] == ["wave"] * 5, f"聆听：眼睛收起，五根声波条 {g}")
    await shot("state_listen")
    g = await to(pg, "think")
    check(g["eyeOp"] < 0.05 and g["orbit"] == 1, f"思考：三颗光点 {g}")
    g = await to(pg, "work", 2200)
    check(g["eyeOp"] < 0.05 and g["pbar"] == 1 and g["fill"] == "pfill", f"工作：两眼合成一颗慢慢灌满的发光胶囊 {g}")
    fill = await pg.evaluate("document.querySelector('#orb .pbar i').getBoundingClientRect().width / document.querySelector('#orb .pbar').getBoundingClientRect().width")
    check(0.4 < fill < 0.75, f"4 秒灌满：2.2 秒时灌了一半左右 {fill:.2f}")
    await shot("state_work")
    g = await to(pg, "done", 300)
    check(g["eyeOp"] < 0.5 and g["svg"] == "block" and g["spark"] > 0.5 and g["sparkAnim"] == "twinkle" and g["breath"] == "squash",
          f"完成：^ ^ 细弧 + 右上角星星，球压扁跳一下 {g}")
    await pg.wait_for_timeout(600)
    await shot("state_done")
    g = await to(pg, "wait")
    check(g["eyeL"] == "matrix(1, 0, 0, 1, 0, -2.7)" and g["eyeAnim"] == "slowblink", f"等你：眼睛上抬、慢眨 {g}")
    # 眨眼：.face.blink → 眼睛 scaleY(.12)（原型 design-reference/index.html:183）
    await to(pg, "idle")
    # 等掉可能正在进行的随机眨眼（120ms），并在同一事件循环里加上 .blink，避免和 orb.js 的随机 blink() 定时清掉撞车
    await pg.wait_for_function(
        "(() => { const f = document.querySelector('#face'); if (f.classList.contains('blink')) return false; f.classList.add('blink'); return true; })()"
    )
    await pg.wait_for_timeout(250)
    g = await pg.evaluate(STATE)
    check(g["scale"] == "1 0.12", f"眨眼：眼睛压成 .12 {g}")
    await pg.evaluate("document.querySelector('#face').classList.remove('blink')")
    check(not errs, f"没有前端报错 {errs}")
