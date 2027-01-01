import asyncio
import time

import audit_proto


def test_s05_glide_uses_elapsed_deadlines_and_keeps_path_cadence_endpoint():
    async def body():
        for ms, n in ((300, 20), (150, 10)):
            run = audit_proto.Run(None, None)
            points = []

            async def slow_move(x, y):
                # 模拟 CI 上 Playwright mouse.move 的往返延迟；旧实现会逐步累加拖长整段时长
                points.append((time.monotonic(), x, y))
                await asyncio.sleep(0.025)

            run.move = slow_move
            start = time.monotonic()
            tasks = await run.glide_s05(700, 400, 780, 330, ms)
            elapsed = time.monotonic() - start
            assert len(tasks) == n
            await asyncio.gather(*tasks)
            assert len(points) == n
            # 绝对截止：总时长按 ms 走，不被 25ms 的 move 延迟按步数放大（旧路径约 n*(25+15)ms）
            assert elapsed < ms / 1000 + 0.12, (ms, elapsed)
            # 原有二次缓动路径与精确终点
            want = []
            for i in range(1, n + 1):
                k = i / n
                e = 1 - (1 - k) ** 2
                want.append((700 + 80 * e, 400 - 70 * e))
            for (_, x, y), (wx, wy) in zip(points, want):
                assert abs(x - wx) < 1e-9 and abs(y - wy) < 1e-9, ((x, y), (wx, wy))
            assert points[-1][1] == 780 and points[-1][2] == 330
            # 15ms 步进节奏；末步在结束前约 15ms 发出
            offsets = [t - points[0][0] for t, _, _ in points]
            assert all(abs(o - i * 0.015) < 0.035 for i, o in enumerate(offsets)), offsets
            assert abs((points[-1][0] - start) - (ms / 1000 - 0.015)) < 0.06, (ms, points[-1][0] - start)

    asyncio.run(body())
