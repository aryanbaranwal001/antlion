use serde_json::{Value, json};

use super::fees;
use crate::wasm::{Contract, Section};

/// Every size under one section name, on each side, in file order.
pub struct Row {
    name: String,
    sdk: Vec<usize>,
    solang: Vec<usize>,
}

/// One side's module: its size, and the rent of its code entry, or why that failed.
struct Module {
    bytes: usize,
    rent: Result<i64, String>,
}

impl Module {
    fn of(c: &Contract) -> Self {
        Module {
            bytes: c.wasm.len(),
            rent: fees::code_rent(c.wasm).map_err(|e| super::one_line(&format!("{e:?}"))),
        }
    }

    /// The share of the rent that `size` bytes of the module pay.
    fn share(&self, size: usize) -> Option<usize> {
        let rent = *self.rent.as_ref().ok()?;
        Some((rent as f64 * size as f64 / self.bytes.max(1) as f64).round() as usize)
    }
}

pub struct Data {
    rows: Vec<Row>,
    sdk: Module,
    solang: Module,
}

pub fn collect(sdk: &Contract, solang: &Contract) -> Data {
    let sdk_secs = sizes_by_name(&sdk.sections);
    let solang_secs = sizes_by_name(&solang.sections);

    let rows = section_order(&sdk_secs, &solang_secs)
        .into_iter()
        .map(|name| Row {
            sdk: sizes_of(&sdk_secs, &name).to_vec(),
            solang: sizes_of(&solang_secs, &name).to_vec(),
            name,
        })
        .collect();
    Data {
        rows,
        sdk: Module::of(sdk),
        solang: Module::of(solang),
    }
}

/// Compare the two modules section by section, in bytes, with the rent each section pays.
pub fn text(d: &Data) {
    super::banner("aggregate section byte breakdown");
    println!(
        "{:<24} {:>7} {:>7} {:>7} {:>11} {:>11}",
        "section", "sdk", "solang", "diff", "sdk rent", "solang rent"
    );

    for r in &d.rows {
        line(
            &r.name,
            Some(r.sdk.iter().sum()),
            Some(r.solang.iter().sum()),
            d,
        );
        occurrences(&r.sdk, &r.solang, d);
    }
    for (side, m) in [("sdk", &d.sdk), ("solang", &d.solang)] {
        if let Err(e) = &m.rent {
            println!("[err] {side} rent failed: {e}");
        }
    }
    if let (Ok(a), Ok(b)) = (&d.sdk.rent, &d.solang.rent) {
        println!(
            "\nmodule rent for {} ledgers: sdk {a}, solang {b} stroops",
            fees::MIN_PERSISTENT_TTL
        );
    }
    if super::notes() {
        println!("note: rent is in stroops, each section's share of the code entry's rent");
    }
    println!();
}

/// One object per section, with each side's share of the rent. A repeated name also lists
/// each occurrence, as the text does.
pub fn json(d: &Data) -> Value {
    let rent = |m: &Module| match &m.rent {
        Ok(r) => json!(r),
        Err(e) => json!({ "err": e }),
    };
    let rows: Vec<Value> = d
        .rows
        .iter()
        .map(|r| {
            let (s, l): (usize, usize) = (r.sdk.iter().sum(), r.solang.iter().sum());
            let mut v = json!({
                "name": r.name,
                "sdk": s,
                "solang": l,
                "diff": s as i64 - l as i64,
                "rent": { "sdk": d.sdk.share(s), "solang": d.solang.share(l) },
            });

            let n = r.sdk.len().max(r.solang.len());
            if n >= 2 {
                let each: Vec<Value> = (0..n)
                    .map(|i| {
                        let (a, b) = (r.sdk.get(i), r.solang.get(i));
                        let diff = match (a, b) {
                            (Some(a), Some(b)) => json!(*a as i64 - *b as i64),
                            _ => Value::Null,
                        };
                        json!({ "sdk": a, "solang": b, "diff": diff })
                    })
                    .collect();
                v["occurrences"] = Value::Array(each);
            }
            v
        })
        .collect();
    json!({
        "sections": rows,
        "module_rent": { "sdk": rent(&d.sdk), "solang": rent(&d.solang) },
        "rent_ledgers": fees::MIN_PERSISTENT_TTL,
    })
}

/// Every size under each name, in file order. Only custom sections can repeat, so
/// most names carry exactly one.
fn sizes_by_name(secs: &[Section]) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for s in secs {
        match out.iter_mut().find(|(n, _)| *n == s.name) {
            Some(e) => e.1.push(s.size),
            None => out.push((s.name.clone(), vec![s.size])),
        }
    }
    out
}

/// Break a repeated name into one indented row per occurrence, pairing them by
/// file order. Silent for the usual case of a single occurrence.
fn occurrences(sdk: &[usize], solang: &[usize], d: &Data) {
    let n = sdk.len().max(solang.len());
    if n < 2 {
        return;
    }

    for i in 0..n {
        let tee = if i + 1 == n { '└' } else { '├' };
        line(
            &format!("  {tee} ({})", i + 1),
            sdk.get(i).copied(),
            solang.get(i).copied(),
            d,
        );
    }
}

/// Row order: the longer side's order, then whatever only the other side has.
fn section_order(a: &[(String, Vec<usize>)], b: &[(String, Vec<usize>)]) -> Vec<String> {
    let (base, extra) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut order: Vec<String> = base.iter().map(|(n, _)| n.clone()).collect();
    for (n, _) in extra {
        if !order.contains(n) {
            order.push(n.clone());
        }
    }
    order
}

/// Sizes under the named section, or empty if absent.
fn sizes_of<'a>(secs: &'a [(String, Vec<usize>)], name: &str) -> &'a [usize] {
    secs.iter()
        .find(|(n, _)| n == name)
        .map_or(&[], |(_, s)| s.as_slice())
}

/// One table line. A side without that occurrence prints `—`.
fn line(label: &str, sdk: Option<usize>, solang: Option<usize>, d: &Data) {
    if sdk.is_none() && solang.is_none() {
        return;
    }
    let (a, b, diff) = super::cells(sdk, solang);
    let (ra, rb, _) = super::cells(
        sdk.and_then(|s| d.sdk.share(s)),
        solang.and_then(|s| d.solang.share(s)),
    );
    println!("{label:<24} {a:>7} {b:>7} {diff:>7} {ra:>11} {rb:>11}");
}
