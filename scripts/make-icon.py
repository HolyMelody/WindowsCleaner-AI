"""生成 OmniSweep 的程序图标：墨底圆角瓦片 + 太极双鱼。

画法即太极的标准作图：先白圆，再把左半填墨，用两个半径减半的圆做出 S 形分界，
最后在两条鱼的眼睛处各点一个反色小圆。导出 16~256 全档 ICO。
"""
import os

from PIL import Image, ImageDraw

OUT = r"D:\Wu\OmniSweep\native\resources\omnisweep.ico"

INK = (18, 18, 21, 255)
PAPER = (237, 236, 234, 255)
SIZES = [16, 20, 24, 32, 48, 64, 128, 256]


def draw(size: int) -> Image.Image:
    s = size * 8  # 超采样，缩小时边缘更干净
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    # 圆角瓦片
    pad = s * 0.03
    d.rounded_rectangle([pad, pad, s - pad, s - pad], radius=s * 0.22, fill=INK)

    # 太极：直径取瓦片的 62%
    r = s * 0.31
    cx = cy = s / 2
    box = [cx - r, cy - r, cx + r, cy + r]
    d.ellipse(box, fill=PAPER)                      # 白圆
    d.pieslice(box, 90, 270, fill=INK)              # 左半墨
    half = r / 2
    d.ellipse([cx - half, cy - r, cx + half, cy], fill=INK)     # 上鱼（墨）
    d.ellipse([cx - half, cy, cx + half, cy + r], fill=PAPER)   # 下鱼（白）
    eye = r * 0.19
    d.ellipse([cx - eye, cy - half - eye, cx + eye, cy - half + eye], fill=PAPER)
    d.ellipse([cx - eye, cy + half - eye, cx + eye, cy + half + eye], fill=INK)

    # 描一圈极细的边，深色底上也能看出轮廓
    d.ellipse([cx - r, cy - r, cx + r, cy + r], outline=PAPER, width=max(1, int(s * 0.012)))

    return img.resize((size, size), Image.LANCZOS)


if __name__ == "__main__":
    frames = [draw(n) for n in SIZES]
    frames[-1].save(OUT, format="ICO", sizes=[(n, n) for n in SIZES])
    print(OUT, os.path.getsize(OUT), "bytes")