use crate::{
    Command, DefaultsEnvironment, Error, ParsedCommand, Result,
    completion::{TreeCompleter, TreeHinter},
    parse,
};
use reedline::{
    ColumnarMenu, DefaultPrompt, Emacs, History, KeyCode, KeyModifiers, MenuBuilder, Prompt,
    PromptEditMode, PromptHistorySearch, Reedline, ReedlineEvent, ReedlineMenu, Signal,
    default_emacs_keybindings,
};
use std::{
    borrow::Cow,
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, RwLock},
};

/// A reusable interactive editor. Keeping it between reads retains its history
/// and edited defaults environment.
/// With no history file, up to 1000 entries are kept in memory per instance.
/// A configured history file uses SQLite except on 32-bit targets, where it
/// stores up to 1000 entries in Reedline's text format. The formats are not
/// interchangeable; use separate files when switching between target widths.
///
/// ```
/// use pakr_repl::{Command, Repl};
/// use std::collections::BTreeSet;
///
/// let mut repl = Repl::new(&Command::Root(&[]), None)?;
/// repl.env_new_entry("modes", true)?.insert("Auto").insert("Manual").remove("Manual");
/// assert_eq!(repl.env_get("modes"), Some((true, BTreeSet::from(["Auto".into()]))));
/// repl.env_clear("modes")?;
/// assert_eq!(repl.env_get("modes"), None);
/// # Ok::<(), pakr_repl::Error>(())
/// ```
pub struct Repl {
    /// Command tree used to parse input and construct editor helpers.
    root:                   Command,
    /// Reedline editor, including completion, hints, and history.
    pub(crate) editor:      Reedline,
    /// Defaults shared by parsing, completion, hints, and entry editors.
    pub(crate) environment: Arc<RwLock<Option<DefaultsEnvironment>>>,
}

/// A chainable editor for an existing [`Repl`] environment entry.
///
/// The entry borrows its `Repl` until the handle is dropped. Edits take
/// effect immediately; duplicate inserts and removal of absent values are
/// ignored, just as with [`Repl::env_insert`] and [`Repl::env_remove`].
pub struct EnvironmentEntry<'a> {
    /// Exclusively borrowed REPL owning the environment.
    repl: &'a mut Repl,
    /// Key of the entry that remains present for the duration of the borrow.
    key:  String,
}

impl EnvironmentEntry<'_> {
    /// Insert a value unless it is already present.
    pub fn insert(&mut self, value: &str) -> &mut Self {
        self.repl
            .env_insert(&self.key, value)
            .expect("environment entry exists while borrowed");
        self
    }

    /// Insert all values from a borrowed slice, copying each string.
    /// Exact duplicates are ignored.
    pub fn insert_slice(&mut self, values: &[&str]) -> &mut Self {
        self.repl
            .env_extend(&self.key, values.iter().map(|value| (*value).to_owned()))
            .expect("environment entry exists while borrowed");
        self
    }

    /// Insert all values from an owned vector, moving the strings into the set.
    /// Exact duplicates are ignored.
    pub fn insert_vec(&mut self, values: Vec<String>) -> &mut Self {
        self.repl
            .env_extend(&self.key, values)
            .expect("environment entry exists while borrowed");
        self
    }

    /// Remove a value if present.
    pub fn remove(&mut self, value: &str) -> &mut Self {
        self.repl.env_remove(&self.key, value);
        self
    }

    /// Remove all values while preserving the entry's flag.
    pub fn clear(&mut self) -> &mut Self {
        self.repl
            .env_clear(&self.key)
            .expect("environment entry exists while borrowed");
        self
    }
}

/// Prompt adapter that displays the caller's text without an added indicator.
pub(crate) struct TextPrompt<'a>(
    /// Prompt text borrowed for the duration of a read.
    pub(crate) &'a str,
);

impl Prompt for TextPrompt<'_> {
    /// Render the caller-provided text on the left.
    fn render_prompt_left(&self) -> Cow<'_, str> { Cow::Borrowed(self.0) }

    /// Suppress the right prompt.
    fn render_prompt_right(&self) -> Cow<'_, str> { Cow::Borrowed("") }

    /// Suppress the edit-mode indicator.
    fn render_prompt_indicator(&self, _: PromptEditMode) -> Cow<'_, str> { Cow::Borrowed("") }

    /// Use Reedline's default multiline indicator.
    fn render_prompt_multiline_indicator(&self) -> Cow<'_, str> {
        DefaultPrompt::default()
            .render_prompt_multiline_indicator()
            .into_owned()
            .into()
    }

    /// Use Reedline's default history-search indicator.
    fn render_prompt_history_search_indicator(&self, search: PromptHistorySearch) -> Cow<'_, str> {
        DefaultPrompt::default()
            .render_prompt_history_search_indicator(search)
            .into_owned()
            .into()
    }
}

impl Repl {
    /// Create an editor for a clone of `root`.
    ///
    /// `history_file` selects persistent history; `None` keeps history in
    /// memory for this instance. Persistent history uses SQLite except on
    /// 32-bit targets, where Reedline uses a text file limited to 1000 entries.
    /// Opening a text history file retains only its most recent 1000 entries.
    /// The formats are incompatible; use separate files for each. Returns
    /// [`Error::History`] if the history cannot be opened.
    pub fn new(root: &Command, history_file: Option<PathBuf>) -> Result<Self> {
        // Parsing and both editor helpers must see the same live environment.
        let environment = Arc::new(RwLock::new(None));
        let menu = Box::new(ColumnarMenu::default().with_name("completion_menu"));
        let mut keys = default_emacs_keybindings();
        keys.add_binding(
            KeyModifiers::NONE,
            KeyCode::Tab,
            ReedlineEvent::UntilFound(vec![
                ReedlineEvent::Menu("completion_menu".into()),
                ReedlineEvent::MenuNext,
            ]),
        );
        let history: Box<dyn History> = match history_file {
            Some(path) => {
                #[cfg(not(target_pointer_width = "32"))]
                {
                    Box::new(
                        reedline::SqliteBackedHistory::with_file(path, None, None)
                            .map_err(|error| Error::History(error.to_string()))?,
                    )
                }
                #[cfg(target_pointer_width = "32")]
                {
                    Box::new(
                        reedline::FileBackedHistory::with_file(1000, path)
                            .map_err(|error| Error::History(error.to_string()))?,
                    )
                }
            },
            None => Box::new(reedline::FileBackedHistory::default()),
        };
        Ok(Self {
            root: root.clone(),
            editor: Reedline::create()
                .with_history(history)
                .with_completer(Box::new(TreeCompleter::with_shared(
                    root,
                    Arc::clone(&environment),
                )))
                .with_hinter(Box::new(TreeHinter::with_shared(
                    root,
                    Arc::clone(&environment),
                )))
                .with_menu(ReedlineMenu::EngineCompleter(menu))
                .with_edit_mode(Box::new(Emacs::new(keys))),
            environment,
        })
    }

    /// Add an empty environment entry. For non-path arguments, `restricted`
    /// controls whether values must be selected from its set. For path roots,
    /// it selects absolute rather than relative results. Returns an error if
    /// the key exists.
    pub fn env_add(&mut self, key: &str, restricted: bool) -> Result<()> {
        let mut environment = self
            .environment
            .write()
            .expect("defaults environment lock poisoned");
        let entries = environment.get_or_insert_with(DefaultsEnvironment::new);
        match entries.entry(key.into()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert((restricted, BTreeSet::new()));
                Ok(())
            },
            std::collections::hash_map::Entry::Occupied(_) => {
                Err(Error::EnvironmentKeyExists(key.into()))
            },
        }
    }

    /// Borrow an existing environment entry for chainable value edits.
    /// Empty entries are accessible; missing keys return
    /// [`Error::EnvironmentKeyMissing`]. Use [`Repl::env_add`] to create one.
    pub fn env_existing_entry(&mut self, key: &str) -> Result<EnvironmentEntry<'_>> {
        let exists = self
            .environment
            .read()
            .expect("defaults environment lock poisoned")
            .as_ref()
            .is_some_and(|environment| environment.contains_key(key));
        if !exists {
            return Err(Error::EnvironmentKeyMissing(key.into()));
        }
        Ok(EnvironmentEntry {
            repl: self,
            key:  key.into(),
        })
    }

    /// Create an empty entry with the given flag and borrow it for edits.
    /// Returns [`Error::EnvironmentKeyExists`] without modifying an existing
    /// key. The flag has the same meaning as in [`Repl::env_add`].
    pub fn env_new_entry(&mut self, key: &str, flag: bool) -> Result<EnvironmentEntry<'_>> {
        self.env_add(key, flag)?;
        Ok(EnvironmentEntry {
            repl: self,
            key:  key.into(),
        })
    }

    /// Borrow an existing entry, or create an empty one using `flag`.
    /// Existing values and flags are preserved; `flag` is used only on
    /// creation. The flag has the same meaning as in [`Repl::env_add`].
    pub fn env_entry(&mut self, key: &str, flag: bool) -> EnvironmentEntry<'_> {
        {
            let mut environment = self
                .environment
                .write()
                .expect("defaults environment lock poisoned");
            environment
                .get_or_insert_with(DefaultsEnvironment::new)
                .entry(key.into())
                .or_insert_with(|| (flag, BTreeSet::new()));
        }
        EnvironmentEntry {
            repl: self,
            key:  key.into(),
        }
    }

    /// Remove an environment entry, if it exists.
    pub fn env_del(&mut self, key: &str) {
        if let Some(environment) = self
            .environment
            .write()
            .expect("defaults environment lock poisoned")
            .as_mut()
        {
            environment.remove(key);
        }
    }

    /// Remove all values for an existing key while preserving its flag.
    /// Returns [`Error::EnvironmentKeyMissing`] if the key does not exist.
    pub fn env_clear(&mut self, key: &str) -> Result<()> {
        let mut environment = self
            .environment
            .write()
            .expect("defaults environment lock poisoned");
        let (_, values) = environment
            .as_mut()
            .and_then(|entries| entries.get_mut(key))
            .ok_or_else(|| Error::EnvironmentKeyMissing(key.into()))?;
        values.clear();
        Ok(())
    }

    /// Insert a value for an existing key, ignoring exact duplicates.
    /// Returns [`Error::EnvironmentKeyMissing`] if the key does not exist.
    pub fn env_insert(&mut self, key: &str, value: &str) -> Result<()> {
        self.env_extend(key, std::iter::once(value.to_owned()))
    }

    /// Insert owned values into an existing entry, ignoring duplicates.
    /// Returns an error if the key is missing.
    fn env_extend(
        &mut self,
        key: &str,
        new_values: impl IntoIterator<Item = String>,
    ) -> Result<()> {
        let mut environment = self
            .environment
            .write()
            .expect("defaults environment lock poisoned");
        let (_, values) = environment
            .as_mut()
            .and_then(|entries| entries.get_mut(key))
            .ok_or_else(|| Error::EnvironmentKeyMissing(key.into()))?;
        values.extend(new_values);
        Ok(())
    }

    /// Remove a value if both the key and value exist.
    pub fn env_remove(&mut self, key: &str, value: &str) {
        if let Some((_, values)) = self
            .environment
            .write()
            .expect("defaults environment lock poisoned")
            .as_mut()
            .and_then(|entries| entries.get_mut(key))
        {
            values.remove(value);
        }
    }

    /// Return a snapshot of a nonempty entry, including its flag and sorted
    /// values. Missing and empty entries both return `None`.
    pub fn env_get(&self, key: &str) -> Option<(bool, BTreeSet<String>)> {
        self.environment
            .read()
            .expect("defaults environment lock poisoned")
            .as_ref()
            .and_then(|entries| entries.get(key))
            .filter(|(_, values)| !values.is_empty())
            .cloned()
    }

    /// Read and parse one entry. Invalid input and terminal signals are
    /// returned to the caller, which can decide whether to display an error and
    /// retry. `prompt` is displayed verbatim and may change between reads.
    /// The environment is used for parsing, completion, and hints for this
    /// read. Passing `Some` replaces the stored environment with a clone;
    /// `None` retains it.
    ///
    /// Ctrl-C returns [`Error::Interrupted`], and Ctrl-D returns
    /// [`Error::EndOfInput`]. Other editor signals and I/O failures are
    /// returned as [`Error::EditorSignal`] and [`Error::Editor`], respectively.
    /// On 32-bit targets, history is synchronized after a successful editor
    /// read and before the input or signal is processed. A sync failure returns
    /// [`Error::History`] instead of the parsed command or terminal signal.
    pub fn read_command(
        &mut self,
        prompt: &str,
        environment: Option<&DefaultsEnvironment>,
    ) -> Result<ParsedCommand> {
        self.update_environment(environment);
        let signal = self.editor.read_line(&TextPrompt(prompt))?;
        // File-backed history buffers entries; sync before processing the
        // signal so persistence errors are visible to the caller.
        #[cfg(target_pointer_width = "32")]
        self.editor
            .sync_history()
            .map_err(|error| Error::History(error.to_string()))?;
        match signal {
            Signal::Success(line) => {
                let environment = self
                    .environment
                    .read()
                    .expect("defaults environment lock poisoned");
                parse(&self.root, &line, environment.as_ref())
            },
            Signal::CtrlC(_) => Err(Error::Interrupted),
            Signal::CtrlD => Err(Error::EndOfInput),
            other => Err(Error::EditorSignal(other)),
        }
    }

    /// Replace the shared environment with a clone when one is supplied.
    pub(crate) fn update_environment(&mut self, environment: Option<&DefaultsEnvironment>) {
        if let Some(environment) = environment {
            *self
                .environment
                .write()
                .expect("defaults environment lock poisoned") = Some(environment.clone());
        }
    }
}
