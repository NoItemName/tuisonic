use super::*;

fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new(code, modifiers))
}

fn typed(text: &str) -> Vec<Event> {
    let char = |c| key(KeyCode::Char(c), KeyModifiers::NONE);
    text.chars().map(char).collect()
}

fn control(c: char) -> Event {
    key(KeyCode::Char(c), KeyModifiers::CONTROL)
}

/// Feeds the events, then fails as a closed terminal does.
fn read(events: impl IntoIterator<Item = Event>) -> io::Result<String> {
    let mut events = events.into_iter();
    line(|| events.next().ok_or(io::ErrorKind::UnexpectedEof.into()))
}

fn enter() -> Event {
    key(KeyCode::Enter, KeyModifiers::NONE)
}

#[test]
fn a_line_ends_with_enter_or_a_line_feed() {
    for end in [enter(), control('j')] {
        let events = [typed("ábre te j"), vec![end], typed("rest")].concat();
        assert_eq!(read(events).unwrap(), "ábre te j");
    }
    assert_eq!(read([enter()]).unwrap(), "");
}

#[test]
fn mistakes_can_be_corrected() {
    let back = key(KeyCode::Backspace, KeyModifiers::NONE);
    let events = [
        vec![back.clone()],
        typed("wrong"),
        vec![control('u')],
        typed("sesamé"),
        vec![back],
        typed("e"),
        vec![enter()],
    ]
    .concat();
    assert_eq!(read(events).unwrap(), "sesame");
}

#[test]
fn control_c_and_d_cancel() {
    for c in ['c', 'd'] {
        let events = [typed("ses"), vec![control(c)]].concat();
        assert_eq!(read(events).unwrap_err().kind(), io::ErrorKind::Interrupted);
    }
}

#[test]
fn only_what_types_counts() {
    let mut released = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
    released.kind = KeyEventKind::Release;
    let events = [
        Event::Key(released),
        Event::FocusLost,
        key(KeyCode::Left, KeyModifiers::NONE),
        control('x'),
        key(
            KeyCode::Char('@'),
            KeyModifiers::CONTROL | KeyModifiers::ALT,
        ),
        key(KeyCode::Char('A'), KeyModifiers::SHIFT),
        enter(),
    ];
    assert_eq!(read(events).unwrap(), "@A");
}

#[test]
fn a_closed_terminal_is_an_error() {
    let error = read(typed("ses")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
}
