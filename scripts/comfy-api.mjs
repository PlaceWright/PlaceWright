// HTTP helpers for a ComfyUI server, used by comfy-gen.mjs.
// The server is COMFY_HOST, or ComfyUI's default address on this machine.

import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";

export const HOST = process.env.COMFY_HOST ?? "http://127.0.0.1:8188";

export async function getJson(path, init) {
	const res = await fetch(HOST + path, init);
	if (!res.ok) throw new Error(`${init?.method ?? "GET"} ${path}: ${res.status} ${await res.text()}`);
	return res.json();
}

export async function uploadImage(path) {
	const form = new FormData();
	form.append("image", new Blob([readFileSync(path)]), basename(path));
	form.append("overwrite", "true");
	const r = await getJson("/upload/image", { method: "POST", body: form });
	return r.subfolder ? `${r.subfolder}/${r.name}` : r.name;
}

export async function queuePrompt(graph) {
	const { prompt_id } = await getJson("/prompt", {
		method: "POST",
		headers: { "Content-Type": "application/json" },
		body: JSON.stringify({ prompt: graph }),
	});
	return prompt_id;
}

// Polls the history until the prompt finishes and returns its outputs, keyed by node id.
export async function waitFor(promptId) {
	for (;;) {
		const h = await getJson(`/history/${promptId}`);
		const entry = h[promptId];
		if (entry?.status?.status_str === "error") {
			const msg = entry.status.messages?.find((m) => m[0] === "execution_error")?.[1];
			throw new Error(`ComfyUI error in ${msg?.node_type ?? "?"}: ${msg?.exception_message ?? "unknown"}`);
		}
		if (entry?.status?.completed) return entry.outputs;
		await new Promise((r) => setTimeout(r, 2000));
	}
}

// Downloads one file a node reported ({ filename, subfolder, type }) to a local path.
export async function download(file, to) {
	const q = new URLSearchParams({ filename: file.filename, subfolder: file.subfolder, type: file.type });
	const res = await fetch(`${HOST}/view?${q}`);
	if (!res.ok) throw new Error(`GET /view ${file.filename}: ${res.status}`);
	writeFileSync(to, Buffer.from(await res.arrayBuffer()));
}
