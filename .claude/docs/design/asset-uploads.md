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
