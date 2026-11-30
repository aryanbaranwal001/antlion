antlion: a differential harness for Soroban contracts built two ways:
the Rust soroban-sdk, and Solidity through Solang.

USAGE

    antlion --build <contract>...
    antlion --compare <name>... --report <report>... [--json] [--bare] [--release] [--jobs <n>]
    antlion --interactive
    antlion --help
    antlion --version

COMMANDS

    --build <contract>... compile each <contract>/{sdk,solang} into out/<name>/,
                          and the solang side again with --release
    --compare <name>...   diff both builds of each contract, in the order given
    --interactive         open a terminal UI that suggests each word of a command as
                          you type it, runs it, and shows its output
    --help                print this help
    --version             print the version

    --build takes a path to each pair directory, relative to the working directory
    unless absolute. There is no fallback: a bare `flow` means ./flow. <name> is
    the last component of that path, and names the output directory.

OPTIONS

    --report <report>...  reports to run; required, pass `all` for every one
    --json                print one JSON document in place of the text reports
    --bare                leave out the fixed notes (units, marks) and the lines
                          that explain how a report ran; notes that come from
                          the run, such as counts and verdicts, stay
    --detail              right after opcodes or cost; opcodes: break each bucket
                          into its opcodes; cost: add what each cost type charged
    --dump                right after opcodes only: side-by-side disassembly
    --combine             right after returns only: also call each function of
                          two or more arguments with a class of its own for each
                          argument, every combination for 2 or 3 and a pairwise
                          set for more
    --release             compare with the Solidity build made with solang
                          --release, which leaves out the prints and the runtime
                          error logs
    --jobs <n>            threads for the reports that call contracts; default 4,
                          or fewer on a machine with fewer cores

REPORTS

    size        total wasm byte size
    sections    per-section byte breakdown, with the rent each section pays
    imports     which host functions each side imports
    interface   every exported function's signature, checked against the exports
    meta        the protocol each build needs, its metadata text, and every type,
                error and event its spec declares
    returns     what each function answers, side by side, checked against the
                return type each spec declares
    cost        metered cost of calling each function, module cached as on chain,
                split into instantiate and run, on empty and on warm storage,
                checked at another address, ledger and time and against the
                network run, and the cost to fail of every call that fails at any
                input
    scaling     how the cost of each function grows with its size, 0 to 64, with
                the stored data and with the argument alone
    ledger      what each function leaves in storage: class, key and value
    access      which ledger entries each call reads and writes, their sizes,
                every storage host call it makes, its cpu and its fee in stroops,
                run as the network runs it, and how its largest entry grows with n
    trace       every host call each call makes, in order, with its arguments,
                return value and cpu, counted and lined up side by side, also at
                each input where a side fails
    ttl         how long each entry lives, the rent of the deploy and of each
                call, and what each side does once its entries expire
    sequence    every function called in order on one deploy, twice over, with
                every getter compared after each step
    events      the events each function emits, and the diagnostics of a failure
    auth        what each call asks each address to authorize: the invocation
                tree, the credential, the nonce and the hash a signer signs
    opcodes     opcode histogram, bucketed by kind
    functions   per-function size and complexity, the code each export reaches,
                and a warning where the optimiser may have removed its work
    layout      declared memory, globals and tables
    all         every report above, in that order

INPUTS

    returns calls every function once per input row. cost, ledger, access,
    trace, ttl, sequence and events use `small`; cost and trace also run
    large, bound and neg, and keep the ones where a side fails. scaling sets
    every integer argument to n and gives every list n elements, for n from
    0 to 64.

    small       values that ride inline in the 56 bit Val payload
    large       values past the payload, passed as object handles, and a
                second address
    bound       the largest inline value, and type extremes
    neg         negatives, zeros and empties

    Functions that take a struct also get, with every other argument at `small`:

    extra       the struct plus a field it does not declare
    short       the struct without its last field
    wrong       its first field as the wrong type
    asvec       the right values as a vec rather than a map

    Functions with any other argument also get:

    badarg      that argument as the wrong type: i32(-1), or u32::MAX for an i32

    Every row above runs with no authorization. Functions that take an address
    also get:

    authed      `small`, with every authorization the call asks for granted

    auth calls every function with `small`, in recording auth mode, once with
    every address as an account and once with it as the source account. Each
    side is deployed twice: an argument named `callee` gets the second deploy.

    Structs are built the way soroban-sdk encodes them; a vec holds 3, 20, 1 or 0
    elements for small, large, bound and neg.

BUNDLED CONTRACTS

    under contracts/ in this repository

    baseline   scalar_id   scalar_math   scalar_store   storage   flow
    struct_store   struct_mem   struct_id   struct_class   struct_vec
    vec_mem   vec_id   mapping   location   slots   auth   errors   events
    numeric   bytes_id   ttl   auth_tree

EXAMPLES

    antlion --build contracts/scalar_id
    antlion --build ../elsewhere/pairs/mypair
    antlion --build contracts/scalar_id contracts/flow
    antlion --compare scalar_id --report all
    antlion --compare scalar_id scalar_math --report size returns
    antlion --compare flow --report opcodes --dump
    antlion --compare flow --report cost --detail scaling opcodes --detail
    antlion --compare scalar_math --report returns --combine
    antlion --compare scalar_id --report all --json
    antlion --compare scalar_id --report all --bare

NOTES

    --compare reads out/<name>/{sdk,solang}.wasm, so run --build first. With
    --release it reads out/<name>/solang_release.wasm for the Solidity side.
    --detail, --dump and --combine change only the report right before them:
    cost --detail, opcodes --detail, opcodes --dump or returns --combine. To
    change more than one report, give each its own flag. After any other report,
    or after all, they are an error.
    --json, --bare, --release and --jobs <n> come after the report names, in
    any order.
    The results are the same for every --jobs value.
    --bare changes only the text reports; the JSON is the same with or without it.
    With --json, --detail changes nothing: the opcodes JSON always lists every
    opcode. --dump has no JSON form, so opcodes is left out and named under
    `no_json`.
    returns prints both values in full when they differ, and both errors in full
    when both sides fail with different errors.
    Exit status: 0 on success, 1 when something failed, 2 for a wrong command.
    A difference between the two builds is a result, not a failure, and exits 0.
