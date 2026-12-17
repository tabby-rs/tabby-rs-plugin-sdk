use example_profiles::ProfilesExample;
use serde_json::json;
use tabby_plugin_test::Harness;

fn logged(h: &Harness<ProfilesExample>) -> Vec<String> {
    h.host().logs().into_iter().map(|(_, line)| line).collect()
}

#[test]
fn lists_adds_and_offers_profiles() {
    let h = Harness::<ProfilesExample>::new();
    h.host().add_profile(json!({ "id": "p1", "name": "Web", "type": "ssh" }));
    h.run_command("list", "").unwrap();
    assert_eq!(logged(&h), ["profile Some(\"p1\") Web ssh"]);

    h.run_command("add", "").unwrap();
    let added = h.host().profiles();
    assert!(added.iter().any(|p| p["name"] == "Example profile" && p["source"] == "example-profiles"), "{added:?}");
    assert!(logged(&h)[1].starts_with("added "));

    // Dynamic profiles are asked for, not saved.
    let dynamic = h.provide_profiles();
    assert_eq!(dynamic[0]["name"], "Example dynamic profile");
    assert_eq!(h.host().provider_changes(), 1);
}
