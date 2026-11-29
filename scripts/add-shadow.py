#!/usr/bin/env python3
"""给邮件用的品牌位图补投影（邮件里唯一能吃下的做法：图片自带）。

数值模仿 macOS 图标模板的 system shadow：offset = 画布 1%、blur = 画布 4%、
纯黑 30%。只改 alpha，不改变图标本身的几何与颜色。
"""
import sys
from pathlib import Path
from PIL import Image, ImageFilter

for path in sorted(Path(sys.argv[1]).glob("*-mail-128.png")):
    im = Image.open(path).convert("RGBA")
    size = im.width
    pad = max(1, round(size * 0.01))
    shadow = Image.new("RGBA", im.size, (0, 0, 0, 0))
    shadow.putalpha(im.split()[3].filter(ImageFilter.GaussianBlur(size * 0.04 / 2)).point(
        lambda v: int(v * 0.30)
    ))
    out = Image.new("RGBA", im.size, (0, 0, 0, 0))
    out.alpha_composite(shadow, (0, pad))
    out.alpha_composite(im)
    out.save(path, optimize=True)
    print("投影", path.name)
