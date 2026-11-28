use std::collections::BTreeMap;

use rayon::prelude::*;
use serde_json::{Value, json};

use super::access::{self, HostCall};
use super::cost::FAIL_INPUTS;
use crate::wasm::{Contract, spec};

const SIDE: usize = 7;
const NAME: usize = 40;
const NUM: usize = 6;
const CPU: usize = 10;

/// The longest argument shown in the text, in characters. JSON has them in full.
const ARG: usize = 40;

/// One side's call: what it returned, and every host call it made, in order.
struct Run {
    result: String,
    calls: Vec<HostCall>,
}

type Side = Result<Run, String>;

/// How one step of the two traces lines up.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// The same host function with the same arguments and return value on both sides.
    Same(usize, usize),
    /// The same host function with other arguments or another return value.
    Args(usize, usize),
    SdkOnly(usize),
    SolangOnly(usize),
}

/// The two sides traced at one input class.
struct Traced {
    input: &'static str,
    sdk: Side,
    solang: Side,
    /// The two traces lined up, when both calls ran.
    steps: Vec<Step>,
}

enum Item {
    Unsupported(String),
    Traced {
        name: String,
        sig: String,
        /// `small` first, then each input of the cost to fail where a side failed.
        runs: Vec<Traced>,
    },
}

pub struct Data {
    no_spec: bool,
    items: Vec<Item>,
}

/// Invoke every function once on both builds, as the network does, and record every host
/// call each makes, in order, with its arguments. The run is the one `access` makes.
///
/// The two traces are lined up by host function name with a longest common subsequence,
/// so a call one side makes and the other does not shows where it happens.
pub fn collect(sdk: &Contract, solang: &Contract) -> Data {
    let (sw, lw, iface) = (sdk.wasm, solang.wasm, &sdk.interface);
    let items = iface
        .funcs
        .par_iter()
        .map(|f| {
            if !spec::args_supported(iface, &f.inputs) {
                return Item::Unsupported(spec::sig(f));
            }
            let side = |wasm, kind| {
                access::trace(wasm, iface, &f.name, &f.inputs, kind)
                    .map(|a| Run {
                        result: a.result,
                        calls: a.trace,
                    })
                    .map_err(|e| super::one_line(&format!("{e:?}")))
            };
            let run = |kind: spec::Inputs| {
                let (s, l) = (side(sw, kind), side(lw, kind));
                let steps = match (&s, &l) {
                    (Ok(a), Ok(b)) => align(&a.calls, &b.calls),
                    _ => Vec::new(),
                };
                Traced {
                    input: kind.label(),
                    sdk: s,
                    solang: l,
                    steps,
                }
            };
            let failed = |s: &Side| s.as_ref().map_or(true, |r| r.result.starts_with("[err]"));
            let mut runs = vec![run(spec::Inputs::Small)];
            runs.extend(
                FAIL_INPUTS
                    .iter()
                    .map(|&kind| run(kind))
                    .filter(|t| failed(&t.sdk) || failed(&t.solang)),
            );
            Item::Traced {
                name: f.name.clone(),
                sig: spec::sig(f),
                runs,
            }
        })
        .collect();

    Data {
        no_spec: iface.funcs.is_empty(),
        items,
    }
}

/// Line up two traces by host function name, keeping the longest run of names both share
/// in order.
fn align(a: &[HostCall], b: &[HostCall]) -> Vec<Step> {
    let (n, m) = (a.len(), b.len());
    // `len[i][j]` is the longest common subsequence of `a[i..]` and `b[j..]`.
    let mut len = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            len[i][j] = if a[i].name == b[j].name {
                len[i + 1][j + 1] + 1
            } else {
                len[i + 1][j].max(len[i][j + 1])
            };
        }
    }

    let mut steps = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i].name == b[j].name {
            steps.push(if a[i].args == b[j].args && a[i].ret == b[j].ret {
                Step::Same(i, j)
            } else {
                Step::Args(i, j)
            });
            i += 1;
            j += 1;
        } else if j == m || (i < n && len[i + 1][j] >= len[i][j + 1]) {
            steps.push(Step::SdkOnly(i));
            i += 1;
        } else {
            steps.push(Step::SolangOnly(j));
            j += 1;
        }
    }
    steps
}

/// How many steps of each kind: the same, other arguments, sdk only, solang only.
fn tally(steps: &[Step]) -> (usize, usize, usize, usize) {
    let mut t = (0, 0, 0, 0);
    for s in steps {
        match s {
            Step::Same(..) => t.0 += 1,
            Step::Args(..) => t.1 += 1,
            Step::SdkOnly(_) => t.2 += 1,
            Step::SolangOnly(_) => t.3 += 1,
        }
    }
    t
}

/// How many times each host function was called, and the CPU those calls charged.
fn counts(calls: &[HostCall]) -> BTreeMap<&'static str, (usize, u64)> {
    let mut c = BTreeMap::new();
    for call in calls {
        let e = c.entry(call.name).or_insert((0, 0));
        e.0 += 1;
        e.1 += call.cpu;
    }
    c
}

/// The CPU of the host calls the contract made itself. A nested call is in its parent's.
fn host_cpu(calls: &[HostCall]) -> u64 {
    calls.iter().filter(|c| c.depth == 0).map(|c| c.cpu).sum()
}

/// A host call on one line, with what it returned, each value cut to `ARG` characters.
fn render(c: &HostCall) -> String {
    let cut = |a: &String| {
        if a.chars().count() > ARG {
            format!("{}…", a.chars().take(ARG).collect::<String>())
        } else {
            a.clone()
        }
    };
    let args: Vec<String> = c.args.iter().map(cut).collect();
    format!("{}({}) -> {}", c.name, args.join(", "), cut(&c.ret))
}

pub fn text(name: &str, d: &Data) {
    super::banner("host call trace");

    if d.no_spec {
        println!("[skip] no contract spec found for `{name}`, nothing to invoke");
        println!();
        return;
    }

    for item in &d.items {
        let (sig, runs) = match item {
            Item::Unsupported(sig) => {
                println!("[skip] {sig}: unsupported arg types");
                continue;
            }
            Item::Traced { sig, runs, .. } => (sig, runs),
        };

        println!("{sig}\n");
        for (i, t) in runs.iter().enumerate() {
            if i > 0 {
                println!("input {}, where a side fails\n", t.input);
            }
            print_run(t);
        }
    }

    if super::notes() {
        println!("note: = same, ~ other arguments or return value, - sdk only, + solang only");
        println!("note: cpu is in instructions, with the host calls nested in it");
        println!();
    }
}

/// One input's two traces: the count table, the lined up steps and the verdict.
fn print_run(t: &Traced) {
    let (s, l, steps) = (&t.sdk, &t.solang, &t.steps);
    let (a, b) = match (s, l) {
        (Ok(a), Ok(b)) => (a, b),
        _ => {
            for (side, x) in [("sdk", s), ("solang", l)] {
                if let Err(e) = x {
                    println!("{side:<SIDE$} [err] {e}");
                }
            }
            println!();
            return;
        }
    };

    // Which host functions, how many times, and what they cost.
    println!(
        "{:<NAME$} {:>NUM$} {:>NUM$} {:>CPU$} {:>CPU$}",
        "host function", "sdk", "solang", "sdk cpu", "solang cpu"
    );
    let (ca, cb) = (counts(&a.calls), counts(&b.calls));
    let mut names: Vec<&str> = ca.keys().chain(cb.keys()).copied().collect();
    names.sort();
    names.dedup();
    for n in &names {
        let get = |c: &BTreeMap<&str, (usize, u64)>| c.get(n).copied().unwrap_or((0, 0));
        let (x, y) = (get(&ca), get(&cb));
        println!(
            "{n:<NAME$} {:>NUM$} {:>NUM$} {:>CPU$} {:>CPU$}",
            x.0, y.0, x.1, y.1
        );
    }
    println!(
        "{:<NAME$} {:>NUM$} {:>NUM$} {:>CPU$} {:>CPU$}",
        "total",
        a.calls.len(),
        b.calls.len(),
        host_cpu(&a.calls),
        host_cpu(&b.calls)
    );
    println!("{:<NAME$} {:<NUM$} {}", "result", a.result, b.result);
    println!();

    // The two traces in order, lined up, with the CPU of each call on each side.
    if !steps.is_empty() {
        println!(
            "     {:<SIDE$} {:>CPU$} {:>CPU$}  host call",
            "side", "sdk cpu", "solang cpu"
        );
        let line = |mark: &str, side: &str, s: Option<&HostCall>, l: Option<&HostCall>| {
            let cpu = |c: Option<&HostCall>| c.map_or(String::new(), |c| c.cpu.to_string());
            let call = s.or(l).map_or(String::new(), render);
            println!(
                "  {mark}  {side:<SIDE$} {:>CPU$} {:>CPU$}  {call}",
                cpu(s),
                cpu(l)
            );
        };
        for step in steps {
            match *step {
                Step::Same(i, j) => line("=", "both", Some(&a.calls[i]), Some(&b.calls[j])),
                Step::Args(i, j) => {
                    line("~", "sdk", Some(&a.calls[i]), None);
                    line(" ", "solang", None, Some(&b.calls[j]));
                }
                Step::SdkOnly(i) => line("-", "sdk", Some(&a.calls[i]), None),
                Step::SolangOnly(j) => line("+", "solang", None, Some(&b.calls[j])),
            }
        }
        println!();
    }
    let (same, args, so, lo) = tally(steps);
    let verdict = if so == 0 && lo == 0 && args == 0 {
        "same".to_string()
    } else {
        format!(
            "differs ({same} calls the same, {args} with different arguments, {so} only in sdk, {lo} only in solang)"
        )
    };
    println!("trace: {verdict}\n");
}

pub fn json(d: &Data) -> Value {
    let calls = |c: &[HostCall]| -> Vec<Value> {
        c.iter()
            .map(|c| {
                json!({
                    "name": c.name,
                    "args": c.args,
                    "returned": c.ret,
                    "cpu": c.cpu,
                    "depth": c.depth,
                })
            })
            .collect()
    };
    let side = |x: &Side| match x {
        Ok(r) => json!({ "result": r.result, "calls": calls(&r.calls) }),
        Err(e) => json!({ "err": e }),
    };

    // One input's two traces, with their counts and how they line up when both ran.
    let run = |t: &Traced| {
        let mut v = json!({ "sdk": side(&t.sdk), "solang": side(&t.solang) });
        if let (Ok(a), Ok(b)) = (&t.sdk, &t.solang) {
            let (ca, cb) = (counts(&a.calls), counts(&b.calls));
            let mut names: Vec<&str> = ca.keys().chain(cb.keys()).copied().collect();
            names.sort();
            names.dedup();
            let counts: serde_json::Map<String, Value> = names
                .iter()
                .map(|n| {
                    let get =
                        |c: &BTreeMap<&str, (usize, u64)>| c.get(n).copied().unwrap_or((0, 0));
                    let (x, y) = (get(&ca), get(&cb));
                    (
                        n.to_string(),
                        json!({
                            "sdk": x.0,
                            "solang": y.0,
                            "sdk_cpu": x.1,
                            "solang_cpu": y.1,
                        }),
                    )
                })
                .collect();
            let (same, args, so, lo) = tally(&t.steps);
            v["counts"] = json!(counts);
            v["host_cpu"] = json!({ "sdk": host_cpu(&a.calls), "solang": host_cpu(&b.calls) });
            v["order"] = json!({
                "same": same,
                "other_args": args,
                "sdk_only": so,
                "solang_only": lo,
            });
        }
        v
    };

    let mut functions = Vec::new();
    let mut skipped = Vec::new();
    for item in &d.items {
        match item {
            Item::Unsupported(sig) => skipped.push(json!(sig)),
            Item::Traced { name, sig, runs } => {
                let mut v = run(&runs[0]);
                v["function"] = json!(name);
                v["signature"] = json!(sig);
                v["fails"] = json!(
                    runs[1..]
                        .iter()
                        .map(|t| {
                            let mut f = run(t);
                            f["input"] = json!(t.input);
                            f
                        })
                        .collect::<Vec<_>>()
                );
                functions.push(v);
            }
        }
    }

    json!({ "no_spec": d.no_spec, "functions": functions, "skipped": skipped })
}
