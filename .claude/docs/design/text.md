# Text

Part of the [headless core design](../core-design.md): `crates/text`, which holds fonts, reads rich text, lays out lines, places carets and draws glyphs as coverage. It is client-safe and draws nothing on the screen itself.

**Proposed:** everything in this doc. It is built and tested, and waits on the owner.

## The interface

| Part | Does |
|---|---|
| `Face` | A family's address, a weight and whether it is italic, as a place's `Font` value has them. `Face::from_legacy` gives the face an `Enum.Font` item stands for, `Face::from_name` a family's by its name |
| `Fonts::layout(&Request)` | Lays out text and gives a `TextLayout`: its size (`TextBounds`), the text size used, whether it fits, the content without tags, the lines, glyphs and rectangles |
| `Fonts::raster(&GlyphKey)` | One glyph as coverage. It keeps nothing: the caller keeps pictures by their key |
| `GlyphKey::stroked(width)`, `joined(join)`, `blurred(deviation)` | The same glyph grown outwards with round, bevelled or mitred corners, or blurred, to be drawn beneath it |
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
- A stroke's `joins` are `round`, `bevel` or `miter`, and its `sizing` `fixed` in pixels or `scaled` as a share of the text size.

## OpenType features

`OpenTypeFeatures` is a list with commas, each entry a feature's tag, with `=` and a number, or `-` before it, for one other than on. `features_error` gives the words of `OpenTypeFeaturesError` for a list that cannot be read, whose text is then drawn with none. The tags taken are those a font offers as a choice of looks, and `ss01` to `ss20` and `cv01` to `cv99`; what a script needs to be written at all is always on. A font without a feature shows no difference. **Proposed:** the list of tags.

## Fonts in the pack

The font files are in [`assets/fonts`](../../../assets/fonts/README.md): 56 files, each under the OFL or the Apache licence, 11,314,100 bytes, 5,382,117 as the pack stores them. `placewright-assets` puts each in the engine's pack as an asset and a piece of its own, kind `font`, under `placewright://fonts/<file>`. `placewright-text` holds only the list, `FONT_FILES`.

| Where | Fonts |
|---|---|
| A client pack and a single-player game's pack | All 56, each fetched alone when text first needs it |
| A server pack, and `placewright-server` | None |
| `placewright-player`, `placewright-cli` and `placewright-wizard` | All 56, uncompressed: they link `placewright-assets`, which adds 11.3 MB to each. A single-player exe is the player with its pack attached, so it carries them twice, 16.7 MB in all |
| The browser client's module | None |

A page's first load downloads no font. It reads the pack's index, 12 KB of which is the fonts' lines, and then the file each face on the page needs and no other: a page in Builder Sans alone fetches 57 KB, one in Gotham or Montserrat 297 KB. A family whose weights are files of their own fetches one for each weight shown. A test lays out every printable ASCII character in every family, weight and style and checks that one file is asked for.

The packager leaves no font out, whether or not a place names it: scripts name fonts as the game runs, and a font left out would be missed only then.

A host asks for fonts as they are needed: `take_wanted` names each content id once, `supply` takes its bytes, and `generation` rises, which tells a holder of layouts to lay out again. Until its font comes, text is laid out by estimated widths and has no glyphs (`pending`). A font that cannot be had is told by `refuse`, and another held font stands in.

A character its font lacks is drawn from another held font. When none has it, one more file is asked for: Arimo for Greek, Cyrillic, Hebrew and symbols, or Kalam for Devanagari. For a character of any other script nothing is asked for, and the font's empty box shows.

## The families

Every family of Roblox's public reference for `Font`, with the weights its samples there show, and three names that only older places use. That reference shows no italic, but `Enum.Font.SourceSansItalic` is one. Tests check that each family and each item of `Enum.Font` in the reflection database has its font here by name. A family not in the table is drawn as `SourceSansPro`.

"Exact" is the font of that name from its public source. A substitute stands for a font that is under neither the OFL nor the Apache licence, or whose licence could not be found, and was chosen by comparing Roblox's published sample with open fonts for width and shape. Each substitute is **Proposed**.

Weights are the lightest to the heaviest of a file with every weight between, or a list of single ones. A face takes the nearest. An italic of a family with no italic file is slanted by 12 degrees.

| Family | `Enum.Font` items | Roblox lists | Drawn with | Licence | Match |
|---|---|---|---|---|---|
| `AccanthisADFStd` | `Bodoni` | 400 | Gilda Display 400 | OFL | Substitute: GPL |
| `AmaticSC` | `AmaticSC` | 400, 700 | Amatic SC 400, 700 | OFL | Exact |
| `Arimo` | `Arimo`, `ArimoBold`, `Arial`, `ArialBold` | 400, 500, 600, 700 | Arimo 400 to 700 | OFL | Exact |
| `Balthazar` | `Fantasy` | 400 | Balthazar 400 | OFL | Exact |
| `Bangers` | `Bangers` | 400 | Bangers 400 | OFL | Exact |
| `BuilderExtended` |  | 300, 400, 600, 700, 800 | Montserrat 100 to 900 | OFL | Substitute: Roblox's own |
| `BuilderMono` |  | 300, 400, 700 | Roboto Mono 100 to 700 | OFL | Substitute: Roblox's own |
| `BuilderSans` | `BuilderSans`, `BuilderSansMedium`, `BuilderSansBold`, `BuilderSansExtraBold` | 100, 300, 400, 500, 600, 700, 800 | Wix Madefor Text 400 to 800 | OFL | Substitute: Roblox's own. 100 and 300 are drawn at 400 |
| `ComicNeueAngular` | `Cartoon` | 700 | Comic Neue Angular 700 | OFL | Exact |
| `Creepster` | `Creepster` | 400 | Creepster 400 | OFL | Exact |
| `DenkOne` | `DenkOne` | 400 | Denk One 400 | OFL | Exact |
| `Fondamento` | `Fondamento` | 400 | Fondamento 400 | OFL | Exact |
| `FredokaOne` | `FredokaOne` | 400 | Fredoka One 400 | OFL | Exact |
| `GrenzeGotisch` | `GrenzeGotisch` | 100 to 900 | Grenze Gotisch 100 to 900 | OFL | Exact |
| `Guru` | `Garamond` | 400 | Fanwood Text 400 | OFL | Substitute: no licence found |
| `HighwayGothic` | `Highway` | 400 | Overpass 100 to 900 | OFL | Substitute: no open licence found |
| `Inconsolata` | `Code` | 200 to 900 | Inconsolata 200 to 900 | OFL | Exact |
| `IndieFlower` | `IndieFlower` | 400 | Indie Flower 400 | OFL | Exact |
| `JosefinSans` | `JosefinSans` | 100 to 700 | Josefin Sans 100 to 700 | OFL | Exact |
| `Jura` | `Jura` | 300 to 700 | Jura 300 to 700 | OFL | Exact |
| `Kalam` | `Kalam` | 300, 400, 700 | Kalam 300, 400, 700 | OFL | Exact |
| `LuckiestGuy` | `LuckiestGuy` | 400 | Luckiest Guy 400 | Apache | Exact |
| `Merriweather` | `Merriweather` | 300, 400, 700, 900 | Merriweather 300, 400, 700, 900 | OFL | Exact |
| `Michroma` | `Michroma` | 400 | Michroma 400 | OFL | Exact |
| `Montserrat` | `Gotham`, `GothamMedium`, `GothamBold`, `GothamBlack` | 100 to 700, 900 | Montserrat 100 to 900 | OFL | Exact |
| `Nunito` | `Nunito` | 200, 300, 400, 600 to 900 | Nunito 200 to 1000 | OFL | Exact |
| `Oswald` | `Oswald` | 200 to 700 | Oswald 200 to 700 | OFL | Exact |
| `PatrickHand` | `PatrickHand` | 400 | Patrick Hand 400 | OFL | Exact |
| `PermanentMarker` | `PermanentMarker` | 400 | Permanent Marker 400 | Apache | Exact |
| `PressStart2P` | `Arcade` | 400 | Press Start 2P 400 | OFL | Exact |
| `Roboto` | `Roboto` | 100, 300, 400, 500, 700, 900 | Roboto 100 to 900 | OFL | Exact |
| `RobotoCondensed` | `RobotoCondensed` | 300, 400, 700 | Roboto 100 to 900, at its width axis's 75 | OFL | Exact |
| `RobotoMono` | `RobotoMono` | 100 to 700 | Roboto Mono 100 to 700 | OFL | Exact |
| `RomanAntique` | `Antique` | 400 | IM Fell Double Pica 400 | OFL | Substitute: no open licence found |
| `Sarpanch` | `Sarpanch` | 400 to 900 | Sarpanch 400, 500, 600, 700, 800, 900 | OFL | Exact |
| `SourceSansPro` | `SourceSans`, `SourceSansLight`, `SourceSansSemibold`, `SourceSansBold`, `SourceSansItalic` | 200, 300, 400, 600, 700, 900; italic | Source Sans 3 200 to 900, upright and italic | OFL | Exact, under the name its current release has |
| `SpecialElite` | `SpecialElite` | 400 | Special Elite 400 | Apache | Exact |
| `TitilliumWeb` | `TitilliumWeb` | 200, 300, 400, 600, 700, 900 | Titillium Web 200, 300, 400, 600, 700, 900 | OFL | Exact |
| `Ubuntu` | `Ubuntu` | 300, 400, 500, 700 | Nobile 400, 500, 700 | OFL | Substitute: under the Ubuntu font licence. 300 is drawn at 400 |
| `Zekton` | `SciFi` | 400 | Electrolize 400 | OFL | Substitute: a commercial licence |
| `LegacyArial` | `Legacy` | Not listed | Arimo 400 to 700 | OFL | Substitute: commercial |
| `GothamSSm`, `Gotham` |  | Not listed | Montserrat 100 to 900 | OFL | Substitute: commercial; it is Roblox's own mapping |
| `Arial` |  | Not listed | Arimo 400 to 700 | OFL | Substitute: commercial; it is Roblox's own mapping |

Text of one size is as large in Source Sans 3 as in Source Sans Pro, and as wide in Nobile as in Ubuntu: those two are scaled by a line height of their own.

## Fonts of a game's own

A `FontFace` whose family is an asset of the game's, `rbxassetid://123`, is drawn in that family once it has come; until then, and for good if it cannot be had, in Source Sans. The pack holds a family as lines of text, which the packager makes of the family's JSON:

```text
placewright-font-family 1
face 400 normal rbxassetid://124
face 700 italic rbxassetid://125
```

`Fonts::take_wanted` names the family first, then the font file of each face that text needs. The face is chosen as for our own families: the nearest weight, of the right style where there is one. An id that is a font file itself is a family of that one face. **Proposed:** the JSON's shape (`faces`, each with `weight`, `style` and `assetId`), which no public page gives; see [to verify](to-verify.md), 431.

## Dependencies

`skrifa` 0.49 reads fonts (MIT or Apache-2.0), `harfrust` 0.15 shapes (MIT), `ab_glyph_rasterizer` 0.1 fills outlines (Apache-2.0), `unicode-bidi` 0.3 and `unicode-segmentation` 1 (MIT or Apache-2.0). All are pure Rust and are in the build through `egui` already.

## Not built

- Chinese, Japanese, Korean, Arabic, Thai and emoji: no font held has them.
- A bold made up for a family with one weight.

## Looking at it

`PLACEWRIGHT_TEXT_PNG=<file> cargo test --release -p placewright-text -- --ignored` draws every family, several sizes and rich text to a PNG, and prints how long a layout takes.
