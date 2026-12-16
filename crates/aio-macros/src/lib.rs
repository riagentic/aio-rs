//! `#[cell]` makes a struct a cell; `#[methods]` makes its `pub fn (&mut self, …)`
//! callable by name (so the log replays) and typed for callers (`<Name>Calls`).
use proc_macro::TokenStream;
use proc_macro2::{Ident, TokenStream as Tokens};
use quote::{ToTokens, format_ident, quote};
mod lower;

use syn::{
    Attribute, Expr, FnArg, GenericArgument, ImplItem, ItemImpl, ItemStruct, LitInt, LitStr, Pat, Path, PathArguments,
    ReturnType, Type, Visibility, parse_macro_input, parse_quote, spanned::Spanned,
};

#[derive(Default)]
struct Flags {
    persist: bool,
    shared: bool,
    version: Option<u32>,
    id: Option<String>,
    migrate: Option<Path>,
    visible: Option<Path>,
    save: Option<Path>,
    restore: Option<Path>,
    recovered: Option<Path>,
    retire: Vec<LitStr>,
    retire_methods: Vec<LitStr>,
    custom_default: bool,
    quiet: bool,
    /// `persist = false` (aio's `persist: "none"`): never saved.
    unsaved: bool,
    coalesce: bool,
    redact: bool,
    log_changes: bool,
    machine: Option<Ident>,
    /// `persist(include = [...])`, `persist(exclude = [...])`: saved paths.
    include: Vec<LitStr>,
    exclude: Vec<LitStr>,
    /// `transaction`, `transaction(serialize, conflict = "warn")`.
    transaction: Option<(bool, bool)>,
}

/// `#[cell(persist, shared, version = 2, id = "todo", migrate = up)]`;
/// `custom_default` when the struct implements `Default` itself, or
/// `#[default(v)]` on a field for its value in a new cell (aio's
/// `state: { nextId: 1 }`; the others their type's default);
/// `diagnostics = false` keeps its calls out of the timeline and reports;
/// `coalesce` makes every plain method `#[coalesce]` (aio's debounced writes);
/// `redact` makes every method `#[redact]` (aio's `redactActions: ["cell:*"]`);
/// `log_changes` logs what each call changed of the saved state, not its arguments;
/// `machine = field` guards methods by an `aio::machine!` field;
/// `visible = f` (`fn(&Self, &By) -> Self`, or `fn(&Self, &Caller) -> Self`
/// for who with their role) filters what a viewer gets, and
/// `#[server]` on a field keeps it off the wire. What is saved: `#[transient]`
/// on a field keeps it off disk, as `persist(exclude = ["feeds.*.busy"])` does
/// paths into it (`persist(include = ["name"])`: only those), `save = f` (`fn(&Self) -> Self`) shapes it,
/// `restore = f` (`fn(Self) -> Self`) repairs it on every boot.
/// `recovered = f` (`fn(Self, &aio::Recovered) -> Self`) gives the state to
/// boot on after a damaged file was set aside. In an aio file,
/// `#[table("name")]` on a field (`#[table("name", key = "col")]` on a map)
/// keeps it as the rows of aio's `db:` table `name`, and `#[aio_cell]` on a field
/// whose type is a cell keeps it as that aio cell's slice. `retire = ["old"]`
/// deletes cells no build reads any more from the file at its boot.
/// `retire_methods = ["old"]` names methods the cell no longer has: their
/// logged calls are skipped when the log is replayed.
/// `persist = false` (aio's `persist: "none"`) never saves the cell, also
/// opened on a file.
/// `transaction` makes its async methods transactions (aio's `transaction:
/// true`): `transaction(serialize)` one at a time, `conflict = "warn"`
/// commits over a conflict, said.
#[proc_macro_attribute]
pub fn cell(attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut f = Flags::default();
    let parser = syn::meta::parser(|m| {
        if m.path.is_ident("persist") && m.input.peek(syn::Token![=]) {
            let on = m.value()?.parse::<syn::LitBool>()?;
            if on.value {
                return Err(syn::Error::new(
                    on.span(),
                    "`persist` alone saves the cell; `persist = false` never saves it",
                ));
            }
            f.unsaved = true;
        } else if m.path.is_ident("persist") {
            f.persist = true;
            if m.input.peek(syn::token::Paren) {
                m.parse_nested_meta(|n| {
                    let into = match () {
                        _ if n.path.is_ident("include") => &mut f.include,
                        _ if n.path.is_ident("exclude") => &mut f.exclude,
                        _ => return Err(n.error("expected persist(exclude = [\"a.b\"]) or persist(include = [\"a\"])")),
                    };
                    let list: syn::ExprArray = n.value()?.parse()?;
                    for e in list.elems {
                        match e {
                            Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) => into.push(s),
                            e => {
                                return Err(syn::Error::new(
                                    e.span(),
                                    "a path into the state: \"field\", \"a.b\", \"feeds.*.busy\"",
                                ));
                            }
                        }
                    }
                    Ok(())
                })?;
            }
        } else if m.path.is_ident("transaction") {
            let (mut serialize, mut warn) = (false, false);
            if m.input.peek(syn::token::Paren) {
                m.parse_nested_meta(|n| {
                    if n.path.is_ident("serialize") {
                        serialize = true;
                    } else if n.path.is_ident("conflict") {
                        let v: LitStr = n.value()?.parse()?;
                        warn = match v.value().as_str() {
                            "abort" => false,
                            "warn" => true,
                            _ => {
                                return Err(syn::Error::new(
                                    v.span(),
                                    "conflict = \"abort\" (the default) or \"warn\"",
                                ));
                            }
                        };
                    } else {
                        return Err(n.error("expected transaction(serialize) or transaction(conflict = \"warn\")"));
                    }
                    Ok(())
                })?;
            }
            f.transaction = Some((serialize, warn));
        } else if m.path.is_ident("shared") {
            f.shared = true;
        } else if m.path.is_ident("version") {
            f.version = Some(m.value()?.parse::<LitInt>()?.base10_parse()?);
        } else if m.path.is_ident("id") {
            f.id = Some(m.value()?.parse::<LitStr>()?.value());
        } else if m.path.is_ident("custom_default") {
            f.custom_default = true;
        } else if m.path.is_ident("coalesce") {
            f.coalesce = true;
        } else if m.path.is_ident("redact") {
            f.redact = true;
        } else if m.path.is_ident("log_changes") {
            f.log_changes = true;
        } else if m.path.is_ident("machine") {
            f.machine = Some(m.value()?.parse()?);
        } else if m.path.is_ident("diagnostics") {
            f.quiet = !m.value()?.parse::<syn::LitBool>()?.value;
        } else if m.path.is_ident("visible") {
            f.visible = Some(m.value()?.parse()?);
        } else if m.path.is_ident("migrate") {
            f.migrate = Some(m.value()?.parse()?);
        } else if m.path.is_ident("save") {
            f.save = Some(m.value()?.parse()?);
        } else if m.path.is_ident("restore") {
            f.restore = Some(m.value()?.parse()?);
        } else if m.path.is_ident("recovered") {
            f.recovered = Some(m.value()?.parse()?);
        } else if m.path.is_ident("retire") {
            let list: syn::ExprArray = m.value()?.parse()?;
            for e in list.elems {
                match e {
                    Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) => f.retire.push(s),
                    e => return Err(syn::Error::new(e.span(), "retire = [\"cell\", …]: the retired cells' ids")),
                }
            }
        } else if m.path.is_ident("retire_methods") {
            let list: syn::ExprArray = m.value()?.parse()?;
            for e in list.elems {
                match e {
                    Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) => f.retire_methods.push(s),
                    e => {
                        return Err(syn::Error::new(
                            e.span(),
                            "retire_methods = [\"method\", …]: the removed methods' names",
                        ));
                    }
                }
            }
        } else {
            return Err(m.error(
                "unknown cell flag: expected persist, shared, version, id, migrate, visible, save, restore, retire, retire_methods, machine, diagnostics, coalesce, redact, log_changes, transaction or custom_default",
            ));
        }
        Ok(())
    });
    parse_macro_input!(attr with parser);
    let mut s = parse_macro_input!(item as ItemStruct);
    // `#[server]` fields: kept and saved, never sent to clients.
    // `#[transient]` fields: kept in memory, never saved.
    let (mut hidden, mut transient) = (Vec::new(), Vec::new());
    // `#[public]` fields (aio's `publicFields`): named like a secret, sent on purpose.
    let mut public: Vec<String> = Vec::new();
    // `Hidden<T>` fields not `#[server]`: a `visible` view may hide them from a viewer.
    let mut viewed: Vec<String> = Vec::new();
    for field in s.fields.iter_mut() {
        if is_hidden(&field.ty) && !field.attrs.iter().any(|a| a.path().is_ident("server")) {
            viewed.extend(field.ident.as_ref().map(|i| i.to_string()));
        }
        if take(&mut field.attrs, "public").is_some() {
            public.extend(field.ident.as_ref().map(|i| i.to_string()));
        }
        for (flag, into) in [("server", &mut hidden), ("transient", &mut transient)] {
            if take(&mut field.attrs, flag).is_none() {
                continue;
            }
            if field.attrs.iter().any(|a| a.path().is_ident("serde")) {
                let msg = format!("a #[{flag}] field can't have #[serde(...)] yet");
                return syn::Error::new(field.span(), msg).to_compile_error().into();
            }
            if flag == "server" && f.shared && !is_hidden(&field.ty) {
                let msg = "a #[server] field of a shared cell is `aio::Hidden<T>`: a synced copy never has it, \
                           and reading it there fails loudly instead of reading a default";
                return syn::Error::new(field.ty.span(), msg).to_compile_error().into();
            }
            match &field.ident {
                Some(i) => into.push(i.to_string()),
                None => {
                    let msg = format!("#[{flag}] needs a named field");
                    return syn::Error::new(field.span(), msg).to_compile_error().into();
                }
            }
        }
    }
    // `persist(include, exclude)`: paths into the state, from a field (or `*`).
    if !f.include.is_empty() && !f.exclude.is_empty() {
        let msg = "persist takes include or exclude, not both (as aio's persist filter)";
        return syn::Error::new(f.include[0].span(), msg).to_compile_error().into();
    }
    let fields: Vec<String> = s.fields.iter().filter_map(|x| x.ident.as_ref().map(|i| i.to_string())).collect();
    for (p, include) in f.include.iter().map(|p| (p, true)).chain(f.exclude.iter().map(|p| (p, false))) {
        let v = p.value();
        let segs: Vec<&str> = v.split('.').collect();
        let why = match () {
            _ if segs.iter().any(|s| s.is_empty()) => Some("has an empty segment".to_string()),
            _ if include && segs.contains(&"*") => Some("has a `*`, which only exclude takes".into()),
            _ if segs[0] != "*" && !fields.iter().any(|f| f == segs[0]) => {
                Some(format!("starts at `{}`, no field of this cell", segs[0]))
            }
            _ => None,
        };
        if let Some(why) = why {
            return syn::Error::new(p.span(), format!("persist path {v:?} {why}")).to_compile_error().into();
        }
    }
    transient.extend(f.exclude.iter().map(LitStr::value));
    // A shared cell sends every field but its #[server] ones to each client:
    // an unambiguous credential among them is refused, never sent.
    // aio's two tiers: an unambiguous one refused, a secret-ish one warned.
    let mut warned = vec![];
    if f.shared && f.visible.is_none() {
        let sent: Vec<&Ident> = s
            .fields
            .iter()
            .filter_map(|x| x.ident.as_ref())
            .filter(|i| !hidden.contains(&i.to_string()) && !public.contains(&i.to_string()))
            .collect();
        if let Some(i) = sent.iter().find(|i| credential(&i.to_string())) {
            let msg = format!(
                "`{i}` looks like a credential, and this cell is shared: every client would get it. \
                 Mark it #[server] (kept and saved, never sent), or #[public] if it is meant to be sent"
            );
            return syn::Error::new(i.span(), msg).to_compile_error().into();
        }
        for i in sent.into_iter().filter(|i| secretish(&i.to_string())) {
            let note = format!(
                "`{i}` may be a secret, and this cell is shared: every client gets it. Mark it #[server] \
                 (never sent), or #[public] if it is meant to be sent"
            );
            let w = format_ident!("__aio_maybe_secret_{}", i);
            warned.push(quote::quote_spanned!(i.span()=> const _: () = { #[deprecated(note = #note)] #[allow(non_upper_case_globals)] const #w: () = (); #w };));
        }
    }
    // `#[table("name")]` / `#[table("name", key = "col")]`: aio's `db:` table.
    let mut tables = Vec::new();
    for field in s.fields.iter_mut() {
        let Some(a) = take(&mut field.attrs, "table") else { continue };
        let (mut name, mut key, mut cols) = (None::<LitStr>, None::<LitStr>, None::<Expr>);
        let parsed = a.parse_args_with(|p: syn::parse::ParseStream| {
            name = Some(p.parse()?);
            while p.parse::<Option<syn::Token![,]>>()?.is_some() {
                let k: syn::Ident = p.parse()?;
                match k.to_string().as_str() {
                    "key" if key.is_none() => {
                        p.parse::<syn::Token![=]>()?;
                        key = Some(p.parse()?);
                    }
                    "columns" if cols.is_none() => {
                        p.parse::<syn::Token![=]>()?;
                        cols = Some(p.parse()?);
                    }
                    _ => return Err(syn::Error::new(k.span(), "expected key = \"col\" or columns = \"…\"")),
                }
            }
            Ok(())
        });
        let (Ok(()), Some(name), Some(i)) = (parsed, name, &field.ident) else {
            let msg = "#[table(\"name\")] on a named field, or #[table(\"name\", key = \"col\")] for a map; \
                       columns = \"id INTEGER PRIMARY KEY, …\" (or a `&[aio::columns::Col]` const) declares its schema";
            return syn::Error::new(field.span(), msg).to_compile_error().into();
        };
        if field.attrs.iter().any(|a| a.path().is_ident("serde")) {
            return syn::Error::new(field.span(), "a #[table] field can't have #[serde(...)] yet")
                .to_compile_error()
                .into();
        }
        let (i, name) = (i.to_string(), name.value());
        let key = match key {
            Some(k) => quote!(::std::option::Option::Some(#k)),
            None => quote!(::std::option::Option::None),
        };
        let cols = match cols {
            Some(Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(c), .. })) => {
                quote!(::std::option::Option::Some(::aio::columns::Columns::Sql(#c)))
            }
            Some(c) => quote!(::std::option::Option::Some(::aio::columns::Columns::Typed(#c))),
            None => quote!(::std::option::Option::None),
        };
        tables.push(quote!((#i, #name, #key, #cols)));
    }
    // `#[aio_cell]`: the field is the aio cell its type is, its whole slice.
    let (mut slices, mut slice_fields) = (Vec::new(), Vec::new());
    for field in s.fields.iter_mut() {
        let Some(a) = take(&mut field.attrs, "aio_cell") else { continue };
        let (Some(i), syn::Meta::Path(_)) = (&field.ident, &a.meta) else {
            let msg = "#[aio_cell] on a named field, whose type is the aio cell (`#[cell(persist, id = \"…\")]`)";
            return syn::Error::new(field.span(), msg).to_compile_error().into();
        };
        let name = i.to_string();
        if transient.contains(&name) || field.attrs.iter().any(|a| a.path().is_ident("serde")) {
            let msg = "a #[aio_cell] field can't be #[transient] or have #[serde(...)]";
            return syn::Error::new(field.span(), msg).to_compile_error().into();
        }
        let ty = &field.ty;
        slices.push(quote!(::aio::compat::data::Slice::of::<<#ty as ::aio::compat::data::SliceType>::Cell>(#name)));
        slice_fields.push((name, i.clone()));
    }
    // `#[default(v)]` on a field (aio's `state: { nextId: 1 }`): its value in
    // a new cell and in saved data that lacks it; the rest, their type's default.
    let mut starts = Vec::new();
    for (i, field) in s.fields.iter_mut().enumerate() {
        let Some(a) = take(&mut field.attrs, "default") else { continue };
        if f.custom_default {
            let msg = "custom_default: the struct's own `impl Default` gives every value; drop #[default(..)]";
            return syn::Error::new(a.span(), msg).to_compile_error().into();
        }
        let v = match a.parse_args::<Expr>() {
            // A string literal for a `String` (or any type made from a `&str`).
            Ok(Expr::Lit(l)) if matches!(l.lit, syn::Lit::Str(_)) => quote!(::core::convert::Into::into(#l)),
            Ok(v) => v.to_token_stream(),
            Err(_) => {
                let msg = "#[default(value)]: the field's value in a new cell, e.g. #[default(1)]";
                return syn::Error::new(a.span(), msg).to_compile_error().into();
            }
        };
        starts.push((i, v));
    }
    if !slices.is_empty() && (!f.persist || !tables.is_empty()) {
        let msg = "#[aio_cell] fields need #[cell(persist)], and their #[table]s go on the field's cell type";
        return syn::Error::new(s.ident.span(), msg).to_compile_error().into();
    }
    if !f.persist && !tables.is_empty() {
        return syn::Error::new(s.ident.span(), "#[table] needs #[cell(persist)]").to_compile_error().into();
    }
    if !f.persist
        && (!transient.is_empty()
            || f.save.is_some()
            || f.restore.is_some()
            || f.recovered.is_some()
            || !f.retire.is_empty())
    {
        let msg = "#[transient], save, restore and retire need #[cell(persist)]";
        return syn::Error::new(s.ident.span(), msg).to_compile_error().into();
    }
    let name = &s.ident;
    let id = f.id.unwrap_or_else(|| snake(&name.to_string()));
    let version = f.version.unwrap_or(1);
    let (persist, shared) = (f.persist, f.shared);
    let migrate = f.migrate.map(|p| {
        quote! {
            fn migrate(old: ::aio::serde_json::Value, from: u32) -> ::std::result::Result<Self, ::std::string::String> {
                #p(old, from)
            }
            const MIGRATES: bool = true;
        }
    });
    let transient =
        (!transient.is_empty()).then(|| quote!(const TRANSIENT: &'static [&'static str] = &[#(#transient),*];));
    let server = (!hidden.is_empty()).then(|| quote!(const SERVER: &'static [&'static str] = &[#(#hidden),*];));
    // A copy never has its #[server] fields: reading one there fails loudly.
    let conceal = (shared && !(hidden.is_empty() && viewed.is_empty())).then(|| {
        let (fields, labels) =
            (hidden.iter().map(|h| format_ident!("{h}")), hidden.iter().map(|h| format!("{}.{h}", s.ident)));
        let (seen, seen_labels) =
            (viewed.iter().map(|h| format_ident!("{h}")), viewed.iter().map(|h| format!("{}.{h}", s.ident)));
        quote!(fn conceal(&mut self) {
            #(::aio::Hidden::conceal(&mut self.#fields, #labels);)*
            #(::aio::Hidden::name(&mut self.#seen, #seen_labels);)*
        })
    });
    let include = &f.include;
    let include =
        (!include.is_empty()).then(|| quote!(const PERSIST_INCLUDE: &'static [&'static str] = &[#(#include),*];));
    let tables = (!tables.is_empty()).then(|| {
        quote!(const TABLES: &'static [(&'static str, &'static str, ::std::option::Option<&'static str>, ::std::option::Option<::aio::columns::Columns>)] = &[#(#tables),*];)
    });
    // aio files are a native store's: a browser build has none.
    let (slice_names, slice_idents): (Vec<_>, Vec<_>) = slice_fields.into_iter().unzip();
    let slices = (!slices.is_empty()).then(|| {
        quote!(
            #[cfg(not(target_arch = "wasm32"))]
            const AIO_CELLS: &'static [::aio::compat::data::Slice] = &[#(#slices),*];
            #[cfg(not(target_arch = "wasm32"))]
            fn slice_json(&self, field: &str) -> ::std::option::Option<::aio::serde_json::Result<::aio::serde_json::Value>> {
                match field {
                    #(#slice_names => ::std::option::Option::Some(::aio::serde_json::to_value(&self.#slice_idents)),)*
                    _ => ::std::option::Option::None,
                }
            }
        )
    });
    let save = f.save.map(|p| quote!(fn save(&self) -> ::std::option::Option<Self> { Some(#p(self)) }));
    let restore = f.restore.map(|p| quote!(fn restore(self) -> Self { #p(self) }));
    let recovered = f.recovered.map(|p| {
        quote!(#[cfg(not(target_arch = "wasm32"))] fn recovered(self, r: &::aio::Recovered) -> Self { #p(self, r) })
    });
    let retire = &f.retire;
    let retire = (!retire.is_empty()).then(|| quote!(const RETIRED: &'static [&'static str] = &[#(#retire),*];));
    let gone = &f.retire_methods;
    let retire_methods =
        (!gone.is_empty()).then(|| quote!(const RETIRED_METHODS: &'static [&'static str] = &[#(#gone),*];));
    let transaction = f.transaction.map(|(serialize, warn)| {
        quote!(const TRANSACTION: ::std::option::Option<::aio::Transaction> = ::std::option::Option::Some(::aio::Transaction { serialize: #serialize, warn: #warn });)
    });
    let default = (!f.custom_default && starts.is_empty()).then(|| quote!(Default,));
    let starts = (!starts.is_empty()).then(|| {
        let values = s.fields.iter().enumerate().map(|(i, x)| {
            let m = match &x.ident {
                Some(id) => quote!(#id),
                None => syn::Index::from(i).to_token_stream(),
            };
            match starts.iter().find(|(at, _)| *at == i) {
                Some((_, v)) => quote!(#m: #v),
                None => quote!(#m: ::core::default::Default::default()),
            }
        });
        quote! {
            impl ::core::default::Default for #name {
                fn default() -> Self {
                    Self { #(#values),* }
                }
            }
        }
    });
    let coalesce = f.coalesce.then(|| {
        quote!(
            const COALESCE: bool = true;
        )
    });
    let log_changes = f.log_changes.then(|| {
        quote!(
            const LOG_CHANGES: bool = true;
        )
    });
    let unsaved = f.unsaved.then(|| {
        quote!(
            const SAVED: bool = false;
        )
    });
    let redact = f.redact.then(|| {
        quote!(
            const REDACT: bool = true;
        )
    });
    let quiet = f.quiet.then(|| {
        quote!(
            const DIAGNOSTICS: bool = false;
        )
    });
    let machine = match &f.machine {
        None => None,
        Some(field) => {
            let Some(ty) = s.fields.iter().find(|x| x.ident.as_ref() == Some(field)).map(|x| &x.ty) else {
                let msg = format!("machine = {field}: no field `{field}`");
                return syn::Error::new(field.span(), msg).to_compile_error().into();
            };
            Some(quote! {
                fn advance(&mut self, method: &str) -> ::aio::Result {
                    if let Some(next) = ::aio::machine::step(self.#field, method)? {
                        self.#field = next;
                    }
                    Ok(())
                }
                fn machine_errors(methods: &[&str]) -> ::std::vec::Vec<::std::string::String> {
                    ::aio::machine::errors::<#ty>(methods)
                }
                fn machine_ends() -> ::std::vec::Vec<::std::string::String> {
                    ::aio::machine::dead_ends::<#ty>().iter().map(|s| format!("{s:?}")).collect()
                }
            })
        }
    };
    let project = (!hidden.is_empty() || f.visible.is_some()).then(|| {
        let filtered = match &f.visible {
            Some(v) => quote!(::aio::serde_json::to_value(::aio::visible(#v, self, viewer))),
            None => quote!(::aio::serde_json::to_value(self)),
        };
        let screened = f.visible.is_some();
        quote! {
            const SCREENED: bool = #screened;
            fn project(&self, viewer: &::aio::Caller) -> ::aio::serde_json::Value {
                let _ = viewer;
                let mut v = #filtered.unwrap_or(::aio::serde_json::Value::Null);
                if let Some(m) = v.as_object_mut() {
                    #(m.remove(#hidden);)*
                }
                v
            }
        }
    });
    // Each field's place, and which differ: a view re-renders for its own.
    let members: Vec<syn::Member> = s
        .fields
        .iter()
        .enumerate()
        .map(|(i, x)| match &x.ident {
            Some(id) => syn::Member::Named(id.clone()),
            None => syn::Member::Unnamed(syn::Index::from(i)),
        })
        .collect();
    let field_names: Vec<String> = members
        .iter()
        .map(|m| match m {
            syn::Member::Named(id) => id.to_string(),
            syn::Member::Unnamed(i) => i.index.to_string(),
        })
        .collect();
    let field_tys = s.fields.iter().map(|x| &x.ty);
    // Each field checked in aio's words, before serde's derive says it in its own.
    let checks = s.fields.iter().filter(|x| !x.attrs.iter().any(|a| a.path().is_ident("serde"))).map(|x| {
        let ty = &x.ty;
        quote::quote_spanned!(ty.span()=> ::aio::cell_field::<#ty>();)
    });
    let bits = (0..members.len()).map(|i| i.min(63) as u32);
    let (lows, low): (Vec<_>, Vec<u32>) = members.iter().take(63).cloned().zip(0..).unzip();
    let fields = quote! {
        const FIELDS: &'static [::aio::Field] = &[#(::aio::Field {
            name: #field_names,
            at: ::core::mem::offset_of!(Self, #members),
            size: ::core::mem::size_of::<#field_tys>(),
        }),*];
        fn changed_fields(&self, other: &Self) -> u64 {
            let mut m = 0u64;
            #(if ::aio::big::differs(<Self as ::aio::CellData>::ID, #field_names, || self.#members != other.#members) { m |= 1u64 << #bits; })*
            m
        }
        fn take_fields(&mut self, from: &Self, mask: u64) {
            #(if mask & 1u64 << #low != 0 { self.#lows = ::core::clone::Clone::clone(&from.#lows); })*
        }
    };
    quote! {
        const _: fn() = || { #(#checks)* };
        #[derive(Clone, Debug, #default PartialEq, ::aio::serde::Serialize, ::aio::serde::Deserialize)]
        #[serde(crate = "::aio::serde", default)]
        #s
        #(#warned)*
        #starts

        impl ::aio::CellData for #name {
            const ID: &'static str = #id;
            const VERSION: u32 = #version;
            const PERSIST: bool = #persist;
            const SHARED: bool = #shared;
            #quiet
            #unsaved
            #coalesce
            #log_changes
            #redact
            #machine
            #migrate
            #project
            #transient
            #include
            #server
            #conceal
            #tables
            #slices
            #save
            #restore
            #recovered
            #retire
            #retire_methods
            #transaction
            #fields
        }
    }
    .into()
}

/// A field name's words: `apiKey`, `api_key` → api, key; `SEED_2` → seed, 2.
fn words(name: &str) -> Vec<String> {
    let (mut out, mut w, mut prev) = (vec![], String::new(), None::<char>);
    for c in name.chars() {
        let cut = match prev {
            _ if !c.is_ascii_alphanumeric() => {
                out.push(std::mem::take(&mut w));
                prev = None;
                continue;
            }
            Some(p) => (p.is_ascii_lowercase() && c.is_ascii_uppercase()) || (p.is_ascii_digit() != c.is_ascii_digit()),
            None => false,
        };
        if cut {
            out.push(std::mem::take(&mut w));
        }
        w.push(c.to_ascii_lowercase());
        prev = Some(c);
    }
    out.push(w);
    out.into_iter().filter(|w| !w.is_empty()).collect()
}

/// An unambiguous credential's name (aio's `isRefusableCredential`): a
/// password, passphrase or mnemonic; a private, API or secret key; an
/// access or auth token. Not a public one, nor what is only about one
/// (`password_at`, `api_key_id`).
fn credential(name: &str) -> bool {
    const ABOUT: &[&str] = &[
        "id", "ids", "type", "name", "count", "index", "idx", "at", "ref", "kind", "length", "len", "path", "mode",
        "status", "flag", "enabled", "visible", "label", "order", "version", "ms", "sec", "secs", "seconds", "bytes",
        "kb", "mb", "gb", "hz", "pct", "percent", "ratio", "rate", "total", "avg", "min", "max", "size", "width",
        "height", "duration", "elapsed",
    ];
    let w = words(name);
    if w.iter().any(|x| x == "pub" || x == "public") || w.last().is_some_and(|x| ABOUT.contains(&x.as_str())) {
        return false;
    }
    let pairs = [("private", "key"), ("api", "key"), ("secret", "key"), ("access", "token"), ("auth", "token")];
    w.iter().any(|x| ["password", "passwrd", "passphrase", "mnemonic"].contains(&x.as_str()))
        || w.windows(2).any(|p| pairs.contains(&(p[0].as_str(), p[1].as_str())))
}

/// A name that may be a secret (aio's warning tier): `enc`, `secret`,
/// `priv`, `key`, `seed`, `token`, `mnemonic`, `passphrase`, `password` among
/// its words, with no public hint and no identifier suffix.
fn secretish(name: &str) -> bool {
    const ABOUT: &[&str] = &["id", "ids", "name", "count", "at", "len", "length", "kind", "type", "index", "path"];
    let w = words(name);
    let public = w.iter().any(|x| x == "pub" || x == "public") || w.last().is_some_and(|x| ABOUT.contains(&x.as_str()));
    let risky = ["enc", "secret", "priv", "private", "key", "seed", "token", "mnemonic", "passphrase", "password"];
    !public && w.iter().any(|x| risky.contains(&x.as_str()))
}

fn snake(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

fn take(attrs: &mut Vec<Attribute>, name: &str) -> Option<Attribute> {
    let i = attrs.iter().position(|a| a.path().is_ident(name))?;
    Some(attrs.remove(i))
}

/// `Hidden<T>` (`aio::Hidden<T>`).
fn is_hidden(t: &Type) -> bool {
    matches!(t, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Hidden"))
}

fn is_cx(t: &Type) -> bool {
    let t = if let Type::Reference(r) = t { &*r.elem } else { t };
    matches!(t, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Cx"))
}

/// How a parameter is decoded and handed to the method: `&str` → String,
/// `&[T]` → Vec<T>, `&T` → T (passed borrowed), `Option<&…>` likewise
/// inside the option. Other borrowed shapes can't be decoded.
enum Pass {
    Value,
    Ref,
    OptDeref,
    OptRef,
}

fn deref_owned(e: &Type) -> (Type, bool) {
    match e {
        Type::Path(p) if p.path.is_ident("str") => (parse_quote!(::std::string::String), true),
        Type::Slice(s) => {
            let el = &s.elem;
            (parse_quote!(::std::vec::Vec<#el>), true)
        }
        _ => (e.clone(), false),
    }
}

fn owned(t: &Type) -> syn::Result<(Type, Pass)> {
    if let Type::Reference(r) = t {
        return Ok((deref_owned(&r.elem).0, Pass::Ref));
    }
    if let Type::Path(p) = t
        && let Some(seg) = p.path.segments.last()
        && seg.ident == "Option"
        && let PathArguments::AngleBracketed(a) = &seg.arguments
        && let Some(GenericArgument::Type(Type::Reference(r))) = a.args.first()
    {
        let (inner, deref) = deref_owned(&r.elem);
        return Ok((parse_quote!(::std::option::Option<#inner>), if deref { Pass::OptDeref } else { Pass::OptRef }));
    }
    if has_ref(t) {
        return Err(syn::Error::new(t.span(), "a cell method can't take this borrowed type: take it owned"));
    }
    Ok((t.clone(), Pass::Value))
}

fn has_ref(t: &Type) -> bool {
    quote!(#t).into_iter().any(|tt| matches!(tt, proc_macro2::TokenTree::Punct(p) if p.as_char() == '&'))
}

/// `Result<R>` → R, `Result` → (), no return → None (the method can't refuse).
fn ok_type(r: &ReturnType) -> syn::Result<Option<Type>> {
    let ReturnType::Type(_, t) = r else { return Ok(None) };
    if let Type::Path(p) = &**t
        && let Some(seg) = p.path.segments.last()
        && seg.ident == "Result"
    {
        return Ok(Some(match &seg.arguments {
            PathArguments::AngleBracketed(a) => match a.args.first() {
                Some(GenericArgument::Type(t)) => t.clone(),
                _ => parse_quote!(()),
            },
            _ => parse_quote!(()),
        }));
    }
    Err(syn::Error::new(t.span(), "a cell method returns aio::Result<T> (or nothing)"))
}

/// `aio::Handle`'s own `&self` methods (native and web): on a handle they win
/// over a trait's, always, so a cell method named like one is generated for
/// a door as `<name>_`. Closed: one more here would rename an app's calls, so
/// what `Handle` gains later is an associated fn (`Handle::verb(&h)`).
const HANDLE_METHODS: &[&str] = &[
    "busy",
    "by",
    "call_from",
    "checkpoint",
    "closing",
    "done",
    "enabled",
    "events",
    "export_snapshot",
    "listen",
    "listens_to",
    "load_snapshot",
    "on_change",
    "on_pending",
    "owns",
    "pause",
    "paused",
    "pending",
    "shutdown",
    "snapshot",
    "start",
    "state",
    "store",
    "tells",
    "travel",
    "until",
    "watch",
];

/// `#[methods] impl Todo { pub fn add(&mut self, cx: &Cx, title: String) -> Result<Id> … }`.
/// `#[invariant] fn …(&self) -> Result` runs after every method; `#[client]`
/// marks the methods clients may call over the network (see `client_rule`:
/// `role = "admin"`, `allow = f`, `predict = false`), and `#[methods(client)]`
/// (`#[methods(client(role = "member"))]`) every method without a rule of its
/// own, hooks and schedules aside; `#[redact]` keeps a
/// method's arguments off disk and out of `ax events` (the change it made
/// to the state is logged instead) and its cell's state out of problem reports;
/// `#[name("old")]` is a method's name in the log and on the wire, its fn
/// named otherwise (a fn renamed); a method named as one of `aio::Handle`'s
/// own (`start`) is called with a `_` on a handle: `h.start_()`, while
/// `h.start()` stays the handle's (`act!(start())` needs no `_`);
/// `#[coalesce]` logs a run of a method's calls as one event (a cursor's
/// steps: see `aio::Cell::COALESCED`); `#[derived] fn
/// …(&self, …) -> T` is a derived value (aio selector), cached through
/// `<Name>Derived` per state, or with `#[derived(reads = [rows, prices])]`
/// while those fields stay the same (aio's `memoLast`). A `pub async fn`
/// awaits I/O inline (see `lower`), `#[ttl("1m")]` reuses its answer, and
/// `#[mode(newest)]` / `#[mode(first)]` / `#[mode(parallel)]` say what a second call does while one runs.
/// `#[every("5m")]` or `#[cron("0 9 * * 1")]` (`, skip_if_running`) on a
/// method without arguments runs it on that schedule (`aio::Declared`).
#[proc_macro_attribute]
pub fn methods(attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut imp = parse_macro_input!(item as ItemImpl);
    match opened(&mut imp, attr.into()).and_then(|()| expand(&mut imp)) {
        Ok(t) => t.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

/// A method a handle calls: `pub fn (&mut self, …)`.
fn callable(f: &syn::ImplItemFn) -> bool {
    matches!(f.vis, Visibility::Public(_))
        && matches!(f.sig.inputs.first(), Some(FnArg::Receiver(r)) if r.reference.is_some() && r.mutability.is_some())
}

/// `#[methods(client)]`, `#[methods(client(role = "…"))]`: that `#[client]`
/// rule on each method without its own. A hook or a schedule is the app's
/// to run: it stays closed unless it says `#[client]` itself.
fn opened(imp: &mut ItemImpl, attr: Tokens) -> syn::Result<()> {
    if attr.is_empty() {
        return Ok(());
    }
    let m: syn::Meta = syn::parse2(attr)?;
    if !m.path().is_ident("client") {
        return Err(syn::Error::new(m.span(), "#[methods], #[methods(client)] or #[methods(client(role = \"…\"))]"));
    }
    let rule: Attribute = parse_quote!(#[#m]);
    client_rule(&rule)?;
    const OWN: [&str; 8] = ["client", "derived", "invariant", "on_start", "on_stop", "on_aio", "every", "cron"];
    for it in &mut imp.items {
        if let ImplItem::Fn(f) = it
            && callable(f)
            && !f.attrs.iter().any(|a| OWN.iter().any(|o| a.path().is_ident(o)))
        {
            f.attrs.push(rule.clone());
        }
    }
    Ok(())
}

/// What a door calls method fn `m`: its name, or `<m>_` where the door's own
/// would win (`Handle`'s, `Door`'s `call` and `read`).
fn on_door(m: &Ident) -> Ident {
    let n = m.to_string();
    match n == "call" || n == "read" || HANDLE_METHODS.contains(&n.as_str()) {
        true => format_ident!("{n}_", span = m.span()),
        false => m.clone(),
    }
}

/// The fields of `self` a method body reads (sorted, once each), or `None`
/// when it may read any (`self` passed on, a method of `self` called). A
/// field only assigned whole (`self.f = …`, `self.f.g = …`) is a blind
/// write, not a read. Inside a macro (`in_macro`) every field counts as read.
fn reads(body: Tokens, in_macro: bool) -> Option<Vec<String>> {
    use proc_macro2::{Delimiter, TokenTree as T};
    let t: Vec<T> = body.into_iter().collect();
    let punct = |i: usize, c: char| matches!(t.get(i), Some(T::Punct(p)) if p.as_char() == c);
    let mut out = vec![];
    for (i, tt) in t.iter().enumerate() {
        match tt {
            T::Group(g) => {
                let mac = i > 0 && punct(i - 1, '!') && g.delimiter() != Delimiter::None;
                out.extend(reads(g.stream(), in_macro || mac)?);
            }
            T::Ident(id) if id == "self" => {
                if punct(i + 1, ':') {
                    continue; // `self::item`, a path
                }
                let Some(T::Ident(field)) = t.get(i + 2).filter(|_| punct(i + 1, '.')) else { return None };
                let mut end = i + 3;
                if matches!(t.get(end), Some(T::Group(g)) if g.delimiter() == Delimiter::Parenthesis) || punct(end, ':')
                {
                    return None; // a method of `self`
                }
                while punct(end, '.') && matches!(t.get(end + 1), Some(T::Ident(_))) {
                    end += 2;
                }
                let blind = !in_macro && punct(end, '=') && !punct(end + 1, '=') && !punct(end + 1, '>');
                if !blind {
                    out.push(field.to_string());
                }
            }
            _ => {}
        }
    }
    out.sort();
    out.dedup();
    Some(out)
}

fn expand(imp: &mut ItemImpl) -> syn::Result<Tokens> {
    let ty = imp.self_ty.clone();
    let Type::Path(tp) = &*ty else { return Err(syn::Error::new(ty.span(), "#[methods] goes on `impl Cell`")) };
    let Some(type_name) = tp.path.segments.last().map(|s| s.ident.clone()) else {
        return Err(syn::Error::new(ty.span(), "#[methods] goes on `impl Cell`: a type by its name"));
    };
    let calls = format_ident!("{}Calls", type_name);
    let typed = format_ident!("{}Typed", type_name);
    let derived_trait = format_ident!("{}Derived", type_name);
    let (mut arms, mut names, mut clients, mut invs, mut sigs, mut bodies) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    let (mut dsigs, mut dbodies, mut typed_fns) = (vec![], vec![], vec![]);
    let (mut steps, mut rules, mut unpredicted, mut redacted, mut said) = (vec![], vec![], vec![], vec![], vec![]);
    let (mut schedules, mut coalesced, mut asyncs, mut ttls, mut reads_of) = (vec![], vec![], vec![], vec![], vec![]);
    // A method that takes `cx` (or is async) may ask for effects, schedules
    // and answers: none does, and a page's cell links none of their running.
    let mut uses_cx = false;
    let mut skipping: Vec<String> = vec![];
    let mut untraveled: Vec<String> = vec![];
    let (mut on_start, mut on_stop, mut on_aio) = (None, None, None);
    let mut doors: Vec<Ident> = vec![];
    for it in &mut imp.items {
        let ImplItem::Fn(f) = it else { continue };
        if let Some(d) = take(&mut f.attrs, "derived") {
            let (sig, body) = derive_one(&ty, &f.sig, &d)?;
            dsigs.push(sig);
            dbodies.push(body);
            continue;
        }
        let inv = take(&mut f.attrs, "invariant").is_some();
        // `#[name("start")]`: its name on the wire and in the log, the fn's own
        // aside (a port keeps aio's names, also those `Handle` has).
        // `#[name = "start"]` (0.5's compat branch) reads the same.
        let named = take(&mut f.attrs, "name");
        let mname = match &named {
            Some(a) => {
                let n: LitStr = match &a.meta {
                    syn::Meta::NameValue(nv) => match &nv.value {
                        syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) => s.clone(),
                        v => return Err(syn::Error::new(v.span(), "#[name(\"…\")]: a string")),
                    },
                    _ => a.parse_args()?,
                };
                if n.value().is_empty() || n.value().starts_with('$') || n.value().contains('.') {
                    return Err(syn::Error::new(n.span(), "a method's name is not empty and has no `$` or `.`"));
                }
                n.value()
            }
            None => f.sig.ident.to_string(),
        };
        let ttl = match take(&mut f.attrs, "ttl") {
            Some(a) if f.sig.asyncness.is_none() => {
                return Err(syn::Error::new(a.span(), "#[ttl] goes on a `pub async fn` method"));
            }
            Some(a) => Some(span(&a.parse_args()?, "i64", "#[ttl]")?),
            None => None,
        };
        if take(&mut f.attrs, "skip_travel").is_some() {
            untraveled.push(mname.clone());
        }
        let client = take(&mut f.attrs, "client");
        let redact = take(&mut f.attrs, "redact");
        let coalesce = take(&mut f.attrs, "coalesce");
        let long = take(&mut f.attrs, "long");
        if let Some(a) = take(&mut f.attrs, "skip_if_running") {
            if f.sig.asyncness.is_none() {
                return Err(syn::Error::new(
                    a.span(),
                    "#[skip_if_running] goes on a `pub async fn` method: a plain one never runs on",
                ));
            }
            skipping.push(mname.clone());
        }
        if let Some(a) = &long
            && f.sig.asyncness.is_none()
        {
            return Err(syn::Error::new(a.span(), "#[long] goes on a `pub async fn` method"));
        }
        // `#[long]`: no ceiling; `#[long("2m")]`: its own (aio's per-method timeout).
        let ceiling = match &long {
            None => lower::Ceiling::App,
            Some(a) if matches!(a.meta, syn::Meta::Path(_)) => lower::Ceiling::None,
            Some(a) => lower::Ceiling::Ms(span(&a.parse_args()?, "u64", "#[long]")?),
        };
        let mode = match take(&mut f.attrs, "mode") {
            Some(a) if f.sig.asyncness.is_none() => {
                return Err(syn::Error::new(a.span(), "#[mode(..)] goes on a `pub async fn` method"));
            }
            Some(a) => match a.parse_args::<Ident>()?.to_string().as_str() {
                "newest" => quote!(::aio::Mode::Newest),
                "first" => quote!(::aio::Mode::First),
                "queue" => quote!(::aio::Mode::Queue),
                "parallel" => quote!(::aio::Mode::Parallel),
                _ => {
                    return Err(syn::Error::new(
                        a.span(),
                        "#[mode(newest)], #[mode(first)], #[mode(queue)] or #[mode(parallel)]",
                    ));
                }
            },
            None => quote!(::aio::Mode::Queue),
        };
        let hooks = [("on_start", &mut on_start), ("on_stop", &mut on_stop), ("on_aio", &mut on_aio)];
        let hook = hooks.into_iter().find_map(|(h, slot)| take(&mut f.attrs, h).map(|a| (h, a, slot)));
        let timed = ["every", "cron"].into_iter().find_map(|h| take(&mut f.attrs, h).map(|a| (h, a)));
        let m = f.sig.ident.clone();
        let scheduled = timed.is_some();
        if inv {
            invs.push(m);
            continue;
        }
        let callable = callable(f);
        if let Some((h, a, slot)) = hook {
            let args = f.sig.inputs.iter().skip(1).filter(|a| !matches!(a, FnArg::Typed(pt) if is_cx(&pt.ty))).count();
            if !callable || args > 0 || f.sig.asyncness.is_some() {
                let why = format!("#[{h}] goes on a `pub fn (&mut self)` method (a `cx: &Cx` may follow)");
                return Err(syn::Error::new(a.span(), why));
            }
            if slot.is_some() {
                return Err(syn::Error::new(a.span(), format!("a cell has one #[{h}] method")));
            }
            *slot = Some(mname.clone());
        }
        if let Some((h, a)) = timed {
            let args = f.sig.inputs.iter().skip(1).filter(|a| !matches!(a, FnArg::Typed(pt) if is_cx(&pt.ty))).count();
            if !callable || args > 0 {
                let why = format!("#[{h}] goes on a `pub fn (&mut self)` method (a `cx: &Cx` may follow)");
                return Err(syn::Error::new(a.span(), why));
            }
            let (every, cron, skip) = schedule(h, &a)?;
            schedules
                .push(quote!(::aio::Declared { method: #mname, every: #every, cron: #cron, skip_if_running: #skip }));
            uses_cx = true;
        }
        if !callable {
            if let Some(a) = named {
                return Err(syn::Error::new(a.span(), "#[name] goes on a `pub fn (&mut self, …)` method"));
            }
            if let Some(c) = client {
                return Err(syn::Error::new(c.span(), "#[client] goes on a `pub fn (&mut self, …)` method"));
            }
            if let Some(r) = redact {
                return Err(syn::Error::new(r.span(), "#[redact] goes on a `pub fn (&mut self, …)` method"));
            }
            if let Some(c) = coalesce {
                return Err(syn::Error::new(c.span(), "#[coalesce] goes on a `pub fn (&mut self, …)` method"));
            }
            if ttl.is_some() || long.is_some() {
                let what = if ttl.is_some() { "#[ttl]" } else { "#[long]" };
                return Err(syn::Error::new(f.sig.span(), format!("{what} goes on a `pub async fn` method")));
            }
            continue;
        }
        if names.contains(&mname) {
            return Err(syn::Error::new(m.span(), format!("two methods are named `{mname}`")));
        }
        // `start` beside a fn `start_`: one name on a handle for both.
        let door = on_door(&m);
        if doors.contains(&door) {
            let own = door.to_string().trim_end_matches('_').to_string();
            let why = format!(
                "`{door}` is what a handle calls this cell's `{own}` (`aio::Handle` or `aio::Door` has a `{own}` \
                 of its own): rename one of the two fns"
            );
            return Err(syn::Error::new(m.span(), why));
        }
        doors.push(door.clone());
        let says = (door != m).then(|| {
            let doc = format!("The cell's `{m}`: on a handle `{m}` is the handle's own.");
            quote!(#[doc = #doc])
        });
        let is_async = f.sig.asyncness.is_some();
        // What the method answers: an async one's own type, before it is lowered.
        let ok = ok_type(&f.sig.output)?;
        if is_async {
            let read = match reads(f.block.to_token_stream(), false) {
                Some(fs) => quote!(::std::option::Option::Some(&[#(#fs),*])),
                None => quote!(::std::option::Option::None),
            };
            reads_of.push(quote!((#mname, #read)));
            let Some(r) = ok.clone() else {
                return Err(syn::Error::new(
                    f.sig.span(),
                    "an async method returns aio::Result<T>: a step after an await may refuse",
                ));
            };
            let named = mode.to_string();
            let effect = ["Newest", "Parallel"].iter().any(|m| named.contains(m)).then(|| mode.clone());
            let l = lower::lower(f, &mname, r, ttl.clone(), ceiling, effect, named.contains("First"))?;
            steps.extend(l.fns.into_iter().map(ImplItem::Fn));
            arms.extend(l.arms);
            asyncs.push(quote!((#mname, #mode)));
            if ttl.is_some() {
                ttls.push(mname.clone());
            }
        }
        if redact.is_some() {
            redacted.push(mname.clone());
        }
        if let Some(c) = &coalesce {
            // Its run is logged as its last call: an async step, a redacted
            // argument or a schedule would lose what the others did.
            if f.sig.asyncness.is_some() || redact.is_some() || scheduled {
                let why =
                    "#[coalesce] goes on a plain `pub fn (&mut self, …)` method: not async, #[redact] or scheduled";
                return Err(syn::Error::new(c.span(), why));
            }
            coalesced.push(mname.clone());
        }
        let (mut cx, mut vars, mut des, mut pass, mut params) = (None, vec![], vec![], vec![], vec![]);
        for (i, a) in f.sig.inputs.iter().skip(1).enumerate() {
            let FnArg::Typed(pt) = a else { continue };
            if i == 0 && is_cx(&pt.ty) {
                cx = Some(quote!(cx,));
                uses_cx = true;
                continue;
            }
            let v = match &*pt.pat {
                Pat::Ident(p) => p.ident.clone(),
                _ => format_ident!("a{i}"),
            };
            let (de, how) = owned(&pt.ty)?;
            let t = &pt.ty;
            pass.push(match how {
                Pass::Value => quote!(#v),
                Pass::Ref => quote!(&#v),
                Pass::OptDeref => quote!(#v.as_deref()),
                Pass::OptRef => quote!(#v.as_ref()),
            });
            params.push(quote!(#v: #t));
            des.push(de);
            vars.push(v);
        }
        let run = quote!(self.#m(#cx #(#pass),*));
        uses_cx |= is_async;
        let run = if is_async {
            let ttl = match ttl {
                Some(ms) => quote!(Some((::aio::call_key(cx, #mname, &::aio::json(&(#(&#vars,)*))?)?, #ms))),
                None => quote!(::std::option::Option::None),
            };
            quote! {
                let __aio_ttl = #ttl;
                let __aio_r = #run;
                ::aio::finish(self, cx, __aio_r, __aio_ttl)
            }
        } else if ok.is_some() {
            quote!(::aio::ret(#run))
        } else {
            quote!({ #run; Ok(::aio::serde_json::Value::Null) })
        };
        // Decoded as one tuple; a refusal names the argument.
        let labels: Vec<String> = vars.iter().map(|v| v.to_string()).collect();
        let decode =
            |args: Tokens| quote!(let (#(#vars,)*): (#(#des,)*) = ::aio::args_named(#args, #mname, &[#(#labels),*])?;);
        let decoded = decode(quote!(args));
        arms.push(quote! {
            #mname => {
                #decoded
                #run
            }
        });
        let r = ok.clone().unwrap_or_else(|| parse_quote!(()));
        let text = |t: Tokens| t.to_string().replace(' ', "").replace(',', ", ");
        let ps: Vec<String> = params.iter().map(|p| text(p.clone()).replacen(':', ": ", 1)).collect();
        let prefix = if is_async { "async " } else { "" };
        said.push(format!("{prefix}{mname}({}) -> {}", ps.join(", "), text(quote!(#r))));
        if is_async {
            typed_fns.push(quote! {
                pub fn #m(&self, #(#params),*) -> ::aio::Result<::aio::Answer<#r>> { #calls::#door(&self.0, #(#vars),*) }
            });
            sigs.push(quote!(#says fn #door(&self, #(#params),*) -> ::aio::Result<::aio::Answer<#r>>;));
            bodies.push(quote! {
                fn #door(&self, #(#params),*) -> ::aio::Result<::aio::Answer<#r>> {
                    ::aio::Door::<#ty>::ask(self, #mname, ::aio::json(&(#(&#vars,)*))?).map(::aio::Answer::typed)
                }
            });
        } else {
            typed_fns.push(quote! {
                pub fn #m(&self, #(#params),*) -> ::aio::Result<#r> { #calls::#door(&self.0, #(#vars),*) }
            });
            sigs.push(quote!(#says fn #door(&self, #(#params),*) -> ::aio::Result<#r>;));
            bodies.push(quote! {
                fn #door(&self, #(#params),*) -> ::aio::Result<#r> {
                    ::aio::typed(::aio::Door::<#ty>::call(self, #mname, ::aio::json(&(#(&#vars,)*))?))
                }
            });
        }
        if let Some(c) = &client {
            let (role, allow, predict) = client_rule(c)?;
            if !predict {
                // Its answer comes from the server, later: the call itself returns nothing.
                if ok.as_ref().is_some_and(|t| quote!(#t).to_string() != "()") {
                    return Err(syn::Error::new(
                        f.sig.output.span(),
                        "a predict = false method returns nothing: its answer comes from the server later (aio::confirmed)",
                    ));
                }
                unpredicted.push(mname.clone());
            }
            let role = role.map(|r| {
                let why = format!("needs the role {}", r.value());
                quote!(if who.role.as_deref() != Some(#r) { return Err(::aio::Rejected::denied(method, #why)); })
            });
            let allow = allow.map(|p| {
                let rule = quote!(#p).to_string().replace(' ', "");
                let decoded = decode(quote!(args.clone()));
                quote! {
                    #decoded
                    ::aio::allowed(method, #rule, || #p(self, who, #(#pass),*))?;
                }
            });
            rules.push(quote!(#mname => { #role #allow Ok(()) }));
            clients.push(mname.clone());
        }
        names.push(mname);
    }
    imp.items.extend(steps);
    let derived = (!dsigs.is_empty()).then(|| {
        quote! {
            /// The `#[derived]` values, cached: `state.f()` on an `Arc` of the
            /// cell (`h.state()`, a view's reader) computes once per state and
            /// arguments; on a plain `&Cell` it is the uncached fn.
            pub trait #derived_trait {
                #(#dsigs)*
            }

            impl #derived_trait for ::std::sync::Arc<#ty> {
                #(#dbodies)*
            }
        }
    });
    let allow = (!rules.is_empty()).then(|| {
        quote! {
            #[allow(unused_variables)]
            fn allow(&self, who: &::aio::Caller, method: &str, args: &::aio::serde_json::Value) -> ::aio::Result {
                match method {
                    #(#rules)*
                    _ => Err(::aio::Rejected::denied(method, "is not a #[client] method")),
                }
            }
        }
    });
    let on_start = on_start.map(|m| quote!(const ON_START: Option<&'static str> = Some(#m);));
    let on_stop = on_stop.map(|m| quote!(const ON_STOP: Option<&'static str> = Some(#m);));
    // `aio::compat::on_aio` builds only with aio-rs's feature `compat` (it says so).
    let aio_gate = on_aio.as_ref().map(|m| quote!(const _: &str = ::aio::compat::on_aio(#m);));
    let on_aio = on_aio.map(|m| quote!(const ON_AIO: Option<&'static str> = Some(#m);));
    Ok(quote! {
        #imp

        #aio_gate

        impl ::aio::Cell for #ty {
            #allow
            const METHODS: &'static [&'static str] = &[#(#names),*];
            const SIGNATURES: &'static [&'static str] = &[#(#said),*];
            const CLIENT: &'static [&'static str] = &[#(#clients),*];
            const UNPREDICTED: &'static [&'static str] = &[#(#unpredicted),*];
            const REDACTED: &'static [&'static str] = &[#(#redacted),*];
            const COALESCED: &'static [&'static str] = &[#(#coalesced),*];
            const SCHEDULES: &'static [::aio::Declared] = &[#(#schedules),*];
            const ASYNC: &'static [(&'static str, ::aio::Mode)] = &[#(#asyncs),*];
            const TTL: &'static [&'static str] = &[#(#ttls),*];
            const SKIP_IF_RUNNING: &'static [&'static str] = &[#(#skipping),*];
            const UNTRAVELED: &'static [&'static str] = &[#(#untraveled),*];
            const READS: &'static [(&'static str, ::std::option::Option<&'static [&'static str]>)] = &[#(#reads_of),*];
            const USES_CX: bool = #uses_cx;
            #on_start
            #on_stop
            #on_aio
            #[allow(unused_variables)]
            fn apply(&mut self, cx: &::aio::Cx, method: &str, args: ::aio::serde_json::Value)
                -> ::aio::Result<::aio::serde_json::Value> {
                match method {
                    #(#arms)*
                    _ => Err(::aio::Rejected::unknown(method)),
                }
            }
            fn check(&self) -> ::aio::Result {
                #(self.#invs()?;)*
                Ok(())
            }
        }

        /// Typed calls through any door (a store handle, a UI client, a test).
        pub trait #calls {
            #(#sigs)*
        }

        impl<D: ::aio::Door<#ty> + ?Sized> #calls for D {
            #(#bodies)*
        }

        /// The typed calls as a value's own methods: what `act!` calls, and
        /// `client!`'s state (`todo().add(x)`), which it derefs to.
        #[doc(hidden)]
        #[derive(Clone)]
        pub struct #typed<P>(P);

        impl<P: ::aio::Door<#ty>> #typed<P> {
            #(#typed_fns)*
        }

        impl<P: ::std::ops::Deref> ::std::ops::Deref for #typed<P> {
            type Target = P::Target;
            fn deref(&self) -> &P::Target {
                &self.0
            }
        }

        impl ::aio::Typed for #ty {
            type Calls<P: ::aio::Door<Self>> = #typed<P>;
            fn calls<P: ::aio::Door<Self>>(door: P) -> #typed<P> {
                #typed(door)
            }
        }

        #derived
    })
}

/// `#[every(300_000)]`, `#[every("5m")]` or `#[cron("0 9 * * 1")]`,
/// each optionally `, skip_if_running`: its `every`, `cron` and skip flag.
fn schedule(h: &str, a: &Attribute) -> syn::Result<(Tokens, Tokens, bool)> {
    let parts = a.parse_args_with(syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated)?;
    let mut it = parts.iter();
    let lit = |e: Option<&Expr>| match e {
        Some(Expr::Lit(l)) => Some(l.lit.clone()),
        _ => None,
    };
    let bad = |why: &str| Err(syn::Error::new(a.span(), format!("#[{h}]: {why}")));
    let (every, cron) = match (h, lit(it.next())) {
        ("every", Some(l @ (syn::Lit::Int(_) | syn::Lit::Str(_)))) => (Some(span(&l, "i64", "#[every]")?), None),
        ("cron", Some(syn::Lit::Str(s))) => (None, Some(s.value())),
        ("every", _) => return bad("give the interval: #[every(\"5m\")] or #[every(300_000)]"),
        _ => return bad("give the expression: #[cron(\"0 9 * * 1\")]"),
    };
    let skip = match it.next() {
        None => false,
        Some(Expr::Path(p)) if p.path.is_ident("skip_if_running") && it.next().is_none() => true,
        Some(_) => return bad("after the timing, only `skip_if_running`"),
    };
    let every = match every {
        Some(ms) => quote!(Some(#ms)),
        None => quote!(None),
    };
    let cron = match cron {
        Some(c) => quote!(Some(#c)),
        None => quote!(None),
    };
    Ok((every, cron, skip))
}

/// A `#[every]`, `#[ttl]` or `#[long]` value as `ty` ms: a number of ms,
/// checked here, or a span (`"5m"`) that aio's one span parser
/// (`aio::config::span_ms`) works out as the app builds, refusing it there
/// if it is none.
fn span(lit: &syn::Lit, ty: &str, what: &str) -> syn::Result<Tokens> {
    let ty = format_ident!("{ty}");
    match lit {
        syn::Lit::Int(n) if n.base10_parse::<u64>()? == 0 => {
            Err(syn::Error::new(n.span(), format!("{what}: ms must be > 0")))
        }
        syn::Lit::Int(n) => Ok(quote!(#n)),
        syn::Lit::Str(s) => Ok(quote::quote_spanned!(s.span()=> ::aio::__span_ms!(#ty, #s, #what))),
        _ => Err(syn::Error::new(lit.span(), format!("{what}: a span (\"5m\") or a number of ms"))),
    }
}

/// `#[client]`: any client that got in (with the key, or signed in);
/// `role = "admin"`: only a session with that role now; `allow = f`
/// (`fn(&Self, &Caller, <the method's arguments>) -> bool`): as `f` says on
/// the state the call would run on (row-level rules). Both: both must pass.
/// `predict = false`: a synced copy never shows it before the server ran it
/// (payments, auth, ledgers: where a preview would lie).
fn client_rule(a: &Attribute) -> syn::Result<(Option<LitStr>, Option<Path>, bool)> {
    let (mut role, mut allow, mut predict) = (None, None, true);
    if matches!(a.meta, syn::Meta::Path(_)) {
        return Ok((role, allow, predict));
    }
    a.parse_nested_meta(|m| {
        if m.path.is_ident("role") {
            let r: LitStr = m.value()?.parse()?;
            // A string is a role name; these read like "everyone" or "no one".
            if ["", "none", "all", "true", "false", "public", "any", "*"].contains(&r.value().to_lowercase().as_str()) {
                return Err(syn::Error::new(r.span(), "role = names one role: for any client write #[client]"));
            }
            role = Some(r);
        } else if m.path.is_ident("allow") {
            allow = Some(m.value()?.parse()?);
        } else if m.path.is_ident("predict") {
            predict = m.value()?.parse::<syn::LitBool>()?.value;
        } else {
            return Err(m.error("unknown #[client] rule: expected role = \"…\", allow = f or predict = false"));
        }
        Ok(())
    })?;
    Ok((role, allow, predict))
}

/// One `#[derived] fn f(&self, …) -> R`: its cached twin on `Arc<Cell>`
/// (what handles, copies and views hold). The key is the state's `Arc` (with
/// `#[derived(reads = [a, b])]`: its fields `a` and `b`, aio memoLast's deps,
/// so a commit elsewhere, a cursor step, keeps the answer), a
/// `&Arc<Other>` parameter's `Arc` (a cell it reads), and every other
/// argument's owned value.
fn derive_one(ty: &Type, sig: &syn::Signature, attr: &Attribute) -> syn::Result<(Tokens, Tokens)> {
    let at = attr.span();
    let mut reads: Option<Vec<syn::Member>> = None;
    if !matches!(attr.meta, syn::Meta::Path(_)) {
        attr.parse_nested_meta(|m| {
            if !m.path.is_ident("reads") {
                return Err(m.error("expected #[derived] or #[derived(reads = [field, …])]"));
            }
            let list: syn::ExprArray = m.value()?.parse()?;
            let fields = list.elems.iter().map(|e| match e {
                Expr::Path(p) if let Some(id) = p.path.get_ident() => Ok(syn::Member::Named(id.clone())),
                e => Err(syn::Error::new(e.span(), "reads = [field, …]: the state's fields it reads")),
            });
            reads = Some(fields.collect::<syn::Result<_>>()?);
            Ok(())
        })?;
    }
    if !matches!(sig.inputs.first(), Some(FnArg::Receiver(r)) if r.reference.is_some() && r.mutability.is_none()) {
        return Err(syn::Error::new(at, "#[derived] goes on a `fn (&self, …) -> T`: it reads, never changes"));
    }
    let ReturnType::Type(_, r) = &sig.output else {
        return Err(syn::Error::new(at, "a #[derived] fn returns its value"));
    };
    if has_ref(r) {
        return Err(syn::Error::new(r.span(), "a #[derived] value is kept: return it owned"));
    }
    let m = &sig.ident;
    let (mut params, mut vars, mut kinds, mut keys) = (vec![], vec![], vec![], vec![]);
    for (i, a) in sig.inputs.iter().skip(1).enumerate() {
        let FnArg::Typed(pt) = a else { continue };
        let v = match &*pt.pat {
            Pat::Ident(p) => p.ident.clone(),
            _ => format_ident!("a{i}"),
        };
        let t = &pt.ty;
        let (kind, key) = match &**t {
            Type::Reference(rf) => match arc_of(&rf.elem) {
                Some(cell) => (quote!(::aio::Ver<#cell>), quote!(::aio::Ver::of(#v))),
                None => {
                    let e = &rf.elem;
                    (quote!(<#e as ::std::borrow::ToOwned>::Owned), quote!(::std::borrow::ToOwned::to_owned(#v)))
                }
            },
            _ if has_ref(t) => {
                return Err(syn::Error::new(t.span(), "a #[derived] fn can't take this borrowed type: take it owned"));
            }
            _ => (quote!(#t), quote!(::std::clone::Clone::clone(&#v))),
        };
        params.push(quote!(#v: #t));
        vars.push(v);
        kinds.push(kind);
        keys.push(key);
    }
    let (state_kind, state_key) = match &reads {
        None => (quote!(::aio::Ver<#ty>), quote!(::aio::Ver::of(self))),
        Some(f) => (quote!(::aio::Reads<#ty>), quote!(::aio::Reads::of(self, |a, b| true #(&& a.#f == b.#f)*))),
    };
    Ok((
        quote!(fn #m(&self, #(#params),*) -> #r;),
        quote! {
            fn #m(&self, #(#params),*) -> #r {
                static MEMO: ::aio::Derived<(#state_kind, #(#kinds,)*), #r> = ::aio::Derived::new();
                MEMO.get((#state_key, #(#keys,)*), || <#ty>::#m(self, #(#vars),*))
            }
        },
    ))
}

/// `Arc<T>` → T.
fn arc_of(t: &Type) -> Option<&Type> {
    let Type::Path(p) = t else { return None };
    let seg = p.path.segments.last().filter(|s| s.ident == "Arc")?;
    let PathArguments::AngleBracketed(a) = &seg.arguments else { return None };
    match a.args.first() {
        Some(GenericArgument::Type(t)) => Some(t),
        _ => None,
    }
}

/// `#[aio::data]` on a struct or enum a cell keeps (a field's type, a
/// method's argument): it is saved and sent, so it derives serde's
/// `Serialize` and `Deserialize` through aio's own serde (the app needs no
/// serde dependency). Other derives are the app's:
/// `#[aio::data] #[derive(Clone, Debug, Default, PartialEq)] pub struct Note { .. }`.
/// A struct that derives `Default` there reads a field its saved data lacks
/// at that default (serde's `#[serde(default)]`), so a field added later
/// needs nothing.
#[proc_macro_attribute]
pub fn data(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        let e = syn::Error::new(Tokens::from(attr).span(), "#[aio::data] takes nothing");
        return e.to_compile_error().into();
    }
    let item = Tokens::from(item);
    let default = data_defaults(&item).then(|| quote!(#[serde(default)]));
    quote! {
        #[derive(::aio::serde::Serialize, ::aio::serde::Deserialize)]
        #[serde(crate = "::aio::serde")]
        #default
        #item
    }
    .into()
}

/// Does saved data that lacks a field of this `#[aio::data]` item read it at
/// the item's `Default`? A struct of named fields that derives `Default`
/// below the attribute, with no generics and no `#[serde(default)]` of its
/// own: a field added later then reads older data.
fn data_defaults(item: &Tokens) -> bool {
    let Ok(d) = syn::parse2::<syn::DeriveInput>(item.clone()) else { return false };
    let named = matches!(&d.data, syn::Data::Struct(s) if matches!(s.fields, syn::Fields::Named(_)));
    let has = |attr: &str, word: &str| {
        d.attrs.iter().filter(|a| a.path().is_ident(attr)).any(|a| {
            let mut found = false;
            // A word of the list, at any depth (`derive(Clone, Default)`, `serde(default)`).
            _ = a.parse_nested_meta(|m| {
                found |= m.path.segments.last().is_some_and(|s| s.ident == word);
                if m.input.peek(syn::Token![=]) {
                    _ = m.value()?.parse::<syn::Expr>()?;
                }
                Ok(())
            });
            found
        })
    };
    named && d.generics.params.is_empty() && has("derive", "Default") && !has("serde", "default")
}

/// `aio::credits!()`: the app's credits (`ax build` writes them, `AIORT_CREDITS`
/// names the file), `None` in a build ax didn't make. The `option_env!` makes
/// cargo build the app again when the variable changes.
#[proc_macro]
pub fn credits(input: TokenStream) -> TokenStream {
    if !input.is_empty() {
        return syn::Error::new(Tokens::from(input).span(), "aio::credits!() takes nothing")
            .into_compile_error()
            .into();
    }
    let text = match std::env::var("AIORT_CREDITS") {
        Ok(p) if !p.is_empty() => quote!(::core::option::Option::Some(::core::include_str!(#p))),
        _ => quote!(::core::option::Option::None),
    };
    quote!({
        const _: ::core::option::Option<&str> = ::core::option_env!("AIORT_CREDITS");
        let credits: ::core::option::Option<&'static str> = #text;
        credits
    })
    .into()
}

/// `#[derive(Lit)]` on an `aio.toml` type (in aio-config): it writes itself
/// as the Rust expression that makes it (`aio::config::Lit`), so an app's
/// config is parsed when the app is built, never when it runs. Its path is
/// named from `aio`, which re-exports each module under the same name.
#[proc_macro_derive(Lit)]
pub fn lit(item: TokenStream) -> TokenStream {
    lit_impl(&parse_macro_input!(item as syn::DeriveInput)).into()
}

fn lit_impl(input: &syn::DeriveInput) -> Tokens {
    let name = &input.ident;
    let at = quote!(concat!(module_path!(), "::", stringify!(#name)));
    let arms: Vec<Tokens> = match &input.data {
        syn::Data::Struct(s) => vec![lit_arm(quote!(Self), at, &s.fields)],
        syn::Data::Enum(e) => e
            .variants
            .iter()
            .map(|v| {
                let id = &v.ident;
                lit_arm(quote!(Self::#id), quote!(concat!(#at, "::", stringify!(#id))), &v.fields)
            })
            .collect(),
        syn::Data::Union(u) => {
            return syn::Error::new(u.union_token.span, "#[derive(Lit)]: not on a union").into_compile_error();
        }
    };
    quote! {
        impl crate::config::Lit for #name {
            fn lit(&self, o: &mut String) {
                match self { #(#arms)* }
            }
        }
    }
}

/// One shape's match arm: its path, then its fields as `{a:…,}` or `(…,)`.
fn lit_arm(pat: Tokens, path: Tokens, fields: &syn::Fields) -> Tokens {
    let binds: Vec<Ident> = (0..fields.len()).map(|i| format_ident!("f{i}")).collect();
    let names: Vec<Option<&Ident>> = fields.iter().map(|f| f.ident.as_ref()).collect();
    let labels = names.iter().map(|n| n.map(|n| format!("{n}: ")).unwrap_or_default());
    let (bind, open, close) = match fields {
        syn::Fields::Named(_) => (quote!({ #(#names: #binds),* }), "{", "}"),
        syn::Fields::Unnamed(_) => (quote!((#(#binds),*)), "(", ")"),
        syn::Fields::Unit => (quote!(), "", ""),
    };
    quote! {
        #pat #bind => {
            let path: &str = #path;
            o.push_str("aio");
            o.push_str(&path[path.find("::").unwrap_or(path.len())..]);
            o.push_str(#open);
            #( o.push_str(#labels); crate::config::Lit::lit(#binds, o); o.push(','); )*
            o.push_str(#close);
        }
    }
}

/// `#[derive(aio::cli::Options)]` on a struct of named fields: its
/// `aio::cli::Options` impl. A field is a flag named after it (`dry_run`:
/// `--dry-run`), its kind and value type from its type: `bool` a switch,
/// `Vec<T>` a list, `Option<T>` an optional flag, any other `T` one that
/// must be given unless it has a `default`; a number a number flag, else
/// text; every value must parse as `T` (`FromStr`). Its doc comment is its
/// help. `#[cli(short = 'n')]`; `#[cli(default = 20)]` (an expression of
/// its type, shown by `Display`); `#[cli(positional)]` (`Option<String>`),
/// `#[cli(rest)]` (`Vec<String>`), `#[cli(command)]` (`String`: the
/// sub-command, one of the struct's `#[cli(command("add", "add a note"))]`).
/// On the struct: `#[cli(name = "notes", version)]` (`version`: the
/// crate's; `version = "1.2"`); its doc comment is the about line. A type
/// that can't be read is a compile error at the field.
#[proc_macro_derive(Options, attributes(cli))]
pub fn options(item: TokenStream) -> TokenStream {
    options_impl(&parse_macro_input!(item as syn::DeriveInput)).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// The doc comment of `attrs`, its lines joined.
fn doc_of(attrs: &[Attribute]) -> String {
    let lines: Vec<String> = attrs
        .iter()
        .filter(|a| a.path().is_ident("doc"))
        .filter_map(|a| match &a.meta {
            syn::Meta::NameValue(syn::MetaNameValue {
                value: Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }),
                ..
            }) => Some(s.value().trim().to_string()),
            _ => None,
        })
        .collect();
    lines.join(" ").trim().to_string()
}

/// `Name<Inner>`'s inner type when the last segment is `name`.
fn inner_of<'a>(ty: &'a Type, name: &str) -> Option<&'a Type> {
    let Type::Path(p) = ty else { return None };
    let seg = p.path.segments.last()?;
    match &seg.arguments {
        PathArguments::AngleBracketed(a) if seg.ident == name && a.args.len() == 1 => match &a.args[0] {
            GenericArgument::Type(t) => Some(t),
            _ => None,
        },
        _ => None,
    }
}

fn is_named(ty: &Type, names: &[&str]) -> bool {
    matches!(ty, Type::Path(p) if p.qself.is_none() && p.path.segments.len() == 1
        && names.iter().any(|n| p.path.segments[0].ident == n) && p.path.segments[0].arguments.is_empty())
}

const NUMBERS: [&str; 14] =
    ["u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64"];

fn options_impl(input: &syn::DeriveInput) -> syn::Result<Tokens> {
    let name = &input.ident;
    let syn::Data::Struct(syn::DataStruct { fields: syn::Fields::Named(fields), .. }) = &input.data else {
        return Err(syn::Error::new(input.ident.span(), "#[derive(Options)]: on a struct with named fields"));
    };
    let (mut prog, mut version, mut commands) = (quote!(env!("CARGO_PKG_NAME")), quote!(), vec![]);
    for a in input.attrs.iter().filter(|a| a.path().is_ident("cli")) {
        a.parse_nested_meta(|m| {
            if m.path.is_ident("name") {
                let s: LitStr = m.value()?.parse()?;
                prog = quote!(#s);
            } else if m.path.is_ident("version") {
                version = match m.input.peek(syn::Token![=]) {
                    true => {
                        let v: LitStr = m.value()?.parse()?;
                        quote!(.version(#v))
                    }
                    false => quote!(.version(env!("CARGO_PKG_VERSION"))),
                };
            } else if m.path.is_ident("command") {
                let c;
                syn::parenthesized!(c in m.input);
                let (n, _, h): (LitStr, syn::Token![,], LitStr) = (c.parse()?, c.parse()?, c.parse()?);
                commands.push(quote!(.command(#n, #h)));
            } else {
                return Err(m.error("#[cli]: name, version or command(\"name\", \"help\")"));
            }
            Ok(())
        })?;
    }
    let about = doc_of(&input.attrs);
    let (mut spec, mut reads) = (vec![], vec![]);
    for f in &fields.named {
        let id = f.ident.as_ref().expect("named");
        let flag = id.to_string().trim_start_matches("r#").replace('_', "-");
        let ty = &f.ty;
        let (mut short, mut default, mut role) = (None, None, None);
        for a in f.attrs.iter().filter(|a| a.path().is_ident("cli")) {
            a.parse_nested_meta(|m| {
                if m.path.is_ident("short") {
                    short = Some(m.value()?.parse::<syn::LitChar>()?);
                } else if m.path.is_ident("default") {
                    default = Some(m.value()?.parse::<Expr>()?);
                } else if ["positional", "rest", "command"].iter().any(|r| m.path.is_ident(r)) {
                    role = m.path.get_ident().map(Ident::to_string);
                } else {
                    return Err(m.error("#[cli]: short = 'c', default = <value>, positional, rest or command"));
                }
                Ok(())
            })?;
        }
        let help = doc_of(&f.attrs);
        let need = |ok: bool, what: &str| match ok {
            true => Ok(()),
            false => Err(syn::Error::new(
                ty.span(),
                format!("#[cli({})] takes a field of type {what}", role.as_deref().unwrap_or("")),
            )),
        };
        match role.as_deref() {
            Some("positional") => {
                need(inner_of(ty, "Option").is_some_and(|t| is_named(t, &["String"])), "Option<String>")?;
                spec.push(quote!(.positional(#flag)));
                reads.push(quote!(#id: a.pos(#flag).map(::std::string::ToString::to_string)));
                continue;
            }
            Some("rest") => {
                need(inner_of(ty, "Vec").is_some_and(|t| is_named(t, &["String"])), "Vec<String>")?;
                spec.push(quote!(.rest(#flag)));
                reads.push(quote!(#id: a.rest.clone()));
                continue;
            }
            Some(_) => {
                need(is_named(ty, &["String"]), "String")?;
                reads.push(quote!(#id: a.command.clone().unwrap_or_default()));
                continue;
            }
            None => {}
        }
        let help = quote!(.help(#help));
        let short = short.map(|c| quote!(.short(#c)));
        if is_named(ty, &["bool"]) {
            if let Some(d) = &default {
                return Err(syn::Error::new(d.span(), "#[cli(default)]: a switch is off unless given"));
            }
            spec.push(quote!(.flag(::aio::cli::Flag::switch(#flag) #help #short)));
            reads.push(quote!(#id: a.on(#flag)));
            continue;
        }
        let (list, opt) = (inner_of(ty, "Vec"), inner_of(ty, "Option"));
        let one = list.or(opt).unwrap_or(ty);
        let kind = match (list.is_some(), is_named(one, &NUMBERS)) {
            (true, _) => quote!(list),
            (false, true) => quote!(number),
            (false, false) => quote!(text),
        };
        let default = match (&default, list.is_some() || opt.is_some()) {
            (Some(d), true) => {
                return Err(syn::Error::new(
                    d.span(),
                    "#[cli(default)]: a list or an Option has none (absent: empty, None)",
                ));
            }
            // Typed by the field (a text's default as `&str`): a default of another type doesn't compile.
            (Some(d), false) if is_named(ty, &["String"]) => quote!(.default({ let d: &str = #d; d })),
            (Some(d), false) => quote!(.default(&::std::string::ToString::to_string(&{ let d: #ty = #d; d }))),
            (None, false) => quote!(.required()),
            (None, true) => quote!(),
        };
        spec.push(quote!(.flag(::aio::cli::Flag::#kind(#flag).typed::<#one>() #help #short #default)));
        reads.push(match (list.is_some(), opt.is_some()) {
            (true, _) => quote!(#id: a.get_all::<#one>(#flag)),
            (false, true) => quote!(#id: a.get::<#one>(#flag)),
            (false, false) => quote!(#id: a.get::<#one>(#flag).unwrap_or_else(|| {
                ::std::panic!("Options::from_args: --{} is not in these Args (they come from another spec)", #flag)
            })),
        });
    }
    Ok(quote! {
        impl ::aio::cli::Options for #name {
            fn spec() -> ::aio::cli::Spec {
                ::aio::cli::Spec::new(#prog).about(#about) #version #(#commands)* #(#spec)*
            }
            fn from_args(a: &::aio::cli::Args) -> Self {
                Self { #(#reads),* }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{HANDLE_METHODS, credential, expand, opened, reads, secretish, words};
    use syn::parse_quote;

    #[test]
    fn a_field_only_assigned_is_not_read_anything_else_is() {
        let r = |t: proc_macro2::TokenStream| reads(t, false);
        let some = |v: &[&str]| Some(v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            r(quote::quote!({
                self.a = 1;
                self.b.c = x;
            })),
            some(&[])
        );
        let all = quote::quote!({
            self.a += 1;
            if self.b == 2 {
                self.c[0] = 1
            }
            self.d.push(1);
            self.e = self.f;
        });
        assert_eq!(r(all), some(&["a", "b", "c", "d", "f"]));
        assert_eq!(
            r(quote::quote!({
                x = self::helper();
                self.g >= 1
            })),
            some(&["g"])
        );
        assert_eq!(r(quote::quote!({ log!(self.a = 1) })), some(&["a"]), "a macro's tokens are reads");
        for any in
            [quote::quote!({ self.total() }), quote::quote!({ f(self) }), quote::quote!({ *self = S::default() })]
        {
            assert_eq!(r(any), None);
        }
    }

    /// The refusal, if any.
    fn refused(mut imp: syn::ItemImpl) -> String {
        expand(&mut imp).err().map(|e| e.to_string()).unwrap_or_default()
    }

    #[test]
    fn a_method_named_like_a_handle_s_own_has_a_name_of_its_own_on_a_handle() {
        for own in HANDLE_METHODS.iter().copied().chain(["call", "read"]) {
            let m = quote::format_ident!("{own}");
            let mut imp: syn::ItemImpl = parse_quote!(impl S { pub fn #m(&mut self, n: u32) {} });
            let t = expand(&mut imp).unwrap().to_string();
            assert!(t.contains(&format!("METHODS : & 'static [& 'static str] = & [\"{own}\"]")), "its name kept: {t}");
            assert!(t.contains(&format!("fn {own}_ (& self , n : u32) -> :: aio :: Result < () > ;")), "{t}");
            assert!(t.contains(&format!("pub fn {own} (& self , n : u32)")), "act! calls it as written: {t}");
        }
        let r = refused(parse_quote!(impl S { pub fn start(&mut self) {} pub fn start_(&mut self) {} }));
        assert!(r.contains("`start_` is what a handle calls this cell's `start`"), "{r}");
    }

    #[test]
    fn a_method_name_is_one_of_its_own() {
        let r = refused(parse_quote!(impl S { #[name("a")] pub fn b(&mut self) {} pub fn a(&mut self) {} }));
        assert!(r.contains("two methods are named `a`"), "{r}");
        for bad in ["", "$undo", "a.1"] {
            let r = refused(parse_quote!(impl S { #[name(#bad)] pub fn b(&mut self) {} }));
            assert!(r.contains("no `$` or `.`"), "{bad}: {r}");
        }
        let r = refused(parse_quote!(impl S { #[name("a")] fn b(&mut self) {} }));
        assert!(r.contains("#[name] goes on a `pub fn"), "{r}");
    }

    /// The list is `Handle`'s `&self` methods, as its sources define them, and
    /// closed: one more would take a name from the apps' cells.
    #[test]
    fn handle_gains_no_method_an_app_may_have() {
        let mut found = std::collections::BTreeSet::new();
        for f in ["../core/src/handle.rs", "../core/src/web/handle.rs"] {
            let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(f)).unwrap();
            let body = src.split("\nimpl<T: Cell> Handle<T> {\n").nth(1).unwrap();
            let body = &body[..body.find("\n}\n").unwrap()];
            let fns: Vec<&str> = body.split("\n    pub ").skip(1).filter(|s| !s.starts_with("(crate)")).collect();
            for f in fns {
                let f = f.trim_start_matches("async ").trim_start_matches("fn ");
                let name = &f[..f.find(['(', '<']).unwrap()];
                let sig = &f[..f.find('{').unwrap()];
                if sig.contains("&self") {
                    found.insert(name.to_string());
                }
            }
        }
        let listed: std::collections::BTreeSet<String> = HANDLE_METHODS.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            found, listed,
            "`h.verb()` would shadow an app's cell method `verb`: make it `pub fn verb(this: &Self)`, called \
             `Handle::verb(&h)`"
        );
    }

    /// `ax agent cell` names every method a handle calls with a `_`.
    #[test]
    fn the_agent_brief_lists_the_names_a_handle_has() {
        let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../aio-cli/src/agent.rs");
        let brief = std::fs::read_to_string(at).unwrap().split_whitespace().collect::<Vec<_>>().join(" ");
        let list = brief.split("Named as a handle's own (").nth(1).unwrap();
        let said: Vec<&str> = list[..list.find(')').unwrap()].split(", ").collect();
        let mut taken: Vec<&str> = HANDLE_METHODS.iter().copied().chain(["call", "read"]).collect();
        taken.sort();
        assert_eq!(said, taken);
    }

    #[test]
    fn async_methods_refuse_what_cannot_be_split() {
        let r = refused(parse_quote!(impl S { pub async fn m(&mut self) { } }));
        assert!(r.contains("returns aio::Result"), "{r}");
        let r = refused(parse_quote!(impl S { pub async fn m(&mut self, q: &str) -> Result { Ok(()) } }));
        assert!(r.contains("arguments owned"), "{r}");
        let r = refused(parse_quote!(impl S { pub async fn m(&mut self) -> Result { let x = io().await; Ok(()) } }));
        assert!(r.contains("T is how x is saved"), "{r}");
        let r = refused(parse_quote!(impl S { pub async fn m(&mut self) -> Result { self.n = io().await; Ok(()) } }));
        assert!(r.contains("one named value"), "{r}");
        let r = refused(parse_quote!(impl S { pub async fn m(&mut self) -> Result { f(io().await); Ok(()) } }));
        assert!(r.contains("`.await` goes in a statement of its own"), "{r}");
        // A `for`'s list is saved: owned, its type said, the same order again.
        for list in [
            quote::quote!(v),
            quote::quote!(&v),
            quote::quote!(self.items.iter()),
            quote::quote!(self.items.clone()),
            quote::quote!(x.collect::<Vec<_>>()),
        ] {
            let r = refused(
                parse_quote!(impl S { pub async fn m(&mut self) -> Result { let v = f(); for i in #list { io(i).await; } Ok(()) } }),
            );
            assert!(r.contains("`let items: Vec<T> = …;`"), "{list}: {r}");
        }
        let r = refused(
            parse_quote!(impl S { pub async fn m(&mut self, v: HashMap<u32, u32>) -> Result { for i in v { io(i).await; } Ok(()) } }),
        );
        assert!(r.contains("loop over a BTreeMap"), "{r}");
        let r = refused(
            parse_quote!(impl S { pub async fn m(&mut self) -> Result { for i in 0..3 { io(i).await; } Ok(()) } }),
        );
        assert!(r.contains("`0..3u32`"), "{r}");
        let r = refused(
            parse_quote!(impl S { pub async fn m(&mut self) -> Result { let Some(x) = io().await else { return Ok(()) }; g(x) } }),
        );
        assert!(r.contains("`let Some(x): Option<T> = io.await else"), "{r}");
        let r = refused(parse_quote!(impl S { pub async fn m(&mut self) -> Result { let n = 1; io().await; g(n) } }));
        assert!(r.contains("`n` is used after an await: give it a type"), "{r}");
        let r = refused(parse_quote!(impl S {
            pub async fn m(&mut self) -> Result { let n: u32 = 1; if a { let n: u32 = 2; io().await; } g(n) }
        }));
        assert!(r.contains("`n` hides a value of the same name"), "{r}");
    }

    #[test]
    fn awaits_in_branches_and_loops_are_lowered_to_steps_and_joins() {
        let mut imp: syn::ItemImpl = parse_quote! {
            impl S {
                pub async fn m(&mut self, n: u32) -> Result<u32> {
                    let mut i: u32 = 0;
                    while i < n {
                        if i == 2 { i += 1; continue; }
                        let x: u32 = io(i).await?;
                        self.sum += x;
                        i += 1;
                    }
                    let last: u32 = match n { 0 => 0, _ => io(n).await };
                    Ok(last)
                }
            }
        };
        let out = expand(&mut imp).unwrap().to_string();
        assert!(out.contains("\"m.1\" =>") && out.contains("\"m.2\" =>"), "{out}");
        assert!(!out.contains("\"m.3\""), "two awaits, two steps: {out}");
        assert!(out.contains("fn __aio_m_j1"), "joins are hidden fns: {out}");
        assert!(
            out.contains(
                "ASYNC : & 'static [(& 'static str , :: aio :: Mode)] = & [(\"m\" , :: aio :: Mode :: Queue)]"
            ),
            "{out}"
        );
    }

    #[test]
    fn ttl_goes_only_on_an_async_method_that_awaits() {
        let r = refused(parse_quote!(impl S { #[ttl(10)] pub fn m(&mut self) {} }));
        assert!(r.contains("goes on a `pub async fn`"), "{r}");
        let r = refused(parse_quote!(impl S { #[ttl(10)] async fn m(&mut self) -> Result { Ok(()) } }));
        assert!(r.contains("goes on a `pub async fn`"), "{r}");
        let r = refused(parse_quote!(impl S { #[ttl(0)] pub async fn m(&mut self) -> Result { Ok(()) } }));
        assert!(r.contains("must be > 0"), "{r}");
        let r = refused(parse_quote!(impl S { #[ttl(10)] pub async fn m(&mut self) -> Result { Ok(()) } }));
        assert!(r.contains("awaits nothing"), "{r}");
    }

    #[test]
    fn long_goes_only_on_an_async_method_and_lifts_the_ceiling() {
        let r = refused(parse_quote!(impl S { #[long] pub fn m(&mut self) {} }));
        assert!(r.contains("#[long] goes on a `pub async fn`"), "{r}");
        let src = |long: bool| {
            let mut imp: syn::ItemImpl = if long {
                parse_quote!(impl S { #[long] pub async fn m(&mut self) -> Result { let n: u32 = io().await; Ok(()) } })
            } else {
                parse_quote!(impl S { pub async fn m(&mut self) -> Result { let n: u32 = io().await; Ok(()) } })
            };
            expand(&mut imp).unwrap().to_string()
        };
        assert!(src(false).contains("call_ceiling"));
        assert!(!src(true).contains("call_ceiling"));
        let mut own: syn::ItemImpl = parse_quote!(impl S { #[long(120000)] pub async fn m(&mut self) -> Result { let n: u32 = io().await; Ok(()) } });
        let own = expand(&mut own).unwrap().to_string();
        assert!(own.contains("from_millis (120000)") && !own.contains("call_ceiling"), "{own}");
        let mut own: syn::ItemImpl = parse_quote!(impl S { #[long("2m")] pub async fn m(&mut self) -> Result { let n: u32 = io().await; Ok(()) } });
        let own = expand(&mut own).unwrap().to_string();
        assert!(own.contains("from_millis (:: aio :: __span_ms ! (u64 , \"2m\" , \"#[long]\"))"), "{own}");
        let r = refused(parse_quote!(impl S { #[long(0)] pub async fn m(&mut self) -> Result { Ok(()) } }));
        assert!(r.contains("ms must be > 0"), "{r}");
    }

    #[test]
    fn a_hook_is_one_plain_method_without_arguments() {
        let r = refused(parse_quote!(impl S { #[on_start] pub fn m(&mut self, n: u32) {} }));
        assert!(r.contains("#[on_start] goes on a `pub fn (&mut self)`"), "{r}");
        let r = refused(parse_quote!(impl S { #[on_stop] fn m(&mut self) {} }));
        assert!(r.contains("#[on_stop] goes on"), "{r}");
        let r = refused(parse_quote!(impl S { #[on_start] pub fn a(&mut self) {} #[on_start] pub fn b(&mut self) {} }));
        assert!(r.contains("one #[on_start] method"), "{r}");
        let mut imp: syn::ItemImpl = parse_quote!(impl S { #[on_start] pub fn a(&mut self, cx: &Cx) {} });
        assert!(expand(&mut imp).unwrap().to_string().contains("ON_START"));
        let r = refused(parse_quote!(impl S { #[on_aio] pub fn m(&mut self, n: u32) {} }));
        assert!(r.contains("#[on_aio] goes on a `pub fn (&mut self)`"), "{r}");
        let mut imp: syn::ItemImpl = parse_quote!(impl S { #[on_aio] pub fn a(&mut self) -> Result {} });
        assert!(expand(&mut imp).unwrap().to_string().contains("ON_AIO"));
    }

    #[test]
    fn methods_client_opens_each_method_without_a_rule_of_its_own() {
        let clients = |attr: proc_macro2::TokenStream| {
            let mut imp: syn::ItemImpl = parse_quote!(impl S {
                pub fn add(&mut self, n: u32) {}
                pub async fn load(&mut self) -> Result { Ok(()) }
                #[client(role = "admin")] pub fn wipe(&mut self) {}
                #[on_start] pub fn boot(&mut self) {}
                #[every("1h")] pub fn tick(&mut self) {}
                #[every("1h")] #[client] pub fn sync_now(&mut self) {}
                #[invariant] fn sane(&self) -> Result { Ok(()) }
                fn inner(&mut self) {}
            });
            opened(&mut imp, attr).map(|()| expand(&mut imp).unwrap().to_string())
        };
        let all = clients(quote::quote!(client)).unwrap();
        let list = "CLIENT : & 'static [& 'static str] = & [\"add\" , \"load\" , \"wipe\" , \"sync_now\"]";
        assert!(all.contains(list), "{all}");
        assert_eq!(all.matches("Some (\"admin\")").count(), 1, "wipe's own rule holds: {all}");
        let by = clients(quote::quote!(client(role = "member"))).unwrap();
        assert!(by.contains(list) && by.matches("Some (\"member\")").count() == 2, "{by}");
        let closed = clients(quote::quote!()).unwrap();
        assert!(closed.contains("CLIENT : & 'static [& 'static str] = & [\"wipe\" , \"sync_now\"]"), "{closed}");
        assert!(clients(quote::quote!(clients)).unwrap_err().to_string().contains("#[methods(client)]"));
        assert!(clients(quote::quote!(client(role = "all"))).unwrap_err().to_string().contains("names one role"));
    }

    #[test]
    fn a_client_role_names_one_role() {
        for bad in ["none", "All", "true", "false", "public", "*", ""] {
            let r = refused(parse_quote!(impl S { #[client(role = #bad)] pub fn m(&mut self) {} }));
            assert!(r.contains("names one role"), "{bad}: {r}");
        }
        let r = refused(parse_quote!(impl S { #[client(roles = "a")] pub fn m(&mut self) {} }));
        assert!(r.contains("unknown #[client] rule"), "{r}");
        let r = refused(parse_quote!(impl S { #[client] fn m(&mut self) {} }));
        assert!(r.contains("#[client] goes on"), "{r}");
        let mut imp: syn::ItemImpl = parse_quote!(impl S { #[client(role = "admin")] pub fn m(&mut self) {} });
        assert!(expand(&mut imp).unwrap().to_string().contains("fn allow"));
    }

    #[test]
    fn a_declared_schedule_goes_on_a_method_without_arguments_and_says_its_timing() {
        let r = refused(parse_quote!(impl S { #[every("5m")] pub fn m(&mut self, n: u32) {} }));
        assert!(r.contains("#[every] goes on a `pub fn (&mut self)` method"), "{r}");
        let r = refused(parse_quote!(impl S { #[every(5.0)] pub fn m(&mut self) {} }));
        assert!(r.contains("give the interval"), "{r}");
        let r = refused(parse_quote!(impl S { #[ttl(1.5)] pub async fn m(&mut self) -> Result { Ok(()) } }));
        assert!(r.contains("#[ttl]: a span (\"5m\") or a number of ms"), "{r}");
        let r = refused(parse_quote!(impl S { #[every(0)] pub fn m(&mut self) {} }));
        assert!(r.contains("must be > 0"), "{r}");
        let r = refused(parse_quote!(impl S { #[cron(5)] pub fn m(&mut self) {} }));
        assert!(r.contains("give the expression"), "{r}");
        let r = refused(parse_quote!(impl S { #[every("1h", skip)] pub fn m(&mut self) {} }));
        assert!(r.contains("only `skip_if_running`"), "{r}");
        let mut imp: syn::ItemImpl = parse_quote!(impl S { #[every("2h", skip_if_running)] pub fn m(&mut self) {} });
        let out = expand(&mut imp).unwrap().to_string();
        // A span is worked out by aio's one parser as the app builds.
        assert!(out.contains("every : Some (:: aio :: __span_ms ! (i64 , \"2h\" , \"#[every]\"))"), "{out}");
        assert!(out.contains("skip_if_running : true"), "{out}");
        let mut imp: syn::ItemImpl = parse_quote!(impl S { #[every(300_000)] pub fn m(&mut self) {} });
        assert!(expand(&mut imp).unwrap().to_string().contains("every : Some (300_000)"));
    }

    #[test]
    fn a_credential_is_known_by_its_words() {
        assert_eq!(words("apiKey"), ["api", "key"]);
        assert_eq!(words("private_key"), ["private", "key"]);
        assert_eq!(words("SEED_2"), ["seed", "2"]);
        for c in
            ["password", "user_password", "passphrase", "mnemonic", "api_key", "apiKey", "private_key", "authToken"]
        {
            assert!(credential(c), "{c}");
        }
        for ok in
            ["passwordless", "monkey", "keyboard", "token_list", "public_key", "pub_key", "api_key_id", "password_at"]
        {
            assert!(!credential(ok), "{ok}");
        }
        for maybe in ["enc_seed", "secret", "master_key", "token", "seed"] {
            assert!(secretish(maybe) && !credential(maybe), "{maybe}");
        }
        for ok in ["seed_id", "public_key", "key_name", "count", "seeded"] {
            assert!(!secretish(ok), "{ok}");
        }
    }

    #[test]
    fn coalesce_goes_only_on_a_plain_callable_method() {
        let r = refused(parse_quote!(impl S { #[coalesce] fn m(&mut self, i: u32) {} }));
        assert!(r.contains("#[coalesce] goes on a `pub fn (&mut self, …)` method"), "{r}");
        let r = refused(parse_quote!(impl S { #[coalesce] #[redact] pub fn m(&mut self, i: u32) {} }));
        assert!(r.contains("not async, #[redact] or scheduled"), "{r}");
        let mut imp: syn::ItemImpl = parse_quote!(impl S { #[coalesce] pub fn go(&mut self, i: u32) {} });
        assert!(expand(&mut imp).unwrap().to_string().contains("COALESCED : & 'static [& 'static str] = & [\"go\"]"));
    }

    #[test]
    fn redact_goes_only_on_a_callable_method() {
        let r = refused(parse_quote!(impl S { #[redact] fn m(&mut self, pass: String) {} }));
        assert!(r.contains("#[redact] goes on a `pub fn (&mut self, …)` method"), "{r}");
        let mut imp: syn::ItemImpl = parse_quote!(impl S { #[redact] pub fn m(&mut self, pass: String) {} });
        assert!(expand(&mut imp).unwrap().to_string().contains("REDACTED : & 'static [& 'static str] = & [\"m\"]"));
    }

    #[test]
    fn an_unpredicted_method_returns_nothing() {
        let r =
            refused(parse_quote!(impl S { #[client(predict = false)] pub fn m(&mut self) -> Result<u32> { Ok(1) } }));
        assert!(r.contains("returns nothing"), "{r}");
        let mut imp: syn::ItemImpl = parse_quote!(impl S {
            #[client(predict = false, role = "a")] pub fn pay(&mut self) -> Result<()> { Ok(()) }
            #[client] pub fn add(&mut self) {}
        });
        let out = expand(&mut imp).unwrap().to_string();
        assert!(out.contains("const UNPREDICTED : & 'static [& 'static str] = & [\"pay\"]"), "{out}");
    }

    #[test]
    fn plain_async_helpers_and_inner_async_blocks_stay_as_written() {
        let mut imp: syn::ItemImpl = parse_quote! {
            impl S {
                async fn helper(&self) -> u32 { io().await }
                pub async fn m(&mut self, cx: &Cx, q: String) -> Result {
                    cx.run(Effect::new("e", |h| async move { io().await; }));
                    let a: u32 = io(q).await;
                    Ok(())
                }
            }
        };
        let out = expand(&mut imp).unwrap().to_string();
        assert!(out.contains("async fn helper"), "{out}");
        assert!(out.contains("\"m.1\" =>"), "{out}");
        assert!(out.contains("METHODS : & 'static [& 'static str] = & [\"m\"]"), "{out}");
    }
}

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod test_env;
