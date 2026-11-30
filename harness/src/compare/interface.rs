use serde_json::{Value, json};

use crate::wasm::{Contract, spec};

/// One function's signature on each side, `None` where that side lacks it.
pub struct Row {
    name: String,
    sdk: Option<String>,
    solang: Option<String>,
}

/// Where one side's exports and its spec disagree.
#[derive(Default)]
struct Mismatch {
    /// Spec functions the module does not export: a call to one fails.
    not_exported: Vec<String>,
    /// Exported functions the spec does not declare: code no client knows about.
    not_in_spec: Vec<String>,
}

pub struct Data {
    rows: Vec<Row>,
    sdk: Mismatch,
    solang: Mismatch,
}

pub fn collect(sdk: &Contract, solang: &Contract) -> Data {
    let rows = fn_names(sdk, solang)
        .into_iter()
        .map(|f| Row {
            sdk: sig_for(sdk, &f),
            solang: sig_for(solang, &f),
            name: f,
        })
        .collect();
    Data {
        rows,
        sdk: mismatch(sdk),
        solang: mismatch(solang),
    }
}

fn mismatch(c: &Contract) -> Mismatch {
    let spec: Vec<&String> = c.interface.funcs.iter().map(|f| &f.name).collect();
    Mismatch {
        not_exported: spec
            .iter()
            .filter(|n| !c.exports.contains(n))
            .map(|n| n.to_string())
            .collect(),
        not_in_spec: c
            .exports
            .iter()
            .filter(|e| !spec.contains(e))
            .cloned()
            .collect(),
    }
}

/// Each function's signature on both sides, then any export the spec and the module
/// disagree on.
pub fn text(d: &Data) {
    super::banner("contract interface");
    let rows = &d.rows;

    let shown = |s: &Option<String>| s.clone().unwrap_or_else(|| "—".to_string());
    let rows: Vec<(String, String)> = rows
        .iter()
        .map(|r| (shown(&r.sdk), shown(&r.solang)))
        .collect();

    // Type-heavy signatures run well past any fixed width, so the column is sized to
    // what it holds.
    let w = rows
        .iter()
        .map(|(s, _)| s.chars().count())
        .max()
        .unwrap_or(0);

    println!("{:<w$}  solang\n", "sdk");

    for (s, l) in rows {
        println!("{s:<w$}  {l}");
    }

    let mut lines = Vec::new();
    for (side, m) in [("sdk", &d.sdk), ("solang", &d.solang)] {
        if !m.not_exported.is_empty() {
            lines.push(format!(
                "[warn] {side}: in the spec but not exported: {}",
                m.not_exported.join(", ")
            ));
        }
        if !m.not_in_spec.is_empty() {
            lines.push(format!(
                "[warn] {side}: exported but not in the spec: {}",
                m.not_in_spec.join(", ")
            ));
        }
    }
    if !lines.is_empty() {
        println!("\n{}", lines.join("\n"));
    }

    if super::notes() {
        println!();
        println!("note: these are the soroban types, read from contractspecv0");
    }
    println!();
}

pub fn json(d: &Data) -> Value {
    let side =
        |m: &Mismatch| json!({ "not_exported": m.not_exported, "not_in_spec": m.not_in_spec });
    json!({
        "functions": d.rows.iter()
            .map(|r| json!({ "name": r.name, "sdk": r.sdk, "solang": r.solang }))
            .collect::<Vec<_>>(),
        "exports": { "sdk": side(&d.sdk), "solang": side(&d.solang) },
    })
}

/// Function names from both contracts, sdk order first.
fn fn_names(sdk: &Contract, solang: &Contract) -> Vec<String> {
    let mut names: Vec<String> = sdk.interface.funcs.iter().map(|f| f.name.clone()).collect();
    for f in &solang.interface.funcs {
        if !names.contains(&f.name) {
            names.push(f.name.clone());
        }
    }
    names
}

/// This contract's signature for `name`, or `None` if it has none.
fn sig_for(c: &Contract, name: &str) -> Option<String> {
    spec_of(c, name).map(spec::sig)
}

/// This contract's spec for `name`, or `None` if it has none.
fn spec_of<'a>(c: &'a Contract, name: &str) -> Option<&'a spec::FnSpec> {
    c.interface.funcs.iter().find(|f| f.name == name)
}

/// A function the two specs disagree on: its types differ, or only one spec declares it.
pub struct Gap {
    name: String,
    sdk: Option<String>,
    solang: Option<String>,
}

/// The functions whose calls the specs do not back. The reports that call contracts build
/// every argument from the sdk spec, so where the types differ the solang side gets the sdk
/// types, and a function only the solang spec declares is never called. `__constructor` is
/// left out: the host lets no caller invoke it.
pub fn gaps(sdk: &Contract, solang: &Contract) -> Vec<Gap> {
    fn_names(sdk, solang)
        .into_iter()
        .filter(|n| n != "__constructor")
        .filter_map(|n| {
            let (a, b) = (spec_of(sdk, &n), spec_of(solang, &n));
            if let (Some(a), Some(b)) = (a, b)
                && a.inputs == b.inputs
                && a.output == b.output
            {
                return None;
            }
            Some(Gap {
                sdk: a.map(spec::sig),
                solang: b.map(spec::sig),
                name: n,
            })
        })
        .collect()
}

/// One `[warn]` line for each gap, then a blank line; nothing when there is none.
pub fn gaps_text(gaps: &[Gap]) {
    for g in gaps {
        match (&g.sdk, &g.solang) {
            (Some(a), Some(b)) => println!(
                "[warn] {}: the specs differ, {a} against {b}; both sides are called with the sdk types",
                g.name
            ),
            (Some(_), None) => println!(
                "[warn] {}: only the sdk spec declares it; the solang side is called anyway",
                g.name
            ),
            _ => println!(
                "[warn] {}: only the solang spec declares it, so no report calls it",
                g.name
            ),
        }
    }
    if !gaps.is_empty() {
        println!();
    }
}

pub fn gaps_json(gaps: &[Gap]) -> Value {
    gaps.iter()
        .map(|g| json!({ "function": g.name, "sdk": g.sdk, "solang": g.solang }))
        .collect()
}
