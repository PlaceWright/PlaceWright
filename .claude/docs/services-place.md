# The services place

`fixtures/places/16-services/Services.rbxlx` is the Baseplate with a list of buttons at the left, each of which tries a [service](features/services.md) and shows what it answers beside it. Beside it are its project file, `translations.csv` with one more text for a packaged game, and `words.txt`, a list for the [text filter](design/web-services.md#filtering).

```
placewright-player fixtures/places/16-services/Services.rbxlx --locale de-at --text-filter fixtures/places/16-services/words.txt
```

The place has no chat window, which would be over the buttons.

The buttons' words are in a `LocalizationTable` in German, Spanish and French; with another locale they are English.

| Button | Demonstrates |
|---|---|
| Send a notification | `SetCore("SendNotification")` with two buttons and a callback |
| Switch the top bar | `SetCore("TopbarEnabled")` |
| Hear the menu's Reset | `SetCore("ResetButtonCallback")`; then press Reset in the core menu |
| Tell my language | The locales, the country, `FormatByKey` and `Translate` |
| Filter a text | `FilterStringAsync`: the word `rude` is hidden with the list given |
| Measure a text | `GetTextBoundsAsync` and `GetFamilyInfoAsync` |
| Write and read JSON | `JSONEncode`, `JSONDecode`, `UrlEncode`, `GenerateGUID` |
| Ask the web | `RequestAsync` to `https://example.com/`, by the server |
| Preload what is here | `PreloadAsync` of the workspace and an asset that does not exist |
| Drop some debris | `Debris:AddItem` |
| Call five times a second | `RunService:BindToSimulation` at 5 a second |
| Count in a data store | `UpdateAsync`, kept from one run to the next |
| Rank in a memory store | A sorted map |
| Send a message to all servers | `MessagingService` |

In Studio the data store, the memory store and messages need a published place, and the filter shows every text as it is.

`crates/player/src/tests/services_place.rs` joins the place, presses each button and checks what it says.
