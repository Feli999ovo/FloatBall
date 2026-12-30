"""语音竞态：只用本页的合成音频和可手动交付的 Promise，不请求麦克风。"""

from ui_support import enable_model


async def setup_voice(pg):
    await enable_model(pg)
    await pg.evaluate("""async () => {
        newChat();
        await expand('chat');
        const { mutable } = await import('./app/state.js');
        const v = window.probe = {
            ...await import('./app/voice.js'), ...await import('./app/voice-finish.js'),
            mutable, streams: [], started: 0, closed: 0,
            gate() {
                const g = {};
                g.wait = new Promise((resolve, reject) => Object.assign(g, {resolve, reject}));
                return g;
            },
            age() { mutable.vc.t0 = performance.now() - 1000; },
        };
        navigator.mediaDevices.getUserMedia = async () => {
            const track = { stops: 0, stop() { this.stops++; } };
            v.streams.push(track);
            if (v.permission) await v.permission.wait;
            return {getTracks: () => [track]};
        };
        window.MediaRecorder = class {
            state = 'inactive';
            start() { v.started++; this.state = 'recording'; }
            async stop() {
                this.state = 'inactive';
                if (v.stop) await v.stop.wait;
                this.ondataavailable({data: new Blob(['synthetic'])});
                this.onstop();
            }
        };
        window.AudioContext = class {
            createAnalyser() { return {getByteTimeDomainData: a => a.fill(128)}; }
            createMediaStreamSource() { return {connect() {}}; }
            async close() { v.closed++; }
        };
        __mock.sttDelay = 0;
    }""")
    await pg.wait_for_function("!morphing && S.open")


async def test_release_before_permission(orb_page):
    await stop_before_permission(orb_page, 'press', 'release')


async def test_escape_before_permission(orb_page):
    await stop_before_permission(orb_page, 'press', 'esc')


async def test_dict_stop_before_permission(orb_page):
    await stop_before_permission(orb_page, 'dict', 'stop')


async def test_stale_permission_error(orb_page):
    await stop_before_permission(orb_page, 'dict', 'stop', denied=True)


async def stop_before_permission(orb_page, mode, action, denied=False):
    pg, _, errs = orb_page
    await setup_voice(pg)
    await pg.evaluate("""mode => {
        probe.permission = probe.gate();
        probe.first = probe.vcStart(mode);
    }""", mode)
    await pg.wait_for_function('probe.streams.length === 1')
    await pg.evaluate('probe.age()')  # 权限等待超过 VC_MIN，不能当成已经录够时长
    if action == 'esc':
        await pg.keyboard.press('Escape')
    elif action == 'stop':
        await pg.evaluate('probe.vcDictStop()')
    else:
        await pg.evaluate('probe.vcRelease()')
    assert await pg.evaluate('probe.mutable.vc === null && !__mock.stt && !__mock.sttBegin')
    assert await pg.evaluate("""async denied => {
        const old = probe.permission;
        probe.permission = null;
        if (!await probe.vcStart('dict')) return false;
        const next = probe.mutable.vc;
        if (denied) old.reject(new Error("请求已失效"));
        else old.resolve();
        await probe.first;
        return probe.mutable.vc === next && !next.stopped && probe.started === 1 &&
            probe.streams[0].stops === (denied ? 0 : 1) && probe.streams[1].stops === 0 && !__mock.sttCancel;
    }""", denied)
    await pg.evaluate("probe.age(); probe.vcDictStop()")
    assert await pg.evaluate('probe.closed === 1 && probe.streams[1].stops === 1 && __mock.stt.length === 1')
    assert not errs


async def test_chat_changed_during_permission(orb_page):
    pg, _, errs = orb_page
    await setup_voice(pg)
    await pg.evaluate("""() => {
        probe.permission = probe.gate();
        probe.first = probe.vcStart('dict');
    }""")
    await pg.wait_for_function('probe.streams.length === 1')
    await pg.evaluate('newChat(); probe.permission.resolve(); probe.first')
    assert await pg.evaluate('!probe.mutable.vc && !probe.started && !__mock.sttBegin && probe.streams[0].stops === 1')
    assert not errs


async def test_cancel_during_recorder_stop(orb_page):
    pg, _, errs = orb_page
    await setup_voice(pg)
    assert await pg.evaluate("probe.vcStart('press')")
    await pg.evaluate("""() => {
        probe.age();
        probe.stop = probe.gate();
        probe.released = probe.vcRelease();
    }""")
    await pg.keyboard.press('Escape')
    assert await pg.evaluate('probe.closed === 1 && probe.streams[0].stops === 1')
    await pg.evaluate('probe.stop.resolve(); probe.released')
    assert await pg.evaluate('!probe.mutable.vc && !__mock.stt && __mock.sttCancel === 1')
    assert not errs


async def test_cancel_during_encoding(orb_page):
    pg, _, errs = orb_page
    await setup_voice(pg)
    assert await pg.evaluate("probe.vcStart('press')")
    await pg.evaluate("""() => {
        window.FileReader = class {
            readAsDataURL() {
                this.result = 'data:audio/webm;base64,YQ==';
                probe.encoded = () => this.onload();
            }
        };
        probe.age();
        probe.released = probe.vcRelease();
    }""")
    await pg.wait_for_function('!!probe.encoded')
    await pg.keyboard.press('Escape')
    await pg.evaluate('probe.encoded(); probe.released')
    assert await pg.evaluate('!probe.mutable.vc && !__mock.stt && __mock.sttCancel === 1')
    assert not errs


async def test_release_box_stays_in_chat(orb_page):
    await switch_chat(orb_page, 'press', 'box')


async def test_release_send_stays_in_chat(orb_page):
    await switch_chat(orb_page, 'press', 'send')


async def test_dict_append_stays_in_chat(orb_page):
    await switch_chat(orb_page, 'dict', 'box')


async def test_dict_enter_stays_in_chat(orb_page):
    await switch_chat(orb_page, 'dict', 'send')


async def switch_chat(orb_page, mode, after):
    pg, _, errs = orb_page
    await setup_voice(pg)
    assert await pg.evaluate("""async ([mode, after]) => {
        S.cfg.voice.after = after;
        S.cfg.voice.engine = mode === 'dict' ? 'system' : 'provider';
        probe.result = probe.gate();
        __mock.sttText = probe.result.wait;
        if (!await probe.vcStart(mode)) return false;
        probe.age();
        probe.finished = mode === 'dict' ? probe.vcDictStop(after === 'send') : probe.vcRelease();
        return true;
    }""", [mode, after])
    await pg.wait_for_function('__mock.stt?.length === 1')
    await pg.evaluate("""async () => {
        newTmpChat();
        ask.value = '新会话草稿';
        probe.placeholder = ask.placeholder;
        probe.result.resolve('旧会话语音');
        await probe.finished;
    }""")
    assert await pg.evaluate("""ask.value === '新会话草稿' && ask.placeholder === probe.placeholder &&
        !S.conv.busy && !S.conv.msgs.length && !__mock.lastMessages && !probe.mutable.vc &&
        !probe.vcMic.classList.contains('vc-busy') && probe.closed === 1 && probe.streams[0].stops === 1""")
    assert not errs
