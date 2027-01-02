# Uploading assets to Roblox

Part of the [headless core design](../core-design.md): a project's assets on Roblox, and the ids they have there. Why it is so is in [the editor's plan](../editor.md#assets-and-roblox). No part of a game we build needs any of it.

## The record

`assets.lock.toml`, beside `placewright.toml` and in git, is what was uploaded, to whom, and the id it was given. `placewright_native::asset_lock` reads and writes it.

```toml
version = 1

[[asset]]
file = "images/door.png"   # its path in the assets folder
to = "group 42"            # or "user 7": who owns it on Roblox
kind = "Image"
sha256 = "9f86d0…"         # of the file that was sent
id = 123456789012345
was = [123456789012001]    # the ids it had before, where it had any
```

| Field | Is there when |
|---|---|
| `from` | Another file was sent in its place: the MP4 of a WebM, the FBX of a mesh file |
| `model` | The id is that of a mesh in this uploaded model |
| `reviewing` | Roblox was still looking at it when last asked |

A file on its way is an `[[attempt]]` with the same first fields, and `operation`, the name Roblox gives the upload under way, or `refused`, with why. One with neither was being sent.

- **Entries are in the order of their files,** each on lines of its own, so that two people who upload different files seldom change the same lines.
- **It is written whole:** a copy is on the disk before it takes the old one's place.
- **A record that cannot be read is an error** and is never written over, as one with a conflict git left in it.
- **It finds files by id too.** Where the source names an asset by an id the file was given, now or before, a build and a place played from its source take the file, unless another is named for that id.

**Proposed:** the form of the file.

A file whose upload is under way may also have `model` in place of `operation`: it became that model, and the id of the mesh in it is yet to be read.

## The library

`placewright-upload` looks at the files and sends them. The requests are in `placewright-download`, whose `OpenCloud` is its `Uploader`, and the developer's keys are kept by `placewright_download::keys`, for the wizard, the command and the editor alike.

```rust
let items = items(&files, &lock, to, &mut sums);   // where each file stands with an owner
items[0].state;                                    // in words by Display
items[0].sends;                                    // what would be sent, or why nothing can be
counts(&chosen);                                   // the limits it counts against, in words
let uploading = start(Job { .. }, service, Pace::default());   // or `run`, which waits
uploading.poll();                                  // events; the last is `Ended` with a `Summary`
let ids = Ids::of(&files, &lock, Some(to), &mut sums);
naming::in_tree(&mut tree, &|at, form| ids.turn(at, form));   // ids for paths, and what was left
```

Nothing is asked and nothing is shown there: a caller says what would be sent, and sends when it is told to. `Sums` keeps what each file held, so that looking again reads only what changed. A file named for its id is on Roblox already and is not among the items.

| State | When |
|---|---|
| `NotUploaded` | The owner has nothing of it |
| `Uploaded` | The owner has it as it is here; `reviewing` while Roblox was still looking at it |
| `Changed` | The owner has what it held before |
| `Waiting` | It was sent, and what came of it is not known |
| `MayHaveArrived` | It was on its way when the program or the connection was lost |
| `Refused` | Roblox refused what it holds now, with why |
| `NotTaken` | Roblox takes no such file, with what would do |

## Sending

Files go one after another, then each operation is asked after, 10 times at most, with a wait that doubles from 1 second to 60. What is not done by then is asked after by the next run, which needs nothing chosen for that.

- **No file is sent twice.** An attempt is in the record before the file is sent, and the operation's name as soon as it comes. So a run stopped at any moment is taken up where it was. Only the file that was on its way at that moment is in doubt, as the service has no way to ask whether it came: it is `MayHaveArrived`, and is left until the developer gives its id (`known`) or has it sent anew (`anew`). An id given is taken only if the service says that the asset is the owner's.
- **An upload that may have been lost ends the run,** as the next would be in doubt too.
- **A file that holds what another does** gets that one's id and is not sent. So does one that was moved by hand.
- **One upload at a time for a project on a computer:** a file in `.placewright/` is locked while it runs, which the system lets go of however the program ends. That folder has an ignore file of its own, so git leaves it alone.
- **Nothing that costs is agreed to:** `expectedPrice`, the most an upload may cost in Robux, is always 0.
- **The keys are tried in turn,** the one that worked last first. Without a key a run with nothing to send still ends well, and asks the service nothing.
- **A refusal of the file is kept in the record,** and it is not sent again until it is changed or asked for. One that every file would meet, as of a key, a limit or the connection, ends the run and is of no file. That an answer of status 400 is about a limit is told by its words, such as `quota`.
- **The key** is in the `x-api-key` header alone, over HTTPS to one address, which no redirect changes. It is taken out of what the service says before that is shown or kept. Each request has the name `PlaceWright/<version>` and nothing of the person or the computer.
- **What is told of a file** is its name without its ending, at most 50 characters, as both the name and the description.

| File | Sent as |
|---|---|
| PNG, JPEG, BMP, TGA | `Image`, as it is. 8000 pixels a side or more is refused here |
| GIF, WebP | `Image`, made a PNG |
| MP3, Ogg, WAV, FLAC | `Audio`. Over 7 minutes is refused here |
| MP4, MOV | `Video`. Its length is not looked at |
| WebM | The MP4 or MOV of its name beside it. With none it is not taken |
| Mesh file | The FBX, glTF or GLB of its name beside it, as a `Model`, which is then downloaded and the id of its one mesh read. That needs the scope `legacy-asset:manage` too. A changed FBX is given to the same model |
| A model file that is an animation | `Animation`, with a new id for a changed one |
| Any other model file, a font, KTX and DDS | Not taken |

The hash is of the file in the folder, so a GIF's is not that of the PNG made of it, and a mesh file's is that of its FBX.

**Proposed:** all of this section but that no file is sent twice, no fee is agreed to and no key is kept or shown.

## The ids in place of the paths

- **In an exported place** `placewright-cli export` puts them, and the source files stay as they are. Told on standard error and left: a path that a script puts together, one in the middle of a longer text, and a file with no id. A file changed since its upload goes by the id it has, and is told of (**Proposed**).
- **In the source files** `placewright-cli assets write-ids` puts them, for a team that syncs its folders with Studio. The game finds the files by the record from then on, so it must be kept. A file changed and uploaded again then has a new id, and the source names the old one until it is changed by hand.
- **Whose ids:** those of the one owner the project has uploaded to, or of the one given.

## What the documentation does not say

The [guide](https://create.roblox.com/docs/cloud/guides/usage-assets) and the [reference](https://create.roblox.com/docs/cloud/reference/features/assets) leave these open, and what is done about each is:

| Open | Here |
|---|---|
| How many requests a minute are taken | One at a time. An answer of 429 is waited out for as long as it asks, up to a minute, three times |
| How long an operation can be asked about | One that is no longer known is told of, and stays as it is |
| Whether a file that was sent can be looked for | It is left to the developer |
| How long a name may be, and whether the description may be empty | 50 characters, and it is not |
| What is said when the month's sounds are used up | Told of by its words |
| Whether an asset still being looked at can be used | Its id is used |
| How large a video may be: 20 MB as any file, or 3.75 GB | 20 MB |
| Whether an animation can be given new content | It gets a new id |
| Whether the id of a mesh in an uploaded model can be used alone | It is used |
| Whether a sound or a mesh must be allowed for each game | Nothing is done about it |

What only the service can show is [to verify](to-verify.md), with the steps.
