//! Against a stand-in Bybit on this machine: no real exchange is contacted.

use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Mock {
    margin: &'static str,
    position: &'static str,
    drop_create: bool,
}

const OK: Mock = Mock {
    margin: "ISOLATED_MARGIN",
    position: "0",
    drop_create: false,
};

type Log = Arc<Mutex<Vec<(String, String, String)>>>;

/// Returns the server's URL and a log of (path, headers, body).
fn serve(mock: Mock) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let log: Log = Log::default();
    let seen = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut data = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head, body) = loop {
                let n = stream.read(&mut chunk).unwrap();
                data.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&data).to_string();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .to_lowercase()
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: ").map(str::to_string))
                        .map_or(0, |v| v.parse::<usize>().unwrap());
                    if body.len() >= length || n == 0 {
                        break (head.to_string(), body.to_string());
                    }
                }
            };
            let path = head.split_whitespace().nth(1).unwrap().to_string();
            seen.lock().unwrap().push((path.clone(), head, body));
            if mock.drop_create && path.starts_with("/v5/order/create") {
                continue;
            }
            let result = match path.split('?').next().unwrap() {
                "/v5/market/instruments-info" => json!({"list": [{
                    "priceFilter": {"tickSize": "0.10"},
                    "lotSizeFilter": {"qtyStep": "0.001", "minOrderQty": "0.001", "maxOrderQty": "100"},
                    "leverageFilter": {"minLeverage": "1", "maxLeverage": "100"},
                }]}),
                "/v5/market/tickers" => {
                    json!({"list": [{"bid1Price": "97100", "ask1Price": "97100.1"}]})
                }
                "/v5/account/info" => json!({"marginMode": mock.margin}),
                "/v5/position/list" => {
                    json!({"list": [{"positionIdx": 0, "size": mock.position}]})
                }
                "/v5/order/realtime" => json!({"list": []}),
                "/v5/order/create" => json!({"orderId": "abc123"}),
                _ => json!({}),
            };
            let reply = json!({"retCode": 0, "retMsg": "OK", "result": result, "time": 1_700_000_000_000i64})
                .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (url, log)
}

fn client(url: &str) -> Client {
    let keys = Keys {
        key: "KEY".into(),
        secret: "SECRET".into(),
        passphrase: String::new(),
    };
    Client::with_urls(keys, url.into(), url.into())
}

fn long() -> Request {
    Request {
        venue: Venue::Bybit,
        symbol: "BTCUSDT".into(),
        short: false,
        balance: 1000.0,
        risk_pct: 1.0,
        entry: 97000.0,
        stop_loss: 96600.0,
        take_profit: 97400.0,
    }
}

fn posts(log: &Log, path: &str) -> usize {
    log.lock().unwrap().iter().filter(|r| r.0 == path).count()
}

#[tokio::test]
async fn review_sends_nothing_that_changes_the_account() {
    let (url, log) = serve(OK);
    let review = client(&url).review(long()).await.unwrap();
    assert_eq!(review.plan.qty, "0.025");
    assert_eq!(review.plan.leverage, 3.0);
    assert!(log.lock().unwrap().iter().all(|r| r.1.starts_with("GET")));
}

#[tokio::test]
async fn places_one_signed_order_with_stop_and_target() {
    let (url, log) = serve(OK);
    let client = client(&url);
    let review = client.review(long()).await.unwrap();
    assert_eq!(client.place(review).await.unwrap().order_id, "abc123");
    assert_eq!(posts(&log, "/v5/order/create"), 1);
    let log = log.lock().unwrap();
    let (_, head, body) = log.iter().find(|r| r.0 == "/v5/order/create").unwrap();
    let order: Value = serde_json::from_str(body).unwrap();
    assert_eq!(order["side"], "Buy");
    assert_eq!(order["qty"], "0.025");
    assert_eq!(order["price"], "97000.00");
    assert_eq!(order["stopLoss"], "96600.00");
    assert_eq!(order["takeProfit"], "97400.00");
    let expected = sign("SECRET", "1700000000000", "KEY", body);
    assert!(
        head.to_lowercase()
            .contains(&format!("x-bapi-sign: {expected}"))
    );
    assert!(!head.contains("SECRET") && !body.contains("SECRET"));
}

#[tokio::test]
async fn refuses_unsafe_accounts() {
    for mock in [
        Mock {
            margin: "REGULAR_MARGIN",
            ..OK
        },
        Mock {
            position: "0.5",
            ..OK
        },
    ] {
        let (url, _) = serve(mock);
        assert!(client(&url).review(long()).await.is_err());
    }
}

#[tokio::test]
async fn refuses_an_order_that_differs_from_the_review() {
    let (url, log) = serve(OK);
    let client = client(&url);
    let mut review = client.review(long()).await.unwrap();
    review.plan.qty = "0.001".into();
    assert!(client.place(review).await.is_err());
    assert_eq!(posts(&log, "/v5/order/create"), 0);
}

#[tokio::test]
async fn lost_reply_is_reported_and_not_retried() {
    let (url, log) = serve(Mock {
        drop_create: true,
        ..OK
    });
    let client = client(&url);
    let review = client.review(long()).await.unwrap();
    let error = client.place(review).await.unwrap_err();
    assert!(error.contains("may or may not"), "{error}");
    assert_eq!(posts(&log, "/v5/order/create"), 1);
}

#[test]
fn signature_matches_a_reference() {
    // python: hmac.new(b"SECRET", b"1KEY10000x", sha256).hexdigest()
    assert_eq!(
        sign("SECRET", "1", "KEY", "x"),
        "2b8ad38bd055be43aa9f379f5f7ff3b6e5d8f42bac6f6ee013774e44f4d4047a"
    );
}

#[test]
fn rejects_odd_symbols_and_hides_keys() {
    assert!(check_symbol("BTCUSDT&x=1").is_err());
    assert!(check_symbol("BTCUSD").is_err());
    let keys = Keys {
        key: "abc".into(),
        secret: "def".into(),
        passphrase: "ghi".into(),
    };
    assert_eq!(format!("{keys:?}"), "Keys(hidden)");
}
