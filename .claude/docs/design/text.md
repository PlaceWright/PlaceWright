# Text

Part of the [headless core design](../core-design.md): `crates/text`, which holds fonts, reads rich text, lays out lines, places carets and draws glyphs as coverage. It is client-safe and draws nothing on the screen itself.

**Proposed:** everything in this doc. It is built and tested, and waits on the owner.

## The interface

| Part | Does |
|---|---|
| `Face` | A family's address, a weight and whether it is italic, as a place's `Font` value has them. `Face::from_legacy` gives the face an `Enum.Font` item stands for, `Face::from_name` a family's by its name |
| `Fonts::layout(&Request)` | Lays out text and gives a `TextLayout`: its size (`TextBounds`), the text size used, whether it fits, the content without tags, the lines, glyphs and rectangles |
| `Fonts::raster(&GlyphKey)` | One glyph as coverage. It keeps nothing: the caller keeps pictures by their key |
| `GlyphKey::stroked(width)` | The same glyph grown outwards, to be drawn beneath it |
| `TextLayout::caret(offset)`, `offset_at(x, y)` | Where a caret stands before a byte of the content, and the place nearest to a point |
| `Fonts::take_wanted`, `supply`, `refuse`, `generation` | [Getting fonts](#fonts-in-the-pack) |

Places are in pixels from the box's top left, with the alignment applied. A glyph's pen is on a whole pixel both ways, and the quarter of a pixel it is off by sideways is in its key, so text is sharp when its box is drawn on whole pixels at one to one. Coverage is straight, with no gamma and no hinting.

## Lines

- **Size.** A text size is a line's height in pixels, as Roblox documents `TextSize`. The font is scaled so that its ascent and descent together are that height.
- **Line height** scales the distance between lines: the first line is as tall as the text size whatever it is.
- **Wrapping** breaks at spaces, and between Chinese, Japanese and Korean characters but for the marks that stay with one. A word longer than a line is split. Spaces at a line's end take no room. As documented, a line that would be below the box is left out; the first line always shows.
- **`TextScaled`** wraps, and takes the largest whole size at which the text is within the box with no word split; the least size when none is.
- **Truncation** puts three dots after the last whole word that fits (`AtEnd`), or the last character (`SplitWord`, and `AtEnd` when not one word fits). In wrapped text they end the last line that shows.
- **`MaxVisibleGraphemes`** hides glyphs and moves nothing.
- **Direction.** Text is ordered by the Unicode bidirectional algorithm, a paragraph at a time. Alignment is not mirrored: left is left.
- A tab is four spaces wide.

Runs are shaped with the font's kerning and ligatures. Shaped runs are kept, whatever their size, so laying the same words out again costs a few microseconds.

## Rich text

The tags, attributes and escapes of Roblox's public guide: `b`, `i`, `u`, `s`, `font` (`color`, `size`, `face`, `family`, `weight`, `transparency`), `stroke`, `mark`, `uc`, `sc`, `br`, comments, and nesting. Colours, transparencies and strokes are on the glyphs they are for; underlines, strikethroughs and marks are rectangles.

- Wrong markup shows the text as it is written: an unknown tag, attribute or value, a tag left open or closed out of order, a bare `<`. A bare `&` or `>` is itself.
- Tag names are read in any case. `<br>` is taken for `<br/>`.
- A mark with no colour is yellow; a stroke is black and a pixel wide.
- A `size` tag is in pixels, also in `TextScaled` text. Small capitals are 0.8 of the size.
- A stroke's `joins` and `sizing` are read and not acted on: every stroke has round corners and a fixed width.

## Fonts in the pack

The font files are in [`assets/fonts`](../../../assets/fonts/README.md), 43 of them, 8 MB, each under the OFL or the Apache licence. `placewright-assets` puts them in the engine's pack as kind `font` under `placewright://fonts/<file>`, client side, 4 MB compressed; `placewright-text` holds only the list, `FONT_FILES`.

A host asks for the fonts text needs, when it needs them: `take_wanted` names each content id once, `supply` takes its bytes, and `generation` rises, which tells a holder of layouts to lay out again. Until its font comes, text is laid out by estimated widths and has no glyphs (`pending`). A font that cannot be had is told by `refuse`, and another held font stands in.

A character its font lacks is drawn from another held font; Arimo is asked for when none has it, for Greek, Cyrillic and Hebrew, and Kalam for Devanagari. One that no font has shows the font's empty box.

## The families

| Family a place names | Drawn with |
|---|---|
| `SourceSansPro`, and any family not listed | Source Sans 3, with its italics |
| `Montserrat`, `GothamSSm`, `Gotham`, `BuilderExtended` | Montserrat |
| `BuilderSans`, `Ubuntu` | Figtree, with its italics |
| `Arimo`, `LegacyArial`, `Arial` | Arimo |
| `Roboto`, `RobotoCondensed` | Roboto, narrowed for the second |
| `RobotoMono`, `BuilderMono` | Roboto Mono |
| `HighwayGothic` | Overpass |
| `Zekton`, `Jura` | Jura |
| `ComicNeueAngular` | Comic Neue |
| `AccanthisADFStd`, `RomanAntique` | Rosarivo |
| `Guru` | Gilda Display |
| `AmaticSC`, `Balthazar`, `Bangers`, `Creepster`, `DenkOne`, `Fondamento`, `FredokaOne`, `GrenzeGotisch`, `Inconsolata`, `IndieFlower`, `JosefinSans`, `Kalam`, `LuckiestGuy`, `Merriweather`, `Michroma`, `Nunito`, `Oswald`, `PatrickHand`, `PermanentMarker`, `PressStart2P`, `Sarpanch`, `SpecialElite`, `TitilliumWeb` | Themselves |

These are every family of Roblox's public reference for `Font`. A face takes its family's nearest weight; a family with no italic file is slanted by 12 degrees. Source Sans 3 and Figtree for Ubuntu are scaled by the line height of the font they stand for, so their letters are as large as its.

## Dependencies

`skrifa` 0.49 reads fonts (MIT or Apache-2.0), `harfrust` 0.15 shapes (MIT), `ab_glyph_rasterizer` 0.1 fills outlines (Apache-2.0), `unicode-bidi` 0.3 and `unicode-segmentation` 1 (MIT or Apache-2.0). All are pure Rust and are in the build through `egui` already.

## Not built

- Fonts of a game's own, by asset id: they are drawn with the default.
- Chinese, Japanese, Korean, Arabic, Thai and emoji: no font held has them.
- Bevelled and mitred stroke corners, and strokes that scale with the text.
- A bold made up for a family with one weight.

## Looking at it

`PLACEWRIGHT_TEXT_PNG=<file> cargo test --release -p placewright-text -- --ignored` draws every family, several sizes and rich text to a PNG, and prints how long a layout takes.
