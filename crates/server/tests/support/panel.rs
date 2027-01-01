//! A game with its admin panel, and the panel asked as its page asks it.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use placewright_pack::image::Effort;
use placewright_roles::BUILD_ID;
use placewright_testkit::places;
use placewright_testkit::process::free_ports;
use serde_json::{json, Value};

use super::{folder, place, server, Coordinator, Process};

/// A square image of this repo's own, as a game's icon.
pub const ICON: &[u8] = include_bytes!("../../../../assets/terrain/crackedlava.png");
pub const NAME: &str = "ada";
pub const PASSWORD: &str = "heron lantern pistachio";
pub const OTHER_PASSWORD: &str = "nine green kettles hum";

/// Runs `placewright-server admin` with those arguments and lines of input.
pub fn admin(args: &[&str], save: &Path, input: &str) -> Output {
    let mut child = server()
        .arg("admin")
        .args(args)
        .arg("--save")
        .arg(save)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

pub fn set_password(save: &Path, name: &str, password: &str) {
    let done = admin(&["set-password"], save, &format!("{name}\n{password}\n"));
    let said = String::from_utf8_lossy(&done.stderr).into_owned();
    assert!(done.status.success(), "{said}");
    assert!(!said.contains(password), "{said}");
}

/// The answer to a request.
pub struct Answer {
    pub status: u16,
    /// In lower case but for the values.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Answer {
    pub fn header(&self, name: &str) -> &str {
        let found = self.headers.iter().find(|(known, _)| known == name);
        found.map_or("", |(_, value)| value)
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("{}", self.body))
    }

    pub fn error(&self) -> String {
        self.json()["error"].as_str().unwrap().to_owned()
    }

    /// The cookie it sets, as a browser sends it back.
    pub fn cookie(&self) -> String {
        let cookie = self.header("set-cookie").split(';').next().unwrap();
        assert!(cookie.len() > 64, "{cookie:?}");
        cookie.to_owned()
    }
}

/// A game with its admin panel, which listens at `panel`.
pub struct Hosted {
    pub game: Coordinator,
    pub panel: SocketAddr,
}

impl Hosted {
    /// A game with the password set, in a folder of the test's own.
    pub fn start(name: &str, more: &[&str]) -> Hosted {
        let dir = folder("admin", name);
        let save = dir.join("save");
        std::fs::create_dir_all(&save).unwrap();
        set_password(&save, NAME, PASSWORD);
        Hosted::again(&dir, more)
    }

    /// A packaged game with an icon, and the password set.
    pub fn packaged(name: &str, more: &[&str]) -> Hosted {
        let dir = folder("admin", name);
        let path = |path: PathBuf| path.to_string_lossy().replace('\\', "/");
        let text = format!(
            "[game]\nname = \"Car Driving\"\nicon = \"icon.png\"\n\n\
             [[places]]\nid = 4\nfile = \"{}\"\n",
            path(places::path(places::BASEPLATE))
        );
        std::fs::write(dir.join("icon.png"), ICON).unwrap();
        std::fs::write(dir.join("placewright.toml"), text).unwrap();
        let project = placewright_packager::read(&dir.join("placewright.toml")).unwrap();
        let built =
            placewright_packager::build_with(&project, BUILD_ID, Effort::Quick, &mut |_| {});
        let pack = dir.join("pack");
        placewright_assets::write_folder(&built.unwrap().server, &pack).unwrap();
        let save = dir.join("save");
        std::fs::create_dir_all(&save).unwrap();
        set_password(&save, NAME, PASSWORD);
        Hosted::run(&dir, &path(pack), more)
    }

    /// A game of a place with no pack, with the save folder as it is.
    pub fn again(dir: &Path, more: &[&str]) -> Hosted {
        Hosted::run(dir, &place(dir), more)
    }

    pub fn run(dir: &Path, game: &str, more: &[&str]) -> Hosted {
        let mut args = vec!["run", game, "--plain-http"];
        if !more.contains(&"--admin-listen") {
            args.extend(["--admin-listen", "127.0.0.1:0"]);
        }
        args.extend(more);
        let game = Coordinator::start(&args, dir.join("save"));
        let panel = panel_of(&game.process);
        Hosted { game, panel }
    }

    /// Sends a request with just those headers.
    pub fn raw(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Answer {
        let answer = ask(self.panel, method, path, headers, body);
        answer.unwrap_or_else(|why| panic!("{why}. The server said:\n{}", self.game.process.said()))
    }

    /// As [`get`](Self::get); `None` if the panel goes away meanwhile.
    pub fn try_get(&self, path: &str, cookie: &str) -> Option<Answer> {
        let host = self.panel.to_string();
        let headers = [("Host", host.as_str()), ("Cookie", cookie)];
        ask(self.panel, "GET", path, &headers, "").ok()
    }

    pub fn get(&self, path: &str, cookie: &str) -> Answer {
        let host = self.panel.to_string();
        self.raw("GET", path, &[("Host", &host), ("Cookie", cookie)], "")
    }

    /// Has the page at the panel's own address send JSON, from `address` as a proxy on
    /// this machine would say.
    pub fn send_from(&self, address: &str, path: &str, cookie: &str, body: &Value) -> Answer {
        let host = self.panel.to_string();
        let origin = format!("http://{host}");
        let mut headers = vec![
            ("Host", host.as_str()),
            ("Origin", origin.as_str()),
            ("Content-Type", "application/json"),
            ("Cookie", cookie),
        ];
        if !address.is_empty() {
            headers.push(("X-Forwarded-For", address));
        }
        self.raw("POST", path, &headers, &body.to_string())
    }

    pub fn send(&self, path: &str, cookie: &str, body: &Value) -> Answer {
        self.send_from("", path, cookie, body)
    }

    pub fn try_from(&self, address: &str, name: &str, password: &str) -> Answer {
        let body = json!({ "name": name, "password": password });
        self.send_from(address, "/v1/admin/sign-in", "", &body)
    }

    /// Signs in, and gives the cookie.
    pub fn sign_in(&self, password: &str) -> String {
        let answer = self.try_from("", NAME, password);
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.cookie()
    }

    pub fn is_signed_in(&self, cookie: &str) -> bool {
        match self.get("/v1/admin/who", cookie).status {
            200 => true,
            401 => false,
            other => panic!("{other}"),
        }
    }
}

/// Sends a request with just those headers to who listens there, over plain HTTP. What goes
/// wrong is told with the step it went wrong at and what had come of the answer.
pub fn ask(
    to: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<Answer, String> {
    let what = |step: &str, why: &dyn std::fmt::Display| format!("{method} {path}: {step}: {why}");
    let mut stream = TcpStream::connect(to).map_err(|why| what("connecting", &why))?;
    let mut request = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    let sent = stream.write_all(request.as_bytes());
    sent.map_err(|why| what("sending", &why))?;
    let mut answer = Vec::new();
    let read = stream.read_to_end(&mut answer);
    let answer = String::from_utf8_lossy(&answer);
    read.map_err(|why| what("reading", &format!("{why}, after {answer:?}")))?;
    read_answer(&answer).ok_or_else(|| what("the answer", &format!("{answer:?}")))
}

fn read_answer(answer: &str) -> Option<Answer> {
    let (head, body) = answer.split_once("\r\n\r\n")?;
    let mut lines = head.lines();
    let status = lines.next()?.split(' ').nth(1)?;
    Some(Answer {
        status: status.parse().ok()?,
        headers: lines
            .filter_map(|line| line.split_once(": "))
            .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
            .collect(),
        body: body.to_owned(),
    })
}

/// Where a process says its panel is, in a line of its own or in the banner.
pub fn panel_of(process: &Process) -> SocketAddr {
    let line = process.wait_for("dmin panel ");
    let (_, url) = line.split_once("://").expect(&line);
    let address = url.split(',').next().unwrap();
    address.replace("localhost", "127.0.0.1").parse().unwrap()
}

/// A port of this machine that is free now, and not one the system hands out itself, which
/// another test could be given before the panel has it.
pub fn free_port() -> SocketAddr {
    for _ in 0..500 {
        let (port, _held) = free_ports(1);
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            return listener.local_addr().unwrap();
        }
    }
    panic!("no free port");
}
