#![no_std]
use soroban_sdk::{Address, Env, IntoVal, contract, contractimpl, symbol_short, vec};

#[contract]
pub struct AuthTree;

/// Authorization across a contract call. The same build is deployed twice: one copy calls
/// `need_auth` on the other, passed as `callee`.
///
/// `need_auth` asks `user` and answers `1`. `call_auth` asks `user`, then calls the callee,
/// which asks again. `call_only` calls the callee without asking first. `call_twice` calls
/// the callee two times. `call_self` makes the callee ask for this contract.
#[contractimpl]
impl AuthTree {
    pub fn need_auth(user: Address) -> u32 {
        user.require_auth();
        1
    }

    pub fn call_auth(env: Env, callee: Address, user: Address) -> u32 {
        user.require_auth();
        ask(&env, &callee, &user)
    }

    pub fn call_only(env: Env, callee: Address, user: Address) -> u32 {
        ask(&env, &callee, &user)
    }

    pub fn call_twice(env: Env, callee: Address, user: Address) -> u32 {
        ask(&env, &callee, &user) + ask(&env, &callee, &user)
    }

    pub fn call_self(env: Env, callee: Address) -> u32 {
        ask(&env, &callee, &env.current_contract_address())
    }
}

fn ask(env: &Env, callee: &Address, user: &Address) -> u32 {
    env.invoke_contract(
        callee,
        &symbol_short!("need_auth"),
        vec![env, user.into_val(env)],
    )
}
