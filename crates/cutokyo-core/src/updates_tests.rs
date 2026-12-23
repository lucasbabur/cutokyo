//! GitHub's answers, imitated by a local socket. No test here leaves the machine.
use std::{
    io::{Read, Write},
    net::{Shutdown, TcpListener},
    thread::JoinHandle,
};

use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Answers one request with `response` and returns what was asked.
fn github(response: String) -> Result<(String, JoinHandle<String>), std::io::Error> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = format!("http://{}/latest", listener.local_addr()?);
    let asked = std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return String::new();
        };
        let mut request = Vec::new();
        let mut buffer = [0_u8; 1024];
        while !request.ends_with(b"\r\n\r\n") {
            match stream.read(&mut buffer) {
                Ok(read @ 1..) => request.extend_from_slice(&buffer[..read]),
                _ => break,
            }
        }
        // The client may hang up early on an answer it refuses.
        let _written = stream.write_all(response.as_bytes());
        let _shut = stream.shutdown(Shutdown::Write);
        String::from_utf8_lossy(&request).into_owned()
    });
    Ok((address, asked))
}

fn answer(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn outcome(response: String) -> Result<Result<UpdateCheck, UpdateCheckError>, std::io::Error> {
    let (address, _asked) = github(response)?;
    Ok(check_at(&address, "0.5.2"))
}

#[test]
fn the_request_says_nothing_about_the_person_or_the_installation() -> TestResult {
    let (address, asked) = github(answer(
        "200 OK",
        "",
        r#"{"tag_name":"v0.6.0","html_url":"https://example.invalid","body":"notes"}"#,
    ))?;
    assert_eq!(
        check_at(&address, "0.5.2"),
        Ok(UpdateCheck::Available("0.6.0".to_owned()))
    );
    let asked = asked.join().map_err(|_| "the server stopped")?;
    let mut lines = asked.trim_end().lines();
    assert_eq!(lines.next(), Some("GET /latest HTTP/1.1"));
    let mut headers = lines.map(str::to_lowercase).collect::<Vec<_>>();
    headers.sort();
    let host = address
        .trim_start_matches("http://")
        .trim_end_matches("/latest");
    assert_eq!(
        headers,
        [
            "accept: application/vnd.github+json".to_owned(),
            format!("host: {host}"),
            "user-agent: cutokyo".to_owned(),
        ]
    );
    Ok(())
}

#[test]
fn versions_compare_by_number_and_pre_release() {
    let available = |version: &str| Ok(UpdateCheck::Available(version.to_owned()));
    let ahead = |version: &str| Ok(UpdateCheck::Ahead(version.to_owned()));
    for (installed, tag, expected) in [
        ("0.5.2", "v0.5.2", Ok(UpdateCheck::Current)),
        ("0.5.2", "0.5.2", Ok(UpdateCheck::Current)),
        ("0.9.0", "v0.10.0", available("0.10.0")),
        ("0.10.0", "v0.9.9", ahead("0.9.9")),
        ("0.5.9", "v0.5.10", available("0.5.10")),
        ("0.6.0-rc.1", "v0.6.0", available("0.6.0")),
        ("0.6.0-rc.2", "v0.6.0-rc.10", available("0.6.0-rc.10")),
        ("0.6.0-rc.1", "v0.5.2", ahead("0.5.2")),
        ("0.6.0", "v0.6.0-rc.1", ahead("0.6.0-rc.1")),
        ("0.5.2", "v0.5.2+build.7", Ok(UpdateCheck::Current)),
        ("0.5.2", "nightly", Err(UpdateCheckError::Unreadable)),
        ("0.5.2", "v0.6", Err(UpdateCheckError::Unreadable)),
        ("0.5.2", "", Err(UpdateCheckError::Unreadable)),
    ] {
        assert_eq!(compare(installed, tag), expected, "{installed} and {tag}");
    }
}

#[test]
fn a_refusal_for_volume_is_told_apart_from_other_refusals() -> TestResult {
    for (status, headers, expected) in [
        (
            "403 Forbidden",
            "X-RateLimit-Remaining: 0\r\n",
            UpdateCheckError::RateLimited,
        ),
        (
            "403 Forbidden",
            "Retry-After: 60\r\n",
            UpdateCheckError::RateLimited,
        ),
        ("429 Too Many Requests", "", UpdateCheckError::RateLimited),
        (
            "403 Forbidden",
            "X-RateLimit-Remaining: 59\r\n",
            UpdateCheckError::Unreadable,
        ),
        ("404 Not Found", "", UpdateCheckError::Unreadable),
        (
            "500 Internal Server Error",
            "",
            UpdateCheckError::Unreadable,
        ),
    ] {
        assert_eq!(
            outcome(answer(status, headers, "{}"))?,
            Err(expected),
            "{status} {headers}"
        );
    }
    Ok(())
}

#[test]
fn a_strange_answer_is_never_read_as_up_to_date() -> TestResult {
    let oversized = format!(
        r#"{{"tag_name":"v0.5.2","body":"{}"}}"#,
        "x".repeat(MAX_ANSWER)
    );
    for body in [
        "",
        "<html>Sign in to this network</html>",
        "[]",
        "{}",
        r#"{"tag_name":null}"#,
        r#"{"tag_name":"latest"}"#,
        &oversized,
    ] {
        assert_eq!(
            outcome(answer("200 OK", "", body))?,
            Err(UpdateCheckError::Unreadable),
            "{}",
            &body[..body.len().min(60)]
        );
    }
    Ok(())
}

#[test]
fn no_answer_is_reported_as_unreachable() -> TestResult {
    let closed = {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        format!("http://{}/latest", listener.local_addr()?)
    };
    assert_eq!(
        check_at(&closed, "0.5.2"),
        Err(UpdateCheckError::Unreachable)
    );
    // A listener that never accepts still completes the connection.
    let silent = TcpListener::bind("127.0.0.1:0")?;
    assert_eq!(
        check_at(&format!("http://{}/latest", silent.local_addr()?), "0.5.2"),
        Err(UpdateCheckError::Unreachable)
    );
    let cut_short =
        "HTTP/1.1 200 OK\r\nContent-Length: 500\r\nConnection: close\r\n\r\n{\"tag_name\":";
    assert_eq!(
        outcome(cut_short.to_owned())?,
        Err(UpdateCheckError::Unreachable)
    );
    Ok(())
}
