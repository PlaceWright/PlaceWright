# Localisation

Part of the [headless core design](../core-design.md): `LocalizationService`, `LocalizationTable`, `Translator` and the interface's words in the player's language, in `script/src/localization/`. Every member is in [features/services.md](../features/services.md#localisation).

## Tables

What a table holds is its `Contents` property, JSON as a place file stores it: `[{"key", "context", "examples", "source", "values": {"de": "..."}}]`, with no field that is empty. It is saved, cloned and replicated as any property is. A script reads and changes it through the methods alone; each writes the property whole, and none fires `Changed`, as in Studio. What was read of it is kept until it changes.

A locale's id is lower case with hyphens. A value is found for a locale by:

1. the id itself;
2. the language alone, then the language in its own country (`es`, `es-es`), then the first there is of the language. Chinese goes by its script: `zh-cn` with `zh-hans`, `zh-tw` with `zh-hant` and `zh-hk`;
3. the entry's `Source`, if the locale is of the language of the table's `SourceLocaleId`.

## Translators

A translator looks in a table and the tables it is in, or, from the service, in every table under `LocalizationService`: each child in order, what is in it first. It looks when it is asked, so it sees what changes. One made for a player follows `Player.LocaleId`.

- `FormatByKey(key, arguments)` finds the first table that has the key.
- `Translate(context, text)` finds an entry by its source. Of several, the one whose `Context` shares the most names with the end of the instance's full name counts, then one that has a context, then the later. A source with parameters matches a text that has something in their places, and gives those to the translation. A text in no table is given back.

A parameter is `{1}`, `{Name}` or `{Name:how}`. The ways are `int`, `num`, `fixed`, `hex`, `datetime` and its shorter forms, `translate`, and the others of the public guide, each with the separators of the language. They are in `format.rs`, each with a test against what Studio gave.

## The interface

Before a frame's layout, `follow_interface` compares the player's locale and each table's contents with the last frame's. If anything differs it gives the interface a new `placewright_gui::Translation` and all words are looked for again; otherwise only those of objects that changed are. So a game with no table costs a comparison a frame.

An object is translated where it and all it is in have `AutoLocalize`. The nearest `RootLocalizationTable` and the tables above it come first, then the service's. A text box has its placeholder translated and never what is typed. `Text` stays as the script set it; `LocalizedText`, `ContentText`, `TextBounds` and the layout go by the translation.

## The player's language

The player's program reads the system's locale (`GetUserDefaultLocaleName` on Windows, `LC_ALL`, `LC_MESSAGES` or `LANG` elsewhere, `navigator.language` in a browser), or takes `--locale`. A hidden run without the flag is `en-us`. The client sends it in its [join](client-and-server.md#the-messages), so the server knows it before `PlayerAdded` fires.

- `SystemLocaleId` is the system's.
- `RobloxLocaleId` and `Player.LocaleId` are the one Roblox shows for that language: `en-us` for every English, `es-es` and `es-mx`, `pt-br`, `fr-fr` and `fr-ca`, `zh-cn` and `zh-tw`, and so on (**Proposed**, as Roblox lists no rule). A language not listed is as the system has it.
- `GetCountryRegionForPlayerAsync` is the country of the system's locale, or `XX`. Roblox goes by the player's address; there is no service here to ask (**Proposed**).

It is the client's word. Nothing the server decides may rest on it.

## A game's translations

On Roblox a game's translations are kept on the site and are a table that comes after the place's own. `translations = "words.csv"` under `[game]` in the [project file](../packager.md) stands in for it (**Proposed**): the CSV the site's localisation page exports, with a line for each entry, the columns `Key`, `Context`, `Example` and `Source`, and one for each locale. The packager puts it in every place as a `LocalizationTable` named `Translations`, last under `LocalizationService`. Nothing translates a text that is in no table: automatic translation is the platform's.
