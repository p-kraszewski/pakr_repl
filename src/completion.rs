use crate::{
    ArgType, Command, DefaultsEnvironment,
    parser::{
        command_matches, display_command, initial, lookup, next, select, tokenize,
        validate_siblings,
    },
    paths::path_completion_candidates,
};
use reedline::{Completer, CompletionResult, Hinter, History, Span, Suggestion};
use std::sync::{Arc, RwLock};

/// Reedline completion driven by a command tree.
pub struct TreeCompleter {
    /// Command tree used to resolve the current input position.
    root:        Command,
    /// Shared runtime defaults and restrictions.
    environment: Arc<RwLock<Option<DefaultsEnvironment>>>,
}

impl TreeCompleter {
    /// Create a completer for a command tree.
    #[cfg(test)]
    pub(crate) fn new(root: &Command, environment: Option<&DefaultsEnvironment>) -> Self {
        Self {
            root:        root.clone(),
            environment: Arc::new(RwLock::new(environment.cloned())),
        }
    }

    /// Clone the tree and share the environment with other editor components.
    pub(crate) fn with_shared(
        root: &Command,
        environment: Arc<RwLock<Option<DefaultsEnvironment>>>,
    ) -> Self {
        Self {
            root: root.clone(),
            environment,
        }
    }
}

/// Return alternatives, the partial token, and its replacement span at the
/// cursor. Only complete tokens before the cursor are used to navigate the
/// tree. Invalid cursor positions, input, or command trees yield `None`.
fn completion_context<'a>(
    root: &'a Command,
    line: &str,
    pos: usize,
    environment: Option<&DefaultsEnvironment>,
) -> Option<(&'a [Command], String, Span)> {
    let prefix = line.get(..pos)?;
    let (mut tokens, at_boundary) = tokenize(prefix, true).ok()?;
    let current = if at_boundary { None } else { tokens.pop() };
    let mut nodes = initial(root);
    for token in tokens {
        nodes = next(select(nodes, &token.value, environment).ok()?);
    }
    validate_siblings(nodes).ok()?;
    let (value, start, end) = if let Some(token) = current {
        // Match only the prefix before the cursor, but replace the entire
        // token, including any suffix after the cursor.
        let end = token_end(line, token.start);
        (token.value, token.start, end)
    } else {
        (String::new(), pos, pos)
    };
    Some((nodes, value, Span::new(start, end)))
}

/// Find the byte offset after a token, respecting quotes and escapes.
fn token_end(line: &str, start: usize) -> usize {
    let mut quote = None;
    let mut escaped = false;
    for (offset, ch) in line[start..].char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            return start + offset;
        }
    }
    line.len()
}

impl Completer for TreeCompleter {
    /// Generate matching commands, arguments, or paths for the cursor position.
    fn complete(&mut self, line: &str, pos: usize) -> CompletionResult {
        let mut suggestions = Vec::new();
        let environment = self
            .environment
            .read()
            .expect("defaults environment lock poisoned");
        if let Some((nodes, prefix, span)) =
            completion_context(&self.root, line, pos, environment.as_ref())
        {
            for node in nodes {
                if let Command::Cmd {
                    command,
                    description,
                    ..
                } = node
                    && command_matches(nodes, command, &prefix)
                {
                    suggestions.push(Suggestion {
                        value: (*command).into(),
                        display_override: Some(display_command(nodes, command)),
                        description: description.map(str::to_string),
                        span,
                        append_whitespace: line[span.end..]
                            .chars()
                            .next()
                            .is_none_or(|ch| !ch.is_whitespace()),
                        ..Suggestion::default()
                    });
                }
                if let Command::Arg {
                    typ,
                    default,
                    description,
                    ..
                } = node
                {
                    if typ.is_path() {
                        if let Some(candidates) =
                            path_completion_candidates(typ, &prefix, environment.as_ref())
                        {
                            for mut candidate in candidates {
                                candidate.span = span;
                                candidate.description = description.map(str::to_string);
                                suggestions.push(candidate);
                            }
                        }
                        continue;
                    }
                    let entry = lookup(*default, environment.as_ref());
                    let values = entry
                        .into_iter()
                        .flat_map(|(_, values)| values.iter().map(String::as_str));
                    // A present, empty entry suppresses declared option
                    // choices; booleans always start with their canonical
                    // spellings.
                    let canonical: &[&str] = match typ {
                        ArgType::Bool => &["yes", "no"],
                        ArgType::OneOf(options) | ArgType::AnyOf(options) if entry.is_none() => {
                            options
                        },
                        _ => &[],
                    };
                    let is_list = matches!(typ, ArgType::IpV4List | ArgType::AnyOf(_));
                    let (before, current) = if is_list {
                        prefix
                            .rsplit_once(',')
                            .map_or(("", prefix.as_str()), |(before, current)| (before, current))
                    } else {
                        ("", prefix.as_str())
                    };
                    for candidate in canonical
                        .iter()
                        .copied()
                        .chain(values.filter(|value| !canonical.contains(value)))
                    {
                        let matches = match typ {
                            ArgType::Bool | ArgType::OneOf(_) | ArgType::AnyOf(_) => {
                                candidate
                                    .to_lowercase()
                                    .starts_with(&current.trim_start().to_lowercase())
                            },
                            _ => candidate.starts_with(current.trim_start()),
                        };
                        let value = if is_list && prefix.contains(',') {
                            format!("{before},{candidate}")
                        } else {
                            candidate.to_owned()
                        };
                        // Use the parser's precedence and restrictions so a
                        // suggestion actually selects this argument branch.
                        if matches
                            && select(nodes, &value, environment.as_ref())
                                .is_ok_and(|selected| std::ptr::eq(selected, node))
                        {
                            // Suggestions replace the whole token, so encode
                            // the decoded value again for the tokenizer.
                            let mut escaped: String = value
                                .chars()
                                .flat_map(|ch| {
                                    if ch.is_whitespace() || matches!(ch, '\\' | '\'' | '"') {
                                        vec!['\\', ch]
                                    } else {
                                        vec![ch]
                                    }
                                })
                                .collect();
                            if escaped.is_empty() {
                                escaped.push_str("''");
                            }
                            suggestions.push(Suggestion {
                                value: escaped,
                                description: description.map(str::to_string),
                                span,
                                append_whitespace: line[span.end..]
                                    .chars()
                                    .next()
                                    .is_none_or(|ch| !ch.is_whitespace()),
                                ..Suggestion::default()
                            });
                        }
                    }
                }
            }
        }
        CompletionResult::fresh(suggestions)
    }
}

/// Shows matching commands and argument descriptions without inserting
/// placeholders. At an empty command prompt, only the root `help` command
/// is shown, if present.
pub struct TreeHinter {
    /// Command tree used to determine available hints.
    root:        Command,
    /// Literal suffix that may be inserted by Reedline.
    completion:  String,
    /// Shared runtime defaults and restrictions.
    environment: Arc<RwLock<Option<DefaultsEnvironment>>>,
}

impl TreeHinter {
    /// Create a hinter for a command tree.
    #[cfg(test)]
    pub(crate) fn new(root: &Command, environment: Option<&DefaultsEnvironment>) -> Self {
        Self {
            root:        root.clone(),
            completion:  String::new(),
            environment: Arc::new(RwLock::new(environment.cloned())),
        }
    }

    /// Clone the tree and share the environment with other editor components.
    pub(crate) fn with_shared(
        root: &Command,
        environment: Arc<RwLock<Option<DefaultsEnvironment>>>,
    ) -> Self {
        Self {
            root: root.clone(),
            completion: String::new(),
            environment,
        }
    }
}

impl Hinter for TreeHinter {
    /// Render informational hints and retain any insertable command suffix.
    fn handle(
        &mut self,
        line: &str,
        pos: usize,
        _history: &dyn History,
        _ansi: bool,
        _cwd: &str,
    ) -> String {
        self.completion.clear();
        if pos != line.len() {
            return String::new();
        }
        let environment = self
            .environment
            .read()
            .expect("defaults environment lock poisoned");
        let Some((nodes, prefix, span)) =
            completion_context(&self.root, line, pos, environment.as_ref())
        else {
            return String::new();
        };
        if line.trim().is_empty() && nodes.iter().any(|node| matches!(node, Command::Cmd { .. })) {
            return nodes
                .iter()
                .find_map(|node| {
                    match node {
                        Command::Cmd {
                            command: "help",
                            description,
                            ..
                        } => {
                            let name = display_command(nodes, "help");
                            Some(match description {
                                Some(description) => format!("  {name}: {description}"),
                                None => format!("  {name}"),
                            })
                        },
                        _ => None,
                    }
                })
                .unwrap_or_default();
        }
        let commands: Vec<_> = nodes
            .iter()
            .filter_map(|node| {
                match node {
                    Command::Cmd { command, .. } if command_matches(nodes, command, &prefix) => {
                        Some(*command)
                    },
                    _ => None,
                }
            })
            .collect();
        // Only a literal unquoted primary-name prefix can safely receive a
        // suffix; alias matches and informational hints must not be inserted.
        if commands.len() == 1
            && commands[0].starts_with(&prefix)
            && span.end == pos
            && line.get(span.start..pos) == Some(prefix.as_str())
        {
            self.completion = commands[0][prefix.len()..].to_string();
            if !self.completion.is_empty() {
                return self.completion.clone();
            }
        }
        let hints: Vec<_> = nodes
            .iter()
            .filter_map(|node| {
                match node {
                    Command::Cmd {
                        command,
                        description,
                        ..
                    } if command_matches(nodes, command, &prefix) => {
                        Some(description.map_or_else(
                            || display_command(nodes, command),
                            |d| format!("{}: {d}", display_command(nodes, command)),
                        ))
                    },
                    Command::Arg {
                        name,
                        description,
                        typ,
                        default,
                        ..
                    } => {
                        Some(format!(
                            "<{name}>: {}{}{}",
                            typ.expected(),
                            description.map_or_else(String::new, |d| format!("; {d}")),
                            lookup(*default, environment.as_ref()).map_or_else(
                                String::new,
                                |(restricted, values)| {
                                    let label = if *restricted { "allowed" } else { "suggested" };
                                    format!("; {label}: {:?}", values.iter().collect::<Vec<_>>())
                                }
                            )
                        ))
                    },
                    _ => None,
                }
            })
            .collect();
        if hints.is_empty() {
            String::new()
        } else {
            format!("  {}", hints.join(" | "))
        }
    }

    /// Return the literal suffix available for completion.
    fn complete_hint(&self) -> String { self.completion.clone() }

    /// Return the literal suffix available as the next hint token.
    fn next_hint_token(&self) -> String { self.completion.clone() }
}
