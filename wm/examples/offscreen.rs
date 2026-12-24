use std::{
    error::Error,
    fs::File,
    io::Write,
    time::{Duration, Instant},
};

use euphony_shell::{
    config::{BACKGROUND, TERMINAL},
    frame::Element,
    state::Euphony,
};
use smithay::{
    backend::{
        allocator::{Fourcc, gbm::GbmDevice},
        egl::{EGLContext, EGLDisplay},
        input::{InputTime, KeyState},
        renderer::{
            Bind, ExportMem, Offscreen,
            damage::OutputDamageTracker,
            gles::{GlesRenderbuffer, GlesRenderer},
        },
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::calloop::EventLoop,
    utils::{Point, Rectangle, Size},
};

const SIZE: (i32, i32) = (1920, 1080);
const REFRESH: i32 = 60_000;
const WATCH: Duration = Duration::from_secs(10);
const STEP: Duration = Duration::from_millis(16);

const ALT: u32 = 56;
const BACKSPACE: u32 = 14;
const CTRL: u32 = 29;
const ENTER: u32 = 28;
const LOGO: u32 = 125;
const Q: u32 = 16;
const L: u32 = 38;
const S: u32 = 31;

struct Studio {
    event_loop: EventLoop<'static, Euphony>,
    state: Euphony,
    renderer: GlesRenderer,
    target: GlesRenderbuffer,
    tracker: OutputDamageTracker,
    output: Output,
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let gpu = arguments
        .next()
        .ok_or("usage: offscreen GPU PICTURE [COMMAND]")?;
    let picture = arguments
        .next()
        .ok_or("usage: offscreen GPU PICTURE [COMMAND]")?;

    let command = arguments.collect::<Vec<_>>().join(" ");

    let mut studio = Studio::open(&gpu)?;
    if !command.is_empty() {
        studio.state.launch(&command);
        studio.wait_for("the application opens a window", |state| {
            state.space.elements().count() == 1
        })?;
        let opened = Instant::now();
        while opened.elapsed() < WATCH {
            studio.step()?;
        }
        return studio.save(&picture);
    }
    studio.state.launch(TERMINAL);
    studio.wait_for("the terminal opens", |state| {
        state.space.elements().count() == 1
    })?;
    studio
        .state
        .move_pointer((600.0, 400.0).into(), InputTime::now());
    studio.run(30)?;
    for key in [L, S, ENTER] {
        studio.tap(&[key]);
    }
    studio.run(60)?;
    studio.save(&picture)?;

    let output = studio.output.clone();
    let place = |state: &Euphony| {
        let window = state.space.elements().next().unwrap();
        state.space.element_location(window).unwrap()
    };
    let before = place(&studio.state);
    for corner in [(SIZE.0, 0), (0, 0)] {
        studio
            .state
            .apply_layout(&[(output.clone(), corner.into())]);
        assert_eq!(place(&studio.state), before + Point::from(corner));
        assert_eq!(
            studio.state.pointer_location(),
            (600.0 + f64::from(corner.0), 400.0).into()
        );
    }
    println!("ok: the window and the pointer follow their screen");

    let other = screen("other");
    let right = Point::from((SIZE.0, 0));
    studio.state.space.map_output(&other, right);
    for _ in 0..3 {
        studio.state.remove_output(&output);
        studio.state.apply_layout(&[(other.clone(), (0, 0).into())]);
        studio.state.bring_windows_home();
        studio.state.rescue_lost_windows();
        let window = studio.state.space.elements().next().unwrap();
        assert_eq!(
            studio.state.space.outputs_for_element(window),
            std::slice::from_ref(&other)
        );
        studio.state.space.map_output(&output, (0, 0));
        studio
            .state
            .apply_layout(&[(output.clone(), (0, 0).into()), (other.clone(), right)]);
        studio.state.bring_windows_home();
        let window = studio.state.space.elements().next().unwrap();
        assert_eq!(place(&studio.state), before);
        assert_eq!(
            studio.state.space.outputs_for_element(window),
            std::slice::from_ref(&output)
        );
        assert!(studio.state.homes.is_empty());
    }
    studio.state.remove_output(&other);
    println!("ok: the window returns when its screen comes back");

    studio.tap(&[LOGO, ENTER]);
    studio.wait_for("Super+Enter opens a second terminal", |state| {
        state.space.elements().count() == 2
    })?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("Super+Q closes it", |state| {
        state.space.elements().count() == 1
    })?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("Super+Q closes the last one", |state| {
        state.space.elements().count() == 0
    })?;

    studio.state.handle.insert_idle(|state| {
        for key in [CTRL, ALT, BACKSPACE] {
            state.press_key((key + 8).into(), KeyState::Pressed, InputTime::now());
        }
    });
    let mut rounds = 0;
    studio.event_loop.run(STEP, &mut studio.state, |_| {
        rounds += 1;
        assert!(rounds < 10, "Ctrl+Alt+Backspace did not stop the loop");
    })?;
    println!("ok: Ctrl+Alt+Backspace leaves");
    Ok(())
}

fn screen(name: &str) -> Output {
    let output = Output::new(
        name.into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Euphony".into(),
            model: "Offscreen".into(),
            serial_number: "0".into(),
        },
    );
    let mode = Mode {
        size: SIZE.into(),
        refresh: REFRESH,
    };
    output.change_current_state(Some(mode), None, None, Some((0, 0).into()));
    output
}

impl Studio {
    fn open(gpu: &str) -> Result<Self, Box<dyn Error>> {
        let event_loop = EventLoop::try_new()?;
        let mut state = Euphony::new(&event_loop, "offscreen")?;
        let device = File::options().read(true).write(true).open(gpu)?;
        let display = unsafe { EGLDisplay::new(GbmDevice::new(device)?)? };
        let mut renderer = unsafe { GlesRenderer::new(EGLContext::new(&display)?)? };
        let target = renderer.create_buffer(Fourcc::Abgr8888, Size::from(SIZE))?;
        let output = screen("offscreen");
        output.create_global::<Euphony>(&state.display);
        state.space.map_output(&output, (0, 0));
        Ok(Self {
            event_loop,
            state,
            renderer,
            target,
            tracker: OutputDamageTracker::from_output(&output),
            output,
        })
    }

    fn step(&mut self) -> Result<(), Box<dyn Error>> {
        self.event_loop.dispatch(STEP, &mut self.state)?;
        let elements: Vec<Element<GlesRenderer>> = self
            .state
            .scene()
            .elements(&mut self.renderer, &self.output);
        let mut frame = self.renderer.bind(&mut self.target)?;
        self.tracker
            .render_output(&mut self.renderer, &mut frame, 0, &elements, BACKGROUND)?;
        self.state.send_frames(&self.output);
        self.state.after_events();
        Ok(())
    }

    fn run(&mut self, steps: u32) -> Result<(), Box<dyn Error>> {
        for _ in 0..steps {
            self.step()?;
        }
        Ok(())
    }

    fn wait_for(
        &mut self,
        what: &str,
        reached: impl Fn(&Euphony) -> bool,
    ) -> Result<(), Box<dyn Error>> {
        for _ in 0..400 {
            self.step()?;
            if reached(&self.state) {
                println!("ok: {what}");
                return Ok(());
            }
        }
        Err(format!("never happened: {what}").into())
    }

    fn tap(&mut self, keys: &[u32]) {
        for key in keys {
            self.state
                .press_key((key + 8).into(), KeyState::Pressed, InputTime::now());
        }
        for key in keys.iter().rev() {
            self.state
                .press_key((key + 8).into(), KeyState::Released, InputTime::now());
        }
    }

    fn save(&mut self, path: &str) -> Result<(), Box<dyn Error>> {
        let frame = self.renderer.bind(&mut self.target)?;
        let mapping = self.renderer.copy_framebuffer(
            &frame,
            Rectangle::from_size(Size::from(SIZE)),
            Fourcc::Abgr8888,
        )?;
        let pixels = self.renderer.map_texture(&mapping)?;
        let mut file = File::create(path)?;
        writeln!(file, "P6 {} {} 255", SIZE.0, SIZE.1)?;
        let colors: Vec<u8> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect();
        file.write_all(&colors)?;
        println!("ok: picture saved to {path}");
        Ok(())
    }
}
