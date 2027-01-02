//! Drives `Scheduler<u32>` with a fake host whose tasks are small ids.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::scheduler::{
    run_resumption_point, run_step, Deferred, Due, DueKind, Scheduler, StepHost, StepReport,
    DEFAULT_DEFER_LIMIT,
};

type Sched = Rc<RefCell<Scheduler<u32>>>;
type Action = Box<dyn FnMut(&Sched, &mut Host)>;

/// Records what ran, and runs a scripted action when a given task id is resumed.
struct Host {
    sched: Sched,
    log: Vec<String>,
    waited: Vec<(u32, f64)>,
    actions: HashMap<u32, Action>,
    /// What each signal flush does; an empty list means nothing to flush.
    signal_flushes: Vec<Action>,
    on_step_signals: Option<Action>,
}

impl Host {
    fn new() -> Self {
        Self {
            sched: Rc::new(RefCell::new(Scheduler::new())),
            log: Vec::new(),
            waited: Vec::new(),
            actions: HashMap::new(),
            signal_flushes: Vec::new(),
            on_step_signals: None,
        }
    }

    fn on(&mut self, id: u32, action: impl FnMut(&Sched, &mut Host) + 'static) {
        self.actions.insert(id, Box::new(action));
    }

    fn run_action(&mut self, id: u32) {
        if let Some(mut action) = self.actions.remove(&id) {
            let sched = self.sched.clone();
            action(&sched, self);
            self.actions.entry(id).or_insert(action);
        }
    }

    fn step(&mut self, dt: f64) -> StepReport {
        let sched = self.sched.clone();
        run_step(&sched, self, dt)
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

impl StepHost<u32> for Host {
    fn resume_due(&mut self, due: Due<u32>) {
        let kind = match due.kind {
            DueKind::Wait => "wait",
            DueKind::Delay => "delay",
        };
        self.log.push(format!("{kind} {}", due.task));
        self.waited.push((due.task, due.waited));
        self.run_action(due.task);
    }

    fn resume_deferred(&mut self, deferred: Deferred<u32>) {
        self.log.push(format!("defer {}", deferred.task));
        self.run_action(deferred.task);
    }

    fn flush_signals(&mut self) -> bool {
        if self.signal_flushes.is_empty() {
            return false;
        }
        let mut action = self.signal_flushes.remove(0);
        self.log.push("flush".to_string());
        let sched = self.sched.clone();
        action(&sched, self);
        true
    }

    fn drop_signals(&mut self) -> bool {
        let any = !self.signal_flushes.is_empty();
        self.signal_flushes.clear();
        any
    }

    fn fire_step_signals(&mut self, dt: f64) {
        self.log.push(format!("signals {dt}"));
        if let Some(mut action) = self.on_step_signals.take() {
            let sched = self.sched.clone();
            action(&sched, self);
        }
    }
}

#[test]
fn five_phases_run_in_order() {
    let mut host = Host::new();
    let s = host.sched.clone();
    s.borrow_mut().wait(0.0, 1);
    s.borrow_mut().defer(2);
    // The waiting task defers one: it runs in phase 3, after the task deferred earlier.
    host.on(1, |s, host| {
        host.log.push(format!("time {}", s.borrow().time()));
        s.borrow_mut().defer(3);
    });
    // A signal flushed in phase 3 defers a task, which still runs in phase 3.
    host.signal_flushes.push(Box::new(|s, _| {
        s.borrow_mut().defer(4);
    }));
    // The per-step signals defer a task, which runs in phase 5.
    host.on_step_signals = Some(Box::new(|s, _| {
        s.borrow_mut().defer(5);
    }));

    let report = host.step(0.5);
    assert_eq!(
        host.take_log(),
        [
            "wait 1",
            "time 0.5",
            "defer 2",
            "defer 3",
            "flush",
            "defer 4",
            "signals 0.5",
            "defer 5",
        ]
    );
    assert_eq!(report.due_resumed, 1);
    assert_eq!(report.deferred_resumed, 4);
    assert_eq!(report.limit_exceeded, None);
    assert!(s.borrow().is_idle());
}

#[test]
fn wait_zero_waits_one_step() {
    let mut host = Host::new();
    let s = host.sched.clone();
    s.borrow_mut().wait(0.0, 1);
    assert!(host.log.is_empty());
    assert_eq!(s.borrow().waiting_len(), 1);
    host.step(1.0 / 60.0);
    assert_eq!(host.take_log()[0], "wait 1");
    host.step(1.0 / 60.0);
    assert_eq!(host.take_log().len(), 1, "only the per-step signals");
}

#[test]
fn bad_seconds_count_as_zero() {
    let mut host = Host::new();
    let s = host.sched.clone();
    s.borrow_mut().wait(-5.0, 1);
    s.borrow_mut().wait(f64::NAN, 2);
    s.borrow_mut().delay(f64::NEG_INFINITY, 3);
    s.borrow_mut().wait(f64::INFINITY, 4);
    host.step(0.01);
    assert_eq!(host.take_log()[..3], ["wait 1", "wait 2", "delay 3"]);
    // The infinite wait is never due, and can still be cancelled.
    host.step(1.0e12);
    assert_eq!(s.borrow().waiting_len(), 1);
}

#[test]
fn one_second_wait_is_due_on_step_sixty() {
    let mut host = Host::new();
    let s = host.sched.clone();
    s.borrow_mut().wait(1.0, 7);
    for step in 1..=59 {
        let report = host.step(1.0 / 60.0);
        assert_eq!(report.due_resumed, 0, "due too early, on step {step}");
    }
    let report = host.step(1.0 / 60.0);
    assert_eq!(report.due_resumed, 1, "not due on step 60");
    assert_eq!(s.borrow().step_count(), 60);
    let (id, waited) = host.waited[0];
    assert_eq!(id, 7);
    assert!((waited - 1.0).abs() < 1e-12, "waited {waited}");
}

#[test]
fn repeated_one_second_waits_stay_on_the_sixty_step_grid() {
    // A task that waits one second again each time it is resumed, for ten minutes.
    let mut host = Host::new();
    let s = host.sched.clone();
    s.borrow_mut().wait(1.0, 1);
    host.on(1, |s, host| {
        let step = s.borrow().step_count();
        host.log.push(format!("at {step}"));
        s.borrow_mut().wait(1.0, 1);
    });
    for _ in 0..36_000 {
        host.step(1.0 / 60.0);
    }
    let resumed_at: Vec<String> = host
        .take_log()
        .into_iter()
        .filter(|l| l.starts_with("at "))
        .collect();
    let expected: Vec<String> = (1..=600).map(|n| format!("at {}", n * 60)).collect();
    assert_eq!(resumed_at, expected);
}

/// Roblox documents that what `task.wait(1)` returns is at least 1. Steps of 1/60 add up
/// to a little less than some waits, 0.1 seconds among them.
#[test]
fn waited_time_is_never_less_than_was_asked_for() {
    let mut host = Host::new();
    let s = host.sched.clone();
    for start in 0..30 {
        for hundredths in 1..=50u32 {
            s.borrow_mut()
                .wait(f64::from(hundredths) / 100.0, hundredths);
        }
        for _ in 0..30 + start {
            host.step(1.0 / 60.0);
        }
        assert_eq!(host.waited.len(), 50);
        for (hundredths, waited) in std::mem::take(&mut host.waited) {
            let asked = f64::from(hundredths) / 100.0;
            assert!(waited >= asked, "waited {waited} of {asked}");
        }
    }
}

#[test]
fn waited_time_is_the_real_elapsed_time() {
    let mut host = Host::new();
    let s = host.sched.clone();
    host.step(0.25);
    // Scheduled at 0.25 for 0.1 seconds, but the next step is 0.4 long.
    s.borrow_mut().wait(0.1, 1);
    s.borrow_mut().delay(0.5, 2);
    host.step(0.4);
    assert_eq!(host.waited.len(), 1);
    assert!((host.waited[0].1 - 0.4).abs() < 1e-12);
    host.step(0.4);
    assert_eq!(host.waited[1].0, 2);
    assert!((host.waited[1].1 - 0.8).abs() < 1e-12);
}

#[test]
fn tasks_due_at_the_same_step_keep_scheduling_order() {
    let mut host = Host::new();
    let s = host.sched.clone();
    // Different deadlines, all passed by one long step: scheduling order wins.
    s.borrow_mut().wait(0.9, 1);
    s.borrow_mut().delay(0.1, 2);
    s.borrow_mut().wait(0.5, 3);
    s.borrow_mut().wait(0.5, 4);
    s.borrow_mut().wait(2.0, 5);
    s.borrow_mut().wait(0.0, 6);
    host.step(1.0);
    assert_eq!(
        host.take_log()[..5],
        ["wait 1", "delay 2", "wait 3", "wait 4", "wait 6"]
    );
    host.step(1.0);
    assert_eq!(host.take_log()[0], "wait 5");
}

#[test]
fn a_wait_scheduled_during_a_step_is_not_due_in_that_step() {
    let mut host = Host::new();
    let s = host.sched.clone();
    s.borrow_mut().wait(0.0, 1);
    s.borrow_mut().wait(0.0, 2);
    // Each reschedules itself (and task 1 adds a new one) while being resumed.
    host.on(1, |s, _| {
        s.borrow_mut().wait(0.0, 1);
        s.borrow_mut().delay(0.0, 3);
    });
    host.on(2, |s, _| {
        s.borrow_mut().wait(0.0, 2);
    });
    // A deferred task and the per-step signals schedule waits too.
    s.borrow_mut().defer(10);
    host.on(10, |s, _| {
        s.borrow_mut().wait(0.0, 11);
    });
    host.on_step_signals = Some(Box::new(|s, _| {
        s.borrow_mut().wait(0.0, 12);
    }));

    host.step(0.1);
    assert_eq!(
        host.take_log(),
        ["wait 1", "wait 2", "defer 10", "signals 0.1"]
    );
    host.step(0.1);
    assert_eq!(
        host.take_log(),
        [
            "wait 1",
            "delay 3",
            "wait 2",
            "wait 11",
            "wait 12",
            "signals 0.1"
        ]
    );
}

#[test]
fn defer_runs_at_the_next_resumption_point_and_drains() {
    let mut host = Host::new();
    let s = host.sched.clone();
    s.borrow_mut().defer(1);
    host.on(1, |s, _| {
        s.borrow_mut().defer(2);
    });
    host.on(2, |s, _| {
        s.borrow_mut().defer(3);
    });
    assert!(host.log.is_empty(), "defer does not run at once");
    assert_eq!(s.borrow().deferred_len(), 1);

    // A resumption point on its own, as a host runs after starting scripts.
    let mut report = StepReport::default();
    let sched = host.sched.clone();
    run_resumption_point(&sched, &mut host, &mut report);
    assert_eq!(host.take_log(), ["defer 1", "defer 2", "defer 3"]);
    assert_eq!(report.deferred_resumed, 3);
    assert_eq!(report.limit_exceeded, None);
    assert_eq!(s.borrow().step_count(), 0);
}

#[test]
fn a_task_that_defers_itself_for_ever_stops_at_the_limit() {
    let mut host = Host::new();
    let s = host.sched.clone();
    assert_eq!(s.borrow().defer_limit(), DEFAULT_DEFER_LIMIT);
    s.borrow_mut().set_defer_limit(5);
    s.borrow_mut().defer(1);
    host.on(1, |s, _| {
        s.borrow_mut().defer(1);
    });

    let report = host.step(0.1);
    let error = report.limit_exceeded.expect("the limit is reported");
    assert_eq!(error.limit, 5);
    assert_eq!(error.remaining, 1);
    assert!(error.to_string().contains("limit of 5"));
    // Five run in each of the two resumption points; phase 4 still ran.
    let log = host.take_log();
    assert_eq!(log.iter().filter(|l| *l == "defer 1").count(), 10);
    assert_eq!(log[5], "signals 0.1");
    assert_eq!(report.deferred_resumed, 10);
    // The task is still queued, and the next step carries on.
    assert_eq!(s.borrow().deferred_len(), 1);
    let report = host.step(0.1);
    assert_eq!(report.deferred_resumed, 10);
}

#[test]
fn many_tasks_deferred_side_by_side_do_not_hit_the_limit() {
    let mut host = Host::new();
    let s = host.sched.clone();
    s.borrow_mut().set_defer_limit(2);
    for id in 0..1000 {
        s.borrow_mut().defer(id);
    }
    let report = host.step(0.1);
    assert_eq!(report.deferred_resumed, 1000);
    assert_eq!(report.limit_exceeded, None);
}

#[test]
fn signals_that_flush_for_ever_stop_at_the_limit() {
    struct Endless(Sched, usize, usize);
    impl StepHost<u32> for Endless {
        fn resume_due(&mut self, _: Due<u32>) {}
        fn resume_deferred(&mut self, _: Deferred<u32>) {}
        fn flush_signals(&mut self) -> bool {
            self.1 += 1;
            true
        }
        fn drop_signals(&mut self) -> bool {
            self.2 += 1;
            true
        }
        fn fire_step_signals(&mut self, _: f64) {}
    }
    let sched: Sched = Rc::new(RefCell::new(Scheduler::new()));
    sched.borrow_mut().set_defer_limit(3);
    let mut host = Endless(sched.clone(), 0, 0);
    let report = run_step(&host.0.clone(), &mut host, 0.1);
    assert!(report.limit_exceeded.is_some());
    assert_eq!(host.1, 6, "three flushes in each resumption point");
    assert_eq!(host.2, 2, "and then what is queued is dropped");
}

#[test]
fn cancel_removes_waiting_and_deferred_tasks() {
    let mut host = Host::new();
    let s = host.sched.clone();
    let w = s.borrow_mut().wait(0.0, 1);
    let keep = s.borrow_mut().wait(0.0, 2);
    let d = s.borrow_mut().defer(3);
    s.borrow_mut().defer(4);
    assert_ne!(w, keep);

    assert_eq!(s.borrow_mut().cancel(w), Some(1));
    assert_eq!(s.borrow_mut().cancel(w), None, "twice is harmless");
    assert_eq!(s.borrow_mut().cancel(d), Some(3));
    assert_eq!(s.borrow_mut().cancel(d), None);

    host.step(0.1);
    assert_eq!(host.take_log(), ["wait 2", "defer 4", "signals 0.1"]);
    // A task that already ran cannot be cancelled.
    assert_eq!(s.borrow_mut().cancel(keep), None);
    assert!(s.borrow().is_idle());
}

#[test]
fn a_due_task_can_cancel_a_later_one_in_the_same_step() {
    let mut host = Host::new();
    let s = host.sched.clone();
    s.borrow_mut().wait(0.0, 1);
    let second = s.borrow_mut().wait(0.0, 2);
    let deferred = s.borrow_mut().defer(3);
    host.on(1, move |s, _| {
        assert_eq!(s.borrow_mut().cancel(second), Some(2));
        assert_eq!(s.borrow_mut().cancel(deferred), Some(3));
    });
    host.step(0.1);
    assert_eq!(host.take_log(), ["wait 1", "signals 0.1"]);
}

#[test]
fn time_and_step_count_advance_with_varying_dt() {
    let mut s: Scheduler<u32> = Scheduler::default();
    assert_eq!(s.time(), 0.0);
    assert_eq!(s.step_count(), 0);
    let mut expected = 0.0;
    for (i, dt) in [0.016, 0.033, 0.25, 0.0, 1.5, 0.001]
        .into_iter()
        .enumerate()
    {
        assert_eq!(s.begin_step(dt), 0);
        expected += dt;
        assert!((s.time() - expected).abs() < 1e-12);
        assert_eq!(s.step_count(), i as u64 + 1);
    }
    // Bad dt counts as zero, but the step still counts.
    let before = s.time();
    for dt in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        s.begin_step(dt);
        assert_eq!(s.time(), before);
    }
    assert_eq!(s.step_count(), 10);
}

#[test]
fn the_phase_methods_work_without_the_helper() {
    let mut s: Scheduler<&str> = Scheduler::new();
    s.delay(0.5, "late");
    s.wait(0.0, "soon");
    s.defer("deferred");

    assert_eq!(s.begin_step(0.25), 1);
    let due = s.next_due().expect("one task is due");
    assert_eq!(
        (due.task, due.kind, due.waited),
        ("soon", DueKind::Wait, 0.25)
    );
    assert!(s.next_due().is_none());

    s.begin_resumption_point();
    assert_eq!(
        s.next_deferred().map(|d| d.map(|d| d.task)),
        Ok(Some("deferred"))
    );
    assert_eq!(s.next_deferred(), Ok(None));
    s.end_resumption_point();

    assert_eq!(s.begin_step(0.25), 1);
    let due = s.next_due().expect("the delay is due");
    assert_eq!(
        (due.task, due.kind, due.waited),
        ("late", DueKind::Delay, 0.5)
    );
    assert!(s.is_idle());
}

#[test]
fn the_same_calls_give_the_same_order() {
    fn run() -> Vec<String> {
        let mut host = Host::new();
        let s = host.sched.clone();
        for id in 0..20u32 {
            s.borrow_mut().wait(f64::from(id % 4) * 0.05, id);
            s.borrow_mut().defer(100 + id);
        }
        let mut dts = [0.016, 0.05, 0.02, 0.1, 0.07].into_iter().cycle();
        for _ in 0..10 {
            host.step(dts.next().unwrap_or(0.0));
        }
        host.take_log()
    }
    assert_eq!(run(), run());
}
