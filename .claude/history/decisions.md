# Decision log

A record of when things were decided. This is not guidance: the docs in `.claude/docs/` say how things are now. Newest entries go at the bottom. One line each.

## 2026-12-18

- Version 1 scope set: default Baseplate only; own engine in Rust; Windows and browser clients; Linux and Windows servers; tiers 1 to 3 built, platform tier designed for only; place files as the only input; guest key-pair login; no account recovery; own original default rig; open core under MPL-2.0 with a contributor agreement, to be confirmed in the legal review; "PlaceWright" as a working name; repo private until the legal review.
- Account model: the user id is a coordinator record, a guest key is one credential on it, and saved data is keyed on the user id.
- Version 1 includes the full client and server split.
- The default control, camera and animation code is written as Luau scripts against our own API, not as native Rust.
- Output modes single player, client and server confirmed. Host and play left proposed.
- One codebase for four tiers confirmed as a goal. The role breakdown left proposed.
- Rapier chosen for physics. Other library choices left proposed.
- A legal review is required before the first public commit, before outside contributions, and before asset download is built.
- PlaceWright grows by a ladder of more advanced places. The rungs left proposed.
- Not building on Gargantuan.
- Prior art checked by web search.
- Roadmap written, as a proposal.
- The roadmap's recommendation to ask the lawyer one question early was dropped; that question stays in the full legal review.
- Each player's client simulates their own character (client-owned), as on Roblox.
- Open design choices follow Roblox's behaviour by default.
- Docs are kept lean: no dates or "decided" labels in them; what a doc states is decided unless marked Proposed; dates and logs go in `.claude/history/`.
