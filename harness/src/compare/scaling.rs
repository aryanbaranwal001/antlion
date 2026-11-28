use rayon::prelude::*;
use serde_json::{Value, json};
use soroban_env_host::{Host, xdr::ScSpecTypeDef};

use super::call::{Cost, Setup, call, deploy};
use super::cost;
use crate::wasm::{Contract, spec};

/// The largest size. Every size from 0 to this is called, in order, on one deploy.
const MAX: u32 = 64;

/// The sizes shown, and that the growth is fitted to.
const SIZES: [u32; 8] = [0, 1, 2, 4, 8, 16, 32, 64];

const N: usize = 5;
const NUM: usize = 12;

/// One side's cost at each size in `SIZES`, or why the deploy failed.
type Side = Result<Vec<Result<Cost, String>>, String>;

/// One side of a function: the cost with the stored data growing, the cost of the argument
/// alone, and what instantiating the module costs, which every call pays.
struct Sweep {
    stored: Side,
    alone: Side,
    instantiate: Option<u64>,
}

enum Item {
    /// A function with no argument that can carry a size.
    Unsized(String),
    Unsupported(String),
    Swept {
        name: String,
        sig: String,
        /// Every argument that carries the size is an integer, so `n` may be a key or a
        /// value rather than a length.
        integer_only: bool,
        sdk: Sweep,
        solang: Sweep,
    },
}

pub struct Data {
    no_spec: bool,
    items: Vec<Item>,
}

/// Call every function at growing sizes on both builds and measure how its cost grows.
/// Size `n` means every integer argument is `n` and every list has `n` elements.
///
/// Each function gets one deploy per side, with every authorization granted, and is called
/// at every size from 0 to `MAX` in order. So a call also sees what the calls before it
/// wrote: at size `n`, a function that writes one key per call finds `n` keys already
/// there. The cost of a size is its call alone, with a full budget. Each function is also
/// called once on a fresh deploy at each size in `SIZES`, so the argument grows alone.
pub fn collect(sdk: &Contract, solang: &Contract) -> Data {
    let (sw, lw, iface) = (sdk.wasm, solang.wasm, &sdk.interface);
    let items = iface
        .funcs
        .par_iter()
        .map(|f| {
            if !spec::args_supported(iface, &f.inputs) {
                return Item::Unsupported(spec::sig(f));
            }
            if !spec::sizable(&f.inputs) {
                return Item::Unsized(spec::sig(f));
            }
            let side = |wasm| Sweep {
                stored: sweep(wasm, iface, &f.name, &f.inputs),
                alone: alone(wasm, iface, &f.name, &f.inputs),
                instantiate: cost::instantiate(wasm).ok().map(|c| c.cpu),
            };
            let (s, l) = rayon::join(|| side(sw), || side(lw));
            Item::Swept {
                name: f.name.clone(),
                sig: spec::sig(f),
                integer_only: !f.inputs.iter().any(|t| matches!(t, ScSpecTypeDef::Vec(_))),
                sdk: s,
                solang: l,
            }
        })
        .collect();

    Data {
        no_spec: iface.funcs.is_empty(),
        items,
    }
}

/// Deploy `wasm` once, call `func` at every size from 0 to `MAX`, and keep the sizes in
/// `SIZES`.
fn sweep(wasm: &[u8], iface: &spec::Interface, func: &str, inputs: &[ScSpecTypeDef]) -> Side {
    let text = |e| super::one_line(&format!("{e:?}"));
    let setup = Setup {
        cached: true,
        authed: true,
    };
    let (host, contract) = deploy(wasm, setup).map_err(text)?;

    let mut out = Vec::new();
    for n in 0..=MAX {
        host.budget_cloned().reset().map_err(text)?;
        let args = |h: &Host, addr| spec::build_sized(h, addr, iface, inputs, n);
        let cost = call(&host, contract, func, args).map(|(_, c)| c);
        if SIZES.contains(&n) {
            out.push(cost.map_err(|e| format!("{:?}", e.error)));
        }
    }
    Ok(out)
}

/// A fresh deploy for each size in `SIZES`, called once, so the cost grows with the
/// argument alone.
fn alone(wasm: &[u8], iface: &spec::Interface, func: &str, inputs: &[ScSpecTypeDef]) -> Side {
    let text = |e| super::one_line(&format!("{e:?}"));
    let setup = Setup {
        cached: true,
        authed: true,
    };
    let mut out = Vec::new();
    for n in SIZES {
        let (host, contract) = deploy(wasm, setup).map_err(text)?;
        let args = |h: &Host, addr| spec::build_sized(h, addr, iface, inputs, n);
        let cost = call(&host, contract, func, args).map(|(_, c)| c);
        out.push(cost.map_err(|e| format!("{:?}", e.error)));
    }
    Ok(out)
}

/// How the CPU cost of one side grows with the size, fitted to every point.
struct Growth {
    /// `flat`, `n^k`, `irregular`, or why there is no fit.
    shape: String,
    /// The CPU each step of `n` adds, by a least squares line through every point.
    slope: Option<f64>,
}

/// `flat` when the cost at 64 is within 1% of the run at 0, the function's own work less
/// the instantiation every call pays. Else `n^k`, with `k` the least squares fit of the
/// growth over the cost at 0, on a log scale. `irregular` when the cost at some size is not
/// above the cost at 0.
fn growth(s: &Side, instantiate: Option<u64>) -> Growth {
    let none = |shape: &str| Growth {
        shape: shape.to_string(),
        slope: None,
    };
    let Ok(costs) = s else {
        return none("n/a");
    };
    let Some(cpu) = costs
        .iter()
        .map(|c| c.as_ref().ok().map(|c| c.cpu as f64))
        .collect::<Option<Vec<f64>>>()
    else {
        return none("n/a, a call failed");
    };
    let ns: Vec<f64> = SIZES.iter().map(|&n| n as f64).collect();
    let fit = |x: &[f64], y: &[f64]| {
        let k = x.len() as f64;
        let (mx, my) = (x.iter().sum::<f64>() / k, y.iter().sum::<f64>() / k);
        let cov: f64 = x.iter().zip(y).map(|(a, b)| (a - mx) * (b - my)).sum();
        let var: f64 = x.iter().map(|a| (a - mx).powi(2)).sum();
        cov / var
    };
    let slope = Some(fit(&ns, &cpu));
    let base = cpu[0];
    let run = base - instantiate.unwrap_or(0) as f64;
    let shape = if (cpu[cpu.len() - 1] - base).abs() < run.max(1.0) * 0.01 {
        "flat".to_string()
    } else if cpu[1..].iter().any(|&c| c <= base) {
        "irregular".to_string()
    } else {
        let x: Vec<f64> = ns[1..].iter().map(|n| n.ln()).collect();
        let y: Vec<f64> = cpu[1..].iter().map(|c| (c - base).ln()).collect();
        format!("n^{:.1}", fit(&x, &y))
    };
    Growth { shape, slope }
}

/// One side's growth on one line, such as `n^1.0, +132 cpu per n`.
fn describe(g: &Growth) -> String {
    match g.slope {
        Some(s) if g.shape != "flat" => {
            format!("{}, {} cpu per n", g.shape, super::signed(s.round() as i64))
        }
        _ => g.shape.clone(),
    }
}

pub fn text(name: &str, d: &Data) {
    super::banner("cost scaling");

    if d.no_spec {
        println!("[skip] no contract spec found for `{name}`, nothing to invoke");
        println!();
        return;
    }

    if super::notes() {
        println!("n is every integer argument and the length of every list, from 0 to {MAX}\n");
    }

    for item in &d.items {
        let (sig, integer_only, sw, lw) = match item {
            Item::Unsupported(sig) => {
                println!("[skip] {sig}: unsupported arg types");
                continue;
            }
            Item::Unsized(sig) => {
                println!("[skip] {sig}: no integer or list argument to size");
                continue;
            }
            Item::Swept {
                sig,
                integer_only,
                sdk,
                solang,
                ..
            } => (sig, *integer_only, sdk, solang),
        };
        let (s, l) = (&sw.stored, &lw.stored);

        println!("{sig}\n");
        for (side, x) in [("sdk", s), ("solang", l)] {
            if let Err(e) = x {
                println!("[err] {side} deploy failed: {e}");
            }
        }
        if let (Ok(s), Ok(l)) = (s, l) {
            println!(
                "{:<N$} {:>NUM$} {:>NUM$} {:>NUM$} {:>NUM$} {:>NUM$} {:>NUM$}",
                "n", "sdk cpu", "solang cpu", "cpu diff", "sdk mem", "solang mem", "mem diff"
            );
            for ((n, a), b) in SIZES.iter().zip(s).zip(l) {
                let cell = |c: &Result<Cost, String>, f: fn(&Cost) -> u64| match c {
                    Ok(c) => f(c).to_string(),
                    Err(_) => "err".to_string(),
                };
                let diff = |f: fn(&Cost) -> u64| match (a, b) {
                    (Ok(a), Ok(b)) => super::signed(f(a) as i64 - f(b) as i64),
                    _ => "—".to_string(),
                };
                println!(
                    "{:<N$} {:>NUM$} {:>NUM$} {:>NUM$} {:>NUM$} {:>NUM$} {:>NUM$}",
                    n,
                    cell(a, |c| c.cpu),
                    cell(b, |c| c.cpu),
                    diff(|c| c.cpu),
                    cell(a, |c| c.mem),
                    cell(b, |c| c.mem),
                    diff(|c| c.mem)
                );
            }
            for (side, x) in [("sdk", s), ("solang", l)] {
                if let Some((n, Err(e))) = SIZES.iter().zip(x).find(|(_, c)| c.is_err()) {
                    println!("[err] {side} first failed at n = {n}: {e}");
                }
            }
        }
        let line = |f: fn(&Sweep) -> &Side| {
            let g = |x: &Sweep| describe(&growth(f(x), x.instantiate));
            format!("sdk {}; solang {}", g(sw), g(lw))
        };
        println!();
        println!("growth with the stored data:  {}", line(|x| &x.stored));
        println!("growth of the argument alone: {}", line(|x| &x.alone));
        if integer_only {
            println!("n is only an integer here, so it may be a key or a value, not a size");
        }
        println!();
    }

    if super::notes() {
        println!(
            "note: cpu is in instructions, mem in bytes; growth is the power of n, flat under 1% of the run"
        );
        println!();
    }
}

/// A failed deploy is `{"err": ...}` in place of the sizes; a failed call is `{"err": ...}`
/// in place of its cost.
pub fn json(d: &Data) -> Value {
    let side = |x: &Side| match x {
        Ok(costs) => json!(
            SIZES
                .iter()
                .zip(costs)
                .map(|(n, c)| match c {
                    Ok(c) => json!({ "n": n, "cpu": c.cpu, "mem": c.mem }),
                    Err(e) => json!({ "n": n, "err": e }),
                })
                .collect::<Vec<_>>()
        ),
        Err(e) => json!({ "err": e }),
    };

    let fit = |x: &Side, i: Option<u64>| {
        let g = growth(x, i);
        json!({ "shape": g.shape, "cpu_per_n": g.slope })
    };

    let mut functions = Vec::new();
    let (mut skipped, mut no_size) = (Vec::new(), Vec::new());
    for item in &d.items {
        match item {
            Item::Unsupported(sig) => skipped.push(json!(sig)),
            Item::Unsized(sig) => no_size.push(json!(sig)),
            Item::Swept {
                name,
                sig,
                integer_only,
                sdk,
                solang,
            } => functions.push(json!({
                "function": name,
                "signature": sig,
                "integer_only": integer_only,
                "sdk": side(&sdk.stored),
                "solang": side(&solang.stored),
                "alone": { "sdk": side(&sdk.alone), "solang": side(&solang.alone) },
                "growth": {
                    "sdk": fit(&sdk.stored, sdk.instantiate),
                    "solang": fit(&solang.stored, solang.instantiate),
                },
                "growth_alone": {
                    "sdk": fit(&sdk.alone, sdk.instantiate),
                    "solang": fit(&solang.alone, solang.instantiate),
                },
            })),
        }
    }

    json!({
        "no_spec": d.no_spec,
        "max": MAX,
        "functions": functions,
        "unsized": no_size,
        "skipped": skipped,
    })
}
