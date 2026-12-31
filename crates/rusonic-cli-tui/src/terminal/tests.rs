use super::*;

#[test]
fn only_a_panic_of_the_drawing_thread_is_fatal() {
    let background = Background::new();
    assert!(!background.take(Some("ui.rs:1".into())));

    thread::scope(|s| {
        s.spawn(|| assert!(background.take(Some("zbus.rs:100".into()))));
    });
    thread::scope(|s| {
        s.spawn(|| assert!(background.take(None)));
    });

    let mut out = Vec::new();
    background
        .report(&mut out, rusonic_cli_domain::Lang::Es)
        .unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(out.lines().count(), 2, "{out}");
    assert!(out.contains("zbus.rs:100") && !out.contains("ui.rs"));
}
