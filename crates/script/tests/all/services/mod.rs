//! The utility services from Luau, over stand-ins for what is outside the game.

#[path = "../support/mod.rs"]
mod support;

mod content;
mod debris;
mod encoding;
mod http;
mod reflection;
mod serialization;
mod text;

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::DataModel;
use placewright_roles::{RequestId, Web, WebAnswer, WebError, WebRequest, WebSecret};
use placewright_script::{OutputLevel, Outside};
use support::World;

type Answer = Result<WebAnswer, WebError>;

/// Answers each request with what the test says, and keeps what was asked.
#[derive(Clone, Default)]
struct FakeWeb {
    asked: Rc<RefCell<Vec<WebRequest>>>,
    answers: Rc<RefCell<Vec<Answer>>>,
    due: Rc<RefCell<Vec<(RequestId, Answer)>>>,
}

fn answered(status: u16, message: &str, body: &[u8]) -> WebAnswer {
    WebAnswer {
        status,
        message: message.to_owned(),
        headers: vec![("content-type".to_owned(), "text/plain".to_owned())],
        body: body.to_vec(),
    }
}

impl Web for FakeWeb {
    fn request(&mut self, request: WebRequest) -> RequestId {
        self.asked.borrow_mut().push(request);
        let id = RequestId(self.asked.borrow().len() as u64);
        let mut answers = self.answers.borrow_mut();
        let answer = if answers.is_empty() {
            Ok(answered(200, "OK", b"fine"))
        } else {
            answers.remove(0)
        };
        self.due.borrow_mut().push((id, answer));
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, Answer)> {
        std::mem::take(&mut self.due.borrow_mut())
    }
}

impl FakeWeb {
    fn will_answer(&self, answer: Answer) {
        self.answers.borrow_mut().push(answer);
    }

    fn last(&self) -> WebRequest {
        self.asked.borrow().last().unwrap().clone()
    }

    fn count(&self) -> usize {
        self.asked.borrow().len()
    }
}

const PRELUDE: &str = r#"
    shared.fails = function(words, f, ...)
        local ok, message = pcall(f, ...)
        assert(not ok, "it should fail with: " .. words)
        assert(string.find(tostring(message), words, 1, true), message)
    end
    shared.http = game:GetService("HttpService")
"#;

/// A world of the real classes with `fails` and `http` in `shared`.
fn world() -> World {
    let world = World::on(DataModel::new(Rc::new(placewright_classdata::class_db())));
    world.run(PRELUDE);
    world
}

/// Runs a script that must reach its end without an error, giving it a second.
#[track_caller]
fn check(world: &World, source: &str) {
    world.clear();
    world.run(&format!(
        "local fails, http = shared.fails, shared.http {source}\nprint('done')"
    ));
    world.steps(60);
    assert_eq!(world.of(OutputLevel::Error), Vec::<String>::new());
    let ended = world
        .of(OutputLevel::Print)
        .iter()
        .any(|line| line == "done");
    assert!(ended, "the script did not finish");
}

/// A game server whose place allows requests, and the web behind it.
fn server() -> (World, FakeWeb) {
    let world = world();
    let web = FakeWeb::default();
    let secret = |name: &str, value: &str, domain: &str| WebSecret {
        name: name.to_owned(),
        value: value.to_owned(),
        domain: domain.to_owned(),
    };
    world.runtime.set_outside(Outside {
        web: Some(Box::new(web.clone())),
        secrets: vec![
            secret("key", "abc", "api.example.com"),
            secret("any", "xyz", "*"),
            secret(
                "address",
                "https://hook.example.com/s3cret",
                "*.example.com",
            ),
        ],
        filter: None,
    });
    let service = world.service("HttpService");
    let mut model = world.model.borrow_mut();
    let _ = model.set_unchecked(service, "HttpEnabled", placewright_core::Value::Bool(true));
    drop(model);
    (world, web)
}
