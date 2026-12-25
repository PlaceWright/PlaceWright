//! Requests against a small web server on this machine.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::time::{Duration, Instant};

use placewright_roles::{
    FilterRequest, TextContext, UserId, Web, WebAnswer, WebError, WebHeader, WebMethod, WebRequest,
};
use placewright_web::{text_filter, Reach, WebClient};

/// A request as the server heard it.
struct Heard {
    line: String,
    headers: String,
    body: Vec<u8>,
}

/// Serves `answer` to every request until the test ends.
fn serve(answer: impl Fn(&Heard) -> Vec<u8> + Send + 'static) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let mut headers = String::new();
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                headers.push_str(&header.to_ascii_lowercase());
            }
            let length = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .map_or(0, |n| n.trim().parse().unwrap());
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let heard = Heard {
                line: line.trim().to_owned(),
                headers,
                body,
            };
            let _ = stream.write_all(&answer(&heard));
        }
    });
    address
}

fn said(status: &str, headers: &str, body: &str) -> Vec<u8> {
    let length = body.len();
    format!(
        "HTTP/1.1 {status}\r\n{headers}content-length: {length}\r\nconnection: close\r\n\r\n{body}"
    )
    .into_bytes()
}

fn asked(method: WebMethod, url: String) -> WebRequest {
    WebRequest {
        method,
        url,
        headers: Vec::new(),
        body: Vec::new(),
        gzip: false,
        timeout_ms: 20_000,
    }
}

fn ask(reach: Reach, request: WebRequest) -> Result<WebAnswer, WebError> {
    let mut client = WebClient::new(reach);
    let id = client.request(request);
    let end = Instant::now() + Duration::from_secs(40);
    while Instant::now() < end {
        if let Some((answered, answer)) = client.poll().pop() {
            assert_eq!(answered, id);
            return answer;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("no answer");
}

fn text(answer: &WebAnswer) -> &str {
    std::str::from_utf8(&answer.body).unwrap()
}

#[test]
fn every_method_is_sent_with_its_headers_and_body() {
    let server = serve(|heard| {
        let body = String::from_utf8_lossy(&heard.body);
        let key = heard.headers.contains("x-key: abc");
        said(
            "200 OK",
            "X-One: a\r\nX-One: b\r\n",
            &format!("{} {key} {body}", heard.line),
        )
    });
    for method in WebMethod::ALL {
        let mut request = asked(method, format!("http://{server}/a?b=c%20d"));
        request.headers.push(WebHeader {
            name: "X-Key".to_owned(),
            value: "abc".to_owned(),
            secret: false,
        });
        if !method.is_bare() {
            request.body = b"hello".to_vec();
        }
        let answer = ask(Reach::Everywhere, request).unwrap();
        assert_eq!((answer.status, answer.message.as_str()), (200, "OK"));
        let sent = if method.is_bare() { "" } else { "hello" };
        if method != WebMethod::Head {
            let line = format!("{} /a?b=c%20d HTTP/1.1 true {sent}", method.name());
            assert_eq!(text(&answer), line);
        }
        let one = answer.headers.iter().find(|(name, _)| name == "x-one");
        assert_eq!(one.unwrap().1, "a, b");
    }
}

#[test]
fn any_status_is_an_answer() {
    let server = serve(|_| said("404 Not Found", "", "gone"));
    let answer = ask(
        Reach::Everywhere,
        asked(WebMethod::Get, format!("http://{server}/")),
    );
    let answer = answer.unwrap();
    assert_eq!((answer.status, answer.message.as_str()), (404, "Not Found"));
    assert_eq!(text(&answer), "gone");
}

#[test]
fn a_body_is_packed_when_asked() {
    let server = serve(|heard| {
        let mut body = String::new();
        let packed = heard.headers.contains("content-encoding: gzip");
        flate2::read::GzDecoder::new(&heard.body[..])
            .read_to_string(&mut body)
            .unwrap();
        said("200 OK", "", &format!("{packed} {}", body.len()))
    });
    let mut request = asked(WebMethod::Post, format!("http://{server}/"));
    request.body = vec![b'a'; 5000];
    request.gzip = true;
    let answer = ask(Reach::Everywhere, request).unwrap();
    assert_eq!(text(&answer), "true 5000");
}

#[test]
fn a_secret_does_not_follow_a_request_to_another_host() {
    let other = serve(|heard| {
        let secret = heard.headers.contains("hidden");
        let plain = heard.headers.contains("x-plain");
        said("200 OK", "", &format!("{} {secret} {plain}", heard.line))
    });
    let first = serve(move |heard| match heard.line.split(' ').nth(1) {
        Some("/here") => said("302 Found", "Location: /there\r\n", ""),
        Some("/there") => {
            let secret = heard.headers.contains("hidden");
            said("200 OK", "", &format!("{} {secret}", heard.line))
        }
        _ => said(
            "307 Temporary Redirect",
            &format!("Location: http://{other}/x\r\n"),
            "",
        ),
    });
    let header = |name: &str, value: &str, secret| WebHeader {
        name: name.to_owned(),
        value: value.to_owned(),
        secret,
    };
    let mut request = asked(WebMethod::Post, format!("http://{first}/away"));
    request.headers = vec![
        header("X-Key", "hidden", true),
        header("Authorization", "hidden", false),
        header("X-Plain", "1", false),
    ];
    let answer = ask(Reach::Everywhere, request.clone()).unwrap();
    assert_eq!(text(&answer), "POST /x HTTP/1.1 false true");
    // On the same host it stays, and a POST that is answered 302 goes on as a GET.
    request.url = format!("http://{first}/here");
    let answer = ask(Reach::Everywhere, request).unwrap();
    assert_eq!(text(&answer), "GET /there HTTP/1.1 true");
}

#[test]
fn a_request_sent_round_and_round_ends() {
    let server = serve(|_| said("302 Found", "Location: /\r\n", ""));
    let request = asked(WebMethod::Get, format!("http://{server}/"));
    assert_eq!(
        ask(Reach::Everywhere, request),
        Err(WebError::TooManyRedirects)
    );
    let server = serve(|_| said("302 Found", "Location: file:///etc\r\n", ""));
    let request = asked(WebMethod::Get, format!("http://{server}/"));
    assert_eq!(
        ask(Reach::Everywhere, request),
        Err(WebError::InvalidRedirect)
    );
}

#[test]
fn a_script_reaches_neither_this_machine_nor_a_blocked_port() {
    for (url, why) in [
        ("http://127.0.0.1/", WebError::PrivateAddress),
        ("http://127.0.0.1:8080/", WebError::PrivateAddress),
        ("http://localhost:8080/", WebError::PrivateAddress),
        ("http://[::1]:8080/", WebError::PrivateAddress),
        ("http://2130706433/", WebError::PrivateAddress),
        ("http://0x7f.1/", WebError::PrivateAddress),
        ("http://169.254.169.254/latest", WebError::PrivateAddress),
        ("http://example.com:22/", WebError::ForbiddenPort),
        ("http://example.com:1194/", WebError::ForbiddenPort),
        ("ftp://example.com/", WebError::InvalidUrl),
        ("nonsense", WebError::InvalidUrl),
    ] {
        let answer = ask(Reach::Public, asked(WebMethod::Get, url.to_owned()));
        assert_eq!(answer, Err(why), "{url}");
    }
}

#[test]
fn what_never_answers_is_an_error() {
    // Nothing listens on a port that was just given back.
    let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    let mut request = asked(WebMethod::Get, format!("http://{}/", free.unwrap()));
    assert_eq!(
        ask(Reach::Everywhere, request.clone()),
        Err(WebError::ConnectFail)
    );
    let slow = serve(|_| {
        std::thread::sleep(Duration::from_secs(5));
        Vec::new()
    });
    request.url = format!("http://{slow}/");
    request.timeout_ms = 200;
    assert_eq!(ask(Reach::Everywhere, request), Err(WebError::TimedOut));
}

fn filtered(setting: &str) -> Result<String, String> {
    let mut filter = text_filter(setting, |_| Ok("darn".to_owned()))?;
    filter.request(FilterRequest {
        text: "darn \"it\"".to_owned(),
        from: UserId(7),
        to: Some(UserId(9)),
        context: TextContext::Private,
    });
    loop {
        if let Some((_, answer)) = filter.poll().pop() {
            return answer;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_service_filters_texts() {
    let server = serve(|heard| {
        let heard: serde_json::Value = serde_json::from_slice(&heard.body).unwrap();
        let expected = serde_json::json!({
            "text": "darn \"it\"", "from": 7, "to": 9, "context": "private",
        });
        assert_eq!(heard, expected);
        said("200 OK", "", r#"{"text": "**** it"}"#)
    });
    assert_eq!(
        filtered(&format!("http://{server}/filter")),
        Ok("**** it".to_owned())
    );
    for (status, body, why) in [
        ("500 Oh", "", "the text filter answered 500"),
        ("200 OK", "{}", "the text filter answered with no text"),
        ("200 OK", "nope", "the text filter answered with no text"),
    ] {
        let server = serve(move |_| said(status, "", body));
        assert_eq!(filtered(&format!("http://{server}/")), Err(why.to_owned()));
    }
}

#[test]
fn a_file_of_words_filters_texts() {
    assert_eq!(filtered("words.txt"), Ok("#### \"it\"".to_owned()));
    let bad = text_filter("ftp://words", |_| Ok(String::new()));
    assert!(bad.is_err_and(|why| why.contains("http")));
}
