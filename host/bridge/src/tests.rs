use super::*;
use std::collections::HashMap;
use std::time::Instant;

/// A test stand-in for the WebView shim: sends messages, waits for the
/// answer with a given id, and keeps answers to other ids for later.
struct Shim {
    b: Bridge,
    next: u64,
    held: HashMap<u64, Value>,
}

impl Shim {
    fn new() -> Shim {
        Shim { b: Bridge::new(Config::default()).unwrap(), next: 0, held: HashMap::new() }
    }

    /// Start an async op and return its id.
    fn start(&mut self, mut msg: Value) -> u64 {
        self.next += 1;
        msg["id"] = json!(self.next);
        self.b.call(&msg.to_string());
        self.next
    }

    /// Wait for the answer to `id`.
    fn wait(&mut self, id: u64) -> Result<Value, String> {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(m) = self.held.remove(&id) {
                return match m.get("err") {
                    Some(e) => Err(e.as_str().unwrap_or("?").to_string()),
                    None => Ok(m["ok"].clone()),
                };
            }
            assert!(Instant::now() < end, "no answer to {id}");
            if let Some(batch) = self.b.next_batch(Duration::from_millis(200)) {
                let all: Vec<Value> = serde_json::from_str(&batch).unwrap();
                for m in all {
                    self.held.insert(m["id"].as_u64().unwrap(), m);
                }
            }
        }
    }

    fn ask(&mut self, msg: Value) -> Result<Value, String> {
        let id = self.start(msg);
        self.wait(id)
    }

    fn sync(&self, msg: Value) -> Result<Value, String> {
        let r: Value = serde_json::from_str(&self.b.call_sync(&msg.to_string())).unwrap();
        match r.get("err") {
            Some(e) => Err(e.as_str().unwrap().to_string()),
            None => Ok(r["ok"].clone()),
        }
    }
}

fn h(v: &Value) -> u64 {
    v["h"].as_u64().unwrap()
}

#[test]
fn alias_moves_only_loopback_hosts() {
    let a: Option<IpAddr> = Some("10.0.2.2".parse().unwrap());
    assert_eq!(alias_url("http://127.0.0.1:60610", a), "http://10.0.2.2:60610");
    assert_eq!(alias_url("http://localhost:60610/", a), "http://10.0.2.2:60610/");
    assert_eq!(alias_url("http://[::1]:3340/x", a), "http://10.0.2.2:3340/x");
    assert_eq!(alias_url("https://nina.family/?token=ab", a), "https://nina.family/?token=ab");
    assert_eq!(alias_url("http://localhost.example:1", a), "http://localhost.example:1");
    assert_eq!(alias_url("http://127.0.0.1:60610", None), "http://127.0.0.1:60610");
    assert_eq!(alias_url("", a), "");
}

#[test]
fn alias_rewrites_ticket_addrs() {
    let key = SecretKey::generate();
    let mut addr = EndpointAddr::new(key.public());
    addr.addrs.insert(TransportAddr::Ip("127.0.0.1:4000".parse().unwrap()));
    addr.addrs.insert(TransportAddr::Ip("192.168.1.66:4000".parse().unwrap()));
    addr.addrs.insert(TransportAddr::Relay("http://localhost:60610/".parse().unwrap()));
    let a = alias_addr(addr, Some("10.0.2.2".parse().unwrap()));
    let got: Vec<String> = a.addrs.iter().map(|t| format!("{t:?}")).collect();
    assert!(got.iter().any(|s| s.contains("10.0.2.2:4000")), "{got:?}");
    // The emulator cannot reach the host's LAN, so loopback mode drops LAN paths.
    assert!(!got.iter().any(|s| s.contains("192.168.1.66")), "{got:?}");
    assert!(got.iter().any(|s| s.contains("http://10.0.2.2:60610/")), "{got:?}");
    assert!(!got.iter().any(|s| s.contains("127.0.0.1") || s.contains("localhost")), "{got:?}");
}

/// Two bridges on loopback: bind, dial by ticket, a framed stream both
/// ways in order, a datagram, signatures, and a finish that reads as
/// the end of the stream. This is the whole surface the shim uses.
#[test]
fn two_bridges_talk_over_loopback() {
    let mut a = Shim::new();
    let mut b = Shim::new();
    let ea = a.ask(json!({"op": "bind", "relay": NO_RELAY, "secret": ""})).unwrap();
    let eb = b.ask(json!({"op": "bind", "relay": NO_RELAY, "secret": ""})).unwrap();
    assert_eq!(ea["id"].as_str().unwrap().len(), 64);
    assert_eq!(ea["secret"].as_str().unwrap().len(), 64);

    // A rebind with the same secret keeps the id.
    let again = a.ask(json!({"op": "bind", "relay": NO_RELAY, "secret": ea["secret"]})).unwrap();
    assert_eq!(again["id"], ea["id"]);

    let ticket = b.sync(json!({"op": "ticket", "h": h(&eb)})).unwrap();
    let accept = b.start(json!({"op": "accept", "h": h(&eb)}));
    let conn_a = a.ask(json!({"op": "connect", "h": h(&ea), "ticket": ticket})).unwrap();
    assert_eq!(conn_a["remote"], eb["id"]);
    assert_eq!(a.ask(json!({"op": "settled", "h": h(&conn_a)})).unwrap(), json!(true));
    let conn_b = b.wait(accept).unwrap();
    assert_eq!(conn_b["remote"], ea["id"]);

    // Streams: three frames queued without waiting arrive in order,
    // including an empty one.
    let sa = a.ask(json!({"op": "open", "h": h(&conn_a)})).unwrap();
    let frames = ["hello", "", "third"];
    let sends: Vec<u64> = frames
        .iter()
        .map(|f| a.start(json!({"op": "send", "h": h(&sa), "b": BASE64.encode(f.as_bytes())})))
        .collect();
    let sb = b.ask(json!({"op": "acceptstream", "h": h(&conn_b)})).unwrap();
    let recvs: Vec<u64> = frames.iter().map(|_| b.start(json!({"op": "recv", "h": h(&sb)}))).collect();
    for s in sends {
        a.wait(s).unwrap();
    }
    for (r, f) in recvs.into_iter().zip(frames) {
        let got = b.wait(r).unwrap();
        assert_eq!(BASE64.decode(got.as_str().unwrap().as_bytes()).unwrap(), f.as_bytes());
    }
    // And back the other way.
    b.ask(json!({"op": "send", "h": h(&sb), "b": BASE64.encode(b"pong")})).unwrap();
    let got = a.ask(json!({"op": "recv", "h": h(&sa)})).unwrap();
    assert_eq!(got.as_str().unwrap(), BASE64.encode(b"pong"));

    // A frame over the ceiling is refused before a byte goes out.
    let big = vec![0u8; MAX_FRAME as usize + 1];
    let e = a.ask(json!({"op": "send", "h": h(&sa), "b": BASE64.encode(&big)})).unwrap_err();
    assert!(e.contains("too large"), "{e}");

    // Datagrams.
    let dr = b.start(json!({"op": "drecv", "h": h(&conn_b)}));
    a.sync(json!({"op": "dsend", "h": h(&conn_a), "b": BASE64.encode(b"{cursor}")})).unwrap();
    assert_eq!(b.wait(dr).unwrap().as_str().unwrap(), BASE64.encode(b"{cursor}"));

    // Signatures verify under the endpoint id and fail on other data.
    let sig = a.sync(json!({"op": "sign", "h": h(&ea), "b": BASE64.encode(b"lit/name/1")})).unwrap();
    let ok = |data: &[u8], a: &Shim| {
        a.sync(json!({"op": "verify", "pk": ea["id"], "b": BASE64.encode(data), "sig": sig})).unwrap()
    };
    assert_eq!(ok(b"lit/name/1", &a), json!(true));
    assert_eq!(ok(b"lit/name/2", &a), json!(false));

    let path = a.sync(json!({"op": "path", "h": h(&conn_a)})).unwrap();
    assert!(path.as_str().unwrap().starts_with("selected=ip:127.0.0.1"), "{path}");

    // finish: the peer's next recv reads the end (null).
    let fin = a.start(json!({"op": "finish", "h": h(&sa)}));
    let end = b.ask(json!({"op": "recv", "h": h(&sb)})).unwrap();
    assert_eq!(end, Value::Null);
    a.wait(fin).unwrap();

    // close: the peer's `closed` resolves with an error, and a freed
    // handle is gone.
    let closed = b.start(json!({"op": "closed", "h": h(&conn_b)}));
    a.sync(json!({"op": "close", "h": h(&conn_a)})).unwrap();
    assert!(b.wait(closed).is_err());
    a.sync(json!({"op": "free", "h": h(&conn_a)})).unwrap();
    assert!(a.sync(json!({"op": "path", "h": h(&conn_a)})).unwrap_err().contains("gone"));
    a.ask(json!({"op": "epclose", "h": h(&ea)})).unwrap();
    b.ask(json!({"op": "epclose", "h": h(&eb)})).unwrap();
}

#[test]
fn bad_input_answers_with_errors() {
    let mut a = Shim::new();
    assert!(a.ask(json!({"op": "nope"})).unwrap_err().contains("unknown op"));
    assert!(a.ask(json!({"op": "online", "h": 99})).unwrap_err().contains("gone"));
    assert!(a.ask(json!({"op": "recv", "h": 99})).unwrap_err().contains("gone"));
    assert!(a.sync(json!({"op": "nope"})).unwrap_err().contains("unknown sync op"));
    assert_eq!(a.sync(json!({"op": "verify", "pk": "x", "b": "", "sig": ""})).unwrap(), json!(false));
}

#[test]
fn reset_forgets_every_handle() {
    let mut a = Shim::new();
    let ep = a.ask(json!({"op": "bind", "relay": NO_RELAY, "secret": ""})).unwrap();
    assert_eq!(a.sync(json!({"op": "reset"})).unwrap(), json!(1));
    assert!(a.sync(json!({"op": "ticket", "h": h(&ep)})).unwrap_err().contains("gone"));
    assert_eq!(a.sync(json!({"op": "reset"})).unwrap(), json!(0));
}

/// QUIC PING frames one bridge sent on its link to the other in `secs`
/// seconds, after both set `lean` (or not), each endpoint by its handle or,
/// with `all`, every endpoint at once. The baseline starts 6 s later: noq
/// lets a keep-alive timer that was armed before the change fire once.
fn pings_over(lean: bool, secs: u64, all: bool) -> u64 {
    let mut a = Shim::new();
    let mut b = Shim::new();
    let ea = a.ask(json!({"op": "bind", "relay": NO_RELAY, "secret": ""})).unwrap();
    let eb = b.ask(json!({"op": "bind", "relay": NO_RELAY, "secret": ""})).unwrap();
    let ticket = b.sync(json!({"op": "ticket", "h": h(&eb)})).unwrap();
    let accept = b.start(json!({"op": "accept", "h": h(&eb)}));
    let conn_a = a.ask(json!({"op": "connect", "h": h(&ea), "ticket": ticket})).unwrap();
    assert_eq!(a.ask(json!({"op": "settled", "h": h(&conn_a)})).unwrap(), json!(true));
    b.wait(accept).unwrap();
    if all {
        assert_eq!(a.sync(json!({"op": "lean-all", "on": lean})).unwrap(), json!(1));
        assert_eq!(b.sync(json!({"op": "lean-all", "on": lean})).unwrap(), json!(1));
    } else {
        assert_eq!(a.sync(json!({"op": "lean", "h": h(&ea), "on": lean})).unwrap(), json!(lean));
        assert_eq!(b.sync(json!({"op": "lean", "h": h(&eb), "on": lean})).unwrap(), json!(lean));
    }
    let conn = match a.b.shared.objs.lock().unwrap().map.get(&h(&conn_a)).cloned() {
        Some(Obj::Conn(c)) => c,
        _ => panic!("no conn"),
    };
    let ConnState::Live(c) = conn.state() else { panic!("conn not live") };
    std::thread::sleep(Duration::from_secs(6));
    let before = c.stats().frame_tx.ping;
    std::thread::sleep(Duration::from_secs(secs));
    c.stats().frame_tx.ping - before
}

/// A lean endpoint sends no keep-alive of its own: two default endpoints
/// on loopback ping each other every few seconds, two lean ones never.
// r[verify net.heartbeat.lean]
#[test]
fn lean_endpoints_send_no_keep_alive() {
    assert!(pings_over(false, 7, false) >= 1, "a default endpoint keeps its path alive");
    assert_eq!(pings_over(true, 7, false), 0, "a lean endpoint sent a keep-alive");
}

/// The shell sets every endpoint lean in one call and fast again in
/// another, without the page.
// r[verify host.android.lean-shell]
#[test]
fn the_shell_sets_every_endpoint_lean() {
    assert_eq!(pings_over(true, 7, true), 0, "an endpoint the shell set lean sent a keep-alive");
    assert!(pings_over(false, 7, true) >= 1, "an endpoint the shell set fast stayed quiet");
}
