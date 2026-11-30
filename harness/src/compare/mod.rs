use std::sync::atomic::{AtomicBool, Ordering};
use std::{fs, path::Path};

use serde_json::{Map, Value, json};

mod access;
mod auth;
mod call;
mod cost;
mod events;
mod fees;
mod functions;
mod imports;
mod interface;
mod layout;
mod ledger;
mod meta;
mod opcodes;
mod returns;
mod scaling;
mod section;
mod sequence;
mod size;
mod trace;
mod ttl;

use crate::cli::{self, Mode};
use crate::error::{Error, Result};
use crate::wasm::Contract;

/// One of the reports `--compare` can run.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Report {
    Size,
    Sections,
    Imports,
    Interface,
    Meta,
    Returns,
    Cost,
    Scaling,
    Ledger,
    Access,
    Trace,
    Ttl,
    Sequence,
    Events,
    Auth,
    Opcodes,
    Functions,
    Layout,
}

impl Report {
    /// Every report, in the order `all` runs them.
    pub const ALL: [Report; 18] = [
        Report::Size,
        Report::Sections,
        Report::Imports,
        Report::Interface,
        Report::Meta,
        Report::Returns,
        Report::Cost,
        Report::Scaling,
        Report::Ledger,
        Report::Access,
        Report::Trace,
        Report::Ttl,
        Report::Sequence,
        Report::Events,
        Report::Auth,
        Report::Opcodes,
        Report::Functions,
        Report::Layout,
    ];

    /// The name used on the command line and as the JSON key.
    pub fn name(self) -> &'static str {
        match self {
            Report::Size => "size",
            Report::Sections => "sections",
            Report::Imports => "imports",
            Report::Interface => "interface",
            Report::Meta => "meta",
            Report::Returns => "returns",
            Report::Cost => "cost",
            Report::Scaling => "scaling",
            Report::Ledger => "ledger",
            Report::Access => "access",
            Report::Trace => "trace",
            Report::Ttl => "ttl",
            Report::Sequence => "sequence",
            Report::Events => "events",
            Report::Auth => "auth",
            Report::Opcodes => "opcodes",
            Report::Functions => "functions",
            Report::Layout => "layout",
        }
    }

    /// What the report shows, on one line, as `help.md` says it.
    #[cfg_attr(not(feature = "interactive"), allow(dead_code))]
    pub fn about(self) -> &'static str {
        match self {
            Report::Size => "total wasm byte size",
            Report::Sections => "per-section byte breakdown, with the rent each section pays",
            Report::Imports => "which host functions each side imports",
            Report::Interface => "every exported function's signature, checked against the exports",
            Report::Meta => {
                "the protocol each build needs, its metadata text, and every type, error and event its spec declares"
            }
            Report::Returns => {
                "what each function answers, side by side, checked against the return type each spec declares"
            }
            Report::Cost => {
                "metered cost of calling each function, module cached as on chain, split into instantiate and run, on empty and on warm storage, checked at another address, ledger and time and against the network run, and the cost to fail of every call that fails at any input"
            }
            Report::Scaling => {
                "how the cost of each function grows with its size, 0 to 64, with the stored data and with the argument alone"
            }
            Report::Ledger => "what each function leaves in storage: class, key and value",
            Report::Access => {
                "which ledger entries each call reads and writes, their sizes, every storage host call it makes, its cpu and its fee in stroops, run as the network runs it, and how its largest entry grows with n"
            }
            Report::Trace => {
                "every host call each call makes, in order, with its arguments, return value and cpu, counted and lined up side by side, also at each input where a side fails"
            }
            Report::Ttl => {
                "how long each entry lives, the rent of the deploy and of each call, and what each side does once its entries expire"
            }
            Report::Sequence => {
                "every function called in order on one deploy, twice over, with every getter compared after each step"
            }
            Report::Events => "the events each function emits, and the diagnostics of a failure",
            Report::Auth => {
                "what each call asks each address to authorize: the invocation tree, the credential, the nonce and the hash a signer signs"
            }
            Report::Opcodes => "opcode histogram, bucketed by kind",
            Report::Functions => {
                "per-function size and complexity, the code each export reaches, and a warning where the optimiser may have removed its work"
            }
            Report::Layout => "declared memory, globals and tables",
        }
    }

    /// Whether the report calls the contracts, building its arguments from the sdk spec.
    fn calls(self) -> bool {
        matches!(
            self,
            Report::Returns
                | Report::Cost
                | Report::Scaling
                | Report::Ledger
                | Report::Access
                | Report::Trace
                | Report::Ttl
                | Report::Sequence
                | Report::Events
                | Report::Auth
        )
    }

    /// The report with this name.
    pub fn parse(s: &str) -> Result<Report> {
        Report::ALL
            .into_iter()
            .find(|r| r.name() == s)
            .ok_or_else(|| {
                let names: Vec<&str> = Report::ALL.iter().map(|r| r.name()).collect();
                Error::usage(format!(
                    "unknown report `{s}` — pick from: {}, all",
                    names.join(", ")
                ))
            })
    }
}

const WIDTH: usize = 90;

/// Bumped when the shape of the `--json` document changes.
const SCHEMA_VERSION: u32 = 13;

/// Off with `--bare`: the text reports then print no notes and no lines that explain how
/// they ran.
static NOTES: AtomicBool = AtomicBool::new(true);

fn notes() -> bool {
    NOTES.load(Ordering::Relaxed)
}

/// Run the requested reports over every named contract, in the order given.
pub fn run(args: &cli::Compare) -> Result<()> {
    NOTES.store(!args.bare, Ordering::Relaxed);
    pool(args.jobs.unwrap_or_else(default_jobs))?.install(|| all(args))
}

/// Threads for the reports that call contracts when `--jobs` is not given: 4, or fewer
/// when the machine has fewer cores. One when the number of cores cannot be read.
fn default_jobs() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(4))
}

/// A pool of `jobs` threads. If they cannot be started, for example where the system
/// allows no more threads, the pool runs on this thread alone: slower, same results.
fn pool(jobs: usize) -> Result<rayon::ThreadPool> {
    rayon::ThreadPoolBuilder::new()
        .num_threads(jobs)
        .build()
        .or_else(|e| {
            eprintln!(
                "[warn] could not start {jobs} threads ({e}), so every call runs on the main thread"
            );
            rayon::ThreadPoolBuilder::new()
                .num_threads(1)
                .use_current_thread()
                .build()
        })
        .map_err(|e| Error::failed(format!("failed to start threads: {e}")))
}

/// Every pair, inside the pool.
fn all(args: &cli::Compare) -> Result<()> {
    let json = args.json;
    let mut pairs = Vec::new();
    let mut no_json = Vec::new();
    // A pair that cannot be compared is reported and skipped, so the others still run.
    let mut failed: Vec<(&str, String)> = Vec::new();

    for name in &args.names {
        match pair(name, args, &mut no_json) {
            Ok(Some(p)) => pairs.push(p),
            Ok(None) => {}
            Err(Error::Failed(msg)) => {
                eprintln!("[err] {name}: {msg}");
                failed.push((name, msg));
            }
            Err(e) => return Err(e),
        }
    }

    if json {
        let doc = json!({
            "schema_version": SCHEMA_VERSION,
            "antlion": crate::VERSION.trim_start_matches("antlion version "),
            "solang_build": if args.release { "release" } else { "default" },
            "pairs": pairs,
            "no_json": no_json,
            "failed": failed
                .iter()
                .map(|(name, error)| json!({ "name": name, "error": error }))
                .collect::<Vec<_>>(),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&doc).expect("[err] failed to write the JSON")
        );
    }

    if !failed.is_empty() {
        let names: Vec<&str> = failed.iter().map(|(name, _)| *name).collect();
        return Err(Error::failed(format!(
            "{} of {} pairs failed: {}",
            failed.len(),
            args.names.len(),
            names.join(", ")
        )));
    }
    Ok(())
}

/// Compare one pair. In JSON mode the result is the pair's object; in text mode the
/// reports are printed and the result is `None`.
fn pair(name: &str, args: &cli::Compare, no_json: &mut Vec<String>) -> Result<Option<Value>> {
    let solang_file = if args.release {
        "solang_release.wasm"
    } else {
        "solang.wasm"
    };
    let (sdk_wasm, solang_wasm) = load(name, solang_file)?;
    let sdk =
        Contract::load(&sdk_wasm).map_err(|e| Error::failed(format!("{name} sdk.wasm: {e}")))?;
    let solang = Contract::load(&solang_wasm)
        .map_err(|e| Error::failed(format!("{name} {solang_file}: {e}")))?;

    // In JSON mode each report adds its key here; in text mode it prints.
    let mut pair = args
        .json
        .then(|| Map::from_iter([("name".to_string(), json!(name))]));
    if !args.json {
        title(&if args.release {
            format!("{name} (solang --release)")
        } else {
            name.to_string()
        });
    }
    if args.reports.iter().any(|r| r.calls()) {
        let gaps = interface::gaps(&sdk, &solang);
        match &mut pair {
            Some(m) => {
                m.insert("spec_check".to_string(), interface::gaps_json(&gaps));
            }
            None => interface::gaps_text(&gaps),
        }
    }

    for &r in &args.reports {
        let out = &mut pair;
        match r {
            Report::Size => emit(
                r.name(),
                size::collect(&sdk, &solang),
                size::text,
                size::json,
                out,
            ),
            Report::Sections => emit(
                r.name(),
                section::collect(&sdk, &solang),
                section::text,
                section::json,
                out,
            ),
            Report::Imports => emit(
                r.name(),
                imports::collect(&sdk, &solang),
                imports::text,
                imports::json,
                out,
            ),
            Report::Interface => emit(
                r.name(),
                interface::collect(&sdk, &solang),
                interface::text,
                interface::json,
                out,
            ),
            Report::Meta => emit(
                r.name(),
                meta::collect(&sdk, &solang),
                meta::text,
                meta::json,
                out,
            ),
            Report::Returns => emit(
                r.name(),
                returns::collect(&sdk, &solang, args.returns == Mode::Combine),
                |d| returns::text(name, d),
                returns::json,
                out,
            ),
            Report::Cost => emit(
                r.name(),
                cost::collect(&sdk, &solang),
                |d| cost::text(name, d, args.cost),
                cost::json,
                out,
            ),
            Report::Scaling => emit(
                r.name(),
                scaling::collect(&sdk, &solang),
                |d| scaling::text(name, d),
                scaling::json,
                out,
            ),
            Report::Ledger => emit(
                r.name(),
                ledger::collect(&sdk, &solang),
                |d| ledger::text(name, d),
                ledger::json,
                out,
            ),
            Report::Access => emit(
                r.name(),
                access::collect(&sdk, &solang),
                |d| access::text(name, d),
                access::json,
                out,
            ),
            Report::Trace => emit(
                r.name(),
                trace::collect(&sdk, &solang),
                |d| trace::text(name, d),
                trace::json,
                out,
            ),
            Report::Ttl => emit(
                r.name(),
                ttl::collect(&sdk, &solang),
                |d| ttl::text(name, d),
                ttl::json,
                out,
            ),
            Report::Sequence => emit(
                r.name(),
                sequence::collect(&sdk, &solang),
                |d| sequence::text(name, d),
                sequence::json,
                out,
            ),
            Report::Events => emit(
                r.name(),
                events::collect(&sdk, &solang),
                |d| events::text(name, d),
                events::json,
                out,
            ),
            Report::Auth => emit(
                r.name(),
                auth::collect(&sdk, &solang),
                |d| auth::text(name, d),
                auth::json,
                out,
            ),
            Report::Opcodes => match out {
                None => opcodes::text(&sdk, &solang, args.opcodes),
                // A disassembly is not numbers, so it has no JSON form.
                Some(_) if args.opcodes == Mode::Dump => {
                    let note = "opcodes --dump".to_string();
                    if !no_json.contains(&note) {
                        no_json.push(note);
                    }
                }
                Some(m) => {
                    m.insert(
                        r.name().to_string(),
                        opcodes::json(&opcodes::collect(&sdk, &solang)),
                    );
                }
            },
            Report::Functions => emit(
                r.name(),
                functions::collect(&sdk, &solang),
                functions::text,
                functions::json,
                out,
            ),
            Report::Layout => emit(
                r.name(),
                layout::collect(&sdk, &solang),
                layout::text,
                layout::json,
                out,
            ),
        }
    }

    Ok(pair.map(Value::Object))
}

/// Render one report's data: as text, or as JSON under its name in `pair`.
fn emit<D>(
    report: &str,
    data: D,
    text: impl Fn(&D),
    json: impl Fn(&D) -> Value,
    pair: &mut Option<Map<String, Value>>,
) {
    match pair {
        Some(m) => {
            m.insert(report.to_string(), json(&data));
        }
        None => text(&data),
    }
}

/// Both builds of `name`, read from `out/`: `sdk.wasm`, and `solang` for the Solidity side.
fn load(name: &str, solang: &str) -> Result<(Vec<u8>, Vec<u8>)> {
    let sdk_path = format!("out/{name}/sdk.wasm");
    let solang_path = format!("out/{name}/{solang}");

    if !Path::new(&sdk_path).exists() {
        return Err(Error::failed(format!(
            "no build for `{name}` in out/{name}/"
        )));
    }
    if !Path::new(&solang_path).exists() {
        return Err(Error::failed(format!(
            "no {solang} for `{name}` in out/{name}/; build the pair again"
        )));
    }

    Ok((
        fs::read(&sdk_path).map_err(|_| Error::failed("failed to read sdk.wasm"))?,
        fs::read(&solang_path).map_err(|_| Error::failed(format!("failed to read {solang}")))?,
    ))
}

/// Format a difference with an explicit sign, e.g. `+12` / `-3`.
fn signed(d: i64) -> String {
    if d >= 0 {
        format!("+{d}")
    } else {
        d.to_string()
    }
}

/// The three cells of a row: each side, then `sdk` minus `solang`. A missing side is `—`,
/// and so is the difference.
fn cells(sdk: Option<usize>, solang: Option<usize>) -> (String, String, String) {
    let dash = || "—".to_string();
    match (sdk, solang) {
        (Some(s), Some(l)) => (s.to_string(), l.to_string(), signed(s as i64 - l as i64)),
        (Some(s), None) => (s.to_string(), dash(), dash()),
        (None, Some(l)) => (dash(), l.to_string(), dash()),
        (None, None) => (dash(), dash(), dash()),
    }
}

/// `text` on one line, every run of whitespace a single space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A report's heading: the text upper-cased and centred in a `━━━` rule.
fn banner(text: &str) {
    let label = format!("  {}  ", text.to_uppercase());
    let pad = WIDTH.saturating_sub(label.chars().count());

    let left = "━".repeat(pad / 2);
    let right = "━".repeat(pad - pad / 2);

    println!("{left}{label}{right}\n");
}

/// The contract name boxed in `═` at the top of a run.
fn title(name: &str) {
    let inner = WIDTH - 2;
    let line = "═".repeat(inner);
    let name = name.to_uppercase();
    let pad = inner.saturating_sub(name.chars().count());

    let left = " ".repeat(pad / 2);
    let right = " ".repeat(pad - pad / 2);

    println!("╔{line}╗");
    println!("║{left}{name}{right}║");
    println!("╚{line}╝\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each report in the REPORTS part of `help.md`, with its text joined onto one line.
    fn help_reports() -> Vec<(String, String)> {
        let help = include_str!("../../../help.md");
        let part = help
            .split("\nREPORTS\n")
            .nth(1)
            .and_then(|s| s.split("\nINPUTS\n").next())
            .expect("help.md has a REPORTS part before INPUTS");

        let mut out: Vec<(String, String)> = Vec::new();
        for line in part.lines().filter(|l| !l.trim().is_empty()) {
            // A report line starts with its name; a longer text goes on below it, indented.
            let starts = line.starts_with("    ") && !line.starts_with("     ");
            match (starts, out.last_mut()) {
                (true, _) => {
                    let (name, text) = line.trim().split_once("  ").expect("a name and a text");
                    out.push((name.to_string(), text.trim().to_string()));
                }
                (false, Some((_, text))) => {
                    text.push(' ');
                    text.push_str(line.trim());
                }
                (false, None) => panic!("text before the first report: {line}"),
            }
        }
        out
    }

    #[test]
    fn help_and_about_agree() {
        let help: Vec<(String, String)> = help_reports()
            .into_iter()
            .filter(|(name, _)| name != "all")
            .collect();
        let code: Vec<(String, String)> = Report::ALL
            .iter()
            .map(|r| (r.name().to_string(), r.about().to_string()))
            .collect();
        assert_eq!(help, code);
    }
}
