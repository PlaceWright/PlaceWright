//! The admin panel's door, over HTTP against a server process: that nothing listens before
//! it has a password or once it is turned off, and each guard of
//! `.claude/docs/design/admin-panel.md`, "Keeping others out". What depends on the clock is
//! tested with a clock of its own in the admin crate.
//!
//! The last test drives the page in headless Chrome at a computer's and a phone's width,
//! so it is ignored by default: `scripts/browser-check.sh` runs it.

#[path = "admin/erasing.rs"]
mod erasing;
#[path = "admin/running.rs"]
mod running;
mod support;

#[path = "admin/data.rs"]
mod data;
#[path = "admin/log.rs"]
mod log;

#[cfg(target_os = "linux")]
use std::io::Read;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use support::panel::{
    admin, free_port, panel_of, set_password, Hosted, NAME, OTHER_PASSWORD, PASSWORD,
};
use support::{chrome, folder, place, server, Coordinator, Process};

/// Windows takes two seconds to refuse a connection to a closed port.
fn listens(at: SocketAddr) -> bool {
    TcpStream::connect_timeout(&at, Duration::from_millis(200)).is_ok()
}

#[test]
fn nothing_listens_until_there_is_a_password_or_once_it_is_turned_off() {
    let dir = folder("admin", "none");
    let place = place(&dir);
    let save = dir.join("save");
    let at = free_port();
    let listen = at.to_string();
    let args = ["coordinator", &place, "--plain-http", "--admin-listen"];
    let game = Coordinator::start(&[&args[..], &[&listen]].concat(), save.clone());
    game.process
        .wait_for("no admin panel, as it has no password");
    assert!(!listens(at));
    assert!(!save.join("admin.sqlite").exists());

    // A password that will not do sets nothing.
    for (wrong, why) in [("short", "14"), ("Password123456!", "common")] {
        let done = admin(&["set-password"], &save, &format!("{NAME}\n{wrong}\n"));
        assert!(!done.status.success());
        let said = String::from_utf8_lossy(&done.stderr).into_owned();
        assert!(said.contains(why) && !said.contains(wrong), "{said}");
    }
    let done = admin(&["set-password", NAME, PASSWORD], &save, "");
    assert_eq!(done.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&done.stderr).contains(PASSWORD));
    std::thread::sleep(Duration::from_millis(600));
    assert!(!listens(at));

    // One set while the game runs is taken up, from a shell of Windows' too.
    let typed = format!("\u{feff}{NAME}\r\n{PASSWORD}\r\n");
    assert!(admin(&["set-password"], &save, &typed).status.success());
    assert_eq!(panel_of(&game.process), at);
    let mut hosted = Hosted { game, panel: at };
    hosted.sign_in(PASSWORD);
    assert!(hosted.game.process.ask_to_stop().success());
    assert!(!listens(at));

    // Turned off, by the flag or by the file, it listens with no password of any kind.
    let off = [&args[..], &[&listen, "--no-admin-panel"]].concat();
    let game = Coordinator::start(&off, save.clone());
    std::thread::sleep(Duration::from_millis(600));
    assert!(!listens(at));
    assert!(!game.process.said().contains("admin panel"));
    drop(game);
    let config = dir.join("server.toml");
    let text = format!(
        "pack = \"place.rbxlx\"\nplain-http = true\nadmin-listen = \"{at}\"\nsave = \"save\"\n"
    );
    std::fs::write(&config, text.clone() + "admin-panel = false\n").unwrap();
    let mut process = Process::start(server().args(["run", "--config"]).arg(&config));
    process.coordinator_address();
    std::thread::sleep(Duration::from_millis(600));
    assert!(!listens(at));
    drop(process);
    // The command says so, and finds the save folder the file names.
    let set = |config: &Path| {
        let mut child = server()
            .args(["admin", "set-password", "--config"])
            .arg(config)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        write!(input, "{NAME}\n{OTHER_PASSWORD}\n").unwrap();
        drop(input);
        let done = child.wait_with_output().unwrap();
        assert!(done.status.success());
        String::from_utf8(done.stderr).unwrap()
    };
    let said = set(&config);
    assert!(said.contains("turned off"), "{said}");
    assert!(said.contains("admin-panel = true"), "{said}");
    std::fs::write(&config, text + "admin-panel = true\n").unwrap();
    assert!(set(&config).contains("takes it up at once"));
    let mut process = Process::start(server().args(["run", "--config"]).arg(&config));
    let url = process.coordinator_address();
    assert_eq!(panel_of(&process), at);
    let game = Coordinator {
        process,
        save,
        url: placewright_http::CoordinatorUrl::parse(&url).unwrap(),
        key: None,
    };
    Hosted { game, panel: at }.sign_in(OTHER_PASSWORD);
}

#[test]
fn a_port_that_is_taken_stops_the_game_only_if_the_host_chose_it() {
    let dir = folder("admin", "taken");
    let place = place(&dir);
    let save = dir.join("save");
    // Held by this test, or by whoever has it already: it is taken either way.
    let _held = TcpListener::bind("127.0.0.1:50443");
    let wrong = |more: &[&str]| {
        let output = server()
            .args(["run", &place, "--plain-http", "--save"])
            .arg(&save)
            .args(more)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty(), "the game never started");
        String::from_utf8(output.stderr).unwrap()
    };
    let given = ["--admin-listen", "127.0.0.1:50443"];
    assert!(wrong(&given).contains("`admin-listen`"));
    std::fs::create_dir_all(&save).unwrap();
    set_password(&save, NAME, PASSWORD);
    assert!(wrong(&given).contains("`admin-listen`"));
    let game = Coordinator::start(&["run", &place, "--plain-http"], save.clone());
    game.process.wait_for("warning: no admin panel");
    assert_eq!(game.servers(), 0);
}

/// Linux alone: on Windows a program that listens beyond this machine has the firewall ask
/// whoever is at it.
#[cfg(target_os = "linux")]
#[test]
fn opened_to_the_network_it_speaks_https_alone() {
    // The coordinator itself speaks plain HTTP, to a proxy: the panel does not.
    let hosted = Hosted::start("open", &["--admin-listen", "0.0.0.0:0"]);
    let line = hosted.game.process.wait_for("the admin panel is at ");
    assert!(line.contains("https://0.0.0.0:"), "{line}");
    let port = hosted.panel.port();
    let mut plain = TcpStream::connect(("127.0.0.1", port)).unwrap();
    // In one piece: the panel hangs up at the first that is not TLS.
    let request = format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    plain.write_all(request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    let _ = plain.read_to_end(&mut answer);
    assert!(!answer.starts_with(b"HTTP"), "{answer:?}");
    let key = std::fs::read_to_string(hosted.game.save.join(placewright_http::PUBLIC_FILE));
    let key = placewright_http::GamePublicKey::from_hex(&key.unwrap());
    let url = placewright_http::CoordinatorUrl::parse(&format!("https://127.0.0.1:{port}"));
    let client = placewright_http::HttpsClient::new(url.unwrap(), key).unwrap();
    let (status, body) = client.request("GET", "/v1/admin/front", None).unwrap();
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
}

#[test]
fn a_public_origin_in_the_clear_is_refused() {
    let dir = folder("admin", "clear");
    let place = place(&dir);
    let output = server()
        .args(["run", &place, "--admin-origin", "http://play.example.com"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("in the clear"), "{said}");
}

#[test]
fn the_page_is_served_at_both_its_addresses_and_guarded() {
    let hosted = Hosted::start("page", &[]);
    for root in ["/", "/admin/"] {
        let page = hosted.get(root, "");
        assert_eq!(page.status, 200);
        assert!(page.body.contains("<title>Server admin</title>"));
        for file in ["page.js", "page.css", "screens/access.js", "logo.svg"] {
            assert_eq!(hosted.get(&format!("{root}{file}"), "").status, 200);
        }
        // Its own files alone, and no frame.
        let policy = page.header("content-security-policy");
        for rule in [
            "default-src 'none'",
            "script-src 'self'",
            "frame-ancestors 'none'",
        ] {
            assert!(policy.contains(rule), "{policy}");
        }
        assert!(!policy.contains("unsafe"), "{policy}");
    }
    let moved = hosted.get("/admin", "");
    assert_eq!((moved.status, moved.header("location")), (308, "/admin/"));
    // The API has one address, which a proxy can tell from the game's.
    assert_eq!(hosted.get("/admin/v1/admin/front", "").status, 404);
    let front = hosted.get("/v1/admin/front", "");
    assert_eq!(front.json()["name"], "place");
    assert_eq!(front.header("cache-control"), "no-store");

    // Nothing of a screen is told to whoever has not signed in.
    for path in ["/v1/admin/game", "/v1/admin/who", "/v1/admin/access"] {
        assert_eq!(hosted.get(path, "").status, 401, "{path}");
        let guess = format!(
            "placewright-admin-{}={}",
            hosted.panel.port(),
            "0".repeat(64)
        );
        assert_eq!(hosted.get(path, &guess).status, 401, "{path}");
    }
    let cookie = hosted.sign_in(PASSWORD);
    let game = hosted.get("/v1/admin/game", &cookie).json();
    assert_eq!(game["state"], "Running");
    assert_eq!((&game["players"], &game["servers"]), (&json!(0), &json!(0)));
    assert!(game["version"]
        .as_str()
        .unwrap()
        .starts_with("PlaceWright "));
}

#[test]
fn a_packaged_games_name_icon_and_build_head_its_page() {
    let hosted = Hosted::packaged("packaged", &["--admin-origin", "https://play.example.com"]);
    let front = hosted.get("/v1/admin/front", "").json();
    assert_eq!(front["name"], "Car Driving");
    let icon = hosted.get("/v1/admin/icon", "");
    assert_eq!(
        (icon.status, icon.header("content-type")),
        (200, "image/png")
    );
    let game = hosted
        .get("/v1/admin/game", &hosted.sign_in(PASSWORD))
        .json();
    assert!(game["version"].as_str().unwrap().starts_with("Build "));
}

#[test]
fn another_sites_page_and_a_name_pointed_here_are_refused() {
    let hosted = Hosted::start("sites", &[]);
    let host = hosted.panel.to_string();
    let origin = format!("http://{host}");
    let body = json!({ "name": NAME, "password": PASSWORD }).to_string();
    let json = ("Content-Type", "application/json");
    let path = "/v1/admin/sign-in";
    // A name that somebody's name server points at this machine.
    for host in ["evil.example", "localhost.evil.example:80"] {
        for path in ["/", "/v1/admin/front"] {
            assert_eq!(hosted.raw("GET", path, &[("Host", host)], "").status, 421);
        }
    }
    assert_eq!(hosted.raw("GET", "/", &[], "").status, 421);
    let refused = |headers: &[(&str, &str)]| hosted.raw("POST", path, headers, &body).status;
    for other in ["https://evil.example", "http://127.0.0.1:1", "null"] {
        let headers = [("Host", host.as_str()), ("Origin", other), json];
        assert_eq!(refused(&headers), 403, "{other}");
    }
    assert_eq!(refused(&[("Host", &host), json]), 403, "no origin");
    for kind in ["text/plain", "application/x-www-form-urlencoded", ""] {
        let headers = [
            ("Host", host.as_str()),
            ("Origin", &origin),
            ("Content-Type", kind),
        ];
        assert_eq!(refused(&headers), 403, "{kind}");
    }
    let asks = hosted.raw(
        "OPTIONS",
        path,
        &[("Host", &host), ("Origin", "https://a.b")],
        "",
    );
    assert_eq!(asks.status, 403);
    assert_eq!(asks.header("access-control-allow-origin"), "");
    assert_eq!(refused(&[("Host", &host), ("Origin", &origin), json]), 200);
    // An SSH tunnel may end at another port.
    let tunnel = [
        ("Host", "localhost:6000"),
        ("Origin", "http://localhost:6000"),
        json,
    ];
    assert_eq!(refused(&tunnel), 200);
}

#[test]
fn the_cookie_is_the_pages_alone_and_secure_where_the_page_is() {
    let public = "https://play.example.com";
    let hosted = Hosted::start("cookie", &["--admin-origin", public]);
    let here = hosted.panel.to_string();
    let body = json!({ "name": NAME, "password": PASSWORD }).to_string();
    let own = format!("http://{here}");
    // Through a proxy that passes its own name on, through one that does not, and through
    // a tunnel beside them.
    for (host, origin, secure) in [
        ("play.example.com", public, true),
        (here.as_str(), public, true),
        (here.as_str(), own.as_str(), false),
    ] {
        let headers = [
            ("Host", host),
            ("Origin", origin),
            ("Content-Type", "application/json"),
        ];
        let answer = hosted.raw("POST", "/v1/admin/sign-in", &headers, &body);
        assert_eq!(answer.status, 200, "{host} {origin}");
        let cookie = answer.header("set-cookie");
        for part in ["; HttpOnly", "; SameSite=Strict", "; Path=/v1/admin/;"] {
            assert!(cookie.contains(part), "{cookie}");
        }
        assert_eq!(cookie.contains("; Secure"), secure, "{cookie}");
        assert!(hosted.is_signed_in(&answer.cookie()));
        // The page itself, as such a proxy asks for it.
        assert_eq!(
            hosted.raw("GET", "/admin/", &[("Host", host)], "").status,
            200
        );
    }
    assert!(hosted
        .game
        .process
        .said()
        .contains("https://play.example.com/admin/"));
    // What the file holds opens nothing.
    let token = hosted.sign_in(PASSWORD);
    let token = token.split_once('=').unwrap().1.to_owned();
    for file in ["admin.sqlite", "admin.sqlite-wal"] {
        let bytes = std::fs::read(hosted.game.save.join(file)).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(&token) && !text.contains(PASSWORD), "{file}");
        let raw: Vec<u8> = (0..32)
            .map(|i| u8::from_str_radix(&token[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        assert!(!bytes.windows(32).any(|part| part == raw), "{file}");
    }
}

#[test]
fn guessing_makes_an_address_wait_and_no_other() {
    let hosted = Hosted::start("guessing", &[]);
    let guesser = "1.1.1.1, 2001:db8::1";
    let wrong = hosted.try_from(guesser, NAME, "x");
    let nobody = hosted.try_from(guesser, "nobody", PASSWORD);
    // Nothing tells whether it was the name.
    assert_eq!((wrong.status, nobody.status), (403, 403));
    assert_eq!(wrong.body, nobody.body);
    for _ in 0..2 {
        assert_eq!(hosted.try_from(guesser, NAME, "x").status, 403);
    }
    // Another of the same /64, whatever it says of itself.
    let last = hosted.try_from("203.0.113.1, 2001:db8::ffff:2", NAME, "x");
    assert_eq!(last.status, 429);
    assert!(last.error().contains("15 minutes"), "{}", last.error());
    // The right password is not looked at either.
    let held = hosted.try_from(guesser, NAME, PASSWORD);
    assert_eq!(held.status, 429);
    let after: u64 = held.header("retry-after").parse().unwrap();
    assert!((800..=900).contains(&after), "{after}");
    // The name is not locked: the admin signs in from elsewhere.
    let answer = hosted.try_from("2001:db8:0:1::1", NAME, PASSWORD);
    assert_eq!(answer.status, 200);
    let cookie = hosted.sign_in(PASSWORD);
    let seen = hosted.get("/v1/admin/access", &cookie).json();
    let attempts = seen["attempts"].as_array().unwrap();
    let outcomes: Vec<_> = attempts
        .iter()
        .map(|a| a["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(outcomes[..3], ["signed-in", "signed-in", "must-wait"]);
    assert_eq!(outcomes[3..], ["wrong"; 5]);
    assert_eq!(attempts[3]["address"], "2001:db8::ffff:2");

    // The session is not enough to guess the password by.
    let body = json!({ "password": "x" });
    let path = "/v1/admin/access/sign-out-others";
    for _ in 0..4 {
        assert_eq!(hosted.send(path, &cookie, &body).status, 403);
    }
    assert_eq!(hosted.send(path, &cookie, &body).status, 429);
    let body = json!({ "password": PASSWORD });
    assert_eq!(hosted.send(path, &cookie, &body).status, 429);
}

#[test]
fn a_wrong_name_takes_as_long_as_a_wrong_password() {
    let hosted = Hosted::start("time", &[]);
    let shortest = |name: &str, net: u8| {
        let times = (1..=4).map(|n| {
            let began = Instant::now();
            let answer = hosted.try_from(&format!("10.0.{net}.{n}"), name, "x");
            assert_eq!(answer.status, 403);
            began.elapsed()
        });
        times.min().unwrap()
    };
    let (known, unknown) = (shortest(NAME, 1), shortest("nobody", 2));
    assert!(unknown * 4 > known, "{known:?} {unknown:?}");
}

#[test]
fn all_addresses_together_have_60_attempts_an_hour_but_for_the_admins_own() {
    let hosted = Hosted::start("hour", &[]);
    let own = "198.51.100.7";
    assert_eq!(hosted.try_from(own, NAME, PASSWORD).status, 200);
    for n in 1..60 {
        assert_eq!(
            hosted.try_from(&format!("10.0.0.{n}"), NAME, "x").status,
            403
        );
    }
    let full = hosted.try_from("10.0.0.60", NAME, PASSWORD);
    assert_eq!(full.status, 429);
    assert!(full.error().contains("from everywhere"), "{}", full.error());
    assert_eq!(hosted.try_from(own, NAME, PASSWORD).status, 200);
}

#[test]
fn attempts_made_at_once_are_counted_one_after_the_other() {
    let hosted = Hosted::start("at-once", &[]);
    let statuses: Vec<u16> = std::thread::scope(|scope| {
        let tries: Vec<_> = (0..12)
            .map(|_| scope.spawn(|| hosted.try_from("10.0.0.1", NAME, "x").status))
            .collect();
        tries.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(statuses.iter().filter(|status| **status == 403).count(), 4);
}

#[test]
fn admin_access_changes_ask_for_the_password_and_are_written_down() {
    let hosted = Hosted::start("access", &[]);
    let (first, second) = (hosted.sign_in(PASSWORD), hosted.sign_in(PASSWORD));
    let access = |cookie: &str| hosted.get("/v1/admin/access", cookie).json();
    assert_eq!(access(&first)["sessions"].as_array().unwrap().len(), 2);

    let limits = |password: &str, allowed: &str| {
        json!({ "password": password, "tries": 3, "wait": 60, "idle": 15, "life": 60,
                "allowed": allowed })
    };
    let change = |body: &Value| hosted.send("/v1/admin/access/limits", &first, body);
    assert_eq!(change(&limits("x", "")).status, 403);
    // One that shuts out who makes it.
    let out = change(&limits(PASSWORD, "203.0.113.0/24"));
    assert_eq!(out.status, 400);
    assert!(out.error().contains("shut you out"), "{}", out.error());
    assert_eq!(access(&first)["limits"]["tries"], 5);
    assert_eq!(change(&limits(PASSWORD, "127.0.0.1")).status, 200);
    assert_eq!(access(&first)["limits"]["allowed"], "127.0.0.1");
    // Elsewhere neither the password nor the session is enough.
    let elsewhere = "203.0.113.9";
    let refused = hosted.try_from(elsewhere, NAME, PASSWORD);
    assert_eq!(refused.status, 403);
    assert!(refused.error().contains("allow-any-address"));
    let host = hosted.panel.to_string();
    let headers = [
        ("Host", host.as_str()),
        ("Cookie", first.as_str()),
        ("X-Forwarded-For", elsewhere),
    ];
    assert_eq!(
        hosted.raw("GET", "/v1/admin/access", &headers, "").status,
        401
    );
    // Taken back at the server, while the game runs.
    let done = admin(&["allow-any-address"], &hosted.game.save, "");
    assert!(done.status.success());
    assert_eq!(hosted.try_from(elsewhere, NAME, PASSWORD).status, 200);

    let path = "/v1/admin/access/sign-out-others";
    assert_eq!(
        hosted
            .send(path, &first, &json!({ "password": "x" }))
            .status,
        403
    );
    assert!(hosted.is_signed_in(&second));
    let body = json!({ "password": PASSWORD });
    assert_eq!(hosted.send(path, &first, &body).status, 200);
    assert!(hosted.is_signed_in(&first) && !hosted.is_signed_in(&second));

    // A new password ends every session, and the page that set it goes on under another.
    let second = hosted.sign_in(PASSWORD);
    let login = |password: &str, new: &str| {
        let body = json!({ "password": password, "name": "<b>ada</b>", "new_password": new });
        hosted.send("/v1/admin/access/login", &first, &body)
    };
    assert_eq!(login("x", OTHER_PASSWORD).status, 403);
    assert!(login(PASSWORD, "too short").error().contains("14"));
    assert!(login(PASSWORD, "passwordpassword")
        .error()
        .contains("common"));
    let changed = login(PASSWORD, OTHER_PASSWORD);
    assert_eq!(changed.status, 200, "{}", changed.body);
    assert!(!hosted.is_signed_in(&first) && !hosted.is_signed_in(&second));
    let now = changed.cookie();
    assert!(hosted.is_signed_in(&now));
    assert_eq!(hosted.try_from("", NAME, PASSWORD).status, 403);

    let done = access(&now)["actions"].as_array().unwrap().clone();
    let done: Vec<_> = done.iter().map(|a| a["action"].as_str().unwrap()).collect();
    assert_eq!(
        done[0],
        "Changed the username to <b>ada</b>, and the password"
    );
    assert_eq!(done[1], "Signed out every other session");
    assert!(done[2].starts_with("Allowed any address"), "{done:?}");
    assert!(
        done[3].contains("the wait from 15 minutes to 60 minutes"),
        "{done:?}"
    );
    assert!(done[3].contains("the addresses allowed from any to 127.0.0.1"));
    assert!(done[4].starts_with("Set the username"), "{done:?}");

    // Signing out ends it, and so does a password set at the server.
    assert_eq!(
        hosted.send("/v1/admin/sign-out", &now, &json!({})).status,
        200
    );
    assert!(!hosted.is_signed_in(&now));
    let answer = hosted.try_from("", "<b>ada</b>", OTHER_PASSWORD);
    let again = answer.cookie();
    assert!(hosted.is_signed_in(&again));
    set_password(&hosted.game.save, NAME, PASSWORD);
    assert!(!hosted.is_signed_in(&again));
    hosted.sign_in(PASSWORD);
}

/// The page in headless Chrome at 1360 and 390 pixels wide, as `tests/browser/admin.mjs`
/// drives it: a wrong password, the sign-in, every tab, a user name that is markup, a new
/// password and the sign-out, at both of the page's addresses. Its pictures are in
/// `target/tmp/admin/browser/page`, and those of a game with an icon in `icon/page`.
#[test]
#[ignore = "needs Chrome and Node: scripts/browser-check.sh"]
fn the_page_signs_in_changes_the_password_and_signs_out() {
    for hosted in [Hosted::start("browser", &[]), Hosted::packaged("icon", &[])] {
        drive_the_page(&hosted);
    }
}

fn drive_the_page(hosted: &Hosted) {
    let given = [NAME, PASSWORD, OTHER_PASSWORD];
    drive(hosted, Path::new("admin.mjs"), &given);
}

/// Has a script of `tests/browser` drive the page in headless Chrome, with a folder for its
/// pictures, and what is given.
fn drive(hosted: &Hosted, script: &Path, given: &[&str]) {
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/browser");
    let of_demo = script == Path::new("admin-demo.mjs");
    let pictures = if of_demo { "demo" } else { "page" };
    let work: PathBuf = hosted.game.save.with_file_name(pictures);
    let output = Command::new("node")
        .arg(scripts.join(script))
        .arg(format!("http://{}", hosted.panel))
        .arg(chrome())
        .arg(&work)
        .args(given)
        .output()
        .expect("node runs");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    println!("{said}");
    let done = said
        .lines()
        .find_map(|line| line.strip_prefix("ADMIN-DONE "));
    let done: Value = serde_json::from_str(done.expect("the script ends")).unwrap();
    assert_eq!(done["ok"], true, "{said}");
}
