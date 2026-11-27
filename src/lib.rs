//! Tree-driven command parsing and interactive line editing.
//!
//! Define a [`Command`] tree and use [`parse`] for non-interactive parsing or
//! [`Repl`] for interactive input, completion, hints, and history. Commands
//! accept unambiguous shortcuts; optional [`DefaultsEnvironment`] entries
//! provide suggestions, restrictions, and path roots.

//! Comma-separated lists are returned as typed vectors:
//!
//! ```
//! use pakr_repl::{ArgType, Command, ParsedElement, parse};
//! use std::net::Ipv4Addr;
//!
//! let addresses = Command::Arg {
//!     name:        "ADDRESSES",
//!     description: None,
//!     typ:         ArgType::IpV4List,
//!     default:     None,
//!     next:        None,
//! };
//! assert_eq!(
//!     parse(&addresses, "192.0.2.1,192.0.2.2", None)?,
//!     vec![ParsedElement::IpV4List(vec![
//!         Ipv4Addr::new(192, 0, 2, 1),
//!         Ipv4Addr::new(192, 0, 2, 2),
//!     ])],
//! );
//! # Ok::<(), pakr_repl::Error>(())
//! ```
//!
//! Quoted text is returned without the surrounding quotes:
//!
//! ```
//! use pakr_repl::{ArgType, Command, ParsedElement, parse};
//!
//! let text = Command::Arg {
//!     name:        "MESSAGE",
//!     description: None,
//!     typ:         ArgType::Text,
//!     default:     None,
//!     next:        None,
//! };
//! assert_eq!(
//!     parse(&text, r#""hello world""#, None)?,
//!     vec![ParsedElement::Text("hello world".into())],
//! );
//! # Ok::<(), pakr_repl::Error>(())
//! ```

/// Command-tree completion and hint generation for Reedline.
mod completion;
/// Public command, argument, result, and environment types.
mod model;
/// Tokenization, command selection, parsing, and help generation.
mod parser;
/// Filesystem path validation and completion.
mod paths;
/// Interactive editor and environment management.
mod repl;

pub use model::{
    ArgType, Command, DefaultsEnvironment, Error, ParsedCommand, ParsedElement, Result,
};
pub use parser::parse;
pub use repl::{EnvironmentEntry, Repl};

#[cfg(test)]
/// Unit tests for command parsing and interactive editor behavior.
mod tests;
