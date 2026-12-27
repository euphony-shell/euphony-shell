use std::time::Instant;

use smithay::{
    desktop::{LayerSurface, WindowSurfaceType, layer_map_for_output},
    output::Output,
    reexports::wayland_server::protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    utils::{Logical, Point},
    wayland::{
        compositor::with_states,
        shell::wlr_layer::{
            KeyboardInteractivity, Layer, LayerSurface as PanelSurface, LayerSurfaceData,
            WlrLayerShellHandler, WlrLayerShellState,
        },
    },
};

use crate::{
    config::{CAMERA, FILM_CAMERA, LAUNCHER, LAUNCHER_PATIENCE},
    state::Euphony,
};

pub const ABOVE: [Layer; 2] = [Layer::Overlay, Layer::Top];
pub const BELOW: [Layer; 2] = [Layer::Bottom, Layer::Background];

impl WlrLayerShellHandler for Euphony {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(
        &mut self,
        surface: PanelSurface,
        output: Option<WlOutput>,
        _layer: Layer,
        namespace: String,
    ) {
        self.launching = None;
        let output = output
            .and_then(|output| Output::from_resource(&output))
            .or_else(|| self.active_output());
        let Some(output) = output else {
            surface.send_close();
            return;
        };
        let panel = LayerSurface::new(surface, namespace);
        if let Err(error) = layer_map_for_output(&output).map_layer(&panel) {
            eprintln!("cannot show a panel: {error}");
        }
    }

    fn layer_destroyed(&mut self, surface: PanelSurface) {
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for output in &outputs {
            let mut map = layer_map_for_output(output);
            let panel = map
                .layers()
                .find(|panel| panel.layer_surface() == &surface)
                .cloned();
            if let Some(panel) = panel {
                map.unmap_layer(&panel);
                map.arrange();
                drop(map);
                self.rearrange(output);
            }
        }
        self.refresh_keyboard();
        self.refresh_pointer();
        self.redraw_all();
    }
}

impl Euphony {
    pub fn commit_panel(&mut self, root: &WlSurface) -> bool {
        let output = self
            .space
            .outputs()
            .find(|output| {
                layer_map_for_output(output)
                    .layer_for_surface(root, WindowSurfaceType::TOPLEVEL)
                    .is_some()
            })
            .cloned();
        let Some(output) = output else {
            return false;
        };
        let room = {
            let mut map = layer_map_for_output(&output);
            let room = map.non_exclusive_zone();
            map.arrange();
            let greeted = with_states(root, |states| {
                states
                    .data_map
                    .get::<LayerSurfaceData>()
                    .is_some_and(|data| data.lock().unwrap().initial_configure_sent)
            });
            if !greeted
                && let Some(panel) = map.layer_for_surface(root, WindowSurfaceType::TOPLEVEL)
            {
                panel.layer_surface().send_configure();
            }
            room
        };
        if layer_map_for_output(&output).non_exclusive_zone() != room {
            self.rearrange(&output);
        }
        self.refresh_keyboard();
        let under = self.surface_under(self.pointer_location());
        let entered = self.seat.get_pointer().is_some_and(|pointer| {
            !pointer.is_grabbed() && pointer.current_focus() != under.map(|(surface, _)| surface)
        });
        if entered {
            self.refresh_pointer();
        }
        self.redraw(&[output]);
        true
    }

    pub fn arrange_panels(&self) {
        for output in self.space.outputs() {
            layer_map_for_output(output).arrange();
        }
    }

    pub fn close_panels(&self, output: &Output) {
        for panel in layer_map_for_output(output).layers() {
            panel.layer_surface().send_close();
        }
    }

    pub fn commanding_panel(&self) -> Option<WlSurface> {
        self.space.outputs().find_map(|output| {
            let map = layer_map_for_output(output);
            ABOVE
                .into_iter()
                .flat_map(|layer| map.layers_on(layer).rev())
                .find(|panel| {
                    panel.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
                })
                .map(|panel| panel.wl_surface().clone())
        })
    }

    pub fn panel_under(
        &self,
        at: Point<f64, Logical>,
        layers: [Layer; 2],
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.output_under(at).next()?;
        let start = self.space.output_geometry(output)?.loc.to_f64();
        let map = layer_map_for_output(output);
        layers
            .into_iter()
            .flat_map(|layer| map.layers_on(layer).rev())
            .find_map(|panel| {
                let corner = map.layer_geometry(panel)?.loc.to_f64() + start;
                let (surface, offset) = panel.surface_under(at - corner, WindowSurfaceType::ALL)?;
                Some((surface, corner + offset.to_f64()))
            })
    }

    pub fn open_launcher(&mut self) {
        self.retry_components();
        self.open_panel(LAUNCHER);
    }

    pub fn open_camera(&mut self) {
        self.open_on_screen(CAMERA);
    }

    pub fn toggle_film(&mut self) {
        if self.film.is_some() {
            self.cut_film();
        } else {
            self.open_on_screen(FILM_CAMERA);
        }
    }

    fn open_on_screen(&mut self, program: &str) {
        if let Some(output) = self.active_output() {
            self.open_panel(&format!("{program} {}", output.name()));
        }
    }

    fn open_panel(&mut self, program: &str) {
        let waiting = self
            .launching
            .is_some_and(|since| since.elapsed() < LAUNCHER_PATIENCE);
        if !waiting && self.commanding_panel().is_none() {
            self.launching = Some(Instant::now());
            self.launch(program);
        }
    }
}
