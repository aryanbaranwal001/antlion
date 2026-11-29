use rayon::prelude::*;
use serde_json::{Value, json};
use soroban_env_host::{Host, HostError, TryFromVal, Val, xdr::ScVal};

use super::call::{Setup, deploy_and_call};
use crate::wasm::{Contract, spec};

const NAME: usize = 15;
const KIND: usize = 6;
const VALUE: usize = 24;

/// What one side answered, as one line: the value, or the error.
pub(super) struct Answer {
    ok: bool,
    text: String,
}

impl Answer {
    pub(super) fn of(v: &Result<ScVal, HostError>) -> Self {
        match v {
            Ok(val) => Answer {
                ok: true,
                text: super::one_line(&format!("{val:?}")),
            },
            Err(e) => Answer {
                ok: false,
                text: super::one_line(&format!("{e:?}")),
            },
        }
    }

    /// One value, on a single line, as the text prints it in full.
    pub(super) fn full(&self) -> String {
        if self.ok {
            self.text.clone()
        } else {
            format!("[err] {}", self.text)
        }
    }

    pub(super) fn json(&self) -> Value {
        if self.ok {
            json!({ "ok": self.text })
        } else {
            json!({ "err": self.text })
        }
    }
}

/// One table row, or a function skipped for its argument types.
enum Item {
    Unsupported(String),
    Row {
        func: String,
        input: String,
        sdk: Answer,
        solang: Answer,
        verdict: &'static str,
    },
}

pub struct Data {
    no_spec: bool,
    items: Vec<Item>,
    checked: usize,
    differ: usize,
    /// Calls that failed on both sides, with a different error on each.
    errors_differ: usize,
}

/// Invoke every function on both builds and compare what each one answers. Cost says how
/// much the two spent; this says whether they agree.
///
/// Each function is called once for each of the four value classes, plus the `authed`,
/// malformed struct and `badarg` rows where they apply.
///
/// With `combine`, a function with two or more arguments is also called with a class of its
/// own for each argument: every combination for two or three arguments, and a pairwise set
/// for more.
pub fn collect(sdk: &Contract, solang: &Contract, combine: bool) -> Data {
    let (sw, lw, iface) = (sdk.wasm, solang.wasm, &sdk.interface);
    let parts: Vec<Data> = iface
        .funcs
        .par_iter()
        .map(|f| one(sw, lw, iface, f, combine))
        .collect();

    let mut d = Data {
        no_spec: iface.funcs.is_empty(),
        items: Vec::new(),
        checked: 0,
        differ: 0,
        errors_differ: 0,
    };
    for p in parts {
        d.items.extend(p.items);
        d.checked += p.checked;
        d.differ += p.differ;
        d.errors_differ += p.errors_differ;
    }
    d
}

/// Every row of one function.
fn one(
    sdk: &[u8],
    solang: &[u8],
    iface: &spec::Interface,
    f: &spec::FnSpec,
    combine: bool,
) -> Data {
    let mut d = Data {
        no_spec: false,
        items: Vec::new(),
        checked: 0,
        differ: 0,
        errors_differ: 0,
    };

    if !spec::args_supported(iface, &f.inputs) {
        d.items.push(Item::Unsupported(f.name.clone()));
        return d;
    }

    for kind in spec::ALL_INPUTS {
        let args = |h: &Host, addr| spec::build_args(h, addr, iface, &f.inputs, kind);
        let s = invoke(sdk, &f.name, false, args);
        let l = invoke(solang, &f.name, false, args);
        d.row(&f.name, kind.label(), &s, &l);
    }

    // Each argument with a class of its own, named by one letter per argument.
    if combine {
        for kinds in spec::combinations(f.inputs.len()) {
            let args = |h: &Host, addr| spec::build_mixed(h, addr, iface, &f.inputs, &kinds);
            let s = invoke(sdk, &f.name, false, args);
            let l = invoke(solang, &f.name, false, args);
            let label: String = kinds.iter().map(|k| k.letter()).collect();
            d.row(&f.name, &label, &s, &l);
        }
    }

    // Every other row runs with no authorization, so `require_auth` fails. This one
    // grants whatever is asked for, to see what each side does once it passes.
    if spec::takes_address(&f.inputs) {
        let args =
            |h: &Host, addr| spec::build_args(h, addr, iface, &f.inputs, spec::Inputs::Small);
        let s = invoke(sdk, &f.name, true, args);
        let l = invoke(solang, &f.name, true, args);
        d.row(&f.name, "authed", &s, &l);
    }

    // A struct argument is also sent in shapes neither side should accept. Both
    // rejecting is the expected answer; one side accepting is the divergence.
    if spec::takes_struct(&f.inputs) {
        for m in spec::ALL_MALFORMED {
            let args = |h: &Host, addr| spec::build_malformed(h, addr, iface, &f.inputs, m);
            let s = invoke(sdk, &f.name, false, args);
            let l = invoke(solang, &f.name, false, args);
            d.row(&f.name, m.label(), &s, &l);
        }
    }

    // The first argument that is not a struct, sent as the wrong type. Soroban leaves
    // type checking to the contract, so this asks whether each side does it.
    if spec::takes_plain(&f.inputs) {
        let args = |h: &Host, addr| spec::build_wrong_arg(h, addr, iface, &f.inputs);
        let s = invoke(sdk, &f.name, false, args);
        let l = invoke(solang, &f.name, false, args);
        d.row(&f.name, "badarg", &s, &l);
    }
    d
}

impl Data {
    /// Record one row and tally it. Only calls that ran on both sides count as checked.
    fn row(
        &mut self,
        func: &str,
        input: &str,
        s: &Result<ScVal, HostError>,
        l: &Result<ScVal, HostError>,
    ) {
        let verdict = match (s, l) {
            (Ok(a), Ok(b)) => {
                self.checked += 1;
                if a == b {
                    "same"
                } else {
                    self.differ += 1;
                    "DIFFER"
                }
            }
            (Err(a), Err(b)) if a.error == b.error => "both failed",
            (Err(_), Err(_)) => {
                self.errors_differ += 1;
                "errors differ"
            }
            (Err(_), Ok(_)) => "sdk failed",
            (Ok(_), Err(_)) => "solang failed",
        };

        self.items.push(Item::Row {
            func: func.to_string(),
            input: input.to_string(),
            sdk: Answer::of(s),
            solang: Answer::of(l),
            verdict,
        });
    }
}

pub fn text(name: &str, d: &Data) {
    super::banner("return value equivalence");

    if d.no_spec {
        println!("[skip] no contract spec found for `{name}` — nothing to invoke");
        println!();
        return;
    }

    println!(
        "{:<NAME$} {:<KIND$} {:<VALUE$} {:<VALUE$} verdict",
        "function", "input", "sdk", "solang"
    );
    println!("{}", "─".repeat(NAME + KIND + VALUE * 2 + 10));

    for item in &d.items {
        match item {
            Item::Unsupported(func) => println!("{func:<NAME$} — unsupported arg types"),
            Item::Row {
                func,
                input,
                sdk,
                solang,
                verdict,
            } => row(func, input, sdk, solang, verdict),
        }
    }

    // The counts come from the run, so `--bare` keeps them.
    println!();
    println!(
        "note: {} call(s) ran on both sides, {} disagreed, {} failed with different errors",
        d.checked, d.differ, d.errors_differ
    );
    println!();
}

/// Values and errors are given in full, never cut to a column.
pub fn json(d: &Data) -> Value {
    let mut rows = Vec::new();
    let mut skipped = Vec::new();
    for item in &d.items {
        match item {
            Item::Unsupported(func) => skipped.push(json!(func)),
            Item::Row {
                func,
                input,
                sdk,
                solang,
                verdict,
            } => rows.push(json!({
                "function": func,
                "input": input,
                "sdk": sdk.json(),
                "solang": solang.json(),
                "verdict": verdict,
            })),
        }
    }

    json!({
        "no_spec": d.no_spec,
        "rows": rows,
        "skipped": skipped,
        "checked": d.checked,
        "disagreed": d.differ,
        "errors_differ": d.errors_differ,
    })
}

/// Print one row.
fn row(func: &str, label: &str, s: &Answer, l: &Answer, verdict: &str) {
    println!(
        "{:<NAME$} {:<KIND$} {:<VALUE$} {:<VALUE$} {}",
        func,
        label,
        show(s),
        show(l),
        verdict
    );

    // A truncated column is fine when the two agree. When they do not, the difference is
    // the whole point, so print both in full. Two failures with different errors count too:
    // one side may have accepted the input and failed later for another reason.
    let different_errors = !s.ok && !l.ok && s.full() != l.full();
    if verdict == "DIFFER" || different_errors {
        println!("{:>NAME$} ├ sdk    {}", "", s.full());
        println!("{:>NAME$} └ solang {}", "", l.full());
    }
}

/// What `func` answers for the arguments `args` builds. With `authed`, the host grants
/// every authorization the call asks for; without it, none.
fn invoke(
    wasm: &[u8],
    func: &str,
    authed: bool,
    args: impl Fn(&Host, Val) -> Result<Vec<Val>, HostError>,
) -> Result<ScVal, HostError> {
    let setup = Setup {
        cached: false,
        authed,
    };
    deploy_and_call(wasm, func, setup, args, |host, out, _| {
        Ok(ScVal::try_from_val(host, &out)?)
    })
}

/// One value, trimmed to fit its column.
pub(super) fn show(v: &Answer) -> String {
    let flat = v.full();
    if flat.chars().count() > VALUE - 1 {
        format!("{}…", flat.chars().take(VALUE - 2).collect::<String>())
    } else {
        flat
    }
}
