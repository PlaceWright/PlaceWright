# Joining files

Part of the [headless core design](../core-design.md): joining three versions of a file of instances, the one two sides began from and what each made of it. What it is for is in [git in the editor](../editor.md#git-in-the-editor). Terrain inside such a file is joined as [terrain](terrain.md#joining-three-versions) is.

It is `merge` in `placewright-project`, and `placewright-cli merge-file` with no window. It joins `.model.json`, `.meta.json`, `.project.json`, `.rbxm` and `.rbxmx`, and place files too. A `.jsonc` is refused, as our writer refuses it.

## The interface

```rust
let mut merge = merge(path, [common, ours, theirs], &classes)?;   // the path gives the kind
for question in merge.questions() { println!("{question}") }      // one line, in plain words
merge.answer(0, Side::Theirs);
merge.write(path)?;                                               // an error while any is open
```

| Call | Gives |
|---|---|
| `questions()` | Each [`Question`](#what-is-asked): the instance's path in the file and its class, `what` is asked about, the three `values`, where the instance is `at` in each version, as a `Source` tells it, and the `answer` |
| `answer(index, side)`, `open()` | An answer, which may be given again, and how many questions have none |
| `instances(unanswered)` | The joined tree by the answers so far, each instance with its parent and its place in each version, so that what is drawn can be told apart. What has no answer is as in the version named |
| `preview(unanswered)` | The joined file in the same way, to be read and shown |
| `file()`, `write(to)` | The joined file, once nothing is open. `write` leaves a file alone that is so already |
| `moved_slots()`, `borders()` | What to tell the person of a terrain: slots that got another number, and where the two sides' ground meets |

A version with no bytes is for a file that was not there: two sides that each added a file are joined as additions to nothing.

An answer can add a question at the end of the list, so the list is read again after each.

## Which instances are one

**Proposed.** Each side is matched with the common version by itself, in this order. What is matched by one step is not looked at by the next.

1. **Ids.** `id`, `Rojo_Id` and `UniqueId`, where both have one and no two in a file have the same.
2. **The top.** The one instance at the top of a file is the same one, whatever it is called.
3. **Name and class,** from the top down, among the children of two that are one. Several that share both are matched by being the same in all, then the same but for what is in them, then by how much is alike, then by order. One that is little alike and is found whole in another place waits for the next steps.
4. **Moved:** the same in all, somewhere else in the file.
5. **Renamed:** of one class in one parent, with at least half of what is stated alike.
6. **Moved and changed,** and then **renamed and changed**, by the same measure.

What is left was deleted, or added. So an instance that was moved and changed in most things at once, and has no id, is taken as one deleted and another added. Nothing is lost by it, and if the other side changed that instance it is asked about.

- **Added on both sides:** one instance if they have the same id or are the same in all, and two otherwise, even if they share a name.
- **Another class** is another instance, but for the top, a node of a project file, and two with one id.
- **A node of a `.project.json`** is its place in the tree, by its name, since Rojo knows it so.

## What is asked

A thing that one side changed is that side's, and one both changed alike is what both made it. It is asked about when:

- **Both changed one property, attribute, field or name** differently. Views of one value, as `Position` is of `CFrame`, are one question, and so is all that makes the shape of one union or mesh.
- **Both moved it** to different parents, or each side moved one into the other, which is one question for both.
- **One changed what the other deleted,** or changed or added something in it, or made a new reference to it.
- **One changed the class** and the other anything stated of the instance.
- **Both put the children in another order.** What both only added is ordered by what it is.
- **Terrain:** an [area or a slot](terrain.md#joining-three-versions).
- **Both changed the comments** of a JSON file differently. The answer is the version whose text is written over.

Tags are joined as a set, and never asked about. A `UniqueId` or `HistoryId` is not compared.

**Stated or not.** In JSON a property stated at its default is not the same as one that is not stated, since a project may be [laid over a world](project-folders.md#a-world-in-a-place-file). In a model file it is, as such a file may state every property.

**References** lead to the same instance after the join, wherever it went. One that needs an `id` the join would have lost gets it back. One to an instance that is deleted by an answer is dropped.

**Swapping the sides** and mirroring the answers gives the same tree, but for the numbers of moved terrain slots and the text a JSON file is written over.

## How it is written

- **Where only one side changed the file,** its bytes are taken. Where theirs changed nothing that ours has not, ours stays byte for byte.
- **JSON** is ours with edits, as [a change is written back](project-folders.md#writing-a-change-back): only the lines the join changed differ. A comment beside something the join takes out can go with it.
- **A `.rbxm`, a `.rbxmx` or a place file** is written anew once both sides changed it. So an XML file that Studio saved can differ from ours in more lines than the join changed, though not in what it holds.

## As a merge driver

`placewright-cli merge-file [--path <name>] <common> <ours> <theirs>` writes over ours and ends with 0 if nothing is asked. Otherwise it ends with 1, ours is not touched, and each question is said on standard error. Git takes that for a conflict, and keeps all three versions for who settles it. Git's temporary files have names without an ending, so `--path %P` tells the kind. How a developer sets it up is on [the site](../../../docs/src/command-line.md#merge-worlds-in-git).

Git runs it for a rebase as well, where "ours" is the branch rebased onto.
