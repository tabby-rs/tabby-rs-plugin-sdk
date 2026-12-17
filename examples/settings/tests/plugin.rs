use example_settings::SettingsExample;
use tabby_plugin::events::ConfigEvent;
use tabby_plugin_test::Harness;

fn logged(h: &Harness<SettingsExample>) -> Vec<String> {
    h.host().logs().into_iter().map(|(_, line)| line).collect()
}

#[test]
fn reads_the_settings_with_their_defaults_and_after_a_change() {
    let h = Harness::<SettingsExample>::new();
    h.run_command("show", "").unwrap();
    assert_eq!(logged(&h), ["settings Hello 3 fast"]);
    // What the user sets on the settings page is what `Config::load` reads.
    h.host().set_setting("greeting", "Hi".into());
    h.host().set_setting("count", 5.into());
    h.config_event(ConfigEvent::SettingsChanged);
    assert_eq!(logged(&h), ["settings Hello 3 fast", "settings changed Hi"]);
    h.run_command("show", "").unwrap();
    assert_eq!(logged(&h)[2], "settings Hi 5 fast");
}

#[test]
fn reads_and_writes_the_secret() {
    let h = Harness::<SettingsExample>::new();
    h.run_command("save-token", "").unwrap();
    assert_eq!(h.host().secret("token").as_deref(), Some("s3cret"));
    h.run_command("read-token", "").unwrap();
    assert_eq!(logged(&h), ["token saved", "token Some(\"s3cret\")"]);
}
