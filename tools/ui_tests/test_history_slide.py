"""D1：历史在原卡片内进退，不替换对话，也不复制操作按钮。"""

import pytest

from ui_support import check, enable_model


async def _open(pg):
    await enable_model(pg)
    await pg.evaluate("expand('chat')")
    await pg.wait_for_function("S.card && !morphing && !document.querySelector('#card').getAnimations().length")
    await pg.evaluate("""__mock.convs = Array.from({length: 30}, (_, i) => ({
        id: i + 101, title: '历史对话' + i, updated: Date.now() - i * 1000,
        msgs: [{role: 'user', content: '历史问题' + i}]
    }))""")


async def test_history_slide_round_trip(orb_page):
    pg, _, errors = orb_page
    await _open(pg)
    await pg.fill('#ask', '未发送的草稿')
    for entering in (True, False):
        # 同一任务内采样真实 CSS 过渡，避免按墙钟等待后在慢机器上错过中间帧。
        samples = await pg.evaluate("""() => {
            const q = s => document.querySelector(s), button = q('#histBtn'), hist = q('#vHist');
            button.click();
            const panels = [hist, q('#card > header'), q('#vChat')];
            const motion = panels.map((el, i) => el.getAnimations().find(a =>
                a.transitionProperty === (i ? 'opacity' : 'transform')));
            if (!motion.every(Boolean)) return null;
            const frames = [40, 100].map(ms => {
                motion.forEach(a => a.currentTime = ms);
                return [new DOMMatrix(getComputedStyle(hist).transform).m41 / hist.offsetWidth,
                        ...panels.slice(1).map(el => Number(getComputedStyle(el).opacity))];
            });
            return {frames, duration: motion.map(a => a.effect.getTiming().duration),
                focus: document.activeElement === button && button === q('#histBtn'),
                inert: [...panels, q('.ctab')].map(el => el.inert)};
        }""")
        check(samples and samples['duration'] == [220, 150, 150], '历史滑动 220ms，对话标题和正文淡变 150ms')
        early, late = samples['frames']
        low, high = (late, early) if entering else (early, late)
        check(all(0 < a < b < 1 for a, b in zip(low, high)),
              f'历史从右滑入、向右滑出，对话反向显隐：{samples}')
        check(samples['focus'] and samples['inert'] == [not entering, entering, entering, entering],
              '切换立即隔离离场控件，焦点随同一历史按钮往返')
        # 采样只快进了位移和透明度；进退两向都要等各层独立延迟的 visibility，不等子树常驻动画。
        await pg.wait_for_function("""() => ['#vHist', '#card > header', '#vChat', '.ctab'].every(s =>
            !document.querySelector(s).getAnimations().some(a => a instanceof CSSTransition))""", timeout=3000)
        check(await pg.is_visible('#vHist') == entering and await pg.is_hidden('#vChat') == entering
              and await pg.is_hidden('.ctab') == entering, '落定后只显示当前页')
    check(await pg.input_value('#ask') == '未发送的草稿', '原路返回保留草稿')

    await pg.click('#histBtn')
    await pg.click('#moreBtn')
    await pg.locator('#moreDd').wait_for()
    await pg.click('#moreBtn')
    rows = pg.locator('#histList li')
    await rows.first.hover()
    await rows.first.locator('.x').click()
    await pg.wait_for_function("document.querySelectorAll('#histList li').length === 29")
    check(await pg.evaluate('__mock.deletedConvs') == [101] and await pg.is_visible('#vHist'), '删除只作用于目标行')
    await rows.first.locator('.x').press('Enter')
    await pg.wait_for_function("document.querySelectorAll('#histList li').length === 28")
    check(await pg.evaluate("__mock.deletedConvs.join() === '101,102' && !__mock.calls.includes('history_load')")
          and await pg.is_visible('#vHist'), '删除按钮回车只删除该行，不触发载入')
    await rows.last.scroll_into_view_if_needed()
    check(await pg.locator('#histList').evaluate('el => el.scrollTop > 0'), '历史末项可以滚到')
    await rows.last.press('Enter')
    await pg.locator('#vHist').wait_for(state='hidden')
    check(await pg.inner_text('#msgs .m.user') == '历史问题29' and await pg.is_visible('#newBtn'),
          '键盘打开末项后恢复原对话区和操作栏')
    check(await pg.evaluate("document.activeElement.id === 'histBtn' && S.conv.id === 130"),
          '选行回车只载入目标对话，焦点回到历史入口')
    await pg.keyboard.press('Enter')
    await pg.locator('#vHist').wait_for()
    await pg.keyboard.press('Enter')
    await pg.locator('#vHist').wait_for(state='hidden')
    check(await pg.evaluate("document.activeElement.id === 'histBtn' && S.conv.id === 130"),
          '历史入口仍可用回车打开和返回原对话')
    assert not errors


@pytest.mark.parametrize('mode', ['calm', 'reduce'])
async def test_history_quiet_round_trip(orb_page, mode):
    pg, _, errors = orb_page
    await _open(pg)
    if mode == 'calm':
        await pg.evaluate("__mock.cfg.calm = true; __emit('config')")
        await pg.wait_for_function("document.documentElement.classList.contains('calm')")
    else:
        await pg.emulate_media(reduced_motion='reduce')
    for entering in (True, False):
        state = await pg.evaluate("""() => {
            document.querySelector('#histBtn').click();
            return ['#vHist', '#card > header', '#vChat'].map(s => {
                const el = document.querySelector(s);
                return [getComputedStyle(el).visibility, el.getAnimations().length];
            });
        }""")
        on, off = ['visible', 0], ['hidden', 0]
        check(state == ([on, off, off] if entering else [off, on, on]), f'{mode} 切页立即落定，无残留过渡')
    assert not errors
