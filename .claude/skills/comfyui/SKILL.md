---
name: comfyui
description: Generate images with a ComfyUI server - Qwen Image or Flux 2 with reference images, Flux for plain text-to-image. Use when asked for images from ComfyUI or Flux, for painted textures such as the sky's clouds, for concept art, or to see which image models are installed. Costs nothing on a local GPU.
---

# Generating images with ComfyUI

[scripts/comfy-gen.mjs](../../../scripts/comfy-gen.mjs) builds an API workflow from a preset, queues it on a
ComfyUI server, waits, and saves each image with a `.json` holding the prompt, seed, references and settings.
On a local GPU it costs only time, so iterate freely.

## Settings for this machine

The scripts talk to `http://127.0.0.1:8188`, ComfyUI's default. Anything particular to one machine belongs in
`CLAUDE.local.md` at the repo root, which is git-ignored and loaded automatically: the server address if it is
not the default (set it as `COMFY_HOST` when running the scripts), where ComfyUI is installed, the preferred
model, and a folder for review copies. Never write those details into this skill, a script or a doc. If
`CLAUDE.local.md` says nothing about ComfyUI, use the defaults here.

## 1. Check the server is up

```
node scripts/comfy-gen.mjs --list-models
```

If it cannot connect, ComfyUI is not running: ask the person to start it. Do not start it yourself.

## 2. Pick the model

`--list-models` prints two things:

- **Presets** the script can run, each marked `[ready]` or `[MISSING: <files>]`.
- **Every image model file installed** (`diffusion_models`, `checkpoints`, `loras`).

If `CLAUDE.local.md` names a preferred model and it is `[ready]`, use it. Otherwise ask with
`AskUserQuestion` before generating: offer the `[ready]` presets, the best fit first and marked
`(Recommended)`, with a line on what each is good for. Once a model is picked for a job, keep using it for
that job.

| Preset | Good for | Reference images |
|---|---|---|
| `qwen21` | Style-matched images from references; the fastest | up to 16 |
| `flux2` | The same job, a second opinion on a look | up to about 6 |
| `flux3` | Text only, distilled, few steps | no |
| `flux1` | Plain text-to-image | no |

A model larger than the card's memory still runs: ComfyUI moves part of it to system memory and each step
is slower. That is expected, not a fault.

`qwen21` runs at `cfg` 1 (`--guidance` sets it) and takes an optional `--negative` prompt.

## 3. Write the prompt

Put long prompts in a file in the scratchpad and pass `--prompt-file`.

- **Name the subject, its size and the view.**
- **Keep the presentation constant across a set**: the same background, lighting and camera words in every
  prompt, so only the subject changes. Write a shared style block once and append the per-image part.
- With reference images, say the references are the style, then name the traits that matter anyway. The
  words steer; the references anchor.
- **This project's clean-room rule applies.** Describe the picture in plain words. Never pass an image owned
  by Roblox, or any image we do not own, as a reference, and never name a Roblox asset in a prompt. The
  result must also follow [asset-brief.md](../../docs/asset-brief.md): size, format, tiling and colour.

## 4. Run it

```
node scripts/comfy-gen.mjs --model <preset> --prompt-file <p.txt> \
  [--ref <img1> --ref <img2>] \
  --out target/comfy/<topic> --name <slug> [--count 2] [--seed 2] \
  [--width 1024 --height 1024] [--steps N] [--guidance N] [--negative "..."]
```

- Images land only in `--out`, as `<name>-<seed>.png` with a matching `.json`. The graph ends in a preview
  node, so ComfyUI keeps no copy. Seeds count up from `--seed` (random if left out), so any image can be run
  again exactly from its `.json`.
- Use `target/comfy/<topic>`, which is git-ignored. An image enters `assets/` only once it is chosen, with
  its `.json` kept in `assets/source/`.
- For a set that compares variants, give each variant the same `--seed` so the compositions line up.
- **Seed 1 with a single reference image can return a copy of the reference** (seen with `qwen21`). Start a
  single-reference run at `--seed 2` or later.
- **References copy layout as well as style.** When the subject's shape differs from the references, pass
  one reference and state the form bluntly. With no references the style drifts toward photoreal.
- Width and height are multiples of 16.
- A run takes minutes, so start long batches in the background and keep working.

## 5. Show the result

`Read` each image to look at it first and drop any that plainly miss the brief (wrong style, text in the
image, seams where it must tile). Show the survivors, name each file path, and say in a line what each
does.

## Adding a preset for another model

ComfyUI ships workflow templates as JSON in its `comfyui_workflow_templates_json` Python package; open the
model's template to copy its node wiring and settings. Confirm each node's input names with
`GET /object_info/<NodeType>`. Then add an entry to `PRESETS` in `scripts/comfy-gen.mjs`: the files it needs
(so `--list-models` can mark it ready), its defaults, whether it takes references, and a `build` function
returning the API graph. Name the output node `save`; the script downloads that node's images.

Request: $ARGUMENTS
