// The browser check, in plain JavaScript: two guests log in to the coordinator that
// served this page, join its game server over WebTransport with their tickets, see
// the replicated tree, and one's movement reaches the other as datagrams. Then a join
// with no ticket and a wrong certificate hash are refused. Each step is written to the
// console as `CHECK <what>`, and the last line is `CHECK-DONE <json>`, which
// crates/server/tests/browser.rs reads from headless Chrome's log.
//
// What crosses is laid out in .claude/docs/design/: the frame (transport.md), the login
// wire (identity.md), the replication messages (client-and-server.md), and the stream
// and close record of the transport (quic-and-webtransport.md).

const params = new URLSearchParams(location.search);
const BUILD = params.get("build");
const GAME = 0n;
const PLACE = 0n;
const MAX_DATAGRAM = 1100;
const results = { ok: false, steps: [] };

function say(text) {
  console.log("CHECK " + text);
  document.getElementById("out").textContent += text + "\n";
}

function step(name, detail) {
  results.steps.push(name);
  say(name + (detail === undefined ? "" : " " + JSON.stringify(detail)));
}

function fail(why) {
  throw new Error(why);
}

// --- Frames: version 1, kind, u32 length, payload, CRC-32 of every byte before it.

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(bytes) {
  let c = 0xffffffff;
  for (const b of bytes) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

class Writer {
  constructor() { this.parts = []; }
  u8(v) { this.parts.push(new Uint8Array([v])); return this; }
  u32(v) { const b = new Uint8Array(4); new DataView(b.buffer).setUint32(0, v, true); this.parts.push(b); return this; }
  u64(v) { const b = new Uint8Array(8); new DataView(b.buffer).setBigUint64(0, BigInt(v), true); this.parts.push(b); return this; }
  f32(v) { const b = new Uint8Array(4); new DataView(b.buffer).setFloat32(0, v, true); this.parts.push(b); return this; }
  raw(bytes) { this.parts.push(new Uint8Array(bytes)); return this; }
  bytes(bytes) { return this.u32(bytes.length).raw(bytes); }
  str(text) { return this.bytes(new TextEncoder().encode(text)); }
  done() { return concat(this.parts); }
}

function concat(parts) {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
}

function frame(kind, payload) {
  const head = new Writer().u8(1).u8(kind).u32(payload.length).raw(payload).done();
  return new Writer().raw(head).u32(crc32(head)).done();
}

class Reader {
  constructor(bytes) { this.b = bytes; this.at = 0; this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength); }
  need(n) { if (this.at + n > this.b.length) fail("a payload too short"); }
  u8() { this.need(1); return this.b[this.at++]; }
  u32() { this.need(4); const v = this.view.getUint32(this.at, true); this.at += 4; return v; }
  u64() { this.need(8); const v = this.view.getBigUint64(this.at, true); this.at += 8; return v; }
  f32() { this.need(4); const v = this.view.getFloat32(this.at, true); this.at += 4; return v; }
  raw(n) { this.need(n); const v = this.b.slice(this.at, this.at + n); this.at += n; return v; }
  bytes() { return this.raw(this.u32()); }
  str() { return new TextDecoder().decode(this.bytes()); }
  skip(n) { this.need(n); this.at += n; }
}

// A frame's kind and a reader of its payload, its checksum checked.
function unframe(bytes) {
  if (bytes.length < 10) fail("a frame too short");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const length = view.getUint32(2, true);
  if (bytes.length !== 10 + length) fail("a frame of the wrong length");
  if (view.getUint32(6 + length, true) !== crc32(bytes.subarray(0, 6 + length))) fail("a bad checksum");
  if (bytes[0] !== 1) fail("another protocol version");
  return { kind: bytes[1], payload: new Reader(bytes.subarray(6, 6 + length)) };
}

// --- The coordinator: a challenge, then a join with the guest's proof.

async function ask(requestFrame) {
  const answer = await fetch("/v1/join", {
    method: "POST",
    headers: { "content-type": "application/octet-stream" },
    body: requestFrame,
  });
  if (answer.status !== 200) fail("the coordinator answered " + answer.status);
  return unframe(new Uint8Array(await answer.arrayBuffer()));
}

function refused(kind, payload) {
  if (kind === 3) fail("refused: " + payload.u32() + " " + payload.str());
}

async function join() {
  const key = await crypto.subtle.generateKey({ name: "Ed25519" }, false, ["sign", "verify"]);
  const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", key.publicKey));

  let { kind, payload } = await ask(frame(1, new Writer().str(BUILD).u64(GAME).done()));
  refused(kind, payload);
  if (kind !== 1) fail("no challenge");
  const challenge = payload.raw(32);

  const message = new Writer().str("placewright guest login 1").u64(GAME).raw(challenge).done();
  const signature = new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, key.privateKey, message));
  const request = new Writer().str(BUILD).u64(GAME).u64(PLACE)
    .u64(GAME).raw(publicKey).raw(challenge).raw(signature).done();
  ({ kind, payload } = await ask(frame(2, request)));
  refused(kind, payload);
  if (kind !== 2) fail("not joined");
  return {
    server: payload.u64(),
    address: payload.str(),
    ticket: payload.bytes(),
    user: payload.u64(),
    name: payload.str(),
  };
}

// --- The transport: what a browser client does over WebTransport.

// quic://host:port/sha256:<64 hex> gives the session's URL and the certificate's hash.
function webAddress(address) {
  const match = /^quic:\/\/(\[[^\]]+\]|[^:/]+):(\d+)\/sha256:([0-9a-fA-F]{64})$/.exec(address);
  if (!match) fail("not an address: " + address);
  const hash = new Uint8Array(32);
  for (let i = 0; i < 32; i++) hash[i] = parseInt(match[3].slice(2 * i, 2 * i + 2), 16);
  return { url: `https://${match[1]}:${match[2]}/`, hash };
}

const PREAMBLE = new TextEncoder().encode("PWR1");
const CLOSE_MARK = 0xffffffff;

class Link {
  static async open(address, hash) {
    const { url, hash: given } = webAddress(address);
    const wt = new WebTransport(url, {
      serverCertificateHashes: [{ algorithm: "sha-256", value: hash ?? given }],
    });
    await wt.ready;
    const link = new Link(wt);
    const stream = await wt.createBidirectionalStream();
    link.writer = stream.writable.getWriter();
    link.writer.write(PREAMBLE);
    link.reading = link.read(stream.readable.getReader());
    link.datagramWriter = wt.datagrams.writable.getWriter();
    link.readDatagrams(wt.datagrams.readable.getReader());
    return link;
  }

  constructor(wt) {
    this.wt = wt;
    this.reliable = [];
    this.unreliable = [];
    this.closed = null; // { code, reason } from the other end's close record
    this.finished = false;
    wt.closed.catch(() => {});
  }

  // Cuts messages and the close record out of the stream, as StreamDecoder does.
  async read(reader) {
    let buffer = new Uint8Array(0);
    for (;;) {
      const { value, done } = await reader.read().catch(() => ({ done: true }));
      if (done) { this.finished = true; return; }
      buffer = concat([buffer, value]);
      for (;;) {
        if (buffer.length < 4) break;
        const view = new DataView(buffer.buffer, buffer.byteOffset, buffer.byteLength);
        const length = view.getUint32(0, true);
        if (length === CLOSE_MARK) {
          if (buffer.length < 12) break;
          const size = view.getUint32(8, true);
          if (buffer.length < 12 + size) break;
          this.closed = {
            code: view.getUint32(4, true),
            reason: new TextDecoder().decode(buffer.subarray(12, 12 + size)),
          };
          buffer = buffer.subarray(12 + size);
          break;
        }
        if (buffer.length < 4 + length) break;
        this.reliable.push(buffer.slice(4, 4 + length));
        buffer = buffer.subarray(4 + length);
      }
    }
  }

  async readDatagrams(reader) {
    for (;;) {
      const { value, done } = await reader.read().catch(() => ({ done: true }));
      if (done) return;
      this.unreliable.push(value);
    }
  }

  send(message) {
    const head = new Uint8Array(4);
    new DataView(head.buffer).setUint32(0, message.length, true);
    this.writer.write(concat([head, message]));
  }

  sendDatagram(message) {
    this.datagramWriter.write(message);
  }

  // The close exchange: the record and the end of our stream, the other end's end
  // (at most a second), then the session's own close.
  async close(code, reason) {
    const text = new TextEncoder().encode(reason);
    const record = new Writer().u32(CLOSE_MARK).u32(code).bytes(text).done();
    await this.writer.write(record);
    await this.writer.close();
    await Promise.race([this.reading, sleep(1000)]);
    this.wt.close({ closeCode: code, reason });
  }
}

function sleep(ms) {
  return new Promise((done) => setTimeout(done, ms));
}

async function until(what, test, ms = 10000) {
  const end = performance.now() + ms;
  while (performance.now() < end) {
    const found = test();
    if (found) return found;
    await sleep(5);
  }
  fail("gave up waiting for " + what);
}

// --- The replication messages a client needs here.

function skipValue(r) {
  const tag = r.u8();
  switch (tag) {
    case 0: return null;
    case 1: return r.u8() !== 0;
    case 2: r.skip(8); return null;
    case 3: r.skip(8); return null;
    case 4: return r.str();
    case 5: r.bytes(); return null;
    case 6: r.skip(8); return null;
    case 7: r.skip(12); return null;
    case 8: return readCFrame(r);
    case 9: r.skip(12); return null;
    case 10: r.str(); r.skip(4); return null;
    case 11: return r.u8() ? { instance: r.u64() } : { instance: null };
    case 12: r.skip(8); return null;
    case 13: r.skip(16); return null;
    case 14: r.skip(8); return null;
    case 15: r.skip(16); return null;
    case 16: r.skip(12 * r.u32()); return null;
    case 17: r.skip(16 * r.u32()); return null;
    case 18: if (r.u8()) r.str(); return null;
    case 19: r.str(); r.skip(5); return null;
    case 20: if (r.u8()) r.skip(20); return null;
    case 21: r.str(); r.bytes(); return null;
    default: fail("a value of tag " + tag);
  }
}

function readCFrame(r) {
  const values = [];
  for (let i = 0; i < 12; i++) values.push(r.f32());
  return values;
}

// What a client knows of the tree: names, parents, a few properties.
class View {
  constructor() {
    this.names = new Map();
    this.parents = new Map();
    this.cframes = new Map();
    this.characters = new Map();
    this.player = null;
    this.correction = 0;
    this.moved = new Map();
  }

  take(bytes, datagram) {
    const { kind, payload: r } = unframe(bytes);
    if (kind === 1) {
      r.u8();
      const count = r.u32();
      for (let i = 0; i < count; i++) {
        const change = r.u8();
        const id = r.u64();
        if (change === 1 || change === 2) r.str();
        else if (change === 3) {
          const property = r.str();
          const value = skipValue(r);
          if (property === "Name") this.names.set(id, value);
          if (property === "CFrame") this.cframes.set(id, value);
          if (property === "Character") this.characters.set(id, value.instance);
        } else if (change === 4) this.parents.set(id, r.u64());
        else if (change !== 5) fail("a change of kind " + change);
      }
    } else if (kind === 2) {
      this.player = r.u64();
    } else if (kind === 3) {
      this.correction = r.u32();
      const root = r.u64();
      this.cframes.set(root, readCFrame(r));
    } else if (kind === 4 && datagram) {
      r.u32();
      r.skip(8);
      const root = r.u64();
      this.moved.set(root, (this.moved.get(root) ?? 0) + 1);
    }
    return kind;
  }

  root() {
    const character = this.characters.get(this.player);
    if (character === undefined || character === null) return null;
    for (const [id, name] of this.names) {
      if (name === "HumanoidRootPart" && this.parents.get(id) === character) return id;
    }
    return null;
  }
}

function joinMessage(ticket) {
  return frame(1, new Writer().str(BUILD).bytes(ticket).bytes(new Uint8Array(0)).str("en-us").done());
}

// A client: joined through the coordinator, connected with its ticket, and told the
// tree up to its own player.
async function client(label) {
  const joined = await join();
  step(label + " was given a ticket", { user: Number(joined.user), name: joined.name, address: joined.address });
  const link = await Link.open(joined.address);
  step(label + " opened a WebTransport session", { maxDatagramSize: link.wt.datagrams.maxDatagramSize });
  link.send(joinMessage(joined.ticket));
  const view = new View();
  const pump = () => {
    while (link.reliable.length) view.take(link.reliable.shift(), false);
    while (link.unreliable.length) view.take(link.unreliable.shift(), true);
    if (link.closed) fail(label + " was closed: " + JSON.stringify(link.closed));
  };
  await until(label + "'s character", () => { pump(); return view.root(); });
  step(label + " was told the tree and its character", { player: Number(view.player), root: Number(view.root()) });
  return { joined, link, view, pump };
}

function moved(sequence, correction, root, cframe) {
  const w = new Writer().u32(sequence).u32(correction).u64(root);
  for (const v of cframe) w.f32(v);
  for (let i = 0; i < 6; i++) w.f32(0);
  return frame(2, w.done());
}

async function check() {
  if (!BUILD) fail("no build id in the page's address");
  step("the page is a secure context", { secure: isSecureContext, webTransport: typeof WebTransport });

  const a = await client("A");
  const b = await client("B");

  // B walks a little, a datagram each frame; A is told as datagrams.
  const root = b.view.root();
  const cframe = b.view.cframes.get(root);
  if (!cframe) fail("B's root part has no CFrame");
  let sent = 0;
  for (let i = 1; i <= 40 && !a.view.moved.get(root); i++) {
    b.pump();
    const position = cframe.slice();
    position[0] += 0.05 * i;
    b.link.sendDatagram(moved(i, b.view.correction, root, position));
    sent = i;
    await sleep(33);
    a.pump();
  }
  await until("A to hear B move", () => { a.pump(); return a.view.moved.get(root); });
  step("B's movement reached A as datagrams", { sent, heard: a.view.moved.get(root) });

  // A datagram of the full size reaches the server, which drops it as unreadable.
  a.link.sendDatagram(new Uint8Array(MAX_DATAGRAM));
  step("A sent a datagram of " + MAX_DATAGRAM + " bytes");

  // A join with no ticket is closed with TICKET_MISSING (2), said in the close record.
  const bare = await Link.open(a.joined.address);
  bare.send(joinMessage(new Uint8Array(0)));
  const why = await until("the ticketless join to be closed", () => bare.closed);
  if (why.code !== 2) fail("the ticketless join was closed with " + JSON.stringify(why));
  step("a join with no ticket was refused", why);

  // A certificate hash that is not the server's is refused by the browser itself.
  const wrong = webAddress(a.joined.address).hash.slice();
  wrong[0] ^= 0xff;
  const refusedHash = await Link.open(a.joined.address, wrong).then(() => false, (e) => String(e));
  if (!refusedHash) fail("a wrong certificate hash was accepted");
  step("a wrong certificate hash was refused", { error: refusedHash });

  // A leaves with the close exchange; B as a closing tab does, by the session alone.
  await a.link.close(0, "");
  b.link.wt.close({ closeCode: 0, reason: "the tab closed" });
  await sleep(300);
  step("both left");
  results.ok = true;
}

check()
  .catch((error) => say("FAILED " + (error?.stack ?? error)))
  .finally(() => console.log("CHECK-DONE " + JSON.stringify(results)));
