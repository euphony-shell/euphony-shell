use std::{error::Error, fs::File};

use euphony_shell::gpus::{self, Gpus};
use smithay::{
    backend::{
        allocator::{
            Allocator, Fourcc, Modifier,
            dmabuf::{AsDmabuf, Dmabuf},
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
        },
        drm::DrmNode,
        renderer::{
            Bind, Color32F, ExportMem, Frame, ImportDma, Offscreen, Renderer,
            gles::GlesRenderbuffer,
        },
    },
    utils::{DeviceFd, Rectangle, Size, Transform},
};

const HEIGHT: i32 = 200;
const LEFT: Color32F = Color32F::new(1.0, 0.0, 0.0, 1.0);
const RIGHT: Color32F = Color32F::new(0.0, 0.0, 1.0, 1.0);

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let usage = "usage: crossing FROM_GPU TO_GPU";
    let from = arguments.next().ok_or(usage)?;
    let to = arguments.next().ok_or(usage)?;

    let mut gpus = gpus::open()?;
    let (source, gbm) = open(&mut gpus, &from)?;
    let (target, _) = open(&mut gpus, &to)?;
    let mut wrong = 0;
    for width in [64, 300, 301, 700, 1366, 1912, 1920] {
        let picture = draw(&mut gpus, source, &gbm, width)?;
        let share = compare(&mut gpus, target, &picture, width)?;
        println!("width {width}: {share:.1}% of the pixels arrived correctly");
        wrong += u32::from(share < 99.0);
    }
    if wrong > 0 {
        return Err(format!("{wrong} widths arrived broken").into());
    }
    Ok(())
}

fn open(gpus: &mut Gpus, path: &str) -> Result<(DrmNode, GbmDevice<DeviceFd>), Box<dyn Error>> {
    let file = File::options().read(true).write(true).open(path)?;
    let gbm = GbmDevice::new(DeviceFd::from(std::os::fd::OwnedFd::from(file)))?;
    let node = DrmNode::from_path(path)?;
    gpus.as_mut().add(node, gbm.clone())?;
    Ok((node, gbm))
}

fn draw(
    gpus: &mut Gpus,
    source: DrmNode,
    gbm: &GbmDevice<DeviceFd>,
    width: i32,
) -> Result<Dmabuf, Box<dyn Error>> {
    let mut painter = gpus.single_renderer(&source)?;
    let modifiers: Vec<Modifier> = painter
        .dmabuf_formats()
        .iter()
        .filter(|format| format.code == Fourcc::Argb8888)
        .map(|format| format.modifier)
        .collect();
    let mut buffer = GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING)
        .create_buffer(width as u32, HEIGHT as u32, Fourcc::Argb8888, &modifiers)?
        .export()?;
    buffer.set_node(source);
    let mut canvas = painter.bind(&mut buffer)?;
    let mut frame = painter.render(&mut canvas, (width, HEIGHT).into(), Transform::Normal)?;
    let middle = width / 2;
    frame.clear(LEFT, &[Rectangle::from_size((middle, HEIGHT).into())])?;
    frame.clear(
        RIGHT,
        &[Rectangle::new(
            (middle, 0).into(),
            (width - middle, HEIGHT).into(),
        )],
    )?;
    frame.finish()?.wait()?;
    drop(canvas);
    Ok(buffer)
}

fn compare(
    gpus: &mut Gpus,
    target: DrmNode,
    picture: &Dmabuf,
    width: i32,
) -> Result<f64, Box<dyn Error>> {
    let mut painter = gpus.single_renderer(&target)?;
    let texture = painter.import_dmabuf(picture, None)?;
    let size = Size::from((width, HEIGHT));
    let mut target: GlesRenderbuffer = painter.create_buffer(Fourcc::Abgr8888, size)?;
    let mut canvas = painter.bind(&mut target)?;
    let everything = Rectangle::from_size((width, HEIGHT).into());
    let mut frame = painter.render(&mut canvas, (width, HEIGHT).into(), Transform::Normal)?;
    frame.render_texture_at(
        &texture,
        (0, 0).into(),
        1,
        1.0,
        Transform::Normal,
        &[everything],
        &[],
        1.0,
    )?;
    frame.finish()?.wait()?;
    let mapping =
        painter.copy_framebuffer(&canvas, Rectangle::from_size(size), Fourcc::Abgr8888)?;
    let pixels = painter.map_texture(&mapping)?;
    let right = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(index, pixel)| {
            let left = (*index as i32 % width) < width / 2;
            pixel[..3] == if left { [255, 0, 0] } else { [0, 0, 255] }
        })
        .count();
    Ok(100.0 * right as f64 / f64::from(width * HEIGHT))
}
