#!/usr/bin/env python3
"""给邮件用的品牌位图补柔和外阴影（透明留白内，不改变图标占比）。

阴影画在图标自己的 alpha 上，向外偏 1px、模糊 3px；坐标范围落在图标四周 8% 的
透明留白里，所以不会改变 84% 超椭圆在画布里的占比。
"""
import sys
from pathlib import Path
from PIL import Image, ImageFilter

for path in sorted(Path(sys.argv[1]).glob("*-mail-128.png")):
    im = Image.open(path).convert("RGBA")
    size = im.width
    pad = max(1, round(size * 0.024))
    shadow = Image.new("RGBA", im.size, (15, 23, 42, 0))
    shadow.putalpha(im.split()[3].filter(ImageFilter.GaussianBlur(size * 0.02)).point(
        lambda v: int(v * 0.42)
    ))
    out = Image.new("RGBA", im.size, (0, 0, 0, 0))
    out.alpha_composite(shadow, (0, pad))
    out.alpha_composite(im)
    out.save(path, optimize=True)
    print("阴影", path.name)
