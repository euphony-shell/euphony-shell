use std::cmp::Reverse;

use crate::settings::Layout;

const SHARED_EDGE: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    pub fn new((x, y): (i32, i32), (width, height): (i32, i32)) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    pub fn distance(&self, wish: &Self) -> i64 {
        let across = i64::from(self.x - wish.x) * i64::from(wish.height);
        let down = i64::from(self.y - wish.y) * i64::from(wish.width);
        across * across + down * down
    }

    fn beside(self, other: Self, pull: i32) -> [Self; 4] {
        let x = along(self.x, self.width, (other.x, other.width), pull);
        let y = along(self.y, self.height, (other.y, other.height), pull);
        [
            (other.x - self.width, y),
            (other.right(), y),
            (x, other.y - self.height),
            (x, other.bottom()),
        ]
        .map(|place| Self::new(place, (self.width, self.height)))
    }
}

pub fn is_built_in(name: &str) -> bool {
    ["eDP", "LVDS", "DSI"]
        .iter()
        .any(|kind| name.starts_with(kind))
}

pub fn main_screen<T: AsRef<str>>(wanted: Option<&str>, names: &[T]) -> Option<usize> {
    let mut each = names.iter().map(AsRef::as_ref);
    let chosen = wanted.and_then(|wanted| each.position(|name| name == wanted));
    let laptop = || names.iter().position(|name| is_built_in(name.as_ref()));
    chosen.or_else(laptop).or((!names.is_empty()).then_some(0))
}

pub fn with_horizon<T: AsRef<str>>(
    without: &[String],
    main: Option<&str>,
    names: &[T],
) -> Vec<bool> {
    let mut chosen: Vec<bool> = names
        .iter()
        .map(|name| !without.iter().any(|other| other == name.as_ref()))
        .collect();
    if !chosen.contains(&true)
        && let Some(main) = main_screen(main, names)
    {
        chosen[main] = true;
    }
    chosen
}

fn along(at: i32, length: i32, (start, other): (i32, i32), pull: i32) -> i32 {
    let far = start + other - length;
    let line = [start, far, start + (other - length) / 2]
        .into_iter()
        .min_by_key(|line| (at - line).abs())
        .filter(|line| (at - line).abs() <= pull);
    let shared = length.min(other) / SHARED_EDGE;
    line.unwrap_or_else(|| at.clamp(start - length + shared, start + other - shared))
}

pub fn settle(wishes: &[Area], pull: i32) -> Vec<Area> {
    let mut settled = vec![None; wishes.len()];
    if let (Some(place), Some(first)) = (settled.first_mut(), wishes.first()) {
        *place = Some(*first);
    }
    for _ in 1..wishes.len() {
        let placed: Vec<Area> = settled.iter().flatten().copied().collect();
        let nearest = wishes
            .iter()
            .enumerate()
            .filter(|(index, _)| settled[*index].is_none())
            .flat_map(|(index, wish)| {
                let sides = placed.iter().flat_map(|other| wish.beside(*other, pull));
                sides.map(move |area| (index, area, area.distance(wish)))
            })
            .filter(|(_, area, _)| !placed.iter().any(|other| area.overlaps(other)))
            .min_by_key(|(_, _, distance)| *distance);
        if let Some((index, area, _)) = nearest {
            settled[index] = Some(area);
        }
    }
    settled.into_iter().flatten().collect()
}

pub fn from_the_corner(areas: &[Area]) -> Vec<Area> {
    let left = areas.iter().map(|area| area.x).min().unwrap_or(0);
    let top = areas.iter().map(|area| area.y).min().unwrap_or(0);
    let moved = |area: &Area| Area {
        x: area.x - left,
        y: area.y - top,
        ..*area
    };
    areas.iter().map(moved).collect()
}

pub fn arrange(saved: &[Layout], screens: &[(String, (i32, i32))]) -> Vec<Area> {
    let place_in = |layout: &Layout, name: &str| {
        let known = layout.iter().find(|(other, _)| other == name);
        known.map(|(_, place)| *place)
    };
    let nearest = saved.iter().max_by_key(|layout| {
        let known = screens.iter().filter(|(name, _)| {
            let place = place_in(layout, name);
            place.is_some()
        });
        (known.count(), Reverse(layout.len()))
    });
    let mut areas: Vec<Option<Area>> = screens
        .iter()
        .map(|(name, size)| Some(Area::new(place_in(nearest?, name)?, *size)))
        .collect();
    let known: Vec<Area> = areas.iter().flatten().copied().collect();
    if settle(&known, 0) != known {
        eprintln!("the saved screens leave a gap or overlap, so the usual order is used");
        areas.fill(None);
    }
    for (index, (_, size)) in screens.iter().enumerate() {
        if areas[index].is_none() {
            let last = areas.iter().flatten().max_by_key(|area| area.right());
            let place = last.map_or((0, 0), |area| (area.right(), area.y));
            areas[index] = Some(Area::new(place, *size));
        }
    }
    let areas: Vec<Area> = areas.into_iter().flatten().collect();
    from_the_corner(&areas)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizon_always_has_a_screen() {
        let without = ["eDP-1".to_owned()];
        let both = ["HDMI-A-1", "eDP-1"];
        assert_eq!(with_horizon(&[], None, &both), [true, true]);
        assert_eq!(with_horizon(&without, None, &both), [true, false]);
        assert_eq!(with_horizon(&without, None, &["eDP-1"]), [true]);
        let neither = both.map(String::from);
        assert_eq!(with_horizon(&neither, None, &both), [false, true]);
        let main = Some("HDMI-A-1");
        assert_eq!(with_horizon(&neither, main, &both), [true, false]);
        assert!(with_horizon::<&str>(&without, None, &[]).is_empty());
    }

    #[test]
    fn the_laptop_stands_in_for_a_missing_main_screen() {
        let both = ["HDMI-A-1", "eDP-1"];
        assert_eq!(main_screen(Some("HDMI-A-1"), &both), Some(0));
        assert_eq!(main_screen(Some("eDP-1"), &both), Some(1));
        assert_eq!(main_screen(None, &both), Some(1));
        assert_eq!(main_screen(Some("HDMI-A-1"), &["DP-2", "eDP-1"]), Some(1));
        assert_eq!(main_screen(Some("HDMI-A-1"), &["DP-2", "DP-3"]), Some(0));
        assert_eq!(main_screen::<&str>(Some("eDP-1"), &[]), None);
    }

    const FULL: (i32, i32) = (1920, 1080);

    fn names(names: &[&str]) -> Vec<(String, (i32, i32))> {
        names.iter().map(|name| (name.to_string(), FULL)).collect()
    }

    fn layout(places: &[(&str, (i32, i32))]) -> Layout {
        places
            .iter()
            .map(|(name, place)| (name.to_string(), *place))
            .collect()
    }

    fn corners(areas: &[Area]) -> Vec<(i32, i32)> {
        areas.iter().map(|area| (area.x, area.y)).collect()
    }

    #[test]
    fn a_screen_lands_on_the_nearest_side() {
        let still = Area::new((0, 0), FULL);
        for (wish, place) in [
            ((1700, 40), (1920, 0)),
            ((-1500, -30), (-1920, 0)),
            ((90, -800), (0, -1080)),
            ((-60, 900), (0, 1080)),
            ((900, -1000), (900, -1080)),
            ((2500, 700), (1920, 700)),
        ] {
            let settled = settle(&[still, Area::new(wish, FULL)], 100);
            assert_eq!(corners(&settled), [(0, 0), place]);
        }
    }

    #[test]
    fn screens_always_touch_and_never_overlap() {
        let mut seed = 7_u32;
        let mut number = |most: i32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 8) as i32 % most
        };
        for _ in 0..400 {
            let wishes: Vec<Area> = (0..4)
                .map(|_| {
                    let place = (number(8000) - 4000, number(6000) - 3000);
                    Area::new(place, (800 + number(3000), 600 + number(1500)))
                })
                .collect();
            let settled = settle(&wishes, 60);
            assert_eq!(settled.len(), wishes.len());
            for (index, area) in settled.iter().enumerate() {
                let others = settled.iter().enumerate();
                assert!(
                    others
                        .filter(|(other, _)| *other != index)
                        .all(|(_, other)| !area.overlaps(other))
                );
            }
            assert_eq!(settle(&settled, 0), settled);
        }
    }

    #[test]
    fn a_gap_left_by_a_dragged_screen_is_closed() {
        let wishes = [(0, 0), (3840, 0), (100, -1300)].map(|place| Area::new(place, FULL));
        assert_eq!(
            corners(&settle(&wishes, 120)),
            [(0, 0), (1920, 0), (0, -1080)]
        );
    }

    #[test]
    fn a_saved_layout_is_used_for_its_screens() {
        let saved = [
            layout(&[("A", (0, 1080)), ("B", (0, 0))]),
            layout(&[("A", (0, 0)), ("B", (1920, 0)), ("C", (3840, 0))]),
        ];
        let places = |screens: &[&str]| corners(&arrange(&saved, &names(screens)));
        assert_eq!(places(&["A", "B"]), [(0, 1080), (0, 0)]);
        assert_eq!(places(&["A", "B", "C"]), [(0, 0), (1920, 0), (3840, 0)]);
        assert_eq!(places(&["B"]), [(0, 0)]);
        assert_eq!(places(&["A", "D"]), [(0, 0), (1920, 0)]);
        assert_eq!(places(&["A", "C"]), [(0, 0), (1920, 0)]);
        assert_eq!(places(&["E", "D"]), [(0, 0), (1920, 0)]);
        assert!(places(&[]).is_empty());
    }

    #[test]
    fn unknown_screens_go_to_the_right() {
        let saved = [layout(&[("A", (1920, 0)), ("B", (0, 0))])];
        let places = corners(&arrange(&saved, &names(&["A", "B", "C"])));
        assert_eq!(places, [(1920, 0), (0, 0), (3840, 0)]);
    }

    #[test]
    fn gaps_and_overlaps_fall_back_to_the_usual_order() {
        for second in [(1900, 0), (2000, 0), (0, 0), (1920, 1080), (9000, -9000)] {
            let saved = [layout(&[("A", (0, 0)), ("B", second)])];
            let places = corners(&arrange(&saved, &names(&["B", "A"])));
            assert_eq!(places, [(0, 0), (1920, 0)]);
        }
    }
}
