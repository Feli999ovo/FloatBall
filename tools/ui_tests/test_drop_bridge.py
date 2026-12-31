async def test_drop_bridge_recovers_after_refused_move(orb_page_72):
    """s10：首次改尺寸前托住原位球，始终保留整窗命中；挪窗失败后仍能再次拖入。"""
    pg, _, errs = orb_page_72
    origin = await pg.evaluate("""() => {
        const win = __TAURI__.window.getCurrentWindow();
        __mock.bridgeLog = []; __mock.hitRegionLog = [];
        window.probes = []; window.rejections = [];
        addEventListener('unhandledrejection', e => rejections.push(String(e.reason)));
        let refuse = true;
        for (const key of ['setSize', 'setPosition']) {
            const original = win[key];
            win[key] = async arg => {
                if (arg.width === 220 || (key === 'setPosition' && innerWidth === 220)) {
                    probes.push([key, !!__mock.bridge, __mock.hitRegion]);
                }
                if (key === 'setPosition' && refuse) {
                    refuse = false;
                    throw new Error('refuse-first-feed-move');
                }
                return original.call(win, arg);
            };
        }
        return __mock.pos;
    }""")
    full = {'top': 0, 'bottom': 0}
    anchor = [origin['x'] + 12, origin['y'] + 12, 72]
    for attempt in (1, 2):
        await pg.evaluate("__emit('filedrop', {type:'enter', position:{x:36, y:156}})")
        await pg.wait_for_function('n => __mock.bridgeLog.length === n && !morphing', arg=attempt)
        state = await pg.evaluate("""() => ({log: __mock.bridgeLog, held: __mock.bridge, probes,
            regions: __mock.hitRegionLog, pos: __mock.pos, size: [innerWidth, innerHeight],
            feeding: document.body.classList.contains('feeding'), logs: __mock.logs || []})""")
        assert state['log'] == [anchor] * attempt and not state['held'], state
        assert state['probes'] == [['setSize', True, full], ['setPosition', True, full]] * attempt, state
        assert state['regions'] and all(r == full for r in state['regions']), state
        if attempt == 1:
            assert any('refuse-first-feed-move' in s for s in state['logs']), state
            assert state['pos'] == origin and state['size'] == [96, 96] and not state['feeding'], state
        else:
            assert state['pos'] == {k: v - 62 for k, v in origin.items()}, state
            assert state['size'] == [220, 220] and state['feeding'], state
        await pg.evaluate("__emit('filedrop', {type:'leave'})")
        await pg.wait_for_function("!orb.classList.contains('s-feed') && !morphing && innerWidth === 96")
        assert await pg.evaluate('__mock.pos') == origin
        assert not await pg.evaluate("document.querySelector('#app').style.padding || __mock.bridge")
    assert not await pg.evaluate('rejections')
    assert not errs, errs
