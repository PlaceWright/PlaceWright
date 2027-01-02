// PayPal for the relay, by its Orders API, version 2: what crates/payments/src/paypal/mod.rs
// does for a game server, done where a game has none.

const HOSTS = {
  live: "https://api-m.paypal.com",
  sandbox: "https://api-m.sandbox.paypal.com",
};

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

export function open({ settings, secret, ask }) {
  const host = HOSTS[settings.mode] ?? HOSTS.live;
  // What the calls are made with, and until when it is good.
  let token = { is: "", until: 0 };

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
      const answer = await send(`${host}/v2/checkout/orders${path}`, {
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
      const { status, said } = await call("", body, unique(order));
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
      const { status, said } = await call(`/${payment}`);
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
      const took = await call(`/${payment}/capture`, {}, `take-${unique(order)}`);
      if (isGood(took.status)) return taken(took.said);
      const why = wrong(took.status, took.said);
      if (took.status === 422 && !why.includes("ORDER_ALREADY_CAPTURED")) {
        return { state: "over", why };
      }
      throw trouble(why);
    },
  };
}
