//! The arithmetic of `CFrame`, against values Studio printed for the same inputs.

// The numbers are kept as Studio printed them.
#![allow(clippy::excessive_precision)]

use placewright_core::value::CFrame;

fn frame(n: [f32; 12]) -> CFrame {
    CFrame {
        position: [n[0], n[1], n[2]],
        rotation: [[n[3], n[4], n[5]], [n[6], n[7], n[8]], [n[9], n[10], n[11]]],
    }
}

fn numbers(frame: &CFrame) -> Vec<f32> {
    let mut all = frame.position.to_vec();
    all.extend(frame.rotation.iter().flatten());
    all
}

#[track_caller]
fn close(found: &[f32], expected: &[f32]) {
    assert_eq!(found.len(), expected.len());
    for (a, b) in found.iter().zip(expected) {
        assert!(
            (a - b).abs() < 2e-5,
            "found {found:?}, expected {expected:?}"
        );
    }
}

#[track_caller]
fn same(found: &CFrame, expected: [f32; 12]) {
    close(&numbers(found), &expected);
}

/// `CFrame.new(1, 2, 3) * CFrame.Angles(0.3, -0.7, 1.1)`.
fn a() -> CFrame {
    CFrame::from_position([1.0, 2.0, 3.0]) * CFrame::from_euler_xyz_radians([0.3, -0.7, 1.1])
}

/// `CFrame.new(-4, 5, 6) * CFrame.fromOrientation(-0.4, 2.0, 0.5)`.
fn b() -> CFrame {
    CFrame::from_position([-4.0, 5.0, 6.0]) * CFrame::from_euler_yxz_radians([-0.4, 2.0, 0.5])
}

const A: [f32; 12] = [
    1.0,
    2.0,
    3.0,
    0.346929431,
    -0.681633055,
    -0.64421767,
    0.76504761,
    0.603004396,
    -0.226026341,
    0.5425331,
    -0.414442062,
    0.730681717,
];

#[test]
fn angles_in_radians_build_the_rotations_studio_builds() {
    same(&a(), A);
    same(
        &b(),
        [
            -4.0,
            5.0,
            6.0,
            -0.53496635,
            -0.111237988,
            0.837518334,
            0.441580176,
            0.808307052,
            0.389418334,
            -0.720290124,
            0.578157246,
            -0.383296609,
        ],
    );
    same(
        &CFrame::from_euler_xyz_radians([std::f64::consts::FRAC_PI_2, 0.0, 0.0]),
        [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0],
    );
}

#[test]
fn angles_read_back() {
    let xyz = a().to_euler_xyz_radians().map(|n| n as f32);
    close(&xyz, &[0.3, -0.7, 1.1]);
    let yxz = b().to_euler_yxz_radians().map(|n| n as f32);
    close(&yxz, &[-0.4, 2.0, 0.5]);
    let other = a().to_euler_yxz_radians().map(|n| n as f32);
    close(&other, &[0.227_996_51, -0.722_593_3, 0.903_297]);
    let quarter = CFrame::from_euler_xyz_radians([0.0, std::f64::consts::FRAC_PI_2, 0.0]);
    let angles = quarter.to_euler_xyz_radians().map(|n| n as f32);
    close(&angles, &[0.0, std::f32::consts::FRAC_PI_2, 0.0]);
}

#[test]
fn frames_compose_and_invert() {
    same(
        &(a() * b()),
        [
            -7.66118908,
            0.598673582,
            3.14174747,
            -0.0225676,
            -0.962019682,
            0.272045791,
            0.0198045969,
            0.271631569,
            0.962197483,
            -0.99954915,
            0.0271022022,
            0.0129222572,
        ],
    );
    same(
        &a().inverse(),
        [
            -3.50462389,
            0.71895045,
            -1.09577489,
            0.346929431,
            0.76504761,
            0.5425331,
            -0.681633055,
            0.603004396,
            -0.414442062,
            -0.64421767,
            -0.226026341,
            0.730681717,
        ],
    );
    same(
        &a().inverse().times(&b()),
        [
            2.18809462,
            3.9738524,
            4.73505497,
            -0.238546938,
            0.893471062,
            0.380532235,
            0.929444075,
            0.323623478,
            -0.177204981,
            -0.281476796,
            0.311411738,
            -0.907630682,
        ],
    );
    same(
        &(a() * a().inverse()),
        numbers(&CFrame::IDENTITY).try_into().unwrap(),
    );
}

#[test]
fn points_and_directions_change_space() {
    let v = [1.0, 2.0, 3.0];
    close(
        &a().point_to_world(v),
        &[-1.948_989_6, 3.292_977_3, 4.905_694],
    );
    close(&a().point_to_object(v), &[0.0, 0.0, 0.0]);
    close(
        &a().vector_to_world(v),
        &[-2.948_989_6, 1.292_977_5, 1.905_694_2],
    );
    close(
        &a().vector_to_object(v),
        &[3.504_623_9, -0.718_950_45, 1.095_774_9],
    );
    close(
        &a().look_vector(),
        &[0.644_217_67, 0.226_026_34, -0.730_681_7],
    );
    close(
        &a().right_vector(),
        &[0.346_929_43, 0.765_047_6, 0.542_533_1],
    );
    close(
        &a().up_vector(),
        &[-0.681_633_06, 0.603_004_4, -0.414_442_06],
    );
}

#[test]
fn a_frame_looks_at_a_point() {
    let up = [0.0, 1.0, 0.0];
    same(
        &CFrame::look_at([1.0, 2.0, 3.0], [4.0, -5.0, 6.0], up),
        [
            1.0,
            2.0,
            3.0,
            -0.707106769,
            0.604707897,
            -0.366508365,
            0.0,
            0.518321097,
            0.855186164,
            0.707106769,
            0.604707897,
            -0.366508365,
        ],
    );
    same(
        &CFrame::look_at([1.0, 2.0, 3.0], [4.0, -5.0, 6.0], [1.0, 0.0, 0.0]),
        [
            1.0,
            2.0,
            3.0,
            0.0,
            0.930414855,
            -0.366508365,
            0.393919319,
            0.336874336,
            0.855186164,
            0.919145048,
            -0.144374728,
            -0.366508365,
        ],
    );
    same(
        &CFrame::look_along([1.0, 2.0, 3.0], [0.0, 0.0, 5.0], up),
        [1.0, 2.0, 3.0, -1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -1.0],
    );
}

#[test]
fn looking_straight_up_or_down_takes_the_x_axis_as_up() {
    let up = [0.0, 1.0, 0.0];
    same(
        &CFrame::look_at([0.0; 3], [0.0, 5.0, 0.0], up),
        [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -1.0, -1.0, 0.0, 0.0],
    );
    same(
        &CFrame::look_at([0.0; 3], [0.0, -5.0, 0.0], up),
        [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0],
    );
}

#[test]
fn looking_at_its_own_position_is_not_a_number() {
    let lost = CFrame::look_at([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], [0.0, 1.0, 0.0]);
    assert_eq!(lost.position, [1.0, 2.0, 3.0]);
    assert!(lost.rotation.iter().flatten().all(|n| n.is_nan()));
}

#[test]
fn an_axis_and_an_angle_or_a_quaternion_give_a_rotation() {
    same(
        &CFrame::from_axis_angle([1.0, 2.0, 3.0], 0.8),
        [
            0.0,
            0.0,
            0.0,
            0.718370497,
            -0.531836748,
            0.448434353,
            0.618492007,
            0.783361912,
            -0.0617386401,
            -0.318451524,
            0.321704298,
            0.891680956,
        ],
    );
    same(
        &CFrame::from_quaternion([1.0, 2.0, 3.0], [0.1, 0.2, 0.3, 0.4]),
        [
            1.0,
            2.0,
            3.0,
            0.133333325,
            -0.666666687,
            0.73333329,
            0.933333337,
            0.333333313,
            0.133333355,
            -0.333333313,
            0.666666627,
            0.666666687,
        ],
    );
}

#[test]
fn frames_interpolate_along_the_shortest_turn() {
    same(
        &a().lerp(&b(), 0.25),
        [
            -0.25,
            2.75,
            3.75,
            0.527778625,
            -0.846015811,
            -0.0755461752,
            0.848217607,
            0.529621959,
            -0.00526074506,
            0.0444615893,
            -0.0613030717,
            0.997128427,
        ],
    );
    same(
        &a().lerp(&b(), 1.5),
        [
            -6.5,
            6.5,
            7.5,
            -0.94891119,
            0.250241697,
            -0.192216814,
            0.256460011,
            0.966523647,
            -0.00776811875,
            0.183838189,
            -0.0566671714,
            -0.98132205,
        ],
    );
    same(&a().lerp(&b(), 0.0), A);
    same(&a().lerp(&a(), 0.5), A);
}

#[test]
fn columns_build_a_frame() {
    let made = CFrame::from_columns(
        [1.0, 2.0, 3.0],
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
    );
    same(
        &made,
        [1.0, 2.0, 3.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0],
    );
    assert_eq!(frame(A).back_vector(), [A[5], A[8], A[11]]);
}

#[test]
fn every_rotation_order_goes_there_and_back() {
    use placewright_core::value::RotationOrder;
    for number in 0..6 {
        let order = RotationOrder::from_number(number).unwrap();
        for angles in [[0.3, -0.7, 1.1], [-1.2, 0.4, 2.9], [0.0, 0.0, 0.0]] {
            let there = CFrame::from_euler(angles, order);
            let back = CFrame::from_euler(there.to_euler(order), order);
            close(&numbers(&there), &numbers(&back));
        }
        // A quarter turn of the middle axis, where two axes are one.
        for quarter in [0.5, -0.5] {
            let turned = [quarter * std::f64::consts::PI; 3];
            let there = CFrame::from_euler(turned, order);
            let back = CFrame::from_euler(there.to_euler(order), order);
            close(&numbers(&there), &numbers(&back));
        }
    }
    let angles = [0.3, -0.7, 1.1];
    assert_eq!(
        CFrame::from_euler(angles, RotationOrder::Xyz),
        CFrame::from_euler_xyz_radians(angles)
    );
    assert_eq!(
        CFrame::from_euler(angles, RotationOrder::Yxz),
        CFrame::from_euler_yxz_radians(angles)
    );
    assert_eq!(RotationOrder::from_number(6), None);
}

#[test]
fn an_axis_and_an_angle_come_back_out() {
    let axis = [0.6, 0.0, -0.8];
    let (found, angle) = CFrame::from_axis_angle(axis, 1.25).to_axis_angle();
    close(&found, &axis);
    close(&[angle as f32], &[1.25]);
    assert_eq!(CFrame::IDENTITY.to_axis_angle(), ([1.0, 0.0, 0.0], 0.0));
    close(&[a().angle_to(&a()) as f32], &[0.0]);
    let turned = a() * CFrame::from_axis_angle(axis, -0.75);
    close(&[a().angle_to(&turned) as f32], &[0.75]);
}

#[test]
fn the_shortest_turn_between_two_directions() {
    let turn = CFrame::between_directions([0.0, 2.0, 0.0], [3.0, 0.0, 0.0]);
    close(&turn.vector_to_world([0.0, 1.0, 0.0]), &[1.0, 0.0, 0.0]);
    for direction in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.3, -0.4, 0.5]] {
        let back = direction.map(|n: f32| -n);
        let turn = CFrame::between_directions(direction, back);
        close(&turn.vector_to_world(direction), &back);
        let still = CFrame::between_directions(direction, direction);
        close(&numbers(&still), &numbers(&CFrame::IDENTITY));
    }
}

#[test]
fn a_skewed_frame_is_made_square() {
    let skewed = CFrame {
        position: [1.0, 2.0, 3.0],
        rotation: [[2.0, 0.5, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 3.0]],
    };
    same(
        &skewed.orthonormalized(),
        [1.0, 2.0, 3.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
    );
    close(&numbers(&a().orthonormalized()), &numbers(&a()));
}
