//! Mail over real SMTP (our lettre transport inside Laravel's mailer), against a tiny SMTP sink
//! on 127.0.0.1, and the `[mail] url` drivers. Ported from the toolkit's `mail` tests.

mod common;

use std::sync::{Arc, Mutex};

use common::TestApp;
use serde_json::json;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

/// An SMTP server that accepts every mail and keeps its raw message.
async fn sink() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("smtp://127.0.0.1:{}", listener.local_addr().expect("addr").port());
    let got = Arc::new(Mutex::new(Vec::new()));
    let kept = got.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let kept = kept.clone();
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                let _ = write.write_all(b"220 sink\r\n").await;
                while let Ok(Some(line)) = lines.next_line().await {
                    let verb = line.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
                    let reply: &[u8] = match verb.as_str() {
                        "EHLO" | "HELO" => b"250 sink\r\n",
                        "DATA" => {
                            let _ = write.write_all(b"354 go\r\n").await;
                            let mut raw = String::new();
                            while let Ok(Some(l)) = lines.next_line().await {
                                if l == "." {
                                    break;
                                }
                                raw.push_str(&l);
                                raw.push('\n');
                            }
                            kept.lock().expect("lock").push(raw);
                            b"250 kept\r\n"
                        }
                        "QUIT" => {
                            let _ = write.write_all(b"221 bye\r\n").await;
                            break;
                        }
                        _ => b"250 ok\r\n",
                    };
                    let _ = write.write_all(reply).await;
                }
            });
        }
    });
    (url, got)
}

/// A raw message with quoted-printable soft breaks and `=3D` undone, so links read whole.
fn plain(raw: &str) -> String {
    raw.replace("=\n", "").replace("=3D", "=")
}

fn find<'a>(mail: &'a [String], subject: &str) -> &'a str {
    mail.iter()
        .find(|m| m.contains(&format!("Subject: {subject}")))
        .unwrap_or_else(|| panic!("no mail `{subject}` in {mail:#?}"))
}

#[tokio::test]
async fn verify_reset_and_alert_mail_go_out_over_smtp() {
    let (url, got) = sink().await;
    let t = TestApp::with(|c| {
        c.mail.url = url.into();
        c.mail.from = "intf <noreply@intf.test>".into();
    })
    .await;

    t.register_sam().await;
    t.new_browser();
    t.post("/forgot-password", json!({ "email": "sam@example.com" })).await;
    let to = "ops@example.com";
    let message = server::alerts::send::Message {
        title: "pi is offline",
        body: "No heartbeat for 2 minutes.",
        link: Some("http://localhost:3000/pools/p/machines/m"),
        event: "opened",
        id: "d1",
    };
    let channel = server::alerts::channels::ChannelConfig::Email { to: to.into() };
    t.laravel.scope(async || server::alerts::send::send(&t.app, &channel, &message).await).await.expect("alert mail");

    let mail: Vec<String> = got.lock().expect("lock").iter().map(|m| plain(m)).collect();
    let verify = find(&mail, "Verify your email address");
    assert!(verify.contains("To: sam@example.com"), "{verify}");
    assert!(verify.contains("From: intf <noreply@intf.test>"), "{verify}");
    assert!(verify.contains("http://localhost:3000/verify-email/"), "{verify}");
    let reset = find(&mail, "Reset your password");
    assert!(reset.contains("http://localhost:3000/reset-password/"), "{reset}");
    let alert = find(&mail, "pi is offline");
    assert!(alert.contains(&format!("To: {to}")), "{alert}");
    assert!(
        alert.contains("No heartbeat for 2 minutes.") && alert.contains("http://localhost:3000/pools/p/machines/m")
    );
    assert!(alert.contains("multipart/alternative"), "text and HTML parts: {alert}");
}

#[test]
fn urls_pick_the_driver() {
    let with = |url: &str, from: &str| {
        let mut cfg = common::config();
        cfg.mail.url = url.to_owned().into();
        cfg.mail.from = from.to_owned();
        server::framework::configure(&cfg).map(drop)?;
        server::mailer::from_env(&cfg.mail).map(drop).map_err(|e| server::error::AppError::Config(e.to_string()))
    };
    assert!(with("log", " hello@acme.test ").is_ok());
    assert!(with("smtp://user:pw@127.0.0.1:1025", "Acme <hello@acme.test>").is_ok());
    assert!(with("smtps://smtp.example.com", "hello@acme.test").is_ok());
    assert!(with("memory", "x@y.z").is_ok());
    assert!(with("http://x", "hello@acme.test").is_err());
    assert!(with("log", "nope").is_err(), "a sender that isn't an address");
    let Err(e) = with("smtp://user:s3cret@[bad", "hello@acme.test") else { panic!("bad url accepted") };
    assert!(!e.to_string().contains("s3cret"), "the password never shows: {e}");
}
