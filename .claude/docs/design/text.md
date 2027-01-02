# Text

Part of the [headless core design](../core-design.md): `crates/text`, which holds fonts, reads rich text, lays out lines, places carets and draws glyphs as coverage. It is client-safe and draws nothing on the screen itself.

**Proposed:** everything in this doc. It is built and tested, and waits on the owner.

## The interface

| Part | Does |
|---|---|
| `Face` | A family's address, a weight and whether it is italic, as a place's `Font` value has them. `Face::from_legacy` gives the face an `Enum.Font` item stands for, `Face::from_name` a family's by its name |
| `Fonts::layout(&Request)` | Lays out text, for a display with `pixels` window pixels to a pixel of the interface, and gives a `TextLayout`: its size (`TextBounds`), the text size used, whether it fits, the content without tags, the lines, glyphs and rectangles |
| `Fonts::raster(&GlyphKey)` | One glyph as coverage. It keeps nothing: the caller keeps pictures by their key |
| `GlyphKey::stroked(width)`, `joined(join)`, `blurred(deviation)` | The same glyph grown outwards with round, bevelled or mitred corners, or blurred, to be drawn beneath it |
| `TextLayout::caret(offset)`, `offset_at(x, y)` | Where a caret stands before a byte of the content, and the place nearest to a point |
| `Fonts::take_wanted`, `supply`, `refuse`, `generation` | [Getting fonts](#fonts-in-the-pack) |
| `Fonts::find_system_fonts_with`, `draw_text_with`, `set_language`, `expect_fallback` | [Characters our fonts lack](#characters-our-fonts-lack) |

Places are in pixels from the box's top left, with the alignment applied. A glyph's pen is on a whole pixel both ways, and the quarter of a pixel it is off by sideways is in its key, so text is sharp when its box is drawn on whole pixels at one to one. Coverage is straight, with no gamma and no hinting.

## Lines

- **Size.** A text size is a line's height in pixels, as Roblox documents `TextSize`. The font is scaled so that its ascent, descent and line gap together are that height, in window pixels: the letters are drawn at the whole window pixel above the size, `floor(size × scale) + 1`, while the line stays as tall as the size. Text is therefore a little narrower or wider at another display scale, as in Studio.
- **`TextBounds`** is in whole pixels, rounded up. Each letter's advance is a whole 64th of a window pixel, rounded down.
- **`LegacyArial`**, `Enum.Font.Legacy`, is drawn one and a half times its size, but for `TextScaled` text.
- **Line height** scales the distance between lines: the first line is as tall as the text size whatever it is.
- **Wrapping** breaks at spaces, and between Chinese, Japanese and Korean characters but for the marks that stay with one. Thai, Lao, Khmer and Burmese break [between words](#words-with-no-spaces), and Tibetan and Ethiopic after the mark that ends one. A word longer than a line is split, but never within a letter and what is written on it or under it. Spaces count in a line's width at its start and end, but not where the line was broken at them. As documented, a line that would be below the box is left out; the first line always shows.
- **`TextScaled`** wraps, also where a style sheet sets it alone ([otherwise `TextWrapped` is set with it](values-and-class-data.md#linked-properties)), and takes the largest whole size at which the text is within the box with no word split; the least size when none is.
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

## Characters our fonts lack

No font of ours has Chinese, Japanese, Korean, Arabic, Thai or most other scripts, and none is shipped for them: a set would add 15 to 40 MB to every game. A character the text's own font lacks is drawn with the first of these that has it, as Roblox falls back to other fonts:

1. a [fallback font of the game's own](#a-games-own-fallback-fonts), if its project names any;
2. one of our fonts: one that is held, else Arimo, which is fetched, for Greek, Cyrillic, Hebrew and symbols;
3. a font of the player's own system;
4. Kalam, for Devanagari. It looks handwritten, so the system's font goes before it;
5. nothing: the font's empty box shows.

So such text looks a little different from one device to another. **Proposed:** this order.

| Where | How the system's font is used |
|---|---|
| Windows | `placewright-native` asks DirectWrite which font it falls back to, for the character, language, weight and style, or else takes any installed font that has it |
| Android | The same, asked of the system's font matcher (`AFontMatcher`) |
| Linux | The same, asked of fontconfig by its program `fc-match`. Without it there is none |
| A browser | No page can read the system's fonts, so the browser draws the words on a canvas that is never shown, and `crates/browser/src/words.rs` takes them from there as coverage |
| A server | None, as for every other font |

**On a computer or a phone.** The system is asked on a thread of its own, which starts with the first character that needs it. It is asked for one character of a script at a time, as the font that comes is likely to have the rest. Until it answers, the text is `pending`: its room is kept and no box is drawn. The file is mapped where it is, its face chosen by the index the system gives, and shaped and drawn as ours are. Nothing of it is kept, copied or sent. Measured on Windows for a line in each of 26 scripts: about 2 ms from asking to drawn, 1 to 3 ms of it in a frame, and 8 MB of memory for them all.

**In a browser.** A word of a script whose letters join, such as Arabic, is drawn as one picture, and other text a character at a time with what is written on it. The browser measures each letter's end, for the caret. `MaxVisibleGraphemes` shows such a word whole with its first letter. Nothing is downloaded, and nothing more is on the host. The other way was open fonts cut in small files on the game's host: for Chinese, Japanese and Korean alone, in one weight, 9.5 MB on the host, and 100 KB fetched for a short Japanese sentence or 52 KB for a Korean one. A browser set to hide what it runs on gives noise for what is read from a canvas. There the words are empty boxes.

**What each system has.** By their makers' lists, a plain Windows 10 or 11 with no language pack, and Android from version 10, have fonts for: Chinese in both ways of writing, Japanese, Korean, Arabic with Persian and Urdu, Hebrew, Thai, Lao, Khmer, Burmese, Devanagari, Bengali, Tamil, Telugu, Kannada, Malayalam, Gujarati, Gurmukhi, Odia, Sinhala, Tibetan, Georgian, Armenian and Ethiopic. Latin with Vietnamese, Cyrillic and Greek are ours. A Linux machine has what its owner installed.

**Size and line.** The letters' em is the height they are drawn at divided by 1.48 for Chinese, Japanese and Korean and by 1.368 for the rest, whatever font the system has, as measured in Studio. The line and its baseline stay those of the text's own font, so a fallback moves nothing. A weight of 600 or more, and an italic, are made up where the system's font has none, as for [our own](#the-families).

**Which Chinese characters.** Chinese, Japanese and Korean share characters that each draws in its own way. The font is that of the nearest kana, hangul or bopomofo on the line; with none, of the player's system language; else Simplified Chinese. **Proposed.**

### Words with no spaces

Thai, Lao, Khmer and Burmese put no space between words, and Studio was seen to break Thai lines between them. Outside a browser `icu_segmenter` tells words apart with a small model for each, 309 KB in the program. In a browser its own `Intl.Segmenter` does; one without it splits such a line at any letter.

### A game's own fallback fonts

A developer who wants one look on every device names font files as [`fallback-fonts`](../packager.md#the-project-file) in the project file. The packager puts each in the client's pack as `placewright://fonts/fallback/<number>`, and a list of the characters each has as `placewright://fonts/fallback`. The list is asked for when text first lacks a character, and then the one font that has it. The pack grows by the files named: a whole Japanese font is several megabytes.

## The families

Every family of Roblox's public reference for `Font`, with the weights its samples there show, and three names that only older places use. That reference shows no italic, but `Enum.Font.SourceSansItalic` is one. Tests check that each family and each item of `Enum.Font` in the reflection database has its font here by name. A family not in the table is drawn as `SourceSansPro`.

"Exact" is the font of that name from its public source. A substitute stands for a font that is under neither the OFL nor the Apache licence, or whose licence could not be found, and was chosen by comparing Roblox's published sample with open fonts for width and shape. Each substitute is **Proposed**.

Weights are the lightest to the heaviest of a file with every weight between, or a list of single ones. A face takes the nearest. An italic of a family with no italic file is slanted by 12 degrees. A weight of 600 or more in a family whose heaviest file is lighter than 600 is made up: the outline is grown by a 24th of the letters' size in all, up and to the right, and no letter takes more room.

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

## Emoji

No font of ours has emoji, and none is shipped: a phone's own are its maker's, or Google's. Where the host gives `Fonts` something that draws them (`DrawEmoji`), an emoji is drawn by the system, in the system's own look. On Android that is the app's activity (`Emoji.java`), which has the system draw one on a bitmap, as it would in any app's words; no font file is opened. Elsewhere nothing draws them, and an emoji is an empty box.

- **What one is.** A character Unicode shows as a picture by itself, or any that is followed by U+FE0F or a keycap, with all that is joined to it: a colour of skin, a family, a flag. It is one stop for the caret. One the system lacks is left to the fonts. A character shown as text unless it is asked for in colour, such as a bare U+2764, is the fonts' too.
- **Its size** is the height of the line of the words' own font, and as wide, so a line with one is no taller.
- **Its look.** Its own colours, faded by `TextTransparency` and by a gradient. It has no stroke and no shadow, and rich text's colours and slant leave it as it is. **Proposed:** see [to verify](to-verify.md), 555.
- **As an image.** Each is an image of its own for the renderer, drawn at 32, 64, 128 or 256 pixels a side, by the largest it has been shown at.

## Dependencies

`skrifa` 0.49 reads fonts (MIT or Apache-2.0), `harfrust` 0.15 shapes (MIT), `ab_glyph_rasterizer` 0.1 fills outlines (Apache-2.0), `unicode-bidi` 0.3 and `unicode-segmentation` 1 (MIT or Apache-2.0). All are pure Rust and are in the build through `egui` already. `icu_segmenter` 2 (Unicode-3.0) is linked outside the browser alone. `placewright-native` maps the system's fonts with `memmap2` (MIT or Apache-2.0) and asks for them through `windows` or `ndk-sys` (both MIT or Apache-2.0), all in the build already.

## Not built

- [Emoji](#emoji) elsewhere than on Android.

## Looking at it

`PLACEWRIGHT_TEXT_PNG=<file> cargo test --release -p placewright-text -- --ignored` draws every family, several sizes and rich text to a PNG, and prints how long a layout takes.
