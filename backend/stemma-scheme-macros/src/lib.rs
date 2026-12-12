/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! Compile-time checking of schema text, for the plugin SDK.
//!
//! `scheme!("...")` and `scheme_file!("schema.scheme")` parse the schema
//! while the plugin is being compiled, so a mistake is a compile error
//! pointing at the schema rather than a failed install. Both expand to the
//! schema text as a `&'static str`. Only syntax and single-declaration
//! rules are checked here; rules that need the plugin's dependencies run
//! when the host installs it.

use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, LitStr};

fn report(src: &str, errors: Vec<stemma_scheme::SchemeError>, span: proc_macro2::Span, file: Option<&str>) -> TokenStream {
    let lines: Vec<String> = errors
        .iter()
        .map(|e| match file {
            Some(f) => format!("{f}:{}", e.render(src)),
            None => e.render(src),
        })
        .collect();
    let message = format!("the schema has {} problem(s):\n{}", lines.len(), lines.join("\n"));
    syn::Error::new(span, message).to_compile_error().into()
}

/// Checks inline schema text and expands to it.
#[proc_macro]
pub fn scheme(input: TokenStream) -> TokenStream {
    let lit = parse_macro_input!(input as LitStr);
    let src = lit.value();
    match stemma_scheme::parse(&src) {
        Ok(_) => quote!(#lit).into(),
        Err(errors) => report(&src, errors, lit.span(), None),
    }
}

/// Checks a schema file (relative to the crate's `Cargo.toml`) and expands
/// to `include_str!` of it, so editing the file rebuilds the plugin.
#[proc_macro]
pub fn scheme_file(input: TokenStream) -> TokenStream {
    let lit = parse_macro_input!(input as LitStr);
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let path = std::path::Path::new(&dir).join(lit.value());
    let src = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            return syn::Error::new(lit.span(), format!("couldn't read {}: {e}", path.display()))
                .to_compile_error()
                .into()
        }
    };
    match stemma_scheme::parse(&src) {
        Ok(_) => {
            let shown = path.display().to_string();
            quote!(include_str!(#shown)).into()
        }
        Err(errors) => report(&src, errors, lit.span(), Some(&lit.value())),
    }
}