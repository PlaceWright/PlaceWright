//! The easing curves, and the arithmetic of a tween along them.

use placewright_core::easing::{ease, EasingDirection, EasingStyle};
use placewright_core::tween::{can_tween, interpolate, TweenInfo};
use placewright_core::value::{CFrame, Rect, UDim, UDim2};
use placewright_core::Value;

use EasingDirection::{In, InOut, Out};

#[track_caller]
fn near(found: f64, expected: f64) {
    assert!(
        (found - expected).abs() < 1e-6,
        "found {found}, expected {expected}"
    );
}

#[test]
fn every_curve_runs_from_zero_to_one_exactly() {
    for (style, _) in EasingStyle::ALL {
        for direction in [In, Out, InOut] {
            assert_eq!(ease(style, direction, 0.0), 0.0);
            assert_eq!(ease(style, direction, 1.0), 1.0);
            assert_eq!(ease(style, direction, -3.0), 0.0);
            assert_eq!(ease(style, direction, 7.0), 1.0);
            near(ease(style, InOut, 0.5), 0.5);
        }
    }
}

#[test]
fn out_is_in_backwards_and_in_out_is_both() {
    for (style, _) in EasingStyle::ALL {
        for step in 1..20 {
            let t = f64::from(step) / 20.0;
            near(ease(style, Out, t), 1.0 - ease(style, In, 1.0 - t));
            let both = if t < 0.5 {
                ease(style, In, 2.0 * t) / 2.0
            } else {
                0.5 + ease(style, Out, 2.0 * t - 1.0) / 2.0
            };
            near(ease(style, InOut, t), both);
        }
    }
}

#[test]
fn each_style_has_its_shape() {
    let a_quarter_in = [
        (EasingStyle::Linear, 0.25),
        (EasingStyle::Sine, 0.076_120_467),
        (EasingStyle::Back, -0.064_136_562),
        (EasingStyle::Quad, 0.0625),
        (EasingStyle::Cubic, 0.015_625),
        (EasingStyle::Quart, 0.003_906_25),
        (EasingStyle::Quint, 0.000_976_562_5),
        (EasingStyle::Exponential, 0.005_524_271_7),
        (EasingStyle::Circular, 0.031_754_163),
        (EasingStyle::Bounce, 0.027_343_75),
    ];
    for (style, expected) in a_quarter_in {
        near(ease(style, In, 0.25), expected);
    }
    // The two that go past the end.
    assert!(ease(EasingStyle::Back, Out, 0.7) > 1.0);
    assert!(ease(EasingStyle::Elastic, Out, 0.15) > 1.0);
}

#[test]
fn numbers_of_the_enum_items_go_both_ways() {
    for (style, number) in EasingStyle::ALL {
        assert_eq!(EasingStyle::from_number(number), Some(style));
        assert_eq!(style.number(), number);
    }
    assert_eq!(EasingStyle::from_number(11), None);
    for number in 0..3 {
        let direction = EasingDirection::from_number(number).unwrap();
        assert_eq!(direction.number(), number);
    }
    assert_eq!(EasingDirection::from_number(3), None);
}

fn linear(time: f64) -> TweenInfo {
    TweenInfo {
        time,
        style: EasingStyle::Linear,
        ..TweenInfo::default()
    }
}

#[test]
fn a_tween_runs_once_there_and_back_or_for_ever() {
    let once = linear(2.0);
    assert_eq!(once.length(), 2.0);
    assert_eq!(once.alpha(0.5), 0.25);
    assert_eq!(once.alpha(2.0), 1.0);
    assert_eq!(once.alpha(9.0), 1.0);

    let back = TweenInfo {
        reverses: true,
        repeat_count: 1,
        ..linear(2.0)
    };
    assert_eq!(back.length(), 8.0);
    assert_eq!(back.alpha(2.0), 1.0);
    assert_eq!(back.alpha(3.0), 0.5);
    assert_eq!(back.alpha(5.0), 0.5);
    assert_eq!(back.alpha(8.0), 0.0);

    let for_ever = TweenInfo {
        repeat_count: -1,
        ..linear(2.0)
    };
    assert_eq!(for_ever.length(), f64::INFINITY);
    assert_eq!(for_ever.alpha(1001.0), 0.5);
}

#[test]
fn odd_times_end_at_once() {
    for time in [0.0, -1.0, f64::NAN] {
        let info = linear(time);
        assert_eq!(info.length(), 0.0);
        assert_eq!(info.alpha(0.0), 1.0);
    }
    let for_ever = TweenInfo {
        repeat_count: -1,
        ..linear(0.0)
    };
    assert_eq!(for_ever.alpha(3.0), 1.0);
}

#[test]
fn values_between_two_values() {
    let halfway = |a: Value, b: Value| interpolate(&a, &b, 0.5);
    let quarter = |a: Value, b: Value| interpolate(&a, &b, 0.25);
    let number = Value::Number;
    assert_eq!(halfway(number(2.0), number(6.0)), Some(number(4.0)));
    assert_eq!(quarter(Value::Int(0), number(6.0)), Some(number(1.5)));
    assert_eq!(
        halfway(Value::Vector2([0.0, 2.0]), Value::Vector2([1.0, 4.0])),
        Some(Value::Vector2([0.5, 3.0]))
    );
    assert_eq!(
        halfway(Value::Color3([0.0; 3]), Value::Color3([1.0, 0.5, 0.0])),
        Some(Value::Color3([0.5, 0.25, 0.0]))
    );
    let udim = |scale, offset| UDim { scale, offset };
    assert_eq!(
        halfway(Value::UDim(udim(0.0, 0)), Value::UDim(udim(1.0, 5))),
        Some(Value::UDim(udim(0.5, 3)))
    );
    let udim2 = |x, y| Value::UDim2(UDim2 { x, y });
    assert_eq!(
        halfway(
            udim2(udim(0.0, 0), udim(0.0, 10)),
            udim2(udim(1.0, 100), udim(0.5, 20))
        ),
        Some(udim2(udim(0.5, 50), udim(0.25, 15)))
    );
    let rect = |min, max| Value::Rect(Rect { min, max });
    assert_eq!(
        halfway(rect([0.0; 2], [2.0; 2]), rect([1.0; 2], [4.0; 2])),
        Some(rect([0.5; 2], [3.0; 2]))
    );
    let frame = |x| Value::CFrame(CFrame::from_position([x, 0.0, 0.0]));
    assert_eq!(halfway(frame(0.0), frame(4.0)), Some(frame(2.0)));
}

#[test]
fn a_boolean_and_an_item_turn_halfway() {
    let turn = |alpha| interpolate(&Value::Bool(false), &Value::Bool(true), alpha);
    assert_eq!(turn(0.49), Some(Value::Bool(false)));
    assert_eq!(turn(0.5), Some(Value::Bool(true)));
    let item = |number| Value::enum_item("Material", number);
    assert_eq!(interpolate(&item(1), &item(2), 0.9), Some(item(2)));
    let other = Value::enum_item("Font", 2);
    assert_eq!(interpolate(&item(1), &other, 0.9), None);
}

#[test]
fn other_types_cannot_be_tweened() {
    assert!(can_tween(&Value::Number(1.0)));
    for value in [Value::string("a"), Value::Nil, Value::Instance(None)] {
        assert!(!can_tween(&value));
    }
    assert_eq!(
        interpolate(&Value::Number(1.0), &Value::Bool(true), 0.5),
        None
    );
}
