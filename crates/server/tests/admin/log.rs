//! The log and the samples, over HTTP against server processes: what an agent's servers
//! write, a flood, and a game that is started again; and their two screens in headless
//! Chrome.

use std::time::{SystemTime, UNIX_EPOCH};

use placewright_admin::samples::{fill, Figures, Minute, Source, MINUTE_MS};
use placewright_testkit::process::PATIENCE;

use super::*;

const MARKUP: &str = "<img src=x onerror=\"document.title='taken'\">";

/// Writes a script that every game server runs.
fn script(dir: &Path, source: &str) -> String {
    let path = dir.join("script.luau");
    std::fs::write(&path, source).unwrap();
    path.to_str().unwrap().to_owned()
}

/// Asks the log until there are so many lines or more.
fn lines(hosted: &Hosted, cookie: &str, asked: &str, least: usize) -> Vec<Value> {
    let began = Instant::now();
    loop {
        let answer = hosted.get(&format!("/v1/admin/log?{asked}"), cookie);
        assert_eq!(answer.status, 200, "{}", answer.body);
        let given = answer.json();
        assert_eq!(given["fault"], Value::Null);
        let found = given["lines"].as_array().unwrap();
        if found.len() >= least {
            return found.clone();
        }
        let said = hosted.game.process.said();
        assert!(began.elapsed() < PATIENCE, "{asked}: {given}\n{said}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Every file of the log, in one text.
fn kept(save: &Path) -> String {
    let files = std::fs::read_dir(save.join("log")).unwrap();
    let files = files.map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap());
    files.collect()
}

#[test]
fn a_scripts_error_on_an_agents_machine_is_found_by_its_words() {
    let dir = folder("admin", "agent-log");
    let save = dir.join("save");
    std::fs::create_dir_all(&save).unwrap();
    set_password(&save, NAME, PASSWORD);
    let args = ["coordinator", "--admin-listen", "127.0.0.1:0"];
    let game = Coordinator::start(&args, save.clone());
    let panel = panel_of(&game.process);
    let hosted = Hosted { game, panel };
    let text = format!("{MARKUP} \\27[31mred");
    let script = script(
        &dir,
        &format!(
            "print([[a\nb]])\nwarn('{}')\nlocal shop\nprint(shop.Price)",
            text.replace('\'', "\\'")
        ),
    );
    let place = place(&dir);
    let (url, secret) = (hosted.game.url.to_string(), save.join("agent-secret"));
    let secret_file = secret.to_str().unwrap();
    let key = save.join(placewright_http::PUBLIC_FILE);
    let agent = Process::start(
        server()
            .args(["agent", &place, "--coordinator", &url, "--agent-secret"])
            .args([secret_file, "--game-key", key.to_str().unwrap()])
            .args(["--server-host", "127.0.0.1", "--server-script", &script])
            .arg("--save")
            .arg(dir.join("agent")),
    );
    hosted.game.process.wait_for("agent 1 joined");
    hosted.game.join(1).unwrap();

    let cookie = hosted.sign_in(PASSWORD);
    assert_eq!(hosted.get("/v1/admin/log", "").status, 401);
    let found = lines(&hosted, &cookie, "level=error&words=price+INDEX+nil", 1);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["writer"], "server 1");
    assert!(
        found[0]["script"].as_str().unwrap().contains("script"),
        "{}",
        found[0]
    );
    // What a script prints on two lines is one of the log's.
    let printed = lines(&hosted, &cookie, "writer=server+1&scripts=true", 3);
    assert!(printed
        .iter()
        .any(|line| line["text"] == "a\nb" && line["level"] == "info"));
    let warned = printed
        .iter()
        .find(|line| line["level"] == "warning")
        .unwrap();
    assert_eq!(warned["text"], format!("{MARKUP} red"));
    // The agent's own words are by its machine's name.
    let own = lines(
        &hosted,
        &cookie,
        "writer=machine+127.0.0.1&words=started+game+server",
        1,
    );
    assert_eq!(own[0]["script"], Value::Null);
    // Its terminal has all of it, with nothing a terminal obeys, and a second line set in.
    agent.wait_for("attempt to index nil");
    let said = agent.said();
    assert!(said.contains("warning: <img"), "{said}");
    assert!(
        said.contains(" red") && !said.contains(['\u{1b}', '\u{1e}']),
        "{said}"
    );
    assert!(said.contains("a\n    b"), "{said}");
    for wrong in ["level=loud", "writer=nobody", "before=x", "most=x"] {
        assert_eq!(
            hosted
                .get(&format!("/v1/admin/log?{wrong}"), &cookie)
                .status,
            400
        );
    }
    let log = kept(&save);
    assert!(!log.contains(std::fs::read_to_string(&secret).unwrap().trim()));
    assert!(!log.contains(PASSWORD) && !log.contains(cookie.split_once('=').unwrap().1));
    agent.stop();
    hosted.game.process.stop();
}

#[test]
fn a_flood_is_bounded_and_holds_up_nobody() {
    let dir = folder("admin", "flood");
    let save = dir.join("save");
    std::fs::create_dir_all(&save).unwrap();
    set_password(&save, NAME, PASSWORD);
    let script = script(
        &dir,
        "local line = string.rep('x', 200)\nfor i = 1, 100000 do print(i, line) end\n\
         task.wait(6)\nprint('the flood is over')",
    );
    let hosted = Hosted::again(&dir, &["--server-script", &script]);
    let cookie = hosted.sign_in(PASSWORD);
    hosted.game.join(1).unwrap();
    let began = Instant::now();
    assert_eq!(hosted.game.servers(), 1);
    assert!(began.elapsed() < Duration::from_secs(5));
    lines(&hosted, &cookie, "words=the+flood+is+over", 1);
    let out = lines(&hosted, &cookie, "words=lines+were+left+out+of+the+log", 1);
    let out = out.iter().map(|line| {
        assert_eq!(line["writer"], "server 1");
        let text = line["text"].as_str().unwrap();
        text.split(' ').next().unwrap().parse::<u32>().unwrap()
    });
    assert!(out.sum::<u32>() > 90_000);
    let log = kept(&save);
    assert!(log.len() < 1024 * 1024, "{}", log.len());
    hosted.game.process.stop();
}

#[test]
fn the_log_and_the_charts_go_on_after_a_restart() {
    let dir = folder("admin", "log-again");
    let save = dir.join("save");
    std::fs::create_dir_all(&save).unwrap();
    set_password(&save, NAME, PASSWORD);
    let hosted = Hosted::again(&dir, &[]);
    let cookie = hosted.sign_in(PASSWORD);
    let measured = |hosted: &Hosted, cookie: &str| {
        let charts = hosted
            .get("/v1/admin/performance/charts?hours=1", cookie)
            .json();
        let values = charts["game"]["players"].as_array().unwrap();
        assert_eq!(values.len(), 60);
        let is = |value: &&Value| value.is_number();
        (values.iter().filter(is).count(), charts["lines"].clone())
    };
    let began = Instant::now();
    while measured(&hosted, &cookie).0 == 0 {
        assert!(began.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(100));
    }
    hosted.game.join(1).unwrap();
    let began = Instant::now();
    let server = loop {
        let now = hosted.get("/v1/admin/performance", &cookie).json();
        let lines = now["lines"].as_array().unwrap();
        assert_eq!(lines[0]["name"], "This machine");
        if let Some(server) = lines.get(1).filter(|line| line["now"]["steps"].is_number()) {
            break server.clone();
        }
        assert!(began.elapsed() < PATIENCE, "{now}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(server["server"], 1);
    assert_eq!(server["now"]["players"], 1.0);
    hosted.game.process.stop();

    let hosted = Hosted::again(&dir, &[]);
    let cookie = hosted.sign_in(PASSWORD);
    let (minutes, machines) = measured(&hosted, &cookie);
    assert!(minutes > 0);
    // The Overview draws them too: nobody played, and then one did.
    let overview = hosted.get("/v1/admin/overview?from=0", &cookie).json();
    let players = overview["chart"]["values"].as_array().unwrap();
    assert_eq!(players.len(), 24 * 6);
    assert!(players.iter().any(Value::is_number), "{overview}");
    assert_eq!(machines[0]["name"], "This machine");
    // Each start and the stop between them.
    assert_eq!(
        lines(&hosted, &cookie, "words=the+admin+panel+is+at", 2).len(),
        2
    );
    assert_eq!(
        lines(&hosted, &cookie, "words=stopped&writer=coordinator", 1).len(),
        1
    );
    hosted.game.process.stop();

    // With the panel turned off none is kept.
    let before = kept(&save);
    let args = ["run", &place(&dir), "--no-admin-panel"];
    let game = Coordinator::start(&args, save.clone());
    game.process.stop();
    assert_eq!(kept(&save), before);
}

/// A day of two machines and three game servers.
pub fn a_day(save: &Path) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let now = now / MINUTE_MS * MINUTE_MS;
    let minutes: Vec<Minute> = (0..24 * 12)
        // A machine stood still for two hours.
        .filter(|at| !(100..124).contains(at))
        .map(|at| {
            let wave = (f64::from(at) / 30.0).sin() * 0.5 + 0.5;
            let figures = |share: f64| Figures {
                players: Some((wave * 40.0).round()),
                processor: Some((0.15 + 0.5 * wave) * share),
                memory: Some((1.5 + wave) * share * 1024f64.powi(3)),
                received: Some(40_000.0 * share),
                sent: Some((0.5 + 2.0 * wave) * share * 1e6),
                ..Figures::default()
            };
            let steps = |share: f64| Figures {
                steps: Some(60.0 - 4.0 * wave * share),
                slowest: Some(4.0 + 14.0 * wave * share),
                ..figures(share * 0.5)
            };
            let machine = |name: &str| Source::Machine(name.to_owned());
            let server = |number| Source::Server {
                number,
                started_ms: now - 25 * 60 * MINUTE_MS,
            };
            Minute {
                ms: now - i64::from(24 * 12 - at) * 5 * MINUTE_MS,
                of: vec![
                    (Source::Game, steps(1.0)),
                    (machine("fra-1"), figures(1.0)),
                    (machine("fra-2"), figures(0.6)),
                    (server(12), steps(1.0)),
                    (server(14), steps(0.8)),
                    (server(15), steps(0.3)),
                ],
            }
        })
        .collect();
    fill(save, &minutes).unwrap();
}

/// The two screens in headless Chrome at 1360 and 390 pixels wide, as
/// `tests/browser/admin-log.mjs` drives them. Its pictures are in
/// `target/tmp/admin/log/page`.
#[test]
#[ignore = "needs Chrome and Node: scripts/browser-check.sh"]
fn the_page_shows_the_log_and_the_charts() {
    let dir = folder("admin", "log");
    let save = dir.join("save");
    std::fs::create_dir_all(&save).unwrap();
    set_password(&save, NAME, PASSWORD);
    a_day(&save);
    let script = script(
        &dir,
        &format!(
            "print('Race 22 finished, winner tarmac_tom')\nwarn('lap of user 877 took longer \
             than 600 seconds, dropped')\nprint([==[{MARKUP}]==] .. '\\27[2J\\27]0;taken\\7')\n\
             task.spawn(function() local item print(item.Price) end)\n\
             while task.wait(1) do print('tick') end"
        ),
    );
    let hosted = Hosted::again(&dir, &["--server-script", &script]);
    hosted.game.join(1).unwrap();

    let browser = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/browser/admin-log.mjs");
    let output = Command::new("node")
        .arg(browser)
        .arg(format!("http://{}", hosted.panel))
        .arg(chrome())
        .arg(dir.join("page"))
        .args([NAME, PASSWORD, MARKUP])
        .output()
        .expect("node runs");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    println!("{said}");
    let done = said
        .lines()
        .find_map(|line| line.strip_prefix("ADMIN-LOG-DONE "));
    let done: Value = serde_json::from_str(done.expect("the page is done")).unwrap();
    assert_eq!(done["played"], true, "{done}");
    hosted.game.process.stop();
}
