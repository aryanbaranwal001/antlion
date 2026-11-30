use rayon::prelude::*;
use serde_json::{Value, json};
use soroban_env_host::{
    Host, HostError, TryFromVal, Val,
    testutils::{generate_account_id, generate_bytes_array},
    xdr::{
        AccountId, Hash, HashIdPreimage, HashIdPreimageSorobanAuthorization, PublicKey, ScAddress,
        ScSpecTypeDef, ScVal, SorobanAuthorizedFunction, SorobanAuthorizedInvocation, Uint256,
    },
};

use super::call::{Setup, call, deploy};
use super::ledger::show;
use crate::wasm::{Contract, spec};

/// Who `user` is in a call: an account that signs for itself, or the source account of the
/// transaction, which needs no signature of its own.
#[derive(Clone, Copy)]
enum User {
    Account,
    Source,
}

impl User {
    fn label(self) -> &'static str {
        match self {
            User::Account => "account",
            User::Source => "source account",
        }
    }
}

/// The account passed as every `address` argument other than `callee`.
fn user() -> AccountId {
    AccountId(PublicKey::PublicKeyTypeEd25519(Uint256([7; 32])))
}

/// The last ledger a signature is good for. Fixed, so the hash depends only on the payload.
const EXPIRATION: u32 = 1000;

/// What the host asks one address to authorize for the call.
#[derive(PartialEq)]
struct Payload {
    /// `address user`, `address caller` and so on, or `source account`.
    credential: String,
    nonce: Option<i64>,
    /// The invocation tree on one line: each call, then the calls under it in braces.
    tree: String,
    /// The start of the hash a signer signs, or `none` for the source account.
    hash: String,
}

struct Run {
    answer: String,
    payloads: Vec<Payload>,
}

/// One side, or why it could not be deployed.
type Side = Result<Run, String>;

struct Case {
    user: User,
    sdk: Side,
    solang: Side,
    verdict: String,
}

enum Item {
    Unsupported(String),
    Call {
        name: String,
        sig: String,
        cases: Vec<Case>,
    },
}

pub struct Data {
    no_spec: bool,
    items: Vec<Item>,
}

/// Call every function in recording auth mode and record what the host asks each address to
/// authorize: the invocation tree, the credential, the nonce and the hash of the payload a
/// signer signs.
///
/// Each side is deployed twice into one host. The first copy is the caller; an argument named
/// `callee` gets the second copy, and every other `address` argument gets one account. Each
/// function runs once with that account as a plain account, and once with it as the source
/// account of the transaction.
pub fn collect(sdk: &Contract, solang: &Contract) -> Data {
    let (sw, lw, iface) = (sdk.wasm, solang.wasm, &sdk.interface);
    let items = iface
        .funcs
        .par_iter()
        .map(|f| {
            if !spec::args_supported(iface, &f.inputs) {
                return Item::Unsupported(spec::sig(f));
            }
            let cases = [User::Account, User::Source]
                .into_iter()
                .map(|user| {
                    let side = |wasm| {
                        run(wasm, iface, f, user).map_err(|e| super::one_line(&format!("{e:?}")))
                    };
                    let (sdk, solang) = (side(sw), side(lw));
                    let verdict = verdict(&sdk, &solang);
                    Case {
                        user,
                        sdk,
                        solang,
                        verdict,
                    }
                })
                .collect();
            Item::Call {
                name: f.name.clone(),
                sig: spec::sig(f),
                cases,
            }
        })
        .collect();

    Data {
        no_spec: iface.funcs.is_empty(),
        items,
    }
}

fn run(
    wasm: &[u8],
    iface: &spec::Interface,
    f: &spec::FnSpec,
    user: User,
) -> Result<Run, HostError> {
    let setup = Setup {
        cached: false,
        authed: false,
    };
    let (host, caller) = deploy(wasm, setup)?;
    let callee = host.register_test_contract_wasm_from_source_account(
        wasm,
        generate_account_id(&host),
        generate_bytes_array(&host),
    )?;
    if let User::Source = user {
        host.set_source_account(self::user())?;
    }
    host.switch_to_recording_auth(false)?;

    let address = |v: Val| match ScVal::try_from_val(&host, &v) {
        Ok(ScVal::Address(a)) => Ok(a),
        _ => Err(host_error()),
    };
    let (caller_at, callee_at) = (address(caller.to_val())?, address(callee.to_val())?);
    let name = |a: &ScAddress| {
        if *a == caller_at {
            "caller".to_string()
        } else if *a == callee_at {
            "callee".to_string()
        } else if *a == ScAddress::Account(self::user()) {
            "user".to_string()
        } else {
            show(&ScVal::Address(a.clone()))
        }
    };

    let args = |h: &Host, self_addr: Val| {
        f.inputs
            .iter()
            .zip(&f.names)
            .map(|(t, n)| match t {
                ScSpecTypeDef::Address if n == "callee" => Ok(callee.to_val()),
                ScSpecTypeDef::Address => {
                    Val::try_from_val(h, &ScVal::Address(ScAddress::Account(self::user())))
                        .map_err(HostError::from)
                }
                t => Ok(spec::build_args(
                    h,
                    self_addr,
                    iface,
                    std::slice::from_ref(t),
                    spec::Inputs::Small,
                )?[0]),
            })
            .collect::<Result<Vec<Val>, HostError>>()
    };
    // The host keeps the payloads of the last invocation that ran. A call that the host stops
    // before it starts, such as one to `__constructor`, leaves those of the second deploy.
    let recorded = || {
        host.get_recorded_auth_payloads().map(|v| {
            v.into_iter()
                .map(|p| (p.address, p.nonce, p.invocation))
                .collect::<Vec<_>>()
        })
    };
    let before = recorded().unwrap_or_default();
    let answer = match call(&host, caller, &f.name, args) {
        Ok((v, _)) => show(&ScVal::try_from_val(&host, &v)?),
        Err(e) => format!("[err] {:?}", e.error),
    };

    let network_id = host.with_ledger_info(|li| Ok(li.network_id))?;
    let mut payloads = Vec::new();
    let after = recorded()?;
    let ours = if after == before { Vec::new() } else { after };
    for (address, nonce, invocation) in ours {
        let hash = match (&address, nonce) {
            (Some(_), Some(nonce)) => {
                let preimage =
                    HashIdPreimage::SorobanAuthorization(HashIdPreimageSorobanAuthorization {
                        network_id: Hash(network_id),
                        nonce,
                        signature_expiration_ledger: EXPIRATION,
                        invocation: invocation.clone(),
                    });
                host.metered_hash_xdr(&preimage)?[..6]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect()
            }
            _ => "none".to_string(),
        };
        payloads.push(Payload {
            credential: match &address {
                Some(a) => format!("address {}", name(a)),
                None => "source account".to_string(),
            },
            nonce,
            tree: tree(&invocation, &name),
            hash,
        });
    }
    Ok(Run { answer, payloads })
}

fn host_error() -> HostError {
    use soroban_env_host::xdr::{ScErrorCode, ScErrorType};
    (ScErrorType::Value, ScErrorCode::UnexpectedType).into()
}

/// `contract.function(args)`, then the calls under it in braces.
fn tree(inv: &SorobanAuthorizedInvocation, name: &dyn Fn(&ScAddress) -> String) -> String {
    let head = match &inv.function {
        SorobanAuthorizedFunction::ContractFn(c) => {
            let args: Vec<String> = c
                .args
                .iter()
                .map(|a| match a {
                    ScVal::Address(a) => name(a),
                    a => show(a),
                })
                .collect();
            format!(
                "{}.{}({})",
                name(&c.contract_address),
                c.function_name.0.to_utf8_string_lossy(),
                args.join(", ")
            )
        }
        _ => "create contract".to_string(),
    };
    if inv.sub_invocations.is_empty() {
        return head;
    }
    let subs: Vec<String> = inv.sub_invocations.iter().map(|s| tree(s, name)).collect();
    format!("{head} {{ {} }}", subs.join(", "))
}

/// `same`, `none asked`, or which parts differ.
fn verdict(sdk: &Side, solang: &Side) -> String {
    let (Ok(a), Ok(b)) = (sdk, solang) else {
        return "not compared, a deploy failed".to_string();
    };
    let mut parts = Vec::new();
    if a.answer != b.answer {
        parts.push("answer");
    }
    if a.payloads.len() != b.payloads.len() {
        parts.push("payload count");
    }
    let pairs: Vec<_> = a.payloads.iter().zip(&b.payloads).collect();
    if pairs.iter().any(|(x, y)| x.tree != y.tree) {
        parts.push("tree");
    }
    if pairs.iter().any(|(x, y)| x.credential != y.credential) {
        parts.push("credential");
    }
    if pairs.iter().any(|(x, y)| x.nonce != y.nonce) {
        parts.push("nonce");
    }
    if parts.is_empty() && pairs.iter().any(|(x, y)| x.hash != y.hash) {
        parts.push("hash");
    }
    match parts.as_slice() {
        [] if a.payloads.is_empty() && b.payloads.is_empty() => "none asked".to_string(),
        [] => "same".to_string(),
        p => format!("differs: {}", p.join(", ")),
    }
}

pub fn text(name: &str, d: &Data) {
    super::banner("auth");

    if d.no_spec {
        println!("[skip] no contract spec found for `{name}`, nothing to invoke");
        println!();
        return;
    }

    for item in &d.items {
        let (sig, cases) = match item {
            Item::Unsupported(sig) => {
                println!("[skip] {sig}: unsupported arg types");
                continue;
            }
            Item::Call { sig, cases, .. } => (sig, cases),
        };
        if cases.iter().all(|c| c.verdict == "none asked") {
            println!("{sig} → auth: none asked\n");
            continue;
        }
        println!("{sig}\n");
        for c in cases {
            println!("user: {}", c.user.label());
            print_side("sdk", &c.sdk);
            print_side("solang", &c.solang);
            println!("→ auth: {}\n", c.verdict);
        }
    }

    if super::notes() {
        println!(
            "note: hash is the start of the sha256 a signer signs, expiring at ledger {EXPIRATION}"
        );
        println!();
    }
}

fn print_side(side: &str, s: &Side) {
    let r = match s {
        Ok(r) => r,
        Err(e) => {
            println!("  {side:<7} [err] {e}");
            return;
        }
    };
    println!("  {side:<7} answer {}", r.answer);
    for (i, p) in r.payloads.iter().enumerate() {
        let nonce = p.nonce.map_or("none".to_string(), |n| n.to_string());
        println!(
            "          payload {}: {}, nonce {nonce}, hash {}",
            i + 1,
            p.credential,
            p.hash
        );
        println!("            {}", p.tree);
    }
}

/// A deploy that failed is `{"err": ...}` in place of `answer` and `payloads`.
pub fn json(d: &Data) -> Value {
    let side = |s: &Side| match s {
        Ok(r) => {
            let payloads: Vec<Value> = r
                .payloads
                .iter()
                .map(|p| {
                    json!({
                        "credential": p.credential,
                        "nonce": p.nonce,
                        "tree": p.tree,
                        "hash": p.hash,
                    })
                })
                .collect();
            json!({ "answer": r.answer, "payloads": payloads })
        }
        Err(e) => json!({ "err": e }),
    };

    let mut functions = Vec::new();
    let mut skipped = Vec::new();
    for item in &d.items {
        match item {
            Item::Unsupported(sig) => skipped.push(json!(sig)),
            Item::Call { name, sig, cases } => {
                let cases: Vec<Value> = cases
                    .iter()
                    .map(|c| {
                        json!({
                            "user": c.user.label(),
                            "sdk": side(&c.sdk),
                            "solang": side(&c.solang),
                            "auth": c.verdict,
                        })
                    })
                    .collect();
                functions.push(json!({ "function": name, "signature": sig, "cases": cases }));
            }
        }
    }

    json!({ "no_spec": d.no_spec, "functions": functions, "skipped": skipped })
}
