use rayon::prelude::*;
use serde_json::{Value, json};
use soroban_env_host::{
    DiagnosticLevel, Host, HostError, TryFromVal,
    xdr::{ContractEventBody, ContractEventType, ScSpecTypeDef, ScVal},
};

use super::call::{Setup, call, deploy};
use super::ledger::show;
use crate::wasm::{Contract, spec};

const SIDE: usize = 7;
const KIND: usize = 9;
const TOPICS: usize = 30;

/// One event, rendered short.
#[derive(PartialEq)]
struct Event {
    /// `contract` for an event the contract emitted, or the first topic of a diagnostic
    /// one: `log` or `error`.
    kind: String,
    topics: Vec<String>,
    data: String,
    /// The topics and the data as values, to say which part of two events differs.
    raw: (Vec<ScVal>, ScVal),
    /// Emitted inside a call that failed. The network keeps no contract event from such a
    /// call, only the diagnostic ones.
    failed: bool,
}

/// What one side's call answered, and every event it emitted.
struct Run {
    result: String,
    events: Vec<Event>,
}

/// One side, or why it could not be deployed.
type Side = Result<Run, String>;

enum Item {
    Unsupported(String),
    Call {
        name: String,
        sig: String,
        sdk: Side,
        solang: Side,
        verdict: &'static str,
    },
}

pub struct Data {
    no_spec: bool,
    items: Vec<Item>,
}

/// Invoke every function once on both builds and record the events each one emits:
/// those the contract publishes, compared, and the `log` and `error` diagnostics the host
/// records, shown only. A diagnostic is where a failure says why it failed.
///
/// Each function runs on a fresh deploy with `small` inputs and every authorization granted,
/// as in `ledger`. Diagnostics are switched on after the deploy, so only the call's own
/// events are shown.
pub fn collect(sdk: &Contract, solang: &Contract) -> Data {
    let (sw, lw, iface) = (sdk.wasm, solang.wasm, &sdk.interface);
    let items = iface
        .funcs
        .par_iter()
        .map(|f| {
            if !spec::args_supported(iface, &f.inputs) {
                return Item::Unsupported(spec::sig(f));
            }

            let side = |wasm| {
                run(wasm, iface, &f.name, &f.inputs).map_err(|e| super::one_line(&format!("{e:?}")))
            };
            let (s, l) = (side(sw), side(lw));

            let verdict = match (&s, &l) {
                (Ok(a), Ok(b)) => {
                    let (a, b) = (contract_events(a), contract_events(b));
                    if a.is_empty() && b.is_empty() {
                        "none emitted"
                    } else if a == b {
                        "same"
                    } else {
                        "differ"
                    }
                }
                _ => "not compared, a deploy failed",
            };
            Item::Call {
                name: f.name.clone(),
                sig: spec::sig(f),
                sdk: s,
                solang: l,
                verdict,
            }
        })
        .collect();

    Data {
        no_spec: iface.funcs.is_empty(),
        items,
    }
}

fn contract_events(r: &Run) -> Vec<&Event> {
    r.events.iter().filter(|e| e.kind == "contract").collect()
}

/// Deploy `wasm`, call `func` once with diagnostics on, and collect its events.
fn run(
    wasm: &[u8],
    iface: &spec::Interface,
    func: &str,
    inputs: &[ScSpecTypeDef],
) -> Result<Run, HostError> {
    let setup = Setup {
        cached: false,
        authed: true,
    };
    let (host, contract) = deploy(wasm, setup)?;
    let before = host.get_events()?.0.len();
    host.set_diagnostic_level(DiagnosticLevel::Debug)?;

    let args = |h: &Host, addr| spec::build_args(h, addr, iface, inputs, spec::Inputs::Small);
    let result = match call(&host, contract, func, args) {
        Ok((v, _)) => show(&ScVal::try_from_val(&host, &v)?),
        Err(e) => format!("[err] {:?}", e.error),
    };

    let mut events = Vec::new();
    for e in host.get_events()?.0.into_iter().skip(before) {
        let ContractEventBody::V0(body) = &e.event.body;
        let kind = match e.event.type_ {
            ContractEventType::Contract => "contract".to_string(),
            ContractEventType::System => "system".to_string(),
            // The host's own `fn_call` and `fn_return` trace every call and are the same on
            // both sides, so only `log` and `error` are kept.
            ContractEventType::Diagnostic => match body.topics.first() {
                Some(ScVal::Symbol(s))
                    if s.0.as_slice() == b"log" || s.0.as_slice() == b"error" =>
                {
                    s.0.to_utf8_string_lossy()
                }
                _ => continue,
            },
        };
        events.push(Event {
            kind,
            topics: body.topics.iter().map(show).collect(),
            data: show(&body.data),
            raw: (body.topics.to_vec(), body.data.clone()),
            failed: e.failed_call,
        });
    }
    Ok(Run { result, events })
}

pub fn text(name: &str, d: &Data) {
    super::banner("events");

    if d.no_spec {
        println!("[skip] no contract spec found for `{name}`, nothing to invoke");
        println!();
        return;
    }

    for item in &d.items {
        let (sig, s, l, verdict) = match item {
            Item::Unsupported(sig) => {
                println!("[skip] {sig}: unsupported arg types");
                continue;
            }
            Item::Call {
                sig,
                sdk,
                solang,
                verdict,
                ..
            } => (sig, sdk, solang, verdict),
        };

        println!("{sig}\n");
        print_pairs(s, l);
        let (a, b) = (events(s, true), events(l, true));
        let mut parts = Vec::new();
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            let d = differences(x, y);
            if !d.is_empty() {
                parts.push(format!("event {}: {}", i + 1, d.join("; ")));
            }
        }
        if !parts.is_empty() {
            println!("\n{}", parts.join("\n"));
        }
        println!("\n→ events: {verdict}\n");
    }

    if super::notes() {
        println!("note: only contract events are compared; * is an event from a failed call");
        println!();
    }
}

/// Which parts of two contract events differ: the number of topics, each topic, and the
/// data, field by field. A list or a map gives its values as fields, and any other value is
/// one field.
fn differences(a: &Event, b: &Event) -> Vec<String> {
    let mut out = Vec::new();
    let ((ta, da), (tb, db)) = (&a.raw, &b.raw);
    let count = |n: usize, what: &str| {
        let s = if n == 1 { "" } else { "s" };
        format!("{n} {what}{s}")
    };
    if ta.len() != tb.len() {
        out.push(format!("{} against {}", count(ta.len(), "topic"), tb.len()));
    }
    for (i, (x, y)) in ta.iter().zip(tb).enumerate() {
        if x != y {
            out.push(format!("topic {}: {} against {}", i + 1, show(x), show(y)));
        }
    }
    let fields = |v: &ScVal| -> Vec<ScVal> {
        match v {
            ScVal::Vec(Some(items)) => items.to_vec(),
            ScVal::Map(Some(entries)) => entries.iter().map(|e| e.val.clone()).collect(),
            v => vec![v.clone()],
        }
    };
    if da != db {
        let (x, y) = (fields(da), fields(db));
        if x.len() != y.len() {
            out.push(format!(
                "data has {} against {}",
                count(x.len(), "field"),
                y.len()
            ));
        }
        for (i, (p, q)) in x.iter().zip(&y).enumerate() {
            if p != q {
                out.push(format!(
                    "data field {}: {} against {}",
                    i + 1,
                    show(p),
                    show(q)
                ));
            }
        }
        if x == y {
            out.push(format!(
                "data has the same fields in another shape: {} against {}",
                show(da),
                show(db)
            ));
        }
    }
    if a.failed != b.failed {
        out.push("emitted in a failed call on one side only".to_string());
    }
    out
}

/// The contract events of one side, or every other event of it.
fn events(s: &Side, contract: bool) -> Vec<&Event> {
    s.iter()
        .flat_map(|r| &r.events)
        .filter(|e| (e.kind == "contract") == contract)
        .collect()
}

/// The result and the contract events, each sdk row above the solang row it is compared
/// with; then the diagnostics of each side, not compared, in the order they came.
fn print_pairs(sdk: &Side, solang: &Side) {
    let row = |kind: &str, side: &str, e: Option<&Event>| match e {
        Some(e) => {
            let mark = if e.failed { " *" } else { "" };
            let topics = format!("[{}]", e.topics.join(", "));
            println!(
                "{kind:<KIND$} {side:<SIDE$} {topics:<TOPICS$} {}{mark}",
                e.data
            );
        }
        None => println!("{kind:<KIND$} {side:<SIDE$} (none)"),
    };
    let result = |s: &Side| match s {
        Ok(r) => r.result.clone(),
        Err(e) => format!("[err] {e}"),
    };

    println!(
        "{:<KIND$} {:<SIDE$} {:<TOPICS$} data",
        "kind", "side", "topics"
    );
    println!("{:<KIND$} {:<SIDE$} {}", "result", "sdk", result(sdk));
    println!("{:<KIND$} {:<SIDE$} {}", "", "solang", result(solang));
    let (a, b) = (events(sdk, true), events(solang, true));
    for i in 0..a.len().max(b.len()) {
        row("contract", "sdk", a.get(i).copied());
        row("", "solang", b.get(i).copied());
    }

    let diagnostics = [
        ("sdk", events(sdk, false)),
        ("solang", events(solang, false)),
    ];
    if diagnostics.iter().any(|(_, d)| !d.is_empty()) {
        println!("\ndiagnostics");
        for (side, d) in &diagnostics {
            for e in d {
                let mark = if e.failed { " *" } else { "" };
                let topics = format!("[{}]", e.topics.join(", "));
                println!(
                    "{side:<SIDE$} {:<KIND$} {topics:<TOPICS$} {}{mark}",
                    e.kind, e.data
                );
            }
        }
    }
}

/// A deploy that failed is `{"err": ...}` in place of `result` and `events`.
pub fn json(d: &Data) -> Value {
    let side = |s: &Side| match s {
        Ok(r) => {
            let events: Vec<Value> = r
                .events
                .iter()
                .map(|e| {
                    json!({
                        "kind": e.kind,
                        "topics": e.topics,
                        "data": e.data,
                        "failed_call": e.failed,
                    })
                })
                .collect();
            json!({ "result": r.result, "events": events })
        }
        Err(e) => json!({ "err": e }),
    };

    let mut functions = Vec::new();
    let mut skipped = Vec::new();
    for item in &d.items {
        match item {
            Item::Unsupported(sig) => skipped.push(json!(sig)),
            Item::Call {
                name,
                sig,
                sdk,
                solang,
                verdict,
            } => functions.push(json!({
                "function": name,
                "signature": sig,
                "sdk": side(sdk),
                "solang": side(solang),
                "events": verdict,
            })),
        }
    }

    json!({ "no_spec": d.no_spec, "functions": functions, "skipped": skipped })
}
