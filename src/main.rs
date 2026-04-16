use std::collections::HashMap;

use wayland_backend::client::ObjectId;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, protocol::wl_registry};

use crate::river::{
    river_output_v1::{self, RiverOutputV1},
    river_seat_v1::{self, Modifiers, RiverSeatV1},
    river_window_manager_v1::{self, RiverWindowManagerV1},
    river_window_v1::{self, RiverWindowV1},
    river_xkb_binding_v1::{self, RiverXkbBindingV1},
    river_xkb_bindings_v1::{self, RiverXkbBindingsV1},
};

mod river {
    pub extern crate wayland_client;
    pub use wayland_client::protocol::*;

    mod interfaces {
        pub(super) mod rwm {
            pub use wayland_client::protocol::__interfaces::*;
            wayland_scanner::generate_interfaces!(
                "./river/protocol/river-window-management-v1.xml"
            );
        }

        pub(super) mod rxkb {
            pub use super::rwm::*;
            wayland_scanner::generate_interfaces!("./river/protocol/river-xkb-bindings-v1.xml");
        }
    }

    use self::interfaces::rwm::*;
    use self::interfaces::rxkb::*;
    wayland_scanner::generate_client_code!("./river/protocol/river-window-management-v1.xml");
    wayland_scanner::generate_client_code!("./river/protocol/river-xkb-bindings-v1.xml");
}

struct XkbBinding {
    pub proxy: RiverXkbBindingV1,
}

struct Seat {
    pub river_seat: RiverSeatV1,
    pub removed: bool,
    pub new: bool,

    pub bindings: HashMap<ObjectId, XkbBinding>,
    pub pending_action: bool,
}

impl Seat {
    fn new(river_seat: RiverSeatV1) -> Self {
        Seat {
            river_seat,
            removed: false,
            new: true,

            bindings: Default::default(),
            pending_action: false,
        }
    }

    fn maybe_destroy(&mut self) -> bool {
        if !self.removed {
            return false;
        }

        self.river_seat.destroy();
        return true;
    }
}

#[derive(Default)]
struct WindowManager {
    windows: Vec<RiverWindowV1>,
    outputs: Vec<RiverOutputV1>,
    seats: HashMap<ObjectId, Seat>,
}

impl WindowManager {
    fn manage_seats(
        &mut self,
        river_xkb: &RiverXkbBindingsV1,
        river_wm: &RiverWindowManagerV1,
        qh: &QueueHandle<AppData>,
    ) {
        const ESC: u32 = 0xff1b;
        let mod_key = Modifiers::Mod1;

        for seat in self.seats.values_mut() {
            if seat.new {
                seat.new = false;
                let proxy = river_xkb.get_xkb_binding(
                    &seat.river_seat,
                    ESC,
                    mod_key,
                    qh,
                    seat.river_seat.id(),
                );
                proxy.enable();
                let id = proxy.id();
                let binding = XkbBinding { proxy };
                seat.bindings.insert(id, binding);
            }

            if seat.pending_action {
                river_wm.exit_session();
            }
        }
    }

    fn remove_seats(&mut self) {
        self.seats.retain(|_, seat| seat.maybe_destroy());
    }
}

#[derive(Default)]
struct AppData {
    river_wm: Option<RiverWindowManagerV1>,
    river_xkb: Option<RiverXkbBindingsV1>,
    wm: WindowManager,
}

impl Dispatch<wl_registry::WlRegistry, ()> for AppData {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<AppData>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            const RIVER_WINDOW_MANAGER_V1_VERSION: u32 = 4;
            const RIVER_XKB_BINDINGS_V1_VERSION: u32 = 1;

            match interface.as_str() {
                "river_window_manager_v1" => {
                    if version < RIVER_WINDOW_MANAGER_V1_VERSION {
                        eprintln!(
                            "Server river_window_manager_v1 v{version}, but we need at least v{RIVER_WINDOW_MANAGER_V1_VERSION}"
                        );
                        std::process::exit(1);
                    }

                    let wm = registry.bind::<RiverWindowManagerV1, _, _>(
                        name,
                        RIVER_WINDOW_MANAGER_V1_VERSION,
                        qh,
                        (),
                    );
                    state.river_wm = Some(wm);
                }
                "river_xkb_bindings_v1" => {
                    if version < RIVER_XKB_BINDINGS_V1_VERSION {
                        eprintln!(
                            "Server river_xkb_bindings_v1 v{version}, but we need at least v{RIVER_XKB_BINDINGS_V1_VERSION}"
                        );
                        std::process::exit(1);
                    }

                    let xkb = registry.bind::<RiverXkbBindingsV1, _, _>(
                        name,
                        RIVER_XKB_BINDINGS_V1_VERSION,
                        qh,
                        (),
                    );
                    state.river_xkb = Some(xkb);
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<RiverWindowManagerV1, ()> for AppData {
    fn event(
        state: &mut Self,
        river_wm: &RiverWindowManagerV1,
        event: river_window_manager_v1::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<AppData>,
    ) {
        use river_window_manager_v1::Event;
        match event {
            Event::Unavailable => {
                eprintln!("Window management isn't available :(");
                std::process::exit(1);
            }
            Event::Finished => std::process::exit(0),
            Event::ManageStart => {
                // TODO: window management
                state.wm.remove_seats();
                state
                    .wm
                    .manage_seats(state.river_xkb.as_ref().unwrap(), river_wm, qh);

                river_wm.manage_finish();
            }
            Event::RenderStart => {
                // TODO: rendering management

                river_wm.render_finish();
            }
            Event::Window { id } => {
                state.wm.windows.push(id);
            }
            Event::Output { id } => {
                state.wm.outputs.push(id);
            }
            Event::Seat { id } => {
                state.wm.seats.insert(id.id(), Seat::new(id));
            }
            Event::SessionLocked => {}
            Event::SessionUnlocked => {}
        }
    }

    wayland_client::event_created_child!(AppData, RiverWindowManagerV1, [
        river::river_window_manager_v1::EVT_WINDOW_OPCODE => (RiverWindowV1, ()),
        river::river_window_manager_v1::EVT_OUTPUT_OPCODE => (RiverOutputV1, ()),
        river::river_window_manager_v1::EVT_SEAT_OPCODE => (RiverSeatV1, ()),
    ]);
}

wayland_client::delegate_noop!(AppData: ignore RiverXkbBindingsV1);

impl Dispatch<RiverWindowV1, ()> for AppData {
    fn event(
        _state: &mut Self,
        _: &RiverWindowV1,
        event: river_window_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<AppData>,
    ) {
        use river_window_v1::Event;
        match event {
            Event::Closed => {
                // TODO: close window
            }
            Event::DimensionsHint {
                min_width: _,
                min_height: _,
                max_width: _,
                max_height: _,
            } => {
                // TODO: handle dimensions hint
            }
            Event::Dimensions {
                width: _,
                height: _,
            } => {
                // TODO: handle dimensions event
                // honestly, no idea what I'm supposed to do with this??
                // the documentation seems to indicate *I* should be the one sending this to
                // River..
            }
            Event::AppId { app_id: _ } => {
                // TODO: handle setting app id
            }
            Event::Title { title: _ } => {
                // TODO: handle setting window title
            }
            Event::Parent { parent: _ } => {
                // TODO: handle setting window parent
            }
            Event::DecorationHint { hint: _ } => {
                // TODO: handle decoration hint
            }
            Event::PointerMoveRequested { seat: _ } => {
                // TODO: handle ... you get the point
            }
            Event::PointerResizeRequested { seat: _, edges: _ } => {
                // TODO: ...
            }
            Event::ShowWindowMenuRequested { x: _, y: _ } => {
                // TODO: ...
            }
            Event::MaximizeRequested => {
                // TODO: ...
            }
            Event::UnmaximizeRequested => {
                // TODO: ...
            }
            Event::FullscreenRequested { output: _ } => {
                // TODO: ...
            }
            Event::ExitFullscreenRequested => {
                // TODO: ...
            }
            Event::MinimizeRequested => {
                // TODO: ...
            }
            Event::UnreliablePid { unreliable_pid: _ } => {}
            Event::PresentationHint { hint: _ } => {
                // TODO: ...
            }
            Event::Identifier { identifier: _ } => {}
        }
    }
}

impl Dispatch<RiverOutputV1, ()> for AppData {
    fn event(
        _state: &mut Self,
        _: &RiverOutputV1,
        event: river_output_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<AppData>,
    ) {
        use river_output_v1::Event;
        match event {
            Event::Removed => {
                todo!();
            }
            Event::WlOutput { name: _ } => {
                todo!();
            }
            Event::Position { x: _, y: _ } => {
                todo!();
            }
            Event::Dimensions {
                width: _,
                height: _,
            } => {
                todo!();
            }
        }
    }
}

impl Dispatch<RiverSeatV1, ()> for AppData {
    fn event(
        state: &mut Self,
        proxy: &RiverSeatV1,
        event: river_seat_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<AppData>,
    ) {
        let seat = state.wm.seats.get_mut(&proxy.id()).expect("Seat not found");

        use river_seat_v1::Event;
        match event {
            Event::Removed => {
                seat.removed = true;
            }
            Event::WlSeat { name: _ } => {
                todo!();
            }
            Event::PointerEnter { window: _ } => {
                todo!();
            }
            Event::PointerLeave => {
                todo!();
            }
            Event::WindowInteraction { window: _ } => {
                todo!();
            }
            Event::ShellSurfaceInteraction { shell_surface: _ } => {
                todo!();
            }
            Event::OpDelta { dx: _, dy: _ } => {
                todo!();
            }
            Event::OpRelease => {
                todo!();
            }
            Event::PointerPosition { x: _, y: _ } => {
                todo!();
            }
        }
    }
}

impl Dispatch<RiverXkbBindingV1, ObjectId> for AppData {
    fn event(
        state: &mut Self,
        proxy: &RiverXkbBindingV1,
        event: river_xkb_binding_v1::Event,
        data: &ObjectId,
        _: &Connection,
        _: &QueueHandle<AppData>,
    ) {
        let seat = state.wm.seats.get_mut(&data).expect("Seat not found");
        let binding = seat
            .bindings
            .get(&proxy.id())
            .expect("Xkb binding not found");

        use river_xkb_binding_v1::Event;
        match event {
            Event::Pressed => {
                seat.pending_action = true;
            }
            Event::Released => {}
            Event::StopRepeat => {}
        }
    }
}

fn main() {
    let conn = Connection::connect_to_env().expect("Failed to connect to Wayland server");

    let display = conn.display();

    // unsafe std::env::remove_var("WAYLAND_DEBUG"); // ?

    let mut event_queue = conn.new_event_queue();
    let qh = event_queue.handle();

    let _registry = display.get_registry(&qh, ());

    let mut app_data = AppData::default();

    event_queue
        .roundtrip(&mut app_data)
        .expect("Roundtrip failed");
    if app_data.river_wm.is_none() {
        eprintln!("river_window_manager_v1 global not found! Is river running?");
        std::process::exit(1);
    }
    if app_data.river_xkb.is_none() {
        eprintln!("river_xkb_bindings_v1 global not found! Is river running with xkb support?");
        std::process::exit(1);
    }

    loop {
        event_queue.blocking_dispatch(&mut app_data).unwrap();
    }
}
