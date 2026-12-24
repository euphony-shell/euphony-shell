use smithay::{
    backend::{input::InputTime, renderer::utils::with_renderer_surface_state},
    input::pointer::{PointerHandle, RelativeMotionEvent},
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    utils::{Logical, Point, Rectangle, Size},
    wayland::{
        compositor::{RegionAttributes, get_parent},
        pointer_constraints::{
            ConstraintRemove, PointerConstraint, PointerConstraintsHandler, with_pointer_constraint,
        },
    },
};

use crate::state::Euphony;

enum Hold {
    Still,
    Inside(Option<RegionAttributes>),
}

fn root(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

fn covers(region: Option<&RegionAttributes>, spot: Point<f64, Logical>) -> bool {
    region.is_none_or(|region| region.contains(spot.to_i32_floor::<i32>()))
}

fn keep_inside(
    area: Rectangle<f64, Logical>,
    region: Option<&RegionAttributes>,
    from: Point<f64, Logical>,
    target: Point<f64, Logical>,
) -> Point<f64, Logical> {
    let far = area.loc + Point::from((area.size.w - 1.0, area.size.h - 1.0));
    let x = target.x.min(far.x).max(area.loc.x);
    let y = target.y.min(far.y).max(area.loc.y);
    [(x, y), (x, from.y), (from.x, y)]
        .into_iter()
        .map(Point::from)
        .find(|spot| covers(region, *spot - area.loc))
        .unwrap_or(from)
}

impl Euphony {
    pub fn nudge_pointer(
        &mut self,
        delta: Point<f64, Logical>,
        delta_unaccel: Point<f64, Logical>,
        time: InputTime,
    ) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let at = pointer.current_location();
        let under = self.surface_under(at);
        let hold = under.as_ref().and_then(|(surface, corner)| {
            let hold = with_pointer_constraint(surface, &pointer, |constraint| match &*constraint
                .filter(|constraint| constraint.is_active())?
            {
                PointerConstraint::Locked(_) => Some(Hold::Still),
                PointerConstraint::Confined(inside) => Some(Hold::Inside(inside.region().cloned())),
            })?;
            let size = with_renderer_surface_state(surface, |state| state.surface_size());
            let size: Size<i32, Logical> = size.flatten()?;
            Some((hold, Rectangle::new(*corner, size.to_f64())))
        });
        let motion = RelativeMotionEvent {
            delta,
            delta_unaccel,
            time,
        };
        pointer.relative_motion(self, under, &motion);
        let target = match hold {
            None => at + delta,
            Some((Hold::Still, _)) => {
                pointer.frame(self);
                return;
            }
            Some((Hold::Inside(region), area)) => {
                keep_inside(area, region.as_ref(), at, at + delta)
            }
        };
        self.move_pointer(target, time);
    }

    pub fn settle_hold(&mut self) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let Some(surface) = pointer.current_focus().filter(Resource::is_alive) else {
            return;
        };
        let wanted = with_pointer_constraint(&surface, &pointer, |constraint| constraint.is_some());
        if !wanted {
            return;
        }
        let at = pointer.current_location();
        let corner = self
            .surface_under(at)
            .filter(|(under, _)| *under == surface)
            .map(|(_, corner)| corner);
        let typing = self
            .seat
            .get_keyboard()
            .and_then(|keyboard| keyboard.current_focus())
            .is_some_and(|focus| root(focus.surface()) == root(&surface));
        let free = self.lock.is_on() || self.cycling() || !typing;
        with_pointer_constraint(&surface, &pointer, |constraint| {
            let Some(constraint) = constraint else {
                return;
            };
            let holds =
                !free && corner.is_some_and(|corner| covers(constraint.region(), at - corner));
            match (holds, constraint.is_active()) {
                (true, false) => constraint.activate(),
                (false, true) => constraint.deactivate(),
                _ => {}
            }
        });
    }
}

impl PointerConstraintsHandler for Euphony {
    fn remove_constraint(
        &mut self,
        surface: &WlSurface,
        pointer: &PointerHandle<Self>,
        reason: ConstraintRemove,
    ) {
        let ConstraintRemove::Destroyed(constraint) = reason else {
            return;
        };
        let PointerConstraint::Locked(locked) = &constraint else {
            return;
        };
        let Some(spot) = locked
            .cursor_position_hint()
            .filter(|_| constraint.is_active() && surface.is_alive())
        else {
            return;
        };
        let under = self.surface_under(pointer.current_location());
        if let Some((_, corner)) = under.filter(|(under, _)| under == surface) {
            self.move_pointer(corner + spot, InputTime::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fast_move_still_reaches_the_edge() {
        let area = Rectangle::new((100.0, 50.0).into(), (640.0, 480.0).into());
        let kept = |target: (f64, f64)| {
            keep_inside(area, None, (300.0, 200.0).into(), Point::from(target))
        };
        assert_eq!(kept((9000.0, 220.0)), (739.0, 220.0).into());
        assert_eq!(kept((-9000.0, -9000.0)), (100.0, 50.0).into());
        assert_eq!(kept((310.0, 210.0)), (310.0, 210.0).into());
    }
}
