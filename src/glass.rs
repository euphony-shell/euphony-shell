use smithay_client_toolkit::{
    background_effect::BackgroundEffectState,
    compositor::{CompositorState, Region},
    reexports::{
        client::{Dispatch, QueueHandle, globals::GlobalList, protocol::wl_surface::WlSurface},
        protocols::ext::background_effect::v1::client::{
            ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1,
            ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
        },
    },
};

use smithay_client_toolkit::globals::GlobalData;

use crate::material::{self, Place};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    Whole,
    Faded,
    Drawn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pane {
    pub area: [i32; 4],
    pub radius: i32,
    pub ear: (i32, i32),
    pub cut: Cut,
}

pub struct Panes {
    effect: Option<ExtBackgroundEffectSurfaceV1>,
    shown: Vec<Pane>,
}

pub fn look_for<D>(
    globals: &GlobalList,
    queue: &QueueHandle<D>,
    place: Place,
) -> BackgroundEffectState
where
    D: Dispatch<ExtBackgroundEffectManagerV1, GlobalData> + 'static,
{
    let state = BackgroundEffectState::new(globals, queue);
    let known = state.ext_background_effect_manager_v1().is_ok();
    material::welcome(known.then_some(place));
    state
}

pub fn pane([x, y, width, height]: [f32; 4], radius: f32) -> Pane {
    let (left, top) = (x.round() as i32, y.round() as i32);
    let (right, bottom) = ((x + width).round() as i32, (y + height).round() as i32);
    let size = [(right - left).max(0), (bottom - top).max(0)];
    let most = size[0].min(size[1]) / 2;
    let radius = (radius.round() as i32).clamp(0, most);
    Pane {
        area: [left, top, size[0], size[1]],
        radius,
        ear: (0, 0),
        cut: Cut::Whole,
    }
}

impl Pane {
    pub fn eared(self, ear: f32, top: f32) -> Self {
        Self {
            ear: (ear.round().max(0.0) as i32, top.round() as i32),
            ..self
        }
    }
}

impl Panes {
    pub fn new<D>(
        state: &BackgroundEffectState,
        surface: &WlSurface,
        queue: &QueueHandle<D>,
    ) -> Self
    where
        D: Dispatch<ExtBackgroundEffectSurfaceV1, GlobalData> + 'static,
    {
        Self {
            effect: state.get_background_effect(surface, queue).ok(),
            shown: Vec::new(),
        }
    }

    pub fn show(&mut self, compositor: &CompositorState, panes: Vec<Pane>) {
        let Some(effect) = self.effect.as_ref().filter(|_| panes != self.shown) else {
            return;
        };
        if panes.is_empty() {
            effect.set_blur_region(None);
        } else {
            let Ok(region) = Region::new(compositor) else {
                return;
            };
            for pane in &panes {
                let Pane {
                    area,
                    radius,
                    ear: (ear, joint),
                    cut,
                } = pane;
                let ([x, y, width, height], across) = (*area, radius * 2);
                region.add(x, y, width, height);
                if *cut != Cut::Drawn {
                    region.add(x + radius, y + radius, width - across, height - across);
                }
                if *ear > 0 {
                    region.add(x - ear, *joint, width + ear * 2, *ear);
                }
                if *cut != Cut::Whole {
                    region.subtract(x, y, width, height);
                }
            }
            effect.set_blur_region(Some(region.wl_region()));
        }
        self.shown = panes;
    }
}

impl Drop for Panes {
    fn drop(&mut self) {
        if let Some(effect) = &self.effect {
            effect.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_never_bends_more_than_it_can() {
        let shape = |frame, radius| {
            let pane = pane(frame, radius);
            (pane.area, pane.radius)
        };
        assert_eq!(shape([0.4, 0.0, 148.2, 32.0], 14.0), ([0, 0, 149, 32], 14));
        assert_eq!(shape([10.0, 3.0, 26.0, 26.0], 90.0), ([10, 3, 26, 26], 13));
        assert_eq!(shape([0.0, 0.0, -4.0, 9.0], 5.0), ([0, 0, 0, 9], 0));
    }
}
