use super::*;

#[test]
fn options_and_affinity() {
    let mut options = Options::DEFAULT;
    assert_eq!(options.style(true, 1.), Some(Style::Normal));
    assert_eq!(options.style(true, 1.25), Some(Style::Critical));
    assert_eq!(options.style(true, 0.75), Some(Style::Negative));
    assert_eq!(options.style(false, 1.25), None);
    options.party = true;
    assert_eq!(options.style(false, 1.), Some(Style::Ally));
    options.enabled = false;
    assert_eq!(options.style(true, 1.25), None);
    assert_eq!(options.style(false, 1.), None);
}

fn check_layout(n: &Numbers) {
    for (i, item) in n.items.iter().enumerate() {
        if let Some(p) = item {
            let [w, h] = p.half_size();
            assert!(p.x >= w && p.x <= 1280. - w && p.y >= h && p.y <= 720. - h);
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
fn simultaneous_contacts_and_dense_bursts() {
    let mut n = Numbers::EMPTY;
    for amount in [12, 34, 56, 78, 90, 11] {
        n.push(amount, true, 1., [0.; 2]);
    }
    assert_eq!(n.items.iter().flatten().count(), 6);
    check_layout(&n);
    for i in 1..200 {
        let offset = [(i % 8) as f32 * 5., (i % 4) as f32 * 4.];
        n.push(i, true, if i % 3 == 0 { 1.25 } else { 1. }, offset);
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
    n.push(0, true, 1., [0.; 2]);
    for dx in [641., -641., f32::NAN, f32::INFINITY] {
        n.push(5, true, 1., [dx, 0.]);
    }
    assert!(n.items.iter().all(Option::is_none));
    n.options.size = 150;
    for x in [-640., 640.] {
        for y in [-360., 360.] {
            n.push(10000, true, 1.25, [x, y]);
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
        n.push(135, true, 1.25, [0.; 2]);
        let start = *n.items.iter().flatten().next().unwrap();
        for _ in 0..(0.5 * hz) as usize {
            n.tick(1. / hz);
        }
        let p = *n.items.iter().flatten().next().unwrap();
        assert!((p.y - (start.y - 25.)).abs() < 0.002);
        assert_eq!(p.animation(), (1.12, 1.));
        n.tick(0.39);
        assert!(n.items.iter().all(Option::is_none));
    }
}

#[test]
fn dense_hits_use_less_ink_and_expire_earlier() {
    let mut n = Numbers::EMPTY;
    for amount in 1..=12 {
        n.push(amount, true, 1.25, [0.; 2]);
    }
    n.options.party = true;
    n.push(99, false, 1., [0.; 2]);
    let recent: Vec<_> = n.items.iter().flatten().map(|p| p.amount).collect();
    assert_eq!(recent, [7, 8, 9, 10, 11, 12]);
    assert!(
        n.items
            .iter()
            .flatten()
            .all(|p| !p.glint() && p.animation().0 < 1.)
    );
    n.push(123, true, 1.25, [400., 0.]);
    n.tick(BURST_LIFETIME);
    let remaining: Vec<_> = n.items.iter().flatten().collect();
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].glint());
}
