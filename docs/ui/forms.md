# Forms

A form in aio-rs is three things: the values a person is typing, the
rules they must meet, and the call that sends them to a
[cell](../state/cells.md). `aio::kit::use_form` (feature `kit`; aio's
`useForm`) holds the first two; `act!` or the client's door does the
third. The kit's `Field`, `Input`, `Select`, `Checkbox` and `RadioGroup`
show the label, hint and error, and wire `for`, `aria-describedby`,
`aria-invalid` and `aria-required` for you ([kit](kit.md#buttons-and-fields)).

- **Use `use_form`** when a form has rules a person should see before
  sending: required fields, formats, a check across fields, a lookup that
  waits (is this name taken?).
- **Use plain signals** for one field with no rules (a search box), or a
  cell field when the draft must survive a restart (see
  [Drafts in a cell](#drafts-in-a-cell)).
- **The cell has the last word.** A method still checks what it is sent
  (`aio::ensure!`); the form only makes sure a person rarely meets that
  refusal. Show the refusal in the form when they do
  ([Errors from the cell](#errors-from-the-cell)).

## A whole form

<!-- ask: build a form that checks what is typed -->

```rust,no_run
use aio::kit::{Button, Field, Input, Problems, Variant, use_form};
use aio::ui::prelude::*;

#[aio::cell(persist, id = "contacts")]
pub struct Contacts {
    pub names: Vec<String>,
}

#[aio::methods]
impl Contacts {
    pub fn add(&mut self, name: String, email: String) -> aio::Result {
        aio::ensure!(!self.names.contains(&name), "{name} is already a contact");
        aio::ensure!(email.contains('@'), "that is not an email");
        self.names.push(name);
        Ok(())
    }
}

aio::client!(Contacts, contacts);

/// What the form edits: plain data, one field per input.
#[derive(Clone, Default, PartialEq)]
struct NewContact {
    name: String,
    email: String,
    age: Option<u32>,
}

/// Every rule, in one function: each problem names its field.
fn check(c: &NewContact) -> Problems {
    let mut p = Problems::new();
    if c.name.trim().is_empty() {
        p.push(("name", "A name, please".into()));
    }
    if !c.email.contains('@') {
        p.push(("email", "That is not an email".into()));
    }
    if c.age.is_some_and(|a| a > 150) {
        p.push(("age", "That age is too high".into()));
    }
    p
}

#[component]
pub fn App() -> View {
    use_live();
    let f = use_form(NewContact::default, check);
    let refused = signal(|| None::<String>);
    let send = move |e: FormEvent| {
        e.prevent_default();
        // Every error shows; the values only when they pass.
        let Some(c) = f.submit() else { return };
        match contacts().add(c.name, c.email) {
            Ok(()) => {
                refused.set(None);
                f.reset();
            }
            Err(e) => refused.set(Some(e.why)),
        }
    };
    rsx! {
        form { onsubmit: send,
            Field { label: "Name", required: true, error: f.error("name"),
                Input { "data-t": "name", value: f.values().name,
                    oninput: move |s| f.edit("name", |c| c.name = s),
                    onchange: move |_| f.touch("name") }
            }
            Field { label: "Email", required: true, hint: "We never share it", error: f.error("email"),
                Input { "data-t": "email", r#type: "email", value: f.values().email,
                    oninput: move |s| f.edit("email", |c| c.email = s),
                    onchange: move |_| f.touch("email") }
            }
            Field { label: "Age", error: f.error("age"),
                Input { "data-t": "age", r#type: "number",
                    oninput: move |s: String| f.edit("age", |c| c.age = s.parse().ok()),
                    onchange: move |_| f.touch("age") }
            }
            {refused.get().map(|why| rsx! { p { class: "aio-field__error", role: "alert", "data-t": "refused", "{why}" } })}
            Button { r#type: "submit", variant: Variant::Primary, "data-t": "save", "Save" }
            Button { disabled: !f.dirty(), onclick: move |_| f.reset(), "data-t": "clear", "Clear" }
        }
        ul { "data-t": "names",
            for n in part(|c| &c.names).get() {
                li { key: "{n}", "{n}" }
            }
        }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(App);
ui.click("save");
assert!(ui.html().contains("A name, please"), "a submit shows every error");
ui.type_text("name", "Ana");
ui.type_text("email", "ana@example.org");
ui.click("save");
assert_eq!(ui.text("names"), "Ana");
ui.type_text("name", "Ana");
ui.type_text("email", "ana@example.org");
ui.click("save");
assert_eq!(ui.text("refused"), "Ana is already a contact");
# }
```

What happens, step by step:

1. `use_form(initial, check)` makes the form's state once per component:
   the values (`NewContact::default()`), which fields were left, which
   were edited, whether a submit was tried.
2. Each input's `oninput` calls `f.edit(field, |values| ..)`: the values
   change, and anything a waiting rule or the form said about that field
   is stale.
3. `onchange` (the browser fires it when a person leaves a field they
   changed) calls `f.touch(field)`: from now on that field's error shows.
4. `f.submit()` marks the form tried, so every error shows, and gives
   `Some(values)` only when `check` finds nothing and no waiting rule is
   running or refusing.
5. The values go to the cell. A refusal comes back as `Rejected`, whose
   `why` the form shows.

## The form handle

`use_form` returns `Form<T>` (`use_form_schema`: `Form<T, O>`, `O` what
the values parse into), which is `Copy`: move it into every handler.

| Call | Gives | Does |
|---|---|---|
| `use_form(initial, check)` | `Form<T>` | a hook: the form, starting at `initial()`, checked by `check` (a `fn(&T) -> Problems`) |
| `f.values()` | `T` | the values now; a hole reading them follows each edit |
| `f.edit(field, \|v\| ..)` | | changes the values; `field` is edited, a waiting rule's answer for it and the form's own error are dropped |
| `f.touch(field)` | | the field was left: its error may show |
| `f.error(field)` | `Option<String>` | the field's first problem, once it was left or a submit was tried |
| `f.form_error()` | `Option<String>` | a problem about no single field (field `""`), once a submit was tried |
| `f.valid()` | `bool` | no problem, no waiting rule running or refusing |
| `f.checking(field)` | `bool` | a waiting rule on the field is running |
| `f.dirty()` | `bool` | the values differ from where they started |
| `f.edited(field)` | `bool` | the field was edited |
| `f.changed(field!(name))` | `bool` | the field differs from where it started (aio's `field.dirty`) |
| `f.submit()` | `Option<T>` | every error shows; the values when valid |
| `f.parsed()`, `f.submit_parsed()` | `Option<O>` | the values parsed by the [schema](#a-schema) (`use_form`'s: the values) when valid; the second tries a submit first |
| `f.reset()` | | back to the initial values; nothing left or tried |

`T` needs `Clone + PartialEq + 'static`. `Problems` is
`Vec<(&'static str, String)>`: the field's name and the message.

## Rules

One function holds every rule. It runs once each time the values change,
however many holes show an error, so keep it cheap (string checks,
comparisons, a regex built once). A `Schema::json` reads again only the
fields that changed (and the rules on the whole value).

- **The first problem per field wins.** Push a field's own rules before
  rules across fields, so "A name, please" shows before "Names differ".
- **A rule across fields names the field it lands on.** "Passwords
  differ" goes on `"confirm"`, not on both.
- **A rule about no single field uses `""`.** It shows through
  `f.form_error()`, once a submit was tried, and an edit to any field hides
  it until the next check.
- **A check is a function.** Parse into the type you send and push a
  problem per failure; the same function can run in the method too, so
  the rule is written once. Or declare it as a [schema](#a-schema):

```rust
use aio::kit::Problems;

#[derive(Clone, Default, PartialEq)]
pub struct Signup {
    pub password: String,
    pub confirm: String,
    pub tags: Vec<String>,
}

pub fn check(s: &Signup) -> Problems {
    let mut p = Problems::new();
    if s.password.chars().count() < 8 {
        p.push(("password", "At least 8 characters".into()));
    }
    if s.password != s.confirm {
        p.push(("confirm", "Passwords differ".into()));
    }
    if s.tags.len() > 2 {
        p.push(("", "At most two tags".into()));
    }
    p
}

# fn main() {
let s = Signup { password: "secret".into(), confirm: "secreT".into(), tags: vec![] };
assert_eq!(
    check(&s),
    [("password", "At least 8 characters".to_string()), ("confirm", "Passwords differ".to_string())]
);
assert!(check(&Signup { password: "long enough".into(), confirm: "long enough".into(), tags: vec![] }).is_empty());
# }
```

A check you can call without a view is also a check you can unit-test
without one.

## A schema

Where aio's `useForm` took a Standard Schema (Zod, Valibot),
`use_form_schema(initial, schema)` takes a `Schema`: each field's rule
declared once, the values parsed into the type the app sends, each
problem on its field, and checks that wait. `f.parsed()` is that typed
value (aio's `form.parsed()`, typed where aio's was `unknown`);
`f.submit_parsed()` tries a submit and gives it.

```rust
use aio::kit::{Parse, Schema, optional, text};
use std::time::Duration;

/// What the inputs hold: text.
#[derive(Clone, Default, PartialEq)]
pub struct Join {
    pub name: String,
    pub age: String,
    pub site: String,
}

/// What the app sends.
#[derive(Debug, PartialEq)]
pub struct Member {
    pub name: String,
    pub age: u8,
    pub site: Option<String>,
}

pub fn schema() -> Schema<Join, Member> {
    let name = text().trim().required("Your name, please");
    let age = text().parse::<u8>("A number").range(18..=130, "18 or more");
    let site = optional(text().trim().check(|s| s.starts_with("https://"), "An https:// address"));
    Schema::new(move |p: &mut Parse<Join>| {
        // Every field first, so each one's problem is said at once.
        let name = p.field(aio::field!(name), &name);
        let age = p.field(aio::field!(age), &age);
        let site = p.field(aio::field!(site), &site);
        Some(Member { name: name?, age: age?, site: site? })
    })
    .wait(aio::field!(name), Duration::from_millis(300), |name: String| async move {
        (name == "admin").then(|| "That name is taken".to_string())
    })
}

# fn main() {
let ok = Join { name: " Ada ".into(), age: "36".into(), site: String::new() };
assert_eq!(schema().parse(&ok), Ok(Member { name: "Ada".into(), age: 36, site: None }));
let bad = Join { age: "12".into(), ..ok };
assert_eq!(schema().parse(&bad).unwrap_err(), [("age", "18 or more".to_string())]);
# }
```

In a view: `let f = use_form_schema(Join::default, schema());`, then
`Input { bind: f.bind(aio::field!(age)) }` in a `Field { error:
f.error("age"), .. }`, and `f.submit_parsed()` on submit: a `Member`.

| Rule | Does |
|---|---|
| `text()`, `rule::<T>()` | a field as it is (text; any type: `rule::<bool>()`) |
| `.trim()` | without the spaces around |
| `.required(msg)`, `.min_len(n, msg)`, `.max_len(n, msg)`, `.email(msg)`, `.url(msg)` | refuses an empty, short, long, non-email or non-URL text |
| `.pattern(re, msg)` | refuses a text `re` isn't found in: an ECMAScript regular expression as Zod's `.regex(/…/)` takes it (no flags; one that doesn't parse panics where it is written), so a port keeps aio's own |
| `.parse::<N>(msg)` | text into any `FromStr` type (a number, the app's own), refused if it doesn't parse |
| `.range(a..=b, msg)` | refuses a value outside |
| `.check(\|v\| ok, msg)` | any rule of the app's |
| `.map(f)`, `.then(\|v\| Ok(..) / Err(msg))` | a step that changes the value, or may refuse |
| `optional(rule)` | an empty text is `None`, else the rule's `Some` |
| `p.problem(field, msg)` | a rule across fields, on the field it names (`""`: the form) |
| `.wait(field, debounce, check)` | a check that waits ([below](#rules-that-wait)) |

`Schema::parse(&values)` runs without a view, so a schema is
unit-tested as above and can run in the cell's method too.

### One schema with a TypeScript client: JSON Schema

aio's `useForm` took the Zod, Valibot or ArkType object as it is. Each
of them exports it as JSON Schema (`z.toJSONSchema(s)`,
`toJsonSchema(s)` of `@valibot/to-json-schema`, ArkType's
`t.toJsonSchema()`), and `Schema::json` reads that file unchanged: the
same rules check the TypeScript client and the Rust form. What the
library ran as code (`.refine`, `.transform`) becomes a typed Rust step
([below](#code-rules-refine-and-transform)), so a port keeps every rule.

```rust
use aio::kit::Schema;

/// What the inputs hold.
#[derive(Clone, Default, PartialEq, aio::serde::Serialize)]
#[serde(crate = "aio::serde", rename_all = "camelCase")]
pub struct Join {
    pub first_name: String,
    pub age: String,
    pub plan: String,
}

/// What the app sends.
#[derive(Debug, PartialEq, aio::serde::Deserialize)]
#[serde(crate = "aio::serde", rename_all = "camelCase")]
pub struct Member {
    pub first_name: String,
    pub age: u8,
    pub plan: String,
}

/// In the app: `Schema::json(include_str!("../shared/join.schema.json"))`.
const JOIN: &str = r#"{
  "type": "object",
  "properties": {
    "firstName": { "type": "string", "minLength": 1, "errorMessage": "Your name, please" },
    "age": { "type": "integer", "minimum": 18, "maximum": 130 },
    "plan": { "enum": ["free", "pro"] }
  },
  "required": ["firstName", "age", "plan"]
}"#;

# fn main() {
let schema = Schema::<Join, Member>::json(JOIN).expect("a schema aio-rs can check");
let ok = Join { first_name: "Ada".into(), age: "36".into(), plan: "pro".into() };
assert_eq!(schema.parse(&ok), Ok(Member { first_name: "Ada".into(), age: 36, plan: "pro".into() }));
let bad = Join { first_name: String::new(), age: "12".into(), ..ok };
assert_eq!(
    schema.parse(&bad).unwrap_err(),
    [("age", "At least 18".to_string()), ("first_name", "Your name, please".into())]
);
# }
```

- Each property is a field of the form's values, by name; what passes
  is deserialized into the app's type, and a field that won't
  deserialize is a problem on the form (`""`). A problem is on the Rust
  field, so `form.bind(field!(first_name))` shows `firstName`'s
  (serde's `rename_all`: `firstName`, `first-name` are `first_name`).
- A text input's value is read as its field's type: `"36"` is 36 for an
  `integer`, `""` is no value for a number, a boolean or a nullable field
  (`X | null`), and null (Rust's `None`) is no value. A missing
  `required` field says `Required`. A field the schema doesn't name is
  left out of what is parsed, as Zod does.
- Checked: every keyword the three libraries write. `type`,
  `minLength`, `maxLength`, `pattern` (ECMAScript: classes, groups, lazy
  and greedy repeats, lookahead, lookbehind, backreferences, every
  Unicode property ECMAScript has ([below](#unicode-properties)); a
  text of any length, and a pattern that backtracks without end gives
  up as no match instead of hanging the page), `format` (`email`,
  `uri`, `url`, `uuid`,
  `date`, `date-time`, `time`, `ipv4`, `ipv6`; beside a `pattern`, the
  pattern is the check, as the library ran it, so Zod's `cuid2`, `ulid`,
  `e164`, `base64`, ... are checked too), `minimum`, `maximum`,
  `exclusiveMinimum`, `exclusiveMaximum`, `multipleOf`, `enum`, `const`,
  lists (`items`, `prefixItems`, `minItems`, `maxItems`, `uniqueItems`),
  nested objects (`properties`, `required`, `additionalProperties`,
  `propertyNames`, `minProperties`, `maxProperties`), `anyOf`, `oneOf`,
  `allOf`, `$ref` to `#` or `$defs` (a tree too) and OpenAPI's
  `nullable`. Notes (`title`, `description`, `default`, ...) are read
  past.
- Proven against the libraries themselves: `tests/fixtures/forms` holds
  what Zod 4, Valibot 1 and ArkType 2 export and what each says of a few
  hundred values, and `Schema::json` agrees on every one, but where it
  says otherwise on purpose: a number field's text is its number; a date
  that doesn't exist (`2023-02-29`) is refused where Valibot checks the
  digits only; a `time` may have seconds (Valibot's `isoTime()` has
  none); a field the schema doesn't name is left out where Valibot's and
  ArkType's strict objects refuse the value.
- A union's problem is the one of the alternative that got furthest
  (Zod 4's rule): `email or ""` given `ada@` says `Not a valid email
  address`; when none got further, `Not an allowed value`.
- Anything else (`not`, `if`, `patternProperties`, a `$ref` loop, a
  `\p{..}` whose table isn't linked in) is an error from `Schema::json`, naming it: never a rule
  skipped. Read it once (`include_str!` builds it in; a test that calls
  `Schema::json` fails the build's tests on such a file).
- Messages: the schema's own `errorMessage` (ajv-errors: one text, or
  one per keyword; `errorMessage.required` at the top, by field) or
  ArkType's `message`, else the app's ([below](#in-the-apps-words-or-language)),
  else plain English (`At least 18`, `Not a valid email address`).
  Problems come in the fields' name order.

#### The library's own messages

A message written in the schema (`z.string().min(1, "Your name")`)
isn't part of JSON Schema. These exports carry each one as
`errorMessage`, by keyword (`tests/fixtures/forms/gen.ts` runs them, and
a test checks what `Schema::json` then says):

```ts
// Zod: z.toJSONSchema(schema, { override: zodMessages })
export function zodMessages({ zodSchema, jsonSchema }) {
  const def = zodSchema._zod.def;
  const says = {};
  const say = (keys, error) => {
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
    }[c.check];
    if (keys) say(keys, c.error);
  }
  if (Object.keys(says).length) jsonSchema.errorMessage = says;
}
```

```ts
// Valibot: toJsonSchema(schema, { overrideSchema: valibotMessages, overrideAction: valibotMessages })
export function valibotMessages({ valibotSchema, valibotAction, jsonSchema }) {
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
    }[it.type] ?? (jsonSchema.format ? ["format"] : [])
    : [{ picklist: "enum", enum: "enum", literal: "const" }[it.type] ?? "type"];
  if (typeof it.message === "string") {
    jsonSchema.errorMessage = { ...jsonSchema.errorMessage, ...Object.fromEntries(keys.map((k) => [k, it.message])) };
  }
  return jsonSchema;
}
```

ArkType writes `.configure({ message: ".." })` into its export as
`message`, which `Schema::json` reads as is.

#### Unicode properties

A `pattern` may name any Unicode property ECMAScript has (Unicode 17):
general categories (`\p{Lu}`, `\p{Letter}`, `\p{gc=Nd}`), scripts
(`\p{Script=Greek}`, `\p{sc=Cyrl}`), script extensions (`\p{scx=Deva}`)
and the binary ones (`\p{Hex_Digit}`, `\p{Emoji}`, `\p{ID_Start}`, ...),
`\P{..}` too; each proven equal to V8's set. `Schema::json` has those
Rust's `char` answers (`Alphabetic`, `White_Space`, `Lowercase`,
`Uppercase`, `N`, `Cc`, `ASCII`, `Any`) and the ones the libraries' own
checks name (their emoji ones); a pattern of the app's own naming
another reads with `json_with`, whose `aio::unicode!(TEXT)` links in the
tables `TEXT` names, at build time, and no other (aio ships them all in
the browser's engine; an aio-rs app carries what it uses):

```rust
use aio::kit::Schema;
use std::collections::BTreeMap;

type Values = BTreeMap<String, String>;

const GREEK: &str = r#"{ "properties": { "word": { "type": "string", "pattern": "^\\p{Script=Greek}+$" } } }"#;

# fn main() {
let schema = Schema::<Values, Values>::json_with(GREEK, aio::unicode!(GREEK)).expect("a schema");
let word = |w: &str| Values::from([("word".to_string(), w.to_string())]);
assert!(schema.parse(&word("λόγος")).is_ok() && schema.parse(&word("logos")).is_err());
assert!(Schema::<Values, Values>::json(GREEK).is_err(), "no table: an error naming json_with");
# }
```

#### In the app's words or language

`.says(f)` words every problem the schema has no message of its own
for: `f` gets a `Said` (the `keyword` broken, its `limit`, the value's
type `got` for a `type` problem, and the `plain` English) and gives the
message, or `None` for the plain one. `Said::table(json)` reads a table
of them: `keyword` or `keyword.limit` (`format.email`, `type.integer`)
to a text where `{limit}` and `{got}` stand for those. A port that ran
Zod in another language (`z.config(z.locales.de())`) keeps its messages:
`zodLocale(z.locales.de())` in `tests/fixtures/forms/gen.ts` writes that
locale's table (`zod-de.json` there is German), read as is. aio has no
translation layer of its own, nor does aio-rs: a `says` that reads the
app's language (a signal) re-words the errors shown when it changes.

```rust
use aio::kit::{Said, Schema};
use std::collections::BTreeMap;

type Values = BTreeMap<String, String>;

const JOIN: &str = r#"{ "type": "object",
  "properties": { "name": { "type": "string", "minLength": 2 } }, "required": ["name"] }"#;

# fn main() {
let de = Said::table(r#"{ "minLength": "Zu klein: erwartet, dass string >={limit} Zeichen hat" }"#).expect("a table");
let schema = Schema::<Values, Values>::json(JOIN).expect("a schema").says(de);
let v = Values::from([("name".to_string(), "a".to_string())]);
assert_eq!(schema.parse(&v).unwrap_err(), [("name", "Zu klein: erwartet, dass string >=2 Zeichen hat".to_string())]);
# }
```

In a view, by the app's language: `.says(move |s| if lang.get() == "de" { de(s) } else { None })`.

#### Code rules: `.refine` and `.transform`

JSON Schema can't carry code, so each rule the library ran as code is a
typed step on the `Schema::json`, in Rust, beside the JSON part that
runs unchanged. Each kind, before (aio, Zod) and after (aio-rs):

| aio (Zod) | aio-rs, on `Schema::<T, O>::json(..)?` | Runs |
|---|---|---|
| `z.string().trim()`, `.toLowerCase()`, `z.preprocess(f, s)` | `.before(field!(name), text().trim())`, `text().map(f)` | on the field's input, before the JSON Schema checks it |
| `s.refine(ok, "msg")` on a field | `.after(field!(age), rule::<u8>().check(ok, "msg"))` | on the field's value once its own checks pass, whatever the other fields hold; its problem is said with theirs |
| `s.transform(f)` on a field | `.after(field!(tags), rule::<String>().map(f))` (any `Rule`: `.then` may refuse) | there too; `O`'s field has the new type |
| `.refine(ok, { path: ["pw2"], message })` on the object | `.check("pw2", \|o: &O\| ok, "msg")` | on the parsed value, once every field passed (Zod's default) |
| `.superRefine((v, ctx) => ctx.addIssue(..))` | `.then(\|o\| Err(vec![("field", msg)]))` (several problems, any message) | there too |
| `.transform(f)` on the object | `.then(\|o\| Ok(f(o)))`; into another type: `O`'s `#[serde(try_from = "Raw")]` | there too |
| `.refine(async ..)` | `.wait(field!(name), debounce, check)` ([below](#rules-that-wait)) | after an edit, debounced; aio refuses an async schema in a form |

```rust
use aio::kit::{Schema, rule, text};

#[derive(Clone, Default, PartialEq, aio::serde::Serialize)]
#[serde(crate = "aio::serde")]
pub struct Join {
    pub name: String,
    pub age: String,
    pub tags: String,
    pub pw: String,
    pub pw2: String,
}

#[derive(Debug, PartialEq, aio::serde::Deserialize)]
#[serde(crate = "aio::serde")]
pub struct Member {
    pub name: String,
    pub age: u8,
    pub tags: Vec<String>,
    pub pw: String,
    pub pw2: String,
}

/// `z.object({ name: z.string().trim().min(1),
///   age: z.coerce.number().int().refine((a) => a % 2 === 0, "An even number"),
///   tags: z.string().transform((s) => s.split(",")),
///   pw: z.string().min(8), pw2: z.string() })
///   .refine((v) => v.pw === v.pw2, { path: ["pw2"], message: "The passwords differ" })`,
/// exported by `z.toJSONSchema`; its code rules in Rust.
fn schema() -> Schema<Join, Member> {
    let json = r#"{ "type": "object",
      "properties": { "name": { "type": "string", "minLength": 1 }, "age": { "type": "integer" },
        "tags": { "type": "string" }, "pw": { "type": "string", "minLength": 8 }, "pw2": { "type": "string" } },
      "required": ["name", "age", "tags", "pw", "pw2"], "additionalProperties": false }"#;
    Schema::<Join, Member>::json(json)
        .expect("a schema aio-rs can check")
        .before(aio::field!(name), text().trim())
        .after(aio::field!(age), rule::<u8>().check(|a| a % 2 == 0, "An even number"))
        .after(aio::field!(tags), rule::<String>().map(|s| s.split(',').map(str::to_string).collect::<Vec<_>>()))
        .check("pw2", |m: &Member| m.pw == m.pw2, "The passwords differ")
}

# fn main() {
let pw = "12345678".to_string();
let v = Join { name: " Ada ".into(), age: "36".into(), tags: "a,b".into(), pw: pw.clone(), pw2: pw.clone() };
let tags = vec!["a".to_string(), "b".into()];
assert_eq!(schema().parse(&v), Ok(Member { name: "Ada".into(), age: 36, tags, pw: pw.clone(), pw2: pw }));
let bad = Join { name: "  ".into(), age: "35".into(), ..v.clone() };
assert_eq!(
    schema().parse(&bad).unwrap_err(),
    [("age", "An even number".to_string()), ("name", "At least 1 character".into())]
);
let differ = Join { pw2: "x".into(), ..v };
assert_eq!(schema().parse(&differ).unwrap_err(), [("pw2", "The passwords differ".to_string())]);
# }
```

`.check` and `.then` work on any `Schema` (one written in Rust too);
`.before` and `.after` on one read by `Schema::json` (another, or a
field the JSON Schema hasn't, panics as the schema is built: the first
test that builds it says so). Name the types (`Schema::<T, O>::json`) so
`field!` knows the struct.

## Rules that wait

`use_async_rule(form, field, part, debounce, rule)` adds a rule that has to
ask something (is this name taken?):

```rust,no_run
use aio::kit::{Field, Input, Problems, use_async_rule, use_form};
use aio::ui::prelude::*;
use std::time::Duration;

#[derive(Clone, Default, PartialEq)]
struct Account {
    name: String,
}

fn check(a: &Account) -> Problems {
    if a.name.is_empty() { vec![("name", "Required".into())] } else { vec![] }
}

/// Stands in for a lookup (a server function, an HTTP call).
async fn taken(name: String) -> bool {
    name == "admin"
}

#[component]
fn NewAccount() -> View {
    let f = use_form(Account::default, check);
    use_async_rule(f, "name", |a| a.name.clone(), Duration::from_millis(300), |name: String| async move {
        taken(name).await.then(|| "That name is taken".to_string())
    });
    rsx! {
        Field { label: "Name", error: f.error("name"), "data-t": "field",
            Input { "data-t": "name", value: f.values().name,
                oninput: move |s| f.edit("name", |a| a.name = s),
                onchange: move |_| f.touch("name") }
        }
        if f.checking("name") {
            span { "data-t": "checking", "Checking…" }
        }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(NewAccount);
ui.type_text("name", "admin");
ui.blur("name");
ui.until_contains("field", "That name is taken");
# }
```

- It runs `debounce` after the last edit of `part` of the values, not on
  every key, and not for the starting value.
- It doesn't run while the field's own check fails: "Required" is said
  before anything is asked.
- An answer for a value since changed is dropped, so a slow lookup can't
  mark a newer name as taken.
- `Some(message)` refuses, `None` passes. While it runs or refuses, the
  form isn't `valid()` and `submit()` gives `None`; `f.checking(field)`
  shows a spinner.

## Inputs

| Control | Bind it with | Note |
|---|---|---|
| `Input` | `value: v.name, oninput: move \|s\| f.edit("name", ..)` | `oninput` and `onchange` get the text; `r#type` is any input type |
| `Input { r#type: "number" }` | `oninput: move \|s: String\| f.edit("age", \|v\| v.age = s.parse().ok())` | the text is parsed by you; an empty field is `None` |
| `Textarea` | `value`, `oninput` | `rows` (default 3) |
| `Select` | `options: vec!["a".into(), ..]`, `value`, `onchange` | an `Opt { value, label, disabled, view }` per choice |
| `Checkbox` | `checked: v.agree, onchange: move \|on\| f.edit("agree", ..)` | `onchange` gets the new `bool`; `label` puts the text beside it |
| `RadioGroup` | `options`, `value`, `onchange` | one value for the group; a `Field` around it names it |
| `Switch` | `checked`, `onchange` | a checkbox drawn as a switch |

- **Controlled or not.** `Input` with `value: Some(..)` is controlled:
  each change of the value writes it, so what a person types must reach the values
  through `oninput`. Without `value` the input keeps what was typed,
  as aio's `defaultValue` does; read it from `oninput`.
- **A list of rows** (aio's `useFieldArray`) is a `Vec` field: push and
  remove in `f.edit`, and reorder with `aio::kit::move_item(&mut rows,
  from, to)` (out of range moves nothing).
- **Radio buttons** need no binding per button: `RadioGroup` keeps the
  one value, the arrow keys move it, and the group is one tab stop.
- **Files**: a plain `input { r#type: "file" }` opens the system's
  picker; its `onchange` (and its form's `onsubmit`) gets the picked
  files whole, read by the page: `e.files()`, each with `name()`,
  `size()`, `content_type()`, `field()` (its form field on a submit) and
  `read_bytes().await` / `read_string().await`. `e.values()` names each
  file by its file name. A file of many MB travels in the event, so send
  big uploads through an HTTP route instead
  ([cookbook](../basics/cookbook.md#15-an-upload-that-keeps-only-metadata-in-state)).

```rust
use aio::ui::prelude::*;

#[component]
fn Pick() -> View {
    let names = signal(String::new);
    rsx! {
        input { r#type: "file", multiple: true,
            onchange: move |e: FormEvent| names.set(e.files().iter().map(|f| f.name()).collect::<Vec<_>>().join(", ")) }
        p { "{names}" }
    }
}
```

A button that opens the picker is a `label` around a hidden file input:
the label opens it, as a browser does, with no script. A picked picture
shows through `aio::ui::data_url(mime, &bytes)`; `aio::ui::save_file(name,
mime, &bytes)` saves bytes as the page saves a download: in a window the
system's Save dialog asks where (a phone's too), in a browser it is a
download; a contained run (`AIORT_NO_OPEN`: a test, an agent's `ax dev`)
asks nothing and puts it in the app's data folder, `downloads/`. An app that needs the path itself asks
`aio_shell::page::save` (or `pick` for an open dialog's path) and reads or
writes the file in Rust.

```rust
use aio::ui::prelude::*;

#[component]
fn Picture() -> View {
    let src = signal(String::new);
    let picked = move |e: FormEvent| {
        if let Some(f) = e.files().into_iter().next() {
            spawn(async move {
                let bytes = f.read_bytes().await.unwrap_or_default();
                src.set(aio::ui::data_url(&f.content_type().unwrap_or_default(), &bytes));
            });
        }
    };
    rsx! {
        label { class: aio::ui::btn("ghost"), "Pick a picture",
            input { r#type: "file", accept: "image/*", hidden: true, "data-t": "pick", onchange: picked }
        }
        img { "data-t": "shown", src: "{src}", alt: "" }
        button { onclick: move |_| aio::ui::save_file("dot.svg", "image/svg+xml", b"<svg/>"), "Save" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(Picture);
ui.pick_files("pick", &[("dot.png", "image/png", b"\x89PNG")]);
assert_eq!(ui.attr("shown", "src").as_deref(), Some("data:image/png;base64,iVBORw=="));
# }
```

## Submitting

- Put the inputs in a `form` with `onsubmit`, and a `Button { r#type:
  "submit" }`: Enter in any field submits. `Button` is `type="button"`
  unless said, so other buttons in the form never submit it.
- Enter in a form with no submit button submits it too (aio's rule), and
  a button the view enables a moment later (as it hears the last key) is
  submitted once it is.
- A submit never leaves the page: the window has navigation off, and the
  web build stops every submit's default. Call `e.prevent_default()`
  anyway; it says what you mean.
- Native rules (`required`, `pattern`, `min`) still work: the browser
  refuses the submit and shows its own bubble. `TestUi` fails a test whose
  submit the browser refused, naming the field. Prefer `check`: its
  messages are yours, and it runs the same in tests.
- A submit that is a long call: run it as an async method, and show
  `use_pending(Some("method"))` to disable the button while it runs
  ([views](views.md#what-client-makes)).

## Errors from the cell

`act!(add(..))` logs a refusal and gives `None`: right for calls a person
can't get wrong. A form calls the method on the state instead,
`contacts().add(..)` (a call through the views' door, as `Ui.add(..)` is
with the cell's calls trait in scope), and gets `Result<_, aio::Rejected>`. Show `e.why`
beside the button, as the first example does; `e.code` is `None` for the
method's own `ensure!`, or an `aio::Code` for aio's own refusals
(`AccessDenied`, `ActionRefused`, `ConnectionLost`).

## Drafts in a cell

`use_form`'s values live in the view: closing the window loses them. To
keep a draft across restarts, put it in a cell field with
`#[aio::cell(persist, coalesce)]` (each keystroke a coalesced write,
[performance](../performance.md#2-coalesce-frequent-writes)), and keep
only `touched`-style view state in signals. `views.md`'s first example is
such a form.

## Testing forms

`TestUi` types as a person does, so every handler above runs:

| Call | Does |
|---|---|
| `ui.type_text(t, text)` | focuses `t` and types at the end of its text |
| `ui.set_value(t, text)` | replaces its text, as a paste would |
| `ui.blur(t)` | leaves it (fires `change` when it changed) |
| `ui.press(t, "Enter")` | a key in it |
| `ui.select(t, value)`, `ui.check(t)` | a `Select`'s choice, a checkbox |
| `ui.pick_files(t, &[(name, type, bytes)])` | files picked in file input `t` (`input` and `change`) |
| `ui.until_contains(t, part)` | waits until an async rule's answer shows |

A field left as it was found fires no `change` (the browser's rule): to
test an error that shows on leaving, type something first.

## Bound fields

aio's `bind(name)` spread `value`, `onInput` and `onBlur` in one go;
`form.bind(aio::field!(name))` does the same, and a bound input is touched
on blur, as aio's: `Input { bind: form.bind(aio::field!(name)) }` in a
`Field { error: form.error("name"), … }`; a `Select` or `RadioGroup`
takes `bind` too. A bool field binds a `Checkbox` or `Switch` with
`form.bind_check(aio::field!(agree))` (touched as it is clicked), and a
number (any type text parses into) an `Input` with
`form.bind_parsed(aio::field!(count))`: an edit that doesn't parse leaves
the field as it was (aio's `bindInput`). `aio::field!(name)` names a
field of the values (it reads and writes `v.name`); `set_field` and
`reset_field` change one field (aio's `field.set`, `field.reset`),
`touched(name)` says whether it was left, `use_field_array(|| rows)` is
aio's `useFieldArray` (`push`, `remove`, `move_item`, `set`, `reset`),
and `use_on_change(selector, f)` is aio's `onChange` (only the selector
is followed; `f` may return its cleanup). An input with its own two
handlers (`oninput`, `onchange: f.touch(..)`) is touched on `change`
(leaving a field that changed), not on blur.

## Common mistakes

- Reading `f.error(..)` with no `onchange: f.touch(..)`: the error only
  shows after a submit. Touch each field as it is left.
- A rule that names a field no input edits: it never shows, and the form
  is never valid. Use `""` for the form as a whole.
- `Input { value }` with no `oninput`: the input is controlled, so the
  next write of its value puts the old text back.
- Calling the method from `oninput`: every keystroke becomes an event in
  the log. Edit the form's values; call the method on submit (or keep a
  coalesced draft, as above).
- A second `Button` in the form without `r#type`: it is a plain button,
  as you want. A raw `button {}` inside a `form` submits it (`ax lint`
  warns).

## API

`cargo doc -p aio-rs --no-deps --all-features --open`: `aio::kit::use_form`,
`use_form_schema`, `Schema` (`json`, `json_with`, `says`, `before`, `after`, `check`, `then`, `wait`), `Said`, `Unicode` (`aio::unicode!`), `Rule`, `Parse`, `text`, `rule`, `optional`,
`Form`, `Problems`, `use_async_rule`, `move_item`, `Field`, `Input`,
`Textarea`, `Select`, `Opt`, `Checkbox`, `RadioGroup`, `Switch`, `Button`;
`aio::Rejected`, `aio::Code`.
