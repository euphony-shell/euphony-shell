use std::error::Error;

use smithay_client_toolkit::{
    delegate_dispatch2, delegate_registry,
    foreign_toplevel_list::{ForeignToplevelList, ForeignToplevelListHandler},
    reexports::{
        client::{Connection, QueueHandle, globals::registry_queue_init},
        protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
};

struct Finder {
    registry: RegistryState,
    toplevels: ForeignToplevelList,
}

pub struct Seen {
    pub id: String,
    pub app: String,
    pub title: String,
}

pub fn find(connection: &Connection, app: &str) -> Result<Option<String>, Box<dyn Error>> {
    let mut windows = windows(connection)?.into_iter();
    Ok(windows.find(|window| window.app == app).map(|it| it.id))
}

pub fn windows(connection: &Connection) -> Result<Vec<Seen>, Box<dyn Error>> {
    let (globals, mut events) = registry_queue_init(connection)?;
    let queue = events.handle();
    let mut finder = Finder {
        registry: RegistryState::new(&globals),
        toplevels: ForeignToplevelList::new(&globals, &queue),
    };
    events.roundtrip(&mut finder)?;
    finder.toplevels.stop();
    let list = &finder.toplevels;
    let known = list.toplevels().iter().filter_map(|it| list.info(it));
    let seen = known.map(|info| Seen {
        id: info.identifier,
        app: info.app_id,
        title: info.title,
    });
    Ok(seen.collect())
}

impl ForeignToplevelListHandler for Finder {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelList {
        &mut self.toplevels
    }

    fn new_toplevel(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: ExtForeignToplevelHandleV1,
    ) {
    }

    fn update_toplevel(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: ExtForeignToplevelHandleV1,
    ) {
    }

    fn toplevel_closed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: ExtForeignToplevelHandleV1,
    ) {
    }
}

impl ProvidesRegistryState for Finder {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![];
}

delegate_registry!(Finder);
delegate_dispatch2!(Finder);
