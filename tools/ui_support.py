import os
from pathlib import Path

ROOT = str(Path(__file__).resolve().parents[1])
OUT = os.environ.get('FLOATBALL_UI_OUTPUT', '/tmp/fbui')
WALL = os.environ.get('FLOATBALL_UI_WALLPAPER')


_fresh_line = [True]


def check(cond, msg):
    # pytest -q 会在用例开头打一个进度点且不换行；每个用例第一条前先换行，让每条「PASS / FAIL」都在行首（CI 按行首统计检查数）
    if _fresh_line[0]:
        print()
        _fresh_line[0] = False
    print(('PASS ' if cond else 'FAIL ') + msg)
    if not cond:
        raise AssertionError(msg)


def last_user_content(messages):
    return [m for m in messages if m['role'] == 'user'][-1]['content']


async def enable_model(page):
    await page.evaluate('''() => {
        __mock.cfg.models = [{ id: 1, name: "", base_url: "https://api.openai.com/v1", model: "gpt-4o-mini", vision: true, no_key: false, has_key: true }];
        __mock.cfg.default_model = 1;
        __emit("config");
    }''')
    await page.wait_for_timeout(200)


def capsule_sent(name):
    return f"(__mock.emitted || []).filter(e => e[0] === 'sharecap' && e[1] === '{name}').map(e => e[2])"


async def ready_capsule(pg):
    # 主窗口桩不启动第二个 webview：模拟药丸上报尺寸，等窗口显示且本次绑定已布局、淡入再回执。
    binding = await pg.evaluate(f"{capsule_sent('cap:state')}.at(-1).binding")
    await pg.evaluate("binding => __emit('cap:size', {binding, pw: 330, ph: 38, qw: 0, qh: 0})", binding)
    await pg.wait_for_function(f"""binding => {{
        const win = __mock.wins?.sharecap;
        return win?.shown && win.size?.w >= 330 && win.size?.h >= 38 &&
            {capsule_sent('cap:place')}.at(-1)?.binding === binding &&
            {capsule_sent('cap:in')}.at(-1)?.binding === binding;
    }}""", arg=binding)
    await pg.evaluate("binding => __emit('cap:ready', {binding})", binding)
    return binding


async def capsule_action(pg, action, instr=None):
    await pg.evaluate(f"p => __emit('cap:act', {{...p, binding: {capsule_sent('cap:state')}.at(-1).binding}})",
                      {"a": action, "instr": instr})
