// PayPal for the relay, by its Orders API, version 2, and for what is paid each month by its
// Catalog Products and Subscriptions APIs, version 1: what crates/payments/src/paypal does for a
// game server, done where a game has none.

const HOSTS = {
  live: "https://api-m.paypal.com",
  sandbox: "https://api-m.sandbox.paypal.com",
};

const ORDERS = "/v2/checkout/orders";
const PRODUCTS = "/v1/catalogs/products";
const PLANS = "/v1/billing/plans";
const SUBSCRIPTIONS = "/v1/billing/subscriptions";

const DAY = 24 * 60 * 60 * 1000;

/// How far back payments are asked for: money may be given back for 180 days.
const BACK = 190 * DAY;

/// How much later than a month after a payment the next may be due and still be the next.
const SLACK = 3 * DAY;

const PLAIN = /^[A-Za-z0-9-]{1,64}$/;

/// The plans of one subscription that are gone through, in pages of PayPal's most. A host lets
/// one request make so many calls and no more.
const PAGE = 20;
const MOST_PAGES = 3;
const MOST_READ = 20;

/// Where a player ends up who is done on PayPal's page, for a game that named none: PayPal
/// wants one.
const NO_PAGE = "https://www.paypal.com/";

/// How a subscription stands, by PayPal's word for it.
const STATES = {
  APPROVAL_PENDING: "waiting",
  APPROVED: "agreed",
  ACTIVE: "active",
  SUSPENDED: "suspended",
  CANCELLED: "cancelled",
  EXPIRED: "over",
};

const WENT = {
  COMPLETED: "paid",
  PARTIALLY_REFUNDED: "paid",
  REFUNDED: "refunded",
  DECLINED: "failed",
  FAILED: "failed",
};

/// A time as it is asked for and signed.
export const written = (at) => `${new Date(at).toISOString().slice(0, 19)}Z`;

const daysIn = (year, month) => new Date(Date.UTC(year, month + 1, 0)).getUTCDate();

/// The same time a month after a payment. In a shorter month it is the last day, and after
/// that again the day the subscription began on.
export function monthAfter(at, began) {
  const from = new Date(at);
  const [year, month] = [from.getUTCFullYear(), from.getUTCMonth()];
  let day = from.getUTCDate();
  if (day === daysIn(year, month)) day = Math.max(day, new Date(began).getUTCDate() || 0);
  const next = new Date(at);
  next.setUTCDate(1);
  next.setUTCMonth(month + 1);
  next.setUTCDate(Math.min(day, daysIn(next.getUTCFullYear(), next.getUTCMonth())));
  return next.getTime();
}

/// Whether a plan is paid each month, for as long as it goes on, with this and nothing more.
function isPlanFor(plan, { amount, currency }) {
  const none = (text) => !/[^0.]/.test(text ?? "");
  const [cycle, ...more] = plan?.billing_cycles ?? [];
  const price = cycle?.pricing_scheme?.fixed_price;
  return (
    plan?.status === "ACTIVE" &&
    more.length === 0 &&
    plan.quantity_supported !== true &&
    none(plan.payment_preferences?.setup_fee?.value) &&
    none(plan.taxes?.percentage) &&
    cycle?.tenure_type === "REGULAR" &&
    cycle.frequency?.interval_unit === "MONTH" &&
    (cycle.frequency.interval_count ?? 1) === 1 &&
    cycle.total_cycles === 0 &&
    price?.currency_code === currency &&
    Number(price.value) === Number(amount)
  );
}

/// Trouble with PayPal, in words that may be told to anyone.
function trouble(why) {
  const error = new Error(why);
  error.isTold = true;
  return error;
}

/// What is wrong, in PayPal's own names for it.
function wrong(status, said) {
  const name = said?.details?.[0]?.issue ?? said?.name ?? said?.error ?? "";
  const id = said?.debug_id ? `, debug id ${said.debug_id}` : "";
  return `PayPal answered ${status} ${name}${id}`;
}

export function open({ settings, secret, ask, now = Date.now }) {
  const host = HOSTS[settings.mode] ?? HOSTS.live;
  // What the calls are made with, and until when it is good.
  let token = { is: "", until: 0 };
  // The plans that were found or made, so that they are not looked for again.
  const plans = new Map();

  const send = async (address, how) => {
    let answer;
    try {
      answer = await ask(address, { ...how, redirect: "manual" });
    } catch {
      throw trouble("PayPal cannot be reached");
    }
    return { status: answer.status, said: await answer.json().catch(() => null) };
  };

  const access = async () => {
    if (token.until > Date.now()) return token.is;
    const { status, said } = await send(`${host}/v1/oauth2/token`, {
      method: "POST",
      headers: {
        Authorization: `Basic ${btoa(`${settings["client-id"]}:${secret("PAYPAL_SECRET")}`)}`,
        "Content-Type": "application/x-www-form-urlencoded",
      },
      body: "grant_type=client_credentials",
    });
    if (status === 401) {
      throw trouble("PayPal does not know the client id with this secret, in this mode");
    }
    if (status !== 200 || !said?.access_token) throw trouble(wrong(status, said));
    const seconds = Math.min(Number(said.expires_in) || 0, 86400) - 60;
    token = { is: said.access_token, until: Date.now() + seconds * 1000 };
    return token.is;
  };

  /// Makes a call. `once` names it, so that made again it is not done again.
  const call = async (path, body, once) => {
    for (let tries = 0; ; tries++) {
      const headers = {
        Authorization: `Bearer ${await access()}`,
        "Content-Type": "application/json",
      };
      if (once) {
        headers["PayPal-Request-Id"] = once;
        headers.Prefer = "return=representation";
      }
      const answer = await send(`${host}${path}`, {
        method: once ? "POST" : "GET",
        headers,
        body: once ? JSON.stringify(body) : undefined,
      });
      // A token PayPal no longer takes is asked for anew, once.
      if (answer.status !== 401 || tries > 0) return answer;
      token = { is: "", until: 0 };
    }
  };

  // An order of the relay's says whose and what it is for. One the developer's servers
  // made, with the same app, says something else.
  const named = ({ order, item }) => `relay/${item}/${order}`;
  const unique = (order) => order.split("/")[2];
  const isGood = (status) => status === 200 || status === 201;

  /// What came of taking the money: a completed order may well have been declined.
  const taken = (said) => {
    const capture = said?.purchase_units?.[0]?.payments?.captures?.[0];
    switch (capture?.status) {
      case "COMPLETED":
        return {
          state: "paid",
          taken: capture.id,
          amount: capture.amount.value,
          currency: capture.amount.currency_code,
        };
      case "PENDING":
        return { state: "coming" };
      case "DECLINED":
      case "FAILED":
      case "REFUNDED":
      case "PARTIALLY_REFUNDED":
        return { state: "over", why: `PayPal says the capture is ${capture.status}` };
      default:
        throw trouble("PayPal says nothing of what it took");
    }
  };

  const started = ({ status, said }) => {
    if (!isGood(status)) throw trouble(wrong(status, said));
    if (typeof said?.id !== "string") throw trouble("PayPal gave no id for what it made");
    return said;
  };

  /// The product of a subscription, by an id that is the game's and the subscription's own, so
  /// that there is never more than one.
  const product = async ({ game, item, name }) => {
    const number = item.split("/")[1];
    const id = `PW-ALONE-${game}-${number}`;
    const there = await call(`${PRODUCTS}/${id}`);
    if (isGood(there.status)) return id;
    if (there.status !== 404) throw trouble(wrong(there.status, there.said));
    const description = `Monthly subscription EXP-${number} of the single-player game ${game}`;
    const body = { id, name, description, type: "DIGITAL" };
    const made = await call(PRODUCTS, body, `product-alone-${game}-${number}`);
    if (!isGood(made.status)) {
      // Made meanwhile by another copy of this relay.
      const again = await call(`${PRODUCTS}/${id}`);
      if (!isGood(again.status)) throw trouble(wrong(made.status, made.said));
    }
    return id;
  };

  /// The plan of a subscription at the list's price, which is made if there is none. One is
  /// never changed, so nobody ever pays another price than the one they agreed to.
  const plan = async ({ game, item, name, amount, currency }) => {
    const of = `${item} ${amount} ${currency}`;
    if (plans.has(of)) return plans.get(of);
    const called = [...(name.trim() || item)].slice(0, 127).join("");
    const product_id = await product({ game, item, name: called });
    const mark = `${amount} ${currency} each month`;
    let count = 0;
    let read = 0;
    let found;
    for (let page = 1; page <= MOST_PAGES && !found; page++) {
      const path = `${PLANS}?product_id=${product_id}&page_size=${PAGE}&page=${page}`;
      const { status, said } = await call(path);
      if (!isGood(status)) throw trouble(wrong(status, said));
      const each = said?.plans ?? [];
      count += each.length;
      for (const one of each) {
        // A list may leave out what each costs, and its description too.
        if (one.status !== "ACTIVE" || (one.description ?? mark) !== mark) continue;
        if (!PLAIN.test(one.id ?? "") || ++read > MOST_READ) continue;
        const whole = await call(`${PLANS}/${one.id}`);
        if (!isGood(whole.status)) throw trouble(wrong(whole.status, whole.said));
        if (isPlanFor(whole.said, { amount, currency })) {
          found = one.id;
          break;
        }
      }
      if (each.length < PAGE) break;
      if (page === MOST_PAGES && !found) throw trouble("there are too many plans at PayPal");
    }
    if (!found) {
      const body = {
        product_id,
        name: called,
        description: mark,
        status: "ACTIVE",
        billing_cycles: [
          {
            tenure_type: "REGULAR",
            sequence: 1,
            // For as long as it is not cancelled.
            total_cycles: 0,
            frequency: { interval_unit: "MONTH", interval_count: 1 },
            pricing_scheme: { fixed_price: { currency_code: currency, value: amount } },
          },
        ],
        // A month that was not paid was not had, and is not owed later.
        payment_preferences: { auto_bill_outstanding: false, payment_failure_threshold: 1 },
      };
      const number = item.split("/")[1];
      const once = `plan-alone-${game}-${number}-${currency}${amount}-${count}`;
      found = started(await call(PLANS, body, once)).id;
    }
    plans.set(of, found);
    return found;
  };

  /// What PayPal says of a subscription; `null` for one that it has not, and for one of somebody
  /// else, which is told of as one that is not there.
  const subscription = async ({ order, item, payment }) => {
    const { status, said } = await call(`${SUBSCRIPTIONS}/${payment}`);
    if (status === 404) return null;
    if (!isGood(status)) throw trouble(wrong(status, said));
    return said?.custom_id === named({ order, item }) ? said : null;
  };

  const payments = async (payment) => {
    const at = now();
    // PayPal's clock may be a little ahead.
    const [from, until] = [written(at - BACK), written(at + 60 * 60 * 1000)];
    const path = `${SUBSCRIPTIONS}/${payment}/transactions?start_time=${from}&end_time=${until}`;
    const { status, said } = await call(path);
    if (!isGood(status)) throw trouble(wrong(status, said));
    const each = [];
    for (const one of said?.transactions ?? []) {
      // What was given back may be there with an amount below nothing: the payment itself says
      // that it was.
      const gross = one.amount_with_breakdown?.gross_amount;
      const went = WENT[one.status];
      const time = Date.parse(one.time);
      if (!went || !gross || gross.value.startsWith("-") || Number.isNaN(time)) continue;
      const [amount, currency] = [gross.value, gross.currency_code];
      each.push({ id: one.id, time: written(time), amount, currency, went });
    }
    return each;
  };

  return {
    /// Whether PayPal knows the developer: throws if not.
    async check() {
      await access();
    },

    async begin({ order, item, name, amount, currency, back }) {
      const page = {
        user_action: "PAY_NOW",
        shipping_preference: "NO_SHIPPING",
        payment_method_preference: "IMMEDIATE_PAYMENT_REQUIRED",
      };
      if (back) {
        page.return_url = back;
        page.cancel_url = back;
      }
      const unit = {
        custom_id: named({ order, item }),
        amount: { currency_code: currency, value: amount },
      };
      const description = [...name].slice(0, 127).join("");
      if (description) unit.description = description;
      const body = {
        intent: "CAPTURE",
        purchase_units: [unit],
        payment_source: { paypal: { experience_context: page } },
      };
      const { status, said } = await call(ORDERS, body, unique(order));
      if (!isGood(status)) throw trouble(wrong(status, said));
      const link = said?.links?.find(({ rel }) => rel === "payer-action" || rel === "approve");
      if (!said?.id || !link?.href?.startsWith("https://")) {
        throw trouble("PayPal gave no page to pay on");
      }
      // Asked for before under the same name, for something else.
      const made = said.purchase_units?.[0]?.custom_id;
      if (made !== undefined && made !== unit.custom_id) throw trouble("the order was made before");
      return { payment: said.id, page: link.href };
    },

    async look({ order, item, payment }) {
      const none = { state: "over", why: "there is no such order" };
      const { status, said } = await call(`${ORDERS}/${payment}`);
      if (status === 404) return none;
      if (!isGood(status)) throw trouble(wrong(status, said));
      // Someone else's is told of as one that is not there.
      if (said?.purchase_units?.[0]?.custom_id !== named({ order, item })) return none;
      switch (said.status) {
        case "CREATED":
        case "SAVED":
        case "PAYER_ACTION_REQUIRED":
          return { state: "waiting" };
        case "COMPLETED":
          return taken(said);
        case "VOIDED":
          return { state: "over", why: "PayPal says the order is void" };
        case "APPROVED":
          break;
        default:
          throw trouble(`PayPal says the order is ${said.status}`);
      }
      // At most 38 characters, and another than the order was made with. PayPal answers a
      // repeat with what became of the first, so the money is taken once.
      const took = await call(`${ORDERS}/${payment}/capture`, {}, `take-${unique(order)}`);
      if (isGood(took.status)) return taken(took.said);
      const why = wrong(took.status, took.said);
      if (took.status === 422 && !why.includes("ORDER_ALREADY_CAPTURED")) {
        return { state: "over", why };
      }
      throw trouble(why);
    },

    /// Makes a subscription for the player to agree to. PayPal takes nothing for it until it is
    /// told to begin.
    async subscribe({ order, item, name, amount, currency, back }) {
      const game = order.split("/")[0];
      const plan_id = await plan({ game, item, name, amount, currency });
      const custom_id = named({ order, item });
      const body = {
        plan_id,
        custom_id,
        application_context: {
          user_action: "CONTINUE",
          shipping_preference: "NO_SHIPPING",
          payment_method: { payee_preferred: "IMMEDIATE_PAYMENT_REQUIRED" },
          return_url: back ?? NO_PAGE,
          cancel_url: back ?? NO_PAGE,
        },
      };
      const { status, said } = await call(SUBSCRIPTIONS, body, unique(order));
      if (!isGood(status)) {
        // The plan may have been ended on PayPal's site since it was found.
        plans.clear();
        throw trouble(wrong(status, said));
      }
      const link = said?.links?.find(({ rel }) => rel === "approve");
      if (!said?.id || !link?.href?.startsWith("https://")) {
        throw trouble("PayPal gave no page to agree on");
      }
      // Asked for before under the same name, for something else.
      if (said.custom_id !== undefined && said.custom_id !== custom_id) {
        throw trouble("the order was made before");
      }
      const test = host === HOSTS.sandbox;
      return { payment: said.id, page: link.href, plan: said.plan_id ?? plan_id, test };
    },

    /// How a subscription stands, after it was told to `activate` or to `cancel`, if it is to be.
    /// `null` for one that is not there.
    async standing(of, does) {
      const { order, payment } = of;
      let is = await subscription(of);
      if (!is) return null;
      const was = is.status;
      const may =
        does === "activate"
          ? was === "APPROVED"
          : does === "cancel" && (was === "ACTIVE" || was === "SUSPENDED");
      let isCancelled = false;
      if (may) {
        const reason =
          does === "cancel"
            ? "The player cancelled it in the game."
            : "The player agreed and the game began it.";
        const path = `${SUBSCRIPTIONS}/${payment}/${does}`;
        const { status, said } = await call(path, { reason }, `${does}-${unique(order)}`);
        const isDone = isGood(status) || status === 204;
        if (!isDone && status !== 422) throw trouble(wrong(status, said));
        // Refused, it may be as it should be already.
        is = await subscription(of);
        if (!is) return null;
        if (!isDone && is.status === was) {
          if (does === "activate") return { refused: wrong(status, said) };
          throw trouble(wrong(status, said));
        }
        isCancelled = isDone && does === "cancel";
      }
      const state = isCancelled ? "cancelled" : STATES[is.status];
      if (!state) throw trouble(`PayPal says the subscription is ${is.status}`);
      const bill = is.billing_info ?? {};
      const [paidAt, failedAt] = [bill.last_payment?.time, bill.last_failed_payment?.time].map(
        (time) => Date.parse(time),
      );
      const failed = !Number.isNaN(failedAt) && !(paidAt >= failedAt);
      const each = state === "waiting" || state === "agreed" ? [] : await payments(payment);
      const due = Date.parse(bill.next_billing_time);
      const next = state === "active" && !Number.isNaN(due) ? due : null;
      // The day to which it is paid.
      let until = null;
      for (const { time, went } of each) {
        if (went !== "paid") continue;
        const from = Date.parse(time);
        const month = monthAfter(from, Date.parse(is.start_time));
        const isNext = next !== null && !failed && next > from && next <= month + SLACK;
        until = Math.max(until ?? 0, isNext ? next : month);
      }
      return {
        plan: is.plan_id,
        test: host === HOSTS.sandbox,
        state,
        failed,
        next: next && written(next),
        until: until && written(until),
        payments: each,
      };
    },
  };
}
