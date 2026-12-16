// What Zod, Valibot and ArkType export as JSON Schema, and what each says of
// sample values: the fixtures `Schema::json`'s tests check it against.
// Regenerate (Deno 2): deno run --no-config gen.ts (writes the .json files here).
import * as z from "npm:zod@4.6.7";
import * as v from "npm:valibot@1.5.0";
import { toJsonSchema } from "npm:@valibot/to-json-schema@1.8.0";
import { type } from "npm:arktype@2.2.10";

type Case = [unknown, boolean];
type Probe = { field: string; schema: unknown; cases: Case[] };

const texts = ["", " ", "a", "ab", "abc", "A", "x".repeat(41), "a b", "aBc"];
const numbers = [0, -1, 0.5, 1, 1.5, 17, 18, 130, 131, 2.5, 3, 9007199254740992];
const values = [...texts, ...numbers, true, false, null, [], {}];

/** Field `name`'s probe: its object schema exported, and the verdict on each value. */
function probe(
  field: string,
  exported: unknown,
  ok: (v: unknown) => boolean,
  extra: unknown[] = [],
): Probe {
  return { field, schema: exported, cases: [...values, ...extra].map((x) => [x, ok(x)]) };
}

const emails = ["ada@x.io", "ada.l@x.io", "ada..l@x.io", "ada@x", ".a@x.io", "a b@x.io", "a@b.c"];
const urls = ["https://x.io/a?b", "mailto:a@b.c", "x y:z", "x", "http://", "ftp://h"];
const uuids = ["123e4567-e89b-12d3-a456-426614174000", "123e4567-e89b-02d3-a456-426614174000", "123e4567", "00000000-0000-0000-0000-000000000000"];
const dates = ["2024-02-29", "2023-02-29", "2024-13-01", "2024-1-01", "2024-02-29T10:00:00Z"];
const times = ["08:15", "08:15:00", "08:15:00.5", "8:15", "24:00", "08:15:00Z", "08:15:00+02:00"];
const stamps = [
  "2024-02-29T12:30:00Z", "2024-02-29T12:30Z", "2024-02-29T12:30:00.5+02:00", "2024-02-29T12:30:00",
  "2024-02-29T12:30", "2024-02-29 12:30:00Z", "2024-02-29T24:00:00Z", "2023-02-29T12:30:00Z",
];
const ips = ["192.0.2.1", "1.2.3", "256.1.1.1", "::1", "2001:db8::1", "1::2::3"];
const lists = [["ab"], ["ab", "cd"], ["ab", "cd", "ef", "gh"], ["a"], [], ["ab", "ab"], [1]];
const rows = [[{ q: 1 }], [{ q: 0 }], [{ q: "1" }], [{}], [{ q: 1, r: 2 }], [1]];
const addrs = [{ street: "Main", zip: "12345" }, { street: "", zip: "12345" }, { street: "Main", zip: "1234" }, { street: "Main" }, { street: "Main", zip: "12345", x: 1 }];
const misc = [...emails, ...urls, ...uuids, ...dates, ...times, ...stamps, ...ips, ...lists, ...rows, ...addrs];

function zod(): Probe[] {
  const f = (name: string, s: z.ZodType) => {
    const o = z.object({ [name]: s });
    return probe(name, z.toJSONSchema(o), (x) => o.safeParse({ [name]: x }).success, misc);
  };
  return [
    f("name", z.string().min(1).max(40)),
    f("age", z.int().min(18).max(130)),
    f("n", z.number().positive().multipleOf(0.5)),
    f("ok", z.boolean()),
    f("email", z.email()),
    f("site", z.url()),
    f("id", z.uuid()),
    f("born", z.iso.date()),
    f("at", z.iso.datetime()),
    f("at_offset", z.iso.datetime({ offset: true })),
    f("at_local", z.iso.datetime({ local: true })),
    f("clock", z.iso.time()),
    f("ip4", z.ipv4()),
    f("ip6", z.ipv6()),
    f("code", z.string().regex(/^[A-Z]{3}-\d{2}$/)),
    f("tag", z.string().startsWith("a").endsWith("c")),
    f("lower", z.string().lowercase()),
    f("plan", z.enum(["free", "pro"])),
    f("kind", z.literal("a")),
    f("nick", z.string().nullable()),
    f("maybe", z.string().min(2).optional()),
    f("both", z.union([z.email(), z.literal("")])),
    f("num_or_text", z.union([z.number(), z.string().min(2)])),
    f("tags", z.array(z.string().min(2)).min(1).max(3)),
    f("addr", z.object({ street: z.string().min(1), zip: z.string().regex(/^\d{5}$/) })),
    f("rows", z.array(z.object({ q: z.int().min(1) }))),
    f("cuid", z.cuid2()),
    f("ulid", z.ulid()),
    f("emoji", z.emoji()),
    f("b64", z.base64()),
    f("e164", z.e164()),
  ];
}

function valibot(): Probe[] {
  // deno-lint-ignore no-explicit-any
  const f = (name: string, s: any) => {
    const o = v.object({ [name]: s });
    return probe(name, toJsonSchema(o), (x) => v.safeParse(o, { [name]: x }).success, misc);
  };
  return [
    f("name", v.pipe(v.string(), v.minLength(1), v.maxLength(40))),
    f("age", v.pipe(v.number(), v.integer(), v.minValue(18), v.maxValue(130))),
    f("n", v.pipe(v.number(), v.multipleOf(0.5))),
    f("ok", v.boolean()),
    f("email", v.pipe(v.string(), v.email())),
    f("site", v.pipe(v.string(), v.url())),
    f("id", v.pipe(v.string(), v.uuid())),
    f("born", v.pipe(v.string(), v.isoDate())),
    f("at", v.pipe(v.string(), v.isoTimestamp())),
    f("clock", v.pipe(v.string(), v.isoTime())),
    f("ip4", v.pipe(v.string(), v.ipv4())),
    f("ip6", v.pipe(v.string(), v.ipv6())),
    f("code", v.pipe(v.string(), v.regex(/^[A-Z]{3}-\d{2}$/))),
    f("plan", v.picklist(["free", "pro"])),
    f("picked", v.picklist([1, 2, 3])),
    f("kind", v.literal("a")),
    f("nick", v.nullable(v.string())),
    f("maybe", v.optional(v.pipe(v.string(), v.minLength(2)))),
    f("both", v.union([v.pipe(v.string(), v.email()), v.literal("")])),
    f("tags", v.pipe(v.array(v.pipe(v.string(), v.minLength(2))), v.minLength(1), v.maxLength(3))),
    f("addr", v.object({ street: v.pipe(v.string(), v.nonEmpty()), zip: v.pipe(v.string(), v.regex(/^\d{5}$/)) })),
    f("rows", v.array(v.object({ q: v.pipe(v.number(), v.integer(), v.minValue(1)) }))),
    f("strict", v.strictObject({ street: v.string() })),
  ];
}

function arktype(): Probe[] {
  // deno-lint-ignore no-explicit-any
  const f = (name: string, def: any) => {
    const o = type({ [name]: def });
    return probe(name, o.toJsonSchema(), (x) => !(o({ [name]: x }) instanceof type.errors), misc);
  };
  return [
    f("name", "0 < string <= 40"),
    f("age", "18 <= number.integer <= 130"),
    f("n", "number > 0"),
    f("even", "number % 2"),
    f("ok", "boolean"),
    f("email", "string.email"),
    f("id", "string.uuid"),
    f("ip", "string.ip"),
    f("code", /^[A-Z]{3}-\d{2}$/),
    f("plan", "'free' | 'pro'"),
    f("nick", "string | null"),
    f("num_or_text", "number | string > 1"),
    f("tags", "(string >= 2)[] >= 1"),
    f("addr", { street: "string > 0", zip: /^\d{5}$/ }),
    f("rows", type({ q: "number.integer >= 1" }).array()),
    f("strict", type({ "+": "reject", street: "string" })),
    f("date", "string.date.iso"),
  ];
}

// The exports docs/ui/forms.md shows: a library's own messages carried
// into the JSON Schema as `errorMessage`, by keyword.

/** Zod: `z.toJSONSchema(s, { override: zodMessages })`. */
// deno-lint-ignore no-explicit-any
export function zodMessages({ zodSchema, jsonSchema }: any) {
  const def = zodSchema._zod.def;
  const says: Record<string, string> = {};
  const say = (keys: string[], error?: () => unknown) => {
    const m = (() => { try { return error?.(); } catch { return undefined; } })();
    if (typeof m === "string") keys.forEach((k) => (says[k] = m));
  };
  // A format schema (`z.email("..")`) is its own check.
  say(def.check === "string_format" ? ["type", "format", "pattern"] : ["type"], def.error);
  for (const check of def.checks ?? []) {
    const c = check._zod.def;
    const keys = {
      min_length: ["minLength", "minItems"],
      max_length: ["maxLength", "maxItems"],
      length_equals: ["minLength", "maxLength", "minItems", "maxItems"],
      greater_than: [c.inclusive ? "minimum" : "exclusiveMinimum"],
      less_than: [c.inclusive ? "maximum" : "exclusiveMaximum"],
      multiple_of: ["multipleOf"],
      string_format: ["format", "pattern"],
    }[c.check as string];
    if (keys) say(keys, c.error);
  }
  if (Object.keys(says).length) jsonSchema.errorMessage = says;
}

/** Valibot: `toJsonSchema(s, { overrideSchema: valibotMessages, overrideAction: valibotMessages })`. */
// deno-lint-ignore no-explicit-any
export function valibotMessages({ valibotSchema, valibotAction, jsonSchema }: any) {
  const it = valibotAction ?? valibotSchema;
  const keys = valibotAction
    ? {
      min_length: ["minLength", "minItems"],
      max_length: ["maxLength", "maxItems"],
      length: ["minLength", "maxLength", "minItems", "maxItems"],
      non_empty: ["minLength", "minItems"],
      min_value: ["minimum"],
      max_value: ["maximum"],
      gt_value: ["exclusiveMinimum"],
      lt_value: ["exclusiveMaximum"],
      multiple_of: ["multipleOf"],
      integer: ["type"],
      regex: ["pattern"],
      value: ["const"],
    }[it.type as string] ?? (jsonSchema.format ? ["format"] : [])
    : [{ picklist: "enum", enum: "enum", literal: "const" }[it.type as string] ?? "type"];
  if (typeof it.message === "string") {
    jsonSchema.errorMessage = { ...jsonSchema.errorMessage, ...Object.fromEntries(keys.map((k) => [k, it.message])) };
  }
  return jsonSchema;
}

/** A Zod locale (`z.locales.de()`) as the message table `Said::table` reads. */
// deno-lint-ignore no-explicit-any
export function zodLocale(locale: any): Record<string, string> {
  const say = (issue: Record<string, unknown>): string => locale.localeError(issue);
  const n = 12345;
  const at = (issue: Record<string, unknown>) => say(issue).replaceAll(String(n), "{limit}");
  const out: Record<string, string> = {};
  // A type's message names what came: `{got}` where the samples' words differ.
  const samples: [string, unknown][] = [["string", "s"], ["number", 1], ["boolean", true], ["array", []], ["object", {}], ["null", null]];
  const zodType: Record<string, string> = { integer: "int" };
  for (const t of ["string", "number", "integer", "boolean", "array", "object", "null"]) {
    const said = samples.map(([, input]) => say({ code: "invalid_type", expected: zodType[t] ?? t, input }));
    let pre = 0;
    while (said.every((m) => m[pre] === said[0][pre]) && pre < said[0].length) pre++;
    while (pre > 0 && /\p{L}/u.test(said[0][pre - 1])) pre--;
    let post = 0;
    while (said.every((m) => m.at(-1 - post) === said[0].at(-1 - post)) && post < said[0].length - pre) post++;
    while (post > 0 && /\p{L}/u.test(said[0].at(-post)!)) post--;
    out[`type.${t}`] = said[0].slice(0, pre) + "{got}" + said[0].slice(said[0].length - post);
    samples.forEach(([g], i) => (out[`got.${g}`] = said[i].slice(pre, said[i].length - post)));
    out[`required.${t}`] = say({ code: "invalid_type", expected: zodType[t] ?? t, input: undefined });
  }
  for (const [k, code, origin, inclusive] of [
    ["minLength", "too_small", "string", true],
    ["maxLength", "too_big", "string", true],
    ["minimum", "too_small", "number", true],
    ["maximum", "too_big", "number", true],
    ["exclusiveMinimum", "too_small", "number", false],
    ["exclusiveMaximum", "too_big", "number", false],
    ["minItems", "too_small", "array", true],
    ["maxItems", "too_big", "array", true],
  ] as const) {
    out[k] = at({ code, origin, inclusive, minimum: n, maximum: n, input: "" });
  }
  out.multipleOf = at({ code: "not_multiple_of", divisor: n, input: 1 });
  out.enum = say({ code: "invalid_value", values: ["LIMIT", "AND"], input: "" }).replace('"LIMIT"|"AND"', "{limit}");
  out.const = say({ code: "invalid_value", values: ["LIMIT"], input: "" }).replace('"LIMIT"', "{limit}");
  out.pattern = say({ code: "invalid_format", format: "regex", pattern: "LIMIT", input: "" }).replace("LIMIT", "{limit}");
  const formats: Record<string, string> = { email: "email", uri: "url", url: "url", uuid: "uuid", date: "date", "date-time": "datetime", time: "time", ipv4: "ipv4", ipv6: "ipv6" };
  for (const [f, zf] of Object.entries(formats)) out[`format.${f}`] = say({ code: "invalid_format", format: zf, input: "" });
  out.anyOf = say({ code: "invalid_union", errors: [], input: "" });
  out.oneOf = out.anyOf;
  return out;
}

function messages() {
  const zs = z.object({
    name: z.string().min(1, "Your name").max(5, { error: "Five at most" }),
    email: z.email("An email, please"),
    age: z.number({ error: "Your age as a number" }).int().min(18, "18 or more"),
  });
  const vs = v.object({
    name: v.pipe(v.string(), v.minLength(1, "Your name"), v.maxLength(5, "Five at most")),
    email: v.pipe(v.string(), v.email("An email, please")),
    age: v.pipe(v.number("Your age as a number"), v.integer(), v.minValue(18, "18 or more")),
  });
  const as = type({
    name: type("0 < string <= 5").configure({ message: "Your name, five at most" }),
    email: type("string.email").configure({ message: "An email, please" }),
    age: type("number.integer >= 18").configure({ message: "18 or more" }),
  });
  return {
    zod: z.toJSONSchema(zs, { override: zodMessages }),
    valibot: toJsonSchema(vs, { overrideSchema: valibotMessages, overrideAction: valibotMessages }),
    arktype: as.toJsonSchema(),
  };
}

for (const [lib, probes] of [
  ["zod", zod],
  ["valibot", valibot],
  ["arktype", arktype],
  ["messages", messages],
  ["zod-de", () => zodLocale(z.locales.de())],
] as const) {
  const out = new URL(`./${lib}.json`, import.meta.url);
  await Deno.writeTextFile(out, JSON.stringify(probes()) + "\n");
}
