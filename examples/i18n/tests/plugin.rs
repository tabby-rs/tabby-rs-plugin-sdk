use example_i18n::I18nExample;
use tabby_plugin_test::Harness;

fn logged(h: &Harness<I18nExample>) -> Vec<String> {
    h.host().logs().into_iter().map(|(_, line)| line).collect()
}

#[test]
fn translates_into_the_interface_language() {
    let h = Harness::<I18nExample>::new();
    h.host().set_language("zh-CN");
    h.run_command("greet", "").unwrap();
    assert_eq!(logged(&h), ["你好，世界！", "共 3 条问候", "早上好"]);
}

#[test]
fn falls_back_to_the_english_text_and_fills_the_arguments() {
    let h = Harness::<I18nExample>::new();
    h.run_command("greet", "Ada").unwrap();
    assert_eq!(logged(&h), ["Hello, Ada!", "3 greetings", "Morning"]);
}
