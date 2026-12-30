"""#98 回归：python -m pytest -q -s tools/ui_tests/test_more_menu.py"""

from ui_support import check, enable_model


# 菜单可以越过卡片，但不能挪动窗口、胶囊、卡片或按钮，也不能滚走对话。
_LAYOUT = """() => ({
    boxes: ['#bar', '#card', '#moreBtn'].map(s => document.querySelector(s).getBoundingClientRect().toJSON()),
    pos: __mock.pos, size: __mock.size, viewport: [innerWidth, innerHeight],
    scroll: document.querySelector('#msgs').scrollTop
})"""
_CENTER_HIT = """el => {
    const r = el.getBoundingClientRect();
    return el.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2));
}"""


async def _open_chat(pg):
    await enable_model(pg)
    await pg.evaluate("expand('chat')")
    # 形变结束后胶囊宽度可能还在过渡；只等元素自身，不等子元素的循环动画。
    await pg.wait_for_function("""S.card && !morphing &&
        !document.querySelector('#card').getAnimations().length &&
        !document.querySelector('#bar').getAnimations().length""")


async def _check_menu(pg, case, direction, *, busy=False):
    button, menu = pg.locator('#moreBtn'), pg.locator('#moreDd')
    # 等消息渲染、ResizeObserver 和贴底滚动完成后再记基线。
    await pg.evaluate('() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))')
    before = await pg.evaluate(_LAYOUT)
    b = before['boxes'][-1]
    width, height = before['viewport']
    await button.click()
    await menu.wait_for()
    await menu.evaluate('el => Promise.all(el.getAnimations().map(a => a.finished))')
    check(await button.get_attribute('aria-expanded') == 'true' and await pg.evaluate(_LAYOUT) == before,
          f'{case}：展开菜单不改变原位置和尺寸')
    m, full, origin, overflow = await menu.evaluate("""el => {
        const css = getComputedStyle(el);
        return [el.getBoundingClientRect().toJSON(), el.scrollHeight,
                css.transformOrigin.split(' ').map(parseFloat), css.overflowY];
    }""")
    above, below = b['top'] - 14, height - b['bottom'] - 14  # 间距 6 + 视口边距 8
    up = m['bottom'] <= b['top']
    gap = b['top'] - m['bottom'] if up else m['top'] - b['bottom']
    check(abs(gap - 6) < 0.5 and await button.evaluate(_CENTER_HIT),
          f'{case}：不与更多按钮相交，间距 6，中心命中按钮；按钮 {b} 菜单 {m}')
    check(m['left'] >= 8 and m['right'] <= width - 8 and m['top'] >= 8 and m['bottom'] <= height - 8
          and abs(m['right'] - b['right']) < 0.5 and origin == [m['width'], m['height'] if up else 0],
          f'{case}：右对齐，视口内留边，缩放原点靠按钮 {origin}')
    if direction == 'scroll':
        check(max(above, below) < full and m['height'] < full and overflow in ('auto', 'scroll'),
              f'{case}：两侧都不足时只在菜单内滚动')
    else:
        fits = below >= full if direction == 'down' else below < full <= above
        check(fits and up == (direction == 'up') and m['height'] == full,
              f'{case}：按视口完整展开 {direction}，上方 {above} 下方 {below} 菜单 {full}')

    items = menu.locator('button[data-cm]')
    actions = ['pin', 'tmp', 'ho', 'skill']
    check(await items.evaluate_all('els => els.map(e => e.dataset.cm)') == actions, f'{case}：四项齐全')
    for i, action in enumerate(actions):
        item = items.nth(i)
        await item.scroll_into_view_if_needed()
        check(await item.evaluate(_CENTER_HIT) and await item.is_disabled() == (busy and action == 'tmp'),
              f'{case}：{action} 中心可触达，仅回答中的临时开关禁用')
    if direction == 'scroll':
        check(await menu.evaluate('el => el.scrollTop > 0'), f'{case}：实际滚动后可达末项')
    check(await pg.evaluate(_LAYOUT) == before and await button.evaluate(_CENTER_HIT),
          f'{case}：访问末项后按钮位置与命中不变')
    await button.click(timeout=3000)
    await menu.wait_for(state='hidden')
    check(await button.get_attribute('aria-expanded') == 'false' and await pg.evaluate(_LAYOUT) == before,
          f'{case}：再点同一按钮收起，原布局不变')

    # 真实点开各入口；只取消，不提交临时转换、打开终端或保存技能。
    if direction == 'scroll':
        await button.click()
        await menu.locator('[data-cm=skill]').click()
        check(await pg.is_visible('#vSkill'), '菜单内部滚动后可实际点击末项打开技能草稿')
    elif not busy:
        for action, cancel in zip(actions, ['#pinMark', '#tmpNo', '#hoCancel', '#skillCancel']):
            await button.click()
            await menu.locator(f'[data-cm={action}]').click()
            await menu.wait_for(state='hidden')
            await pg.locator(cancel).click()
            check(await pg.is_visible('#vChat') and await button.is_visible(), f'{case}：{action} 可点击并返回对话')


async def test_more_short_chat(orb_page):
    pg, _, errors = orb_page
    await _open_chat(pg)
    # 用现有 mock 暂停回复，稳定重现 test_temporary 第二次点击被「钉住」截住的时机。
    await pg.evaluate('__mock.chatProbe = []; __mock.historyAppendDelay = 1200')
    await pg.fill('#ask', '迟到写历史竞争测试')
    await pg.press('#ask', 'Enter')
    await pg.wait_for_function("S.busy && __mock.finishChatProbe && __mock.calls.includes('history_append')")
    await _check_menu(pg, '短卡回答中', 'down', busy=True)
    await pg.evaluate('__mock.finishChatProbe()')
    await pg.wait_for_function("!S.busy && document.querySelector('#msgs .m.ai .skill-add')")
    check(await pg.locator('#card').evaluate('el => el.offsetHeight < S.cardMax'), '短对话未撑满卡片')
    await _check_menu(pg, '短对话', 'down')
    assert not errors


async def test_more_long_chat(orb_page):
    pg, _, errors = orb_page
    await pg.evaluate('__mock.pos.y = __mock.size.h')  # 从屏幕上部展开，缩短视口时标题栏仍在原位
    await _open_chat(pg)
    await pg.evaluate(r"__mock.replyText = '逐项说明。\n\n'.repeat(30)")
    await pg.fill('#ask', '请逐项说明')
    await pg.press('#ask', 'Enter')
    await pg.wait_for_function("!S.busy && document.querySelector('#msgs .m.ai .skill-add')")
    check(await pg.locator('#msgs').evaluate('el => el.scrollHeight > el.clientHeight && el.closest("#card").offsetHeight === S.cardMax'),
          '长回答撑到卡片上限，消息区可滚动')
    await _check_menu(pg, '长对话', 'down')
    # 仅限制浏览器视口；不改按钮、卡片或菜单样式。
    bottom = await pg.locator('#moreBtn').evaluate('el => el.getBoundingClientRect().bottom')
    full = await pg.locator('#moreDd').evaluate('el => el.scrollHeight')
    await pg.set_viewport_size({'width': pg.viewport_size['width'], 'height': int(bottom + full / 2)})
    await _check_menu(pg, '长对话受限视口', 'scroll')
    assert not errors


async def test_more_last_history_card(orb_page_72):
    pg, _, errors = orb_page_72
    await _open_chat(pg)
    # 最后一条是只有提问的历史会话，真实打开后卡片变矮，下方空间不够。
    await pg.evaluate("""__mock.convs = Array.from({length: 30}, (_, i) => ({
        id: i + 101, title: '历史对话' + i, updated: Date.now() - 1000 * i,
        msgs: [{role: 'user', content: '历史问题' + i}]
    }))""")
    await pg.click('#histBtn')
    last = pg.locator('#histList li').last
    await last.wait_for()
    check(await last.evaluate('el => el.getBoundingClientRect().top >= el.parentElement.getBoundingClientRect().bottom'),
          '历史列表末项最初在可见区外')
    await last.scroll_into_view_if_needed()
    check(await pg.locator('#histList').evaluate('el => el.scrollTop > 0'), '滚动历史列表到最后一项')
    await last.click()
    await pg.locator('#vChat .m.user').wait_for()
    check(await pg.evaluate("S.conv.id === __mock.convs.at(-1).id") and await pg.inner_text('#msgs .m.user') == '历史问题29',
          '确实打开末项对应的对话卡片')
    await _check_menu(pg, '历史末项', 'up')
    assert not errors


async def test_more_last_history_card_default_96(orb_page):
    pg, _, errors = orb_page
    await _open_chat(pg)
    await pg.evaluate("""__mock.convs = Array.from({length: 30}, (_, i) => ({
        id: i + 101, title: '历史对话' + i, updated: Date.now() - 1000 * i,
        msgs: [{role: 'user', content: '历史问题' + i}]
    }))""")
    await pg.click('#histBtn')
    last = pg.locator('#histList li').last
    await last.wait_for()
    await last.scroll_into_view_if_needed()
    await last.click()
    await pg.locator('#vChat .m.user').wait_for()
    check(await pg.evaluate("S.conv.id === __mock.convs.at(-1).id") and await pg.inner_text('#msgs .m.user') == '历史问题29',
          '默认 96px 确实打开末项对应的对话卡片')
    await _check_menu(pg, '默认96历史末项', 'down')
    assert not errors
