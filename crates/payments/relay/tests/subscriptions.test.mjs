// Tests of what the relay does for subscriptions, with a stand-in for PayPal's servers and a
// clock of the tests' own. Run as relay.test.mjs is. Nothing here reaches the network.

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

import { monthAfter, open, written } from "../paypal.mjs";
import { relay, sign } from "../relay.mjs";

const known = JSON.parse(await readFile(new URL("receipt.json", import.meta.url), "utf8"));
const monthly = JSON.parse(await readFile(new URL("monthly.json", import.meta.url), "utf8"));

const LIST = {
  game: "9",
  version: "v1",
  provider: "paypal",
  currency: "USD",
  settings: { mode: "sandbox", "client-id": "our-app" },
  items: {
    "product/71": { name: "100 coins", amount: "3.00" },
    "subscription/7": { name: "Gold club", amount: "4.99" },
    "subscription/8": { name: "Patron", amount: "9.99" },
  },
};
const SECRETS = { PAYPAL_SECRET: "our-secret", RECEIPT_KEY: JSON.stringify(known.jwk) };
const ORDER = `9/1/${"ab".repeat(16)}`;
const OTHER = `9/1/${"cd".repeat(16)}`;
const ONCE = "12".repeat(16);
const HOST = "https://api-m.sandbox.paypal.com";
const NONE = { state: "gone", why: "there is no such subscription" };

/// PayPal's servers, as its documentation says they answer.
function paypal() {
  const state = {
    now: Date.parse("2027-01-31T10:00:00Z"),
    products: new Map(),
    plans: [],
    each: [],
    asked: [],
    charged: 0,
    declines: false,
    refuses: undefined,
  };
  const reply = (status, body) =>
    new Response(status === 204 ? null : JSON.stringify(body), { status });
  const issue = (status, name) => reply(status, { details: [{ issue: name }], debug_id: "b1" });
  const charge = (one) => {
    const status = state.declines ? "DECLINED" : "COMPLETED";
    const plan = state.plans.find(({ id }) => id === one.plan_id);
    const gross_amount = plan.billing_cycles[0].pricing_scheme.fixed_price;
    const time = written(state.now);
    state.charged += state.declines ? 0 : 1;
    const id = `PAID${one.paid.length + 1}`;
    one.paid.push({ id, status, time, amount_with_breakdown: { gross_amount } });
    if (state.declines) {
      one.billing_info.last_failed_payment = { time };
    } else {
      one.billing_info.last_payment = { time };
      one.due = monthAfter(one.due ?? state.now, one.start_time);
      one.billing_info.next_billing_time = written(one.due);
    }
  };
  state.pass = (time) => {
    const to = Date.parse(time);
    for (const one of state.each) {
      while (one.status === "ACTIVE" && one.due <= to) {
        state.now = one.due;
        charge(one);
        if (state.declines) break;
      }
    }
    state.now = to;
  };
  state.ask = async (address, how) => {
    state.asked.push({ address, ...how });
    if (address.endsWith("/oauth2/token")) {
      return reply(200, { access_token: "t1", expires_in: 31668 });
    }
    const url = new URL(address);
    const path = url.pathname;
    if (state.refuses && path.endsWith(state.refuses)) return issue(500, "DOWN");
    const body = how.body && JSON.parse(how.body);
    const once = how.headers["PayPal-Request-Id"];
    const [, id, does] = path.match(/^\/v1\/(?:catalogs|billing)\/[a-z]+(?:\/([^/]+))?(?:\/(\w+))?$/);
    if (path.startsWith("/v1/catalogs/products")) {
      if (how.method === "POST") {
        if (state.products.has(body.id)) return issue(422, "DUPLICATE_RESOURCE_IDENTIFIER");
        assert.ok(body.id.length >= 6 && body.id.length <= 50, body.id);
        state.products.set(body.id, body);
        return reply(201, body);
      }
      const there = state.products.get(id);
      return there ? reply(200, there) : issue(404, "INVALID_RESOURCE_ID");
    }
    if (path.startsWith("/v1/billing/plans")) {
      if (how.method === "POST") {
        const again = state.plans.find((one) => one.once === once);
        if (again) return reply(200, again);
        state.plans.push({ ...body, id: `P-${state.plans.length + 1}`, once });
        return reply(201, state.plans.at(-1));
      }
      if (id) return reply(200, state.plans.find((one) => one.id === id));
      const of = state.plans.filter((one) => one.product_id === url.searchParams.get("product_id"));
      const [page, size] = ["page", "page_size"].map((key) => Number(url.searchParams.get(key)));
      const some = of.slice((page - 1) * size, page * size);
      return reply(200, { plans: some.map(({ billing_cycles, ...one }) => one) });
    }
    if (!id) {
      const again = state.each.find((one) => one.once === once);
      if (again) return reply(200, again);
      assert.equal(body.application_context.user_action, "CONTINUE");
      const plan = state.plans.find((one) => one.id === body.plan_id);
      if (plan?.status !== "ACTIVE") return issue(422, "PLAN_STATUS_INVALID");
      const made = {
        id: `I-${state.each.length + 1}`,
        once,
        status: "APPROVAL_PENDING",
        plan_id: body.plan_id,
        custom_id: body.custom_id,
        billing_info: {},
        paid: [],
        links: [{ rel: "approve", href: "https://www.sandbox.paypal.com/agree" }],
      };
      state.each.push(made);
      return reply(201, made);
    }
    const one = state.each.find((one) => one.id === id);
    if (!one) return issue(404, "INVALID_RESOURCE_ID");
    if (does === undefined) return reply(200, one);
    if (does === "transactions") {
      const [from, until] = ["start_time", "end_time"].map((key) => url.searchParams.get(key));
      const some = one.paid.filter(({ time }) => time >= from && time <= until);
      return reply(200, { transactions: some });
    }
    if (does === "activate") {
      if (one.status !== "APPROVED") return issue(422, "SUBSCRIPTION_STATUS_INVALID");
      one.status = "ACTIVE";
      one.start_time = written(state.now);
      charge(one);
      return reply(204);
    }
    assert.equal(does, "cancel");
    if (!["ACTIVE", "SUSPENDED"].includes(one.status)) {
      return issue(422, "SUBSCRIPTION_STATUS_INVALID");
    }
    one.status = "CANCELLED";
    delete one.billing_info.next_billing_time;
    return reply(204);
  };
  return state;
}

function start(list = LIST, stand = paypal()) {
  const secret = (name) => SECRETS[name];
  const answer = relay({ list, open, secret, ask: stand.ask, now: () => stand.now });
  const call = async (path, body, from) => {
    const how = body === undefined ? {} : { method: "POST", body: JSON.stringify(body) };
    const reply = await answer(new Request(`https://relay.example${path}`, how), from);
    const text = await reply.text();
    assert.ok(!text.includes("our-secret") && !text.includes(known.jwk.d), text);
    const said = JSON.parse(text);
    const signed = said.receipt?.split(".")[0].replaceAll("-", "+").replaceAll("_", "/");
    return { status: reply.status, said, told: signed && JSON.parse(atob(signed)) };
  };
  return { stand, call };
}

const WANTS = { order: ORDER, item: "subscription/7" };
const OF = { ...WANTS, payment: "I-1", once: ONCE };

/// A relay with a subscription that its player agreed to and the game had begun.
async function begun() {
  const all = start();
  await all.call("/subscriptions", WANTS);
  all.stand.each[0].status = "APPROVED";
  const { told } = await all.call("/subscriptions/activate", OF);
  assert.equal(told.state, "active");
  return all;
}

const writes = (stand) =>
  stand.asked.filter(({ method, address }) => method === "POST" && !address.endsWith("/token"));

test("the receipt signed here is the one the game's own tests read", async () => {
  const receipt = await sign(known.jwk, monthly.said, "placewright-subscription-1.");
  assert.equal(receipt, monthly.receipt);
});

test("a month is what the calendar says, and goes back to the day it began on", () => {
  for (const [from, began, until] of [
    ["2027-01-10", "2027-01-10", "2027-02-10"],
    ["2027-01-31", "2027-01-31", "2027-02-28"],
    ["2027-02-28", "2027-01-31", "2027-03-31"],
    ["2027-02-28", "2027-01-28", "2027-03-28"],
    ["2027-12-31", "2027-12-31", "2028-01-31"],
    ["2028-01-31", "2027-12-31", "2028-02-29"],
  ]) {
    const at = (day) => Date.parse(`${day}T10:00:00Z`);
    assert.equal(written(monthAfter(at(from), at(began))), `${until}T10:00:00Z`);
  }
  assert.equal(written(monthAfter(Date.parse("2027-01-31T10:00:00Z"), NaN)), "2027-02-28T10:00:00Z");
});

test("one begins at the list's price, whatever the caller says, with one plan for it", async () => {
  const { stand, call } = start();
  const back = "http://127.0.0.1:5000/signed-in";
  const lies = { amount: "0.01", price: "0.01", currency: "JPY", plan: "P-9", plan_id: "P-9" };
  const { status, said } = await call("/subscriptions", { ...WANTS, back, ...lies });
  assert.equal(status, 200);
  assert.deepEqual(said, {
    payment: "I-1",
    page: "https://www.sandbox.paypal.com/agree",
    plan: "P-1",
    test: true,
    amount: "4.99",
    currency: "USD",
  });
  const [cycle] = stand.plans[0].billing_cycles;
  assert.deepEqual(cycle.pricing_scheme.fixed_price, { currency_code: "USD", value: "4.99" });
  assert.equal(stand.plans[0].payment_preferences.auto_bill_outstanding, false);
  assert.equal(stand.each[0].custom_id, `relay/subscription/7/${ORDER}`);
  // Asked for again it is the same one, and it cannot be made another's.
  assert.equal((await call("/subscriptions", WANTS)).said.payment, "I-1");
  assert.equal((await call("/subscriptions", { ...WANTS, item: "subscription/8" })).status, 502);
  // However often, by this copy of the relay or another, there is one product and one plan.
  for (const copy of [call, start(LIST, stand).call]) {
    for (let each = 0; each < 3; each++) {
      const order = `9/1/${String(stand.each.length).padStart(32, "0")}`;
      assert.equal((await copy("/subscriptions", { ...WANTS, order })).status, 200);
    }
  }
  const of = stand.plans.filter(({ product_id }) => product_id === "PW-ALONE-9-7");
  assert.equal(of.length, 1);
  assert.equal(stand.charged, 0, "nothing is taken for a page");
});

test("another price is another plan, and who has the old one keeps it", async () => {
  const { stand } = await begun();
  const items = { ...LIST.items, "subscription/7": { name: "Gold club", amount: "7.99" } };
  const dearer = start({ ...LIST, items }, stand);
  const { said } = await dearer.call("/subscriptions", { ...WANTS, order: OTHER });
  assert.deepEqual([said.plan, said.amount], ["P-2", "7.99"]);
  stand.pass("2027-02-28T10:05:00Z");
  const { told } = await dearer.call("/subscriptions/look", OF);
  assert.deepEqual([told.plan, told.payments.at(-1).amount], ["P-1", "4.99"]);
  // One ended on PayPal's site is not found again.
  stand.plans[1].status = "INACTIVE";
  const again = start({ ...LIST, items }, stand);
  const third = `9/1/${"ef".repeat(16)}`;
  assert.equal((await again.call("/subscriptions", { ...WANTS, order: third })).said.plan, "P-3");
  // What the game sells no more can still be looked at and cancelled.
  const none = start({ ...LIST, items: {} }, stand);
  assert.equal((await none.call("/subscriptions", WANTS)).status, 404);
  assert.equal((await none.call("/subscriptions/cancel", OF)).said.state, "cancelled");
});

test("what is not the game's to sell is refused before PayPal is asked", async () => {
  const { stand, call } = start();
  for (const [change, status] of [
    [{ item: "subscription/9" }, 404],
    [{ item: "product/71" }, 400],
    [{ item: "__proto__" }, 400],
    [{ item: undefined }, 400],
    [{ order: ORDER.replace("9/", "8/") }, 404],
    [{ order: "9/1/short" }, 400],
    [{ back: "https://elsewhere.example/" }, 400],
  ]) {
    const reply = await call("/subscriptions", { ...WANTS, ...change });
    assert.equal(reply.status, status, JSON.stringify(change));
  }
  for (const route of ["look", "activate", "cancel"]) {
    for (const change of [
      { payment: "../../v2/x" },
      { payment: undefined },
      { once: undefined },
      { once: "1" },
      { item: "product/71" },
      { order: undefined },
    ]) {
      const reply = await call(`/subscriptions/${route}`, { ...OF, ...change });
      assert.equal(reply.status, 400, `${route} ${JSON.stringify(change)}`);
    }
    const theirs = { ...OF, order: ORDER.replace("9/", "8/") };
    assert.equal((await call(`/subscriptions/${route}`, theirs)).status, 404);
    assert.equal((await call(`/subscriptions/${route}`)).status, 404, "it is not to be got");
  }
  // Nor is a subscription sold as an order.
  assert.equal((await call("/orders", WANTS)).status, 400);
  assert.equal(stand.asked.length, 0);
});

test("nothing is charged before it is to begin, and then once a month", async () => {
  const { stand, call } = start();
  await call("/subscriptions", WANTS);
  const ask = async (route) => (await call(`/subscriptions/${route}`, OF)).told;
  assert.equal((await ask("look")).state, "waiting");
  assert.equal((await ask("activate")).state, "waiting", "nobody has agreed");
  stand.each[0].status = "APPROVED";
  assert.equal((await ask("look")).state, "agreed");
  assert.equal((await ask("cancel")).state, "agreed", "it has not begun");
  assert.equal(stand.charged, 0);
  assert.deepEqual(await ask("activate"), {
    game: "9",
    player: "1",
    order: ORDER,
    item: "subscription/7",
    payment: "I-1",
    once: ONCE,
    said: "2027-01-31T10:00:00Z",
    plan: "P-1",
    test: true,
    state: "active",
    failed: false,
    next: "2027-02-28T10:00:00Z",
    until: "2027-02-28T10:00:00Z",
    payments: [
      { id: "PAID1", time: "2027-01-31T10:00:00Z", amount: "4.99", currency: "USD", went: "paid" },
    ],
  });
  await ask("activate");
  assert.equal(stand.charged, 1);
  stand.pass("2027-02-28T10:05:00Z");
  const second = await ask("look");
  assert.deepEqual([second.until, second.payments.length], ["2027-03-31T10:00:00Z", 2]);
  const last = await ask("cancel");
  assert.deepEqual([last.state, last.next, last.until], ["cancelled", null, "2027-03-31T10:00:00Z"]);
  assert.equal((await ask("cancel")).state, "cancelled");
  stand.pass("2027-05-01T10:00:00Z");
  assert.equal(stand.charged, 2);
});

test("a stranger who knows its name at PayPal learns nothing and cancels nothing", async () => {
  const { stand, call } = await begun();
  const before = writes(stand).length;
  for (const route of ["look", "activate", "cancel"]) {
    for (const change of [
      { order: OTHER },
      { order: ORDER.replace("/1/", "/2/") },
      { item: "subscription/8" },
      { payment: "I-9" },
    ]) {
      const reply = await call(`/subscriptions/${route}`, { ...OF, ...change });
      assert.deepEqual(reply.said, NONE, `${route} ${JSON.stringify(change)}`);
    }
  }
  // Nor is one that the developer's own servers, or another program, made with the same app.
  for (const custom of [ORDER, undefined, `relay/product/7/${ORDER}`]) {
    stand.each[0].custom_id = custom;
    assert.deepEqual((await call("/subscriptions/cancel", OF)).said, NONE);
  }
  assert.equal(writes(stand).length, before);
  assert.equal(stand.each[0].status, "ACTIVE");
});

test("a renewal that fails, a refund and one cancelled at PayPal are told of", async () => {
  const { stand, call } = await begun();
  const look = async () => (await call("/subscriptions/look", OF)).told;
  stand.declines = true;
  stand.pass("2027-02-28T10:05:00Z");
  let told = await look();
  assert.deepEqual([told.failed, told.until], [true, "2027-02-28T10:00:00Z"]);
  assert.deepEqual(told.payments.map(({ went }) => went), ["paid", "failed"]);
  const [one] = stand.each;
  one.status = "SUSPENDED";
  assert.equal((await look()).state, "suspended");
  one.paid[0].status = "REFUNDED";
  one.status = "CANCELLED";
  told = await look();
  assert.deepEqual([told.state, told.until, told.payments[0].went], ["cancelled", null, "refunded"]);
  one.status = "ODD";
  const odd = await call("/subscriptions/look", OF);
  assert.deepEqual([odd.status, odd.said.error], [502, "PayPal says the subscription is ODD"]);
});

test("what PayPal does not do is not said to be done", async () => {
  const { stand, call } = await begun();
  stand.refuses = "/cancel";
  assert.equal((await call("/subscriptions/cancel", OF)).status, 502);
  assert.equal(stand.each[0].status, "ACTIVE");
  stand.refuses = "/transactions";
  const said = await call("/subscriptions/look", OF);
  assert.equal(said.status, 502, "no receipt says that nothing was paid");
  assert.equal(said.said.receipt, undefined);
});

test("one caller cannot have it ask PayPal without end", async () => {
  const { stand, call } = start();
  const begin = (each, from) =>
    call("/subscriptions", { ...WANTS, order: `9/1/${String(each).padStart(32, "0")}` }, from);
  const went = [];
  for (let each = 0; each < 15; each++) went.push((await begin(each, "192.0.2.1")).status);
  assert.deepEqual([went.filter((one) => one === 200).length, went.at(-1)], [10, 429]);
  assert.equal(stand.each.length, 10);
  assert.equal((await begin(20, "192.0.2.2")).status, 200, "another may");
  // The addresses of one line are one caller.
  for (let each = 0; each < 12; each++) await begin(30 + each, `2001:db8:1:2::${each}`);
  assert.equal(stand.each.length, 21);
  let asked = 0;
  while ((await call("/subscriptions/look", OF, "192.0.2.3")).status !== 429) asked += 1;
  assert.equal(asked, 120);
  stand.now += 61 * 1000;
  assert.equal((await begin(50, "192.0.2.1")).status, 200, "a minute later it may again");
});

test("it says that it has them, and a provider without them has no such routes", async () => {
  assert.equal((await start().call("/")).said.subscriptions, true);
  const secret = (name) => SECRETS[name];
  const bare = () => ({ check() {}, begin() {}, look() {} });
  const answer = relay({ list: LIST, open: bare, secret, ask: undefined });
  const about = await (await answer(new Request("https://relay.example/"))).json();
  assert.equal(about.subscriptions, false);
  const how = { method: "POST", body: JSON.stringify(WANTS) };
  const reply = await answer(new Request("https://relay.example/subscriptions", how));
  assert.deepEqual([reply.status, await reply.json()], [404, { error: "nothing is here" }]);
});
