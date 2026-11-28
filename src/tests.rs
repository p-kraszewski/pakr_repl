use super::*;
use crate::repl::TextPrompt;
use reedline::{Completer, FileBackedHistory, Hinter, Prompt, PromptEditMode, Span};
use std::{collections::BTreeSet, fs, net::Ipv4Addr, sync::Arc};

use crate::{
    Command::{Alias, Arg, Cmd, EOL, Root},
    completion::{TreeCompleter, TreeHinter},
};

include!("../sample_code/menu.rs");

/// Parse a test command without a defaults environment.
fn parse(root: &Command, line: &str) -> Result<ParsedCommand> { super::parse(root, line, None) }

#[test]
/// Verify that the prompt displays supplied text without extra indicators.
fn prompt_is_rendered_verbatim() {
    for value in ["test> ", "", "project 3: "] {
        let prompt = TextPrompt(value);
        assert_eq!(prompt.render_prompt_left(), value);
        assert_eq!(prompt.render_prompt_right(), "");
        assert_eq!(prompt.render_prompt_indicator(PromptEditMode::Emacs), "");
    }
}

#[test]
/// Exercise path roots, object types, traversal restrictions, and symlinks.
fn path_selectors_enforce_root_and_object_types() {
    let unique = format!(
        "pakr-repl-paths-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    );
    let root = std::env::temp_dir().join(unique);
    fs::create_dir_all(root.join("sub")).expect("create subdirectory");
    fs::write(root.join("sub/existing.txt"), b"test").expect("create file");
    fs::write(root.join("hidden-invalid"), b"test").expect("create file");
    fs::create_dir(root.join(".hidden")).expect("create hidden directory");

    let env = DefaultsEnvironment::from([(
        "roots".into(),
        (true, BTreeSet::from([root.to_string_lossy().into_owned()])),
    )]);

    let existing_file = Command::Arg {
        name:        "FILE",
        description: None,
        typ:         ArgType::ExistingFile("roots", true),
        default:     None,
        next:        None,
    };
    assert_eq!(
        super::parse(&existing_file, "sub/existing.txt", Some(&env)).expect("existing file"),
        vec![ParsedElement::Path(
            fs::canonicalize(root.join("sub/existing.txt"))
                .expect("canonical file")
                .to_string_lossy()
                .into_owned(),
        )]
    );
    assert!(super::parse(&existing_file, "sub", Some(&env)).is_err());
    assert!(super::parse(&existing_file, ".hidden", Some(&env)).is_err());
    assert!(super::parse(&existing_file, "sub/../existing.txt", Some(&env)).is_err());
    assert!(super::parse(&existing_file, "sub/./existing.txt", Some(&env)).is_err());

    let existing_directory = Command::Arg {
        name:        "DIRECTORY",
        description: None,
        typ:         ArgType::ExistingDirectory("roots"),
        default:     None,
        next:        None,
    };
    assert_eq!(
        super::parse(&existing_directory, "sub", Some(&env)).expect("existing directory"),
        vec![ParsedElement::Path(
            fs::canonicalize(root.join("sub"))
                .expect("canonical directory")
                .to_string_lossy()
                .into_owned(),
        )]
    );
    assert!(super::parse(&existing_directory, "sub/existing.txt", Some(&env)).is_err());
    assert_eq!(
        super::parse(&existing_directory, "..", Some(&env)).expect("parent selector"),
        vec![ParsedElement::Path(
            fs::canonicalize(&root)
                .expect("canonical root")
                .to_string_lossy()
                .into_owned(),
        )]
    );
    let mut completer = TreeCompleter::new(&existing_directory, Some(&env));
    let result = completer.complete("", 0);
    let names: Vec<_> = result
        .suggestions()
        .iter()
        .map(|suggestion| suggestion.value.as_str())
        .collect();
    assert_eq!(names, ["sub"]);
    let mut completer = TreeCompleter::new(&existing_file, Some(&env));
    let result = completer.complete("sub/", 4);
    let names: Vec<_> = result
        .suggestions()
        .iter()
        .map(|suggestion| suggestion.value.as_str())
        .collect();
    assert_eq!(names, ["", "sub/existing.txt"]);
    let parent = result
        .suggestions()
        .iter()
        .find(|suggestion| suggestion.display_override.as_deref() == Some(".."))
        .expect("parent completion");
    let mut line = "sub/".to_string();
    line.replace_range(parent.span.start..parent.span.end, &parent.value);
    assert_eq!(line, "", "parent completion must navigate to root");

    let new_file = Command::Arg {
        name:        "NEW_FILE",
        description: None,
        typ:         ArgType::NewFile("roots", true),
        default:     None,
        next:        None,
    };
    assert_eq!(
        super::parse(&new_file, "sub/new-file_1.txt", Some(&env)).expect("new file"),
        vec![ParsedElement::Path(
            fs::canonicalize(root.join("sub"))
                .expect("canonical parent")
                .join("new-file_1.txt")
                .to_string_lossy()
                .into_owned(),
        )]
    );
    assert!(super::parse(&new_file, "sub/existing.txt", Some(&env)).is_err());
    assert!(super::parse(&new_file, "missing/new.txt", Some(&env)).is_err());
    assert!(super::parse(&new_file, "sub/.hidden", Some(&env)).is_err());
    assert!(super::parse(&new_file, "sub/name with space", Some(&env)).is_err());

    let new_directory = Command::Arg {
        name:        "NEW_DIRECTORY",
        description: None,
        typ:         ArgType::NewDirectory("roots"),
        default:     None,
        next:        None,
    };
    assert_eq!(
        super::parse(&new_directory, "sub/new-dir", Some(&env)).expect("new directory"),
        vec![ParsedElement::Path(
            fs::canonicalize(root.join("sub"))
                .expect("canonical parent")
                .join("new-dir")
                .to_string_lossy()
                .into_owned(),
        )]
    );
    assert!(super::parse(&new_directory, "sub", Some(&env)).is_err());

    let malformed = DefaultsEnvironment::from([("roots".into(), (true, BTreeSet::from([])))]);
    assert!(super::parse(&existing_file, "sub/existing.txt", Some(&malformed)).is_err());
    let multiple = DefaultsEnvironment::from([(
        "roots".into(),
        (
            true,
            BTreeSet::from([root.to_string_lossy().into_owned(), ".".into()]),
        ),
    )]);
    let error = super::parse(&existing_file, "sub/existing.txt", Some(&multiple))
        .expect_err("multiple roots are invalid");
    assert!(
        error
            .to_string()
            .contains("must contain exactly one root directory")
    );
    assert!(
        TreeCompleter::new(&existing_file, Some(&multiple))
            .complete("", 0)
            .suggestions()
            .is_empty()
    );

    for absolute in [false, true] {
        let env = DefaultsEnvironment::from([(
            "roots".into(),
            (absolute, BTreeSet::from([format!("{}/.", root.display())])),
        )]);
        let canonical_root = fs::canonicalize(&root).expect("canonical root");
        let cases = [
            (&existing_file, "sub/existing.txt", "sub/existing.txt"),
            (&existing_directory, "sub", "sub"),
            (&existing_directory, "..", ""),
            (&new_file, "sub/new-file_1.txt", "sub/new-file_1.txt"),
            (&new_directory, "sub/new-dir", "sub/new-dir"),
        ];
        for (arg, input, relative) in cases {
            let expected = if absolute {
                if relative.is_empty() {
                    canonical_root.to_string_lossy().into_owned()
                } else {
                    canonical_root.join(relative).to_string_lossy().into_owned()
                }
            } else {
                relative.to_string()
            };
            assert_eq!(
                super::parse(arg, input, Some(&env)).expect("path"),
                vec![ParsedElement::Path(expected)],
                "absolute={absolute}, input={input}"
            );
        }
        let absolute_input = canonical_root.join("sub/existing.txt");
        let expected = if absolute {
            absolute_input.to_string_lossy().into_owned()
        } else {
            "sub/existing.txt".into()
        };
        assert_eq!(
            super::parse(
                &existing_file,
                absolute_input.to_str().expect("UTF-8 path"),
                Some(&env)
            )
            .expect("absolute input"),
            vec![ParsedElement::Path(expected)]
        );
        assert!(super::parse(&new_file, "sub/existing.txt", Some(&env)).is_err());
        assert!(super::parse(&new_file, "../outside", Some(&env)).is_err());
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("sub", root.join("alias")).expect("create internal symlink");
        std::os::unix::fs::symlink(std::env::temp_dir(), root.join("outside"))
            .expect("create external symlink");
        for absolute in [false, true] {
            let env = DefaultsEnvironment::from([(
                "roots".into(),
                (
                    absolute,
                    BTreeSet::from([root.to_string_lossy().into_owned()]),
                ),
            )]);
            let expected = if absolute {
                fs::canonicalize(root.join("sub/existing.txt"))
                    .expect("canonical file")
                    .to_string_lossy()
                    .into_owned()
            } else {
                "sub/existing.txt".into()
            };
            assert_eq!(
                super::parse(&existing_file, "alias/existing.txt", Some(&env))
                    .expect("internal symlink"),
                vec![ParsedElement::Path(expected)]
            );
            assert!(super::parse(&new_file, "outside/new.log", Some(&env)).is_err());
        }
    }

    fs::remove_dir_all(root).expect("remove test directory");
}

#[test]
#[cfg(unix)]
/// Verify canonical roots, symlink resolution, and containment for every
/// selector.
fn path_selectors_canonicalize_roots_and_reject_symlink_escapes() {
    use std::os::unix::fs::symlink;

    let workspace = std::env::temp_dir().join(format!(
        "pakr-repl-canonical-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let root = workspace.join("root");
    let outside = workspace.join("root-other");
    fs::create_dir_all(root.join("inside")).expect("create root");
    fs::create_dir_all(&outside).expect("create outside directory");
    fs::write(root.join("inside/file.txt"), b"inside").expect("create inside file");
    fs::write(outside.join("file.txt"), b"outside").expect("create outside file");
    symlink("root", workspace.join("root-link")).expect("link root");
    symlink("inside", root.join("internal")).expect("link internal directory");
    symlink(&outside, root.join("external")).expect("link outside directory");
    symlink(outside.join("file.txt"), root.join("external-file")).expect("link outside file");
    symlink("missing", root.join("dangling")).expect("create dangling link");
    let canonical_root = fs::canonicalize(&root).expect("canonical root");

    for absolute in [false, true] {
        let env = DefaultsEnvironment::from([(
            "root".into(),
            (
                absolute,
                BTreeSet::from([workspace.join("root-link").to_string_lossy().into_owned()]),
            ),
        )]);
        let cases = [
            (
                ArgType::ExistingFile("root", true),
                "internal/file.txt",
                "inside/file.txt",
            ),
            (ArgType::ExistingDirectory("root"), "internal", "inside"),
            (
                ArgType::NewFile("root", true),
                "internal/new.txt",
                "inside/new.txt",
            ),
            (
                ArgType::NewDirectory("root"),
                "internal/new-dir",
                "inside/new-dir",
            ),
        ];
        for (typ, input, relative) in cases {
            let arg = Command::Arg {
                name: "PATH",
                description: None,
                typ,
                default: None,
                next: None,
            };
            let expected = if absolute {
                canonical_root.join(relative).to_string_lossy().into_owned()
            } else {
                relative.to_owned()
            };
            for path in [
                input.to_owned(),
                workspace
                    .join("root-link")
                    .join(input)
                    .to_string_lossy()
                    .into_owned(),
            ] {
                assert_eq!(
                    super::parse(&arg, &path, Some(&env)).expect("canonical path"),
                    vec![ParsedElement::Path(expected.clone())]
                );
            }
        }
        for (typ, input) in [
            (ArgType::ExistingFile("root", true), "external-file"),
            (ArgType::ExistingFile("root", true), "external/file.txt"),
            (ArgType::ExistingDirectory("root"), "external"),
            (ArgType::NewFile("root", true), "external/new.txt"),
            (ArgType::NewDirectory("root"), "external/new-dir"),
        ] {
            let arg = Command::Arg {
                name: "PATH",
                description: None,
                typ,
                default: None,
                next: None,
            };
            let error = super::parse(&arg, input, Some(&env)).expect_err("outside root");
            assert!(error.to_string().contains("outside"), "{error}");
        }
        for typ in [
            ArgType::NewFile("root", true),
            ArgType::NewDirectory("root"),
        ] {
            let arg = Command::Arg {
                name: "PATH",
                description: None,
                typ,
                default: None,
                next: None,
            };
            assert!(
                super::parse(&arg, "dangling", Some(&env))
                    .expect_err("dangling link is occupied")
                    .to_string()
                    .contains("already exists")
            );
        }
    }

    fs::remove_dir_all(workspace).expect("remove test directory");
}

#[test]
/// Verify that flat selectors reject nested paths and hide directories.
fn flat_file_selectors_only_accept_files_directly_in_root() {
    let root = std::env::temp_dir().join(format!(
        "pakr-repl-flat-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(root.join("sub")).expect("create subdirectory");
    fs::write(root.join("existing.txt"), b"root").expect("create root file");
    fs::write(root.join("sub/nested.txt"), b"nested").expect("create nested file");
    let canonical_root = fs::canonicalize(&root).expect("canonical root");

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("sub/nested.txt", root.join("nested-link"))
            .expect("create nested file link");
        std::os::unix::fs::symlink("existing.txt", root.join("root-link"))
            .expect("create root file link");
        std::os::unix::fs::symlink("..", root.join("sub/root-link"))
            .expect("create root directory link");
    }

    for absolute in [false, true] {
        let env = DefaultsEnvironment::from([(
            "root".into(),
            (
                absolute,
                BTreeSet::from([root.to_string_lossy().into_owned()]),
            ),
        )]);
        for (typ, name) in [
            (ArgType::ExistingFile("root", false), "existing.txt"),
            (ArgType::NewFile("root", false), "new.txt"),
        ] {
            let arg = Command::Arg {
                name: "FILE",
                description: None,
                typ,
                default: None,
                next: None,
            };
            assert!(
                arg.help(Some(&env))
                    .expect("help")
                    .contains("in the root directory")
            );
            let expected = if absolute {
                canonical_root.join(name).to_string_lossy().into_owned()
            } else {
                name.to_string()
            };
            for input in [
                name.to_string(),
                canonical_root.join(name).to_string_lossy().into_owned(),
            ] {
                assert_eq!(
                    super::parse(&arg, &input, Some(&env)).expect("root file"),
                    vec![ParsedElement::Path(expected.clone())]
                );
            }
            for input in [
                format!("sub/{name}"),
                canonical_root
                    .join("sub")
                    .join(name)
                    .to_string_lossy()
                    .into_owned(),
                format!("sub/root-link/{name}"),
            ] {
                let error = super::parse(&arg, &input, Some(&env)).expect_err("nested path");
                assert!(
                    error.to_string().contains("subdirectories are not allowed"),
                    "{error}"
                );
            }
            let mut completer = TreeCompleter::new(&arg, Some(&env));
            for prefix in ["sub/", "sub/root-link/"] {
                assert!(
                    completer
                        .complete(prefix, prefix.len())
                        .suggestions()
                        .is_empty()
                );
            }
            let root_prefix = format!("{}/", canonical_root.display());
            let result = completer.complete(&root_prefix, root_prefix.len());
            assert!(
                !result
                    .suggestions()
                    .iter()
                    .any(|s| s.display_override.as_deref() == Some("sub"))
            );
            let result = completer.complete("", 0);
            let names: Vec<_> = result
                .suggestions()
                .iter()
                .map(|s| s.value.as_str())
                .collect();
            assert!(!names.contains(&"sub"));
            if name == "existing.txt" {
                assert!(names.contains(&"existing.txt"));
                #[cfg(unix)]
                {
                    assert!(names.contains(&"root-link"));
                    assert!(!names.contains(&"nested-link"));
                    let error = super::parse(&arg, "nested-link", Some(&env))
                        .expect_err("link into subdirectory");
                    assert!(error.to_string().contains("subdirectories are not allowed"));
                }
            } else {
                assert!(names.is_empty());
                assert!(super::parse(&arg, "existing.txt", Some(&env)).is_err());
                assert!(super::parse(&arg, "sub", Some(&env)).is_err());
            }
        }
    }
    fs::remove_dir_all(root).expect("remove test directory");
}

#[test]
/// Verify parent navigation through Reedline's completion menu.
fn parent_path_completion_replaces_path_in_reedline_menu() {
    use reedline::{ColumnarMenu, Editor, Menu, UndoBehavior};

    let root = std::env::temp_dir().join(format!(
        "pakr-repl-parent-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    fs::create_dir_all(root.join("sub/deep")).expect("create directories");
    let env = DefaultsEnvironment::from([(
        "root".into(),
        (false, BTreeSet::from([root.to_string_lossy().into_owned()])),
    )]);
    let tree = Command::Cmd {
        command:     "select",
        description: None,
        next:        Some(&[Command::Arg {
            name:        "PATH",
            description: None,
            typ:         ArgType::ExistingFile("root", true),
            default:     None,
            next:        None,
        }]),
    };
    let absolute_sub = fs::canonicalize(root.join("sub")).expect("canonical subdirectory");
    let absolute_root = fs::canonicalize(&root).expect("canonical root");
    let cases = [
        ("select sub/".to_string(), "select ".to_string()),
        ("select sub/deep/".to_string(), "select sub/".to_string()),
        (
            format!("select {}/", absolute_sub.display()),
            format!("select {}/", absolute_root.display()),
        ),
    ];
    for (input, expected) in cases {
        let mut editor = Editor::default();
        editor.edit_buffer(
            |buffer| {
                buffer.set_buffer(input.clone());
                buffer.set_insertion_point(input.len());
            },
            UndoBehavior::CreateUndoPoint,
        );
        let mut completer = TreeCompleter::new(&tree, Some(&env));
        let mut menu = ColumnarMenu::default();
        menu.update_values(&mut editor, &mut completer);
        assert_eq!(menu.get_values()[0].display_override.as_deref(), Some(".."));
        menu.replace_in_buffer(&mut editor);
        assert_eq!(editor.get_buffer(), expected);
        assert!(!editor.get_buffer().contains("/../"));
    }
    let input = "select sub/deep/ignored trailing";
    let mut editor = Editor::default();
    editor.edit_buffer(
        |buffer| {
            buffer.set_buffer(input.into());
            buffer.set_insertion_point("select sub/deep/".len());
        },
        UndoBehavior::CreateUndoPoint,
    );
    let mut completer = TreeCompleter::new(&tree, Some(&env));
    let mut menu = ColumnarMenu::default();
    menu.update_values(&mut editor, &mut completer);
    menu.replace_in_buffer(&mut editor);
    assert_eq!(editor.get_buffer(), "select sub/ignored trailing");

    for typ in [
        ArgType::ExistingFile("root", true),
        ArgType::NewFile("root", true),
        ArgType::ExistingDirectory("root"),
        ArgType::NewDirectory("root"),
    ] {
        let arg = Command::Arg {
            name: "PATH",
            description: None,
            typ,
            default: None,
            next: None,
        };
        let mut completer = TreeCompleter::new(&arg, Some(&env));
        assert!(
            !completer
                .complete("", 0)
                .suggestions()
                .iter()
                .any(|value| value.display_override.as_deref() == Some(".."))
        );
        let result = completer.complete("sub/deep/", 9);
        let parent = result
            .suggestions()
            .iter()
            .find(|value| value.display_override.as_deref() == Some(".."))
            .expect("parent suggestion");
        assert_eq!(parent.value, "sub/");
        assert!(!parent.append_whitespace);
        assert!(super::parse(&arg, "sub/../deep", Some(&env)).is_err());
    }
    fs::remove_dir_all(root).expect("remove test directory");
}

#[test]
/// Verify isolated in-memory history and persistence across REPL instances.
fn repl_history_is_volatile_without_a_file_and_persistent_with_one() {
    let root = Command::Root(&[]);
    let mut repl = Repl::new(&root, None).expect("repl with in-memory history");
    for command in ["show", "help"] {
        repl.editor
            .history_mut()
            .save(reedline::HistoryItem::from_command_line(command))
            .expect("save history");
    }
    let query = || reedline::SearchQuery::everything(reedline::SearchDirection::Backward, None);
    let entries = repl
        .editor
        .history()
        .search(query())
        .expect("search history");
    assert_eq!(
        entries
            .iter()
            .map(|item| item.command_line.as_str())
            .collect::<Vec<_>>(),
        ["help", "show"]
    );
    let another = Repl::new(&root, None).expect("separate repl");
    assert!(
        another
            .editor
            .history()
            .search(query())
            .expect("search history")
            .is_empty()
    );
    drop(repl);
    let fresh = Repl::new(&root, None).expect("new repl");
    assert!(
        fresh
            .editor
            .history()
            .search(query())
            .expect("search history")
            .is_empty()
    );

    let unique = format!(
        "pakr-repl-history-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    );
    let path = std::env::temp_dir().join(unique);
    {
        let mut persistent = Repl::new(&root, Some(path.clone())).expect("repl with history");
        persistent
            .editor
            .history_mut()
            .save(reedline::HistoryItem::from_command_line("show"))
            .expect("save persistent history");
    }
    {
        let reopened = Repl::new(&root, Some(path.clone())).expect("reopen history");
        let entries = reopened
            .editor
            .history()
            .search(query())
            .expect("search history");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].command_line, "show");
    }
    #[cfg(target_pointer_width = "32")]
    {
        assert_eq!(
            std::fs::read_to_string(&path).expect("read text history"),
            "show\n"
        );
        let mut persistent = Repl::new(&root, Some(path.clone())).expect("reopen text history");
        for i in 0..1001 {
            persistent
                .editor
                .history_mut()
                .save(reedline::HistoryItem::from_command_line(format!(
                    "command-{i}"
                )))
                .expect("save history");
        }
        persistent.editor.sync_history().expect("sync history");
        let reopened = Repl::new(&root, Some(path.clone())).expect("open synced history");
        let entries = reopened
            .editor
            .history()
            .search(query())
            .expect("search history");
        assert_eq!(entries.len(), 1000);
        assert_eq!(entries.first().unwrap().command_line, "command-1000");
        assert_eq!(entries.last().unwrap().command_line, "command-1");
    }
    #[cfg(not(target_pointer_width = "32"))]
    assert!(
        std::fs::read(&path)
            .expect("read SQLite history")
            .starts_with(b"SQLite format 3\0")
    );
    std::fs::remove_file(path).expect("remove test history");
    assert!(matches!(
        Repl::new(&root, Some(std::env::temp_dir())),
        Err(Error::History(_))
    ));
}

#[test]
/// Verify alias presentation and resolution to primary command names.
fn aliases_are_shown_and_resolve_to_primary_commands() {
    let tree = Command::Root(&[
        Command::Alias {
            alias:   "t",
            command: "project",
        },
        Command::Cmd {
            command:     "project",
            description: Some("projects"),
            next:        Some(&[
                Command::Alias {
                    alias:   "n",
                    command: "new",
                },
                Command::Alias {
                    alias:   "create",
                    command: "new",
                },
                Command::Cmd {
                    command:     "new",
                    description: Some("Create"),
                    next:        Some(&[Command::Arg {
                        name:        "ID",
                        description: None,
                        typ:         ArgType::Int(1..=15),
                        default:     None,
                        next:        None,
                    }]),
                },
            ]),
        },
        Command::Alias {
            alias:   "tun",
            command: "project",
        },
    ]);
    assert_eq!(
        tree.help(None).expect("help"),
        "project|t|tun new|n|create <ID> : Create\n  <ID> : an integer from 1 to 15\n"
    );
    assert_eq!(
        parse(&tree, "t n 3").expect("aliases"),
        vec![
            ParsedElement::Cmd("project".into()),
            ParsedElement::Cmd("new".into()),
            ParsedElement::Int(3),
        ]
    );
    assert!(
        matches!(parse(&tree, "t"), Err(Error::MissingInput(value)) if value == "new|n|create")
    );
    let mut completer = TreeCompleter::new(&tree, None);
    let completion = completer.complete("t", 1);
    assert_eq!(completion.suggestions().len(), 1);
    assert_eq!(completion.suggestions()[0].value, "project");
    assert_eq!(
        completion.suggestions()[0].display_override.as_deref(),
        Some("project|t|tun")
    );
    let completion = completer.complete("t cr", 4);
    assert_eq!(completion.suggestions().len(), 1);
    assert_eq!(completion.suggestions()[0].value, "new");
    assert_eq!(
        completion.suggestions()[0].display_override.as_deref(),
        Some("new|n|create")
    );
}

#[test]
/// Reject aliases with missing targets or conflicting names.
fn invalid_alias_trees_are_rejected() {
    let trees = [
        Command::Root(&[Command::Alias {
            alias:   "x",
            command: "missing",
        }]),
        Command::Root(&[
            Command::Alias {
                alias:   "x",
                command: "one",
            },
            Command::Alias {
                alias:   "x",
                command: "two",
            },
            Command::Cmd {
                command:     "one",
                description: None,
                next:        None,
            },
            Command::Cmd {
                command:     "two",
                description: None,
                next:        None,
            },
        ]),
        Command::Root(&[
            Command::Cmd {
                command:     "same",
                description: None,
                next:        None,
            },
            Command::Alias {
                alias:   "same",
                command: "same",
            },
        ]),
        Command::Root(&[
            Command::Alias {
                alias:   "x",
                command: "y",
            },
            Command::Alias {
                alias:   "y",
                command: "command",
            },
            Command::Cmd {
                command:     "command",
                description: None,
                next:        None,
            },
        ]),
    ];
    for tree in trees {
        assert!(matches!(tree.help(None), Err(Error::InvalidTree(_))));
        assert!(matches!(parse(&tree, "x"), Err(Error::InvalidTree(_))));
        assert!(
            TreeCompleter::new(&tree, None)
                .complete("", 0)
                .suggestions()
                .is_empty()
        );
    }
}

#[test]
/// Verify exact aliases take precedence over matching argument values.
fn alias_takes_precedence_over_matching_arguments() {
    let tree = Command::Root(&[
        Command::Arg {
            name:        "TEXT",
            description: None,
            typ:         ArgType::Text,
            default:     None,
            next:        None,
        },
        Command::Alias {
            alias:   "h",
            command: "help",
        },
        Command::Cmd {
            command:     "help",
            description: None,
            next:        None,
        },
    ]);
    assert_eq!(
        parse(&tree, "h").expect("alias"),
        vec![ParsedElement::Cmd("help".into())]
    );
    let mut completer = TreeCompleter::new(&tree, None);
    assert_eq!(completer.complete("h", 1).suggestions()[0].value, "help");
}

#[test]
/// Exercise command and alias shortcuts and ambiguous-prefix errors.
fn command_shortcuts_resolve_aliases_and_report_ambiguity() {
    let tree = Command::Root(&[
        Command::Cmd {
            command:     "show",
            description: None,
            next:        Some(&[
                Command::Cmd {
                    command:     "interface",
                    description: None,
                    next:        Some(&[Command::Arg {
                        name:        "NAME",
                        description: None,
                        typ:         ArgType::Text,
                        default:     None,
                        next:        None,
                    }]),
                },
                Command::Cmd {
                    command:     "ip",
                    description: None,
                    next:        None,
                },
                Command::Arg {
                    name:        "TEXT",
                    description: None,
                    typ:         ArgType::Text,
                    default:     None,
                    next:        None,
                },
            ]),
        },
        Command::Alias {
            alias:   "status",
            command: "show",
        },
        Command::Alias {
            alias:   "statistics",
            command: "show",
        },
        Command::Cmd {
            command:     "shutdown",
            description: None,
            next:        None,
        },
        Command::Alias {
            alias:   "stop",
            command: "shutdown",
        },
        Command::Cmd {
            command:     "stopped",
            description: None,
            next:        None,
        },
        Command::Cmd {
            command:     "s",
            description: None,
            next:        None,
        },
        Command::Arg {
            name:        "TEXT",
            description: None,
            typ:         ArgType::Text,
            default:     None,
            next:        None,
        },
    ]);
    assert_eq!(
        parse(&tree, "stat inter wan0").expect("nested shortcuts"),
        vec![
            ParsedElement::Cmd("show".into()),
            ParsedElement::Cmd("interface".into()),
            ParsedElement::Text("wan0".into()),
        ]
    );
    assert_eq!(
        parse(&tree, "stop").expect("exact alias"),
        vec![ParsedElement::Cmd("shutdown".into())]
    );
    assert_eq!(
        parse(&tree, "s").expect("exact command"),
        vec![ParsedElement::Cmd("s".into())]
    );
    assert_eq!(
        parse(&tree, "sho iP").expect("case-sensitive argument"),
        vec![
            ParsedElement::Cmd("show".into()),
            ParsedElement::Text("iP".into())
        ]
    );
    assert_eq!(
        parse(&tree, "\"\"").expect("empty argument"),
        vec![ParsedElement::Text(String::new())]
    );
    assert_eq!(
        parse(&tree, "SH").expect("unmatched argument"),
        vec![ParsedElement::Text("SH".into())]
    );
    assert!(matches!(parse(&tree, "sh"), Err(Error::AmbiguousCommand(value)) if value == "sh"));
    assert!(matches!(parse(&tree, "st"), Err(Error::AmbiguousCommand(value)) if value == "st"));
    assert!(matches!(parse(&tree, "sho i"), Err(Error::AmbiguousCommand(value)) if value == "i"));
    let mut completer = TreeCompleter::new(&tree, None);
    let completion = completer.complete("stat int", 8);
    assert_eq!(completion.suggestions()[0].value, "interface");
    let mut hinter = TreeHinter::new(&tree, None);
    let history = FileBackedHistory::new(4).expect("history");
    assert_eq!(hinter.handle("stat int", 8, &history, false, ""), "erface");
    assert!(completer.complete("sh int", 6).suggestions().is_empty());
}

#[test]
/// Verify environment edits handle keys, values, and duplicates.
fn environment_edit_methods_handle_keys_values_and_duplicates() {
    let mut repl = Repl::new(&ROOT_CMD, None).expect("repl");
    assert_eq!(repl.env_get("modes"), None);
    assert!(
        matches!(repl.env_clear("modes"), Err(Error::EnvironmentKeyMissing(key)) if key == "modes")
    );
    assert!(
        matches!(repl.env_insert("modes", "Auto"), Err(Error::EnvironmentKeyMissing(key)) if key == "modes")
    );
    repl.env_del("missing");
    repl.env_remove("missing", "value");
    repl.env_add("modes", true).expect("add key");
    repl.update_environment(None);
    assert_eq!(repl.env_get("modes"), None);
    assert!(
        matches!(repl.env_add("modes", false), Err(Error::EnvironmentKeyExists(key)) if key == "modes")
    );
    repl.env_insert("modes", "Auto").expect("insert");
    repl.env_insert("modes", "Auto").expect("duplicate");
    repl.env_insert("modes", "auto").expect("distinct spelling");
    assert_eq!(
        repl.env_get("modes"),
        Some((true, BTreeSet::from(["Auto".into(), "auto".into()])))
    );
    repl.env_remove("modes", "absent");
    repl.env_remove("modes", "Auto");
    assert_eq!(
        repl.env_get("modes"),
        Some((true, BTreeSet::from(["auto".into()])))
    );
    repl.env_clear("modes").expect("clear");
    assert_eq!(repl.env_get("modes"), None);
    assert!(matches!(
        repl.env_add("modes", false),
        Err(Error::EnvironmentKeyExists(_))
    ));
    repl.env_insert("modes", "Manual")
        .expect("insert after clear");
    assert_eq!(
        repl.env_get("modes"),
        Some((true, BTreeSet::from(["Manual".into()])))
    );
    repl.env_del("modes");
    assert_eq!(repl.env_get("modes"), None);
    repl.env_add("modes", false).expect("re-add");
    repl.env_insert("modes", "Manual").expect("insert");
    assert_eq!(
        repl.env_get("modes"),
        Some((false, BTreeSet::from(["Manual".into()])))
    );
    repl.update_environment(None);
    assert_eq!(
        repl.env_get("modes"),
        Some((false, BTreeSet::from(["Manual".into()])))
    );
    let replacement =
        DefaultsEnvironment::from([("new".into(), (true, BTreeSet::from(["value".into()])))]);
    repl.update_environment(Some(&replacement));
    assert_eq!(repl.env_get("modes"), None);
    assert_eq!(
        repl.env_get("new"),
        Some((true, BTreeSet::from(["value".into()])))
    );
}

#[test]
/// Verify environment values remain unique and lexically ordered.
fn environment_values_are_unique_and_lexically_ordered_everywhere() {
    let arg = Command::Arg {
        name:        "VALUE",
        description: None,
        typ:         ArgType::Text,
        default:     Some("key"),
        next:        None,
    };
    let mut repl = Repl::new(&arg, None).expect("repl");
    repl.env_entry("key", true)
        .insert("zebra")
        .insert("apple")
        .insert("Banana")
        .insert("apple");

    let (flag, values) = repl.env_get("key").expect("values");
    assert!(flag);
    assert_eq!(
        values.iter().map(String::as_str).collect::<Vec<_>>(),
        ["Banana", "apple", "zebra"]
    );

    let environment = DefaultsEnvironment::from([("key".into(), (flag, values))]);
    let mut completer = TreeCompleter::new(&arg, Some(&environment));
    assert_eq!(
        completer
            .complete("", 0)
            .suggestions()
            .iter()
            .map(|suggestion| suggestion.value.as_str())
            .collect::<Vec<_>>(),
        ["Banana", "apple", "zebra"]
    );
    let expected = r#"allowed: ["Banana", "apple", "zebra"]"#;
    assert!(
        arg.help(Some(&environment))
            .expect("help")
            .contains(expected)
    );
    let mut hinter = TreeHinter::new(&arg, Some(&environment));
    let history = FileBackedHistory::new(4).expect("history");
    assert!(hinter.handle("", 0, &history, false, "").contains(expected));
    let error = super::parse(&arg, "other", Some(&environment)).expect_err("restricted");
    assert!(
        error
            .to_string()
            .contains(r#"allowed values: ["Banana", "apple", "zebra"]"#)
    );
    assert!(super::parse(&arg, "apple", Some(&environment)).is_ok());

    let replacement = DefaultsEnvironment::from([(
        "key".into(),
        (
            false,
            BTreeSet::from(["zebra".into(), "apple".into(), "zebra".into()]),
        ),
    )]);
    repl.update_environment(Some(&replacement));
    let (_, values) = repl.env_get("key").expect("replacement");
    assert_eq!(
        values.iter().map(String::as_str).collect::<Vec<_>>(),
        ["apple", "zebra"]
    );
}

#[test]
/// Verify environment edits affect completion, hints, and parsing.
fn environment_edits_affect_completion_hints_and_parsing() {
    let arg = Command::Arg {
        name:        "VALUE",
        description: None,
        typ:         ArgType::Text,
        default:     Some("key"),
        next:        None,
    };
    let mut repl = Repl::new(&arg, None).expect("repl");
    let mut completer = TreeCompleter::with_shared(&arg, Arc::clone(&repl.environment));
    let mut hinter = TreeHinter::with_shared(&arg, Arc::clone(&repl.environment));
    let history = FileBackedHistory::new(4).expect("history");
    repl.env_add("key", true).expect("add");
    repl.env_insert("key", "hello").expect("insert");
    assert_eq!(completer.complete("", 0).suggestions()[0].value, "hello");
    assert!(hinter.handle("", 0, &history, false, "").contains("hello"));
    {
        let environment = repl.environment.read().expect("lock");
        assert!(super::parse(&arg, "hello", environment.as_ref()).is_ok());
        assert!(super::parse(&arg, "other", environment.as_ref()).is_err());
    }
    repl.env_clear("key").expect("clear");
    assert!(completer.complete("", 0).suggestions().is_empty());
    {
        let environment = repl.environment.read().expect("lock");
        assert!(super::parse(&arg, "hello", environment.as_ref()).is_err());
    }
    repl.env_del("key");
    let environment = repl.environment.read().expect("lock");
    assert!(super::parse(&arg, "hello", environment.as_ref()).is_ok());
}

#[test]
/// Verify bulk entry insertion copies or moves strings and updates the editor.
fn environment_entry_bulk_inserts_copy_or_move_and_update_editor() {
    let arg = Command::Arg {
        name:        "VALUE",
        description: None,
        typ:         ArgType::Text,
        default:     Some("key"),
        next:        None,
    };
    let mut repl = Repl::new(&arg, None).expect("repl");
    let mut completer = TreeCompleter::with_shared(&arg, Arc::clone(&repl.environment));
    let mut hinter = TreeHinter::with_shared(&arg, Arc::clone(&repl.environment));
    let history = FileBackedHistory::new(4).expect("history");
    let owned = String::from("moved");
    let owned_ptr = owned.as_ptr();
    let borrowed = String::from("borrowed");
    repl.env_entry("key", true)
        .insert("existing")
        .insert_slice(&[borrowed.as_str(), "existing", "borrowed"])
        .insert_vec(vec![owned, "existing".into(), "moved".into()])
        .insert_slice(&[])
        .insert_vec(vec![])
        .remove("existing");
    drop(borrowed);

    {
        let environment = repl.environment.read().expect("lock");
        let (flag, values) = environment
            .as_ref()
            .expect("environment")
            .get("key")
            .expect("key");
        assert!(*flag);
        assert_eq!(
            values.iter().map(String::as_str).collect::<Vec<_>>(),
            ["borrowed", "moved"]
        );
        assert_eq!(
            values.get("moved").expect("moved value").as_ptr(),
            owned_ptr
        );
        assert!(super::parse(&arg, "moved", environment.as_ref()).is_ok());
        assert!(super::parse(&arg, "existing", environment.as_ref()).is_err());
    }
    assert_eq!(
        completer
            .complete("", 0)
            .suggestions()
            .iter()
            .map(|suggestion| suggestion.value.as_str())
            .collect::<Vec<_>>(),
        ["borrowed", "moved"]
    );
    assert!(hinter.handle("", 0, &history, false, "").contains("moved"));
    repl.env_existing_entry("key")
        .expect("entry")
        .clear()
        .insert_vec(vec!["after-clear".into()]);
    assert_eq!(
        repl.env_get("key"),
        Some((true, BTreeSet::from(["after-clear".into()])))
    );
}

#[test]
/// Verify chainable entry edits update shared editor state.
fn environment_entry_chains_edits_and_updates_editor_state() {
    let arg = Command::Arg {
        name:        "VALUE",
        description: None,
        typ:         ArgType::Text,
        default:     Some("key"),
        next:        None,
    };
    let mut repl = Repl::new(&arg, None).expect("repl");
    assert!(matches!(
        repl.env_existing_entry("key"),
        Err(Error::EnvironmentKeyMissing(key)) if key == "key"
    ));
    repl.env_new_entry("key", true).expect("add");
    repl.env_add("other", false).expect("add other");
    repl.env_insert("other", "untouched").expect("insert other");
    let mut completer = TreeCompleter::with_shared(&arg, Arc::clone(&repl.environment));
    let mut hinter = TreeHinter::with_shared(&arg, Arc::clone(&repl.environment));
    let history = FileBackedHistory::new(4).expect("history");
    repl.env_existing_entry("key")
        .expect("empty entry")
        .insert("first")
        .insert("first")
        .insert("second")
        .remove("missing")
        .remove("first")
        .insert("First");
    assert_eq!(
        repl.env_get("key"),
        Some((true, BTreeSet::from(["second".into(), "First".into()])))
    );
    assert_eq!(
        repl.env_get("other"),
        Some((false, BTreeSet::from(["untouched".into()])))
    );
    assert_eq!(
        completer.complete("sec", 3).suggestions()[0].value,
        "second"
    );
    assert!(hinter.handle("", 0, &history, false, "").contains("second"));
    {
        let environment = repl.environment.read().expect("lock");
        assert!(super::parse(&arg, "second", environment.as_ref()).is_ok());
        assert!(super::parse(&arg, "first", environment.as_ref()).is_err());
    }
    repl.env_existing_entry("key")
        .expect("entry")
        .clear()
        .insert("third");
    assert_eq!(
        repl.env_get("key"),
        Some((true, BTreeSet::from(["third".into()])))
    );
    assert_eq!(completer.complete("thi", 3).suggestions()[0].value, "third");
    repl.env_existing_entry("key").expect("entry").clear();
    assert_eq!(repl.env_get("key"), None);
    assert!(repl.env_existing_entry("key").is_ok());
    repl.env_del("key");
    assert!(matches!(
        repl.env_existing_entry("key"),
        Err(Error::EnvironmentKeyMissing(_))
    ));
}

#[test]
/// Verify entry creation preserves existing values and flags.
fn environment_entry_creation_preserves_existing_flags_and_values() {
    let arg = Command::Arg {
        name:        "VALUE",
        description: None,
        typ:         ArgType::Text,
        default:     Some("key"),
        next:        None,
    };
    let mut repl = Repl::new(&arg, None).expect("repl");
    let mut completer = TreeCompleter::with_shared(&arg, Arc::clone(&repl.environment));
    repl.env_entry("key", true).insert("one");
    assert_eq!(completer.complete("", 0).suggestions()[0].value, "one");
    repl.env_entry("key", false).insert("two");
    assert_eq!(
        repl.env_get("key"),
        Some((true, BTreeSet::from(["one".into(), "two".into()])))
    );
    assert!(matches!(
        repl.env_new_entry("key", false),
        Err(Error::EnvironmentKeyExists(key)) if key == "key"
    ));
    assert_eq!(
        repl.env_get("key"),
        Some((true, BTreeSet::from(["one".into(), "two".into()])))
    );
    {
        let environment = repl.environment.read().expect("lock");
        assert!(super::parse(&arg, "other", environment.as_ref()).is_err());
    }
    repl.env_existing_entry("key").expect("existing").clear();
    assert!(matches!(
        repl.env_new_entry("key", false),
        Err(Error::EnvironmentKeyExists(_))
    ));
    repl.env_entry("key", false).insert("three");
    assert_eq!(
        repl.env_get("key"),
        Some((true, BTreeSet::from(["three".into()])))
    );
    repl.env_new_entry("advisory", false)
        .expect("new")
        .insert("hint");
    assert_eq!(
        repl.env_get("advisory"),
        Some((false, BTreeSet::from(["hint".into()])))
    );
    repl.env_del("key");
    repl.env_entry("key", false).insert("fresh");
    assert_eq!(
        repl.env_get("key"),
        Some((false, BTreeSet::from(["fresh".into()])))
    );
    {
        let environment = repl.environment.read().expect("lock");
        assert!(super::parse(&arg, "other", environment.as_ref()).is_ok());
    }
}

/// Additional command tree covering typed values and aliases.
const EXTRA: Command = Command::Root(&[
    Command::Cmd {
        command:     "set",
        description: None,
        next:        Some(&[Command::Arg {
            name:        "VALUE",
            description: None,
            typ:         ArgType::Text,
            default:     Some("fallback value"),
            next:        Some(&[
                Command::EOL,
                Command::Arg {
                    name:        "IP",
                    description: Some("endpoint"),
                    typ:         ArgType::IpV4,
                    default:     None,
                    next:        None,
                },
            ]),
        }]),
    },
    Command::Cmd {
        command:     "choice",
        description: None,
        next:        Some(&[
            Command::Cmd {
                command:     "literal",
                description: None,
                next:        None,
            },
            Command::Arg {
                name:        "text",
                description: None,
                typ:         ArgType::Text,
                default:     None,
                next:        None,
            },
        ]),
    },
]);

#[test]
/// Parse the sample tree and enforce argument boundaries.
fn parses_sample_and_enforces_boundaries() {
    assert_eq!(
        parse(&ROOT_CMD, "interface wan0 addr 192.0.2.1/24").expect("valid entry"),
        vec![
            ParsedElement::Cmd("interface".into()),
            ParsedElement::Text("wan0".into()),
            ParsedElement::Cmd("address".into()),
            ParsedElement::IpV4Cidr(Ipv4Addr::new(192, 0, 2, 1), 24),
        ]
    );
    assert!(parse(&ROOT_CMD, "show").is_ok());
    assert!(parse(&ROOT_CMD, "show interface wan0").is_ok());
    assert!(parse(&ROOT_CMD, "gateway 192.0.2.1").is_ok());
    assert!(parse(&ROOT_CMD, "dns 192.0.2.53,198.51.100.53").is_ok());
    assert!(parse(&ROOT_CMD, "services dns,ssh").is_ok());
    assert!(parse(&ROOT_CMD, "interface wan0 mac 00:11:22:33:44:55").is_ok());
    assert!(parse(&ROOT_CMD, "interface wan0 mtu 1500").is_ok());
    assert!(parse(&ROOT_CMD, "interface wan0 mtu 9001").is_err());
    assert!(parse(&ROOT_CMD, "interface wan0 state up").is_ok());
    assert!(parse(&ROOT_CMD, "quit").is_ok());
    assert!(parse(&ROOT_CMD, "exit").is_ok());
    assert!(matches!(
        parse(&ROOT_CMD, "interface"),
        Err(Error::MissingInput(_))
    ));
    assert!(matches!(
        parse(&ROOT_CMD, "interface wan0"),
        Err(Error::MissingInput(_))
    ));
    assert!(matches!(
        parse(&ROOT_CMD, "help extra"),
        Err(Error::UnexpectedInput(_))
    ));
    assert!(matches!(
        parse(&ROOT_CMD, "tun"),
        Err(Error::UnexpectedInput(_))
    ));

    for (line, expected) in [
        ("hostname router", ParsedElement::Text("router".into())),
        (
            "gateway 192.0.2.1",
            ParsedElement::IpV4(Ipv4Addr::new(192, 0, 2, 1)),
        ),
        (
            "dns 192.0.2.53,198.51.100.53",
            ParsedElement::IpV4List(vec![
                Ipv4Addr::new(192, 0, 2, 53),
                Ipv4Addr::new(198, 51, 100, 53),
            ]),
        ),
        (
            "services dns,ssh",
            ParsedElement::OptionList(vec!["dns", "ssh"]),
        ),
        (
            "interface wan0 mac 00:11:22:33:44:55",
            ParsedElement::MAC([0, 17, 34, 51, 68, 85]),
        ),
        ("interface wan0 mtu 1500", ParsedElement::Int(1500)),
        ("interface wan0 state UP", ParsedElement::Option("up")),
        ("interface wan0 enabled on", ParsedElement::Bool(true)),
    ] {
        assert_eq!(
            parse(&ROOT_CMD, line).expect("router command").last(),
            Some(&expected),
            "{line}"
        );
    }
}

#[test]
/// Verify sample configuration commands select paths with the expected type.
fn sample_config_commands_select_paths() {
    let unique = format!(
        "pakr-repl-config-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    );
    let root = std::env::temp_dir().join(unique);
    fs::create_dir(&root).expect("create config root");
    fs::write(root.join("existing.conf"), "").expect("create existing config");
    fs::create_dir(root.join("existing-dir")).expect("create existing directory");
    let env = DefaultsEnvironment::from([
        (
            "CONFIG_ROOT".into(),
            (false, BTreeSet::from([root.to_string_lossy().into_owned()])),
        ),
        (
            "BACKUP_ROOT".into(),
            (true, BTreeSet::from([root.to_string_lossy().into_owned()])),
        ),
    ]);
    let canonical = fs::canonicalize(&root).expect("canonical root");
    for (command, relative, absolute) in [
        ("config import existing.conf", "existing.conf", false),
        ("config export new.conf", "new.conf", false),
        (
            "config restore-directory existing-dir",
            "existing-dir",
            true,
        ),
        ("config backup-directory new-dir", "new-dir", true),
    ] {
        let expected = if absolute {
            canonical.join(relative).to_string_lossy().into_owned()
        } else {
            relative.into()
        };
        assert_eq!(
            super::parse(&ROOT_CMD, command, Some(&env))
                .expect("path command")
                .last(),
            Some(&ParsedElement::Path(expected)),
            "{command}"
        );
    }
    assert!(!root.join("new.conf").exists());
    assert!(!root.join("new-dir").exists());
    assert!(matches!(
        parse(&ROOT_CMD, "config export"),
        Err(Error::MissingInput(_))
    ));
    assert!(parse(&ROOT_CMD, "config export new.conf").is_err());
    assert!(super::parse(&ROOT_CMD, "config export existing.conf", Some(&env)).is_err());
    assert!(super::parse(&ROOT_CMD, "config export missing/new.conf", Some(&env)).is_err());
    fs::remove_file(root.join("existing.conf")).expect("remove existing config");
    fs::remove_dir(root.join("existing-dir")).expect("remove existing directory");
    fs::remove_dir(&root).expect("remove config root");
}

#[test]
/// Verify integer validation errors show inclusive bounds.
fn integer_range_error_uses_friendly_inclusive_bounds() {
    let argument = Command::Arg {
        name:        "NUMBER",
        description: None,
        typ:         ArgType::Int(-3..=7),
        default:     None,
        next:        None,
    };
    assert_eq!(
        parse(&argument, "8")
            .expect_err("outside range")
            .to_string(),
        "invalid value \"8\" for NUMBER: expected an integer from -3 to 7"
    );
    assert!(parse(&argument, "-3").is_ok());
    assert!(parse(&argument, "7").is_ok());
}

#[test]
/// Verify help enumerates complete paths, descriptions, and argument types.
fn help_lists_complete_paths_with_descriptions_and_types() {
    let help = ROOT_CMD.help(None).expect("valid command tree");
    let usages: Vec<_> = help
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with("  "))
        .collect();
    assert_eq!(
        usages,
        [
            "help|? : Display help",
            "quit|exit : Exit the router demo",
            "show : Show router status or an interface",
            "show interface <NAME> : Show an interface",
            "hostname <NAME> : Set the router hostname",
            "interface <NAME> address|addr <PREFIX> : Set an interface IPv4 address and prefix",
            "interface <NAME> mac <MAC> : Set the interface MAC address",
            "interface <NAME> mtu <MTU> : Set the interface MTU",
            "interface <NAME> state <STATE> : Set the interface state",
            "interface <NAME> enabled <ENABLED> : Set whether the interface is enabled",
            "gateway <ADDRESS> : Set the default gateway",
            "dns <SERVERS> : Set DNS servers",
            "services <SERVICES> : Set enabled services",
            "config import <FILE> : Select an existing configuration file",
            "config export <FILE> : Select a new configuration file",
            "config restore-directory <DIRECTORY> : Select an existing backup directory",
            "config backup-directory <DIRECTORY> : Select a new backup directory",
        ]
    );
    assert!(help.lines().all(|line| !line.is_empty()));
    assert!(help.contains("  <NAME> : interface name; text\n"));
    assert!(help.contains(
        "  <ENABLED> : interface enabled; yes or no (also true/false, on/off, enabled/disabled, \
         1/0)\n"
    ));
    assert!(help.contains("  <FILE> : configuration file; an existing file\n"));
    assert!(help.contains("  <FILE> : configuration file; a new file\n"));
    assert!(help.contains("  <DIRECTORY> : backup directory; an existing directory\n"));
    assert!(help.contains("  <DIRECTORY> : backup directory; a new directory\n"));
    assert!(!help.contains("environment root"));
    assert!(!help.contains("CONFIG_ROOT"));
    assert!(!help.contains("BACKUP_ROOT"));
}

#[test]
/// Verify help includes environment values and optional ending branches.
fn help_shows_defaults_eol_and_alternative_paths() {
    let help = EXTRA.help(None).expect("valid command tree");
    assert_eq!(
        help,
        concat!(
            "set <VALUE>\n",
            "  <VALUE> : text\n",
            "set <VALUE> <IP>\n",
            "  <VALUE> : text\n",
            "  <IP> : endpoint; an IPv4 address\n",
            "choice literal\n",
            "choice <text>\n",
            "  <text> : text\n",
        )
    );
}

#[test]
/// Verify help uses the last command description on each path.
fn help_uses_only_the_last_command_description() {
    let tree = Command::Cmd {
        command:     "parent",
        description: Some("Parent description"),
        next:        Some(&[Command::Arg {
            name:        "NUMBER",
            description: None,
            typ:         ArgType::Int(1..=3),
            default:     None,
            next:        Some(&[Command::Cmd {
                command:     "child",
                description: None,
                next:        Some(&[Command::Arg {
                    name:        "TEXT",
                    description: Some("A value"),
                    typ:         ArgType::Text,
                    default:     None,
                    next:        None,
                }]),
            }]),
        }]),
    };
    assert_eq!(
        tree.help(None).expect("valid command tree"),
        concat!(
            "parent <NUMBER> child <TEXT>\n",
            "  <NUMBER> : an integer from 1 to 3\n",
            "  <TEXT> : A value; text\n",
        )
    );
}

#[test]
/// Verify help orders argument descriptions before types and defaults.
fn help_shows_description_before_type_and_environment_values() {
    let tree = Command::Arg {
        name:        "VALUE",
        description: Some("Select a value"),
        typ:         ArgType::Int(1..=3),
        default:     Some("values"),
        next:        None,
    };
    let env = DefaultsEnvironment::from([("values".into(), (true, BTreeSet::from(["2".into()])))]);
    assert_eq!(
        tree.help(Some(&env)).expect("help"),
        "<VALUE>\n  <VALUE> : Select a value; an integer from 1 to 3; allowed: [\"2\"]\n"
    );
    let no_description = Command::Arg {
        name:        "EMPTY",
        description: Some(""),
        typ:         ArgType::Text,
        default:     None,
        next:        None,
    };
    assert_eq!(
        no_description.help(None).expect("help"),
        "<EMPTY>\n  <EMPTY> : text\n"
    );
}

#[test]
/// Verify a default key does not make a nonterminal argument optional.
fn help_does_not_make_nonterminal_defaults_optional() {
    let tree = Command::Cmd {
        command:     "configure",
        description: None,
        next:        Some(&[Command::Arg {
            name:        "MODE",
            description: None,
            typ:         ArgType::OneOf(&["Auto", "Manual"]),
            default:     Some("Auto"),
            next:        Some(&[Command::Arg {
                name:        "NETWORK",
                description: None,
                typ:         ArgType::IpV4Cidr,
                default:     None,
                next:        Some(&[Command::Arg {
                    name:        "MAC",
                    description: None,
                    typ:         ArgType::MAC,
                    default:     None,
                    next:        None,
                }]),
            }]),
        }]),
    };
    let help = tree.help(None).expect("valid command tree");
    assert!(help.starts_with("configure <MODE> <NETWORK> <MAC>\n"));
    assert!(!help.contains("configure\n"));
    assert!(help.contains("one of Auto, Manual"));
    assert!(help.contains("an IPv4 address and prefix length"));
    assert!(help.contains("a MAC address"));
}

#[test]
/// Reject cyclic and invalid command trees while allowing shared subtrees.
fn help_rejects_invalid_trees_and_supports_shared_subtrees() {
    /// Self-referential tree used to detect recursion.
    static CYCLE: [Command; 1] = [Command::Cmd {
        command:     "repeat",
        description: None,
        next:        Some(&CYCLE),
    }];
    assert!(matches!(
        Command::Root(&CYCLE).help(None),
        Err(Error::InvalidTree("cyclic command tree"))
    ));
    let nested_root = Command::Root(&[Command::Root(&[])]);
    assert!(matches!(nested_root.help(None), Err(Error::InvalidTree(_))));
    let duplicate = Command::Root(&[
        Command::Cmd {
            command:     "x",
            description: None,
            next:        None,
        },
        Command::Cmd {
            command:     "x",
            description: None,
            next:        None,
        },
    ]);
    assert!(matches!(duplicate.help(None), Err(Error::InvalidTree(_))));
    let invalid_default = Command::Arg {
        name:        "N",
        description: None,
        typ:         ArgType::Int(1..=3),
        default:     Some("4"),
        next:        None,
    };
    assert!(invalid_default.help(None).is_ok());
    let ambiguous = Command::Root(&[
        Command::Arg {
            name:        "A",
            description: None,
            typ:         ArgType::Text,
            default:     Some("a"),
            next:        None,
        },
        Command::Arg {
            name:        "B",
            description: None,
            typ:         ArgType::Text,
            default:     Some("b"),
            next:        None,
        },
    ]);
    assert!(ambiguous.help(None).is_ok());
    /// Shared terminal subtree used by more than one branch.
    static SHARED: [Command; 1] = [Command::Cmd {
        command:     "end",
        description: None,
        next:        None,
    }];
    /// Alternative branches that reference the same valid subtree.
    static BRANCHES: [Command; 2] = [
        Command::Cmd {
            command:     "one",
            description: None,
            next:        Some(&SHARED),
        },
        Command::Cmd {
            command:     "two",
            description: None,
            next:        Some(&SHARED),
        },
    ];
    let shared = Command::Root(&BRANCHES);
    assert_eq!(
        shared.help(None).expect("shared subtree"),
        "one end\ntwo end\n"
    );
}

#[test]
/// Exercise defaults, end-of-line branches, quoted input, and IPv4 parsing.
fn handles_defaults_eol_quotes_and_ipv4() {
    assert!(matches!(parse(&EXTRA, "set"), Err(Error::MissingInput(_))));
    assert_eq!(
        parse(&EXTRA, r#"set "hello world" 127.0.0.1"#).expect("quoted text"),
        vec![
            ParsedElement::Cmd("set".into()),
            ParsedElement::Text("hello world".into()),
            ParsedElement::IpV4(Ipv4Addr::LOCALHOST),
        ]
    );
    assert_eq!(
        parse(&EXTRA, r"set hello\ world").expect("escaped text")[1],
        ParsedElement::Text("hello world".into())
    );
    assert_eq!(
        parse(&EXTRA, "set ''").expect("empty text")[1],
        ParsedElement::Text(String::new())
    );
    assert!(matches!(
        parse(&EXTRA, "set value 999.0.0.1"),
        Err(Error::InvalidArgument { .. })
    ));
    assert!(matches!(
        parse(&EXTRA, "set 'abc"),
        Err(Error::UnterminatedQuote('\''))
    ));
    assert!(matches!(
        parse(&EXTRA, "set abc\\"),
        Err(Error::TrailingEscape)
    ));
    assert_eq!(
        parse(&EXTRA, "choice literal").expect("literal")[1],
        ParsedElement::Cmd("literal".into())
    );
    assert_eq!(
        parse(&EXTRA, "choice other").expect("argument")[1],
        ParsedElement::Text("other".into())
    );
}

#[test]
/// Verify quoted text preserves spaces and unrelated quote characters.
fn quoted_text_preserves_spaces_and_other_quote_characters() {
    for (input, expected) in [
        (r#"set "hello world" 127.0.0.1"#, "hello world"),
        ("set 'hello world' 127.0.0.1", "hello world"),
        (r#"set "  hello   world  " 127.0.0.1"#, "  hello   world  "),
        (r#"set "it's a message" 127.0.0.1"#, "it's a message"),
        (r#"set 'a "quoted" word' 127.0.0.1"#, r#"a "quoted" word"#),
        (r#"set "" 127.0.0.1"#, ""),
    ] {
        assert_eq!(
            parse(&EXTRA, input).expect("quoted text"),
            vec![
                ParsedElement::Cmd("set".into()),
                ParsedElement::Text(expected.into()),
                ParsedElement::IpV4(Ipv4Addr::LOCALHOST),
            ],
            "{input}"
        );
    }
    assert!(matches!(
        parse(&EXTRA, r#"set "unfinished text"#),
        Err(Error::UnterminatedQuote('"'))
    ));
}

#[test]
/// Verify IPv4 CIDR parsing and prefix validation.
fn parses_cidr() {
    let cidr = Command::Arg {
        name:        "NETWORK",
        description: None,
        typ:         ArgType::IpV4Cidr,
        default:     Some("192.0.2.129/24"),
        next:        None,
    };
    assert_eq!(
        parse(&cidr, "192.0.2.129/24").expect("CIDR"),
        vec![ParsedElement::IpV4Cidr(Ipv4Addr::new(192, 0, 2, 129), 24)]
    );
    for prefix in [0, 32] {
        assert_eq!(
            parse(&cidr, &format!("10.1.2.3/{prefix}")).expect("CIDR boundary"),
            vec![ParsedElement::IpV4Cidr(Ipv4Addr::new(10, 1, 2, 3), prefix)]
        );
    }
    for value in [
        "10.1.2.3",
        "10.1.2.3/",
        "10.1.2.3/33",
        "10.1.2.3/-1",
        "10.1.2.3/+1",
        "10.1.2.3/1/2",
        "256.1.2.3/24",
    ] {
        assert!(
            matches!(parse(&cidr, value), Err(Error::InvalidArgument { .. })),
            "{value}"
        );
    }
}

#[test]
/// Verify declared options supply completions only for missing environment
/// keys.
fn options_complete_from_declared_choices_only_when_environment_entry_is_missing() {
    let values = |arg: &Command, env: Option<&DefaultsEnvironment>, input: &str| {
        TreeCompleter::new(arg, env)
            .complete(input, input.len())
            .suggestions()
            .iter()
            .map(|suggestion| suggestion.value.clone())
            .collect::<Vec<_>>()
    };
    let arg = |typ, default| {
        Command::Arg {
            name: "VALUE",
            description: None,
            typ,
            default,
            next: None,
        }
    };
    let options = arg(ArgType::OneOf(&["up", "down"]), None);
    assert_eq!(values(&options, None, ""), ["up", "down"]);
    assert_eq!(values(&options, None, "U"), ["up"]);

    let with_default = arg(ArgType::OneOf(&["up", "down"]), Some("state"));
    let unrelated =
        DefaultsEnvironment::from([("other".into(), (true, BTreeSet::from(["up".into()])))]);
    assert_eq!(values(&with_default, None, ""), ["up", "down"]);
    assert_eq!(values(&with_default, Some(&unrelated), ""), ["up", "down"]);
    for restricted in [true, false] {
        let env = DefaultsEnvironment::from([(
            "state".into(),
            (restricted, BTreeSet::from(["down".into()])),
        )]);
        assert_eq!(values(&with_default, Some(&env), ""), ["down"]);
        let empty = DefaultsEnvironment::from([("state".into(), (restricted, BTreeSet::new()))]);
        assert!(values(&with_default, Some(&empty), "").is_empty());
    }

    let list = arg(ArgType::AnyOf(&["Auto", "Manual", "Äpfel"]), Some("modes"));
    assert_eq!(values(&list, None, "auto,M"), ["auto,Manual"]);
    assert_eq!(values(&list, Some(&unrelated), "Auto,Ä"), ["Auto,Äpfel"]);
    let env =
        DefaultsEnvironment::from([("modes".into(), (true, BTreeSet::from(["auto".into()])))]);
    assert!(values(&list, Some(&env), "auto,M").is_empty());
    assert_eq!(values(&list, Some(&env), ""), ["auto"]);

    let mut completer = TreeCompleter::new(&ROOT_CMD, None);
    let input = "interface wan0 state ";
    let completion = completer.complete(input, input.len());
    assert_eq!(
        completion
            .suggestions()
            .iter()
            .map(|s| s.value.as_str())
            .collect::<Vec<_>>(),
        ["up", "down"]
    );
    assert_eq!(
        completion.suggestions()[0].span,
        Span::new(input.len(), input.len())
    );
}

#[test]
/// Verify boolean spellings, environment restrictions, and completions.
fn bool_parsing_restrictions_and_completion() {
    let arg = Command::Arg {
        name:        "ENABLED",
        description: None,
        typ:         ArgType::Bool,
        default:     Some("boolean"),
        next:        None,
    };
    for (input, expected) in [
        ("yes", true),
        ("true", true),
        ("on", true),
        ("enabled", true),
        ("1", true),
        ("no", false),
        ("false", false),
        ("off", false),
        ("disabled", false),
        ("0", false),
        ("YeS", true),
        ("ENABLED", true),
        ("Off", false),
    ] {
        assert_eq!(
            super::parse(&arg, input, None).expect("boolean"),
            vec![ParsedElement::Bool(expected)],
            "{input}"
        );
    }
    for input in ["y", "n", "enable", "disable", "2", "", "yesno", "\" yes \""] {
        assert!(super::parse(&arg, input, None).is_err(), "{input}");
    }
    let description = "yes or no (also true/false, on/off, enabled/disabled, 1/0)";
    assert!(arg.help(None).expect("help").contains(description));
    let error = super::parse(&arg, "maybe", None).expect_err("invalid boolean");
    assert!(error.to_string().contains(description));
    let mut completer = TreeCompleter::new(&arg, None);
    assert_eq!(
        completer
            .complete("", 0)
            .suggestions()
            .iter()
            .map(|s| s.value.as_str())
            .collect::<Vec<_>>(),
        ["yes", "no"]
    );
    assert_eq!(completer.complete("Y", 1).suggestions()[0].value, "yes");
    let mut hinter = TreeHinter::new(&arg, None);
    let history = FileBackedHistory::new(4).expect("history");
    assert!(
        hinter
            .handle("", 0, &history, false, "")
            .contains(description)
    );

    let env = DefaultsEnvironment::from([(
        "boolean".into(),
        (true, BTreeSet::from(["ON".into(), "yes".into()])),
    )]);
    for input in ["yes", "TRUE", "on", "enabled", "1"] {
        assert_eq!(
            super::parse(&arg, input, Some(&env)).expect("allowed"),
            vec![ParsedElement::Bool(true)]
        );
    }
    assert!(super::parse(&arg, "no", Some(&env)).is_err());
    let mut completer = TreeCompleter::new(&arg, Some(&env));
    assert_eq!(
        completer
            .complete("", 0)
            .suggestions()
            .iter()
            .map(|s| s.value.as_str())
            .collect::<Vec<_>>(),
        ["yes", "ON"]
    );
    let env = DefaultsEnvironment::from([("boolean".into(), (true, BTreeSet::from(["0".into()])))]);
    assert_eq!(
        super::parse(&arg, "OFF", Some(&env)).expect("allowed"),
        vec![ParsedElement::Bool(false)]
    );
    assert!(super::parse(&arg, "yes", Some(&env)).is_err());
    let mut completer = TreeCompleter::new(&arg, Some(&env));
    assert_eq!(
        completer
            .complete("", 0)
            .suggestions()
            .iter()
            .map(|s| s.value.as_str())
            .collect::<Vec<_>>(),
        ["no", "0"]
    );
    let env = DefaultsEnvironment::from([("boolean".into(), (true, BTreeSet::new()))]);
    assert!(super::parse(&arg, "yes", Some(&env)).is_err());
    assert!(
        TreeCompleter::new(&arg, Some(&env))
            .complete("", 0)
            .suggestions()
            .is_empty()
    );
}

#[test]
/// Verify comma-separated IPv4 and option lists preserve typed members.
fn parses_comma_separated_ipv4_and_option_lists() {
    let addresses = Command::Arg {
        name:        "ADDRESSES",
        description: None,
        typ:         ArgType::IpV4List,
        default:     Some("127.0.0.1,192.0.2.1"),
        next:        None,
    };
    let options = Command::Arg {
        name:        "MODES",
        description: None,
        typ:         ArgType::AnyOf(&["Auto", "Manual", "Äpfel"]),
        default:     Some("AUTO,manual"),
        next:        None,
    };
    let ips = vec![Ipv4Addr::LOCALHOST, Ipv4Addr::new(192, 0, 2, 1)];
    assert_eq!(
        parse(&addresses, r#""127.0.0.1, 192.0.2.1""#).expect("quoted list"),
        vec![ParsedElement::IpV4List(ips)]
    );
    assert_eq!(
        parse(&addresses, "127.0.0.1").expect("single address"),
        vec![ParsedElement::IpV4List(vec![Ipv4Addr::LOCALHOST])]
    );
    assert_eq!(
        parse(&options, r#""aUto, äPFEL,auto""#).expect("option list"),
        vec![ParsedElement::OptionList(vec!["Auto", "Äpfel", "Auto"])]
    );
    assert_eq!(
        parse(&options, "manual").expect("single option"),
        vec![ParsedElement::OptionList(vec!["Manual"])]
    );
    for value in [
        "''",
        ",",
        "127.0.0.1,",
        ",127.0.0.1",
        "127.0.0.1,,192.0.2.1",
        "127.0.0.1,999.0.0.1",
    ] {
        assert!(
            matches!(parse(&addresses, value), Err(Error::InvalidArgument { .. })),
            "{value}"
        );
    }
    for value in ["''", ",", "Auto,", ",Auto", "Auto,,Manual", "Auto,invalid"] {
        assert!(
            matches!(parse(&options, value), Err(Error::InvalidArgument { .. })),
            "{value}"
        );
    }
    assert!(ArgType::AnyOf(&[""]).parse("").is_none());
    assert!(ArgType::AnyOf(&[]).parse("Auto").is_none());
    assert!(
        addresses
            .help(None)
            .expect("help")
            .contains("comma-separated IPv4 addresses")
    );
    assert!(
        options
            .help(None)
            .expect("help")
            .contains("comma-separated options from Auto, Manual, Äpfel")
    );
    let history = FileBackedHistory::new(4).expect("history");
    assert!(
        TreeHinter::new(&options, None)
            .handle("", 0, &history, false, "")
            .contains("comma-separated options")
    );
}

#[test]
/// Reject repeated IPv4 addresses while retaining input order and valid
/// completions.
fn ipv4_lists_reject_duplicates() {
    let arg = Command::Arg {
        name:        "IPS",
        description: None,
        typ:         ArgType::IpV4List,
        default:     Some("ips"),
        next:        None,
    };
    for restricted in [false, true] {
        let env = DefaultsEnvironment::from([(
            "ips".into(),
            (
                restricted,
                BTreeSet::from(["192.0.2.1".into(), "192.0.2.2".into()]),
            ),
        )]);
        for value in [
            "192.0.2.1,192.0.2.1",
            r#""192.0.2.1, 192.0.2.2, 192.0.2.1""#,
        ] {
            let error = super::parse(&arg, value, Some(&env)).expect_err("duplicate address");
            assert!(matches!(error, Error::InvalidArgument { .. }));
            assert!(error.to_string().contains("without duplicates"));
        }
        assert_eq!(
            super::parse(&arg, "192.0.2.2,192.0.2.1", Some(&env)).expect("distinct addresses"),
            vec![ParsedElement::IpV4List(vec![
                Ipv4Addr::new(192, 0, 2, 2),
                Ipv4Addr::new(192, 0, 2, 1),
            ])]
        );
        let prefix = "192.0.2.1,";
        let mut completer = TreeCompleter::new(&arg, Some(&env));
        let result = completer.complete(prefix, prefix.len());
        let suggestions: Vec<_> = result
            .suggestions()
            .iter()
            .map(|s| s.value.as_str())
            .collect();
        assert_eq!(suggestions, ["192.0.2.1,192.0.2.2"]);
    }
}

#[test]
/// Verify list defaults are type-checked and ambiguous branches are rejected.
fn list_defaults_are_validated_and_list_branches_remain_ambiguous() {
    for typ in [ArgType::IpV4List, ArgType::AnyOf(&["valid"])] {
        let argument = Command::Arg {
            name: "LIST",
            description: None,
            typ,
            default: Some("invalid,"),
            next: None,
        };
        assert!(matches!(parse(&argument, ""), Err(Error::MissingInput(_))));
        assert!(argument.help(None).is_ok());
    }
    let alternatives = Command::Root(&[
        Command::Arg {
            name:        "LIST",
            description: None,
            typ:         ArgType::IpV4List,
            default:     None,
            next:        None,
        },
        Command::Arg {
            name:        "TEXT",
            description: None,
            typ:         ArgType::Text,
            default:     None,
            next:        None,
        },
    ]);
    assert!(matches!(
        parse(&alternatives, "127.0.0.1,192.0.2.1"),
        Err(Error::AmbiguousArgument(_))
    ));
}

#[test]
/// Verify MAC addresses and option values are parsed and validated.
fn parses_mac_and_options() {
    let mac = Command::Arg {
        name:        "MAC",
        description: None,
        typ:         ArgType::MAC,
        default:     Some("00:1a:2B:3c:4D:ff"),
        next:        None,
    };
    let options = Command::Arg {
        name:        "MODE",
        description: None,
        typ:         ArgType::OneOf(&["Auto", "Manual", "Äpfel"]),
        default:     Some("aUtO"),
        next:        None,
    };
    let expected = vec![ParsedElement::MAC([0, 0x1a, 0x2b, 0x3c, 0x4d, 0xff])];
    assert_eq!(parse(&mac, "00:1A:2b:3C:4d:FF").expect("MAC"), expected);
    for value in [
        "00:1a:2b:3c:4d",
        "00:1a:2b:3c:4d:ff:00",
        "0:1a:2b:3c:4d:ff",
        "00:1a:2b:3c:4d:fg",
        "00-1a-2b-3c-4d-ff",
        "001a2b3c4dff",
    ] {
        assert!(
            matches!(parse(&mac, value), Err(Error::InvalidArgument { .. })),
            "{value}"
        );
    }

    assert_eq!(
        parse(&options, "mAnUaL").expect("option"),
        vec![ParsedElement::Option("Manual")]
    );
    assert_eq!(
        parse(&options, "äPFEL").expect("Unicode option"),
        vec![ParsedElement::Option("Äpfel")]
    );
    assert!(matches!(
        parse(&options, "automatic"),
        Err(Error::InvalidArgument { .. })
    ));
    assert!(ArgType::OneOf(&[]).parse("").is_none());
}

#[test]
/// Reject invalid typed defaults and ambiguous typed arguments.
fn rejects_invalid_typed_defaults_and_ambiguous_typed_arguments() {
    for typ in [ArgType::IpV4Cidr, ArgType::MAC, ArgType::OneOf(&["valid"])] {
        let node = Command::Arg {
            name: "VALUE",
            description: None,
            typ,
            default: Some("invalid"),
            next: None,
        };
        assert!(matches!(parse(&node, ""), Err(Error::MissingInput(_))));
    }
    let alternatives = Command::Root(&[
        Command::Arg {
            name:        "ADDRESS",
            description: None,
            typ:         ArgType::IpV4Cidr,
            default:     None,
            next:        None,
        },
        Command::Arg {
            name:        "TEXT",
            description: None,
            typ:         ArgType::Text,
            default:     None,
            next:        None,
        },
    ]);
    assert!(matches!(
        parse(&alternatives, "192.0.2.1/24"),
        Err(Error::AmbiguousArgument(_))
    ));
}

#[test]
/// Verify a typed argument advances parsing to subsequent commands.
fn typed_arguments_navigate_to_following_commands() {
    let root = Command::Root(&[Command::Arg {
        name:        "MODE",
        description: None,
        typ:         ArgType::OneOf(&["Auto", "Manual"]),
        default:     None,
        next:        Some(&[Command::Cmd {
            command:     "apply",
            description: None,
            next:        None,
        }]),
    }]);
    assert_eq!(
        parse(&root, "aUtO apply").expect("typed argument followed by command"),
        vec![
            ParsedElement::Option("Auto"),
            ParsedElement::Cmd("apply".into()),
        ]
    );
    let mut completer = TreeCompleter::new(&root, None);
    assert_eq!(
        completer.complete("aUtO ap", 7).suggestions()[0].value,
        "apply"
    );
    let history = FileBackedHistory::new(4).expect("history");
    let hint = TreeHinter::new(&root, None).handle("", 0, &history, false, "");
    assert!(hint.contains("one of Auto, Manual"));
}

#[test]
/// Verify environment keys do not implicitly supply missing arguments.
fn environment_keys_do_not_supply_arguments() {
    /// Self-referential argument tree used to exercise missing-input handling.
    static CYCLE: [Command; 1] = [Command::Arg {
        name:        "cycle",
        description: None,
        typ:         ArgType::Text,
        default:     Some("value"),
        next:        Some(&CYCLE),
    }];
    let ambiguous = Command::Root(&[
        Command::Arg {
            name:        "A",
            description: None,
            typ:         ArgType::Text,
            default:     Some("a"),
            next:        None,
        },
        Command::Arg {
            name:        "B",
            description: None,
            typ:         ArgType::Text,
            default:     Some("b"),
            next:        None,
        },
    ]);
    assert!(matches!(parse(&ambiguous, ""), Err(Error::MissingInput(_))));
    assert!(matches!(
        parse(&ambiguous, "x"),
        Err(Error::AmbiguousArgument(_))
    ));
    let invalid = Command::Arg {
        name:        "N",
        description: None,
        typ:         ArgType::Int(1..=3),
        default:     Some("4"),
        next:        None,
    };
    assert!(matches!(parse(&invalid, ""), Err(Error::MissingInput(_))));
    assert!(matches!(
        parse(&Command::Root(&CYCLE), ""),
        Err(Error::MissingInput(_))
    ));
}

#[test]
/// Verify environment restrictions do not bypass argument type validation.
fn environment_enforces_restrictions_and_preserves_type_rules() {
    let arg = Command::Arg {
        name:        "NUMBER",
        description: None,
        typ:         ArgType::Int(1..=5),
        default:     Some("numbers"),
        next:        None,
    };
    let mut env = DefaultsEnvironment::from([(
        "numbers".into(),
        (true, BTreeSet::from(["2".into(), "8".into()])),
    )]);
    assert_eq!(
        super::parse(&arg, "02", Some(&env)).expect("typed equivalence"),
        vec![ParsedElement::Int(2)]
    );
    assert!(matches!(
        super::parse(&arg, "3", Some(&env)),
        Err(Error::InvalidArgument { .. })
    ));
    assert!(matches!(
        super::parse(&arg, "8", Some(&env)),
        Err(Error::InvalidArgument { .. })
    ));
    assert!(matches!(
        super::parse(&arg, "", Some(&env)),
        Err(Error::MissingInput(_))
    ));
    env.insert("numbers".into(), (false, BTreeSet::from(["2".into()])));
    assert!(super::parse(&arg, "3", Some(&env)).is_ok());
    assert!(super::parse(&arg, "8", Some(&env)).is_err());
    env.insert("numbers".into(), (true, BTreeSet::from([])));
    assert!(super::parse(&arg, "2", Some(&env)).is_err());
    env.clear();
    assert!(super::parse(&arg, "3", Some(&env)).is_ok());
    assert!(super::parse(&arg, "3", None).is_ok());
    assert!(!arg.help(Some(&env)).expect("help").contains("numbers"));
}

#[test]
/// Verify restricted lists and options use typed, case-insensitive matching.
fn environment_restricts_list_members_and_case_insensitive_options() {
    let ips = Command::Arg {
        name:        "IPS",
        description: None,
        typ:         ArgType::IpV4List,
        default:     Some("ips"),
        next:        None,
    };
    let modes = Command::Arg {
        name:        "MODES",
        description: None,
        typ:         ArgType::AnyOf(&["Auto", "Manual", "Äpfel"]),
        default:     Some("modes"),
        next:        None,
    };
    let env = DefaultsEnvironment::from([
        (
            "ips".into(),
            (
                true,
                BTreeSet::from(["192.0.2.1".into(), "127.0.0.1".into()]),
            ),
        ),
        (
            "modes".into(),
            (true, BTreeSet::from(["auto".into(), "ÄPFEL".into()])),
        ),
    ]);
    assert!(super::parse(&ips, "127.0.0.1,192.0.2.1", Some(&env)).is_ok());
    assert!(super::parse(&ips, "127.0.0.1,192.0.2.2", Some(&env)).is_err());
    assert_eq!(
        super::parse(&modes, "AUTO,äpfel,auto", Some(&env)).expect("valid options"),
        vec![ParsedElement::OptionList(vec!["Auto", "Äpfel", "Auto"])]
    );
    assert!(super::parse(&modes, "auto,manual", Some(&env)).is_err());
    assert!(super::parse(&modes, "auto,unknown", Some(&env)).is_err());
}

#[test]
/// Verify restricted scalar values are compared using their parsed types.
fn environment_uses_typed_matching_for_each_scalar_type() {
    let cases = [
        (ArgType::Text, "hello", "hello", "Hello"),
        (ArgType::IpV4, "192.0.2.1", "192.0.2.1", "192.0.2.2"),
        (
            ArgType::IpV4Cidr,
            "192.0.2.1/24",
            "192.0.2.1/24",
            "192.0.2.1/25",
        ),
        (
            ArgType::MAC,
            "00:aa:bb:cc:dd:ee",
            "00:AA:BB:CC:DD:EE",
            "00:aa:bb:cc:dd:ef",
        ),
        (
            ArgType::OneOf(&["Auto", "Manual"]),
            "AUTO",
            "auto",
            "manual",
        ),
    ];
    for (typ, listed, valid, invalid) in cases {
        let arg = Command::Arg {
            name: "VALUE",
            description: None,
            typ,
            default: Some("key"),
            next: None,
        };
        let env =
            DefaultsEnvironment::from([("key".into(), (true, BTreeSet::from([listed.into()])))]);
        assert!(super::parse(&arg, valid, Some(&env)).is_ok(), "{valid}");
        assert!(
            matches!(
                super::parse(&arg, invalid, Some(&env)),
                Err(Error::InvalidArgument { .. })
            ),
            "{invalid}"
        );
    }
}

#[test]
/// Verify restrictions can disambiguate sibling argument alternatives.
fn restrictions_disambiguate_sibling_arguments() {
    let tree = Command::Root(&[
        Command::Arg {
            name:        "A",
            description: None,
            typ:         ArgType::Text,
            default:     Some("a"),
            next:        None,
        },
        Command::Arg {
            name:        "B",
            description: None,
            typ:         ArgType::Text,
            default:     Some("b"),
            next:        None,
        },
    ]);
    let env = DefaultsEnvironment::from([
        ("a".into(), (true, BTreeSet::from(["alpha".into()]))),
        ("b".into(), (true, BTreeSet::from(["beta".into()]))),
    ]);
    assert!(super::parse(&tree, "alpha", Some(&env)).is_ok());
    assert!(super::parse(&tree, "beta", Some(&env)).is_ok());
    assert!(matches!(
        super::parse(&tree, "gamma", Some(&env)),
        Err(Error::UnexpectedInput(_))
    ));
    assert!(matches!(
        super::parse(&tree, "alpha", None),
        Err(Error::AmbiguousArgument(_))
    ));
}

#[test]
/// Verify environment entries affect completion, hints, help, and selection.
fn environment_drives_completion_hints_help_and_branch_selection() {
    let tree = Command::Cmd {
        command:     "set",
        description: None,
        next:        Some(&[Command::Arg {
            name:        "VALUE",
            description: None,
            typ:         ArgType::Text,
            default:     Some("values"),
            next:        Some(&[Command::Cmd {
                command:     "apply",
                description: None,
                next:        None,
            }]),
        }]),
    };
    let mut env = DefaultsEnvironment::from([(
        "values".into(),
        (
            true,
            BTreeSet::from(["hello world".into(), "second".into()]),
        ),
    )]);
    let help = tree.help(Some(&env)).expect("help");
    assert!(help.contains("allowed: [\"hello world\", \"second\"]"));
    let history = FileBackedHistory::new(4).expect("history");
    let mut hinter = TreeHinter::new(&tree, Some(&env));
    assert!(
        hinter
            .handle("set ", 4, &history, false, "")
            .contains("allowed: [\"hello world\", \"second\"]")
    );
    let mut completer = TreeCompleter::new(&tree, Some(&env));
    let completion = completer.complete("set hel", 7);
    assert_eq!(completion.suggestions()[0].value, r"hello\ world");
    assert!(super::parse(&tree, r"set hello\ world apply", Some(&env)).is_ok());
    assert_eq!(
        completer.complete(r"set hello\ world ap", 19).suggestions()[0].value,
        "apply"
    );
    assert!(
        completer
            .complete("set other ap", 12)
            .suggestions()
            .is_empty()
    );
    env.insert(
        "values".into(),
        (false, BTreeSet::from(["hello world".into()])),
    );
    assert!(
        tree.help(Some(&env))
            .expect("help")
            .contains("suggested: [\"hello world\"]")
    );
    assert!(super::parse(&tree, "set other apply", Some(&env)).is_ok());

    let list = Command::Arg {
        name:        "MODE",
        description: None,
        typ:         ArgType::AnyOf(&["Auto", "Manual"]),
        default:     Some("modes"),
        next:        None,
    };
    let env = DefaultsEnvironment::from([(
        "modes".into(),
        (true, BTreeSet::from(["Auto".into(), "Manual".into()])),
    )]);
    let mut completer = TreeCompleter::new(&list, Some(&env));
    assert_eq!(
        completer.complete("Auto,ma", 7).suggestions()[0].value,
        "Auto,Manual"
    );
}

#[test]
/// Verify live editor completion and hints reflect environment updates.
fn editor_completion_and_hints_follow_updated_environment() {
    let arg = Command::Arg {
        name:        "VALUE",
        description: None,
        typ:         ArgType::Text,
        default:     Some("key"),
        next:        None,
    };
    let repl = Repl::new(&arg, None).expect("repl");
    let mut completer = TreeCompleter::with_shared(&arg, Arc::clone(&repl.environment));
    let mut hinter = TreeHinter::with_shared(&arg, Arc::clone(&repl.environment));
    let history = FileBackedHistory::new(4).expect("history");
    assert!(completer.complete("", 0).suggestions().is_empty());
    *repl.environment.write().expect("lock") = Some(DefaultsEnvironment::from([(
        "key".into(),
        (true, BTreeSet::from(["first".into()])),
    )]));
    assert_eq!(completer.complete("", 0).suggestions()[0].value, "first");
    assert!(hinter.handle("", 0, &history, false, "").contains("first"));
    *repl.environment.write().expect("lock") = Some(DefaultsEnvironment::from([(
        "key".into(),
        (false, BTreeSet::from(["second".into()])),
    )]));
    assert_eq!(completer.complete("", 0).suggestions()[0].value, "second");
    assert!(hinter.handle("", 0, &history, false, "").contains("second"));
    *repl.environment.write().expect("lock") = None;
    assert!(completer.complete("", 0).suggestions().is_empty());
    assert!(!hinter.handle("", 0, &history, false, "").contains("second"));
}

#[test]
/// Verify completion follows the current tree position and replaces whole
/// tokens.
fn completes_only_at_current_tree_position_and_replaces_whole_token() {
    let mut completer = TreeCompleter::new(&ROOT_CMD, None);
    let suggestions = completer.complete("config ex", 9);
    let suggestions = suggestions.suggestions();
    assert_eq!(
        suggestions
            .iter()
            .map(|s| s.value.as_str())
            .collect::<Vec<_>>(),
        ["export"]
    );
    assert_eq!(suggestions[0].span, Span::new(7, 9));
    assert!(suggestions[0].description.is_some());
    let middle = completer.complete("config exXX trailing", 9);
    assert_eq!(middle.suggestions()[0].span, Span::new(7, 11));
    assert!(!middle.suggestions()[0].append_whitespace);
    assert!(completer.complete("gateway ", 8).suggestions().is_empty());
    assert!(completer.complete("invalid ", 8).suggestions().is_empty());
    assert!(completer.complete("é", 1).suggestions().is_empty());
    let quoted = TreeCompleter::new(&EXTRA, None).complete("choice 'li teral' ", 10);
    assert_eq!(quoted.suggestions()[0].span, Span::new(7, 17));
}

#[test]
/// Verify hints display context but insert only literal command suffixes.
fn hinter_displays_information_but_inserts_only_literal_suffixes() {
    let history = FileBackedHistory::new(4).expect("history");
    let mut hinter = TreeHinter::new(&ROOT_CMD, None);
    assert_eq!(hinter.handle("qui", 3, &history, false, ""), "t");
    assert_eq!(hinter.complete_hint(), "t");
    let hint = hinter.handle("gateway ", 8, &history, false, "");
    assert!(hint.contains("<ADDRESS>"));
    assert_eq!(hinter.complete_hint(), "");
    assert_eq!(hinter.handle("gateway", 3, &history, false, ""), "");
    assert_eq!(hinter.handle("config ex", 9, &history, false, ""), "port");
    assert_eq!(hinter.complete_hint(), "port");
}

#[test]
/// Verify an empty prompt hints only at root help, when available.
fn empty_command_prompt_only_hints_at_root_help() {
    let history = FileBackedHistory::new(4).expect("history");
    let mut hinter = TreeHinter::new(&ROOT_CMD, None);
    assert_eq!(
        hinter.handle("", 0, &history, false, ""),
        "  help|?: Display help"
    );
    assert_eq!(hinter.complete_hint(), "");
    assert_eq!(
        hinter.handle("  ", 2, &history, false, ""),
        "  help|?: Display help"
    );
    let completion = TreeCompleter::new(&ROOT_CMD, None).complete("", 0);
    assert!(
        completion
            .suggestions()
            .iter()
            .any(|item| item.value == "gateway")
    );

    let without_help = Command::Root(&[
        Command::Cmd {
            command:     "show",
            description: None,
            next:        None,
        },
        Command::Cmd {
            command:     "quit",
            description: None,
            next:        None,
        },
    ]);
    let mut hinter = TreeHinter::new(&without_help, None);
    assert_eq!(hinter.handle("", 0, &history, false, ""), "");
    assert_eq!(hinter.handle("sh", 2, &history, false, ""), "ow");
    assert_eq!(hinter.complete_hint(), "ow");
    assert_eq!(hinter.handle("", 0, &history, false, ""), "");
    assert_eq!(hinter.complete_hint(), "");

    let single_help = Command::Root(&[Command::Cmd {
        command:     "help",
        description: None,
        next:        None,
    }]);
    let mut hinter = TreeHinter::new(&single_help, None);
    assert_eq!(hinter.handle("", 0, &history, false, ""), "  help");
    assert_eq!(hinter.complete_hint(), "");
    assert_eq!(hinter.handle("h", 1, &history, false, ""), "elp");
}

#[test]
/// Verify completion treats whitespace inside an unfinished quote as token
/// content.
fn completion_respects_whitespace_inside_unclosed_quotes() {
    let mut completer = TreeCompleter::new(&EXTRA, None);
    assert!(
        completer
            .complete("set 'hello ", 11)
            .suggestions()
            .is_empty()
    );
    let hint = TreeHinter::new(&EXTRA, None).handle(
        "set 'hello ",
        11,
        &FileBackedHistory::new(4).expect("history"),
        false,
        "",
    );
    assert!(hint.contains("<VALUE>"));
}
