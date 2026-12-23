//! The arithmetic of a tween: where along its way it is at a moment, and the value
//! between two values. Who runs tweens and when is the script runtime's business.

use crate::motion::easing::{ease, EasingDirection, EasingStyle};
use crate::value::{Rect, UDim, UDim2, Value};

/// How a tween runs: what a script makes with `TweenInfo.new`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TweenInfo {
    /// Seconds one way takes.
    pub time: f64,
    /// The shape of the way.
    pub style: EasingStyle,
    /// Which end the shape is for.
    pub direction: EasingDirection,
    /// How many times it runs again after the first. Below zero it never ends.
    pub repeat_count: i32,
    /// Whether each run goes back to the start after reaching the goal.
    pub reverses: bool,
    /// Seconds before it starts.
    pub delay: f64,
}

impl Default for TweenInfo {
    fn default() -> Self {
        TweenInfo {
            time: 1.0,
            style: EasingStyle::default(),
            direction: EasingDirection::default(),
            repeat_count: 0,
            reverses: false,
            delay: 0.0,
        }
    }
}

/// Seconds as a tween can use them: none below zero, and none for NaN.
fn seconds(n: f64) -> f64 {
    if n > 0.0 {
        n
    } else {
        0.0
    }
}

impl TweenInfo {
    /// Seconds of the delay.
    pub fn wait(&self) -> f64 {
        seconds(self.delay)
    }

    /// Seconds one run takes, there and, if it reverses, back.
    fn run(&self) -> f64 {
        let way = seconds(self.time);
        if self.reverses {
            way * 2.0
        } else {
            way
        }
    }

    /// Seconds from the end of the delay to the end of the tween; infinite for one
    /// that repeats for ever.
    pub fn length(&self) -> f64 {
        if self.repeat_count < 0 {
            f64::INFINITY
        } else {
            self.run() * (f64::from(self.repeat_count) + 1.0)
        }
    }

    /// How far from its start to its goal a tween is, `position` seconds after its
    /// delay: 0 at the start and 1 at the goal.
    pub fn alpha(&self, position: f64) -> f64 {
        if position >= self.length() {
            return self.last_alpha();
        }
        let (way, run) = (seconds(self.time), self.run());
        if run <= 0.0 {
            return self.last_alpha();
        }
        let into = if run.is_finite() {
            position.max(0.0) % run
        } else {
            position.max(0.0)
        };
        // The way back is the way there played backwards.
        let share = if into > way {
            2.0 - into / way
        } else {
            into / way
        };
        ease(self.style, self.direction, share)
    }

    /// Where a tween that has ended is: at its goal, or back at its start.
    pub fn last_alpha(&self) -> f64 {
        if self.reverses {
            0.0
        } else {
            1.0
        }
    }
}

fn mix(a: f32, b: f32, alpha: f64) -> f32 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * alpha) as f32
}

fn mix_all<const N: usize>(a: [f32; N], b: [f32; N], alpha: f64) -> [f32; N] {
    let mut out = a;
    for (x, y) in out.iter_mut().zip(b) {
        *x = mix(*x, y, alpha);
    }
    out
}

impl UDim {
    /// The value `alpha` of the way to `goal`. The offset is a whole number, rounded to
    /// the nearest.
    pub fn lerp(&self, goal: &UDim, alpha: f64) -> UDim {
        let (from, to) = (f64::from(self.offset), f64::from(goal.offset));
        UDim {
            scale: mix(self.scale, goal.scale, alpha),
            offset: (from + (to - from) * alpha).round() as i32,
        }
    }
}

impl UDim2 {
    /// The value `alpha` of the way to `goal`, each axis by itself.
    pub fn lerp(&self, goal: &UDim2, alpha: f64) -> UDim2 {
        UDim2 {
            x: self.x.lerp(&goal.x, alpha),
            y: self.y.lerp(&goal.y, alpha),
        }
    }
}

/// The value `alpha` of the way from one value to another. `None` if the two are not of
/// one type, or of a type that cannot be tweened.
///
/// A boolean and an enum item have nothing between them: they turn into the goal
/// halfway.
pub fn interpolate(from: &Value, goal: &Value, alpha: f64) -> Option<Value> {
    let number = |a: f64, b: f64| Value::Number(a + (b - a) * alpha);
    Some(match (from, goal) {
        (Value::Number(a), Value::Number(b)) => number(*a, *b),
        (Value::Int(a), Value::Number(b)) => number(*a as f64, *b),
        (Value::Number(a), Value::Int(b)) => number(*a, *b as f64),
        (Value::Int(a), Value::Int(b)) => number(*a as f64, *b as f64),
        (Value::Bool(a), Value::Bool(b)) => Value::Bool(if alpha < 0.5 { *a } else { *b }),
        (Value::Enum(a), Value::Enum(b)) if a.enum_name == b.enum_name => {
            Value::Enum(if alpha < 0.5 { a.clone() } else { b.clone() })
        }
        (Value::Vector2(a), Value::Vector2(b)) => Value::Vector2(mix_all(*a, *b, alpha)),
        (Value::Vector3(a), Value::Vector3(b)) => Value::Vector3(mix_all(*a, *b, alpha)),
        (Value::Color3(a), Value::Color3(b)) => Value::Color3(mix_all(*a, *b, alpha)),
        (Value::CFrame(a), Value::CFrame(b)) => Value::CFrame(a.lerp(b, alpha)),
        (Value::UDim(a), Value::UDim(b)) => Value::UDim(a.lerp(b, alpha)),
        (Value::UDim2(a), Value::UDim2(b)) => Value::UDim2(a.lerp(b, alpha)),
        (Value::Rect(a), Value::Rect(b)) => Value::Rect(Rect {
            min: mix_all(a.min, b.min, alpha),
            max: mix_all(a.max, b.max, alpha),
        }),
        _ => return None,
    })
}

/// Whether a value is of a type that can be tweened.
pub fn can_tween(value: &Value) -> bool {
    interpolate(value, value, 0.0).is_some()
}
