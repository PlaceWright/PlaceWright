//! The searches under way and the paths scripts hold, and the work on both that each
//! step does.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use mlua::thread::ThreadStatus;
use mlua::Thread;
use placewright_core::world::PartWorld;
use placewright_core::{DataModel, InstanceId, Signal};
use placewright_path::{Agent, Climb, Costs, Found, Link, Outcome, Request, Search};
use placewright_path::{Waypoint, World};

use super::feed::{climbs, links, Feed, Place};

/// How much searching a step does, counted in nodes looked at. What is over waits for
/// the next step.
const WORK: i64 = 3000;

/// How much a search goes on before another has its turn.
const TURN: i64 = 750;

/// How many steps pass between two looks at the paths that are listened to, and how much
/// of that is done in one step.
const LOOK: u32 = 6;
const LOOK_WORK: i64 = 1500;

/// How many steps go by with nothing to find or watch before what is known of the world
/// is let go.
const IDLE: u32 = 600;

/// How many steps pass between two looks for paths that nobody holds.
const SWEEP: u32 = 120;

/// What a path is computed with.
#[derive(Clone, Debug)]
pub(super) struct Making {
    pub(super) agent: Agent,
    pub(super) costs: Costs,
    pub(super) spacing: f32,
}

impl Default for Making {
    fn default() -> Self {
        Making {
            agent: Agent::default(),
            costs: Costs::default(),
            spacing: 4.0,
        }
    }
}

/// A path a script holds.
struct Kept {
    making: Making,
    found: Found,
    /// The legs that are closed.
    closed: BTreeSet<usize>,
    /// The legs near which something changed since they were looked at.
    stirred: BTreeSet<usize>,
}

impl Kept {
    fn new(making: Making) -> Kept {
        Kept {
            making,
            found: nothing(),
            closed: BTreeSet::new(),
            stirred: BTreeSet::new(),
        }
    }
}

fn nothing() -> Found {
    Found {
        outcome: Outcome::None,
        points: Vec::new(),
        legs: Vec::new(),
    }
}

/// What a thread waits for.
pub(super) enum Kind {
    Search {
        making: Making,
        start: [f32; 3],
        goal: [f32; 3],
        /// The path it is computed for. A new one is made if there is none.
        path: Option<InstanceId>,
        /// How long the path may be at the most.
        within: Option<f32>,
        search: Option<Box<Search>>,
    },
    /// Whether a path is closed from a waypoint on.
    Occlusion { path: InstanceId, from: usize },
}

impl Kind {
    pub(super) fn search(
        making: Making,
        start: [f32; 3],
        goal: [f32; 3],
        path: Option<InstanceId>,
        within: Option<f32>,
    ) -> Kind {
        Kind::Search {
            making,
            start,
            goal,
            path,
            within,
            search: None,
        }
    }
}

/// A thread that waits, and for what.
pub(super) struct Job {
    pub(super) thread: Thread,
    pub(super) kind: Kind,
}

impl Job {
    pub(super) fn new(thread: Thread, kind: Kind) -> Job {
        Job { thread, kind }
    }
}

/// What a job came to.
pub(super) struct Answer {
    pub(super) found: Found,
    /// Whether the path was cut because it was too long.
    pub(super) is_cut: bool,
    /// The first closed waypoint, counted from one.
    pub(super) closed: Option<usize>,
}

impl Answer {
    pub(super) fn none() -> Answer {
        Answer {
            found: nothing(),
            is_cut: false,
            closed: None,
        }
    }
}

/// A path that closed or opened, and at which waypoint, counted from one.
pub(super) struct Change {
    pub(super) path: InstanceId,
    pub(super) blocked: bool,
    pub(super) waypoint: usize,
}

#[derive(Default)]
struct Keeper {
    world: World,
    feed: Feed,
    jobs: VecDeque<Job>,
    kept: BTreeMap<InstanceId, Kept>,
    /// How many steps went by with nothing to do.
    idle: u32,
    since_sweep: u32,
    since_look: u32,
}

/// The paths of one runtime.
#[derive(Default)]
pub(crate) struct PathState(RefCell<Keeper>);

/// The links and the trusses of the game.
type Ways = (Rc<[Link]>, Rc<[Climb]>);

/// The waypoint a leg leads to, counted from one.
fn waypoint(leg: usize) -> usize {
    leg + 2
}

impl PathState {
    pub(super) fn add(&self, job: Job) {
        self.0.borrow_mut().jobs.push_back(job);
    }

    pub(super) fn made(&self, id: InstanceId, making: Making) {
        self.0.borrow_mut().kept.insert(id, Kept::new(making));
    }

    pub(super) fn making(&self, id: InstanceId) -> Making {
        let keeper = self.0.borrow();
        let kept = keeper.kept.get(&id);
        kept.map(|kept| kept.making.clone()).unwrap_or_default()
    }

    pub(super) fn points(&self, id: InstanceId) -> Vec<Waypoint> {
        let keeper = self.0.borrow();
        let kept = keeper.kept.get(&id);
        kept.map(|kept| kept.found.points.clone())
            .unwrap_or_default()
    }

    /// Gives a path what was found for it. All of it is looked at again at the next step:
    /// the search may have taken a few, and the world moved on meanwhile.
    pub(super) fn computed(&self, id: InstanceId, found: Found) {
        let mut keeper = self.0.borrow_mut();
        if let Some(kept) = keeper.kept.get_mut(&id) {
            kept.closed.clear();
            kept.stirred = (0..found.legs.len()).collect();
            kept.found = found;
        }
    }

    pub(super) fn is_idle(&self) -> bool {
        let keeper = self.0.borrow();
        keeper.jobs.is_empty() && keeper.kept.is_empty() && !keeper.feed.is_following()
    }

    pub(super) fn take_all(&self) -> Vec<Job> {
        self.0.borrow_mut().jobs.drain(..).collect()
    }

    /// Does a step's work, and returns what ended and which paths closed or opened.
    pub(super) fn go_on(
        &self,
        model: &DataModel,
        host: &dyn PartWorld,
        is_held: impl Fn(InstanceId) -> bool,
    ) -> (Vec<(Job, Answer)>, Vec<Change>) {
        self.0.borrow_mut().go_on(model, host, is_held)
    }
}

fn is_watched(model: &DataModel, id: InstanceId) -> bool {
    let mut names = ["Blocked", "Unblocked"].into_iter();
    names.any(|name| model.is_listened(id, &Signal::named(name)))
}

impl Keeper {
    fn go_on(
        &mut self,
        model: &DataModel,
        host: &dyn PartWorld,
        is_held: impl Fn(InstanceId) -> bool,
    ) -> (Vec<(Job, Answer)>, Vec<Change>) {
        self.sweep(model, is_held);
        let resumable = |job: &Job| job.thread.status() == ThreadStatus::Resumable;
        self.jobs.retain(resumable);
        let watched: Vec<InstanceId> = self
            .kept
            .iter()
            .filter(|(id, kept)| !kept.found.legs.is_empty() && is_watched(model, **id))
            .map(|(id, _)| *id)
            .collect();
        if self.jobs.is_empty() && watched.is_empty() {
            self.idle += 1;
            if self.idle > IDLE && self.feed.is_following() {
                self.feed.stop(model);
                self.world.clear();
            }
            if !self.feed.is_following() {
                return (Vec::new(), Vec::new());
            }
        } else {
            self.idle = 0;
        }
        self.world.begin();
        let places = self.feed.refresh(model, host, &mut self.world);
        self.stir(places.as_deref());
        self.since_look += 1;
        let mut changes = Vec::new();
        if self.since_look >= LOOK {
            self.since_look = 0;
            changes = self.watch(&watched, model, host);
        }
        let answers = self.search(model, host);
        (answers, changes)
    }

    /// Lets go of the paths no script can ask about any more.
    fn sweep(&mut self, model: &DataModel, is_held: impl Fn(InstanceId) -> bool) {
        self.since_sweep += 1;
        if self.since_sweep < SWEEP {
            return;
        }
        self.since_sweep = 0;
        let jobs = &self.jobs;
        let in_use = |id: InstanceId| {
            jobs.iter().any(|job| match &job.kind {
                Kind::Search { path, .. } => *path == Some(id),
                Kind::Occlusion { path, .. } => *path == id,
            })
        };
        self.kept
            .retain(|id, _| is_held(*id) || is_watched(model, *id) || in_use(*id));
    }

    /// Notes which legs of the paths something changed near. `None` is everywhere.
    fn stir(&mut self, places: Option<&[Place]>) {
        for kept in self.kept.values_mut() {
            let radius = kept.making.agent.radius;
            for (n, leg) in kept.found.legs.iter().enumerate() {
                let near = |places: &[Place]| {
                    let mut places = places.iter();
                    places.any(|(low, high)| leg.is_near(*low, *high, radius))
                };
                if places.is_none_or(near) {
                    kept.stirred.insert(n);
                }
            }
        }
    }

    /// Looks again at the legs of a path near which something changed, from one on.
    /// Whether it got through all of them.
    fn look_again(
        &mut self,
        id: InstanceId,
        from: usize,
        model: &DataModel,
        host: &dyn PartWorld,
        work: &mut i64,
    ) -> bool {
        let Some(kept) = self.kept.get_mut(&id) else {
            return true;
        };
        let mut source = self.feed.source(model, host);
        let world = &mut self.world;
        while let Some(n) = kept.stirred.range(from..).next().copied() {
            if *work <= 0 {
                return false;
            }
            kept.stirred.remove(&n);
            let Some(leg) = kept.found.legs.get(n) else {
                continue;
            };
            if world.is_open(&mut source, &kept.making.agent, leg, work) {
                kept.closed.remove(&n);
            } else {
                kept.closed.insert(n);
            }
        }
        true
    }

    fn watch(
        &mut self,
        watched: &[InstanceId],
        model: &DataModel,
        host: &dyn PartWorld,
    ) -> Vec<Change> {
        let mut changes = Vec::new();
        let mut work = LOOK_WORK;
        for id in watched {
            let closed = |keeper: &Keeper| keeper.kept.get(id).map(|kept| kept.closed.clone());
            let before = closed(self).unwrap_or_default();
            self.look_again(*id, 0, model, host, &mut work);
            let after = closed(self).unwrap_or_default();
            let ends = [(&after, &before, true), (&before, &after, false)];
            for (these, others, blocked) in ends {
                if let Some(leg) = these.difference(others).next() {
                    changes.push(Change {
                        path: *id,
                        blocked,
                        waypoint: waypoint(*leg),
                    });
                }
            }
        }
        changes
    }

    fn search(&mut self, model: &DataModel, host: &dyn PartWorld) -> Vec<(Job, Answer)> {
        let mut answers = Vec::new();
        let mut work = WORK;
        // Read once a step, and only if a search begins.
        let mut ways: Option<Ways> = None;
        while work > 0 {
            let Some(mut job) = self.jobs.pop_front() else {
                break;
            };
            let mut turn = TURN.min(work);
            let given = turn;
            let answer = match &mut job.kind {
                Kind::Occlusion { path, from } => {
                    let (path, first) = (*path, from.saturating_sub(2));
                    let done = self.look_again(path, first, model, host, &mut turn);
                    done.then(|| Answer {
                        closed: self
                            .kept
                            .get(&path)
                            .and_then(|kept| kept.closed.range(first..).next())
                            .map(|leg| waypoint(*leg)),
                        ..Answer::none()
                    })
                }
                Kind::Search {
                    making,
                    start,
                    goal,
                    within,
                    search,
                    ..
                } => {
                    let search = search.get_or_insert_with(|| {
                        let (links, climbs) =
                            ways.get_or_insert_with(|| (links(model), climbs(model)));
                        Box::new(Search::new(Request {
                            agent: making.agent,
                            costs: making.costs.clone(),
                            spacing: making.spacing,
                            start: *start,
                            goal: *goal,
                            links: Rc::clone(links),
                            climbs: Rc::clone(climbs),
                        }))
                    });
                    let mut source = self.feed.source(model, host);
                    let found = search.go_on(&mut self.world, &mut source, &mut turn);
                    found.map(|mut found| Answer {
                        is_cut: within.is_some_and(|far| found.cut(far)),
                        found,
                        closed: None,
                    })
                }
            };
            // A turn costs something even if all it needs is known.
            work -= (given - turn).max(20);
            match answer {
                Some(answer) => answers.push((job, answer)),
                None => self.jobs.push_back(job),
            }
        }
        answers
    }
}
