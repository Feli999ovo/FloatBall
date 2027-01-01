"""对拍取样回归：Windows 录帧从 rec.Start 起算（含 300ms 预热），关键帧必须按 marks.tsv 的绝对动作时刻取样。

若把 Windows 的 mark 减去 start 再套到 frames.tsv 上，s04 的 Esc 会凭空晚 301ms（正好对应 +450ms 仍长、
+650ms 小胶囊、+1000ms 才成球的误读）。这里用最小合成帧表锁住正确规则，避免对拍脚本再改错。
"""
from PIL import Image

import audit_compose


def _side(tmp_path, times, marks):
    d = tmp_path / "scene"
    d.mkdir(parents=True)
    for i in range(len(times)):
        Image.new("RGB", (4, 4), (i * 20, 0, 0)).save(d / f"f_{i:04d}.png")
    (d / "frames.tsv").write_text("\n".join(f"{i}\t{t}\t0\t0" for i, t in enumerate(times)) + "\n", encoding="utf-8")
    (d / "marks.tsv").write_text("\n".join(f"{t}\t{m}" for m, t in marks.items()) + "\n", encoding="utf-8")
    return audit_compose.load(str(d))


def test_keyframes_use_absolute_marks_after_windows_preroll(tmp_path):
    # Windows：rec.Start 后睡 300ms 才记 start（301ms），Esc 紧接着在 302ms。
    win = _side(tmp_path, [0, 300, 600, 900], {"start": 301, "esc": 302, "end": 900})
    assert win is not None
    assert audit_compose.at(win, "esc", 300) == 602
    _, ts = audit_compose.frame_at(win, audit_compose.at(win, "esc", 300))
    assert ts == 600
    # 错把 esc 归一到 start（302-301=1ms）会取到 300ms 的帧，晚 300ms。
    _, wrong = audit_compose.frame_at(win, win["marks"]["esc"] - win["marks"]["start"] + 300)
    assert wrong == 300


def test_proto_and_windows_video_zero_points_keep_offsets_aligned(tmp_path):
    # 原型：frames.tsv 从 start 起算，esc 在 2ms；Windows：frames.tsv 从 rec.Start 起算，esc 在 302ms。
    proto = _side(tmp_path / "p", [0, 33, 67, 100], {"start": 0, "esc": 2, "end": 100})
    win = _side(tmp_path / "w", [0, 300, 600, 900], {"start": 301, "esc": 302, "end": 900})
    assert proto is not None and win is not None
    for side in (proto, win):
        # 并排视频以第一个动作前 300ms 为零点，标签 i-300；i=750 时必须落在 mark+450。
        assert audit_compose.at(side, "esc", 450) == audit_compose.at(side, "esc", -300) + 750
