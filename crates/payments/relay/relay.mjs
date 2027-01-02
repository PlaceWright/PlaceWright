// The relay: what takes the payments of a game played on the player's own machine. It
// holds the provider's secret, which no player may have, and answers a few calls. Its
// protocol is in .claude/docs/design/purchase-relay.md.
//
// It is the same on every host. A host's own file (cloudflare.mjs, deno.mjs) gives it its
// secrets and its way out; `provider.mjs` is the module of the payment provider, and
// `list.mjs`, which the wizard writes, is what the game sells and for how much.

/// The version of the protocol.
export const PROTOCOL = 1;

/// What is signed begins so, so that a signature is good for nothing else.
const SIGNED = "placewright-receipt-1.";
const SIGNED_MONTHLY = "placewright-subscription-1.";

/// The most bytes of a request.
const LARGEST = 2048;

const ITEM = /^(product|pass)\/[1-9][0-9]{0,18}$/;
const MONTHLY = /^subscription\/[1-9][0-9]{0,18}$/;
/// What a question is told from every other by, so that its answer is good for it alone.
const ONCE = /^[0-9a-f]{32}$/;
const ORDER = /^[0-9]{1,20}\/-?[0-9]{1,19}\/[0-9a-f]{32}$/;
const PAYMENT = /^[A-Za-z0-9-]{1,64}$/;
// The player's own machine, where the game listens for the browser to come back.
const BACK = /^http:\/\/127\.0\.0\.1:[0-9]{1,5}\/[A-Za-z0-9/_-]{0,64}$/;

/// What one caller may ask in a minute, and how much of that may begin something at the
/// provider. A host runs several copies of a relay, each of which counts for itself.
const MINUTE = 60 * 1000;
const MOST_ASKED = 120;
const MOST_BEGUN = 10;
const MOST_CALLERS = 1000;

const say = (status, body) =>
  new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json",
      "Cache-Control": "no-store",
      "X-Content-Type-Options": "nosniff",
    },
  });

/// What the caller did wrong, with the status it is told.
class Refused extends Error {
  constructor(status, why) {
    super(why);
    this.status = status;
  }
}

const base64url = (bytes) =>
  btoa(String.fromCharCode(...bytes))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replaceAll("=", "");

/// Signs what a receipt says with the relay's private key, a JSON Web Key.
export async function sign(jwk, said, before = SIGNED) {
  const key = await crypto.subtle.importKey("jwk", jwk, { name: "Ed25519" }, false, ["sign"]);
  const text = new TextEncoder();
  const body = base64url(text.encode(JSON.stringify(said)));
  const signature = await crypto.subtle.sign("Ed25519", key, text.encode(before + body));
  return `${body}.${base64url(new Uint8Array(signature))}`;
}

/// Counts what each caller asks. Gives whether one may go on.
function counter(now) {
  let since = 0;
  const callers = new Map();
  return (from, begins) => {
    const at = now();
    if (at >= since + MINUTE || at < since || callers.size >= MOST_CALLERS) {
      since = at;
      callers.clear();
    }
    // Somebody has the whole of such a part of the addresses of version 6.
    const who = from.includes(":") ? from.split(":").slice(0, 4).join(":") : from;
    const count = callers.get(who) ?? { asked: 0, begun: 0 };
    callers.set(who, count);
    count.asked += 1;
    if (begins) count.begun += 1;
    return count.asked <= MOST_ASKED && count.begun <= MOST_BEGUN;
  };
}

async function asked(request) {
  if (Number(request.headers.get("Content-Length") ?? 0) > LARGEST) {
    throw new Refused(413, "too long");
  }
  const text = await request.text();
  if (text.length > LARGEST) throw new Refused(413, "too long");
  let said;
  try {
    said = JSON.parse(text);
  } catch {
    said = null;
  }
  if (said === null || typeof said !== "object") throw new Refused(400, "not JSON");
  return said;
}

function matching(said, name, shape) {
  const given = said[name];
  if (typeof given !== "string" || !shape.test(given)) throw new Refused(400, `no ${name}`);
  return given;
}

/// The relay of a game: gives what answers a request.
///
/// - `list` is what `list.mjs` says.
/// - `open` is the provider's module's.
/// - `secret` gives a secret of the host's by its name.
/// - `ask` is `fetch`.
///
/// Who asks, by their address, is given beside each request, where the host says it.
export function relay({ list, open, secret, ask, now = Date.now }) {
  const provider = open({ settings: list.settings, secret, ask, now });
  const mayGoOn = counter(now);
  const key = () => JSON.parse(secret("RECEIPT_KEY"));

  /// The order and the item a request names: of this game, and on its list.
  const ordered = (said, shape = ITEM) => {
    const order = matching(said, "order", ORDER);
    if (order.split("/")[0] !== list.game) throw new Refused(404, "another game's");
    const item = matching(said, "item", shape);
    return { order, item };
  };

  const begin = async (said) => {
    const { order, item } = ordered(said);
    if (!Object.hasOwn(list.items, item)) throw new Refused(404, "not for sale");
    const { name, amount } = list.items[item];
    const { currency } = list;
    const back = said.back === undefined ? undefined : matching(said, "back", BACK);
    // What it costs is the list's to say. The game is told, to see that its player was
    // shown the same.
    const begun = await provider.begin({ order, item, name, amount, currency, back });
    return { ...begun, amount, currency };
  };

  const look = async (said) => {
    const { order, item } = ordered(said);
    const payment = matching(said, "payment", PAYMENT);
    const found = await provider.look({ order, item, payment });
    if (found.state !== "paid") return found;
    const { taken, amount, currency } = found;
    const [game, player] = order.split("/");
    const receipt = { game, player, order, item, payment, taken, amount, currency };
    return { state: "paid", receipt: await sign(key(), receipt) };
  };

  /// Has the player asked to agree to pay each month, at the list's price. Nothing is charged
  /// before the game, which has written it down by then, has it begin.
  const subscribe = async (said) => {
    const { order, item } = ordered(said, MONTHLY);
    if (!Object.hasOwn(list.items, item)) throw new Refused(404, "not for sale");
    const { name, amount } = list.items[item];
    const { currency } = list;
    const back = said.back === undefined ? undefined : matching(said, "back", BACK);
    const begun = await provider.subscribe({ order, item, name, amount, currency, back });
    return { ...begun, amount, currency };
  };

  /// How a subscription stands, signed, after what is to be done to it was done. Who asks must
  /// know its order, which has a part that only the save it was begun in holds: its name at the
  /// provider alone is good for nothing. It need not be on the list any more.
  const standing = (does) => async (said) => {
    const { order, item } = ordered(said, MONTHLY);
    const payment = matching(said, "payment", PAYMENT);
    const once = matching(said, "once", ONCE);
    const found = await provider.standing({ order, item, payment }, does);
    if (!found) return { state: "gone", why: "there is no such subscription" };
    if (found.refused) return { state: "gone", why: found.refused };
    const [game, player] = order.split("/");
    const at = `${new Date(now()).toISOString().slice(0, 19)}Z`;
    const receipt = { game, player, order, item, payment, once, said: at, ...found };
    return { state: found.state, receipt: await sign(key(), receipt, SIGNED_MONTHLY) };
  };

  const monthly = typeof provider.subscribe === "function";

  const about = async () => {
    const said = {
      relay: PROTOCOL,
      game: list.game,
      version: list.version,
      provider: list.provider,
      key: key().x,
      subscriptions: monthly,
      ready: true,
    };
    try {
      await provider.check();
    } catch (error) {
      said.ready = false;
      said.why = error.isTold ? error.message : "it did not work";
    }
    return said;
  };

  const routes = new Map([
    ["GET /", about],
    ["POST /orders", begin],
    ["POST /look", look],
  ]);
  if (monthly) {
    routes.set("POST /subscriptions", subscribe);
    routes.set("POST /subscriptions/look", standing());
    routes.set("POST /subscriptions/activate", standing("activate"));
    routes.set("POST /subscriptions/cancel", standing("cancel"));
  }

  return async (request, from) => {
    const route = routes.get(`${request.method} ${new URL(request.url).pathname}`);
    // The game knows a relay from before one of its routes by this.
    if (!route) return say(404, { error: "nothing is here" });
    if (from && !mayGoOn(from, route === begin || route === subscribe)) {
      return say(429, { error: "asked too often" });
    }
    try {
      return say(200, await route(request.method === "POST" ? await asked(request) : undefined));
    } catch (error) {
      if (error instanceof Refused) return say(error.status, { error: error.message });
      // The provider's trouble, in its module's words, which name no secret.
      return say(502, { error: error.isTold ? error.message : "it did not work" });
    }
  };
}
