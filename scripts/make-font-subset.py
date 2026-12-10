import gc
import os
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools import subset

SRC = r"D:\Wu\OmniSweep\fonts-src"
OUT = r"D:\Wu\OmniSweep\src\assets\fonts"
os.makedirs(OUT, exist_ok=True)

VERSE = "时时勤拂拭，勿使惹尘埃。"
EN = "Sweep each day, lest dust gather."


def make(src, wght, text, dst):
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
    subset.save_font(f, dst, opts)
    f.close()
    del f
    gc.collect()
    os.remove(tmp)
    return os.path.getsize(dst)


if __name__ == "__main__":
    print("verse  ", make(os.path.join(SRC, "NotoSerifSC-VF.ttf"), 300, VERSE,
                         os.path.join(OUT, "verse-serif.ttf")), "bytes")
    print("english", make(os.path.join(SRC, "EBGaramond-Italic-VF.ttf"), 400, EN,
                         os.path.join(OUT, "verse-latin-italic.ttf")), "bytes")