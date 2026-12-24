use std::{
    collections::HashMap,
    error::Error,
    path::Path,
    time::{Duration, Instant},
};

use smithay::{
    backend::{
        allocator::{
            Fourcc,
            dmabuf::Dmabuf,
            format::FormatSet,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
        },
        drm::{
            DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType,
            compositor::{FrameFlags, PrimaryPlaneElement},
            exporter::gbm::GbmFramebufferExporter,
            output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements},
        },
        egl::{EGLDevice, EGLDisplay},
        input::InputEvent,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::ImportDma,
        session::{Event as SessionEvent, Session, libseat::LibSeatSession},
        udev::{UdevBackend, UdevEvent, primary_gpu},
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::{
            EventLoop, LoopHandle,
            timer::{TimeoutAction, Timer},
        },
        drm::control::{Device as _, ModeTypeFlags, connector, crtc},
        input::{ClickMethod, Device, DeviceConfigError, Libinput},
        rustix::fs::OFlags,
        wayland_server::backend::GlobalId,
    },
    utils::{DeviceFd, Point},
    wayland::dmabuf::{DmabufFeedbackBuilder, DmabufState},
};

use crate::{
    config::{POINTER_SPEED, SCREENS_LEFT_TO_RIGHT, SLOW_FRAME, STUCK_AFTER},
    frame::{Element, Scene, backdrop},
    gpus::{self, Gpus, Painter},
    retry::{Retry, Verdict},
    sleep::SleepWatch,
    state::Euphony,
};

type Allocator = GbmAllocator<DrmDeviceFd>;
type Exporter = GbmFramebufferExporter<DrmDeviceFd>;
type Manager = DrmOutputManager<Allocator, Exporter, (), DrmDeviceFd>;

pub struct Hardware {
    pub dmabuf_state: DmabufState,
    session: LibSeatSession,
    libinput: Libinput,
    sleep: Option<SleepWatch>,
    gpus: Gpus,
    main_gpu: DrmNode,
    devices: Vec<Card>,
    asleep: bool,
    running: bool,
    turn: u64,
}

struct Card {
    node: DrmNode,
    gpu: DrmNode,
    manager: Manager,
    screens: HashMap<crtc::Handle, Screen>,
    abandoned: Vec<connector::Handle>,
    recheck: bool,
    retry: Retry,
}

struct Screen {
    connector: connector::Handle,
    output: Output,
    global: GlobalId,
    drm: DrmOutput<Allocator, Exporter, (), DrmDeviceFd>,
    stage: Stage,
    dirty: bool,
    retry: Retry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Planned,
    Shown(Instant),
}

#[derive(Debug, Clone, Copy)]
struct Place {
    node: DrmNode,
    crtc: crtc::Handle,
    turn: u64,
}

pub fn start() -> Result<(EventLoop<'static, Euphony>, Euphony), Box<dyn Error>> {
    let event_loop = EventLoop::try_new()?;
    let handle = event_loop.handle();
    let (session, notifier) = LibSeatSession::new()?;
    let seat = session.seat();
    let mut state = Euphony::new(&event_loop, &seat)?;

    let mut libinput =
        Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    libinput
        .udev_assign_seat(&seat)
        .map_err(|()| "cannot read keyboards and mice")?;
    handle.insert_source(
        LibinputInputBackend::new(libinput.clone()),
        |event, _, state| {
            if let InputEvent::DeviceAdded { mut device } = event {
                if let Err(error) = configure(&mut device) {
                    eprintln!("cannot configure {}: {error:?}", device.name());
                }
                return;
            }
            state.handle_input(event);
        },
    )?;
    handle.insert_source(notifier, |event, _, state| {
        if let Some(hardware) = &mut state.hardware {
            match event {
                SessionEvent::PauseSession => hardware.libinput.suspend(),
                SessionEvent::ActivateSession => {
                    if hardware.libinput.resume().is_err() {
                        eprintln!("cannot read keyboards and mice again");
                    }
                }
            }
        }
        state.settle();
    })?;

    let main_path = primary_gpu(&seat)?.ok_or("no graphics card found")?;
    let main_node = DrmNode::from_path(main_path)?;
    let main_gpu = render_node(main_node);
    let gpus = gpus::open()?;
    let sleep = SleepWatch::start(&handle)
        .inspect_err(|error| eprintln!("cannot watch for sleep: {error}"))
        .ok();
    let running = session.is_active();
    state.hardware = Some(Hardware {
        dmabuf_state: DmabufState::new(),
        session,
        libinput,
        sleep,
        gpus,
        main_gpu,
        devices: Vec::new(),
        asleep: false,
        running,
        turn: 0,
    });

    let udev = UdevBackend::new(&seat)?;
    let mut cards: Vec<_> = udev
        .device_list()
        .filter_map(|(id, path)| Some((DrmNode::from_dev_id(id).ok()?, path.to_owned())))
        .collect();
    cards.sort_by_key(|(node, _)| render_node(*node) != main_gpu);
    for (node, path) in cards {
        if let Err(error) = state.add_card(node, &path) {
            eprintln!("cannot use {}: {error}", path.display());
        }
    }
    handle.insert_source(udev, |event, _, state| match event {
        UdevEvent::Added { device_id, path } => {
            let added = DrmNode::from_dev_id(device_id)
                .map_err(Into::into)
                .and_then(|node| state.add_card(node, &path));
            if let Err(error) = added {
                eprintln!("cannot use {}: {error}", path.display());
            }
        }
        UdevEvent::Changed { device_id } => {
            if let Ok(node) = DrmNode::from_dev_id(device_id) {
                state.look_for_screens(node);
            }
        }
        UdevEvent::Removed { device_id } => {
            if let Ok(node) = DrmNode::from_dev_id(device_id) {
                state.remove_card(node);
            }
        }
    })?;
    if state.space.outputs().next().is_none() {
        return Err("no screen could be used".into());
    }
    state.offer_gpu_buffers()?;
    #[cfg(feature = "sabotage")]
    crate::sabotage::prepare(&handle)?;
    Ok((event_loop, state))
}

fn configure(device: &mut Device) -> Result<(), DeviceConfigError> {
    if device.config_tap_finger_count() > 0 {
        device.config_tap_set_enabled(true)?;
        return device.config_click_set_method(ClickMethod::Clickfinger);
    }
    if device.config_accel_is_available() {
        device.config_accel_set_speed(POINTER_SPEED)?;
    }
    Ok(())
}

fn render_node(node: DrmNode) -> DrmNode {
    node.node_with_type(NodeType::Render)
        .and_then(Result::ok)
        .unwrap_or(node)
}

impl Card {
    fn restart(&mut self) {
        if let Err(error) = self.manager.device_mut().reset_state() {
            eprintln!("{}: cannot reset: {error}", self.node);
        }
        for screen in self.screens.values() {
            if let Err(error) = screen.drm.with_compositor(|drm| drm.reset_state()) {
                eprintln!("{}: cannot reset: {error}", screen.output.name());
            }
        }
        self.drop_unfinished_frames();
    }

    fn drop_unfinished_frames(&self) {
        for screen in self.screens.values() {
            if let Err(error) = screen.drm.frame_submitted() {
                eprintln!("{}: {error}", screen.output.name());
            }
        }
    }
}

impl Hardware {
    pub fn switch_terminal(&mut self, number: i32) {
        if let Err(error) = self.session.change_vt(number) {
            eprintln!("cannot switch to terminal {number}: {error}");
        }
    }

    pub fn accepts(&mut self, buffer: &Dmabuf) -> bool {
        let accepted = self
            .gpus
            .single_renderer(&self.main_gpu)
            .is_ok_and(|mut painter| painter.import_dmabuf(buffer, None).is_ok());
        if accepted && buffer.node().is_none() {
            buffer.set_node(self.main_gpu);
        }
        accepted
    }

    fn device(&mut self, node: DrmNode) -> Option<&mut Card> {
        self.devices.iter_mut().find(|device| device.node == node)
    }

    fn screen(&mut self, place: Place) -> Option<&mut Screen> {
        if place.turn != self.turn {
            return None;
        }
        self.device(place.node)?.screens.get_mut(&place.crtc)
    }
}

impl Euphony {
    pub fn develop_photos(&mut self) {
        if self.photos.is_empty() {
            return;
        }
        let Some(mut hardware) = self.hardware.take() else {
            return;
        };
        let photos = std::mem::take(&mut self.photos);
        for photo in photos {
            match hardware.gpus.single_renderer(&hardware.main_gpu) {
                Ok(mut painter) => photo.develop(&mut painter, self.scene()),
                Err(error) => eprintln!("cannot take a picture: {error}"),
            }
        }
        self.hardware = Some(hardware);
    }

    fn offer_gpu_buffers(&mut self) -> Result<(), Box<dyn Error>> {
        let Some(hardware) = &mut self.hardware else {
            return Ok(());
        };
        let formats = hardware
            .gpus
            .single_renderer(&hardware.main_gpu)?
            .dmabuf_formats();
        let feedback = DmabufFeedbackBuilder::new(hardware.main_gpu.dev_id(), formats).build()?;
        hardware
            .dmabuf_state
            .create_global_with_default_feedback::<Self>(&self.display, &feedback);
        Ok(())
    }

    fn add_card(&mut self, node: DrmNode, path: &Path) -> Result<(), Box<dyn Error>> {
        let Some(hardware) = &mut self.hardware else {
            return Ok(());
        };
        if hardware.device(node).is_some() {
            return Ok(());
        }
        let fd = hardware.session.open(
            path,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        )?;
        let shared = DeviceFd::from(fd);
        let fd = DrmDeviceFd::new(shared.clone());
        let (drm, events) = DrmDevice::new(fd.clone(), true)?;
        let gbm = GbmDevice::new(fd)?;
        let egl = unsafe { EGLDisplay::new(gbm.clone())? };
        let gpu = EGLDevice::device_for_display(&egl)?
            .try_get_render_node()?
            .unwrap_or_else(|| render_node(node));
        hardware.gpus.as_mut().add(gpu, GbmDevice::new(shared)?)?;
        let formats: FormatSet = hardware
            .gpus
            .single_renderer(&gpu)?
            .as_mut()
            .egl_context()
            .dmabuf_render_formats()
            .clone();
        let manager = DrmOutputManager::new(
            drm,
            GbmAllocator::new(
                gbm.clone(),
                GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
            ),
            GbmFramebufferExporter::new(gbm.clone(), gpu.into()),
            Some(gbm),
            [Fourcc::Xrgb8888, Fourcc::Argb8888],
            formats,
        );
        hardware.devices.push(Card {
            node,
            gpu,
            manager,
            screens: HashMap::new(),
            abandoned: Vec::new(),
            recheck: false,
            retry: Retry::default(),
        });
        self.handle
            .insert_source(events, move |event, _details, state| match event {
                DrmEvent::VBlank(crtc) => {
                    #[cfg(feature = "measure")]
                    state.measure_frame(node, crtc, _details.take());
                    state.frame_shown(node, crtc);
                }
                DrmEvent::Error(error) => eprintln!("{node}: {error}"),
            })?;
        self.look_for_screens(node);
        Ok(())
    }

    fn remove_card(&mut self, node: DrmNode) {
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        let Some(index) = hardware
            .devices
            .iter()
            .position(|device| device.node == node)
        else {
            return;
        };
        let device = hardware.devices.remove(index);
        hardware.gpus.as_mut().remove(&device.gpu);
        for screen in device.screens.into_values() {
            self.forget_screen(screen);
        }
        self.arrange_screens();
    }

    fn look_for_screens(&mut self, node: DrmNode) {
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        let running = hardware.running;
        let Some(device) = hardware.device(node) else {
            return;
        };
        device.recheck = !running;
        if !running {
            return;
        }
        let connectors = match connected(device.manager.device()) {
            Ok(connectors) => connectors,
            Err(error) => {
                eprintln!("{node}: cannot list screens: {error}");
                return;
            }
        };
        let present = |handle: &connector::Handle| {
            connectors
                .iter()
                .any(|connector| connector.handle() == *handle)
        };
        device.abandoned.retain(present);
        let gone: Vec<_> = device
            .screens
            .iter()
            .filter(|(_, screen)| !present(&screen.connector))
            .map(|(crtc, _)| *crtc)
            .collect();
        let fresh: Vec<_> = connectors
            .iter()
            .filter(|connector| {
                !device.abandoned.contains(&connector.handle())
                    && !device
                        .screens
                        .values()
                        .any(|screen| screen.connector == connector.handle())
            })
            .collect();
        if gone.is_empty() && fresh.is_empty() {
            return;
        }
        let gone: Vec<_> = gone
            .into_iter()
            .filter_map(|crtc| device.screens.remove(&crtc))
            .collect();
        for screen in gone {
            self.forget_screen(screen);
        }
        for connector in fresh {
            if let Err(error) = self.add_screen(node, connector) {
                eprintln!("{node}: cannot use screen {}: {error}", name_of(connector));
            }
        }
        self.arrange_screens();
    }

    fn add_screen(
        &mut self,
        node: DrmNode,
        connector: &connector::Info,
    ) -> Result<(), Box<dyn Error>> {
        let Some(hardware) = &mut self.hardware else {
            return Ok(());
        };
        let Hardware { gpus, devices, .. } = hardware;
        let Some(device) = devices.iter_mut().find(|device| device.node == node) else {
            return Ok(());
        };
        let drm = device.manager.device();
        let crtc = free_crtc(drm, connector, &device.screens)?.ok_or("no free display engine")?;
        let mode = best_mode(connector.modes()).ok_or("the screen reports no resolution")?;
        let mut planes = drm.planes(&crtc)?;
        planes.overlay.clear();
        let (width, height) = connector.size().unwrap_or_default();
        let output = Output::new(
            name_of(connector),
            PhysicalProperties {
                size: (width as i32, height as i32).into(),
                subpixel: Subpixel::Unknown,
                make: "Unknown".into(),
                model: "Unknown".into(),
                serial_number: "Unknown".into(),
            },
        );
        let shape = Mode::from(mode);
        output.set_preferred(shape);
        output.change_current_state(Some(shape), None, None, Some((0, 0).into()));
        let mut painter = gpus.single_renderer(&device.gpu)?;
        let drm = device
            .manager
            .lock()
            .initialize_output::<_, Element<Painter<'_>>>(
                crtc,
                mode,
                &[connector.handle()],
                &output,
                Some(planes),
                &mut painter,
                &DrmOutputRenderElements::default(),
            )?;
        eprintln!(
            "{} ready: {}x{} at {:.2} Hz",
            output.name(),
            shape.size.w,
            shape.size.h,
            f64::from(shape.refresh) / 1000.0
        );
        device.screens.insert(
            crtc,
            Screen {
                connector: connector.handle(),
                global: output.create_global::<Self>(&self.display),
                output,
                drm,
                stage: Stage::Idle,
                dirty: false,
                retry: Retry::default(),
            },
        );
        Ok(())
    }

    fn forget_screen(&mut self, screen: Screen) {
        eprintln!("{} removed", screen.output.name());
        self.remove_output(&screen.output);
        self.display.remove_global::<Self>(screen.global);
    }

    fn arrange_screens(&mut self) {
        let Some(hardware) = &self.hardware else {
            return;
        };
        let mut outputs: Vec<Output> = hardware
            .devices
            .iter()
            .flat_map(|device| device.screens.values())
            .map(|screen| screen.output.clone())
            .collect();
        outputs.sort_by_cached_key(|output| rank(&output.name()));
        let mut left = 0;
        let mut layout = Vec::new();
        for output in outputs {
            let width = output.current_mode().map_or(0, |mode| mode.size.w);
            layout.push((output, Point::from((left, 0))));
            left += width;
        }
        self.apply_layout(&layout);
        self.settle_desks();
        self.bring_windows_home();
        self.rescue_lost_windows();
        self.fit_all_windows();
        self.redraw_all();
    }

    pub fn redraw(&mut self, outputs: &[Output]) {
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        if !hardware.running {
            return;
        }
        let turn = hardware.turn;
        let mut stuck = Vec::new();
        for device in &mut hardware.devices {
            for (crtc, screen) in &mut device.screens {
                if outputs.contains(&screen.output) {
                    screen.dirty = true;
                    if matches!(screen.stage, Stage::Shown(since) if since.elapsed() > STUCK_AFTER)
                    {
                        stuck.push(Place {
                            node: device.node,
                            crtc: *crtc,
                            turn,
                        });
                    }
                    if screen.stage == Stage::Idle {
                        screen.stage = Stage::Planned;
                        plan(
                            &self.handle,
                            Place {
                                node: device.node,
                                crtc: *crtc,
                                turn,
                            },
                        );
                    }
                }
            }
        }
        for place in stuck {
            if let Some(device) = self
                .hardware
                .as_mut()
                .and_then(|hardware| hardware.device(place.node))
            {
                device.restart();
            }
            self.draw_failed(
                place,
                &*Box::<dyn Error>::from("the last frame never appeared"),
            );
        }
    }

    fn draw(&mut self, place: Place) {
        self.advance_motions();
        let pointer = self.pointer_location();
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        if !hardware.running || hardware.turn != place.turn {
            return;
        }
        let Hardware { gpus, devices, .. } = hardware;
        let Some(device) = devices.iter_mut().find(|device| device.node == place.node) else {
            return;
        };
        let Some(screen) = device.screens.get_mut(&place.crtc) else {
            return;
        };
        screen.dirty = false;
        let scene = Scene {
            space: &self.space,
            pointer,
            cursor: &self.cursor,
            arrow: &self.arrow,
            motions: &self.motions,
            desks: &self.desks,
            preview: self.preview.as_ref(),
            stars: &self.stars,
            gallery: &self.gallery,
            menus: &self.x11.menus,
            looks: &self.looks,
            doors: &self.doors,
            titles: &self.titles,
            parallax: self.parallax.as_ref(),
            shade: &self.shade,
            lock: &self.lock,
        };
        let output = screen.output.clone();
        let started = Instant::now();
        let painted = paint(gpus, device.gpu, screen, &scene);
        #[cfg(feature = "measure")]
        if matches!(painted, Ok(true)) {
            crate::measure::prepared(&output, started.elapsed());
        }
        if started.elapsed() > SLOW_FRAME {
            eprintln!(
                "{}: a frame took {} ms to prepare",
                output.name(),
                started.elapsed().as_millis()
            );
        }
        match painted {
            Ok(shown) => {
                screen.stage = Stage::Shown(Instant::now());
                if !shown {
                    let rest = output
                        .current_mode()
                        .map_or(Duration::from_millis(16), |mode| {
                            Duration::from_secs_f64(1000.0 / f64::from(mode.refresh))
                        });
                    self.later(rest, move |state| state.finish(place));
                }
                self.send_frames(&output);
                if self.animating() {
                    self.redraw(&[output]);
                }
            }
            Err(error) => self.draw_failed(place, &*error),
        }
    }

    fn draw_failed(&mut self, place: Place, error: &dyn Error) {
        let Some(device) = self
            .hardware
            .as_mut()
            .and_then(|hardware| hardware.device(place.node))
        else {
            return;
        };
        let Some(screen) = device.screens.get_mut(&place.crtc) else {
            return;
        };
        eprintln!("{}: {error}", screen.output.name());
        match screen.retry.failed() {
            Verdict::Again { after, reset } => {
                screen.stage = Stage::Planned;
                if reset {
                    device.restart();
                }
                self.later(after, move |state| state.draw(place));
            }
            Verdict::GiveUp => {
                if let Some(screen) = device.screens.remove(&place.crtc) {
                    device.abandoned.push(screen.connector);
                    self.forget_screen(screen);
                }
                self.arrange_screens();
                self.leave_if_blind();
            }
        }
    }

    fn leave_if_blind(&mut self) {
        let Some(hardware) = &self.hardware else {
            return;
        };
        let any_screen = hardware
            .devices
            .iter()
            .any(|device| !device.screens.is_empty());
        let any_lost = hardware
            .devices
            .iter()
            .any(|device| !device.abandoned.is_empty());
        if !any_screen && any_lost {
            eprintln!("every screen failed, leaving so the login screen can return");
            self.failed = true;
            self.quit();
        }
    }

    #[cfg(feature = "measure")]
    fn measure_frame(
        &self,
        node: DrmNode,
        crtc: crtc::Handle,
        details: Option<smithay::backend::drm::DrmEventMetadata>,
    ) {
        let screen = self.hardware.as_ref().and_then(|hardware| {
            let device = hardware.devices.iter().find(|device| device.node == node)?;
            device.screens.get(&crtc)
        });
        if let Some(screen) = screen {
            crate::measure::shown(self, &screen.output, details);
        }
    }

    fn frame_shown(&mut self, node: DrmNode, crtc: crtc::Handle) {
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        let place = Place {
            node,
            crtc,
            turn: hardware.turn,
        };
        let Some(screen) = hardware.screen(place) else {
            return;
        };
        if let Err(error) = screen.drm.frame_submitted() {
            eprintln!("{}: {error}", screen.output.name());
        }
        self.finish(place);
    }

    fn finish(&mut self, place: Place) {
        let Some(screen) = self
            .hardware
            .as_mut()
            .and_then(|hardware| hardware.screen(place))
        else {
            return;
        };
        if !matches!(screen.stage, Stage::Shown(_)) {
            return;
        }
        screen.retry.succeeded();
        screen.stage = Stage::Idle;
        if screen.dirty {
            screen.stage = Stage::Planned;
            plan(&self.handle, place);
        }
    }

    fn later(&self, after: Duration, action: impl Fn(&mut Self) + 'static) {
        let planned = self
            .handle
            .insert_source(Timer::from_duration(after), move |_, _, state| {
                action(state);
                TimeoutAction::Drop
            });
        if let Err(error) = planned {
            eprintln!("cannot set a timer: {error}");
        }
    }

    pub fn hear_about_sleep(&mut self) {
        loop {
            let Some(hardware) = &mut self.hardware else {
                return;
            };
            let Some(watch) = &mut hardware.sleep else {
                return;
            };
            match watch.news() {
                Ok(Some(asleep)) => {
                    if asleep {
                        self.cover_for_sleep();
                    } else {
                        self.lock.sleep_cancelled();
                        self.idle.touched();
                        self.set_asleep(false);
                    }
                }
                Ok(None) => return,
                Err(error) => {
                    eprintln!("sleep warnings stopped: {error}");
                    hardware.sleep = None;
                    return;
                }
            }
        }
    }

    pub fn set_asleep(&mut self, asleep: bool) {
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        hardware.asleep = asleep;
        for device in &mut hardware.devices {
            device.recheck = true;
        }
        self.settle();
        self.hold_sleep(!asleep);
    }

    fn hold_sleep(&mut self, hold: bool) {
        let Some(watch) = self
            .hardware
            .as_mut()
            .and_then(|hardware| hardware.sleep.as_mut())
        else {
            return;
        };
        if !hold {
            watch.release();
        } else if let Err(error) = watch.hold() {
            eprintln!("cannot delay sleep: {error}");
        }
    }

    pub fn settle(&mut self) {
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        let wanted = hardware.session.is_active() && !hardware.asleep;
        if wanted == hardware.running {
            return;
        }
        hardware.running = wanted;
        hardware.turn += 1;
        eprintln!("screens {}", if wanted { "resumed" } else { "paused" });
        let nodes: Vec<_> = hardware.devices.iter().map(|device| device.node).collect();
        for device in &mut hardware.devices {
            device.retry.succeeded();
            for screen in device.screens.values_mut() {
                screen.stage = Stage::Idle;
                screen.dirty = false;
                screen.retry.succeeded();
            }
            if !wanted {
                device.manager.pause();
            }
        }
        if wanted {
            let turn = hardware.turn;
            for node in nodes {
                self.wake_card(node, turn);
            }
        }
    }

    fn wake_card(&mut self, node: DrmNode, turn: u64) {
        let Some(hardware) = &mut self.hardware else {
            return;
        };
        if hardware.turn != turn {
            return;
        }
        let Some(device) = hardware.device(node) else {
            return;
        };
        let started = Instant::now();
        let Err(error) = device.manager.lock().activate(false) else {
            device.retry.succeeded();
            device.drop_unfinished_frames();
            eprintln!("{node}: ready after {} ms", started.elapsed().as_millis());
            let recheck = device.recheck;
            self.redraw_all();
            if recheck {
                self.handle
                    .insert_idle(move |state| state.look_for_screens(node));
            }
            return;
        };
        eprintln!("{node}: cannot continue: {error}");
        device.manager.pause();
        match device.retry.failed() {
            Verdict::Again { after, .. } => {
                self.later(after, move |state| state.wake_card(node, turn));
            }
            Verdict::GiveUp => {
                let lost: Vec<_> = device.screens.drain().map(|(_, screen)| screen).collect();
                device
                    .abandoned
                    .extend(lost.iter().map(|screen| screen.connector));
                for screen in lost {
                    self.forget_screen(screen);
                }
                self.arrange_screens();
                self.leave_if_blind();
            }
        }
    }
}

fn rank(name: &str) -> (usize, String) {
    let place = SCREENS_LEFT_TO_RIGHT
        .iter()
        .position(|known| *known == name)
        .unwrap_or(SCREENS_LEFT_TO_RIGHT.len());
    (place, name.to_owned())
}

fn plan(handle: &LoopHandle<'static, Euphony>, place: Place) {
    handle.insert_idle(move |state| state.draw(place));
}

fn paint(
    gpus: &mut Gpus,
    gpu: DrmNode,
    screen: &mut Screen,
    scene: &Scene<'_>,
) -> Result<bool, Box<dyn Error>> {
    #[cfg(feature = "sabotage")]
    crate::sabotage::check(&screen.output.name())?;
    let mut painter = gpus.single_renderer(&gpu)?;
    let elements = scene.elements(&mut painter, &screen.output);
    let frame =
        screen
            .drm
            .render_frame(&mut painter, &elements, backdrop(), FrameFlags::DEFAULT)?;
    if frame.needs_sync()
        && let PrimaryPlaneElement::Swapchain(element) = &frame.primary_element
    {
        element.sync.wait()?;
    }
    if frame.is_empty {
        return Ok(false);
    }
    screen.drm.queue_frame(())?;
    Ok(true)
}

fn connected(drm: &DrmDevice) -> std::io::Result<Vec<connector::Info>> {
    let mut connectors = Vec::new();
    for handle in drm.resource_handles()?.connectors() {
        let connector = drm.get_connector(*handle, true)?;
        if connector.state() == connector::State::Connected {
            connectors.push(connector);
        }
    }
    Ok(connectors)
}

fn free_crtc(
    drm: &DrmDevice,
    connector: &connector::Info,
    used: &HashMap<crtc::Handle, Screen>,
) -> std::io::Result<Option<crtc::Handle>> {
    let resources = drm.resource_handles()?;
    for encoder in connector.encoders() {
        let possible = drm.get_encoder(*encoder)?.possible_crtcs();
        let free = resources
            .filter_crtcs(possible)
            .into_iter()
            .find(|crtc| !used.contains_key(crtc));
        if free.is_some() {
            return Ok(free);
        }
    }
    Ok(None)
}

fn best_mode(
    modes: &[smithay::reexports::drm::control::Mode],
) -> Option<smithay::reexports::drm::control::Mode> {
    let size = modes
        .iter()
        .find(|mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED))
        .or_else(|| modes.first())?
        .size();
    modes
        .iter()
        .filter(|mode| mode.size() == size)
        .max_by_key(|mode| mode.vrefresh())
        .copied()
}

fn name_of(connector: &connector::Info) -> String {
    format!(
        "{}-{}",
        connector.interface().as_str(),
        connector.interface_id()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monitor_sits_left_of_the_laptop_and_unknown_screens_go_last() {
        let mut names = ["DP-1", "eDP-1", "HDMI-A-1"];
        names.sort_by_cached_key(|name| rank(name));
        assert_eq!(names, ["HDMI-A-1", "eDP-1", "DP-1"]);
    }
}
