// aio's own store code (`src/electron/shared-runtime.ts`, `shared-prune.ts`,
// from a copy of aio named by `AIO_DENO_SRC`) on a store aio-rs shares. Run by
// tests/prune_aio.rs (`deno run <this> <aio src> <store> <now ms> <exe>...`):
// records each `<exe>=<version>[=<window>]` as an aio app's start does, then
// prints aio's prune plan, as JSON.
const [src, root, now, ...uses] = Deno.args;
const url = (f: string) => `file://${src.replaceAll("\\", "/").replace(/^(?!\/)/, "/")}/electron/${f}`;
const { recordSharedUse } = await import(url("shared-runtime.ts"));
const { planSharedPrune } = await import(url("shared-prune.ts"));
for (const u of uses) {
  const [exe, version, window] = u.split("=");
  await recordSharedUse({ exe, version, slug: "linux-x64", ...(window ? { window } : {}) }, {
    root,
    warn: (m: string) => {
      throw new Error(m);
    },
  });
}
const { decisions } = await planSharedPrune(root, new Date(Number(now)));
console.log(JSON.stringify(decisions.map((d: { name: string; keep: boolean }) => [d.name, d.keep])));
