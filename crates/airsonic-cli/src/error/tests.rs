use std::fmt;

use super::*;

/// An error with a message and maybe a cause.
#[derive(Debug)]
struct Link(&'static str, Option<Box<Link>>);

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl StdError for Link {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.1.as_deref().map(|cause| cause as _)
    }
}

#[test]
fn the_report_lists_each_cause_once() {
    let disk = Link("disk full", None);
    let write = Link("cannot write", Some(Box::new(disk)));
    let save = Link("not saved: cannot write", Some(Box::new(write)));
    assert_eq!(
        report(&save, Lang::Es),
        "Error: not saved: cannot write\n  causa: disk full"
    );
}

#[test]
fn bail_returns_the_formatted_message() {
    fn fails(what: &str) -> Result<()> {
        bail!("no hay {what}")
    }
    let error = fails("servidor").unwrap_err();
    assert_eq!(report(error.as_ref(), Lang::Es), "Error: no hay servidor");
}

#[test]
fn the_report_translates_our_own_errors() {
    let error: Error = Box::new(ConfigError::UnknownKey("theme".into()));
    assert_eq!(
        report(error.as_ref(), Lang::Es),
        "Error: clave de configuración desconocida `theme`"
    );
    assert_eq!(
        report(error.as_ref(), Lang::En),
        "Error: unknown configuration key `theme`"
    );
    let error: Error = Box::new(SourceError::Unsupported);
    assert_eq!(
        report(error.as_ref(), Lang::Es),
        "Error: este servidor no lo admite"
    );
    let error: Error = Box::new(PlayerError::Output("x".into()));
    assert_eq!(
        report(error.as_ref(), Lang::Es),
        "Error: salida de audio: x"
    );
}
