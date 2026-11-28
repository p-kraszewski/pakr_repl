# pakr_repl

Tree-driven command parsing and interactive line editing for Rust REPLs.
Define a command tree once and use it to parse input, generate help, and
provide interactive completion and hints with [reedline](https://crates.io/crates/reedline).

## Features

- Nested commands, aliases, unambiguous shortcuts, optional end-of-line
  branches, and typed arguments.
- Text, Boolean, IPv4 addresses and lists, IPv4 CIDR, MAC addresses, options and lists,
  bounded integers, and file and directory selectors.
- Runtime suggestions or restrictions for argument values.
- In-memory command history, or persistent SQLite or text-file history.
- Non-interactive parsing without a terminal.
- Compatible with `i686-unknown-linux-musl` and `x86_64-unknown-linux-musl` to make static binaries for all your
  embedded needs.

## Installation

Add the crate to your `Cargo.toml`:

```toml
[dependencies]
pakr_repl = "1.0"
```

## Getting started

Define a tree and parse a command:

```rust
use pakr_repl::{ArgType, Command, ParsedElement, parse};

const ROOT: Command = Command::Root(&[
    Command::Cmd {
        command: "hostname",
        description: Some("Set the router hostname"),
        next: Some(&[Command::Arg {
            name: "NAME",
            description: Some("router hostname"),
            typ: ArgType::Text,
            default: None,
            next: None,
        }]),
    },
]);

fn main() -> pakr_repl::Result<()> {
    let command = parse(&ROOT, "host gateway", None)?;
    assert_eq!(
        command,
        vec![
            ParsedElement::Cmd("hostname".into()),
            ParsedElement::Text("gateway".into()),
        ]
    );
    print!("{}", ROOT.help(None)?);
    Ok(())
}
```

For interactive use, create a `Repl` with the same tree and call
`repl.read_command("router> ", None)` in a loop. Handle `Error::Interrupted`
and `Error::EndOfInput` as appropriate for your application. Passing `None`
as the history path to `Repl::new` keeps up to 1,000 entries in memory for
that instance. Tab opens the completion menu. At an empty command prompt, the
hint shows only `help` and its aliases, if defined.

Passing `Some(path)` enables persistent history. On non-32-bit targets it
uses SQLite; on 32-bit targets the library does not enable SQLite and uses
Reedline's text-file history instead. Text history retains up to 1,000 entries,
including when an existing file is opened, and is synchronized after each
successful editor read. The two formats are incompatible: use separate files
when switching target widths.

Opening history can return `Error::History`. On 32-bit targets a sync failure
also returns `Error::History` before the command or terminal signal is
processed.

Commands and aliases may be shortened to nonempty, case-sensitive prefixes
that identify one command at that tree level. Multiple matching aliases of the
same command count as one match. Exact names take precedence, followed by
shortcuts and then arguments; an ambiguous shortcut returns
`Error::AmbiguousCommand` instead of being treated as an argument.

## Runtime defaults and paths

`DefaultsEnvironment` entries are keyed by the `default` field of an
argument. For non-path arguments, an entry's boolean marks its values as
restricted (`true`) or advisory (`false`). Values supply suggestions, not
implicit arguments. Each entry stores unique values in a `BTreeSet<String>`,
ordered lexically. `Repl` provides `env_add`, `env_insert`, `env_remove`,
`env_clear`, `env_del`, and `env_get` to manage these entries. Passing an
environment to `Repl::read_command` replaces its stored environment; passing
`None` retains it.

For `ArgType::OneOf` and `ArgType::AnyOf`, completion offers declared choices when
there is no matching environment entry. When an entry exists, completion uses
its values instead, including when that entry is empty. `OneOf` returns
`ParsedElement::Option`; `AnyOf` accepts comma-separated choices and returns
`ParsedElement::OptionList`, preserving order and duplicates. Choices are
matched case-insensitively and returned using their declared spelling.
List completion operates on the current comma-separated member.

`ArgType::IpV4List` accepts comma-separated, distinct IPv4 addresses and
returns them in input order as `ParsedElement::IpV4List`. Duplicate addresses
are rejected, including when whitespace differs between entries.

`ArgType::Bool` produces `ParsedElement::Bool(bool)`. It accepts `yes`/`no`,
`true`/`false`, `on`/`off`, `enabled`/`disabled`, and `1`/`0`
(case-insensitive for letters). Completion offers the canonical `yes` and
`no`, subject to any restrictions, alongside configured suggestions.

For chainable edits, create and borrow an entry:

```rust
use pakr_repl::{Command, Repl};
use std::collections::BTreeSet;

fn main() -> pakr_repl::Result<()> {
    let mut repl = Repl::new(&Command::Root(&[]), None)?;
    repl.env_new_entry("modes", true)?
        .insert_slice(&["Auto", "Manual"])
        .insert_vec(vec!["Custom".to_owned()])
        .remove("Manual")
        .remove("Custom");
    assert_eq!(repl.env_get("modes"), Some((true, BTreeSet::from(["Auto".into()]))));
    Ok(())
}
```

`env_existing_entry(key)` opens an existing entry, including an empty one, or
returns an error if it is missing. `env_new_entry(key, flag)` creates an entry
or returns an error if it already exists. `env_entry(key, flag)` opens an
existing entry or creates it if missing; the flag is used only when creating.
The handle also supports `clear()`, which preserves the entry's flag.
`insert_slice` copies borrowed strings, while `insert_vec` consumes a vector
and moves its strings. Both retain existing values and ignore duplicates.
`env_get` returns a cloned snapshot for nonempty entries; both missing and
empty entries return `None`. An empty restricted entry still rejects values.

Path argument variants instead name their root environment key directly.
That entry must contain exactly one root directory. Its boolean selects an
absolute result (`true`) or a result relative to the canonical root (`false`).
The root is canonicalized to an absolute path before validation. Existing
targets are canonicalized, including symlink resolution, and must remain
inside that root. For new targets, the existing parent is canonicalized and
checked against the root before the unused final name is appended.
Existing and new file/directory selectors validate the selected object and
return `ParsedElement::Path`; new selectors do not create files or directories.
Existing selectors require the specified type; new selectors require an unused
name and an existing parent directory. `ArgType::ExistingFile(key, bool)` and
`ArgType::NewFile(key, bool)` enable subdirectory navigation when the boolean
is `true`; when `false`, only files directly in the root may be selected and
directories are not offered. This selector flag is separate from the
environment entry's absolute-result flag. Directory selectors always allow
subdirectory navigation. Path components accept only ASCII
letters, digits, `_`, `-`, and `.`, and cannot begin with a dot. Separators
are `/`; embedded `.` or `..` components are rejected. Absolute inputs must
resolve under the configured root. For an existing-directory selector, the
input `..` selects the configured root itself. Within a subdirectory, the
completion menu displays `..` to navigate up one level; selecting it replaces
the current path with its parent rather than inserting a `..` component.

Path validation happens when the command is parsed. It does not open or create
the selected object and does not guarantee that the filesystem remains
unchanged afterward; applications must perform their own safe filesystem
operations.

## Router demo

```sh
cargo run --example demo
```

Try `help`, `show`, `interface wan0 addr 192.0.2.1/24`,
`interface wan0 enabled yes`, or
`dns 192.0.2.53,198.51.100.53`; use `quit` or `exit` to leave. This is a
mock: it prints parsed commands and does not configure a router or create
selected files. File selectors use the current directory as their root.
The demo stores command history in `/tmp/repl_demo_hist.db` on non-32-bit
targets and `/tmp/repl_demo_hist.txt` on 32-bit targets.

## AI assistance

This project was created with AI assistance, including GitHub Copilot.

## License

Licensed under either the [MIT license](LICENSE-MIT) or the
[Apache License, Version 2.0](LICENSE-APACHE), at your option.
