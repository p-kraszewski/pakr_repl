use crate::{ArgType, Command, DefaultsEnvironment, Error, ParsedCommand, ParsedElement, Result};
use std::{
    collections::{BTreeSet, HashSet},
    net::Ipv4Addr,
};

impl Command {
    /// Return the literal commands and aliases among a set of siblings.
    pub fn cont(cmds: &'static [Command]) -> Vec<&'static str> {
        cmds.iter()
            .filter_map(|c| {
                match c {
                    Command::Cmd { command, .. } => Some(*command),
                    Command::Alias { alias, .. } => Some(*alias),
                    _ => None,
                }
            })
            .collect()
    }

    /// Generate usage for every complete path through this command tree.
    ///
    /// Command names include sibling aliases, separated by `|`. Each usage
    /// shows the last command's description, followed by one line
    /// per argument with its type and runtime suggestions or restrictions.
    /// Invalid or cyclic trees return an error.
    ///
    /// ```
    /// use pakr_repl::{ArgType, Command};
    /// const ROOT_CMD: Command = Command::Root(&[
    ///     Command::Cmd {
    ///         command: "project",
    ///         description: Some("Project management commands"),
    ///         next: Some(&[Command::Cmd {
    ///             command: "new",
    ///             description: Some("Create new project"),
    ///             next: Some(&[Command::Arg {
    ///                 name: "PROJECT_ID",
    ///                 description: Some("project number"),
    ///                 typ: ArgType::Text,
    ///                 default: None,
    ///                 next: None,
    ///             }]),
    ///         }]),
    ///     },
    /// ]);
    /// let help = ROOT_CMD.help(None)?;
    /// assert!(help.contains("project new <PROJECT_ID> : Create new project\n"));
    /// assert!(help.contains("<PROJECT_ID> : project number; text"));
    /// # Ok::<(), pakr_repl::Error>(())
    /// ```
    pub fn help(&self, environment: Option<&DefaultsEnvironment>) -> Result<String> {
        let mut output = String::new();
        let mut path = Vec::new();
        let mut active = HashSet::new();
        help_paths(
            initial(self),
            &mut path,
            &mut active,
            &mut output,
            environment,
        )?;
        Ok(output)
    }
}

impl ArgType {
    /// Describe the expected value for help, hints, and validation errors.
    pub(crate) fn expected(&self) -> String {
        match self {
            Self::Text => "text".into(),
            Self::Bool => "yes or no (also true/false, on/off, enabled/disabled, 1/0)".into(),
            Self::IpV4 => "an IPv4 address".into(),
            Self::IpV4List => "comma-separated IPv4 addresses without duplicates".into(),
            Self::IpV4Cidr => "an IPv4 address and prefix length (e.g. 192.0.2.1/24)".into(),
            Self::MAC => "a MAC address (e.g. 01:23:45:67:89:ab)".into(),
            Self::OneOf(options) => format!("one of {}", options.join(", ")),
            Self::AnyOf(options) => {
                format!("comma-separated options from {}", options.join(", "))
            },
            Self::Int(range) => format!("an integer from {} to {}", range.start(), range.end()),
            Self::ExistingFile(_, false) => "an existing file in the root directory".into(),
            Self::ExistingFile(_, true) => "an existing file".into(),
            Self::NewFile(_, false) => "a new file in the root directory".into(),
            Self::NewFile(_, true) => "a new file".into(),
            Self::ExistingDirectory(_) => "an existing directory".into(),
            Self::NewDirectory(_) => "a new directory".into(),
        }
    }

    /// Parse a non-path value; path types and invalid values return `None`.
    pub(crate) fn parse(&self, value: &str) -> Option<ParsedElement> {
        match self {
            Self::Text => Some(ParsedElement::Text(value.into())),
            Self::Bool => {
                if ["yes", "true", "on", "enabled", "1"]
                    .iter()
                    .any(|candidate| value.eq_ignore_ascii_case(candidate))
                {
                    Some(ParsedElement::Bool(true))
                } else if ["no", "false", "off", "disabled", "0"]
                    .iter()
                    .any(|candidate| value.eq_ignore_ascii_case(candidate))
                {
                    Some(ParsedElement::Bool(false))
                } else {
                    None
                }
            },
            Self::IpV4 => value.parse().ok().map(ParsedElement::IpV4),
            Self::IpV4List => {
                let mut seen = HashSet::new();
                let mut addresses = Vec::new();
                for part in value.split(',') {
                    let address = part.trim().parse::<Ipv4Addr>().ok()?;
                    if !seen.insert(address) {
                        return None;
                    }
                    addresses.push(address);
                }
                Some(ParsedElement::IpV4List(addresses))
            },
            Self::IpV4Cidr => {
                let (address, prefix) = value.split_once('/')?;
                if prefix.is_empty() || !prefix.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let address = address.parse().ok()?;
                let prefix = prefix.parse::<u8>().ok().filter(|n| *n <= 32)?;
                Some(ParsedElement::IpV4Cidr(address, prefix))
            },
            Self::MAC => {
                let mut octets = [0; 6];
                let mut parts = value.split(':');
                for octet in &mut octets {
                    let part = parts.next()?;
                    if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return None;
                    }
                    *octet = u8::from_str_radix(part, 16).ok()?;
                }
                if parts.next().is_some() {
                    return None;
                }
                Some(ParsedElement::MAC(octets))
            },
            Self::OneOf(options) => match_option(options, value).map(ParsedElement::Option),
            Self::AnyOf(options) => {
                value
                    .split(',')
                    .map(|part| {
                        let part = part.trim();
                        if part.is_empty() {
                            None
                        } else {
                            match_option(options, part)
                        }
                    })
                    .collect::<Option<Vec<_>>>()
                    .map(ParsedElement::OptionList)
            },
            Self::Int(range) => {
                value
                    .parse::<i32>()
                    .ok()
                    .filter(|n| range.contains(n))
                    .map(ParsedElement::Int)
            },
            Self::ExistingFile(..)
            | Self::NewFile(..)
            | Self::ExistingDirectory(_)
            | Self::NewDirectory(_) => None,
        }
    }
}

/// Find the first option matching `value` under Unicode lowercase conversion.
fn match_option(options: &'static [&'static str], value: &str) -> Option<&'static str> {
    let value = value.to_lowercase();
    options
        .iter()
        .copied()
        .find(|option| option.to_lowercase() == value)
}

/// A decoded input token and its original byte offset.
#[derive(Debug)]
pub(crate) struct Token {
    /// Token contents after removing quotes and escapes.
    pub(crate) value: String,
    /// Byte offset of the token's first source character.
    pub(crate) start: usize,
}

/// Decode whitespace-separated, quoted, and escaped tokens.
///
/// The returned boolean indicates that the input ends between tokens.
/// Partial mode accepts unfinished quotes and escapes; otherwise they error.
pub(crate) fn tokenize(line: &str, partial: bool) -> Result<(Vec<Token>, bool)> {
    let mut tokens = Vec::new();
    let mut value = String::new();
    let mut start = None;
    let mut quote = None;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        // Remember the source byte offset separately from the decoded value:
        // completion needs the former even after quotes and escapes disappear.
        if escaped {
            value.push(ch);
            escaped = false;
        } else if ch == '\\' {
            start.get_or_insert(index);
            escaped = true;
        } else if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                value.push(ch);
            }
        } else if ch == '\'' || ch == '"' {
            start.get_or_insert(index);
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if let Some(begin) = start.take() {
                tokens.push(Token {
                    value: std::mem::take(&mut value),
                    start: begin,
                });
            }
        } else {
            start.get_or_insert(index);
            value.push(ch);
        }
    }
    if !partial {
        if escaped {
            return Err(Error::TrailingEscape);
        }
        if let Some(q) = quote {
            return Err(Error::UnterminatedQuote(q));
        }
    }
    let at_boundary = start.is_none();
    if let Some(begin) = start {
        tokens.push(Token {
            value,
            start: begin,
        });
    }
    Ok((tokens, at_boundary))
}

/// Return root alternatives, treating a non-root node as a single alternative.
pub(crate) fn initial(root: &Command) -> &[Command] {
    match root {
        Command::Root(children) => children,
        node => std::slice::from_ref(node),
    }
}

/// Return alternatives for the field following a command or argument.
pub(crate) fn next(node: &Command) -> &[Command] {
    match node {
        Command::Cmd { next, .. } | Command::Arg { next, .. } => next.unwrap_or(&[]),
        _ => &[],
    }
}

/// Reject nested roots, duplicate command names, and aliases without targets.
pub(crate) fn validate_siblings(nodes: &[Command]) -> Result<()> {
    let mut names = HashSet::new();
    for node in nodes {
        match node {
            Command::Root(_) => {
                return Err(Error::InvalidTree(
                    "Root is only allowed at the entry point",
                ));
            },
            Command::Cmd { command, .. } if !names.insert(*command) => {
                return Err(Error::InvalidTree("duplicate literal command"));
            },
            Command::Alias { alias, .. } if !names.insert(*alias) => {
                return Err(Error::InvalidTree("duplicate command or alias"));
            },
            _ => {},
        }
    }
    for node in nodes {
        if let Command::Alias { command, .. } = node
            && !nodes.iter().any(
                |target| matches!(target, Command::Cmd { command: name, .. } if name == command),
            )
        {
            return Err(Error::InvalidTree("alias target is not a sibling command"));
        }
    }
    Ok(())
}

/// Format a primary command and its sibling aliases separated by `|`.
pub(crate) fn display_command(nodes: &[Command], command: &str) -> String {
    let mut result = command.to_string();
    for node in nodes {
        if let Command::Alias {
            alias,
            command: target,
        } = node
            && *target == command
        {
            result.push('|');
            result.push_str(alias);
        }
    }
    result
}

/// Check whether a command or one of its aliases begins with `prefix`.
pub(crate) fn command_matches(nodes: &[Command], command: &str, prefix: &str) -> bool {
    command.starts_with(prefix) || nodes.iter().any(|node| {
        matches!(node, Command::Alias { alias, command: target } if *target == command && alias.starts_with(prefix))
    })
}

/// Walk complete command paths, rejecting cycles and appending rendered help.
fn help_paths<'a>(
    nodes: &'a [Command],
    path: &mut Vec<(&'a Command, &'a [Command])>,
    active: &mut HashSet<(*const Command, usize)>,
    output: &mut String,
    environment: Option<&DefaultsEnvironment>,
) -> Result<()> {
    // Track only the active recursion path. A subtree reused by another branch
    // is valid, while revisiting it before unwinding indicates a cycle.
    let position = (nodes.as_ptr(), nodes.len());
    if !nodes.is_empty() && !active.insert(position) {
        return Err(Error::InvalidTree("cyclic command tree"));
    }
    validate_siblings(nodes)?;
    if (nodes.is_empty() || nodes.iter().any(|node| matches!(node, Command::EOL)))
        && !path.is_empty()
    {
        render_help(path, output, environment);
    }
    for node in nodes {
        if matches!(node, Command::Cmd { .. } | Command::Arg { .. }) {
            path.push((node, nodes));
            help_paths(next(node), path, active, output, environment)?;
            path.pop();
        }
    }
    if !nodes.is_empty() {
        active.remove(&position);
    }
    Ok(())
}

/// Append usage, descriptions, argument types, and environment values for a
/// path.
fn render_help(
    path: &[(&Command, &[Command])],
    output: &mut String,
    environment: Option<&DefaultsEnvironment>,
) {
    for (index, (node, siblings)) in path.iter().enumerate() {
        if index != 0 {
            output.push(' ');
        }
        match node {
            Command::Cmd { command, .. } => output.push_str(&display_command(siblings, command)),
            Command::Arg { name, .. } => output.push_str(&format!("<{name}>")),
            _ => {},
        }
    }
    if let Some(Command::Cmd {
        description: Some(description),
        ..
    }) = path
        .iter()
        .rev()
        .map(|(node, _)| *node)
        .find(|node| matches!(node, Command::Cmd { .. }))
    {
        output.push_str(&format!(" : {description}"));
    }
    output.push('\n');
    for (node, _) in path {
        if let Command::Arg {
            name,
            description,
            typ,
            default,
            ..
        } = node
        {
            output.push_str(&format!("  <{name}> : "));
            if let Some(description) = description.filter(|text| !text.is_empty()) {
                output.push_str(&format!("{description}; "));
            }
            output.push_str(&typ.expected());
            if let Some((restricted, values)) = lookup(*default, environment) {
                let label = if *restricted { "allowed" } else { "suggested" };
                output.push_str(&format!(
                    "; {label}: {:?}",
                    values.iter().collect::<Vec<_>>()
                ));
            }
            output.push('\n');
        }
    }
}

/// Look up an optional key in an optional defaults environment.
pub(crate) fn lookup<'a>(
    key: Option<&str>,
    environment: Option<&'a DefaultsEnvironment>,
) -> Option<&'a (bool, BTreeSet<String>)> {
    environment?.get(key?)
}

/// Check type validity and any environment restrictions for an argument value.
fn accepted(
    typ: &ArgType,
    value: &str,
    key: Option<&str>,
    environment: Option<&DefaultsEnvironment>,
) -> bool {
    if typ.is_path() {
        return typ.parse_path(value, environment).is_ok();
    }
    let Some(parsed) = typ.parse(value) else {
        return false;
    };
    let Some((true, allowed)) = lookup(key, environment) else {
        return true;
    };
    // Restrictions compare typed values, not spelling. List restrictions
    // apply to each member rather than to the complete comma-separated token.
    match parsed {
        ParsedElement::IpV4List(values) => {
            values.iter().all(|value| {
                allowed
                    .iter()
                    .any(|entry| entry.trim().parse::<Ipv4Addr>().ok().as_ref() == Some(value))
            })
        },
        ParsedElement::OptionList(values) => {
            let ArgType::AnyOf(options) = typ else {
                unreachable!()
            };
            values.iter().all(|value| {
                allowed
                    .iter()
                    .any(|entry| match_option(options, entry.trim()) == Some(*value))
            })
        },
        _ => {
            allowed
                .iter()
                .any(|entry| typ.parse(entry).as_ref() == Some(&parsed))
        },
    }
}

/// Resolve one input token among siblings, prioritizing commands over
/// arguments.
///
/// Returns an error for invalid trees, ambiguous matches, or rejected input.
pub(crate) fn select<'a>(
    nodes: &'a [Command],
    value: &str,
    environment: Option<&DefaultsEnvironment>,
) -> Result<&'a Command> {
    validate_siblings(nodes)?;
    // Resolve exact names before prefixes so an exact alias or command wins
    // even when it is also a prefix of another command.
    let target = nodes.iter().find_map(|node| {
        match node {
            Command::Cmd { command, .. } if *command == value => Some(*command),
            Command::Alias { alias, command } if *alias == value => Some(*command),
            _ => None,
        }
    });
    if let Some(target) = target {
        return nodes
            .iter()
            .find(|node| matches!(node, Command::Cmd { command, .. } if *command == target))
            .ok_or(Error::InvalidTree("alias target is not a sibling command"));
    }
    // Iterate primary commands, not aliases: several aliases of one command
    // still constitute one unambiguous prefix match.
    if !value.is_empty() {
        let mut commands = nodes.iter().filter(|node| {
            matches!(node, Command::Cmd { command, .. } if command_matches(nodes, command, value))
        });
        if let Some(command) = commands.next() {
            if commands.next().is_some() {
                return Err(Error::AmbiguousCommand(value.into()));
            }
            return Ok(command);
        }
    }
    let mut arguments = nodes.iter().filter(|node| {
        matches!(node,
        Command::Arg { typ, default, .. } if accepted(typ, value, *default, environment))
    });
    if let Some(argument) = arguments.next() {
        if arguments.next().is_some() {
            return Err(Error::AmbiguousArgument(value.into()));
        }
        return Ok(argument);
    }
    // A single path alternative can provide its detailed filesystem error
    // even when other, non-path arguments are also present.
    let mut path_arguments = nodes.iter().filter_map(|node| {
        match node {
            Command::Arg { name, typ, .. } if typ.is_path() => Some((*name, typ)),
            _ => None,
        }
    });
    if let Some((name, typ)) = path_arguments.next()
        && path_arguments.next().is_none()
        && let Err(reason) = typ.parse_path(value, environment)
    {
        return Err(Error::InvalidArgument {
            name,
            value: value.into(),
            expected: format!("{} ({reason})", typ.expected()),
        });
    }
    let mut possible = nodes.iter().filter_map(|node| {
        match node {
            Command::Arg {
                name, typ, default, ..
            } => Some((*name, typ, *default)),
            _ => None,
        }
    });
    if let Some((name, typ, default)) = possible.next()
        && possible.next().is_none()
    {
        let expected = match lookup(default, environment) {
            Some((true, values)) => {
                format!(
                    "{}; allowed values: {:?}",
                    typ.expected(),
                    values.iter().collect::<Vec<_>>()
                )
            },
            _ => typ.expected(),
        };
        return Err(Error::InvalidArgument {
            name,
            value: value.into(),
            expected,
        });
    }
    Err(Error::UnexpectedInput(value.into()))
}

/// List commands and argument placeholders expected at the current position.
fn describe(nodes: &[Command]) -> String {
    nodes
        .iter()
        .filter_map(|node| {
            match node {
                Command::Cmd { command, .. } => Some(display_command(nodes, command)),
                Command::Arg { name, .. } => Some(format!("<{name}>")),
                _ => None,
            }
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Parse one complete command without accessing a terminal.
///
/// Exact commands and aliases take precedence over shortcuts. Nonempty prefixes
/// of command names or aliases resolve to their primary command if they match
/// only one command; otherwise they return [`Error::AmbiguousCommand`].
/// Commands and shortcuts take precedence over arguments. Multiple matching
/// arguments are rejected as ambiguous. Environment keys do not make arguments
/// optional. Command matching is case-sensitive.
///
/// Input is split on whitespace; single and double quotes group text, and a
/// backslash escapes the next character. An incomplete command, invalid
/// argument, malformed quote, or invalid command tree returns an [`Error`].
pub fn parse(
    root: &Command,
    line: &str,
    environment: Option<&DefaultsEnvironment>,
) -> Result<ParsedCommand> {
    let (tokens, _) = tokenize(line, false)?;
    let mut nodes = initial(root);
    let mut result = Vec::new();
    for token in tokens {
        let node = select(nodes, &token.value, environment)?;
        result.push(match node {
            Command::Cmd { command, .. } => ParsedElement::Cmd((*command).into()),
            Command::Arg { name, typ, .. } => {
                if typ.is_path() {
                    typ.parse_path(&token.value, environment)
                        .map_err(|reason| {
                            Error::InvalidArgument {
                                name,
                                value: token.value,
                                expected: format!("{} ({reason})", typ.expected()),
                            }
                        })?
                } else {
                    typ.parse(&token.value).ok_or_else(|| {
                        Error::InvalidArgument {
                            name,
                            value: token.value,
                            expected: typ.expected(),
                        }
                    })?
                }
            },
            _ => return Err(Error::InvalidTree("unexpected node")),
        });
        nodes = next(node);
    }
    validate_siblings(nodes)?;
    if nodes.is_empty() || nodes.iter().any(|node| matches!(node, Command::EOL)) {
        Ok(result)
    } else {
        Err(Error::MissingInput(describe(nodes)))
    }
}
