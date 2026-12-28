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
