"""Create a small folder whose names are in Chinese, for a screenshot.

  python tools/make_cjk_sample.py [folder]
"""
import pathlib
import sys

root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "sample_zh")
if root.exists():
    print(f"already there: {root}")
    sys.exit(0)

(root / "中文 文件夹").mkdir(parents=True)
(root / "图片 与 视频").mkdir(parents=True)
for name in ["季度报告 第1章.txt", "季度报告 第10章.txt", "会议记录 2024.txt", "预算 表.txt"]:
    (root / name).write_text("sample file\n", encoding="utf-8")
print(f"made {root.resolve()}")
