use crate::{ArgType, DefaultsEnvironment, ParsedElement, parser::lookup};
use reedline::Suggestion;
use std::{
    fs,
    path::{Path, PathBuf},
};

impl ArgType {
    /// Return the root environment key for a path selector.
    fn path_key(&self) -> Option<&'static str> {
        match self {
            Self::ExistingFile(key, _)
            | Self::NewFile(key, _)
            | Self::ExistingDirectory(key)
            | Self::NewDirectory(key) => Some(*key),
            _ => None,
        }
    }

    /// Indicate whether the argument is a filesystem path selector.
    pub(crate) fn is_path(&self) -> bool { self.path_key().is_some() }

    /// Indicate whether a file selector forbids subdirectory navigation.
    fn is_flat_file(&self) -> bool {
        matches!(self, Self::ExistingFile(_, false) | Self::NewFile(_, false))
    }

    /// Validate a path against its configured root and required object type.
    ///
    /// Returns a canonical absolute or root-relative path, or a description
    /// of the configuration, containment, or filesystem validation failure.
    pub(crate) fn parse_path(
        &self,
        value: &str,
        environment: Option<&DefaultsEnvironment>,
    ) -> std::result::Result<ParsedElement, String> {
        let Some(key) = self.path_key() else {
            return Err("this argument is not a path selector".into());
        };
        let (absolute, values) = lookup(Some(key), environment)
            .ok_or_else(|| format!("defaults environment key {key:?} is missing"))?;
        if values.len() != 1 {
            return Err(format!(
                "defaults environment key {key:?} must contain exactly one root directory"
            ));
        }
        let root_value = values.first().expect("exactly one root directory");
        let root = fs::canonicalize(root_value)
            .map_err(|error| format!("root directory {root_value:?} is invalid: {error}"))?;
        if !root.is_dir() {
            return Err(format!("root path {root_value:?} is not a directory"));
        }

        // A standalone parent token is a special way to select the root,
        // not an instruction to traverse above it.
        if value == ".." {
            return match self {
                Self::ExistingDirectory(_) => path_result(&root, &root, *absolute),
                _ => Err(".. is only available for existing directory selectors".into()),
            };
        }

        if value.is_empty()
            || value.contains('\\')
            || value.bytes().any(|byte| {
                !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'/'))
            })
        {
            return Err(
                "path may contain only ASCII letters, digits, underscores, hyphens, dots, and '/' \
                 separators"
                    .into(),
            );
        }

        let relative = !value.starts_with('/');
        let components: Vec<&str> = if relative {
            value.split('/').collect()
        } else {
            value.trim_start_matches('/').split('/').collect()
        };
        if components.iter().any(|component| component.is_empty())
            || components
                .iter()
                .any(|component| matches!(*component, "." | ".."))
            || components
                .iter()
                .any(|component| component.starts_with('.'))
        {
            return Err(
                "path must not contain empty components, '.', '..', or hidden components".into(),
            );
        }

        let candidate = if relative {
            let mut candidate = root.clone();
            for component in components {
                candidate.push(component);
            }
            candidate
        } else {
            PathBuf::from(value)
        };

        // Check the entered parent before resolving symlinks: a nested alias
        // pointing back to the root must not enable subdirectory navigation.
        if self.is_flat_file()
            && !candidate
                .parent()
                .is_some_and(|parent| is_root_path(parent, &root, root_value))
        {
            return Err("subdirectories are not allowed for this file selector".into());
        }

        match self {
            Self::ExistingFile(..) => {
                let resolved = fs::canonicalize(&candidate)
                    .map_err(|error| format!("cannot resolve file path {value:?}: {error}"))?;
                if !resolved.starts_with(&root) {
                    return Err(format!("path {value:?} is outside the configured root"));
                }
                if !resolved.is_file() {
                    return Err(format!("path {value:?} is not a file"));
                }
                // Also reject root-level links whose targets are nested files.
                if self.is_flat_file() && resolved.parent() != Some(root.as_path()) {
                    return Err("subdirectories are not allowed for this file selector".into());
                }
                path_result(&root, &resolved, *absolute)
            },
            Self::ExistingDirectory(_) => {
                let resolved = fs::canonicalize(&candidate)
                    .map_err(|error| format!("cannot resolve directory path {value:?}: {error}"))?;
                if !resolved.starts_with(&root) {
                    return Err(format!("path {value:?} is outside the configured root"));
                }
                if !resolved.is_dir() {
                    return Err(format!("path {value:?} is not a directory"));
                }
                path_result(&root, &resolved, *absolute)
            },
            Self::NewFile(..) | Self::NewDirectory(_) => {
                // The target does not exist yet, so canonicalize its existing
                // parent instead of the full candidate.
                let parent = candidate
                    .parent()
                    .ok_or_else(|| format!("new path {value:?} has no parent directory"))?;
                let parent_resolved = fs::canonicalize(parent).map_err(|error| {
                    format!("cannot resolve parent directory for {value:?}: {error}")
                })?;
                if !parent_resolved.starts_with(&root) || !parent_resolved.is_dir() {
                    return Err(format!(
                        "parent directory for {value:?} is outside the root or is not a directory"
                    ));
                }
                let name = candidate
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| format!("new path {value:?} has no final component"))?;
                if name.is_empty() || name.starts_with('.') || matches!(name, "." | "..") {
                    return Err(format!("invalid final path component {name:?}"));
                }
                // Count dangling symlinks as existing names too.
                match fs::symlink_metadata(&candidate) {
                    Ok(_) => {
                        return Err(format!(
                            "path {value:?} already exists; a new {} is required",
                            if matches!(self, Self::NewFile(_, _)) {
                                "file"
                            } else {
                                "directory"
                            }
                        ));
                    },
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
                    Err(error) => {
                        return Err(format!("cannot inspect new path {value:?}: {error}"));
                    },
                }
                let resolved = parent_resolved.join(name);
                path_result(&root, &resolved, *absolute)
            },
            _ => unreachable!(),
        }
    }
}

/// Check whether a parent path denotes the canonical or configured root
/// spelling.
fn is_root_path(path: &Path, root: &Path, root_value: &str) -> bool {
    // Accept either the canonical spelling or the configured root spelling,
    // without canonicalizing arbitrary nested paths back to the root.
    let configured = Path::new(root_value);
    path == root
        || if configured.is_absolute() {
            path == configured
        } else {
            std::env::current_dir().is_ok_and(|cwd| path == cwd.join(configured))
        }
}

/// Convert a resolved path to the configured absolute or root-relative result.
fn path_result(
    root: &std::path::Path,
    resolved: &std::path::Path,
    absolute: bool,
) -> std::result::Result<ParsedElement, String> {
    if !resolved.starts_with(root) {
        return Err("path is outside the configured root".into());
    }
    let path = if absolute {
        resolved
    } else {
        resolved
            .strip_prefix(root)
            .map_err(|_| "path is outside the configured root".to_string())?
    };
    Ok(ParsedElement::Path(path.to_string_lossy().into_owned()))
}

/// Generate visible path suggestions under the root for a partial input.
///
/// Returns `None` if the root or current directory cannot be resolved.
pub(crate) fn path_completion_candidates(
    typ: &ArgType,
    prefix: &str,
    environment: Option<&DefaultsEnvironment>,
) -> Option<Vec<Suggestion>> {
    let key = typ.path_key()?;
    let (_, values) = lookup(Some(key), environment)?;
    if values.len() != 1 {
        return None;
    }
    let root_value = values.first()?;
    let root = fs::canonicalize(root_value).ok()?.to_path_buf();
    if !root.is_dir() {
        return None;
    }

    // Keep the user's spelling for replacement text; resolve the directory
    // separately below for containment and filesystem lookup.
    let absolute = prefix.starts_with('/');
    let (parent_text, partial) = if prefix.ends_with('/') {
        (prefix, "")
    } else if let Some((parent, partial)) = prefix.rsplit_once('/') {
        (if parent.is_empty() { "/" } else { parent }, partial)
    } else {
        ("", prefix)
    };
    if partial.starts_with('.') {
        return Some(Vec::new());
    }

    let base = if prefix.ends_with('/') {
        if absolute {
            PathBuf::from(prefix)
        } else {
            let mut base = root.clone();
            for component in prefix.trim_end_matches('/').split('/') {
                if !component.is_empty() {
                    base.push(component);
                }
            }
            base
        }
    } else if prefix.is_empty() {
        root.clone()
    } else {
        let mut base = if absolute {
            PathBuf::from(parent_text)
        } else if parent_text.is_empty() {
            root.clone()
        } else {
            let mut base = root.clone();
            for component in parent_text.split('/') {
                if !component.is_empty() {
                    base.push(component);
                }
            }
            base
        };
        if absolute && parent_text == "/" {
            base = PathBuf::from("/");
        }
        base
    };

    if typ.is_flat_file() && !is_root_path(&base, &root, root_value) {
        return Some(Vec::new());
    }
    let base = fs::canonicalize(&base).ok()?;
    if !base.starts_with(&root) || !base.is_dir() {
        return None;
    }

    let mut suggestions = Vec::new();
    if base != root && partial.is_empty() {
        // The completer replaces the whole token. Display `..`, but insert the
        // textual parent path, never a literal traversal component.
        let current = prefix.trim_end_matches('/');
        let parent = match current.rsplit_once('/') {
            Some(("", _)) => "/".to_string(),
            Some((parent, _)) => format!("{parent}/"),
            None => String::new(),
        };
        let parent_path = if absolute {
            PathBuf::from(&parent)
        } else {
            root.join(&parent)
        };
        if fs::canonicalize(parent_path)
            .ok()
            .is_some_and(|path| path.starts_with(&root))
        {
            suggestions.push(Suggestion {
                value: parent,
                display_override: Some("..".into()),
                append_whitespace: false,
                ..Suggestion::default()
            });
        }
    }

    let entries = fs::read_dir(&base).ok()?;
    for entry in entries.flatten() {
        let Ok(file_name) = entry.file_name().into_string() else {
            continue;
        };
        if file_name.starts_with('.')
            || !file_name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
            || !file_name.starts_with(partial)
        {
            continue;
        }
        let is_dir = entry.path().is_dir();
        let is_file = entry.path().is_file();
        // New names are typed freely, so only directories are candidates for
        // navigating toward an existing parent.
        let include = match typ {
            ArgType::ExistingFile(_, allow_subdirectories) => {
                (is_dir && *allow_subdirectories)
                    || (is_file
                        && (*allow_subdirectories
                            || fs::canonicalize(entry.path())
                                .is_ok_and(|path| path.parent() == Some(root.as_path()))))
            },
            ArgType::ExistingDirectory(_) => is_dir,
            ArgType::NewFile(_, allow_subdirectories) => is_dir && *allow_subdirectories,
            ArgType::NewDirectory(_) => is_dir,
            _ => false,
        };
        if !include {
            continue;
        }
        let value = if parent_text.is_empty() {
            file_name.clone()
        } else if absolute && parent_text == "/" {
            format!("/{file_name}")
        } else {
            format!("{}/{}", parent_text.trim_end_matches('/'), file_name)
        };
        suggestions.push(Suggestion {
            value,
            display_override: Some(file_name),
            append_whitespace: !is_dir,
            ..Suggestion::default()
        });
    }
    Some(suggestions)
}
