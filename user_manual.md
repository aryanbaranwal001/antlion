# antlion user manual

This manual covers every command, option and report. For installing antlion and setting up
a contract pair, see the [README](README.md).

1. [Commands](#commands)
   - [Build](#build)
   - [Compare](#compare)
   - [Interactive](#interactive)
   - [Help and version](#help-and-version)
2. [Reading the output](#reading-the-output)
   - [JSON output](#json-output)
3. [Reports](#reports)
   - [size](#size)
   - [sections](#sections)
   - [imports](#imports)
   - [interface](#interface)
   - [meta](#meta)
   - [returns](#returns)
   - [cost](#cost)
   - [scaling](#scaling)
   - [ledger](#ledger)
   - [access](#access)
   - [trace](#trace)
   - [ttl](#ttl)
   - [sequence](#sequence)
   - [events](#events)
   - [auth](#auth)
   - [opcodes](#opcodes)
   - [functions](#functions)
   - [layout](#layout)

## Commands

### Build

```
antlion --build <path to pair>...
```

Builds both sides of a pair: the Rust side with `stellar contract build` and the Solidity
side with `solang compile --target soroban`. It builds the Solidity side a second time with
`--release`, which leaves out the prints and the runtime error logs.

Give one or more pairs. Each pair is built on its own, and a pair is written to `out/`
only when all three of its builds succeed. If one pair fails, the others still build, and
antlion exits with 1 at the end.

The path is relative to the directory you run the command from, unless it is absolute. A
bare `flow` means `./flow`; antlion does not look anywhere else for it.

The output goes to `out/<name>/sdk.wasm`, `out/<name>/solang.wasm` and
`out/<name>/solang_release.wasm`, where `<name>` is the last part of the path. `out/` is created in the directory you run the command from.

```
antlion --build contracts/scalar_id      ->  out/scalar_id/
antlion --build ../elsewhere/mypair      ->  out/mypair/
antlion --build /abs/path/to/mypair      ->  out/mypair/
```

### Compare

```
antlion --compare <name>... --report <report>... [--json] [--bare] [--release] [--jobs <n>]
```

Compares the two builds of a pair. It takes the pair's **name**, not its path, and reads
`out/<name>/`, so build the pair first.

`--report` is required. Give one or more report names, or `all` for every report. You can
also give several pairs at once. Pairs and reports run in the order you write them. If a
pair cannot be compared, for example because it has no build, the others still run, and
antlion exits with 1 at the end.

```
antlion --compare scalar_id --report all
antlion --compare scalar_id scalar_math --report size returns
antlion --compare flow --report opcodes --dump
antlion --compare flow --report cost --detail scaling opcodes --detail
antlion --compare scalar_id --report all --json
antlion --compare scalar_id --report all --bare
antlion --compare flow --report size cost --release
```

`--detail`, `--dump` and `--combine` change only the report right before them:
`cost --detail`, `opcodes --detail`, `opcodes --dump` or `returns --combine`. To change more
than one report, give each one its own flag. After any other report, or after `all`, they
are an error. To run every report with the details of one, name it after `all`:
`--report all cost --detail`. See [opcodes](#opcodes), [cost](#cost) and
[returns](#returns).

`--json`, `--bare`, `--release` and `--jobs <n>` come after the report names, in any order.
`--json` prints the same results as JSON; see [JSON output](#json-output). `--bare` leaves
out the fixed notes, which are the same in every run: the units, and what a mark means.
It also leaves out the lines that explain how a report ran, such as the first line of
`scaling` and `sequence`. A note that comes from the run or from the builds stays: the
counts of `returns` and `sequence`, the warning of `sequence` after a step that failed on
one side, the verdict of `meta`, and the notes of `layout`. The headings, the tables, the
verdicts and the `[warn]`, `[err]` and `[skip]` lines also stay. The JSON is the same with
or without it.

`--release` compares the Rust build with `out/<name>/solang_release.wasm`, the Solidity
build made with `solang --release`, in place of `solang.wasm`. Each pair title then ends
with `(solang --release)`, and the JSON has `"solang_build": "release"` in place of
`"default"`. The release build has no runtime error logs, so `events` shows fewer `log`
diagnostics for a failure on the Solidity side. A pair built before this option has no
release build: build it again.

`--jobs <n>` sets how many threads the reports that call contracts use: `returns`, `cost`,
`scaling`, `ledger`, `access`, `trace`, `ttl`, `sequence`, `events` and `auth`. The default is 4, or fewer on a machine with fewer
cores. More threads are faster and use more memory, and `--jobs 1` uses the least memory.
The results are the same for every value. If the system cannot start the threads, antlion
prints a warning and runs every call on one thread.

### Interactive

```
antlion --interactive
```

Opens a terminal UI where you type a command, see the words that can come next, run it,
and read its output. Start it from the project root, where `out/` and
`contracts/` are. It needs a terminal: in a pipe or a script it exits with 2, so use
`--build` and `--compare` there.

The UI runs antlion itself for each command, with the arguments you typed, so anything you
do in the UI you can also do in a shell or a script. `y` copies the command.

```
┌ Command ──────────────────────────────┐┌ Suggestions (4) ────────┐
│antlion --compare flow --report co     ││ cost                    │
└ unknown report `co` ... ──────────────┘│ opcodes                 │
┌ Output: antlion --compare flow ... ───┐│ sections                │
│ ...                                   │└─────────────────────────┘
│                                       │┌ report cost ────────────┐
│                                       ││metered cost of calling  │
│                                       ││each function, ...       │
└───────────────────────────────────────┘└─────────────────────────┘
 done  0.9 s  150 lines  tab 1 of 1
 Enter add  ^R run  Tab panel  ↑↓ move  ^S save  ^P palette  F1 help  ^C quit
```

**The command line.** It starts with `antlion`, which you cannot change, and you type the
rest. When the CLI would refuse what you typed, the lower border shows the reason in red,
and `Ctrl+R` does not run it.

**The suggestions.** The pane on the right lists every word that can come at the cursor,
in the order the CLI takes them: a command first, then the pairs after `--compare` (or the
pair folders after `--build`), then `--report`, then the reports, then `--json`, `--bare` and `--jobs`.
A word you already typed is not suggested again. `--detail`, `--dump` and `--combine` show
only right after the report they change: `--detail` and `--dump` after `opcodes`,
`--detail` after `cost`, and `--combine` after `returns`. After `all`, only `returns`,
`cost` and `opcodes` are suggested, so that you can give them a flag. The word you are
typing filters the list with fuzzy search: the letters must come in order, with gaps
allowed, so `stc` finds `struct_class`. The best match comes first. `Enter` puts in the
suggestion under the cursor and a space after it, so the next words show at once.

**The details.** The pane under the suggestions shows the help for the suggestion under the
cursor: what a command or a flag does, what a report measures and which inputs it calls
each function with, or the build state of a pair and the signature of each function in
both builds. With no suggestion, it shows the help for the last flag you typed.

**The output.** Each run has its own tab.

**No modes.** The letters you type always go into the command line. `Tab` moves the focus
between the suggestions, the output and the details, and the moving keys act on the panel
that has the focus.

**The keys.** Press `F1` for every key. The most used:

| Key | Action |
|---|---|
| `Enter` | Put in the suggestion under the cursor |
| `Ctrl+R` | Run the command |
| `Tab`, `Shift+Tab` | Next panel, panel before |
| `Up`, `Down`, `PgUp`, `PgDn` | Move in the panel that has the focus |
| `Ctrl+Home`, `Ctrl+End` | Start, end of the panel; in the output, `Ctrl+End` follows new output |
| `Shift+Left`, `Shift+Right` | Scroll the output to the side |
| `Ctrl+W`, `Ctrl+U` | Delete the word before the cursor, or all text before it |
| `Ctrl+Backspace` | Delete back to the start of the word, stopping at `-` and `/`, as in a shell |
| `Ctrl+Left`, `Ctrl+Right` | Move to the start of the word, or to its end, stopping at `-` and `/` |
| `Alt+Up`, `Alt+Down` | Older run, newer run from the history |
| `Ctrl+PgUp`, `Ctrl+PgDn` | Tab before, next tab |
| `Ctrl+S` | Save the output of the tab to a file |
| `Ctrl+Y` | Copy the command |
| `Ctrl+P` | Command palette |
| `F1` | Help |
| `Ctrl+C` | Cancel the run; with no run, quit |
| `Ctrl+Q` | Quit at once, and stop the run |
| `Esc` | Close a box or a prompt |

**The history.** `Alt+Up` puts your last run into the command line, and each more `Alt+Up`
an older one. `Alt+Down` goes back to newer runs, and past the newest it puts back the text
you had typed. Once you edit the line, the next `Alt+Up` starts again from the newest run.
To search all of them, the palette entry "history of runs" lists your last runs. Type part
of one and press `Enter`, and it goes into the command line, ready to change or to run.

**The palette.** `Ctrl+P` opens a box with every action. Type part of a name and press
`Enter`. One action is only in the palette: the doctor, which checks that `solang` and
`stellar` are on `PATH`, that `out/` is there, and which pairs are stale or not built, with
a fix for each problem.

**Files.** The UI keeps one file, `~/.local/state/antlion/history.jsonl`: the last 200
antlion runs, with the time, the arguments, the exit code and the duration of each.
`$XDG_STATE_HOME` moves it, and `ANTLION_HISTORY_DIR` puts it in a folder you choose.

The UI is a cargo feature, `interactive`, on by default. `cargo build --no-default-features`
leaves it out, and then `--interactive` exits with 1.

### Help and version

```
antlion --help
antlion --version
```

`--help` prints a short reference of every command, option and report. `--version` prints
the version you have.

antlion exits with 0 on success, 1 when something failed, such as a missing build or a
failed compile, and 2 for a wrong command. An error is one line on stderr that starts
with `[err]`. A difference between the two builds is a result, not a failure, so it exits
with 0.

## Reading the output

Every report shows the Rust build as `sdk` and the Solidity build as `solang`, side by
side. Where there is a `diff` column, it is always `sdk` minus `solang`: a positive number
means the Rust build has more, a negative number means the Solidity build has more.

```
sdk     solang  diff
2845    3734    -889
```

Here the Solidity build is 889 bytes larger.

A dash, `—`, in a column means that side has nothing to show there, for example a function
that exists on one side only.

### JSON output

With `--json`, `--compare` prints one JSON document and nothing else, for scripts such as
CI. The numbers are the same as in the text reports.

```json
{
  "schema_version": 13,
  "antlion": "v0.1.1",
  "solang_build": "default",
  "pairs": [
    {
      "name": "scalar_id",
      "size": { "sdk": 2845, "solang": 3734, "diff": -889 }
    }
  ],
  "no_json": [],
  "failed": []
}
```

- `schema_version` goes up when the shape of the document changes.
- `solang_build` is `release` with `--release`, else `default`.
- `pairs` has one object per pair, in the order given. Each object has the pair's `name`
  and one key per report requested, in the order requested.
- Each value has an `sdk` and a `solang` side. A `diff` is given only where the text report
  shows one, and is `sdk` minus `solang`, as a plain number.
- A cell the text shows as `—` is `null`.
- Numbers are raw: memory pages are a page count, not `16 (1 MiB)`.
- Returned values and errors are strings, in full. The text cuts them to fit a column.
- `returns` and `sequence` count the calls that disagreed in `disagreed`, and the calls
  that failed on both sides with different errors in `errors_differ`.
- `returns`, `cost`, `scaling`, `ledger`, `access`, `trace`, `ttl`, `sequence`, `events` and `auth` have `no_spec`, true when
  the contract has no spec and nothing was called, and `skipped`, the functions whose
  argument types antlion cannot build. `scaling` also has `unsized`, the functions with no
  argument that can carry a size.
- `cost` always has `types`, what each cost type charged, with or without `--detail`.
  Each side also has `failed`, the error code of a call that failed, and each function has
  `fails`, the calls past `small` that failed on one side or both.
- `no_json` names any report asked for that has no JSON form. Only `opcodes` with `--dump`
  has none; it is left out of every pair.
- `failed` lists each pair that could not be compared, with its `name` and the `error`.
  Such a pair is not in `pairs`, and the exit status is 1.
- `spec_check` is in each pair when a report that calls the contracts runs. It lists each
  function the two specs disagree on, with its `function` and the signature on each side,
  `null` where that side does not declare it. It is empty when the specs agree.

With `--json`, `--detail` changes nothing: the `opcodes` JSON always lists every opcode,
and the `cost` JSON always has every cost type.

## Reports

The reports that call the contracts build every argument from the sdk spec. So before them,
antlion compares the two specs function by function, and prints one `[warn]` line for each
function where they disagree:

```
[warn] bytes32_id: the specs differ, bytes32_id(bytes32) -> bytes32 against bytes32_id(bytes) -> bytes; both sides are called with the sdk types
```

A function that only the sdk spec declares is still called on both sides. A function that
only the solang spec declares is never called, and its line says so. `__constructor` is left
out, because the host lets no caller invoke it.

| Report | Answers |
|---|---|
| [`size`](#size) | How big is each module? |
| [`sections`](#sections) | Which part of the module holds the bytes? |
| [`imports`](#imports) | Which host functions does each side use? |
| [`interface`](#interface) | Do both sides declare the same functions? |
| [`meta`](#meta) | What protocol does each side need, and what types, errors and events does it declare? |
| [`returns`](#returns) | Do both sides give the same answers? |
| [`cost`](#cost) | What does one call cost to run, and how much of it is the function itself? |
| [`scaling`](#scaling) | How does the cost grow with the size of the input or the stored data? |
| [`ledger`](#ledger) | Do both sides store the same data under the same keys? |
| [`access`](#access) | Which ledger entries does each call touch, and how many storage calls does it make? |
| [`trace`](#trace) | Which host functions does each call use, in which order, and with which arguments? |
| [`ttl`](#ttl) | How long does each entry live, what rent does each side pay, and what happens when an entry expires? |
| [`sequence`](#sequence) | Do both sides agree when each call builds on the calls before it? |
| [`events`](#events) | Do both sides emit the same events, and what does a failure say? |
| [`auth`](#auth) | Does each side ask the signer to authorize the same calls? |
| [`opcodes`](#opcodes) | What kind of code does each side produce? |
| [`functions`](#functions) | Which functions account for the size and complexity? |
| [`layout`](#layout) | What memory, tables and globals does each side declare? |

### size

The total size of each module in bytes.

### sections

Bytes per WebAssembly section, with each custom section named. Use it when `size` shows a
gap and you want to know whether it is code, data or metadata.

The network stores the whole module, custom sections included, as one ledger entry, and
charges rent for it. So each section also has its share of that rent, in stroops, on each
side (`sdk rent` and `solang rent`). antlion deploys the module, reads the size for rent of
its code entry (its XDR plus the memory the host charges for the parsed module), and
computes the rent for 2073600 ledgers, the fewest that a new persistent entry lives on
mainnet (about 120 days), at the same mainnet fee settings as `access`. A section's share
is that rent times its part of the module's bytes. The last line gives the rent of the
whole module. The memory part depends on the code, not only on its size, so the rent of
one byte is not the same on the two sides.

### imports

The Soroban host functions each side imports, as one sorted list with a mark for each side.

A function imported by one side only is a quick sign that the two builds do something
differently, before you read any code.

### interface

Every exported function with its argument and return types, read from the module's
`contractspecv0` sections. A module can have more than one; they are joined in file order,
as `meta` reads them.

These are the Soroban types callers see. Inside the WebAssembly every argument and return
value is an `i64`, so a difference here is in what each side tells callers, not in the
code.

Then the spec is checked against the module's export section, on each side. A `[warn]`
line names each spec function that the module does not export, because a call to it
fails, and each exported function that the spec does not declare, because no client
knows about that code. When the two agree, there is no line.

### meta

Decodes the three custom sections that describe a contract. If a section appears more than
once, its parts are read in order, as one.

- **`contractenvmetav0`**: the host protocol version the build was made for, and its pre
  release number. The network does not run a contract made for a newer protocol than its
  own.
- **`contractmetav0`**: key and value text, such as the compiler and SDK versions. A key
  that only one side has shows `—` on the other.
- **`contractspecv0`**: how many entries of each kind the spec declares: function, struct,
  union, enum, error enum and event. Every kind but functions is then listed by name, with
  its cases for a union, an enum or an error enum. Functions are compared by
  [interface](#interface).

The last line says whether both sides declare the same types, errors and events, in any
order.

### returns

Calls every function on both builds and compares the answers. Each call deploys the module
into a fresh host, so every call starts with empty storage.

Arguments are generated from each function's declared types. Every function is called once
with each of four value classes:

| Class | Values |
|---|---|
| `small` | small enough to fit inside the 56 bit `Val` payload; an address is the contract's own |
| `large` | too big for the payload, so the host passes them as object handles; an address is a second account, not the caller |
| `bound` | the largest value that fits in the payload, and each type's limits: `u32::MAX`, `i32::MIN`, `u128::MAX`, `i128::MIN` and the 256 bit limits |
| `neg` | negatives, zeros and empty values; for `i64`, `i64::MIN` |

With `--combine` right after `returns` (`--report returns --combine`), a function with two
or more arguments is also called with a class of its own for each argument. Many bugs need
two different edge values together, such as `a = i32::MIN` with `b = -1` for a division,
and no single class gives that pair. A function with two or three arguments gets every
combination that the four rows above do not cover: 12 rows for two arguments, 60 for
three. A function with more gets a pairwise set: each two classes appear together, for
each two arguments, in at least one row. A combined row is named by one letter for each
argument, in order: `s` for `small`, `l` for `large`, `b` for `bound` and `n` for `neg`. So
`bn` is a `bound` first argument and a `neg` second one. The JSON has the same rows, with
the same names in `input`.

A function that takes a struct is also called with four malformed versions of it, every
other argument at `small`:

| Shape | Sends |
|---|---|
| `extra` | the struct plus a field it does not declare |
| `short` | the struct without its last field |
| `wrong` | the first field as the wrong type |
| `asvec` | the right values as a vec instead of a map |

A function with any other argument also gets a `badarg` row: its first such argument sent
as the wrong type, `i32(-1)`, or `u32::MAX` where an `i32` is declared.

All of these rows run without authorization, so a function that calls `require_auth`
fails on them. A function that takes an address also gets an `authed` row: `small`
arguments, with every authorization the call asks for granted.

Each row ends with a verdict:

| Verdict | Means |
|---|---|
| `same` | both sides returned the same value |
| `DIFFER` | both sides returned, with different values; both are printed in full underneath |
| `sdk failed` | only the Rust build failed |
| `solang failed` | only the Solidity build failed |
| `both failed` | both builds failed, with the same error |
| `errors differ` | both builds failed, each with a different error; both are printed in full underneath |
| `sdk type mismatch` | the Rust build answered a value that its own spec does not declare as the return type; both are printed in full |
| `solang type mismatch` | the same for the Solidity build |
| `type mismatch` | both builds answered a value that their own spec does not declare |

Each answer is checked against the return type that its own side's spec declares, because a
client that trusts the spec decodes the answer as that type. A wrong type is a bug even
when both sides return the same value, so a type mismatch verdict comes before the others.
A struct must be a map of exactly its fields, each of its own type. An enum, a union or an
error type is not checked.

For the malformed and `badarg` rows, a failure on both sides is the expected result, and
`sdk failed` means the Solidity build accepted what the Rust build rejected. The error is
compared by its code, such as `Error(Contract, #1)`, which is what a caller of the
contract sees. `errors differ` means a caller sees a different reason for the failure on
each side: one side may report its own contract error where the other only traps, or one
side may have accepted the input and failed later for another reason.

The last lines count the calls that ran on both sides, how many of them disagreed, how
many failed on both sides with different errors, and how many answered a type that their
spec does not declare.

### cost

The CPU instructions and memory bytes charged for one call of each function, on a fresh
host, with `small` arguments.

The module is put in the host's module cache before the call. The network keeps every live
contract parsed (CAP-0065, protocol 23), so a real call pays to set up the module but not
to parse it, and this report measures the same.

Two costs belong to the module, not to one function, and come first:

- **module parse** is what parsing the module costs. The network charges it once, at
  upload, so no call pays it.
- **module instantiate** is what every call pays before its function runs: making the
  cached module ready, with its linear memory. antlion measures it as a call to a function
  the module does not export. The host makes the module ready, then fails to find the
  function.

For each function, `cpu insns` is the whole call. `instantiate` is the module's instantiate
cost, and `run` is the rest: what the function itself used. Most of a small call is
instantiate, so `run` shows the difference that the code makes.

With `--detail` right after `cost` (`--report cost --detail`), each block also lists what each cost type (`ContractCostType`, the host's
names for what it charges) charged on each side, such as `WasmInsnExec` for the contract's
own instructions and `MemAlloc` for memory. A type's memory is what it charged. `mem bytes` is
how much the peak memory in use rose during the call. The host gives a contract's wasm
memory back when that contract's call ends, but the peak stays. Each row also has a
`cpu diff` and a `mem diff`, sdk minus solang. The rows are sorted by the size of the cpu
diff, largest first, so the types that make the gap are at the top; types with the same
diff keep the host's order. The last row, `total`, adds up every type.
Its cpu is always the call's `cpu insns`. Its memory is the same as `mem bytes`, unless
memory is given back in the middle of the call and more is charged after it, for example
after a call into another contract returns. No pair in `contracts/` does that.

Then `network cpu` and `network mem` are the same call run as the network runs it: the
run that `access` makes, in enforcing mode with a footprint. It does more work than the
call alone, such as reading the footprint entries from XDR and writing the changes back.
That work is mostly the same on both sides, so the two gaps (sdk minus solang) are about
the same. When they differ by more than 1% of the network cpu, and every call answered,
a `[warn]` line at the end names the function with both gaps. Then `cost` is not a good
model of that call, and the network numbers are the real ones.

Last, `warm cpu` and `warm mem` are the call on warm storage. On a fresh deploy the storage
is empty, but a real call mostly reads data that is already there, and one build can write
entries in its constructor while the other does not. So each side gets one deploy, every
function is called once in order, as round 1 of `sequence` does, and then each function is
measured in order on that same host. A warm call that fails shows `[err] ... warm call
failed`, and its rows are its cost to fail.

A call that fails is measured too: the host charges for the work done up to the failure.
Its block starts with `[err] ... call failed`, its error code, and the table below is its
cost to fail. At the end, a **cost to fail** table lists every call that failed on one
side or both, at `small` and at `large`, `bound` and `neg`. For each it gives the `run` cost
of each side and whether that side failed (`failed`), answered (`ok`) or could not be
measured (`err`).

Every call runs a second time, on a fresh host where the contract has another address and
the ledger has a later sequence number and a later timestamp. None of these may change
what the call costs. The host meters the same way every time, so running the same call
again could only find a bug in antlion; a cost that changes here is a real finding about the
compiled code. A `[warn]` line at the end names any call whose cost changed.

### scaling

How the cost of each function grows with its size. Size `n` means that every integer
argument is `n` and every list has `n` elements. Every other argument is `small`.

Each function gets one deploy on each side, with every authorization granted. It is called
at every size from 0 to 64, in order, on that deploy. So each call also sees what the calls
before it wrote: at size `n`, a function that writes one key per call finds `n` keys
already there. This is how the report measures the cost of a growing mapping. Each call gets
a full budget, and its cost is the call alone. The table shows this run at sizes 0, 1, 2,
4, 8, 16, 32 and 64.

That run mixes two causes: the argument grows, and so does the stored data. They have
different fixes, so the function is also run a second way, with a fresh deploy for each
size. There only the argument grows. Below the table, two lines give the growth on each
side, one for each run:

```
growth with the stored data:  sdk n^0.9, +4510 cpu per n; solang n^1.0, +166 cpu per n
growth of the argument alone: sdk flat; solang flat
```

Each growth is fitted to all 8 sizes:

- `flat`: the CPU at size 64 is within 1% of the run at size 0. The run is the call less
  the module's instantiation, which every call pays, so a small growth is not hidden in it.
- `n^k`: `k` is the best fit of the growth over the cost at size 0, on a log scale.
  `n^1.0` is linear, and `n^2.0` is quadratic. After it comes the slope: the CPU that each
  step of `n` adds, from a least squares line through every size.
- `irregular`: the cost at some size is not above the cost at size 0.
- `n/a`: a call failed, or the deploy did.

When every argument that carries the size is an integer, a third line says so. For many
functions such an integer is a key or a value, not a length, so its growth may mean
nothing.

A function with no integer or list argument is skipped.

### ledger

Calls every function once on a fresh deploy, with `small` arguments and every authorization
granted, then lists everything each side has stored: storage class, key and value.
Instance storage is shown as one row per key.

Entries written when the contract was deployed, before the call, are included. So a side
that sets up storage in its constructor shows entries even for a function that only reads.

Each function ends with one of:

| Line | Means |
|---|---|
| `layout: same` | both sides stored exactly the same entries |
| `layout: same values, other keys` | the same values in the same classes, under other keys: the layout differs, which is expected |
| `layout: differs` | a value differs, or its class does, which can be a bug |
| `layout: not compared, a call failed` | one side's call failed, so there is nothing to compare |

Numbers carry their type, such as `1u32` or `0i64`, so values of different types never look
the same.

### access

Calls every function once on a fresh deploy, with `small` arguments, the way the network
runs a transaction. First the call runs in recording mode, as a simulation does, which finds
its footprint (the ledger entries it may read and write) and its authorizations. Then it
runs again in enforcing mode with that footprint, and antlion records every storage host
call it makes. An address argument is the transaction's source account, so its
authorization needs no signature.

The first table has one row per side:

| Column | Means |
|---|---|
| `read` | ledger entries the call only reads, including the contract code and instance |
| `write` | ledger entries the call writes |
| `bytes` | the bytes it writes, which the network charges for |
| `cpu` | the CPU instructions of the enforced run, as the network meters it |
| `fee` | the resource fee of the call, in stroops (the smallest unit of XLM) |
| `result` | what the call returned, or its error |

The enforced run gets the module from a module cache, as the network keeps every live
contract parsed, so `cpu` does not include the parse.

The `fee` is what the network charges for all of the call's resources together: CPU, the
entries and bytes read and written, the contract events, the size of the transaction and
its history, and the rent of each entry the call created, grew or extended. A side can
use less CPU and more write bytes, so only the fee says which side a user pays less on.
Memory is not in the fee. antlion computes it with the host's own fee functions, at the
mainnet fee settings read at ledger 65737960 with `stellar network settings`. The
transaction size is that of a real transaction envelope with the call, its
authorizations, its footprint and one signature. Some limits apply:

- The rent is for the TTLs of the test ledger, so it is far below the rent of a new entry
  on mainnet, which must live at least 2073600 ledgers.
- The inclusion fee, which every transaction also pays, is not in it.

The JSON splits the fee into `resources`, `events` (the part the network refunds when it
is not used) and `rent`.

Then come the entries the call wrote, with each entry's size before and after, in bytes.
An entry with the same name on both sides, such as the instance entry, is one row of the
`entry written` table, with a column for each side. The two builds store other data under
other keys, so each other entry is a line of its own, such as
`sdk     wrote  persistent PERS: 0 -> 76 bytes`. Instance storage is one entry, the contract
instance, so a write to any instance key rewrites all of it.

Last, the `storage call` table counts each storage host call, such as `get_contract_data`,
with its storage class (`instance`, `persistent` or `temporary`) and how many times each side
made it. A call with no class, such as a TTL extension, shows `—` as its class. The
counts do not show the order of the calls; `trace` does.

After the table, a `read again` line names each entry that a side read again with no write
to it between, and how many extra reads it made. A build could skip these reads. A `has`
after a `has`, or any read after a `get`, is a repeat, because the `get` already gave the
value. A `get` after a `has` is not, because a `get` of an entry that is not there fails:

```
solang  read again  instance False: 2 times
```

A function with an integer or list argument is also run as the stored data grows. It gets
one deploy on each side and is called at every size `n` from 0 to 64 in order, as in
`scaling`, so each call sees what the calls before it wrote. At `n` = 1, 4, 16 and 64, the
call is first run as the network runs it. The table gives the bytes it wrote (`bytes`) and
the size of the largest entry it left (`largest`), on each side:

```
n         sdk bytes    sdk largest   solang bytes solang largest
1               188            188            180            180
64             2708           2708           1188           1188

largest entry per n: sdk +40 bytes, solang +16 bytes; sdk reaches the 65536 byte limit near n = 1635; solang reaches the 65536 byte limit near n = 4086
```

The last line gives how many bytes the largest entry grows by for each step of `n`, from
16 to 64. If it grows, the line also gives the `n` at which it reaches 65536 bytes, the
largest contract data entry that mainnet accepts. Past that size, every write to the entry
fails. A function that writes nothing at any size on either side, such as a getter, has no
table.

### trace

Every host call that each call makes, in order, with its arguments, what it returned and
what it cost. The run is the one `access` makes: once in recording mode, then again in
enforcing mode with a trace of every host call.

For each function there are three parts:

1. A table of each host function, how many times each side called it, and the CPU
   instructions those calls charged on each side. The `total` row counts every call, and
   its CPU is that of the host calls the contract made itself, so a nested call is not
   counted twice. Below it is what the call returned.
2. The two traces in order, lined up by host function name so that the longest run of
   names that both share stays together. Each line has a mark, the side, the CPU of the
   call on each side, and the call as `name(arguments) -> return value`:

   | Mark | Means |
   |---|---|
   | `=` | the same host function with the same arguments and return value on both sides |
   | `~` | the same host function with other arguments or another return value; both lines are shown |
   | `-` | a call only the sdk side makes |
   | `+` | a call only the solang side makes |

3. A last line, `trace: same`, or `trace: differs` with how many lines of each kind.

The trace uses `small` inputs. Then each function is traced again at each input of the
cost to fail table of `cost` (`large`, `bound` and `neg`), and an input where a side fails
is shown below the `small` trace, under `input neg, where a side fails` and so on. It shows
where each side stops, and what it does before it stops. In the JSON, these are in `fails`,
each with its `input`.

The CPU of a host call runs from the call to its return, so it includes the host calls
nested in it. An object, which the host passes as a handle such as `Vec(obj#3)`, is read
from the host and shown as its value, such as `Vec([1u32, 2u32])`, so two equal objects
look the same. The read is not the contract's work, so what it charges to the budget is
taken off every CPU number. A value is cut to 40 characters; the JSON has it in full, and
gives each call's `returned`, `cpu` and `depth` (how many host calls it is nested in).

### ttl

How long each ledger entry lives, the rent each side pays, and what each side does once its
entries expire. The rent is given in ledger bytes, as the host meters it: one byte kept live
for one ledger. The rent fee is in proportion to it.

The report has three parts:

1. **Deploy.** The rent of uploading the code, creating the instance and running the
   constructor, and the part of it that the constructor's own writes add.
2. **Each call.** Every function runs once on a fresh deploy at ledger 0, with `small`
   arguments and every authorization granted. For each side, a table lists every entry the
   call created or whose lifetime it changed: `live until` is the last ledger it was live in
   before the call, or `new`, and `now` is the same after the call. At ledger 0 that is also
   the entry's TTL. A line per side then gives the rent the call pays and its answer.
3. **Lifetime.** Each side is deployed once, and every function is called in spec order.
   Then both ledgers move to one past the first entry, on either side, that expires, and every
   function is called again. This happens three times, and an entry that has expired once is
   not waited for again. Each round lists the ledger, the entries that have expired on each
   side, and each function's answer on both sides.

The host used here behaves as a simulation does since protocol 23: an expired temporary
entry is gone, and an expired persistent entry, or the instance and code, is restored when a
call touches it.

### sequence

Every other report that calls a contract starts each call on a fresh deploy, so no call
sees what an earlier call wrote. This one deploys each side once and calls every function
on that deploy, in the order of the spec, with `small` arguments and every authorization
granted. Then it does the full round a second time, so the second round reads what the
first one wrote. For example, `get(1)` answers `0` in the first round and `1` in the
second, after `put(1, 1)`.

Each call gets a full budget, as it would in its own transaction.

The two sides store their data in different layouts, which the `ledger` report shows, so
their storage is never equal and is not compared. At each step two things must agree: the
value returned, and whether the call changed the storage. The `changed` column says which
sides did: `both`, `none`, `sdk` or `solang`.

| Verdict | Means |
|---|---|
| `same` | both sides returned the same value, and both or neither changed the storage |
| `DIFFER` | both sides returned, with different values |
| `changes differ` | the same value, but only one side changed the storage |
| `sdk failed` | only the Rust build failed |
| `solang failed` | only the Solidity build failed |
| `both failed` | both builds failed, with the same error |
| `errors differ` | both builds failed, each with a different error; both are printed in full underneath |
| `state differs` | the same value, but a getter answers differently on the two sides after the step |

On a step that is not `same`, both answers are printed in full, with the storage each side
holds after the step.

A wrong write shows only when something reads it, and the next read can be many steps
later, or not in the sequence at all. So after each step, every getter is called, and its
answers on the two sides must agree. Together the getters give a view of the state that
does not depend on the layout. A getter is a function whose every step, in a first run of
the sequence, answered on both sides and changed nothing. Each getter call runs on a fresh
host that holds a copy of the ledger, so it cannot change the sequence. A getter that
answers differently after a step is printed under it, with both answers, as
`getter get: sdk 1u32, solang 0u32`. If a getter call wrote to the copy, its answer ends
with `(wrote)`. The last lines name the getters and count the steps that left a different
state.

A failed call writes nothing. So after a step that failed on one side only, the two sides
hold different data, and later steps can disagree for that reason alone. When this
happens, the last lines say so.

In `--json`, each step has its `step` and `round` numbers, the `function`, the `verdict`,
and for each side the answer (`ok` or `err`), `changed`, the `storage` after the step, and
`views`, what each getter answered after it. Each step also lists `views_differ`, and the
top level has `getters` and `state_differs`.
As in `returns`, `errors_differ` counts the steps that failed on both sides with different
errors.

### events

Calls every function once on a fresh deploy, with `small` arguments and every authorization
granted, as `ledger` does, and lists the events of the call on each side.

The table puts each sdk row above the solang row it is compared with. It starts with the
`result` of the call on each side: the value, or the error code. Then come the `contract`
events, paired in the order they were emitted: the first sdk event with the first solang
event, and so on. When one side emitted more, the other side shows `(none)`.

The `log` and `error` events are not compared, so they come after the table, under
`diagnostics`: all of the sdk side, then all of the solang side, each in the order they came.

| Kind | Means |
|---|---|
| `contract` | an event the contract emitted, with its topics and its data |
| `log` | a diagnostic message, written by the contract or by the host |
| `error` | a diagnostic the host records for an error, with the error code as a topic |

Only `contract` events are compared. Each function ends with one of:

| Line | Means |
|---|---|
| `events: same` | both sides emitted the same events, with the same topics and data, in the same order |
| `events: differ` | the events differ in number, topics or data |
| `events: none emitted` | neither side emitted a `contract` event |
| `events: not compared, a deploy failed` | one side could not be deployed |

When a pair of `contract` events differs, a line above the verdict says which part does:

```
event 1: 1 topic against 0; data has 2 fields against 1
```

It can name the number of topics, each topic that differs (`topic 1: two against ...`),
the number of data fields, and each field that differs (`data field 2: ...`). A list or a
map gives its values as fields, and any other value is one field. When the fields are
the same but their shape is not, such as a map against a single value, the line says
`data has the same fields in another shape`. It also says when only one side emitted the
event in a failed call.

`log` and `error` come from the host's diagnostic mode, which is switched on after the
deploy, so only the call's own diagnostics are shown. They are where a failure says why it
failed. The host also records a `fn_call` and a `fn_return` for every call; they are the
same on both sides, so they are left out.

A `*` marks an event from a call that failed. The network keeps no `contract` event from a
failed call, only its diagnostics.

In `--json`, each function has `events`, the verdict, and for each side the `result` and
every event with its `kind`, `topics`, `data` and `failed_call`.

### auth

Calls every function with `small` arguments in recording auth mode, where the host grants
every authorization and records what it would have asked for. For each address that must
authorize the call, it shows the payload the host records on each side.

Each side is deployed twice into one host. The first deploy is the `caller`, the contract
that is called. An argument named `callee` gets the second deploy, so a function can call
the other contract. Every other `address` argument gets one account, `user`.

Each function runs twice:

| User | Means |
|---|---|
| `account` | `user` is a plain account, so it signs its own payload, with a nonce |
| `source account` | `user` is the source account of the transaction, which needs no signature and no nonce |

Each payload has four parts:

| Part | Means |
|---|---|
| credential | who authorizes: `address user`, or `source account` |
| nonce | the number that makes the signature good for one use only, or `none` |
| hash | the start of the sha256 of the payload a signer signs, or `none` for the source account |
| tree | the invocation tree: each call that must be authorized, then the calls under it in braces |

A tree such as `caller.call_auth(callee, user) { callee.need_auth(user) }` means that one
signature covers `call_auth` and the `need_auth` call it makes. The hash covers the network,
the nonce, the tree and an expiration ledger fixed at 1000, so two equal hashes mean a signer
signs the same bytes on both sides.

Each case ends with one of:

| Line | Means |
|---|---|
| `auth: same` | both sides answered the same and recorded the same payloads |
| `auth: differs: ...` | the answer, the payload count, the tree, the credential, the nonce or the hash differ |
| `auth: none asked` | neither side asked any address to authorize the call |
| `auth: not compared, a deploy failed` | one side could not be deployed |

A function that asks nothing in both cases takes one line: `call_self(address) -> u32 → auth: none asked`.
A contract that asks for its own address, such as a callee that asks for its caller, records
nothing: the host grants it because that contract made the call.

In `--json`, each function has `cases`, one for each user, each with `auth`, the verdict, and
for each side the `answer` and every payload with its `credential`, `nonce`, `tree` and `hash`.

### opcodes

A count of the instructions in every function, grouped by kind. Imported host functions
have no code of their own, so they are not counted.

| Option | Shows |
|---|---|
| none | the count for each kind |
| `--detail` | each kind broken down into its instructions, plus any used by one side only |
| `--dump` | the full code of every function in two columns, instead of the counts |

Each option comes right after `opcodes`: `--report opcodes --detail`. With `--json`, `--detail` changes nothing and `--dump`
leaves `opcodes` out; see [JSON output](#json-output).

In `--dump`, the two columns are independent: each side is listed top to bottom in its own
order, and the shorter one is padded. Nothing is lined up between them. Exported functions
come first, grouped by name, then internal functions. Instructions use their raw
WebAssembly names, such as `LocalGet` for `local.get`. A call is written `Call N`, and a
call to a host function also names it, for example `Call 3 ; put_contract_data`.

### functions

For each function: bytes, instructions, locals, how deeply its control flow nests, and how
many calls it makes.

Exported functions are matched by name. Internal functions have no names, and number N on
one side has nothing to do with number N on the other, so they are added up into one row,
with nesting depth kept as the largest.

Byte counts are only comparable within one contract. Adding a function to a contract can
change the existing rows, because the compiler moves shared code into helpers and merges
identical ones.

Each row counts only the function's own body. Most of an export's work can be in helper
functions, so a second table, `reaches`, gives for each export the functions it can reach
(`fns`, itself included) and their bytes. The reach follows every `call` and `ref.func`,
and from a function that makes a `call_indirect`, every function in the table. Its last
row, `unreachable`, is the code that no export and no start function can reach. That code
is waste: the network parses it at upload, and the contract pays rent for it.

When the code one side reaches for an export is at least 5 times smaller than on the
other side, a `[warn]` line names the export. This is a sign that the optimiser removed the
function's work, so the export no longer measures what it was written for (F9). It can
also be a real difference, such as a build that passes bytes to the host as one object
while the other copies them, so read the code before you trust either side. This check
cannot see a loop that one side runs and the other side reduces to one value (F12),
because both bodies can be of about the same size; `scaling` shows that case, as a cost
that grows much faster on one side. In `flow`, `nested` grows by `n^1.6` on the solang side
and by `n^1.0` on the sdk side.

### layout

The linear memory pages, tables and globals each module declares.
