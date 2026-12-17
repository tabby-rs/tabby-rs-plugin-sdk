use hello_middleware::HelloMiddleware;
use tabby_plugin::events::ConfigEvent;
use tabby_plugin_test::Harness;

#[test]
fn highlights_the_word_until_toggled() {
    let h = Harness::<HelloMiddleware>::new();
    assert_eq!(h.host().status_text("state").as_deref(), Some("Highlight: on"));
    let out = h.transform_output(1, b"an error here".to_vec());
    assert_eq!(String::from_utf8(out).unwrap(), "an \x1b[1;91merror\x1b[0m here");

    h.host().set_setting("word", "warn".into());
    h.config_event(ConfigEvent::SettingsChanged);
    assert_eq!(h.transform_output(1, b"warn".to_vec()), b"\x1b[1;91mwarn\x1b[0m");

    h.run_command("toggle", "").unwrap();
    assert_eq!(h.host().status_text("state").as_deref(), Some("Highlight: off"));
    assert_eq!(h.transform_output(1, b"warn".to_vec()), b"warn");

    h.host().set_language("zh-CN");
    h.config_event(ConfigEvent::LanguageChanged("zh-CN".into()));
    assert_eq!(h.host().status_text("state").as_deref(), Some("高亮：关"));
}
