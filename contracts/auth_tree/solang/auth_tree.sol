// SPDX-License-Identifier: Apache-2.0
pragma solidity ^0.8.0;

/// Authorization across a contract call. The same build is deployed twice: one copy calls
/// `need_auth` on the other, passed as `callee`.
///
/// `need_auth` asks `user` and answers `1`. `call_auth` asks `user`, then calls the callee,
/// which asks again. `call_only` calls the callee without asking first. `call_twice` calls
/// the callee two times. `call_self` makes the callee ask for this contract.
///
/// Solang cannot call through an interface on Soroban (the compiler panics), so each call
/// is the low level `call` with the function name and its arguments.
///
/// Function names match the sdk side so the builds pair by name.
contract Auth_tree {
    function need_auth(address user) public returns (uint32) {
        user.requireAuth();
        return 1;
    }

    function call_auth(address callee, address user) public returns (uint32) {
        user.requireAuth();
        return ask(callee, user);
    }

    function call_only(address callee, address user) public returns (uint32) {
        return ask(callee, user);
    }

    function call_twice(address callee, address user) public returns (uint32) {
        return ask(callee, user) + ask(callee, user);
    }

    function call_self(address callee) public returns (uint32) {
        return ask(callee, address(this));
    }

    function ask(address callee, address user) internal returns (uint32) {
        bytes payload = abi.encode("need_auth", user);
        (bool ok, bytes ret) = callee.call(payload);
        require(ok);
        return abi.decode(ret, (uint32));
    }
}
