//! Against a stand-in OKX on this machine: no real exchange is contacted.

use super::*;
use crate::{Keys, Venue};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

type Log = Arc<Mutex<Vec<(String, String, String)>>>;

fn serve(pos_mode: &'static str) -> (String, Log) {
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
            let items = match path.split('?').next().unwrap() {
                "/api/v5/public/time" => json!([{"ts": "1700000000123"}]),
                "/api/v5/public/instruments" => json!([{
                    "ctType": "linear", "ctValCcy": "BTC", "ctVal": "0.01", "ctMult": "1",
                    "lotSz": "0.01", "minSz": "0.01", "maxLmtSz": "10000",
                    "tickSz": "0.1", "lever": "100",
                }]),
                "/api/v5/account/config" => json!([{"posMode": pos_mode, "acctLv": "2"}]),
                "/api/v5/trade/order" => json!([{"ordId": "789", "sCode": "0", "sMsg": ""}]),
                _ => json!([]),
            };
            let reply = json!({"code": "0", "msg": "", "data": items}).to_string();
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
        passphrase: "PASS".into(),
    };
    Client {
        venue: Venue::Okx,
        ..Client::with_urls(keys, url.into(), url.into())
    }
}

fn long() -> Request {
    Request {
        venue: Venue::Okx,
        symbol: "BTC-USDT-SWAP".into(),
        short: false,
        balance: 1000.0,
        risk_pct: 1.0,
        entry: 97000.0,
        stop_loss: 96600.0,
        take_profit: 97400.0,
    }
}

#[tokio::test]
async fn sends_contracts_not_coins() {
    let (url, log) = serve("net_mode");
    let client = client(&url);
    let review = client.review(long()).await.unwrap();
    // 10 USDT risk over a 400 USDT stop is 0.025 BTC: 2.5 contracts of 0.01.
    assert_eq!(review.plan.qty, "0.0250");
    assert_eq!(
        review.contracts.as_deref(),
        Some("2.50 contracts of 0.01 BTC")
    );
    assert_eq!(client.place(review).await.unwrap().order_id, "789");

    let log = log.lock().unwrap();
    let orders: Vec<_> = log
        .iter()
        .filter(|r| r.0 == "/api/v5/trade/order")
        .collect();
    assert_eq!(orders.len(), 1);
    let order: Value = serde_json::from_str(&orders[0].2).unwrap();
    assert_eq!(order["sz"], "2.50");
    assert_eq!(order["tdMode"], "isolated");
    assert_eq!(order["side"], "buy");
    assert_eq!(order["attachAlgoOrds"][0]["slTriggerPx"], "96600.0");
    assert_eq!(order["attachAlgoOrds"][0]["slOrdPx"], "-1");
    assert_eq!(order["attachAlgoOrds"][0]["tpOrdPx"], "97400.0");
}

#[tokio::test]
async fn every_private_request_is_marked_demo_and_signed() {
    let (url, log) = serve("net_mode");
    let client = client(&url);
    let review = client.review(long()).await.unwrap();
    client.place(review).await.unwrap();
    let log = log.lock().unwrap();
    let private: Vec<_> = log
        .iter()
        .filter(|r| !r.0.starts_with("/api/v5/public/"))
        .collect();
    assert!(private.len() >= 5);
    for (path, head, body) in private {
        let head = head.to_lowercase();
        assert!(head.contains("x-simulated-trading: 1"), "{path}");
        let method = if body.is_empty() { "GET" } else { "POST" };
        let message = format!("2023-11-14T22:13:20.123Z{method}{path}{body}");
        let expected = sign("SECRET", &message).to_lowercase();
        assert!(
            head.contains(&format!("ok-access-sign: {expected}")),
            "{path}"
        );
        assert!(!head.contains("secret"));
    }
}

#[tokio::test]
async fn refuses_hedge_mode() {
    let (url, log) = serve("long_short_mode");
    assert!(client(&url).review(long()).await.is_err());
    assert!(log.lock().unwrap().iter().all(|r| r.1.starts_with("GET")));
}

#[test]
fn base64_and_symbols() {
    assert_eq!(base64(b"foob"), "Zm9vYg==");
    assert_eq!(base64(b"fooba"), "Zm9vYmE=");
    assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    assert!(check_symbol("BTC-USDT-SWAP").is_ok());
    assert!(check_symbol("BTC-USD-SWAP").is_err());
    assert!(check_symbol("A&B-USDT-SWAP").is_err());
}
