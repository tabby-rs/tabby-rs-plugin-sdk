use hello_http::HelloHttp;
use tabby_plugin::sessions::SessionInfo;
use tabby_plugin::http_server::EndpointStatus;
use tabby_plugin_test::{Harness, Manifest, TestHost};

#[test]
fn lists_sessions_and_notifies() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let host = TestHost::new(Some(Manifest::read(dir).unwrap()), Some(dir));
    host.set_endpoint_status("api", EndpointStatus { listening: true, addresses: vec!["127.0.0.1:17777".into()], port: 17777, error: None });
    let h = Harness::<HelloHttp>::with_host(host);
    assert_eq!(h.host().logs()[0].1, "listening on [\"127.0.0.1:17777\"]");
    h.host().add_session(SessionInfo::new(0, "bash"));

    let request = h.http_request("api", "GET", "/sessions", &[], b"");
    let response = h.host().response(request).unwrap();
    assert_eq!(response.status, Some(200));
    assert_eq!(response.json()[0]["title"], "bash");

    let request = h.http_request("api", "POST", "/notify", &[], br#"{"title":"Build","body":"done"}"#);
    assert_eq!(h.host().response(request).unwrap().status, Some(200));
    assert_eq!(h.host().notifications()[0].body, "done");

    let request = h.http_request("api", "POST", "/notify", &[], b"nope");
    assert_eq!(h.host().response(request).unwrap().status, Some(400));
    let request = h.http_request("api", "GET", "/other", &[], b"");
    assert_eq!(h.host().response(request).unwrap().json()["error"], "not found");
}
