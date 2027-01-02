"""收藏回答回归：python -m pytest -q -s tools/ui_tests/test_favorites.py"""

from ui_support import check, enable_model


async def _open_chat(pg):
    await enable_model(pg)
    await pg.evaluate("expand('chat')")
    await pg.wait_for_function("""S.card && !morphing &&
        !document.querySelector('#card').getAnimations().length &&
        !document.querySelector('#bar').getAnimations().length""")


async def _send(pg, text, ai_count):
    await pg.fill('#ask', text)
    await pg.press('#ask', 'Enter')
    await pg.wait_for_function(
        f"!S.busy && document.querySelectorAll('#msgs .m.ai').length >= {ai_count} && "
        f"document.querySelectorAll('#msgs .m.ai .fvr').length >= {ai_count}",
        timeout=10000,
    )


async def _favorite_list(pg):
    return await pg.evaluate("async () => await __TAURI__.core.invoke('favorite_list')")


async def _each_answer_single_copy(pg):
    return await pg.evaluate("""() => [...document.querySelectorAll('#msgs .m.ai')].every(b =>
        [...b.querySelectorAll('button')].filter(x => x.textContent.trim() === '复制').length === 1)""")


async def _rows_below_meta(pg):
    return await pg.evaluate("""() => [...document.querySelectorAll('#msgs .m.ai')].every(b => {
        const meta = b.querySelector('.meta'), row = b.querySelector('.fvr');
        if (!meta || !row) return false;
        const m = meta.getBoundingClientRect(), r = row.getBoundingClientRect();
        return r.top >= m.bottom - 0.5 && r.top - m.bottom <= 8 && Math.abs((m.left - r.left) - 6) <= 1;
    })""")


async def test_favorite_snapshot_switching_and_model_context(orb_page):
    pg, shot, errors = orb_page
    await _open_chat(pg)
    await pg.evaluate("window.__clip = null; navigator.clipboard.writeText = async t => { window.__clip = t; }")

    await pg.evaluate("__mock.replyText = '相同的回答'")
    await _send(pg, '问题一', 1)
    check(await _each_answer_single_copy(pg), '完成回答恰有一个复制按钮')
    check(await _rows_below_meta(pg), '完成回答操作行在 meta 之后且不重叠、保留左对齐')
    rows = pg.locator('#msgs .m.ai .fvr')
    star = rows.last.locator('.fvs')
    check(await rows.last.is_visible() and await star.get_attribute('aria-pressed') == 'false', '回答下出现收藏行，初始未收藏')
    check(await star.locator('svg').count() == 1 and await star.locator('svg').get_attribute('stroke') == 'currentColor',
          '收藏按钮使用 currentColor 单线 SVG')
    check('★' not in await rows.last.inner_text() and '☆' not in await rows.last.inner_text(), '收藏按钮不使用星形字符')
    await star.click()
    await pg.wait_for_function("document.querySelectorAll('#msgs .m.ai .fvr .fvs')[0]?.getAttribute('aria-pressed') === 'true'")
    favs = await _favorite_list(pg)
    check(len(favs) == 1 and favs[0]['content'] == '相同的回答' and favs[0]['conv_title'] == '问题一',
          f'收藏快照保存回答与来源标题 {favs}')
    check(favs[0]['conv_exists'] and favs[0]['msg_exists'] and isinstance(favs[0]['msg_id'], int),
          '收藏按已保存的消息 id 定位，返回存在状态')
    conv_id = await pg.evaluate("S.conv.id")
    check(favs[0]['conv_id'] == conv_id, '收藏的会话 id 与当前对话一致')
    await rows.last.locator('[data-f=copy]').click()
    check(await pg.evaluate("window.__clip") == '相同的回答' and await pg.inner_text('#toast') == '已复制',
          '回答下方复制按钮复制正文')

    # 第二轮同样正文：不同消息 id 的收藏互不串联；发送给模型的上下文只有 role/content
    await pg.evaluate("__mock.replyText = '相同的回答'")
    await _send(pg, '问题二', 2)
    check(await _each_answer_single_copy(pg), '多条回答每条恰有一个复制按钮')
    check(await _rows_below_meta(pg), '多条回答的操作行均在 meta 之后且不重叠')
    rows = pg.locator('#msgs .m.ai .fvr')
    check(await rows.count() == 2, '第二轮回答也有收藏行')
    second = rows.nth(1).locator('.fvs')
    check(await second.get_attribute('aria-pressed') == 'false', '同文不同回答不共用收藏状态')
    model_msgs = await pg.evaluate("__mock.lastMessages")
    check(len(model_msgs) >= 3 and model_msgs[-1]['content'] == '问题二', f'追问请求带上上下文 {model_msgs}')
    check(all(set(m.keys()) == {'role', 'content'} for m in model_msgs),
          f'模型上下文只含 role/content，不携带 msg_id 或收藏元数据 {model_msgs}')
    await second.click()
    await pg.wait_for_function("document.querySelectorAll('#msgs .m.ai .fvr .fvs')[1]?.getAttribute('aria-pressed') === 'true'")
    favs = await _favorite_list(pg)
    check(len(favs) == 2 and len({f['msg_id'] for f in favs}) == 2, '同一会话内同文回答按 msg_id 分别收藏')
    await second.click()
    await pg.wait_for_function("document.querySelectorAll('#msgs .m.ai .fvr .fvs')[1]?.getAttribute('aria-pressed') === 'false'")
    check(len(await _favorite_list(pg)) == 1, '取消收藏只删对应消息')

    # 历史面板：全部/收藏 tablist 键盘切换、收藏列表、只读卡与复制
    await pg.click('#histBtn')
    await pg.wait_for_selector('#favSeg [data-fv=all]')
    check(await pg.locator('#favSeg [role=tablist]').count() == 1, '历史面板有全部/收藏 tablist')
    await pg.locator('#favSeg [data-fv=all]').focus()
    await pg.keyboard.press('ArrowRight')
    await pg.wait_for_function("document.querySelector('#favSeg [data-fv=fav]')?.getAttribute('aria-selected') === 'true'")
    check(await pg.locator('#histList .fvh').count() == 1, '收藏筛选只列出收藏快照')
    check('相同的回答' in await pg.locator('#histList .fvh .t').inner_text()
          and '问题一' in await pg.locator('#histList .fvh small').inner_text(), '收藏列表显示回答预览和来源')
    await pg.keyboard.press('ArrowLeft')
    await pg.wait_for_function("document.querySelector('#favSeg [data-fv=all]')?.getAttribute('aria-selected') === 'true'")
    check(await pg.locator('#histList li:not(.fvh)').count() == 1, '方向键切回全部历史')

    await pg.locator('#favSeg [data-fv=fav]').click()
    await pg.wait_for_function("document.querySelector('#favSeg [data-fv=fav]')?.getAttribute('aria-selected') === 'true'")
    await pg.locator('#histList .fvh').click()
    await pg.wait_for_selector('#favRo:not([hidden])')
    check('当前对话' in await pg.inner_text('#favRoSrc') and await pg.inner_text('#favRoTxt') == '相同的回答',
          '当前对话收藏打开只读卡并标明当前对话')
    check(await pg.is_hidden('#histList') and await pg.is_hidden('#favSeg'), '只读卡显示时隐藏筛选和列表')
    await pg.click('#favRoCopy')
    check(await pg.evaluate("window.__clip") == '相同的回答', '只读卡复制收藏正文')
    await pg.click('#favRoBack')
    await pg.wait_for_selector('#favRo', state='hidden')
    check(await pg.is_visible('#favSeg') and await pg.is_visible('#histList'), '返回后恢复收藏列表和筛选')

    # 切到新对话后点收藏，打开原会话并高亮对应回答（清掉内存映射，走真实 history_load）
    await pg.click('#newBtn')
    await pg.wait_for_function("!S.busy && document.querySelectorAll('#msgs .m').length === 0")
    await pg.evaluate("async id => { const m = await import('./app/conversation.js'); m.liveById.delete(id); }", conv_id)
    await pg.click('#histBtn')
    await pg.wait_for_selector('#favSeg [data-fv=fav]')
    await pg.locator('#favSeg [data-fv=fav]').click()
    await pg.wait_for_function("document.querySelector('#favSeg [data-fv=fav]')?.getAttribute('aria-selected') === 'true'")
    await pg.locator('#histList .fvh').click()
    await pg.wait_for_function("document.querySelector('#msgs .m.ai')?.classList.contains('fvflash')")
    check(await pg.evaluate("S.conv.id") == conv_id and await pg.is_hidden('#favRo'),
          '打开收藏切回原会话并高亮回答')
    check(await _each_answer_single_copy(pg), '切回历史回答仍恰有一个复制按钮')
    check(await _rows_below_meta(pg), '切回历史回答的操作行在 meta 之后且不重叠')
    await shot('favorites_chat')
    assert not errors


async def test_stopped_answer_keeps_single_copy(orb_page):
    pg, shot, errors = orb_page
    await _open_chat(pg)
    await pg.evaluate("__mock.slow = true")
    await pg.fill('#ask', '停止回答测试')
    await pg.press('#ask', 'Enter')
    await pg.wait_for_function("""() => {
        const row = document.querySelector('#stopRow');
        const txt = document.querySelector('#msgs .m.ai .txt');
        return row && !row.hidden && txt && txt.textContent.length > 0;
    }""", timeout=8000)
    await pg.click('#stopBtn')
    await pg.wait_for_function("document.querySelector('#stopRow').hidden", timeout=5000)
    await pg.evaluate("__mock.slow = false")
    last = pg.locator('#msgs .m.ai').last
    body = (await last.locator('.txt').inner_text()).strip()
    check(body != '' and '已停止' in await last.inner_text(), f'停止且有正文的回答保留正文与停止标记 {body!r}')
    check(await last.locator('button').filter(has_text='复制').count() == 1
          and await last.locator('.fvr [data-f=copy]').count() == 1,
          '停止且有正文的回答只保留一个收藏行复制按钮')
    check(await _rows_below_meta(pg), '停止回答的操作行在 meta 之后且不重叠、保留左对齐')
    assert not errors


async def test_favorite_survives_delete_and_clears_with_history(orb_page):
    pg, shot, errors = orb_page
    await _open_chat(pg)
    await pg.evaluate("__mock.replyText = '普通删除后保留的回答'")
    # 普通提问避开 mock 桩的「删除」关键词分支；历史删除由下方历史列表按钮真实触发。
    await _send(pg, '普通记录测试', 1)
    conv_id = await pg.evaluate("S.conv.id")
    row = pg.locator('#msgs .m.ai .fvr').last
    await row.locator('.fvs').click()
    await pg.wait_for_function("document.querySelector('#msgs .m.ai .fvr .fvs')?.getAttribute('aria-pressed') === 'true'")
    favs = await _favorite_list(pg)
    check(len(favs) == 1 and favs[0]['conv_id'] == conv_id, '准备收藏快照')
    msg_id = favs[0]['msg_id']

    await pg.click('#histBtn')
    await pg.wait_for_selector('#histList li:not(.fvh)')
    await pg.locator('#histList li:not(.fvh) .x').click()
    await pg.wait_for_function("document.querySelector('#histList')?.children.length === 0")
    favs = await _favorite_list(pg)
    check(len(favs) == 1 and favs[0]['msg_id'] == msg_id and not favs[0]['conv_exists'] and not favs[0]['msg_exists'],
          f'普通删除只删历史，收藏快照保留并标记原对话不存在 {favs}')
    await pg.locator('#favSeg [data-fv=fav]').click()
    await pg.wait_for_function("document.querySelector('#favSeg [data-fv=fav]')?.getAttribute('aria-selected') === 'true'")
    check(await pg.locator('#histList .fvh').count() == 1, '普通删除后收藏仍出现在收藏列表')
    await pg.locator('#histList .fvh').click()
    await pg.wait_for_selector('#favRo:not([hidden])')
    check('原对话已不在历史记录里' in await pg.inner_text('#favRoSrc')
          and await pg.inner_text('#favRoTxt') == '普通删除后保留的回答',
          '原对话已删时收藏回退为只读快照，不重建历史')
    check(await pg.evaluate("S.conv.id") is None, '回退只读卡不会切回已删除会话')
    await pg.click('#favRoBack')
    await pg.wait_for_selector('#favRo', state='hidden')
    await shot('favorites_readonly_fallback')

    # 新对话后再全部清空：第一次点击说明含收藏，第二次清空历史和收藏
    await pg.click('#newBtn')
    await pg.evaluate("__mock.replyText = '清空测试回答'")
    await _send(pg, '清空测试问题', 1)
    await pg.click('#histBtn')
    await pg.wait_for_selector('#clearHist:not([hidden])')
    await pg.click('#clearHist')
    check('含收藏' in await pg.inner_text('#clearHist'), '全部删除确认文案说明包含收藏')
    await pg.click('#clearHist')
    await pg.wait_for_function("document.querySelector('#histList')?.children.length === 0")
    check(await pg.evaluate("async () => (await __TAURI__.core.invoke('favorite_list')).length") == 0
          and await pg.evaluate("async () => (await __TAURI__.core.invoke('history_list')).length") == 0,
          '确认全部清空后历史和收藏一起清空')
    await pg.locator('#favSeg [data-fv=fav]').click()
    await pg.wait_for_function("document.querySelector('#favSeg [data-fv=fav]')?.getAttribute('aria-selected') === 'true'")
    check('还没有收藏' in await pg.inner_text('#histEmpty'), '清空后收藏视图显示空状态')
    assert not errors


async def test_temporary_conversion_removes_favorites_atomically(orb_page):
    pg, shot, errors = orb_page
    await _open_chat(pg)
    await pg.evaluate("__mock.replyText = '转临时前收藏的回答'")
    await _send(pg, '转临时收藏测试', 1)
    await pg.locator('#msgs .m.ai .fvr .fvs').click()
    await pg.wait_for_function("document.querySelector('#msgs .m.ai .fvr .fvs')?.getAttribute('aria-pressed') === 'true'")
    check(len(await _favorite_list(pg)) == 1, '普通会话先收藏回答')

    # 删除失败：收藏、历史和普通状态都保留
    await pg.evaluate("__mock.historyDeleteFail = '删除历史失败（模拟）'")
    await pg.click('#moreBtn')
    await pg.click('#moreDd [data-cm=tmp]')
    await pg.wait_for_selector('#tmpQ:not([hidden])')
    check('收藏' in await pg.inner_text('#tmpQT'), '转临时确认文案说明会删除该对话收藏')
    await pg.click('#tmpOk')
    await pg.wait_for_selector('#tmpQ', state='hidden')
    check(await pg.is_hidden('#tmpBanner') and await pg.evaluate("!S.conv.tmp"), '转临时删除失败时保持普通状态')
    check('删除历史失败' in await pg.inner_text('#toast'), '转临时删除失败明确提示')
    check(len(await _favorite_list(pg)) == 1, '转临时失败时收藏不被提前删除')

    await pg.evaluate("delete __mock.historyDeleteFail")
    await pg.click('#moreBtn')
    await pg.click('#moreDd [data-cm=tmp]')
    await pg.wait_for_selector('#tmpQ:not([hidden])')
    await pg.click('#tmpOk')
    await pg.wait_for_selector('#tmpBanner:not([hidden])', timeout=5000)
    check(await pg.evaluate("S.conv.tmp") and await pg.evaluate("S.conv.id") is None, '确认转临时后进入临时状态')
    check(len(await _favorite_list(pg)) == 0, '转临时成功时同事务清掉该会话收藏')
    check(await pg.locator('#msgs .m.ai .fvr .fvs').get_attribute('aria-disabled') == 'true'
          and await pg.locator('#msgs .m.ai .fvr .fvs').get_attribute('title') == '临时对话不能收藏',
          '临时对话中收藏按钮禁用并说明原因')
    check(await pg.evaluate("__mock.calls.filter(x => x === 'history_delete').length") >= 2,
          '转临时真实经过 history_delete 命令（不伪造调用日志）')
    await shot('favorites_temporary_disabled')
    assert not errors
