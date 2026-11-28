use pakr_repl::{
    ArgType,
    Command::{self, Alias, Arg, Cmd, EOL, Root},
    Error, ParsedCommand, ParsedElement, Repl,
};
use std::{
    io::{self, Write},
    path::Path,
};

include!("../sample_code/menu.rs");

/// Run the interactive command loop until `quit` or end of input.
///
/// Parsed commands are printed, `help` displays the command tree, and invalid
/// input is reported without ending the session. Ctrl-C cancels the current
/// input; editor and command-tree errors are returned to the caller. Router
/// commands only print their parsed representation and do not change anything.
/// File selectors use the current directory as their root; configuration
/// paths are returned relative to it, and backup paths are absolute.
/// Command history persists in an architecture-specific file under `/tmp`.
pub fn main() -> pakr_repl::Result<()> {
    #[cfg(target_pointer_width = "32")]
    let history_path = "/tmp/repl_demo_hist.txt";

    #[cfg(not(target_pointer_width = "32"))]
    let history_path = "/tmp/repl_demo_hist.db";

    let mut repl = Repl::new(&ROOT_CMD, Some(history_path.into()))?;
    let stdout = io::stdout();
    let stderr = io::stderr();
    configure_environment(&mut repl, &std::env::current_dir()?)?;
    run_loop(
        || repl.read_command("router> ", None),
        &mut stdout.lock(),
        &mut stderr.lock(),
    )?;
    Ok(())
}

/// Populate the demo's suggestions, restrictions, and filesystem roots.
/// Returns an error if the root is not UTF-8 or an entry already exists.
fn configure_environment(repl: &mut Repl, root: &Path) -> pakr_repl::Result<()> {
    let root = root
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "configuration root is not UTF-8"))?;
    for (key, flag, values) in [
        ("INTERFACES", true, vec!["wan0", "lan0"]),
        ("HOSTNAMES", false, vec!["router", "gateway"]),
        ("DNS_SERVERS", false, vec!["192.0.2.53", "198.51.100.53"]),
        ("SERVICES", true, vec!["dns", "dhcp"]),
        ("CONFIG_ROOT", false, vec![root]),
        ("BACKUP_ROOT", true, vec![root]),
    ] {
        repl.env_new_entry(key, flag)?.insert_slice(&values);
    }
    Ok(())
}

/// Read and print parsed commands until logout, reporting recoverable errors.
/// Propagates fatal editor, tree, and output errors to the caller.
fn run_loop(
    mut read: impl FnMut() -> pakr_repl::Result<ParsedCommand>,
    output: &mut impl Write,
    errors: &mut impl Write,
) -> pakr_repl::Result<()> {
    loop {
        match read() {
            Ok(parsed) => {
                writeln!(output, "Parsed command: {parsed:?}")?;
                match parsed.as_slice() {
                    [ParsedElement::Cmd(command)] if command == "quit" => return Ok(()),
                    [ParsedElement::Cmd(command)] if command == "help" => {
                        write!(output, "{}", ROOT_CMD.help(None)?)?;
                    },
                    _ => {},
                }
            },
            Err(Error::EndOfInput) => return Ok(()),
            Err(Error::Interrupted) => continue,
            Err(
                error @ (Error::Editor(_)
                | Error::EditorSignal(_)
                | Error::InvalidTree(_)
                | Error::AmbiguousDefault),
            ) => return Err(error),
            Err(error) => writeln!(errors, "{error}")?,
        }
    }
}

#[cfg(test)]
/// Tests for the demo loop and its configured environment.
mod tests {
    use super::*;

    #[test]
    /// Verify the loop prints commands, reports recoverable errors, and exits.
    fn loop_prints_commands_reports_errors_and_continues() {
        let mut entries = [
            Err(Error::Interrupted),
            pakr_repl::parse(&ROOT_CMD, "interface wan0 invalid", None),
            pakr_repl::parse(&ROOT_CMD, "hostname gateway", None),
            pakr_repl::parse(&ROOT_CMD, "help", None),
            pakr_repl::parse(&ROOT_CMD, "exit", None),
        ]
        .into_iter();
        let mut output = Vec::new();
        let mut errors = Vec::new();
        run_loop(
            || entries.next().expect("quit ends the loop"),
            &mut output,
            &mut errors,
        )
        .expect("successful session");
        let output = String::from_utf8(output).expect("UTF-8 output");
        let errors = String::from_utf8(errors).expect("UTF-8 errors");
        assert!(output.contains("[Cmd(\"hostname\"), Text(\"gateway\")]\n"));
        assert!(output.contains("[Cmd(\"help\")]\nhelp|? : Display help\n"));
        assert!(output.contains("interface <NAME> address|addr <PREFIX>"));
        assert!(output.contains("[Cmd(\"quit\")]\n"));
        assert!(errors.contains("unexpected input"));
        assert!(entries.next().is_none());
    }

    #[test]
    /// Verify EOF ends the loop and fatal or output errors propagate.
    fn loop_stops_at_eof_and_propagates_fatal_errors() {
        run_loop(|| Err(Error::EndOfInput), &mut Vec::new(), &mut Vec::new())
            .expect("EOF ends the loop");
        assert!(matches!(
            run_loop(
                || Err(Error::InvalidTree("invalid tree")),
                &mut Vec::new(),
                &mut Vec::new(),
            ),
            Err(Error::InvalidTree("invalid tree"))
        ));
        let mut closed_output = io::sink();
        assert!(matches!(
            run_loop(
                || Ok(vec![ParsedElement::Cmd("help".into())]),
                &mut FailWrite,
                &mut closed_output,
            ),
            Err(Error::Editor(_))
        ));
    }

    #[test]
    /// Verify demo path selection does not create the selected file.
    fn config_command_displays_selected_path_without_creating_it() {
        let mut repl = Repl::new(&ROOT_CMD, None).expect("repl");
        let root = std::env::temp_dir();
        configure_environment(&mut repl, &root).expect("configure environment");
        let env = pakr_repl::DefaultsEnvironment::from([
            (
                "CONFIG_ROOT".into(),
                repl.env_get("CONFIG_ROOT").expect("config root"),
            ),
            (
                "BACKUP_ROOT".into(),
                repl.env_get("BACKUP_ROOT").expect("backup root"),
            ),
            (
                "INTERFACES".into(),
                repl.env_get("INTERFACES").expect("interfaces"),
            ),
            (
                "HOSTNAMES".into(),
                repl.env_get("HOSTNAMES").expect("hostnames"),
            ),
            (
                "DNS_SERVERS".into(),
                repl.env_get("DNS_SERVERS").expect("DNS servers"),
            ),
            (
                "SERVICES".into(),
                repl.env_get("SERVICES").expect("services"),
            ),
        ]);
        assert!(pakr_repl::parse(&ROOT_CMD, "interface wan0 mtu 1500", Some(&env)).is_ok());
        assert!(pakr_repl::parse(&ROOT_CMD, "interface unknown mtu 1500", Some(&env)).is_err());
        assert!(pakr_repl::parse(&ROOT_CMD, "hostname custom", Some(&env)).is_ok());
        assert!(pakr_repl::parse(&ROOT_CMD, "dns 203.0.113.53", Some(&env)).is_ok());
        assert!(pakr_repl::parse(&ROOT_CMD, "services dns,dhcp", Some(&env)).is_ok());
        assert!(pakr_repl::parse(&ROOT_CMD, "services dns,ssh", Some(&env)).is_err());
        let filename = format!(
            "pakr-repl-demo-{}-{}.conf",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        );
        let expected = root.join(&filename);
        assert!(!expected.exists(), "test config path must not exist");
        let mut entries = [
            pakr_repl::parse(&ROOT_CMD, &format!("config export {filename}"), Some(&env)),
            pakr_repl::parse(&ROOT_CMD, "quit", None),
        ]
        .into_iter();
        let mut output = Vec::new();
        run_loop(
            || entries.next().expect("quit ends the loop"),
            &mut output,
            &mut Vec::new(),
        )
        .expect("successful session");
        let output = String::from_utf8(output).expect("UTF-8 output");
        assert!(output.contains(&format!(
            "[Cmd(\"config\"), Cmd(\"export\"), Path({:?})]",
            filename
        )));
        assert!(!expected.exists(), "config export only selects a path");
    }

    /// Writer that simulates a failed output stream.
    struct FailWrite;

    impl Write for FailWrite {
        /// Reject every write with an I/O error.
        fn write(&mut self, _: &[u8]) -> io::Result<usize> { Err(io::Error::other("write failed")) }

        /// Succeed because the test writer has no buffered data.
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }
}
