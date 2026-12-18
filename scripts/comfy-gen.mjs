// Generate images through a ComfyUI server (see .claude/skills/comfyui/SKILL.md).
//
//   node scripts/comfy-gen.mjs --list-models
//   node scripts/comfy-gen.mjs --model qwen21 --prompt-file p.txt --ref a.png --ref b.png \
//        --out target/comfy/sky --name clouds [--count 2] [--seed 1] [--width 1024 --height 1024]
//        [--steps 20] [--guidance 4] [--negative "..."]
//
// Builds an API-format workflow from a preset, queues it, waits and downloads every image to --out,
// with a .json beside each one holding the prompt, seed, refs and settings to reproduce it.
// The graph ends in a PreviewImage (ComfyUI temp), so --out is the only place an image is kept.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { download, getJson, queuePrompt, uploadImage, waitFor } from "./comfy-api.mjs";

// Each preset names the model files it needs (checked before queueing) and builds the graph.
const PRESETS = {
	qwen21: {
		label: "Qwen Image 2.1 (int8), up to 16 reference images; fastest",
		files: {
			diffusion_models: ["qwen_image_2.1_int8_convrot.safetensors"],
			text_encoders: ["qwen3vl_8b_int8_convrot.safetensors"],
			vae: ["qwen_image_2.1_vae_bf16.safetensors"],
		},
		// "guidance" is the KSampler cfg for this model; the template runs it at 1.
		defaults: { steps: 25, guidance: 1, width: 1024, height: 1024 },
		refs: true,
		build: buildQwen21,
	},
	flux2: {
		label: "Flux 2 dev (fp8), up to ~6 reference images",
		files: {
			diffusion_models: ["flux2_dev_fp8mixed.safetensors"],
			text_encoders: ["mistral_3_small_flux2_fp8.safetensors"],
			vae: ["flux2-vae.safetensors"],
		},
		defaults: { steps: 20, guidance: 4, width: 1024, height: 1024 },
		refs: true,
		build: buildFlux2,
	},
	flux3: {
		label: "Flux 3 Image Klein (distilled, bf16), text only; 16 steps",
		files: {
			diffusion_models: ["flux3-image-klein-bf16.safetensors"],
			text_encoders: ["qwen3vl_4b_bf16.safetensors"],
			vae: ["flux2-vae.safetensors"],
		},
		// The distilled model runs at cfg 1 (the template's setting), so --negative has no effect.
		defaults: { steps: 16, guidance: 1, width: 1024, height: 1024 },
		refs: false,
		build: buildFlux3,
	},
	flux1: {
		label: "Flux 1 dev (text only, no reference images)",
		files: {
			diffusion_models: ["flux1-dev.safetensors"],
			text_encoders: ["clip_l.safetensors", "t5xxl_fp16.safetensors"],
			vae: ["ae.safetensors"],
		},
		defaults: { steps: 20, guidance: 3.5, width: 1024, height: 1024 },
		refs: false,
		build: buildFlux1,
	},
};

function parseArgs(argv) {
	const args = { ref: [] };
	for (let i = 0; i < argv.length; i++) {
		const key = argv[i].replace(/^--/, "");
		if (key === "list-models") args.listModels = true;
		else if (key === "ref") args.ref.push(argv[++i]);
		else args[key] = argv[++i];
	}
	return args;
}

async function listModels() {
	const folders = ["diffusion_models", "checkpoints", "text_encoders", "vae", "loras"];
	const found = {};
	for (const folder of folders) found[folder] = await getJson(`/models/${folder}`).catch(() => []);
	console.log("Presets this script can run:");
	for (const [id, p] of Object.entries(PRESETS)) {
		const missing = Object.entries(p.files).flatMap(([f, names]) => names.filter((n) => !found[f].includes(n)));
		console.log(
			`  ${id.padEnd(8)} ${p.label}${missing.length ? `  [MISSING: ${missing.join(", ")}]` : "  [ready]"}`,
		);
	}
	console.log("\nImage model files installed (a model without a preset needs one added to scripts/comfy-gen.mjs):");
	for (const folder of ["diffusion_models", "checkpoints", "loras"]) {
		console.log(`  ${folder}:`);
		for (const name of found[folder]) console.log(`    ${name}`);
	}
}

// Qwen Image 2.1: the text encoder reads the reference images itself and splices them into the
// conditioning, so they go straight into its `images` inputs. The prompt enhancer from the template is left
// out: our prompts are written in full.
function buildQwen21(o) {
	const g = {
		unet: {
			class_type: "UNETLoader",
			inputs: { unet_name: "qwen_image_2.1_int8_convrot.safetensors", weight_dtype: "default" },
		},
		cache: { class_type: "QwenImage21Cache", inputs: { model: ["unet", 0], device: "auto", dtype: "default" } },
		clip: {
			class_type: "CLIPLoader",
			inputs: { clip_name: "qwen3vl_8b_int8_convrot.safetensors", type: "qwen_image", device: "default" },
		},
		vae: { class_type: "VAELoader", inputs: { vae_name: "qwen_image_2.1_vae_bf16.safetensors" } },
		text: {
			class_type: "TextEncodeQwenImage21",
			inputs: {
				clip: ["clip", 0],
				vae: ["vae", 0],
				prompt: o.prompt,
				negative_prompt: o.negative,
				resolution: 1024,
			},
		},
		latent: { class_type: "EmptyLatentImage", inputs: { width: o.width, height: o.height, batch_size: 1 } },
		sample: {
			class_type: "KSampler",
			inputs: {
				model: ["cache", 0],
				positive: ["text", 0],
				negative: ["text", 1],
				latent_image: ["latent", 0],
				seed: o.seed,
				steps: o.steps,
				cfg: o.guidance,
				sampler_name: "euler",
				scheduler: "simple",
				denoise: 1,
			},
		},
		decode: { class_type: "VAEDecode", inputs: { samples: ["sample", 0], vae: ["vae", 0] } },
		save: { class_type: "PreviewImage", inputs: { images: ["decode", 0] } },
	};
	o.refNames.forEach((name, i) => {
		g[`ref${i}`] = { class_type: "LoadImage", inputs: { image: name } };
		g.text.inputs[`images.image_${i + 1}`] = [`ref${i}`, 0];
	});
	return g;
}

function buildFlux2(o) {
	const g = {
		unet: {
			class_type: "UNETLoader",
			inputs: { unet_name: "flux2_dev_fp8mixed.safetensors", weight_dtype: "default" },
		},
		clip: {
			class_type: "CLIPLoader",
			inputs: { clip_name: "mistral_3_small_flux2_fp8.safetensors", type: "flux2", device: "default" },
		},
		vae: { class_type: "VAELoader", inputs: { vae_name: "flux2-vae.safetensors" } },
		text: { class_type: "CLIPTextEncode", inputs: { text: o.prompt, clip: ["clip", 0] } },
		guid: { class_type: "FluxGuidance", inputs: { conditioning: ["text", 0], guidance: o.guidance } },
	};
	let cond = ["guid", 0];
	o.refNames.forEach((name, i) => {
		g[`ref${i}_load`] = { class_type: "LoadImage", inputs: { image: name } };
		g[`ref${i}_scale`] = {
			class_type: "ImageScaleToTotalPixels",
			inputs: { image: [`ref${i}_load`, 0], upscale_method: "area", megapixels: 1, resolution_steps: 1 },
		};
		g[`ref${i}_enc`] = { class_type: "VAEEncode", inputs: { pixels: [`ref${i}_scale`, 0], vae: ["vae", 0] } };
		g[`ref${i}`] = { class_type: "ReferenceLatent", inputs: { conditioning: cond, latent: [`ref${i}_enc`, 0] } };
		cond = [`ref${i}`, 0];
	});
	Object.assign(g, {
		guider: { class_type: "BasicGuider", inputs: { model: ["unet", 0], conditioning: cond } },
		noise: { class_type: "RandomNoise", inputs: { noise_seed: o.seed } },
		sampler: { class_type: "KSamplerSelect", inputs: { sampler_name: "euler" } },
		sigmas: { class_type: "Flux2Scheduler", inputs: { steps: o.steps, width: o.width, height: o.height } },
		latent: { class_type: "EmptyFlux2LatentImage", inputs: { width: o.width, height: o.height, batch_size: 1 } },
		sample: {
			class_type: "SamplerCustomAdvanced",
			inputs: {
				noise: ["noise", 0],
				guider: ["guider", 0],
				sampler: ["sampler", 0],
				sigmas: ["sigmas", 0],
				latent_image: ["latent", 0],
			},
		},
		decode: { class_type: "VAEDecode", inputs: { samples: ["sample", 0], vae: ["vae", 0] } },
		save: { class_type: "PreviewImage", inputs: { images: ["decode", 0] } },
	});
	return g;
}

function buildFlux3(o) {
	return {
		unet: {
			class_type: "UNETLoader",
			inputs: { unet_name: "flux3-image-klein-bf16.safetensors", weight_dtype: "default" },
		},
		clip: {
			class_type: "CLIPLoader",
			inputs: { clip_name: "qwen3vl_4b_bf16.safetensors", type: "flux3", device: "default" },
		},
		vae: { class_type: "VAELoader", inputs: { vae_name: "flux2-vae.safetensors" } },
		text: { class_type: "CLIPTextEncode", inputs: { text: o.prompt, clip: ["clip", 0] } },
		neg: { class_type: "CLIPTextEncode", inputs: { text: o.negative ?? "", clip: ["clip", 0] } },
		latent: { class_type: "EmptyFlux2LatentImage", inputs: { width: o.width, height: o.height, batch_size: 1 } },
		sample: {
			class_type: "KSampler",
			inputs: {
				model: ["unet", 0],
				positive: ["text", 0],
				negative: ["neg", 0],
				latent_image: ["latent", 0],
				seed: o.seed,
				steps: o.steps,
				cfg: o.guidance,
				sampler_name: "euler",
				scheduler: "simple",
				denoise: 1,
			},
		},
		decode: { class_type: "VAEDecode", inputs: { samples: ["sample", 0], vae: ["vae", 0] } },
		save: { class_type: "PreviewImage", inputs: { images: ["decode", 0] } },
	};
}

function buildFlux1(o) {
	return {
		unet: { class_type: "UNETLoader", inputs: { unet_name: "flux1-dev.safetensors", weight_dtype: "default" } },
		clip: {
			class_type: "DualCLIPLoader",
			inputs: {
				clip_name1: "clip_l.safetensors",
				clip_name2: "t5xxl_fp16.safetensors",
				type: "flux",
				device: "default",
			},
		},
		vae: { class_type: "VAELoader", inputs: { vae_name: "ae.safetensors" } },
		text: { class_type: "CLIPTextEncode", inputs: { text: o.prompt, clip: ["clip", 0] } },
		guid: { class_type: "FluxGuidance", inputs: { conditioning: ["text", 0], guidance: o.guidance } },
		guider: { class_type: "BasicGuider", inputs: { model: ["unet", 0], conditioning: ["guid", 0] } },
		noise: { class_type: "RandomNoise", inputs: { noise_seed: o.seed } },
		sampler: { class_type: "KSamplerSelect", inputs: { sampler_name: "euler" } },
		sigmas: {
			class_type: "BasicScheduler",
			inputs: { model: ["unet", 0], scheduler: "simple", steps: o.steps, denoise: 1 },
		},
		latent: { class_type: "EmptySD3LatentImage", inputs: { width: o.width, height: o.height, batch_size: 1 } },
		sample: {
			class_type: "SamplerCustomAdvanced",
			inputs: {
				noise: ["noise", 0],
				guider: ["guider", 0],
				sampler: ["sampler", 0],
				sigmas: ["sigmas", 0],
				latent_image: ["latent", 0],
			},
		},
		decode: { class_type: "VAEDecode", inputs: { samples: ["sample", 0], vae: ["vae", 0] } },
		save: { class_type: "PreviewImage", inputs: { images: ["decode", 0] } },
	};
}

async function main() {
	const args = parseArgs(process.argv.slice(2));
	if (args.listModels) return listModels();

	const preset = PRESETS[args.model];
	if (!preset) throw new Error(`--model must be one of: ${Object.keys(PRESETS).join(", ")} (run --list-models)`);
	const prompt = args["prompt-file"] ? readFileSync(args["prompt-file"], "utf8").trim() : args.prompt;
	if (!prompt) throw new Error("--prompt or --prompt-file is required");
	if (args.ref.length && !preset.refs) throw new Error(`${args.model} takes no reference images`);

	const d = preset.defaults;
	const out = resolve(args.out ?? "target/comfy");
	const name = args.name ?? "image";
	const count = Number(args.count ?? 1);
	const firstSeed = Number(args.seed ?? Math.floor(Math.random() * 2 ** 31));
	mkdirSync(out, { recursive: true });

	const refNames = [];
	for (const ref of args.ref) refNames.push(await uploadImage(ref));

	for (let i = 0; i < count; i++) {
		const o = {
			prompt,
			name,
			refNames,
			seed: firstSeed + i,
			steps: Number(args.steps ?? d.steps),
			guidance: Number(args.guidance ?? d.guidance),
			negative: args.negative ?? "",
			width: Number(args.width ?? d.width),
			height: Number(args.height ?? d.height),
		};
		const started = Date.now();
		const outputs = await waitFor(await queuePrompt(preset.build(o)));
		for (const img of outputs.save?.images ?? []) {
			const file = join(out, `${name}-${o.seed}.png`);
			await download(img, file);
			const { refNames: _, ...meta } = o;
			writeFileSync(
				file.replace(/\.png$/, ".json"),
				JSON.stringify({ model: args.model, ...meta, refs: args.ref }, null, "\t"),
			);
			console.log(`${file}  (${((Date.now() - started) / 1000).toFixed(0)}s)`);
		}
	}
}

main().catch((e) => {
	console.error(e.message);
	process.exit(1);
});
