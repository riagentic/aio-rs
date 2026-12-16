//! air's `rsx!`, `#[component]` and `#[derive(Props)]`: the compiler's way
//! in to `air_rsx`, which reads and expands them.
use proc_macro::TokenStream;

/// Elements, text, `{expr}`, components, `for … in … { … }` (keyed rows:
/// `key:` on the row), `if … { … } else { … }`. A
/// literal is static; a `"{x}"` string and every other expression is a
/// hole that follows what it reads (the names it uses are cloned in).
#[proc_macro]
pub fn rsx(input: TokenStream) -> TokenStream {
    // Where it is written: its templates' key for a hot reload (`ax dev`).
    let at = proc_macro::Span::call_site();
    let at = (at.file().replace('\\', "/"), at.line() as u32, at.column() as u32);
    air_rsx::expand(input.into(), Some(at)).into()
}

/// `fn Row(name: String, on: Signal<bool>) -> View`: a props struct
/// `RowProps { pub name, pub on }` with its builder, and
/// `fn Row(RowProps { name, on }: RowProps)`, called as `Row { name: …, on }`
/// in `rsx!`. No arguments: a plain `fn() -> View`. Props:
/// `#[props(default)]` / `#[props(default = e)]` may be left out, an
/// `Option<T>` is `None` unless given (and takes a `T`), a `View` is empty,
/// `#[props(extends = GlobalAttributes)] attributes: Vec<Attribute>` takes
/// the attributes given (`"data-t": …`, `id`, `..attributes`); a `Prop`
/// follows what it is given. Any other prop is required (a compile error
/// without it).
#[proc_macro_attribute]
pub fn component(_: TokenStream, item: TokenStream) -> TokenStream {
    air_rsx::component(item.into()).into()
}

/// The builder of a hand-written props struct (as `#[component]` makes for
/// its own): `#[props(…)]` on its fields as there.
#[proc_macro_derive(Props, attributes(props))]
pub fn props(item: TokenStream) -> TokenStream {
    air_rsx::props(item.into()).into()
}

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod test_env;
