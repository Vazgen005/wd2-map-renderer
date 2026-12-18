use crate::{
    archive::{decode, parse},
    model::project,
    render::validate,
    safe,
};
use i_overlay::{core::fill_rule::FillRule, float::simplify::SimplifyShape};
use std::{collections::HashMap, path::Path};
#[test]
fn road_order_depends_on_local_height() {
    use std::collections::BTreeMap;
    let strip = |a, b, c, d| vec![vec![[a, b], [c, b], [c, d]], vec![[a, b], [c, d], [a, d]]];
    let surfaces = BTreeMap::from([
        ("roads".into(), strip(4., 0., 6., 10.)),
        ("four-lanes".into(), strip(0., 3., 10., 7.)),
    ]);
    for (z, visible) in [(7, false), (-5, true), (-10, true)] {
        let heights = BTreeMap::from([
            ("roads".into(), vec![[z; 3]; 2]),
            ("four-lanes".into(), vec![[-5; 3]; 2]),
        ]);
        let result = crate::crossings::resolve(&surfaces, &heights);
        assert_eq!(
            crate::spawn::contains(&result.visible_highway, [5., 5.]),
            visible
        );
        assert!(crate::spawn::contains(&result.visible_highway, [1., 5.]));
        let length: f64 = result
            .sides
            .iter()
            .map(|&[[x, y], [u, v]]| (x - u).hypot(y - v))
            .sum();
        let expected = match z {
            7 => 8.,
            -5 => 0.,
            _ => 4.,
        };
        assert!((length - expected).abs() < 1e-6);
    }
}
fn fat() -> Vec<u8> {
    [
        0x46415435_u32,
        11,
        0x460601,
        0,
        0,
        0,
        1,
        1,
        0xa0000000,
        0xc0000005,
        2,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect()
}
#[test]
fn packed_offset_and_bounds() {
    let data = fat();
    let names = HashMap::new();
    let e = parse(&data, "test", 16, &names).unwrap();
    assert_eq!((e[0].offset, e[0].size), (11, 5));
    assert!(parse(&data, "test", 15, &names).is_err());
    for len in 0..data.len() {
        assert!(parse(&data[..len], "test", 16, &names).is_err())
    }
}
#[test]
fn bad_fields() {
    for (offset, value) in [
        (0, 1u32),
        (4, 12),
        (8, 0),
        (20, u32::MAX),
        (24, u32::MAX),
        (40, u32::MAX),
        (44, 3),
        (44, 8),
        (48, 1),
    ] {
        let mut data = fat();
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(parse(&data, "test", 16, &HashMap::new()).is_err());
    }
}
#[test]
fn compressed_runs_and_terminal_literals() {
    assert_eq!(
        decode(&[3, 0x14, b'x', 1, 0, b'a', b'b', b'c'], 12).unwrap(),
        b"xxxxxxxxxabc"
    );
    assert!(decode(&[0, 0x10, b'x', 0, 0], 16).is_err());
    assert!(decode(&[0, 0xf0, 255], 4096).is_err());
    assert!(decode(&[128], 20).is_err());
    assert!(decode(&[], usize::MAX).is_err());
}
#[test]
fn xy_round_trip() {
    let p = [-124.375, 54.];
    assert_eq!(project(p), [124.375, 54.]);
    assert_eq!(project(project(p)), p)
}
#[test]
fn union_and_holes() {
    let tris = vec![
        vec![[0., 0.], [1., 0.], [1., 1.]],
        vec![[1., 1.], [0., 1.], [0., 0.]],
    ];
    let shapes = tris.simplify_shape(FillRule::NonZero);
    assert_eq!(shapes.len(), 1);
    assert_eq!(shapes[0][0].len(), 4);
    let mut rings = shapes[0].clone();
    rings.push(vec![[0.2, 0.2], [0.8, 0.2], [0.5, 0.8]]);
    assert_eq!(rings.simplify_shape(FillRule::EvenOdd)[0].len(), 2);
}
#[test]
fn reject_bad_svg() {
    let good = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><g id="a"><path id="b" d="M0 0 1 0 1 1Z"/></g></svg>"#;
    assert_eq!(validate(good).unwrap(), 1);
    for (from, to) in [
        ("M0", "MNaN"),
        ("M0", "M1e999"),
        ("M0", "M?"),
        ("\"b\"", "\"a\""),
        ("path", "image"),
        ("1 1\"", "1 0\""),
        ("</g>", ""),
    ] {
        assert!(validate(&good.replace(from, to)).is_err(), "{from} {to}");
    }
}
#[test]
fn no_escape() {
    for p in [
        "../game.dat",
        "output/../../game.dat",
        "src/main.rs",
        "/tmp/x",
    ] {
        assert!(safe(Path::new(p)).is_err())
    }
}
#[test]
fn spawn_in_hole_is_not_on_land() {
    let land = vec![vec![
        vec![[0., 0.], [8., 0.], [8., 8.], [0., 8.]],
        vec![[3., 3.], [5., 3.], [5., 5.], [3., 5.]],
    ]];
    assert!(crate::spawn::contains(&land, [2., 4.]));
    assert!(!crate::spawn::contains(&land, [4., 4.]));
    assert!(!crate::spawn::contains(&land, [9., 4.]));
}
#[test]
fn coastal_structures_share_path_fill_but_not_the_outline() {
    let square = |x: f64| vec![vec![[x, 0.], [x + 1., 0.], [x + 1., 1.], [x, 1.]]];
    let layers = std::collections::BTreeMap::from([
        (
            "water".into(),
            vec![vec![vec![[-1., -1.], [5., -1.], [5., 2.], [-1., 2.]]]],
        ),
        (
            "park-roads".into(),
            vec![square(0.), square(2.), square(6.)],
        ),
        ("roads".into(), vec![square(4.)]),
        ("four-lanes".into(), vec![]),
        ("railways".into(), vec![]),
    ]);
    let outline = crate::render::road_outline(&layers, &[[[2.01, 0.], [3., 0.]]]).unwrap();
    assert!(!crate::spawn::contains(&outline, [0.5, 0.5]));
    for x in [2.5, 4.5, 6.5] {
        assert!(crate::spawn::contains(&outline, [x, 0.5]));
    }
}
#[test]
fn slanted_material_seam_does_not_get_stroked() {
    let roads = std::collections::BTreeMap::from([
        (
            "roads".into(),
            vec![vec![vec![[0., 0.], [10., 1.], [12., 6.], [0., 5.]]]],
        ),
        (
            "four-lanes".into(),
            vec![vec![vec![
                [10.000004, 1.],
                [20., 1.],
                [20., 6.],
                [12.000004, 6.],
            ]]],
        ),
        ("railways".into(), vec![]),
        ("park-roads".into(), vec![]),
    ]);
    let mut roads = roads;
    roads.insert("water".into(), vec![]);
    let outline = crate::render::road_outline(&roads, &[]).unwrap();
    assert_eq!(outline.len(), 1);
    assert_eq!(outline[0].len(), 1);
    assert!(crate::spawn::contains(&outline, [11., 3.5]));
}
#[test]
fn bridge_meeting_another_road_has_no_internal_outline() {
    let strip = |x, f| vec![vec![vec![[x, 0.], [f, 0.], [f, 2.], [x, 2.]]]];
    // A local road, a highway, a park road and the red band all touch: one outline.
    let roads = std::collections::BTreeMap::from([
        ("roads".into(), strip(0., 5.)),
        ("four-lanes".into(), strip(4., 12.)),
        ("park-roads".into(), strip(12., 14.)),
        ("railways".into(), strip(14., 18.)),
    ]);
    let mut roads = roads;
    roads.insert("water".into(), vec![]);
    let outline = crate::render::road_outline(&roads, &[]).unwrap();
    assert_eq!(outline.len(), 1);
    assert_eq!(outline[0].len(), 1);
    assert_eq!(outline[0][0].len(), 4);
    assert_eq!(
        crate::model::bounds(outline[0][0].iter()),
        [0., 0., 18., 2.]
    );
}
#[test]
fn bridge_walk_uses_xyz_and_leaves_the_approach_open() {
    let water = vec![vec![vec![[-1., -1.], [101., -1.], [101., 11.], [-1., 11.]]]];
    let triangles = vec![
        vec![[0., 0.], [100., 0.], [100., 10.]],
        vec![[0., 0.], [100., 10.], [0., 10.]],
        vec![[100., 0.], [120., 0.], [100., 10.]],
        // Same XY edge but another height: must not walk onto it.
        vec![[100., 0.], [130., 0.], [100., 10.]],
        vec![[120., 0.], [120., 10.], [100., 10.]],
    ];
    let z = [[3; 3], [3; 3], [3; 3], [1; 3], [3; 3]];
    let (decks, edges) = crate::bridges::extract(&triangles, &z, &water);
    assert_eq!(decks.len(), 4);
    assert!(!decks.contains(&triangles[3]));
    assert!(!edges.iter().any(|e| e[0][0] == 100. && e[1][0] == 100.));
}
#[test]
fn gradient_background_is_valid_svg() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-10 -3.000 10.000 5.000"><defs><linearGradient id="background-gradient" gradientUnits="userSpaceOnUse" x1="-10" y1="2.000" x2="-6.016" y2="0"><stop offset="0" stop-color="#62c4ed"/><stop offset="1" stop-color="#6dcdf3"/></linearGradient></defs><style>.background{fill:url(#background-gradient)}</style><g id="background" class="background"><rect x="-10" y="-3.000" width="10.000" height="5.000"/></g></svg>"##;
    assert_eq!(validate(svg).unwrap(), 0);
    assert!(validate(&svg.replace("#62c4ed", "62c4ed")).is_ok()); // stop colour syntax is not checked
    assert!(validate(&svg.replace("id=\"background-gradient\"", "id=\"background\"")).is_err()); // duplicate id
}
