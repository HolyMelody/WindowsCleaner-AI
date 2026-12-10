"""为原生界面生成字体子集。

和网页版那支的区别：这支按「界面上真正出现的字符」取子集，
并把家族名改成 OmniSerif，避免和系统里装的 Noto Serif SC 打架。
"""
import gc
import glob
import os

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

SRC = r"D:\Wu\OmniSweep\fonts-src"
UI = r"D:\Wu\OmniSweep\native\ui"
OUT = r"D:\Wu\OmniSweep\native\fonts"

FAMILY = "OmniSerif"

os.makedirs(OUT, exist_ok=True)


def collect() -> str:
    chars = set()
    for p in glob.glob(os.path.join(UI, "*.slint")):
        with open(p, encoding="utf-8") as f:
            chars |= set(f.read())
    # 界面上动态拼出来的字符：数字、单位、百分号、缺口标记
    chars |= set("0123456789.%:·—…/\\ ABCDEGKMB")
    chars.discard("\n")
    chars.discard("\t")
    return "".join(sorted(chars))


def rename(font: TTFont, family: str) -> None:
    name = font["name"]
    for rec in list(name.names):
        if rec.nameID in (1, 3, 4, 16):
            name.setName(family, rec.nameID, rec.platformID, rec.platEncID, rec.langID)
        elif rec.nameID in (6,):
            name.setName(family, rec.nameID, rec.platformID, rec.platEncID, rec.langID)


def make(src: str, wght: int, text: str, dst: str, family: str | None) -> int:
    font = TTFont(src)
    if "fvar" in font:
        font = instantiateVariableFont(font, {"wght": wght}, inplace=True, updateFontNames=False)
    tmp = dst + ".full.ttf"
    font.save(tmp)
    font.close()
    del font
    gc.collect()

    opts = subset.Options()
    opts.layout_features = ["*"]
    opts.name_IDs = ["*"]
    opts.notdef_outline = True
    opts.recalc_bounds = True
    opts.drop_tables += ["DSIG"]
    f = subset.load_font(tmp, opts)
    s = subset.Subsetter(options=opts)
    s.populate(text=text)
    s.subset(f)
    if family:
        rename(f, family)
    subset.save_font(f, dst, opts)
    f.close()
    del f
    gc.collect()
    os.remove(tmp)
    return os.path.getsize(dst)


if __name__ == "__main__":
    text = collect()
    cjk = sum(1 for c in text if ord(c) > 0x2E80)
    print(f"字符数 {len(text)}（其中中日韩 {cjk}）")
    print("ui-serif", make(os.path.join(SRC, "NotoSerifSC-VF.ttf"), 300, text,
                           os.path.join(OUT, "ui-serif.ttf"), FAMILY), "bytes")
    print("latin   ", make(os.path.join(SRC, "EBGaramond-Italic-VF.ttf"), 400,
                           "Sweep each day, lest dust gather. 0123456789.%",
                           os.path.join(OUT, "ui-latin-italic.ttf"), "OmniSerif Italic"), "bytes")