# hubba-symbols.ttf

A small font with the symbols hubba uses as icons (`⏷ ✕ ⧉ ⚠ ⏻ ⚙ …`), so they look
the same on Windows, Linux and macOS instead of depending on the system's fonts.
It is loaded by `hubba_core::fonts::install`.

It is a subset of three Noto fonts (SIL Open Font License 1.1, see `OFL.txt`):

| Source font | Symbols |
|---|---|
| Noto Sans Symbols 2 | `✕⏷✔✓⚠▶⬆✖☑☀●⏻⌘▾▴◂▸▼▲◀✎✚✗★☆⏴⏵⏶⬇■□○◆` |
| Noto Sans Math | `⧉↻⟳⟲⇅⇄←→↑↓↔` |
| Noto Sans Symbols | `⚙` |

## Adding a symbol

The test `every_ui_symbol_has_a_glyph` (in `crates/hubba-core/src/fonts.rs`) fails when the
UI uses a symbol that no bundled font has. To add one, download the three fonts from
<https://github.com/notofonts/notofonts.github.io/tree/main/fonts> (`hinted/ttf/*-Regular.ttf`),
add the symbol to the right list above, and rebuild with fontTools (`pip install fonttools`):

```sh
u() { python3 -c "import sys;print(','.join('U+%04X'%ord(c) for c in sys.argv[1]))" "$1"; }
O="--no-hinting --layout-features= --drop-tables+=MATH,GSUB,GPOS,GDEF,BASE,STAT,vhea,vmtx,gasp --name-IDs=0,1,2,3,4,5,6 --glyph-names"
pyftsubset NotoSansSymbols2-Regular.ttf --unicodes="$(u '<symbols 2 list>')" --output-file=a.ttf $O
pyftsubset NotoSansMath-Regular.ttf     --unicodes="$(u '<math list>')"      --output-file=b.ttf $O
pyftsubset NotoSansSymbols-Regular.ttf  --unicodes="$(u '<symbols list>')"   --output-file=c.ttf $O
python3 -c "from fontTools.merge import Merger; Merger().merge(['a.ttf','b.ttf','c.ttf']).save('hubba-symbols.ttf')"
```

The rebuilt font has lost hubba's own signs: draw them again, as below.

## hubba's own signs

The lock, the bin, the folder and so on (`src/signs.rs`) are drawn by `signs.py`, in thin
lines, as U+E000 and up (private use). To add or change one, edit `SIGNS` there, add its
name to `src/signs.rs`, and run:

```sh
pip install fonttools shapely
python3 signs.py hubba-symbols.ttf
```

Don't use emojis such as 🔒 📁 🗑 (U+1F000 and up) in the UI: they are not in this font and
come from the system, in full colour on Windows and macOS.

# hubba-wordmark.ttf

The letters of the name "hubba" in the sidebar: Nunito ExtraBold (SIL OFL 1.1, see
`OFL-Nunito.txt`) cut down to h, u, b, a (2 KB). Rebuild from
<https://github.com/google/fonts/tree/main/ofl/nunito> (`Nunito[wght].ttf`):

```sh
fonttools varLib.instancer 'Nunito[wght].ttf' wght=800 -o n800.ttf
pyftsubset n800.ttf --text=hubba --layout-features= --no-hinting --output-file=hubba-wordmark.ttf
```
