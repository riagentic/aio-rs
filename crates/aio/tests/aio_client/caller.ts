// An aio app (from a copy of aio named by `AIO_DENO_SRC`) calling an aio-rs
// app with aio's own `peer()`, proven as itself, as a ported service's callers
// do. Run by tests/compat_serve.rs (`deno run <copy of this> <aio src> <app id>
// <target> <out>`, beside an empty App.tsx); each step it saw is a JSON line in
// <out>. Mid-way it says `restart` and waits for the target to come back.
const [src, appId, target, out] = Deno.args;
// A file URL of aio's src from a Unix or a Windows path.
const root = src.replaceAll("\\", "/").replace(/^(?!\/)/, "/");
const { aio, cell } = await import(`file://${root}/../mod.ts`);
const { peer } = await import(`file://${root}/server-entry.ts`);
const { _connectCli, _connectCliUDS } = await import(`file://${root}/server/cli-client.ts`);
const { instances } = await import(`file://${root}/server/single-instance-lock.ts`);

const say = (step: string, v: unknown) =>
  Deno.writeTextFileSync(out, JSON.stringify({ step, v }) + "\n", { append: true });
const until = async (ok: () => boolean, ms = 30_000) => {
  for (const end = Date.now() + ms; !ok(); await new Promise((r) => setTimeout(r, 50))) {
    if (Date.now() > end) throw new Error("timed out");
  }
};

/** A link whose proof is another key's MAC, on the door `peer()` takes. */
async function forged(): Promise<string> {
  const live = instances(target).find((i: { status: string }) => i.status === "started");
  const proof = `v1 ${appId} ${Deno.pid} ${"0".repeat(64)}`;
  const link = live.port > 0
    ? _connectCli(`http://127.0.0.1:${live.port}`, {
      headers: async () => ({ "x-aio-peer": proof }),
      readyTimeoutMs: 3_000,
    })
    : _connectCliUDS(live.socketPath, { proof: async () => proof, readyTimeoutMs: 3_000 });
  try {
    await link.ready;
    return "admitted";
  } catch (e) {
    return String((e as Error).message);
  } finally {
    link.close();
  }
}

async function run() {
  const p = await peer(target, { ackTimeoutMs: 10_000 });
  say("transport", instances(target)[0]?.port > 0 ? "tcp" : "socket");
  say("add", await p.call("svc", "add", 2));
  say("who", await p.call("svc", "who"));
  const s = p.stream("svc", "chat", "hi");
  const chunks: unknown[] = [];
  for await (const c of s) chunks.push(c);
  say("stream", { chunks, result: await s.result });
  say("opt", await p.call("svc", "opt"));
  say("short", await p.call("svc", "add").then(String, (e: Error) => e.message));
  say("pause", await p.call("svc", "pause", true));
  const r = p.stream("svc", "relay");
  const seen: [unknown, number][] = [];
  for await (const c of r) seen.push([c, Date.now()]);
  const result = await r.result;
  say("relay", { chunks: seen.map(([c]) => c), result, lead: Date.now() - seen[0][1] });
  say("describe", await p.describe());
  const patched = new Promise((r) => {
    const off = p.subscribe((st: { svc?: { n: number } }) => {
      if (st.svc?.n === 12) {
        off();
        r(st.svc.n);
      }
    });
  });
  await p.call("svc", "add", 10);
  say("subscribe", await patched);
  say("forged", await forged());
  const ups: boolean[] = [];
  p.onStatus((c: boolean) => ups.push(c));
  say("restart", true);
  await until(() => ups.includes(false) && ups.at(-1) === true);
  say("back", await p.call("svc", "add", 1));
  p.close();
  say("closed", true);
}

await aio.run({
  appId,
  cells: [cell("idle", { state: {}, methods: {} })],
  client: "electron",
  persist: false,
  onStart: () => {
    run().catch((e) => say("error", String(e?.stack ?? e)));
  },
});
