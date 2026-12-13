use super::{Numbers, Popup, Style};
use forge::{
    imgui::{self, DrawList},
    sys::imgui::{ImDrawFlags, ImGuiSliderFlags, ImVec2},
};
use mhgu_sdk::{
    monster::hit::{self, HunterDamage},
    scene::Scene,
    sync::Shared,
    weapon::style::movement,
};

static NUMBERS: Shared<Numbers> = Shared::new(Numbers::EMPTY);

pub fn subscribe() {
    if !hit::observe_hunter_damage(on_damage) {
        forge::log::prelude::warn!("Damage numbers require mhgu::HunterDamageV1");
    }
}

extern "C" fn on_damage(hit: &HunterDamage) {
    if !NUMBERS.with(|n| n.options.enabled && (hit.local || n.options.party))
        || !matches!(Scene::current(), Some(Scene::Quest(_)))
    {
        return;
    }
    // Freeze the projection at impact. No engine pointers or camera access on
    // the rendering thread, and turning the camera won't drag the text along.
    if let Some(offset) = unsafe { movement::hud_projection(hit.position) } {
        NUMBERS.with(|n| n.push(hit.amount, hit.local, hit.affinity, offset));
    }
}

pub fn settings() {
    let mut options = NUMBERS.with(|n| n.options);
    let mut changed = imgui::checkbox(c"Damage numbers", &mut options.enabled);
    if options.enabled {
        changed |= imgui::checkbox(c"Show party hits", &mut options.party);
        changed |= imgui::slider_int(
            c"Size (%)",
            &mut options.size,
            75,
            150,
            ImGuiSliderFlags::AlwaysClamp,
        );
    }
    if changed {
        NUMBERS.with(|n| {
            *n = Numbers {
                options,
                ..Numbers::EMPTY
            }
        });
    }
}

pub fn draw() {
    let io = imgui::get_io();
    let (size, dt) = (io.DisplaySize, io.DeltaTime);
    let items = NUMBERS.with(|numbers| {
        numbers.tick(dt);
        numbers.items
    });
    if items.iter().all(Option::is_none) || !(size.x > 0. && size.y > 0.) {
        return;
    }
    let scale = (size.x / 1280.).min(size.y / 720.);
    let list = DrawList::background();
    for popup in items.into_iter().flatten() {
        let center = ImVec2::new(
            size.x * 0.5 + (popup.x - 640.) * scale,
            size.y * 0.5 + (popup.y - 360.) * scale,
        );
        paint(&list, popup, center, scale);
    }
}

// Curved, slightly inclined digits on a half-unit grid. The stock atlas can
// vary by language. These centerlines scale directly with the viewport.
type Path = &'static [(i8, i8)];
#[rustfmt::skip]
const DIGITS: [Path; 10] = [
    &[(0,12),(1,6),(3,2),(7,0),(11,0),(15,2),(17,6),(18,12),
      (18,20),(17,26),(15,30),(11,32),(7,32),(3,30),(1,26),(0,20)],
    &[(1,7),(10,0),(11,0),(11,32)],
    &[(0,8),(1,5),(4,2),(8,0),(12,0),(16,2),(18,6),(18,10),(16,14),
      (13,18),(1,30),(1,32),(20,32)],
    &[(0,6),(3,2),(7,0),(12,0),(16,2),(18,6),(18,9),(16,13),(12,15),(7,15)],
    &[(14,0),(0,21),(0,22),(21,22)],
    &[(19,0),(3,0),(2,14),(7,12),(12,12),(16,14),(18,18),(18,25),
      (16,29),(12,32),(6,32),(2,30),(0,27)],
    &[(17,4),(14,1),(11,0),(8,0),(4,2),(1,7),(0,14),(0,22),(1,27),(4,31),(8,32),
      (11,32),(15,30),(18,26),(18,20),(16,16),(12,14),(7,14),(3,16),(0,20)],
    &[(-1,0),(18,0),(18,2),(5,33)],
    &[(6,15),(2,12),(1,9),(1,6),(3,2),(7,0),(11,0),(15,2),(17,6),(17,9),(16,12),
      (12,15),(16,17),(18,21),(18,25),(16,29),(12,32),(6,32),(2,29),(0,25),(0,21),(2,17)],
    &[(1,28),(4,31),(7,32),(10,32),(14,30),(17,25),(18,18),(18,10),(17,5),(14,1),(10,0),
      (7,0),(3,2),(0,6),(0,12),(2,16),(6,18),(11,18),(15,16),(18,12)],
];

fn paint(list: &DrawList, popup: Popup, center: ImVec2, scale: f32) {
    let (unit, fade) = popup.animation();
    let unit = unit * scale;
    let color =
        |[r, g, b]: [u8; 3], alpha: f32| u32::from_le_bytes([r, g, b, (alpha * fade) as u8]);
    let ink = match popup.style {
        Style::Normal => [255, 248, 225],
        Style::Critical => [255, 196, 60],
        Style::Negative => [195, 165, 255],
        Style::Ally => [139, 219, 237],
    };
    let digits = popup.amount.ilog10() + 1;
    let right = (digits - 1) as f32 * 7.;
    let mut points = [ImVec2::default(); 22];
    for (width, tint) in [(4.6, color([18, 20, 29], 225.)), (2.4, color(ink, 255.))] {
        let mut number = popup.amount;
        for i in 0..digits {
            let digit = (number % 10) as usize;
            number /= 10;
            let left = right - i as f32 * 14. - 4.5;
            let mut stroke = |path: Path, flags| {
                for (dst, &(x, y)) in points.iter_mut().zip(path) {
                    let y = y as f32 * 0.5 - 8.;
                    *dst = ImVec2::new(
                        center.x + unit * (left + x as f32 * 0.5 - 0.06 * y),
                        center.y + unit * y,
                    );
                }
                // ImGui uses butt caps. Extend the dark strokes at the tips
                // so light backgrounds cannot cut through the outline.
                let line = &mut points[..path.len()];
                if width > 4. && flags == ImDrawFlags::None {
                    for (tip, adjacent) in [(0, 1), (line.len() - 1, line.len() - 2)] {
                        let dx = line[tip].x - line[adjacent].x;
                        let dy = line[tip].y - line[adjacent].y;
                        let extension = 1.05 * unit / dx.abs().max(dy.abs());
                        line[tip].x += dx * extension;
                        line[tip].y += dy * extension;
                    }
                }
                list.add_polyline(line, tint, width * unit, flags);
            };
            stroke(
                DIGITS[digit],
                if matches!(digit, 0 | 8) {
                    ImDrawFlags::Closed
                } else {
                    ImDrawFlags::None
                },
            );
            match digit {
                1 => stroke(&[(2, 32), (20, 32)], ImDrawFlags::None),
                3 => stroke(
                    &[
                        (7, 15),
                        (12, 15),
                        (16, 17),
                        (18, 21),
                        (18, 25),
                        (16, 29),
                        (12, 32),
                        (6, 32),
                        (2, 30),
                        (0, 27),
                    ],
                    ImDrawFlags::None,
                ),
                4 => stroke(&[(15, 10), (15, 34)], ImDrawFlags::None),
                8 => stroke(&[(5, 15), (13, 15)], ImDrawFlags::None),
                _ => {}
            }
        }
    }
    if popup.glint() {
        // A small four-point glint also distinguishes criticals without color.
        let star = |x: f32, y: f32| {
            ImVec2::new(
                center.x + (right + 11. + x) * unit,
                center.y + (y - 6.) * unit,
            )
        };
        for (radius, tint) in [
            (4.5, color([54, 31, 27], 215.)),
            (3.5, color([255, 233, 126], 255.)),
        ] {
            let w = radius * 0.33;
            list.add_convex_poly_filled(
                &[
                    star(-w, 0.),
                    star(1., -radius),
                    star(w, 0.),
                    star(-1., radius),
                ],
                tint,
            );
            list.add_convex_poly_filled(
                &[
                    star(-radius, 0.),
                    star(0., -w),
                    star(radius, 0.),
                    star(0., w),
                ],
                tint,
            );
        }
    }
}
