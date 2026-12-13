use super::*;

#[test]
fn hitzone_color_is_independent_of_critical_markers() {
    let grey = [166, 175, 187];
    let white = [255, 248, 225];
    let yellow = [255, 196, 60];
    for (zone, ink) in [
        (0, white),
        (1, grey),
        (24, grey),
        (25, white),
        (44, white),
        (45, yellow),
    ] {
        for crit in [false, true] {
            let mut n = Numbers::EMPTY;
            n.push(
                20,
                true,
                if crit { 1.25 } else { 1. },
                Bonuses {
                    elemental: crit,
                    status: false,
                },
                zone,
                [0.; 2],
            );
            let p = n.items.iter().flatten().next().unwrap();
            assert_eq!(p.ink, ink);
            assert_eq!(p.has_mark(), crit);
        }
    }
}

#[test]
fn options_and_affinity() {
    let mut options = Options::DEFAULT;
    assert_eq!(options.style(true, 1., false), Some(Style::Normal));
    assert_eq!(options.style(true, 1.25, false), Some(Style::Critical));
    assert_eq!(options.style(true, 0.75, false), Some(Style::Negative));
    assert_eq!(options.style(false, 1.25, false), None);
    assert_eq!(options.style(true, 1.25, true), Some(Style::Elemental));
    assert_eq!(options.style(false, 1.25, true), None);
    options.party = true;
    assert_eq!(options.style(false, 1.25, true), Some(Style::Ally));
    assert_eq!(options.style(false, 1., false), Some(Style::Ally));
    options.enabled = false;
    assert_eq!(options.style(true, 1.25, false), None);
    assert_eq!(options.style(false, 1., false), None);
}

fn check_layout(n: &Numbers) {
    for (i, item) in n.items.iter().enumerate() {
        if let Some(p) = item {
            let [left, right, above, below] = p.extents();
            assert!(p.x >= left && p.x <= 1280. - right && p.y >= above && p.y <= 720. - below);
            assert!(
                n.items[..i]
                    .iter()
                    .flatten()
                    .all(|other| !p.overlaps(*other))
            );
        }
    }
}

#[test]
fn bonuses_keep_one_anchor_and_one_footprint() {
    let mut layout = None;
    for elemental in [false, true] {
        for status in [false, true] {
            let mut n = Numbers::EMPTY;
            n.options.party = true;
            for local in [true, false] {
                n.push(128, local, 1.25, Bonuses { elemental, status }, 45, [0.; 2]);
            }
            let mut hits = n.items.iter().flatten();
            let own = *hits.next().unwrap();
            let ally = *hits.next().unwrap();
            assert_eq!(own.status_crit, status);
            assert_eq!(own.style == Style::Elemental, elemental);
            assert!(!ally.has_mark() && !ally.status_crit);
            let bounds = (own.x, own.y, own.last_digit_x(), own.extents());
            assert_eq!(*layout.get_or_insert(bounds), bounds);
        }
    }
}

#[test]
fn combined_and_negative_marks_stay_clear_at_all_four_edges() {
    for size in [75, 100, 150] {
        let mut n = Numbers::EMPTY;
        n.options.size = size;
        for x in [-640., 640.] {
            for y in [-360., 360.] {
                for (affinity, elemental, status) in [
                    (1.25, true, true),
                    (0.75, false, false),
                    (1.25, false, true),
                    (1.25, true, false),
                ] {
                    n.push(
                        110,
                        true,
                        affinity,
                        Bonuses { elemental, status },
                        45,
                        [x, y],
                    );
                }
            }
        }
        assert_eq!(n.items.iter().flatten().count(), 16);
        check_layout(&n);
        n.tick(BURST_LIFETIME - 0.01);
        check_layout(&n);
        n.tick(LIFETIME - BURST_LIFETIME);
        check_layout(&n);
    }
}

#[test]
fn simultaneous_contacts_and_dense_bursts() {
    let mut n = Numbers::EMPTY;
    for amount in [12, 34, 56, 78, 90, 11] {
        n.push(amount, true, 1., Bonuses::default(), 0, [0.; 2]);
    }
    assert_eq!(n.items.iter().flatten().count(), 6);
    check_layout(&n);
    for i in 1..200 {
        let offset = [(i % 8) as f32 * 5., (i % 4) as f32 * 4.];
        n.push(
            i,
            true,
            if i % 3 == 0 { 1.25 } else { 1. },
            Bonuses::default(),
            0,
            offset,
        );
        assert!(n.items.iter().flatten().any(|p| p.amount == i));
        n.tick(0.007);
        check_layout(&n);
    }
    n.tick(1.);
    assert!(n.items.iter().all(Option::is_none));
}

#[test]
fn skip_invalid_and_keep_edges_visible() {
    let mut n = Numbers::EMPTY;
    n.push(0, true, 1., Bonuses::default(), 0, [0.; 2]);
    for dx in [641., -641., f32::NAN, f32::INFINITY] {
        n.push(5, true, 1., Bonuses::default(), 0, [dx, 0.]);
    }
    assert!(n.items.iter().all(Option::is_none));
    n.options.size = 150;
    for x in [-640., 640.] {
        for y in [-360., 360.] {
            n.push(10000, true, 1.25, Bonuses::default(), 0, [x, y]);
        }
    }
    assert_eq!(n.items.iter().flatten().count(), 4);
    check_layout(&n);
    n.tick(LIFETIME - 0.05);
    check_layout(&n);
    assert!(n.items.iter().flatten().all(|p| p.animation().1 < 0.15));
    n.tick(f32::NAN);
    assert!(n.items.iter().all(Option::is_none));
}

#[test]
fn time_based_animation() {
    for hz in [30., 60., 120.] {
        let mut n = Numbers::EMPTY;
        n.push(135, true, 1.25, Bonuses::default(), 0, [0.; 2]);
        let start = *n.items.iter().flatten().next().unwrap();
        for _ in 0..(0.5 * hz) as usize {
            n.tick(1. / hz);
        }
        let p = *n.items.iter().flatten().next().unwrap();
        assert!((p.y - (start.y - 25.)).abs() < 0.002);
        assert_eq!(p.animation(), (1., 1.));
        n.tick(0.39);
        assert!(n.items.iter().all(Option::is_none));
    }
}

#[test]
fn dense_hits_use_less_ink_and_expire_earlier() {
    let mut n = Numbers::EMPTY;
    for amount in 1..=12 {
        n.push(amount, true, 1.25, Bonuses::default(), 0, [0.; 2]);
    }
    n.options.party = true;
    n.push(99, false, 1., Bonuses::default(), 0, [0.; 2]);
    let recent: Vec<_> = n.items.iter().flatten().map(|p| p.amount).collect();
    assert_eq!(recent, [7, 8, 9, 10, 11, 12]);
    assert!(
        n.items
            .iter()
            .flatten()
            .all(|p| p.has_mark() && p.animation().0 < 1.)
    );
    n.push(123, true, 1.25, Bonuses::default(), 0, [400., 0.]);
    n.tick(BURST_LIFETIME);
    let remaining: Vec<_> = n.items.iter().flatten().collect();
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].has_mark());
}
