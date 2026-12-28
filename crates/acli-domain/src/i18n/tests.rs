use super::*;

#[test]
fn codes_name_languages() {
    assert_eq!(Lang::parse("es"), Some(Lang::Es));
    assert_eq!(Lang::parse("en"), Some(Lang::En));
    assert_eq!(Lang::parse("fr"), None);
    assert_eq!(Lang::parse(""), None);
}

#[test]
fn the_locale_decides_in_order_of_precedence() {
    assert_eq!(Lang::detect(None, None, Some("es_AR.UTF-8")), Lang::Es);
    assert_eq!(Lang::detect(None, None, Some("en_US.UTF-8")), Lang::En);
    assert_eq!(Lang::detect(None, Some("es_ES"), Some("en_US")), Lang::Es);
    assert_eq!(
        Lang::detect(Some("C"), Some("es_ES"), Some("es_ES")),
        Lang::En
    );
    // Empty values count as unset.
    assert_eq!(Lang::detect(Some(""), Some(""), Some("es")), Lang::Es);
    assert_eq!(Lang::detect(None, None, None), Lang::En);
}

#[test]
fn texts_and_built_in_titles_follow_the_language() {
    assert_eq!(Text::Queue.get(Lang::Es), "Cola");
    assert_eq!(Text::Queue.get(Lang::En), "Queue");
    assert_eq!(builtin_title("gato", Lang::En), Some("Cat"));
    assert_eq!(builtin_title("gato", Lang::Es), None);
    assert_eq!(builtin_title("mine", Lang::En), None);
    assert_eq!(queued(Lang::Es, 2, true), "2 tema(s) a continuación");
    assert_eq!(queued(Lang::En, 2, false), "2 song(s) added to the queue");
}
