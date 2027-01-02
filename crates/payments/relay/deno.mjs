// The relay on Deno Deploy, whose secrets are environment variables.

import list from "./list.mjs";
import { open } from "./provider.mjs";
import { relay } from "./relay.mjs";

const answer = relay({
  list,
  open,
  secret: (name) => Deno.env.get(name),
  ask: (address, how) => fetch(address, how),
});

Deno.serve((request, info) => answer(request, info?.remoteAddr?.hostname));
