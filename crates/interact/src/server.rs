//! What each side does after a step: answers what players' clients said, and moves what
//! is dragged here.

use placewright_core::word::{take_heard, Details, Word, CHAT, INTERACT};
use placewright_core::{DataModel, InstanceId};

use crate::drag::{fire_continue, fire_end, fire_start, permits, Cursor, Drag, Hand, Start};
use crate::reach::{detector_for, to_part, within, SLACK};
use crate::{frame_from, numbers_of, player_value, prompt, stage, words, Model};

/// Answers the words heard since the last time, and moves what is dragged on this side,
/// `dt` seconds of it. Whoever steps the simulation calls it after each step, with
/// nothing borrowed.
pub fn step(model: &Model, dt: f32) {
    let heard = take_heard(&model.borrow(), |what| (INTERACT..CHAT).contains(&what));
    for (from, word) in heard {
        let Some(player) = from else {
            continue;
        };
        answer(model, player, &word);
    }
    prompt::pass(&model.borrow(), dt);
    let stage = stage(&model.borrow());
    let mut model = model.borrow_mut();
    let drags = stage.drags.take();
    let mut kept = Vec::new();
    for drag in drags {
        if drag.is_live(&model) {
            drag.push(&mut model, dt);
            kept.push(drag);
        } else {
            let (player, detector) = (drag.start.player, drag.start.detector);
            drag.end(&mut model);
            fire_end(&mut model, player, detector);
        }
    }
    kept.append(&mut stage.drags.borrow_mut());
    *stage.drags.borrow_mut() = kept;
}

fn answer(model: &Model, player: InstanceId, word: &Word) {
    let Some(about) = word.about.filter(|about| model.borrow().contains(*about)) else {
        return;
    };
    match word.what {
        words::HOVER_ENTER | words::HOVER_LEAVE | words::CLICK | words::RIGHT_CLICK => {
            let mut model = model.borrow_mut();
            // Whoever walks away leaves it.
            let near =
                word.what == words::HOVER_LEAVE || within(&model, Some(player), about, SLACK);
            if near && model.read(about).is("ClickDetector") {
                fire_click(&mut model, about, word.what, Some(player));
            }
        }
        words::DRAG_START => {
            let start = heard_start(&model.borrow(), player, about, &word.details);
            if let Some(start) = start {
                begin(model, start);
            }
        }
        words::DRAG_CONTINUE => {
            let now = heard_cursor(&word.details);
            carry_on(model, Some(player), about, now);
        }
        words::DRAG_END => end(model, Some(player), about),
        _ => prompt::answer(&mut model.borrow_mut(), player, about, word.what),
    }
}

/// Fires the signal of a detector that a word stands for.
pub fn fire_click(
    model: &mut DataModel,
    detector: InstanceId,
    what: u8,
    player: Option<InstanceId>,
) {
    let signal = match what {
        words::HOVER_ENTER => "MouseHoverEnter",
        words::HOVER_LEAVE => "MouseHoverLeave",
        words::RIGHT_CLICK => "RightMouseClick",
        _ => "MouseClick",
    };
    model.fire_named(detector, signal, &[player_value(player)]);
    if signal == "MouseClick" {
        // Its older name, which is a signal of its own.
        model.fire_named(detector, "mouseClick", &[player_value(player)]);
    }
}

// ----- Drags -----

fn said_cursor(now: &Cursor, hand: Hand) -> Vec<f32> {
    let mut numbers = vec![f32::from(hand as u8), f32::from(u8::from(now.switched))];
    numbers.extend(now.ray.0);
    numbers.extend(now.ray.1);
    numbers.extend(numbers_of(&now.view));
    numbers
}

pub fn said_start(start: &Start) -> Word {
    let mut numbers = said_cursor(&start.now, start.hand);
    numbers.extend(numbers_of(&start.hit));
    Word {
        what: words::DRAG_START,
        about: Some(start.part),
        details: Details {
            numbers,
            texts: Vec::new(),
        },
    }
}

pub fn said_continue(detector: InstanceId, now: &Cursor) -> Word {
    Word {
        what: words::DRAG_CONTINUE,
        about: Some(detector),
        details: Details {
            numbers: said_cursor(now, Hand::Mouse),
            texts: Vec::new(),
        },
    }
}

fn heard_cursor(details: &Details) -> Cursor {
    let three = |from: usize| [0, 1, 2].map(|i| details.number(from + i));
    Cursor {
        switched: details.number(1) != 0.0,
        ray: (three(2), three(5)),
        view: frame_from(|at| details.number(8 + at)),
    }
}

/// What a client said it took hold of, if it may: what the part answers to is worked out
/// here, and the point held must be on the part.
fn heard_start(
    model: &DataModel,
    player: InstanceId,
    part: InstanceId,
    details: &Details,
) -> Option<Start> {
    let detector = detector_for(model, part)?;
    let read = model.read(detector);
    let hit = frame_from(|at| details.number(20 + at));
    let may = read.is("DragDetector")
        && !read.flag("RunLocally", false)
        && model.read(part).is("BasePart")
        && within(model, Some(player), detector, SLACK)
        && to_part(model, part, hit.position) <= SLACK;
    may.then(|| Start {
        player: Some(player),
        detector,
        part,
        hand: match details.number(0) as i32 {
            1 => Hand::Touch,
            2 => Hand::Gamepad,
            _ => Hand::Mouse,
        },
        hit,
        now: heard_cursor(details),
    })
}

/// Begins to move something on this side, if the player may and nobody else does.
/// Returns whether it did.
pub fn begin(model: &Model, start: Start) -> bool {
    if !permits(model, start.player, start.detector, start.part) {
        return false;
    }
    let stage = stage(&model.borrow());
    let taken =
        |drag: &Drag| drag.start.detector == start.detector || drag.start.player == start.player;
    let busy = stage.drags.borrow().iter().any(taken);
    if busy {
        return false;
    }
    let drag = {
        let mut model = model.borrow_mut();
        fire_start(&mut model, &start);
        Drag::begin(&mut model, start)
    };
    stage.drags.borrow_mut().push(drag);
    true
}

/// Moves what a player drags after its cursor.
pub fn carry_on(model: &Model, player: Option<InstanceId>, detector: InstanceId, now: Cursor) {
    let stage = stage(&model.borrow());
    let mut found = {
        let mut drags = stage.drags.borrow_mut();
        let at = drags
            .iter()
            .position(|drag| drag.start.player == player && drag.start.detector == detector);
        let Some(at) = at else {
            return;
        };
        drags.swap_remove(at)
    };
    fire_continue(&mut model.borrow_mut(), player, detector, &now);
    // A script's function may be called, and may do anything but borrow the drag.
    found.follow(model, now);
    stage.drags.borrow_mut().push(found);
}

pub fn end(model: &Model, player: Option<InstanceId>, detector: InstanceId) {
    let stage = stage(&model.borrow());
    let mine = |drag: &Drag| drag.start.player == player && drag.start.detector == detector;
    let found = {
        let mut drags = stage.drags.borrow_mut();
        let at = drags.iter().position(mine);
        at.map(|at| drags.swap_remove(at))
    };
    if let Some(drag) = found {
        let mut model = model.borrow_mut();
        drag.end(&mut model);
        fire_end(&mut model, player, detector);
    }
}
