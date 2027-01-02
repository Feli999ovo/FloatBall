"""s29 回归：短卡片「⋯」菜单照原型 .x-glassy 与卡片同一种玻璃；无底图 / 舞台无底图退回不透明底。"""

from ui_support import check, enable_model

_STYLE = """() => {
  const el = document.querySelector('#moreDd'), s = getComputedStyle(el), card = document.querySelector('#card');
  return {
    glassy: card.classList.contains('glassy'),
    bg: s.backgroundColor,
    img: s.backgroundImage,
    blur: s.backdropFilter || s.webkitBackdropFilter || '',
    shadow: s.boxShadow,
    color: s.color,
    items: [...el.querySelectorAll('button[data-cm]')].map(b => [b.dataset.cm, b.querySelector('span').textContent]),
  };
}"""
_ITEMS = [['pin', '钉住'], ['tmp', '临时对话'], ['ho', '交给终端'], ['skill', '存为技能']]
_BACKDROP = """() => {
  const c = document.createElement('canvas'); c.width = 40; c.height = 30;
  const g = c.getContext('2d');
  const gr = g.createLinearGradient(0, 0, 40, 30);
  gr.addColorStop(0, '#f3a26b'); gr.addColorStop(1, '#7c3a6e');
  g.fillStyle = gr; g.fillRect(0, 0, 40, 30);
  __mock.backdrop = c.toDataURL('image/jpeg');
}"""
# Chromium 的 computedStyle 会把 rgba alpha 量化（如 0.348 → 0.35）：
# 在同一页面用独立参考元素写入原型常量的 rgba()，再取 getComputedStyle 序列化后的值做等式核对。
_COLOR_REF = """(css) => {
  const el = document.createElement('div');
  el.style.cssText = 'position:fixed;left:-10px;top:-10px;width:1px;height:1px;pointer-events:none;visibility:hidden';
  el.style.backgroundColor = css;
  document.body.appendChild(el);
  const got = getComputedStyle(el).backgroundColor;
  el.remove();
  return got;
}"""


def _edge_and_shadow(shadow):
    return (
        'inset' in shadow
        and '0px 0px 0px 1px' in shadow
        and 'rgba(255, 255, 255, 0.25)' in shadow
        and 'rgba(0, 0, 0, 0.42)' in shadow
        and '44px' in shadow
    )


def _blurred(blur):
    return 'blur(24px)' in blur and ('saturate(1.65)' in blur or 'saturate(165%)' in blur)


def _opaque_fallback(f):
    return (
        not f['glassy']
        and 'linear-gradient' in f['img']
        and 'rgba' not in f['img']
        and 'rgb(' in f['img']
        and (not f['blur'] or f['blur'] == 'none')
        and _edge_and_shadow(f['shadow'])
        and f['color'] == 'rgb(255, 255, 255)'
        and f['items'] == _ITEMS
    )


async def _open_menu(pg):
    await pg.click('#moreBtn')
    await pg.wait_for_function("document.querySelector('#moreDd').classList.contains('on')")
    await pg.locator('#moreDd').evaluate('el => Promise.all(el.getAnimations().map(a => a.finished))')


async def _close_menu(pg):
    await pg.click('#moreBtn')
    await pg.wait_for_function("!document.querySelector('#moreDd').classList.contains('on')")


async def _expand(pg, glassy):
    await pg.evaluate("expand('chat')")
    await pg.wait_for_function(
        "S.card && !morphing && document.querySelector('#card').classList.contains('glassy') === "
        + ('true' if glassy else 'false')
    )


async def _expected_bg(pg, css):
    return await pg.evaluate(_COLOR_REF, css)


async def test_more_menu_glass_window(orb_page):
    pg, _, errors = orb_page
    await pg.evaluate("__mock.cfg.glass = 0; __mock.backdrop = null; __emit('config')")
    await enable_model(pg)
    await _expand(pg, False)
    await _open_menu(pg)
    f = await pg.evaluate(_STYLE)
    check(_opaque_fallback(f), f'无底图：更多菜单用卡片同款不透明底、无模糊，细边和投影保留 {f}')
    await _close_menu(pg)

    await pg.evaluate('collapse()')
    await pg.wait_for_function('!S.open && !morphing')
    await pg.evaluate(_BACKDROP)
    await _expand(pg, True)
    await _open_menu(pg)
    f = await pg.evaluate(_STYLE)
    # 原型 .x-glassy 墨层常量为 rgba(14,12,40,.58)。
    expect = await _expected_bg(pg, 'rgba(14, 12, 40, 0.58)')
    check(
        f['glassy'] and f['bg'] == expect and f['img'] == 'none',
        f'有底图：更多菜单用原型 .x-glassy 的 rgba(14,12,40,.58) 墨层，文字白 {f}（参考 {expect}）',
    )
    check(_blurred(f['blur']), f'有底图：菜单模糊 24px、饱和度 165%，背景可见且文字可读 {f["blur"]}')
    check(_edge_and_shadow(f['shadow']) and f['items'] == _ITEMS, f'菜单细边、投影和四项入口保持原样 {f}')

    # 外观玻璃通透度：--tint = 0.58 * (1 - glass/100)，glass=40 时为 0.348（见 appearance.js）。
    await pg.evaluate("__mock.cfg.glass = 40; __emit('config')")
    await pg.wait_for_function("getComputedStyle(document.documentElement).getPropertyValue('--tint').trim() === '0.348'")
    f = await pg.evaluate(_STYLE)
    expect = await _expected_bg(pg, 'rgba(14, 12, 40, 0.348)')
    check(
        f['bg'] == expect and _blurred(f['blur']),
        f'外观更通透：--tint 精确为 0.348，墨层跟着减到 rgba(14,12,40,.348) {f}（参考 {expect}）',
    )

    # 深色跟随系统：原型 .x-dark .x-glassy = rgba(8,6,26,.74)，即墨层 .58 + .16（与卡片 html.dark 一致）。
    await pg.emulate_media(color_scheme='dark')
    await pg.evaluate("__mock.cfg.follow_system = true; __mock.cfg.glass = 0; __emit('config')")
    await pg.wait_for_function("document.documentElement.classList.contains('dark')")
    f = await pg.evaluate(_STYLE)
    expect = await _expected_bg(pg, 'rgba(8, 6, 26, 0.74)')
    check(
        f['bg'] == expect and _blurred(f['blur']) and _edge_and_shadow(f['shadow']),
        f'跟随系统深色：照原型 .x-dark .x-glassy 用 rgba(8,6,26,.74) {f}（参考 {expect}）',
    )
    # 深色下也继续跟 --tint：0.348 + 0.16 = 0.508。
    await pg.evaluate("__mock.cfg.glass = 40; __emit('config')")
    await pg.wait_for_function("getComputedStyle(document.documentElement).getPropertyValue('--tint').trim() === '0.348'")
    f = await pg.evaluate(_STYLE)
    expect = await _expected_bg(pg, 'rgba(8, 6, 26, 0.508)')
    check(
        f['bg'] == expect and _blurred(f['blur']) and _edge_and_shadow(f['shadow']),
        f'深色更通透：墨层按 .58+.16 比例减到 rgba(8,6,26,.508) {f}（参考 {expect}）',
    )
    await _close_menu(pg)
    assert not errors


async def test_more_menu_glass_stage_fallback(orb_page):
    pg, _, errors = orb_page
    await pg.add_init_script('window.__stageV2 = true')
    await pg.reload()
    await pg.wait_for_function('__mock.layout?.frame && __mock.cfg.position && !morphing')
    await pg.evaluate("__mock.cfg.glass = 0; __mock.backdrop = null; __emit('config')")
    await enable_model(pg)
    await _expand(pg, False)
    await _open_menu(pg)
    f = await pg.evaluate(_STYLE)
    check(_opaque_fallback(f), f'舞台无底图：更多菜单合理回退到不透明底、无模糊 {f}')
    await _close_menu(pg)

    await pg.evaluate('collapse()')
    await pg.wait_for_function('!S.open && !morphing')
    await pg.evaluate(_BACKDROP)
    await _expand(pg, True)
    await _open_menu(pg)
    f = await pg.evaluate(_STYLE)
    expect = await _expected_bg(pg, 'rgba(14, 12, 40, 0.58)')
    check(
        f['glassy'] and f['bg'] == expect and _blurred(f['blur']) and _edge_and_shadow(f['shadow']),
        f'舞台有底图：更多菜单也走同一种 .x-glassy 玻璃 {f}（参考 {expect}）',
    )
    await _close_menu(pg)
    assert not errors
