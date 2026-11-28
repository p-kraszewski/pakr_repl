use reedline::Signal;
use std::{
    collections::{BTreeSet, HashMap},
    net::Ipv4Addr,
    ops::RangeInclusive,
};
use thiserror::Error;

/// Types accepted by an argument node.
#[derive(Debug, Clone)]
pub enum ArgType {
    /// Arbitrary text, including an empty quoted string.
    Text,
    /// Boolean value; `yes` and `no` are the canonical completions.
    /// Also accepts `true`/`false`, `on`/`off`, `enabled`/`disabled`, and
    /// `1`/`0`. Letter case is ignored.
    ///
    /// ```
    /// use pakr_repl::{ArgType, Command, ParsedElement, parse};
    /// let arg = Command::Arg {
    ///     name: "ENABLED", description: None, typ: ArgType::Bool,
    ///     default: None, next: None,
    /// };
    /// assert_eq!(parse(&arg, "ON", None)?, vec![ParsedElement::Bool(true)]);
    /// assert_eq!(parse(&arg, "no", None)?, vec![ParsedElement::Bool(false)]);
    /// # Ok::<(), pakr_repl::Error>(())
    /// ```
    Bool,
    /// An IPv4 address.
    IpV4,
    /// One or more distinct comma-separated IPv4 addresses. Whitespace around
    /// each value is ignored; quote the entire list if it contains spaces.
    /// Duplicate addresses are rejected.
    IpV4List,
    /// An IPv4 address and prefix length from 0 to 32, without masking host
    /// bits.
    IpV4Cidr,
    /// Six colon-separated hexadecimal octets.
    MAC,
    /// One choice, matched using Unicode lowercase conversion and returned
    /// with its declared spelling. If multiple options match, the first wins.
    OneOf(&'static [&'static str]),
    /// One or more comma-separated choices, matched like [`ArgType::OneOf`].
    /// Whitespace around each value is ignored; quote the entire list if it
    /// contains spaces.
    ///
    /// ```
    /// use pakr_repl::{ArgType, Command, ParsedElement, parse};
    /// let arg = Command::Arg {
    ///     name: "SERVICES", description: None,
    ///     typ: ArgType::AnyOf(&["dns", "ssh"]), default: None, next: None,
    /// };
    /// assert_eq!(
    ///     parse(&arg, "DNS,ssh,dns", None)?,
    ///     vec![ParsedElement::OptionList(vec!["dns", "ssh", "dns"])]
    /// );
    /// # Ok::<(), pakr_repl::Error>(())
    /// ```
    AnyOf(&'static [&'static str]),
    /// An integer within the inclusive range.
    Int(RangeInclusive<i32>),
    /// An existing file under the root stored at the given environment key.
    /// The boolean enables subdirectory navigation; `false` restricts files
    /// to the root directory.
    ExistingFile(&'static str, bool),
    /// An unused file name under the root stored at the given environment key.
    /// The boolean enables subdirectory navigation; `false` restricts files
    /// to the root directory.
    NewFile(&'static str, bool),
    /// An existing directory under the root stored at the given environment
    /// key.
    ExistingDirectory(&'static str),
    /// An unused directory name under the root stored at the given environment
    /// key.
    NewDirectory(&'static str),
}

/// A node in a command tree. Siblings are alternatives, not a sequence.
///
/// A nonempty unambiguous prefix of a command or alias selects its primary
/// command; see [`crate::parse`].
#[derive(Debug, Clone)]
pub enum Command {
    /// Allow the command to end at this level.
    EOL,
    /// Entry point holding alternative top-level nodes.
    Root(&'static [Command]),
    /// Alternate spelling for a sibling `Cmd`, identified by its primary name.
    /// Alias names must be unique among sibling commands and aliases. Parsing
    /// an alias returns the primary name in [`ParsedElement::Cmd`].
    Alias {
        /// Alternate name accepted in the input.
        alias:   &'static str,
        /// Primary name of the sibling command to select.
        command: &'static str,
    },
    /// A literal command, optionally followed by further input.
    Cmd {
        /// Primary command name accepted in the input and returned by the
        /// parser.
        command:     &'static str,
        /// Optional description displayed in help and hints.
        description: Option<&'static str>,
        /// Alternatives for the next field in the input line. `None` or an
        /// empty slice ends this command; include [`Command::EOL`] to also
        /// allow ending before a nonempty continuation.
        next:        Option<&'static [Command]>,
    },
    /// A typed argument, optionally followed by further input.
    Arg {
        /// Argument name displayed in help and errors.
        name:        &'static str,
        /// Optional description displayed in help, hints, and completions.
        description: Option<&'static str>,
        /// Type used to parse and validate the input value.
        typ:         ArgType,
        /// Key in the runtime defaults environment, not an implicit value.
        default:     Option<&'static str>,
        /// Alternatives for the next field in the input line. `None` or an
        /// empty slice ends this command; include [`Command::EOL`] to also
        /// allow ending before a nonempty continuation.
        next:        Option<&'static [Command]>,
    },
}

/// One recognized command or typed argument, in input order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedElement {
    /// Primary command name, including when input used an alias or shortcut.
    Cmd(String),
    /// Text after removing quoting and escapes.
    Text(String),
    /// Boolean value parsed from a supported spelling.
    Bool(bool),
    /// Resolved path, absolute or relative according to the root's flag.
    Path(String),
    /// Parsed IPv4 address.
    IpV4(Ipv4Addr),
    /// Parsed distinct IPv4 addresses in input order.
    IpV4List(Vec<Ipv4Addr>),
    /// IPv4 address and prefix length in `0..=32`, without masking host bits.
    IpV4Cidr(Ipv4Addr, u8),
    /// Six MAC address octets in network order.
    MAC([u8; 6]),
    /// Matching declared spelling for a [`ArgType::OneOf`] value.
    Option(&'static str),
    /// Matching declared spellings for [`ArgType::AnyOf`], preserving input
    /// order and duplicates.
    OptionList(Vec<&'static str>),
    /// Parsed integer within the configured inclusive range.
    Int(i32),
}

/// A complete parsed entry.
pub type ParsedCommand = Vec<ParsedElement>;

/// Parsing and interactive input errors.
#[derive(Debug, Error)]
pub enum Error {
    /// Input ended before the given quote character was closed.
    #[error("unterminated {0} quote")]
    UnterminatedQuote(char),
    /// Input ended immediately after a backslash escape.
    #[error("trailing escape")]
    TrailingEscape,
    /// Input did not match any available command or argument.
    #[error("unexpected input {0:?}")]
    UnexpectedInput(String),
    /// Input ended before a complete command; the string describes what is
    /// expected.
    #[error("missing input; expected {0}")]
    MissingInput(String),
    /// An argument value failed its type or environment restrictions.
    #[error("invalid value {value:?} for {name}: expected {expected}")]
    InvalidArgument {
        /// Name of the argument that failed validation.
        name:     &'static str,
        /// Input value that failed validation.
        value:    String,
        /// Description of the expected value and any applicable restrictions.
        expected: String,
    },
    /// More than one sibling argument accepts the input.
    #[error("ambiguous argument {0:?}")]
    AmbiguousArgument(String),
    /// A command prefix matches more than one distinct primary command.
    #[error("ambiguous command shortcut {0:?}")]
    AmbiguousCommand(String),
    /// Multiple default arguments are ambiguous.
    #[error("ambiguous default arguments")]
    AmbiguousDefault,
    /// Attempted to create an environment entry whose key already exists.
    #[error("defaults environment key {0:?} already exists")]
    EnvironmentKeyExists(String),
    /// An environment edit requires a key that does not exist.
    #[error("defaults environment key {0:?} does not exist")]
    EnvironmentKeyMissing(String),
    /// The command tree violates a structural constraint.
    #[error("invalid command tree: {0}")]
    InvalidTree(&'static str),
    /// Interactive input was interrupted with Ctrl-C.
    #[error("input interrupted")]
    Interrupted,
    /// Interactive input ended with Ctrl-D.
    #[error("end of input")]
    EndOfInput,
    /// Reedline returned a signal not otherwise handled by the REPL.
    #[error("unexpected editor signal: {0:?}")]
    EditorSignal(Signal),
    /// An I/O error occurred in the line editor.
    #[error("line editor: {0}")]
    Editor(#[from] std::io::Error),
    /// Persistent history could not be initialized or, on 32-bit targets,
    /// synchronized after reading input.
    #[error("history: {0}")]
    History(String),
}

/// Result returned by the parser and interactive editor.
pub type Result<T> = std::result::Result<T, Error>;

/// Runtime suggestions keyed by `Command::Arg::default`. For non-path
/// arguments, if the flag is true, only listed values are accepted; otherwise
/// the set is advisory. For list arguments, each entry is an allowed or
/// suggested member. Matching uses the argument's parsed value, including
/// case-insensitive option matching. Missing keys impose no restriction and
/// never supply input. Values are unique and iterate in lexical order.
/// A present but empty restricted set rejects every value.
/// For [`ArgType::OneOf`] and [`ArgType::AnyOf`], completion uses the declared
/// choices only when the corresponding entry is missing; a present entry,
/// including an empty one, supplies the completions instead.
///
/// Path selectors use the key in their `ArgType` instead: its value set must
/// contain exactly one root directory. The flag selects an absolute OS path
/// when true, or a path relative to the canonical root when false. The root
/// itself is represented by an empty relative path.
/// The root and existing targets are canonicalized before containment checks.
/// For new targets, the existing parent is canonicalized and checked before
/// the unused final component is appended.
/// Existing selectors check object type, while new selectors require an
/// unused final name and an existing parent directory. Input components must
/// use ASCII letters, digits, `_`, `-`, and `.`, and cannot start with a dot.
/// `/` separates components; embedded `.` and `..` are rejected. Absolute
/// inputs must resolve under the configured root. The input `..` selects the
/// root for an existing-directory selector. In a subdirectory, selecting `..`
/// from the completion menu replaces the current path with its parent.
/// Validation does not open or create the object and is not a guarantee
/// against subsequent filesystem changes.
///
/// ```
/// use pakr_repl::{ArgType, Command, DefaultsEnvironment, ParsedElement, parse};
/// use std::collections::BTreeSet;
///
/// let arg = Command::Arg {
///     name:        "MODE",
///     description: None,
///     typ:         ArgType::OneOf(&["Auto", "Manual"]),
///     default:     Some("modes"),
///     next:        None,
/// };
/// let env = DefaultsEnvironment::from([("modes".into(), (true, BTreeSet::from(["auto".into()])))]);
/// assert_eq!(
///     parse(&arg, "AUTO", Some(&env))?,
///     vec![ParsedElement::Option("Auto")]
/// );
/// assert!(parse(&arg, "manual", Some(&env)).is_err());
/// # Ok::<(), pakr_repl::Error>(())
/// ```
///
/// ```
/// use pakr_repl::{ArgType, Command, DefaultsEnvironment, ParsedElement, parse};
/// use std::collections::BTreeSet;
/// let arg = Command::Arg {
///     name: "DIRECTORY", description: None,
///     typ: ArgType::ExistingDirectory("root"), default: None, next: None,
/// };
/// let env = DefaultsEnvironment::from([("root".into(), (false, BTreeSet::from([".".into()])))]);
/// assert_eq!(parse(&arg, "..", Some(&env))?, vec![ParsedElement::Path(String::new())]);
/// # Ok::<(), pakr_repl::Error>(())
/// ```
pub type DefaultsEnvironment = HashMap<String, (bool, BTreeSet<String>)>;
