"""生成 OmniSweep 的程序图标：透明底上一个墨色太极。

去掉了原来那层墨底圆角瓦片——瓦片让 16~32px 缩小时糊成一团黑块。
现在整枚图标只有太极本身，占满 88% 画布，缩到 16px 也能看出「一个圆被 S 分成两半」。
"""
import os

from PIL import Image, ImageDraw

OUT = r"D:\Wu\OmniSweep\native\resources\omnisweep.ico"
PREVIEW = r"D:\Wu\_ref\icon-chain.png"

INK = (20, 18, 15, 255)
PAPER = (247, 246, 242, 255)
SIZES = [16, 20, 24, 32, 48, 64, 128, 256]


def draw(size: int) -> Image.Image:
    s = size * 8  # 超采样，缩小时边缘更干净
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    r = s * 0.44
    cx = cy = s / 2
    box = [cx - r, cy - r, cx + r, cy + r]
    d.ellipse(box, fill=PAPER)                      # 白鱼底
    d.pieslice(box, 90, 270, fill=INK)              # 左半墨
    half = r / 2
    d.ellipse([cx - half, cy - r, cx + half, cy], fill=INK)     # 上鱼（墨）
    d.ellipse([cx - half, cy, cx + half, cy + r], fill=PAPER)   # 下鱼（白）
    eye = r * 0.20
    d.ellipse([cx - eye, cy - half - eye, cx + eye, cy - half + eye], fill=PAPER)
    d.ellipse([cx - eye, cy + half - eye, cx + eye, cy + half + eye], fill=INK)

    # 极细的墨圈：浅色底上也能看清那个圆，深色底上等于没画
    d.ellipse(box, outline=INK, width=max(1, int(s * 0.018)))

    return img.resize((size, size), Image.LANCZOS)


if __name__ == "__main__":
    frames = [draw(n) for n in SIZES]
    frames[-1].save(OUT, format="ICO", sizes=[(n, n) for n in SIZES])
    print(OUT, os.path.getsize(OUT), "bytes")

    # 预览条：深底与浅底各一行，看它在任务栏和桌面上分别什么样子
    if PREVIEW:
        chain = [16, 24, 32, 48, 64, 128, 256]
        pad = 16
        w = sum(chain) + pad * (len(chain) + 1)
        h = 256 + pad * 3
        sheet = Image.new("RGB", (w, h), (247, 246, 242))
        dark = Image.new("RGB", (w, h // 2), (20, 18, 15))
        sheet.paste(dark, (0, 0))
        x = pad
        for n in chain:
            ic = draw(n)
            for band in (0, h // 2):
                sheet.paste(ic, (x, band + (h // 2 - n) // 2), ic)
            x += n + pad
        sheet.save(PREVIEW)
        print(PREVIEW, os.path.getsize(PREVIEW), "bytes")