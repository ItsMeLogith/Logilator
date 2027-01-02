use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;

#[tokio::test]
async fn streams_pieces_split_anywhere() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let _ = socket.read(&mut [0u8; 8192]);
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"₹ hel\"}}]}\n\n\
                    : keep-alive\n\
                    data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\ndata: [DONE]\n";
        write!(socket, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").unwrap();
        for piece in body.as_bytes().chunks(7) {
            socket.write_all(piece).unwrap();
            socket.flush().unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    let mut text = String::new();
    stream(&url, "k", &json!({}), |p| text.push_str(&p))
        .await
        .unwrap();
    assert_eq!(text, "₹ hello");
}

#[test]
fn reads_only_sensible_trade_blocks() {
    let reply = "Here it is.\n```trade\n{\"side\":\"long\",\"entry\":100,\"stopLoss\":99,\"takeProfit\":103}\n```";
    let (text, trade) = split_reply(reply);
    assert_eq!(text, "Here it is.");
    assert_eq!(trade.unwrap().take_profit, 103.0);
    // stop on the wrong side
    let bad = reply.replace("99", "101");
    assert!(split_reply(&bad).1.is_none());
    assert!(split_reply("plain").1.is_none());
}

#[test]
fn openrouter_offers_only_free_models() {
    let body = json!({"data": [{"id": "b/paid"}, {"id": "a/x:free"}, {"id": "x/whisper:free"}]});
    assert_eq!(
        pick_models(Provider::OpenRouter, &body),
        ["openrouter/free", "a/x:free"]
    );
}

#[test]
fn keys_never_print_and_account_ids_are_checked() {
    let key = Key {
        key: "sk-secret".into(),
        account: String::new(),
    };
    assert_eq!(format!("{key:?}"), "Key(hidden)");
    assert!(base(Provider::Cloudflare, "a/../b").is_err());
}
