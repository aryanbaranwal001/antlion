use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use rayon::prelude::*;
use serde_json::{Value, json};
use soroban_env_host::{
    Host, HostError, ModuleCache, Object, Tag, TraceEvent, TraceHook, TryFromVal, Val,
    budget::Budget,
    e2e_invoke::{
        self, RecordingInvocationAuthMode, RecordingInvocationAuthParams, TtlLedgerEntryMeta,
    },
    storage::{EntryWithLiveUntil, SnapshotSource},
    testutils::generate_account_id,
    xdr::{
        ContractDataDurability, DecoratedSignature, HostFunction, InvokeContractArgs,
        InvokeHostFunctionOp, LedgerKey, Limits, Memo, MuxedAccount, Operation, OperationBody,
        Preconditions, PublicKey, ReadXdr, ScAddress, ScSpecTypeDef, ScSymbol, ScVal,
        SequenceNumber, Signature, SignatureHint, SorobanResourcesExtV0, SorobanTransactionData,
        SorobanTransactionDataExt, Transaction, TransactionEnvelope, TransactionExt,
        TransactionV1Envelope, WriteXdr,
    },
};

use super::call::{Setup, deploy};
use super::fees;
use super::ledger::show;
use crate::wasm::{Contract, spec};

const SIDE: usize = 7;
const NUM: usize = 6;
const CLASS: usize = 10;
const CPU: usize = 9;
const FEE: usize = 7;

/// The host functions that read or write contract storage, as the trace names them.
const STORAGE_CALLS: [&str; 9] = [
    "get_contract_data",
    "has_contract_data",
    "put_contract_data",
    "del_contract_data",
    "extend_contract_data_ttl",
    "extend_current_contract_instance_and_code_ttl",
    "extend_contract_instance_ttl",
    "extend_contract_instance_and_code_ttl",
    "extend_contract_code_ttl",
];

/// One ledger entry the call wrote, and its size before and after.
struct Write {
    entry: String,
    /// The entry's size for rent, in bytes; 0 when it did not exist.
    before: u32,
    /// `None` when the call deleted it.
    after: Option<u32>,
}

/// One host call the contract made: the host function's name, each argument and what it
/// returned. An object is shown as its value, not as its handle.
#[derive(Clone, PartialEq)]
pub(super) struct HostCall {
    pub(super) name: &'static str,
    pub(super) args: Vec<String>,
    /// The value it returned, or `[err] ...` when it failed.
    pub(super) ret: String,
    /// The CPU instructions charged from the call to its return, nested host calls included.
    pub(super) cpu: u64,
    /// How many host calls it is nested in: 0 for a call the contract made itself.
    pub(super) depth: usize,
}

/// The host calls of one run, as the trace hook records them.
#[derive(Default)]
struct Tracer {
    calls: Vec<HostCall>,
    /// The calls not yet returned: their index, and the CPU when they began.
    open: Vec<(usize, u64)>,
    /// What reading the values of objects charged to the budget. It is not the contract's
    /// work, so it is taken off every number the run gives.
    cpu: u64,
    mem: u64,
}

impl Tracer {
    /// `read` with what it charged to the budget kept apart.
    fn apart<T>(&mut self, host: &Host, read: impl FnOnce() -> T) -> T {
        let budget = host.budget_cloned();
        let used = || {
            (
                budget.get_cpu_insns_consumed().unwrap_or(0),
                budget.get_mem_bytes_consumed().unwrap_or(0),
            )
        };
        let (c, m) = used();
        let out = read();
        let (c2, m2) = used();
        self.cpu += c2 - c;
        self.mem += m2 - m;
        out
    }

    /// The CPU so far, less what the reads charged.
    fn now(&self, host: &Host) -> u64 {
        host.budget_cloned().get_cpu_insns_consumed().unwrap_or(0) - self.cpu
    }

    fn event(&mut self, host: &Host, event: &TraceEvent) {
        match event {
            TraceEvent::EnvCall(name, args) => {
                let args = self.apart(host, || args.iter().map(|a| value(host, a)).collect());
                self.open.push((self.calls.len(), self.now(host)));
                self.calls.push(HostCall {
                    name,
                    args,
                    ret: String::new(),
                    cpu: 0,
                    depth: self.open.len() - 1,
                });
            }
            TraceEvent::EnvRet(_, res) => {
                let Some((i, start)) = self.open.pop() else {
                    return;
                };
                self.calls[i].cpu = self.now(host) - start;
                self.calls[i].ret = self.apart(host, || match res {
                    Ok(v) => value(host, v),
                    Err(e) => format!("[err] {:?}", e.error),
                });
            }
            _ => {}
        }
    }
}

/// A host call argument or return value as text. An object, which the host shows as a
/// handle such as `Vec(obj#3)`, is read from the host and shown as its value.
fn value(host: &Host, v: &dyn std::fmt::Debug) -> String {
    let raw = format!("{v:?}");
    let Some((name, rest)) = raw.split_once("(obj#") else {
        return raw;
    };
    let Some(handle) = rest.strip_suffix(')').and_then(|n| n.parse::<u32>().ok()) else {
        return raw;
    };
    let tag = match name {
        "U64" => Tag::U64Object,
        "I64" => Tag::I64Object,
        "Timepoint" => Tag::TimepointObject,
        "Duration" => Tag::DurationObject,
        "U128" => Tag::U128Object,
        "I128" => Tag::I128Object,
        "U256" => Tag::U256Object,
        "I256" => Tag::I256Object,
        "Bytes" => Tag::BytesObject,
        "String" => Tag::StringObject,
        "Symbol" => Tag::SymbolObject,
        "Vec" => Tag::VecObject,
        "Map" => Tag::MapObject,
        "Address" => Tag::AddressObject,
        "MuxedAddress" => Tag::MuxedAddressObject,
        _ => return raw,
    };
    let val = Object::from_handle_and_tag(handle, tag).to_val();
    match ScVal::try_from_val(host, &val) {
        Ok(v) => format!("{name}({})", show(&v)),
        Err(_) => raw,
    }
}

/// What one call touched: the entries in its footprint, the bytes it wrote, and every
/// storage host call it made, by function and storage class.
pub(super) struct Access {
    pub(super) result: String,
    read_only: usize,
    read_write: usize,
    write_bytes: u32,
    writes: Vec<Write>,
    /// `get_contract_data instance` and so on, with how many times each was called.
    calls: BTreeMap<String, usize>,
    /// Every host call the contract made, in order.
    pub(super) trace: Vec<HostCall>,
    /// Each entry read again with no write to it between, and how many extra reads.
    repeats: Vec<(String, usize)>,
    /// What the enforced run charged to its budget: CPU instructions and memory bytes.
    pub(super) cpu: u64,
    pub(super) mem: u64,
    /// What the network would charge for the call, in stroops.
    fee: fees::Fee,
}

type Side = Result<Box<Access>, String>;

enum Item {
    Unsupported(String),
    Traced {
        name: String,
        sig: String,
        sdk: Side,
        solang: Side,
    },
}

pub struct Data {
    no_spec: bool,
    items: Vec<Item>,
}

/// Invoke every function once on both builds, as the network does, and record which
/// ledger entries the call touched and every storage host call it made.
///
/// Each function runs on a fresh deploy with `small` arguments. The call is first run in
/// recording mode, which finds its footprint and its authorizations, then again in
/// enforcing mode with that footprint and a trace of every host call. An address argument
/// is the transaction's source account, so its authorization needs no signature.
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
                trace(wasm, iface, &f.name, &f.inputs, spec::Inputs::Small)
                    .map(Box::new)
                    .map_err(|e| super::one_line(&format!("{e:?}")))
            };
            Item::Traced {
                name: f.name.clone(),
                sig: spec::sig(f),
                sdk: side(sw),
                solang: side(lw),
            }
        })
        .collect();

    Data {
        no_spec: iface.funcs.is_empty(),
        items,
    }
}

/// The ledger as it is after the deploy.
struct Snapshot(BTreeMap<LedgerKey, EntryWithLiveUntil>);

impl SnapshotSource for Snapshot {
    fn get(&self, key: &Rc<LedgerKey>) -> Result<Option<EntryWithLiveUntil>, HostError> {
        Ok(self.0.get(key.as_ref()).cloned())
    }
}

/// Run `func` once on a fresh deploy of `wasm` with `kind` arguments as the network does,
/// recorded first and then enforced, and trace every host call of the enforced run.
pub(super) fn trace(
    wasm: &[u8],
    iface: &spec::Interface,
    func: &str,
    inputs: &[ScSpecTypeDef],
    kind: spec::Inputs,
) -> Result<Access, HostError> {
    let setup = Setup {
        cached: false,
        authed: false,
    };
    let (host, contract) = deploy(wasm, setup)?;
    let ledger_info = host.with_ledger_info(|li| Ok(li.clone()))?;
    let source = generate_account_id(&host);

    let ScVal::Address(contract_address) = ScVal::try_from_val(&host, &contract.to_val())? else {
        unreachable!("[err] a contract address is an address");
    };
    let source_val = Val::try_from_val(&host, &ScVal::Address(ScAddress::Account(source.clone())))?;
    let args = spec::build_args(&host, source_val, iface, inputs, kind)?
        .iter()
        .map(|v| ScVal::try_from_val(&host, v))
        .collect::<Result<Vec<_>, _>>()?;

    let snapshot = Snapshot(
        host.get_stored_entries()?
            .into_iter()
            .filter_map(|(k, e)| e.map(|e| ((*k).clone(), e)))
            .collect(),
    );

    let host_fn = HostFunction::InvokeContract(InvokeContractArgs {
        contract_address,
        function_name: ScSymbol(func.try_into()?),
        args: args.try_into()?,
    });

    // Recording mode finds the footprint and the authorizations, as a simulation does.
    let snapshot = Rc::new(snapshot);
    let recorded = e2e_invoke::invoke_host_function_in_recording_mode(
        &Budget::default(),
        false,
        &host_fn,
        &source,
        RecordingInvocationAuthMode::Recording(RecordingInvocationAuthParams::new(true, false)),
        ledger_info.clone(),
        snapshot.clone(),
        [0; 32],
        &mut Vec::new(),
    )?;

    // Enforcing mode runs the call as the network would, with a trace of every host call.
    let budget = Budget::default();
    let footprint = &recorded.resources.footprint;
    let keys: Vec<&LedgerKey> = footprint
        .read_only
        .iter()
        .chain(footprint.read_write.iter())
        .collect();
    let mut entries = Vec::new();
    for k in &keys {
        entries.push(match snapshot.0.get(k) {
            Some((e, live_until)) => {
                let xdr = e.to_xdr(Limits::none())?;
                let size = e2e_invoke::entry_size_for_rent(&budget, e, xdr.len() as u32)?;
                let meta = live_until.map(|l| TtlLedgerEntryMeta {
                    live_until_ledger: l,
                    entry_size_for_rent: size,
                });
                (Some(xdr), meta)
            }
            None => (None, None),
        });
    }

    let tracer = Rc::new(RefCell::new(Tracer::default()));
    let seen = tracer.clone();
    let hook: TraceHook = Rc::new(move |host, event| {
        seen.borrow_mut().event(host, &event);
        Ok(())
    });

    // The network keeps every live contract parsed (CAP-0065), so the enforced run gets
    // the module from a cache, parsed outside its budget.
    let cache = ModuleCache::new(&host)?;
    cache.add_stored_contracts(&host)?;

    let auth = recorded
        .auth
        .iter()
        .map(|a| a.to_xdr(Limits::none()))
        .collect::<Result<Vec<_>, _>>()?;
    let out = e2e_invoke::invoke_host_function(
        &budget,
        false,
        host_fn.to_xdr(Limits::none())?,
        recorded.resources.to_xdr(Limits::none())?,
        &recorded.restored_rw_entry_indices,
        source.to_xdr(Limits::none())?,
        auth.into_iter(),
        ledger_info.clone(),
        entries.into_iter(),
        vec![0; 32],
        &mut Vec::new(),
        Some(hook),
        Some(cache),
    )?;

    let result = match &out.encoded_invoke_result {
        Ok(v) => show(&ScVal::from_xdr(v, Limits::none())?),
        Err(e) => format!("[err] {:?}", e.error),
    };
    let mut writes = Vec::new();
    for c in out.ledger_changes.iter().filter(|c| !c.read_only) {
        let key = LedgerKey::from_xdr(&c.encoded_key, Limits::none())?;
        writes.push(Write {
            entry: entry_name(&key),
            before: c.old_entry_size_bytes_for_rent,
            after: c
                .encoded_new_value
                .as_ref()
                .map(|_| c.new_entry_size_bytes_for_rent),
        });
    }

    let trace = std::mem::take(&mut tracer.borrow_mut().calls);
    let mut calls = BTreeMap::new();
    for c in trace.iter().filter(|c| STORAGE_CALLS.contains(&c.name)) {
        // The storage class is the call's last argument, where it has one.
        let class = c
            .args
            .last()
            .map(|a| a.to_lowercase())
            .filter(|a| matches!(a.as_str(), "instance" | "persistent" | "temporary"));
        let label = match class {
            Some(class) => format!("{} {class}", c.name),
            None => c.name.to_string(),
        };
        *calls.entry(label).or_insert(0) += 1;
    }
    let restored = &recorded.restored_rw_entry_indices;
    let tx = TransactionEnvelope::Tx(TransactionV1Envelope {
        tx: Transaction {
            source_account: match &source.0 {
                PublicKey::PublicKeyTypeEd25519(k) => MuxedAccount::Ed25519(k.clone()),
            },
            fee: 0,
            seq_num: SequenceNumber(0),
            cond: Preconditions::None,
            memo: Memo::None,
            operations: vec![Operation {
                source_account: None,
                body: OperationBody::InvokeHostFunction(InvokeHostFunctionOp {
                    host_function: host_fn.clone(),
                    auth: recorded.auth.clone().try_into()?,
                }),
            }]
            .try_into()?,
            ext: TransactionExt::V1(SorobanTransactionData {
                ext: if restored.is_empty() {
                    SorobanTransactionDataExt::V0
                } else {
                    SorobanTransactionDataExt::V1(SorobanResourcesExtV0 {
                        archived_soroban_entries: restored.clone().try_into()?,
                    })
                },
                resources: recorded.resources.clone(),
                resource_fee: 0,
            }),
        },
        signatures: vec![DecoratedSignature {
            hint: SignatureHint([0; 4]),
            signature: Signature(vec![0; 64].try_into()?),
        }]
        .try_into()?,
    });
    let repeats = repeats(&trace);
    let (cpu, mem) = {
        let t = tracer.borrow();
        (
            budget.get_cpu_insns_consumed()? - t.cpu,
            budget.get_mem_bytes_consumed()? - t.mem,
        )
    };
    // An entry that lives in memory, as all live contract data and code does, is no disk
    // read; a classic entry, such as an account, and a restored entry are.
    let classic = keys
        .iter()
        .filter(|k| !matches!(k, LedgerKey::ContractData(_) | LedgerKey::ContractCode(_)))
        .count();
    let fee = fees::fee(
        &fees::TransactionResources {
            instructions: cpu.try_into().unwrap_or(u32::MAX),
            disk_read_entries: (classic + restored.len()) as u32,
            write_entries: footprint.read_write.len() as u32,
            disk_read_bytes: recorded.resources.disk_read_bytes,
            write_bytes: recorded.resources.write_bytes,
            contract_events_size_bytes: out
                .encoded_contract_events
                .iter()
                .map(|e| e.len() as u32)
                .sum(),
            transaction_size_bytes: tx.to_xdr(Limits::none())?.len() as u32,
        },
        &e2e_invoke::extract_rent_changes(&out.ledger_changes),
        ledger_info.sequence_number,
    );
    Ok(Access {
        cpu,
        mem,
        fee,
        repeats,
        result,
        read_only: footprint.read_only.len(),
        read_write: footprint.read_write.len(),
        write_bytes: recorded.resources.write_bytes,
        writes,
        calls,
        trace,
    })
}

/// The reads of an entry that repeat with no write to it between: a `has` after a `has`,
/// or any read after a `get`, which already gave the value. A `get` after a `has` is not
/// one, because a `get` of an entry that is not there fails.
fn repeats(trace: &[HostCall]) -> Vec<(String, usize)> {
    let mut seen: BTreeMap<(String, String), (bool, bool)> = BTreeMap::new();
    let mut out: Vec<(String, usize)> = Vec::new();
    for c in trace {
        let (Some(key), Some(class)) = (c.args.first(), c.args.last()) else {
            continue;
        };
        let id = (class.to_lowercase(), key.clone());
        match c.name {
            "get_contract_data" | "has_contract_data" => {
                let (has, get) = seen.entry(id.clone()).or_default();
                let is_get = c.name == "get_contract_data";
                if *get || (*has && !is_get) {
                    let label = format!("{} {}", id.0, id.1);
                    match out.iter_mut().find(|(l, _)| *l == label) {
                        Some((_, n)) => *n += 1,
                        None => out.push((label, 1)),
                    }
                }
                if is_get {
                    *get = true;
                } else {
                    *has = true;
                }
            }
            "put_contract_data" | "del_contract_data" => {
                seen.remove(&id);
            }
            _ => {}
        }
    }
    out
}

/// A ledger key, short: the storage class and the key for contract data.
pub(super) fn entry_name(k: &LedgerKey) -> String {
    match k {
        LedgerKey::ContractData(d) => match &d.key {
            ScVal::LedgerKeyContractInstance => "instance entry".to_string(),
            key => {
                let class = match d.durability {
                    ContractDataDurability::Persistent => "persistent",
                    ContractDataDurability::Temporary => "temporary",
                };
                format!("{class} {}", show(key))
            }
        },
        LedgerKey::ContractCode(_) => "contract code".to_string(),
        LedgerKey::Account(_) => "account".to_string(),
        other => format!("{other:?}"),
    }
}

pub fn text(name: &str, d: &Data) {
    super::banner("storage access");

    if d.no_spec {
        println!("[skip] no contract spec found for `{name}`, nothing to invoke");
        println!();
        return;
    }

    for item in &d.items {
        let (sig, s, l) = match item {
            Item::Unsupported(sig) => {
                println!("[skip] {sig}: unsupported arg types");
                continue;
            }
            Item::Traced {
                sig, sdk, solang, ..
            } => (sig, sdk, solang),
        };

        println!("{sig}\n");
        println!(
            "{:<SIDE$} {:>NUM$} {:>NUM$} {:>NUM$} {:>CPU$} {:>FEE$}  result",
            "side", "read", "write", "bytes", "cpu", "fee"
        );
        for (side, x) in [("sdk", s), ("solang", l)] {
            match x {
                Ok(a) => println!(
                    "{side:<SIDE$} {:>NUM$} {:>NUM$} {:>NUM$} {:>CPU$} {:>FEE$}  {}",
                    a.read_only,
                    a.read_write,
                    a.write_bytes,
                    a.cpu,
                    a.fee.total(),
                    a.result
                ),
                Err(e) => println!("{side:<SIDE$} [err] {e}"),
            }
        }
        println!();
        let (sa, la) = (s.as_deref().ok(), l.as_deref().ok());
        print_writes(sa, la);
        print_calls(sa, la);
        print_repeats(sa, la);
    }

    if super::notes() {
        println!("note: read and write are ledger entries, bytes are the bytes written");
        println!(
            "note: fee is the resource fee in stroops at the mainnet settings of ledger {}",
            fees::LEDGER
        );
        println!();
    }
}

pub fn json(d: &Data) -> Value {
    let side = |x: &Side| match x {
        Ok(a) => json!({
            "result": a.result,
            "read_only": a.read_only,
            "read_write": a.read_write,
            "write_bytes": a.write_bytes,
            "cpu": a.cpu,
            "mem": a.mem,
            "fee": a.fee.json(),
            "writes": a.writes.iter().map(|w| json!({
                "entry": w.entry,
                "before": w.before,
                "after": w.after,
            })).collect::<Vec<_>>(),
            "calls": a.calls,
            "repeated_reads": a.repeats.iter().map(|(e, n)| json!({ "entry": e, "extra": n })).collect::<Vec<_>>(),
        }),
        Err(e) => json!({ "err": e }),
    };

    let mut functions = Vec::new();
    let mut skipped = Vec::new();
    for item in &d.items {
        match item {
            Item::Unsupported(sig) => skipped.push(json!(sig)),
            Item::Traced {
                name,
                sig,
                sdk,
                solang,
            } => functions.push(json!({
                "function": name,
                "signature": sig,
                "sdk": side(sdk),
                "solang": side(solang),
            })),
        }
    }

    json!({ "no_spec": d.no_spec, "functions": functions, "skipped": skipped })
}

/// The size of a written entry before and after the call.
fn change(w: &Write) -> String {
    match w.after {
        Some(n) => format!("{} -> {n} bytes", w.before),
        None => format!("{} -> deleted", w.before),
    }
}

/// The entries written. An entry with the same name on both sides, such as the instance,
/// is one row; the others are one line each, because the two builds use other keys.
fn print_writes(sdk: Option<&Access>, solang: Option<&Access>) {
    let sw = sdk.map_or(&[][..], |a| &a.writes[..]);
    let lw = solang.map_or(&[][..], |a| &a.writes[..]);
    let find = |ws: &[Write], name: &str| ws.iter().position(|w| w.entry == name);

    let paired: Vec<(&Write, &Write)> = sw
        .iter()
        .filter_map(|a| find(lw, &a.entry).map(|j| (a, &lw[j])))
        .collect();
    if !paired.is_empty() {
        let w = paired
            .iter()
            .map(|(a, _)| a.entry.chars().count())
            .fold("entry written".len(), usize::max);
        let v = paired
            .iter()
            .map(|(a, _)| change(a).len())
            .fold("sdk".len(), usize::max);
        println!("{:<w$}  {:<v$}  solang", "entry written", "sdk");
        for (a, b) in &paired {
            println!("{:<w$}  {:<v$}  {}", a.entry, change(a), change(b));
        }
        println!();
    }

    let mut lines = Vec::new();
    for (side, mine, other) in [("sdk", sw, lw), ("solang", lw, sw)] {
        for w in mine.iter().filter(|w| find(other, &w.entry).is_none()) {
            lines.push(format!("{side:<SIDE$} wrote  {}: {}", w.entry, change(w)));
        }
    }
    if !lines.is_empty() {
        println!("{}\n", lines.join("\n"));
    }
}

/// Each storage host call and its class, with how many times each side made it.
fn print_calls(sdk: Option<&Access>, solang: Option<&Access>) {
    let mut keys: Vec<&String> = [sdk, solang]
        .into_iter()
        .flatten()
        .flat_map(|a| a.calls.keys())
        .collect();
    keys.sort();
    keys.dedup();
    if keys.is_empty() {
        return;
    }
    let split = |k: &str| {
        k.split_once(' ')
            .map_or((k.to_string(), "—".to_string()), |(n, c)| {
                (n.to_string(), c.to_string())
            })
    };
    let w = keys
        .iter()
        .map(|k| split(k).0.len())
        .fold("storage call".len(), usize::max);
    let count = |a: Option<&Access>, k: &str| match a {
        Some(a) => a.calls.get(k).copied().unwrap_or(0).to_string(),
        None => "—".to_string(),
    };
    println!(
        "{:<w$}  {:<CLASS$} {:>NUM$} {:>NUM$}",
        "storage call", "class", "sdk", "solang"
    );
    for k in keys {
        let (name, class) = split(k);
        println!(
            "{name:<w$}  {class:<CLASS$} {:>NUM$} {:>NUM$}",
            count(sdk, k),
            count(solang, k)
        );
    }
    println!();
}

/// The entries each side read again with no write between, which a build could skip.
fn print_repeats(sdk: Option<&Access>, solang: Option<&Access>) {
    let mut lines = Vec::new();
    for (side, a) in [("sdk", sdk), ("solang", solang)] {
        for (entry, n) in a.into_iter().flat_map(|a| &a.repeats) {
            let times = if *n == 1 { "time" } else { "times" };
            lines.push(format!("{side:<SIDE$} read again  {entry}: {n} {times}"));
        }
    }
    if !lines.is_empty() {
        println!("{}\n", lines.join("\n"));
    }
}
