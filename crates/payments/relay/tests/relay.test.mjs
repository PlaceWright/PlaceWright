// Tests of the relay's own code, with a stand-in for PayPal's servers: `node --test`. Run
// by scripts/check.sh. Nothing here reaches the network.

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

import { open } from "../paypal.mjs";
import { relay, sign } from "../relay.mjs";

const known = JSON.parse(await readFile(new URL("receipt.json", import.meta.url), "utf8"));

const LIST = {
  game: "9",
  version: "v1",
  provider: "paypal",
  currency: "USD",
  settings: { mode: "sandbox", "client-id": "our-app" },
  items: {
    "product/71": { name: "100 coins", amount: "3.00" },
    "pass/81": { name: "Gold", amount: "4.99" },
  },
};
const SECRETS = { PAYPAL_SECRET: "our-secret", RECEIPT_KEY: JSON.stringify(known.jwk) };
const ORDER = `9/1/${"ab".repeat(16)}`;
const OTHER = `9/1/${"cd".repeat(16)}`;
const HOST = "https://api-m.sandbox.paypal.com";

/// PayPal's servers, as its documentation says they answer.
function paypal() {
  const state = { orders: new Map(), asked: [], captures: 0, says: "COMPLETED", down: false };
  const reply = (status, body) => new Response(JSON.stringify(body), { status });
  const issue = (status, name) => reply(status, { details: [{ issue: name }], debug_id: "b1" });
  state.ask = async (address, how) => {
    state.asked.push({ address, ...how });
    if (state.down) throw new Error("connection lost, our-secret");
    if (address === `${HOST}/v1/oauth2/token`) {
      const right = how.headers.Authorization === `Basic ${btoa("our-app:our-secret")}`;
      if (!right) return reply(401, { error: "invalid_client" });
      return reply(200, { access_token: "t1", expires_in: 31668 });
    }
    assert.equal(how.headers.Authorization, "Bearer t1");
    const [id, capture] = address.slice(`${HOST}/v2/checkout/orders`.length).split("/").slice(1);
    if (id === undefined) {
      const once = how.headers["PayPal-Request-Id"];
      for (const order of state.orders.values()) if (order.once === once) return reply(200, order);
      const made = {
        once,
        id: `ORDER${state.orders.size + 1}`,
        status: "PAYER_ACTION_REQUIRED",
        purchase_units: JSON.parse(how.body).purchase_units,
        links: [{ rel: "payer-action", href: "https://www.sandbox.paypal.com/pay" }],
      };
      state.orders.set(made.id, made);
      return reply(200, made);
    }
    const order = state.orders.get(id);
    if (!order) return issue(404, "INVALID_RESOURCE_ID");
    if (!capture) return reply(200, order);
    const [unit] = order.purchase_units;
    if (!unit.payments) {
      if (order.status !== "APPROVED") return issue(422, "ORDER_NOT_APPROVED");
      if (state.says === "INSTRUMENT_DECLINED") return issue(422, state.says);
      state.captures += 1;
      order.status = "COMPLETED";
      const amount = unit.amount;
      unit.payments = { captures: [{ id: `TAKEN${state.captures}`, status: state.says, amount }] };
    }
    return reply(201, order);
  };
  return state;
}

function start(change = {}) {
  const stand = paypal();
  const secrets = { ...SECRETS, ...change.secrets };
  const answer = relay({ list: LIST, open, secret: (name) => secrets[name], ask: stand.ask });
  const call = async (path, body) => {
    const how = body === undefined ? {} : { method: "POST", body: JSON.stringify(body) };
    const reply = await answer(new Request(`https://relay.example${path}`, how));
    const text = await reply.text();
    // Whatever is asked, no answer holds a secret.
    assert.ok(!text.includes("our-secret") && !text.includes(known.jwk.d), text);
    return { status: reply.status, said: JSON.parse(text) };
  };
  return { stand, call, answer };
}

test("the receipt signed here is the one the game's own tests read", async () => {
  assert.equal(await sign(known.jwk, known.said), known.receipt);
});

test("an order is made for the list's price, whatever the caller says", async () => {
  const { stand, call } = start();
  const back = "http://127.0.0.1:5000/signed-in";
  const wants = { order: ORDER, item: "product/71", back, amount: "0.01", price: "0.01" };
  const { status, said } = await call("/orders", wants);
  assert.equal(status, 200);
  assert.deepEqual(said, {
    payment: "ORDER1",
    page: "https://www.sandbox.paypal.com/pay",
    amount: "3.00",
    currency: "USD",
  });
  const sent = stand.asked.at(-1);
  assert.equal(sent.headers["PayPal-Request-Id"], "ab".repeat(16));
  const { intent, purchase_units, payment_source } = JSON.parse(sent.body);
  assert.equal(intent, "CAPTURE");
  assert.deepEqual(purchase_units, [
    {
      custom_id: `relay/product/71/${ORDER}`,
      amount: { currency_code: "USD", value: "3.00" },
      description: "100 coins",
    },
  ]);
  assert.equal(payment_source.paypal.experience_context.return_url, back);
  // Asked for again it is the same order, and it cannot be made another's.
  assert.equal((await call("/orders", wants)).said.payment, "ORDER1");
  assert.equal(stand.orders.size, 1);
  assert.equal((await call("/orders", { ...wants, item: "pass/81" })).status, 502);
});

test("what is not the game's to sell is refused before PayPal is asked", async () => {
  const { stand, call, answer } = start();
  const right = { order: ORDER, item: "product/71" };
  for (const [change, status] of [
    [{ item: "product/72" }, 404],
    [{ item: "pass/71" }, 404],
    [{ item: "__proto__" }, 400],
    [{ item: undefined }, 400],
    [{ order: ORDER.replace("9/", "8/") }, 404],
    [{ order: "9/1/short" }, 400],
    [{ order: `${ORDER}/x` }, 400],
    [{ order: 5 }, 400],
    [{ back: "https://elsewhere.example/" }, 400],
    [{ back: "http://127.0.0.1:80@elsewhere.example/" }, 400],
    [{ more: "x".repeat(3000) }, 413],
  ]) {
    const reply = await call("/orders", { ...right, ...change });
    assert.equal(reply.status, status, JSON.stringify(change));
  }
  assert.equal((await call("/look", { ...right, payment: "../../v1/x" })).status, 400);
  assert.equal((await call("/orders", null)).status, 400);
  for (const [path, body] of [["/orders"], ["/look"], ["/secret"], ["/", {}], ["/orders/1", {}]]) {
    assert.equal((await call(path, body)).status, 404, path);
  }
  const garbled = { method: "POST", body: "{" };
  assert.equal((await answer(new Request("https://relay.example/look", garbled))).status, 400);
  assert.equal(stand.asked.length, 0);
});

test("the money is taken once, when the player agreed, and the receipt says for what", async () => {
  const { stand, call } = start();
  const wants = { order: ORDER, item: "product/71" };
  const { payment } = (await call("/orders", wants)).said;
  const look = () => call("/look", { ...wants, payment });
  assert.deepEqual((await look()).said, { state: "waiting" });
  assert.equal(stand.captures, 0);
  stand.orders.get(payment).status = "APPROVED";
  const first = (await look()).said;
  assert.equal(first.state, "paid");
  const said = JSON.parse(atob(first.receipt.split(".")[0].replaceAll("-", "+").replaceAll("_", "/")));
  assert.deepEqual(said, {
    game: "9",
    player: "1",
    order: ORDER,
    item: "product/71",
    payment,
    taken: "TAKEN1",
    amount: "3.00",
    currency: "USD",
  });
  assert.deepEqual((await look()).said, first, "asked again, it is the same receipt");
  assert.equal(stand.captures, 1);

  // Another order or item gets no receipt out of it, and does not learn that it is there.
  const none = { state: "over", why: "there is no such order" };
  assert.deepEqual((await call("/look", { ...wants, payment, order: OTHER })).said, none);
  assert.deepEqual((await call("/look", { ...wants, payment, item: "pass/81" })).said, none);
  assert.deepEqual((await call("/look", { ...wants, payment: "ORDER9" })).said, none);
  // Nor does an order the developer's own servers made with the same app.
  stand.orders.get(payment).purchase_units[0].custom_id = ORDER;
  assert.deepEqual((await look()).said, none);
});

test("what is declined, on its way or not known is told apart", async () => {
  for (const [says, state] of [
    ["INSTRUMENT_DECLINED", "over"],
    ["DECLINED", "over"],
    ["PENDING", "coming"],
  ]) {
    const { stand, call } = start();
    const wants = { order: ORDER, item: "pass/81" };
    const { payment } = (await call("/orders", wants)).said;
    stand.says = says;
    stand.orders.get(payment).status = "APPROVED";
    assert.equal((await call("/look", { ...wants, payment })).said.state, state, says);
    stand.down = true;
    const down = await call("/look", { ...wants, payment });
    assert.deepEqual(down, { status: 502, said: { error: "PayPal cannot be reached" } });
  }
});

test("it says what it is, and whether PayPal knows the developer", async () => {
  const about = {
    relay: 1,
    game: "9",
    version: "v1",
    provider: "paypal",
    key: known.jwk.x,
    subscriptions: true,
    ready: true,
  };
  assert.deepEqual(await start().call("/"), { status: 200, said: about });
  const { said } = await start({ secrets: { PAYPAL_SECRET: "wrong" } }).call("/");
  assert.equal(said.ready, false);
  assert.match(said.why, /does not know the client id/);
  // A secret that is damaged is not told of by what it holds.
  const damaged = await start({ secrets: { RECEIPT_KEY: "our-secret" } }).call("/");
  assert.deepEqual(damaged, { status: 502, said: { error: "it did not work" } });
});

test("each host's own file gives the relay its secrets", async () => {
  // As the wizard uploads them, the three stand beside `list.mjs` and `provider.mjs`.
  const { mkdtemp, copyFile, writeFile, rm } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const { join } = await import("node:path");
  const { pathToFileURL } = await import("node:url");
  const folder = await mkdtemp(join(tmpdir(), "relay-"));
  const real = globalThis.fetch;
  try {
    for (const [from, to] of [
      ["relay.mjs"],
      ["paypal.mjs", "provider.mjs"],
      ["cloudflare.mjs"],
      ["deno.mjs"],
    ]) {
      await copyFile(new URL(`../${from}`, import.meta.url), join(folder, to ?? from));
    }
    await writeFile(join(folder, "list.mjs"), `export default ${JSON.stringify(LIST)};\n`);
    globalThis.fetch = paypal().ask;
    const load = (name) => import(pathToFileURL(join(folder, name)));
    const worker = (await load("cloudflare.mjs")).default;
    let served;
    globalThis.Deno = { env: { get: (name) => SECRETS[name] }, serve: (one) => (served = one) };
    await load("deno.mjs");
    const request = () => new Request("https://relay.example/");
    for (const reply of [await worker.fetch(request(), SECRETS), await served(request())]) {
      assert.equal((await reply.json()).ready, true);
    }
  } finally {
    globalThis.fetch = real;
    delete globalThis.Deno;
    await rm(folder, { recursive: true });
  }
});
