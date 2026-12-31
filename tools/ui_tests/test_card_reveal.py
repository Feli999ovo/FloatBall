"""卡片第一帧的裁切和墨层（s18b）；直接读 CSS 过渡起点，不赌机器能采到第几帧。"""
import pytest


@pytest.mark.parametrize("stage", [False, True], ids=["window", "stage"])
@pytest.mark.parametrize("up", [True, False], ids=["up", "down"])
async def test_card_reveal(orb_page, stage, up):
    pg, _, errors = orb_page
    # mock 就绪、main.js 模块执行前分开挂起两张底图，模拟慢胶囊透镜。
    await pg.add_init_script(f"window.__stageV2 = {str(stage).lower()}; window.__up = {str(up).lower()};" + """
        document.addEventListener('readystatechange', () => {
            __mock.pos = {x: 700, y: __up ? 650 : 60};
            __mock.cfg.glass = 0;  // 原型墨层 0.58，不额外调透明度
            const invoke = __TAURI__.core.invoke;
            __TAURI__.core.invoke = (cmd, args) => {
                if (cmd === 'backdrop') return new Promise(r => window.finishCard = r);
                if (cmd === 'lens_backdrop' && args.w > 728) return new Promise(r => window.finishLens = r);
                return invoke(cmd, args);
            };
        }, {once: true});
    """)
    await pg.reload()
    await pg.wait_for_function("__mock.cfg.position && !morphing && (!__stageV2 || __mock.layout?.frame)")
    result = await pg.evaluate("""async () => {
        const card = document.querySelector('#card'), body = document.body;
        const visible = new Promise(resolve => {
            const observer = new MutationObserver(() => {
                if (!body.matches('.card:not(.collapsed)')) return;
                observer.disconnect();
                resolve();
            });
            observer.observe(body, {attributes: true, attributeFilter: ['class']});
        });
        const opening = expand('chat');
        await visible;
        const transition = name => card.getAnimations().find(a => a.transitionProperty === name && !a.effect.pseudoElement);
        const clip = transition('clip-path'), fade = transition('opacity');
        const cs = getComputedStyle(card), ink = getComputedStyle(card, '::after');
        const result = {
            up: body.classList.contains('flip-y'), start: clip?.effect.getKeyframes()[0].clipPath,
            durations: [fade?.effect.getTiming().duration, clip?.effect.getTiming().duration],
            opacity: fade?.effect.getKeyframes().map(f => Number(f.opacity)),
            pending: [cs.backgroundImage, cs.backgroundColor, ink.backgroundColor],
        };
        // 上方用真实的微型底图，下方模拟取图失败。两者都必须在透镜返回前完成。
        finishCard(__up ? document.createElement('canvas').toDataURL() : null);
        await new Promise(r => setTimeout(r, 0));
        result.glassy = card.classList.contains('glassy');
        result.background = cs.backgroundImage;
        result.ink = ink.backgroundColor;
        finishLens(null);
        await opening;
        return result;
    }""")
    assert result["up"] == up, result
    assert result["durations"] == pytest.approx([180, 380]) and result["opacity"] == [0, 1], result
    edges = result["start"].removeprefix("inset(").split(" round")[0].split()
    assert edges[0 if up else 2] == "70%", result
    assert result["pending"] == ["none", "rgba(0, 0, 0, 0)", "rgba(14, 12, 40, 0.58)"], result
    assert result["glassy"] == up, result
    if up:
        assert result["background"] == "none" and result["ink"] == result["pending"][2], result
    else:
        assert result["background"].startswith("linear-gradient("), result
    assert not errors
