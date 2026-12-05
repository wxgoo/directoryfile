"""Look for text slicing that would panic or cut a Chinese character in half.

Byte slicing such as `&name[..20]` panics when byte 20 lands inside a
multi-byte character, and Chinese characters are three bytes in UTF-8.
"""
import pathlib

RISKY = ["[..", "..]", "chars().take", "get(..", "truncate", "char_indices", "is_char_boundary"]

for path in sorted(pathlib.Path("src").rglob("*.rs")):
    for i, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        for needle in RISKY:
            if needle in line:
                print(f"{path}:{i}: {line.strip()}")
                break
