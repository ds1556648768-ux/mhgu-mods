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

#[test]
fn style_registry_resolves_exact_and_namespace_wildcard() {
    use mhgu_utilities_api::damage_numbers::DamageStyle;

    let mut reg = StyleRegistry::EMPTY;
    let ns = u32::from_le_bytes(*b"EXTM");
    let group = DamageStyle::new(DamageSource::new(ns, 0))
        .label(c"Mod Follow-up")
        .scale_pct(85)
        .hide_crit_mark();
    let fire = DamageStyle::new(DamageSource::new(ns, 1)).color([255, 110, 40]);
    let ice = DamageStyle::new(DamageSource::new(ns, 2))
        .color([80, 220, 255])
        .scale_pct(120);

    for style in [&group, &fire, &ice] {
        let raw = style.to_raw();
        assert!(unsafe { reg.register_raw(&raw) });
    }
    assert_eq!(reg.snapshot_toggles().len(), 1);
    assert_eq!(
        reg.resolve(DamageSource::new(ns, 1)),
        ResolvedStyle {
            enabled: true,
            color: Some([255, 110, 40]),
            scale_pct: 85,
            hide_crit_mark: true,
        }
    );
    assert_eq!(
        reg.resolve(DamageSource::new(ns, 2)),
        ResolvedStyle {
            enabled: true,
            color: Some([80, 220, 255]),
            scale_pct: 120,
            hide_crit_mark: true,
        }
    );
    assert_eq!(
        reg.resolve(DamageSource::new(ns, 9)),
        ResolvedStyle {
            enabled: true,
            color: None,
            scale_pct: 85,
            hide_crit_mark: true,
        }
    );

    // Disabling the namespace wildcard suppresses all kinds in that namespace.
    reg.set_enabled(DamageSource::new(ns, 0), false);
    assert!(!reg.resolve(DamageSource::new(ns, 1)).enabled);
    assert!(!reg.resolve(DamageSource::new(ns, 2)).enabled);
    assert!(!reg.resolve(DamageSource::new(ns, 9)).enabled);
    assert_eq!(reg.resolve(DamageSource::NONE), ResolvedStyle::DEFAULT);
    assert_eq!(
        reg.resolve(DamageSource::new(u32::from_le_bytes(*b"OTHR"), 1)),
        ResolvedStyle::DEFAULT
    );
}

#[test]
fn style_registry_validation_re_register_and_label_ids() {
    use mhgu_utilities_api::damage_numbers::DamageStyle;

    let mut reg = StyleRegistry::EMPTY;
    assert!(!unsafe { reg.register_raw(core::ptr::null()) });

    let ns_a = u32::from_le_bytes(*b"MODA");
    let ns_b = u32::from_le_bytes(*b"MODB");

    let mut bad = DamageStyle::new(DamageSource::new(ns_a, 1)).to_raw();
    bad.struct_size = 16;
    assert!(!unsafe { reg.register_raw(&bad) });
    bad.struct_size = 257;
    assert!(!unsafe { reg.register_raw(&bad) });

    let zero_ns = DamageStyle::new(DamageSource::new(0, 1)).to_raw();
    assert!(!unsafe { reg.register_raw(&zero_ns) });

    let mut bad_flags = DamageStyle::new(DamageSource::new(ns_a, 1)).to_raw();
    bad_flags.flags = 1 << 31;
    assert!(!unsafe { reg.register_raw(&bad_flags) });

    let invalid_utf8 = b"\xff\xfe\0";
    let mut bad_label = DamageStyle::new(DamageSource::new(ns_a, 1)).to_raw();
    bad_label.label = invalid_utf8.as_ptr().cast();
    assert!(!unsafe { reg.register_raw(&bad_label) });

    // Empty or hidden-only labels register without adding a UI toggle.
    let blank = DamageStyle::new(DamageSource::new(ns_a, 9))
        .label(c"##hidden")
        .color([10, 20, 30])
        .to_raw();
    assert!(unsafe { reg.register_raw(&blank) });
    assert!(reg.snapshot_toggles().is_empty());

    // Two sources sharing the same visible text receive distinct ImGui IDs.
    let a = DamageStyle::new(DamageSource::new(ns_a, 1))
        .label(c"Burst##caller")
        .color([100, 200, 255])
        .to_raw();
    let b = DamageStyle::new(DamageSource::new(ns_b, 1))
        .label(c"Burst")
        .color([255, 100, 150])
        .default_disabled()
        .to_raw();
    assert!(unsafe { reg.register_raw(&a) });
    assert!(unsafe { reg.register_raw(&b) });

    let toggles = reg.snapshot_toggles();
    assert_eq!(toggles.len(), 2);
    assert_eq!(
        toggles[0].1.to_str().unwrap(),
        format!("Burst##{:08x}:1", ns_a)
    );
    assert!(toggles[0].2);
    assert_eq!(
        toggles[1].1.to_str().unwrap(),
        format!("Burst##{:08x}:1", ns_b)
    );
    assert!(!toggles[1].2);

    // Re-registering updates visuals without duplicating toggles or clobbering user toggle state.
    reg.set_enabled(DamageSource::new(ns_b, 1), true);
    let b_updated = DamageStyle::new(DamageSource::new(ns_b, 1))
        .label(c"追伤特效显示超长中文标签用于验证截断后依然保持合法编码且不会崩溃溢出边界")
        .color([50, 255, 120])
        .scale_pct(140)
        .default_disabled()
        .to_raw();
    assert!(unsafe { reg.register_raw(&b_updated) });
    assert_eq!(reg.snapshot_toggles().len(), 2);
    let resolved = reg.resolve(DamageSource::new(ns_b, 1));
    assert!(resolved.enabled);
    assert_eq!(resolved.color, Some([50, 255, 120]));
    assert_eq!(resolved.scale_pct, 140);
    assert!(
        reg.snapshot_toggles()[1]
            .1
            .to_str()
            .unwrap()
            .split("##")
            .next()
            .unwrap()
            .len()
            <= MAX_LABEL_BYTES
    );
}

#[test]
fn custom_style_applies_color_scale_highlight_and_hides_crit_marks() {
    let mut n = Numbers::EMPTY;
    let custom = ResolvedStyle {
        enabled: true,
        color: Some([80, 220, 255]),
        scale_pct: 80,
        hide_crit_mark: true,
    };
    n.push_styled(
        180,
        true,
        1.25,
        Bonuses {
            elemental: true,
            status: true,
        },
        45,
        [0.; 2],
        custom,
    );
    let p = n.items.iter().flatten().next().unwrap();
    assert_eq!(p.ink, [80, 220, 255]);
    assert_eq!(p.style, Style::Normal);
    assert!(!p.has_mark());
    assert!(!p.status_crit);
    assert!((p.unit - 0.8).abs() < 1e-6);

    // Disabled style emits nothing.
    let mut hidden = Numbers::EMPTY;
    hidden.push_styled(
        180,
        true,
        1.,
        Bonuses::default(),
        45,
        [0.; 2],
        ResolvedStyle {
            enabled: false,
            ..custom
        },
    );
    assert!(hidden.items.iter().all(Option::is_none));

    // Max global size + max per-source scale still stays inside screen bounds at all corners.
    let mut big = Numbers::EMPTY;
    big.options.size = 150;
    let max_style = ResolvedStyle {
        enabled: true,
        color: Some([255, 90, 200]),
        scale_pct: 150,
        hide_crit_mark: false,
    };
    for x in [-640., 640.] {
        for y in [-360., 360.] {
            big.push_styled(
                9999,
                true,
                1.25,
                Bonuses {
                    elemental: true,
                    status: true,
                },
                45,
                [x, y],
                max_style,
            );
        }
    }
    assert_eq!(big.items.iter().flatten().count(), 4);
    check_layout(&big);

    // Highlight preserves built-in colors and brightens custom RGB without overflow.
    assert_eq!(highlight([255, 196, 60]), [255, 228, 179]);
    assert_eq!(highlight([255, 248, 225]), [255, 255, 252]);
    assert_eq!(highlight([166, 175, 187]), [214, 221, 230]);
    let cyan_top = highlight([80, 220, 255]);
    assert!(cyan_top[0] > 80 && cyan_top[1] > 220 && cyan_top[2] == 255);
    assert_eq!(highlight([255, 255, 255]), [255, 255, 255]);
    assert!(highlight([0, 0, 0])[0] > 100);
}
