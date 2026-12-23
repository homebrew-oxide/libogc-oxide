// SPDX-License-Identifier: Zlib
//! Expected values come from the C versions of the upstream functions.

use ogc_gu::*;

const A: Mtx = Mtx([
    [1.5, 2.0, -3.0, 4.0],
    [0.5, -6.25, 7.0, 8.0],
    [9.0, 1.0, -11.0, 12.0],
]);
const B: Mtx = Mtx([
    [0.0, 1.0, 2.0, 3.0],
    [-1.0, 0.5, 0.25, -3.0],
    [2.0, -2.0, 1.0, 0.75],
]);
const U: Vec3 = Vec3::new(1.0, -2.0, 3.0);
const V: Vec3 = Vec3::new(0.5, 4.0, -1.5);
const P: Quat = Quat::new(0.1, -0.2, 0.3, 0.9);
const Q: Quat = Quat::new(-0.5, 0.25, 0.75, 0.125);

#[track_caller]
fn close(got: &[f32], want: &[f32]) {
    assert_eq!(got.len(), want.len());
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert!(
            (g - w).abs() <= 2e-6 * w.abs().max(1.0),
            "element {i}: got {g}, want {w}\n{got:?}"
        );
    }
}

#[track_caller]
fn mtx(got: Mtx, want: &[f32]) {
    close(got.0.as_flattened(), want);
}

#[track_caller]
fn mtx44(got: Mtx44, want: &[f32]) {
    close(got.0.as_flattened(), want);
}

#[track_caller]
fn vec(v: Vec3, want: &[f32]) {
    close(&[v.x, v.y, v.z], want);
}

#[track_caller]
fn quat(q: Quat, want: &[f32]) {
    close(&[q.x, q.y, q.z, q.w], want);
}

#[test]
fn projections() {
    mtx44(
        Mtx44::frustum(1.0, -0.5, -2.0, 3.0, 0.5, 100.0),
        &[
            0.2,
            0.0,
            0.2,
            0.0,
            0.0,
            0.6666667,
            0.33333334,
            0.0,
            0.0,
            0.0,
            -0.0050251256,
            -0.5025126,
            0.0,
            0.0,
            -1.0,
            0.0,
        ],
    );
    mtx44(
        Mtx44::perspective(60.0, 1.5, 0.1, 300.0),
        &[
            1.1547006,
            0.0,
            0.0,
            0.0,
            0.0,
            1.7320509,
            0.0,
            0.0,
            0.0,
            0.0,
            -0.0003334445,
            -0.10003335,
            0.0,
            0.0,
            -1.0,
            0.0,
        ],
    );
    mtx44(
        Mtx44::ortho(0.0, 480.0, 0.0, 640.0, 0.5, 300.0),
        &[
            0.003125,
            0.0,
            0.0,
            -1.0,
            0.0,
            -0.004166667,
            0.0,
            1.0,
            0.0,
            0.0,
            -0.003338898,
            -1.0016694,
            0.0,
            0.0,
            0.0,
            1.0,
        ],
    );
}

#[test]
fn light_projections() {
    mtx(
        Mtx::light_perspective(50.0, 1.25, 0.5, -0.5, 0.25, 0.75),
        &[
            0.85780275, 0.0, -0.25, 0.0, 0.0, -1.0722535, -0.75, 0.0, 0.0, 0.0, -1.0, 0.0,
        ],
    );
    mtx(
        Mtx::light_ortho(1.0, -1.0, -2.0, 3.0, 0.5, -0.5, 0.5, 0.5),
        &[0.2, 0.0, 0.0, 0.4, 0.0, -0.5, 0.0, 0.5, 0.0, 0.0, 0.0, 1.0],
    );
    mtx(
        Mtx::light_frustum(1.0, -0.5, -2.0, 3.0, 0.5, 0.5, -0.5, 0.5, 0.25),
        &[
            0.1,
            0.0,
            -0.4,
            0.0,
            0.0,
            -0.33333334,
            -0.4166667,
            0.0,
            0.0,
            0.0,
            -1.0,
            0.0,
        ],
    );
}

#[test]
fn mtx44_product_and_inverse() {
    let mut g = Mtx44::perspective(45.0, 4.0 / 3.0, 1.0, 10.0);
    g.0[0][1] = 0.5;
    g.0[3][3] = 2.0;
    mtx44(
        Mtx44::ortho(0.0, 480.0, 0.0, 640.0, 0.5, 300.0) * g,
        &[
            0.0056583127,
            0.0015625,
            1.0,
            -2.0,
            0.0,
            -0.0100592235,
            -1.0,
            2.0,
            0.0,
            0.0,
            1.0020404,
            -1.9996289,
            0.0,
            0.0,
            -1.0,
            2.0,
        ],
    );
    mtx44(
        g.inverse().unwrap(),
        &[
            0.5522848,
            -0.114381924,
            -0.0,
            -0.0,
            -0.0,
            0.4142136,
            -0.0,
            -0.0,
            -0.0,
            -0.0,
            -1.4999999,
            -0.8333333,
            -0.0,
            -0.0,
            -0.74999994,
            0.08333332,
        ],
    );
    mtx44(g * g.inverse().unwrap(), Mtx44::IDENTITY.0.as_flattened());
    assert_eq!(Mtx44([[1.0; 4]; 4]).inverse(), None);
}

#[test]
fn mtx_products() {
    mtx(
        A * B,
        &[
            -8.0, 8.5, 0.5, 0.25, 20.25, -16.625, 6.4375, 33.5, -23.0, 31.5, 7.25, 27.75,
        ],
    );
    mtx(
        A.then_scale(2.0, 3.0, -1.0),
        &[
            3.0, 4.0, -6.0, 8.0, 1.5, -18.75, 21.0, 24.0, -9.0, -1.0, 11.0, -12.0,
        ],
    );
    mtx(
        A.scale_first(2.0, 3.0, -1.0),
        &[
            3.0, 6.0, 3.0, 4.0, 1.0, -18.75, -7.0, 8.0, 18.0, 3.0, 11.0, 12.0,
        ],
    );
    mtx(
        A.then_translate(2.0, 3.0, -1.0),
        &[
            1.5, 2.0, -3.0, 6.0, 0.5, -6.25, 7.0, 11.0, 9.0, 1.0, -11.0, 11.0,
        ],
    );
    mtx(
        A.translate_first(2.0, 3.0, -1.0),
        &[
            1.5, 2.0, -3.0, 16.0, 0.5, -6.25, 7.0, -16.75, 9.0, 1.0, -11.0, 44.0,
        ],
    );
    assert_eq!(A.then_scale(2.0, 3.0, -1.0), Mtx::scale(2.0, 3.0, -1.0) * A);
    assert_eq!(
        A.scale_first(2.0, 3.0, -1.0),
        A * Mtx::scale(2.0, 3.0, -1.0)
    );
    assert_eq!(
        A.then_translate(2.0, 3.0, -1.0),
        Mtx::translation(2.0, 3.0, -1.0) * A
    );
    assert_eq!(
        A.translate_first(2.0, 3.0, -1.0),
        A * Mtx::translation(2.0, 3.0, -1.0)
    );
    assert_eq!(A * Mtx::IDENTITY, A);
}

#[test]
fn mtx_inverses() {
    mtx(
        A.inverse().unwrap(),
        &[
            1.04,
            0.32,
            -0.08,
            -5.7599998,
            1.1536841,
            0.1768421,
            -0.20210525,
            -3.6042104,
            0.95578945,
            0.27789474,
            -0.17473683,
            -3.9494739,
        ],
    );
    mtx(
        A.inverse_transpose().unwrap(),
        &[
            1.04,
            1.1536841,
            0.95578945,
            0.0,
            0.32,
            0.1768421,
            0.27789474,
            0.0,
            -0.08,
            -0.20210525,
            -0.17473683,
            0.0,
        ],
    );
    mtx(
        A.transpose(),
        &[
            1.5, 0.5, 9.0, 0.0, 2.0, -6.25, 1.0, 0.0, -3.0, 7.0, -11.0, 0.0,
        ],
    );
    assert_eq!(Mtx::scale(1.0, 0.0, 1.0).inverse(), None);
    assert_eq!(Mtx::scale(1.0, 0.0, 1.0).inverse_transpose(), None);
}

#[test]
fn rotations() {
    mtx(
        Mtx::rotation(Axis::X, 0.7),
        &[
            1.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.7648422,
            -0.64421767,
            0.0,
            0.0,
            0.64421767,
            0.7648422,
            0.0,
        ],
    );
    mtx(
        Mtx::rotation(Axis::Y, 0.7),
        &[
            0.7648422,
            0.0,
            0.64421767,
            0.0,
            0.0,
            1.0,
            0.0,
            0.0,
            -0.64421767,
            0.0,
            0.7648422,
            0.0,
        ],
    );
    mtx(
        Mtx::rotation(Axis::Z, 0.7),
        &[
            0.7648422,
            -0.64421767,
            0.0,
            0.0,
            0.64421767,
            0.7648422,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
        ],
    );
    mtx(
        Mtx::rotation_axis(U, 0.7),
        &[
            0.7816392,
            -0.5501172,
            -0.29395786,
            0.0,
            0.4829293,
            0.8320302,
            -0.2729563,
            0.0,
            0.39473978,
            0.07139251,
            0.916015,
            0.0,
        ],
    );
    mtx(
        Mtx::rotation_deg(Axis::Z, 90.0),
        Mtx::rotation_trig(Axis::Z, 1.0, 0.0).0.as_flattened(),
    );
    mtx(
        Mtx::rotation_axis_deg(Vec3::new(0.0, 0.0, 5.0), 90.0),
        Mtx::rotation_trig(Axis::Z, 1.0, 0.0).0.as_flattened(),
    );
}

#[test]
fn camera_and_reflection() {
    mtx(
        Mtx::look_at(U, Vec3::new(0.0, 1.0, 0.0), V),
        &[
            0.9938837,
            0.0,
            -0.11043152,
            -0.6625892,
            0.08814954,
            0.60235524,
            0.7933459,
            -1.2634768,
            0.06651901,
            -0.7982281,
            0.5986711,
            -3.4589884,
        ],
    );
    mtx(
        Mtx::reflection(U, V),
        &[
            0.5, -4.0, 1.5, -12.0, -4.0, -31.0, 12.0, -96.0, 1.5, 12.0, -3.5, 36.0,
        ],
    );
}

#[test]
fn vectors() {
    vec(U.cross(V), &[-9.0, 3.0, 5.0]);
    vec(U.normalize(), &[0.26726124, -0.5345225, 0.8017837]);
    vec(A.transform_point(V), &[17.25, -27.25, 37.0]);
    vec(A.transform_vector(V), &[13.25, -35.25, 25.0]);
    vec(
        Vec3::half_angle(U, V),
        &[-0.5376989, -0.55445314, -0.6351862],
    );
    assert_eq!(U.dot(V), -12.0);
    assert_eq!(U + V, Vec3::new(1.5, 2.0, 1.5));
    assert_eq!(U - V, Vec3::new(0.5, -6.0, 4.5));
    assert_eq!(U * 2.0, Vec3::new(2.0, -4.0, 6.0));
    assert_eq!(Vec3::half_angle(U, -U), Vec3::default());
}

#[test]
fn quaternions() {
    quat(P * Q, &[-0.66249996, -0.02500002, 0.6374999, -0.012500018]);
    quat(
        P.normalize(),
        &[0.10259783, -0.20519566, 0.3077935, 0.9233805],
    );
    quat(
        P.inverse(),
        &[-0.105263166, 0.21052633, -0.3157895, 0.94736844],
    );
    quat(P * P.inverse(), &[0.0, 0.0, 0.0, 1.0]);
    quat(
        Quat::from_mtx(&Mtx::rotation_axis(U, 0.7)),
        &[0.09164329, -0.18328658, 0.27492988, 0.9393727],
    );
    mtx(
        Mtx::from_quat(P.normalize()),
        &[
            0.7263158,
            0.52631575,
            0.44210523,
            0.0,
            -0.61052626,
            0.78947365,
            0.063157886,
            0.0,
            -0.31578946,
            -0.31578946,
            0.8947368,
            0.0,
        ],
    );
    let zero = Quat::new(0.0, 0.0, 0.0, 0.0);
    assert_eq!(zero.normalize(), zero);
    assert_eq!(zero.inverse(), zero);
}

#[test]
fn quaternion_round_trip_inverts() {
    let q = P.normalize();
    quat(Quat::from_mtx(&Mtx::from_quat(q)), &[-q.x, -q.y, -q.z, q.w]);
}

#[test]
fn half_turns_give_finite_quaternions() {
    quat(
        Quat::from_mtx(&Mtx::rotation_trig(Axis::X, 0.0, -1.0)),
        &[1.0, 0.0, 0.0, 0.0],
    );
    quat(
        Quat::from_mtx(&Mtx::rotation_trig(Axis::Y, 0.0, -1.0)),
        &[0.0, 1.0, 0.0, 0.0],
    );
    quat(
        Quat::from_mtx(&Mtx::rotation_trig(Axis::Z, 0.0, -1.0)),
        &[0.0, 0.0, 1.0, 0.0],
    );
}

#[test]
fn reordered_matrix() {
    let r = RoMtx::from(A);
    assert_eq!(r.0[3], [4.0, 8.0, 12.0]);
    assert_eq!(Mtx::from(r), A);
    assert_eq!(Mtx33::from(A).0[1], [0.5, -6.25, 7.0]);
}

#[test]
fn fixed_point() {
    assert_eq!(f32_to_fix32(-1.5), -0x18000);
    assert_eq!(fix32_to_f32(0x28000), 2.5);
    assert_eq!(f32_to_frac8(1.0), 127);
    assert_eq!(f32_to_frac8(-1.0), 0x80);
    assert_eq!(f32_to_frac8(0.5), 64);
}
