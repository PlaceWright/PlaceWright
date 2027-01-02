// The relay on Cloudflare Workers: a module Worker, whose secrets come with each request.

import list from "./list.mjs";
import { open } from "./provider.mjs";
import { relay } from "./relay.mjs";

let answer;

export default {
  fetch(request, env) {
    answer ??= relay({
      list,
      open,
      secret: (name) => env[name],
      ask: (address, how) => fetch(address, how),
    });
    // Cloudflare sets this itself, whatever the caller sent.
    return answer(request, request.headers.get("CF-Connecting-IP") ?? undefined);
  },
};
