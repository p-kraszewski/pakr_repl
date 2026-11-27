use pakr_repl::{
    ArgType, Command, DefaultsEnvironment, EnvironmentEntry, Error, ParsedCommand, ParsedElement,
    Repl, Result, parse,
};
use reedline::Completer;

#[test]
/// Verify that the public crate-root API works from an external consumer.
fn crate_root_exports_remain_usable() -> Result<()> {
    let root = Command::Arg {
        name:        "VALUE",
        description: None,
        typ:         ArgType::Text,
        default:     Some("values"),
        next:        None,
    };
    let mut repl = Repl::new(&root, None)?;
    let mut entry: EnvironmentEntry<'_> = repl.env_entry("values", true);
    entry.insert_slice(&["value"]).insert("other");
    let environment =
        DefaultsEnvironment::from([("values".into(), repl.env_get("values").unwrap())]);
    let parsed: ParsedCommand = parse(&root, "value", Some(&environment))?;
    assert_eq!(parsed, vec![ParsedElement::Text("value".into())]);
    assert!(matches!(
        parse(&root, "invalid", Some(&environment)),
        Err(Error::InvalidArgument { .. })
    ));

    Ok(())
}
