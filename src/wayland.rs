macro_rules! wayland_handlers {
    ($app:ty, [$($state:ty),*]) => {
        impl smithay_client_toolkit::compositor::CompositorHandler for $app {
            fn frame(
                &mut self,
                _: &smithay_client_toolkit::reexports::client::Connection,
                _: &smithay_client_toolkit::reexports::client::QueueHandle<Self>,
                surface: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface,
                time: u32,
            ) {
                self.on_frame(surface, time);
            }

            fn scale_factor_changed(
                &mut self,
                _: &smithay_client_toolkit::reexports::client::Connection,
                _: &smithay_client_toolkit::reexports::client::QueueHandle<Self>,
                _: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface,
                _: i32,
            ) {
            }

            fn transform_changed(
                &mut self,
                _: &smithay_client_toolkit::reexports::client::Connection,
                _: &smithay_client_toolkit::reexports::client::QueueHandle<Self>,
                _: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface,
                _: smithay_client_toolkit::reexports::client::protocol::wl_output::Transform,
            ) {
            }

            fn surface_enter(
                &mut self,
                _: &smithay_client_toolkit::reexports::client::Connection,
                _: &smithay_client_toolkit::reexports::client::QueueHandle<Self>,
                _: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface,
                _: &smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput,
            ) {
            }

            fn surface_leave(
                &mut self,
                _: &smithay_client_toolkit::reexports::client::Connection,
                _: &smithay_client_toolkit::reexports::client::QueueHandle<Self>,
                _: &smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface,
                _: &smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput,
            ) {
            }
        }

        impl smithay_client_toolkit::output::OutputHandler for $app {
            fn output_state(&mut self) -> &mut smithay_client_toolkit::output::OutputState {
                &mut self.outputs
            }

            fn new_output(
                &mut self,
                _: &smithay_client_toolkit::reexports::client::Connection,
                _: &smithay_client_toolkit::reexports::client::QueueHandle<Self>,
                _: smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput,
            ) {
                self.outputs_changed();
            }

            fn update_output(
                &mut self,
                _: &smithay_client_toolkit::reexports::client::Connection,
                _: &smithay_client_toolkit::reexports::client::QueueHandle<Self>,
                _: smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput,
            ) {
                self.outputs_changed();
            }

            fn output_destroyed(
                &mut self,
                _: &smithay_client_toolkit::reexports::client::Connection,
                _: &smithay_client_toolkit::reexports::client::QueueHandle<Self>,
                _: smithay_client_toolkit::reexports::client::protocol::wl_output::WlOutput,
            ) {
                self.outputs_changed();
            }
        }

        impl smithay_client_toolkit::shm::ShmHandler for $app {
            fn shm_state(&mut self) -> &mut smithay_client_toolkit::shm::Shm {
                &mut self.shm
            }
        }

        impl smithay_client_toolkit::registry::ProvidesRegistryState for $app {
            fn registry(&mut self) -> &mut smithay_client_toolkit::registry::RegistryState {
                &mut self.registry
            }

            smithay_client_toolkit::registry_handlers![$($state),*];
        }

        smithay_client_toolkit::delegate_registry!($app);
        smithay_client_toolkit::delegate_dispatch2!($app);
    };
}

pub(crate) use wayland_handlers;
