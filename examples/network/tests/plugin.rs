use example_network::NetworkExample;
use tabby_plugin::http_server::EndpointStatus;
use tabby_plugin::streams::StreamEnd;
use tabby_plugin_test::Harness;

fn logged(h: &Harness<NetworkExample>) -> Vec<String> {
    h.host().logs().into_iter().map(|(_, line)| line).collect()
}

#[test]
fn fetches_a_url_with_the_body() {
    let h = Harness::<NetworkExample>::new();
    h.run_command("fetch", "").unwrap();
    let (request, sent) = h.host().fetches().pop().expect("a fetch");
    assert_eq!(sent.url, "https://api.example.com/hello");
    assert!(sent.headers.contains(&("Accept".into(), "text/plain".into())));
    h.fetch_reply(request, 200, &[("content-type", "text/plain")], "hello");
    assert_eq!(logged(&h), ["200 \"hello\""]);
}

#[test]
fn opens_a_tcp_connection() {
    let h = Harness::<NetworkExample>::new();
    h.run_command("tcp", "").unwrap();
    let (id, record) = h.host().streams().into_iter().find(|(_, r)| r.kind == "net").expect("a connection");
    assert_eq!(record.target, "tls://api.example.com:443");
    assert!(record.written.starts_with(b"GET / HTTP/1.0\r\n"));
    h.stream_data(id, "HTTP/1.0 200 OK\r\n\r\n");
    h.stream_end(id, StreamEnd::Closed);
    assert_eq!(logged(&h), ["19 bytes, closed"]);
}

#[test]
fn reports_the_endpoint_and_answers_its_requests() {
    let h = Harness::<NetworkExample>::new();
    h.host().set_endpoint_status("status", EndpointStatus { listening: true, addresses: vec!["127.0.0.1:17890".into()], port: 17890, error: None });
    h.run_command("status", "").unwrap();
    assert_eq!(logged(&h), ["listening: true, port 17890"]);

    let request = h.http_request("status", "POST", "/hello?q=1", &[], b"body");
    let response = h.host().response(request).expect("a response");
    assert_eq!(response.status, Some(200));
    assert_eq!(response.body, b"POST /hello?q=1 (4 bytes)");
    assert!(response.finished);
}
