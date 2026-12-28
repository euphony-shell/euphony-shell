use std::{any::Any, cell::RefCell, path::PathBuf, thread, time::Duration};

use euphony_ui::{
    spring::fade,
    wallpaper::{self, Wallpaper},
};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            ErasedContextId, ImportMem, Renderer, Texture,
            element::{Id, Kind, texture::TextureRenderElement},
        },
    },
    reexports::calloop::{
        LoopHandle,
        channel::{self, Sender},
    },
    utils::{Logical, Physical, Rectangle, Size, Transform},
};

use crate::{config::WALLPAPER_SECONDS, state::Euphony, sway::Drift};

type Found = (u64, Option<Wallpaper>);
type Place = fn() -> Option<PathBuf>;
type Hung = (ErasedContextId, Option<Box<dyn Any>>);

struct Sheet {
    place: Place,
    id: Id,
    veil: Id,
    from: PathBuf,
    size: (u32, u32),
    pixels: RefCell<Option<Vec<u8>>>,
    hung: RefCell<Vec<Hung>>,
}

pub struct Wall {
    found: Sender<Found>,
    place: Place,
    asked: u64,
    before: Option<Sheet>,
    now: Option<Sheet>,
    next: Option<Option<Wallpaper>>,
    begun: Option<Duration>,
    share: f32,
}

impl Sheet {
    fn new(place: Place, wallpaper: Wallpaper) -> Self {
        Self {
            place,
            id: Id::new(),
            veil: Id::new(),
            from: wallpaper.from,
            size: wallpaper.size,
            pixels: RefCell::new(Some(wallpaper.pixels)),
            hung: RefCell::default(),
        }
    }
}

fn load(place: Place) -> Option<Wallpaper> {
    let file = place().filter(|file| file.exists())?;
    wallpaper::read(&file)
        .inspect_err(|error| eprintln!("{} is ignored: {error}", file.display()))
        .ok()
}

impl Sheet {
    fn import<R>(&self, renderer: &mut R) -> Option<Box<dyn Any>>
    where
        R: Renderer + ImportMem,
        R::TextureId: 'static,
    {
        let mut pixels = self.pixels.borrow_mut();
        if pixels.is_none() {
            let same = |found: &Wallpaper| found.from == self.from && found.size == self.size;
            *pixels = load(self.place).filter(same).map(|found| found.pixels);
        }
        let size = (self.size.0 as i32, self.size.1 as i32).into();
        renderer
            .import_memory(pixels.as_ref()?, Fourcc::Xrgb8888, size, false)
            .inspect_err(|error| eprintln!("the wallpaper is off on one screen: {error}"))
            .ok()
            .map(|texture| Box::new(texture) as Box<dyn Any>)
    }

    fn show<R>(
        &self,
        id: &Id,
        renderer: &mut R,
        (size, drift): (Size<i32, Logical>, Drift),
        alpha: f32,
    ) -> Option<TextureRenderElement<R::TextureId>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Texture + Clone + 'static,
    {
        let context = renderer.context_id();
        let mut hung = self.hung.borrow_mut();
        let known = hung
            .iter()
            .position(|(other, _)| *other == context.erased());
        let index = known.unwrap_or_else(|| {
            hung.push((context.erased(), self.import(renderer)));
            hung.len() - 1
        });
        let texture = hung[index].1.as_ref()?.downcast_ref::<R::TextureId>()?;
        let picture = (f64::from(self.size.0), f64::from(self.size.1));
        let part = drift.part(picture, size);
        let whole = Rectangle::from_size((self.size.0 as i32, self.size.1 as i32).into());
        Some(TextureRenderElement::from_static_texture(
            id.clone(),
            context,
            smithay::utils::Point::<f64, Physical>::default(),
            texture.clone(),
            1,
            Transform::Normal,
            Some(alpha),
            Some(part),
            Some(size),
            Some(vec![whole]),
            Kind::Unspecified,
        ))
    }
}

impl Wall {
    fn new(found: Sender<Found>, place: Place) -> Self {
        Self {
            found,
            place,
            asked: 0,
            before: None,
            now: None,
            next: None,
            begun: None,
            share: 1.0,
        }
    }

    pub fn listen(
        handle: &LoopHandle<'static, Euphony>,
        place: Place,
        which: fn(&mut Euphony) -> &mut Self,
    ) -> Self {
        let (found, arriving) = channel::channel::<Found>();
        let listening = handle.insert_source(arriving, move |event, (), state| {
            if let channel::Event::Msg((number, wallpaper)) = event
                && number == which(state).asked
            {
                which(state).change(wallpaper);
                state.redraw_all();
            }
        });
        if let Err(error) = listening {
            eprintln!("there is no wallpaper: {error}");
        }
        Self::new(found, place)
    }

    pub fn look(&mut self) {
        self.asked += 1;
        let (number, found, place) = (self.asked, self.found.clone(), self.place);
        let looking = thread::Builder::new().spawn(move || found.send((number, load(place))));
        if let Err(error) = looking {
            eprintln!("the wallpaper cannot be read: {error}");
        }
    }

    pub fn moving(&self) -> bool {
        self.share < 1.0
    }

    pub fn covers(&self) -> bool {
        self.now.is_some() && !self.moving()
    }

    fn arrive(&mut self) {
        (self.before, self.share) = (None, 1.0);
    }

    fn forget_pixels(&self) {
        if let Some(sheet) = &self.now {
            sheet.pixels.take();
        }
    }

    fn let_go(&mut self) {
        if self.now.is_some() || self.moving() {
            *self = Self {
                asked: self.asked + 1,
                ..Self::new(self.found.clone(), self.place)
            };
        }
    }

    pub fn shows(&self) -> Option<&PathBuf> {
        self.now.as_ref().map(|sheet| &sheet.from)
    }

    fn change(&mut self, to: Option<Wallpaper>) {
        if self.moving() {
            self.next = Some(to);
        } else if self.now.is_some() || to.is_some() {
            self.before =
                std::mem::replace(&mut self.now, to.map(|paper| Sheet::new(self.place, paper)));
            (self.begun, self.share) = (None, 0.0);
        }
    }

    fn advance(&mut self, now: Duration) {
        if !self.moving() {
            return;
        }
        let begun = *self.begun.get_or_insert(now);
        self.share = (now.saturating_sub(begun).as_secs_f32() / WALLPAPER_SECONDS).min(1.0);
        if self.moving() {
            return;
        }
        self.before = None;
        self.forget_pixels();
        if let Some(next) = self.next.take() {
            self.change(next);
        }
    }

    pub fn elements<R>(
        &self,
        renderer: &mut R,
        view: (Size<i32, Logical>, Drift),
    ) -> Vec<TextureRenderElement<R::TextureId>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Texture + Clone + 'static,
    {
        let share = fade(self.share);
        let under = if self.now.is_some() { 1.0 } else { 1.0 - share };
        [(&self.now, share), (&self.before, under)]
            .into_iter()
            .filter_map(|(sheet, alpha)| {
                let sheet = sheet.as_ref()?;
                sheet.show(&sheet.id, renderer, view, alpha)
            })
            .collect()
    }

    pub fn veil<R>(
        &self,
        renderer: &mut R,
        view: (Size<i32, Logical>, Drift),
        alpha: f32,
    ) -> Option<TextureRenderElement<R::TextureId>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Texture + Clone + 'static,
    {
        let sheet = self.now.as_ref().filter(|_| alpha > 0.0)?;
        sheet.show(&sheet.veil, renderer, view, alpha * fade(self.share))
    }
}

impl Euphony {
    pub fn change_wallpaper(&mut self) {
        self.wall.look();
    }

    pub fn advance_wallpaper(&mut self) {
        let now = self.clock.now().into();
        self.wall.advance(now);
        self.mantle.advance(now);
        if self.lock.alpha() == 0.0 {
            self.mantle.arrive();
            if !self.lock.is_on() && !self.lock.is_awaited() {
                self.mantle.let_go();
            }
        } else if self.lock.hides_everything() && !self.mantle.moving() {
            self.mantle.forget_pixels();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(name: &str) -> Option<Wallpaper> {
        Some(Wallpaper {
            from: name.into(),
            size: (1, 1),
            pixels: vec![0; 4],
        })
    }

    fn at(seconds: f32) -> Duration {
        Duration::from_secs_f32(100.0 + seconds)
    }

    #[test]
    fn a_change_waits_for_the_one_before_it() {
        let mut wall = Wall::new(channel::channel().0, || None);
        wall.change(None);
        assert!(!wall.moving());
        wall.change(paper("one"));
        wall.advance(at(0.0));
        wall.advance(at(WALLPAPER_SECONDS / 2.0));
        assert!((wall.share - 0.5).abs() < 0.01);
        wall.change(paper("two"));
        wall.change(paper("three"));
        assert_eq!(wall.shows(), Some(&"one".into()));
        assert!((wall.share - 0.5).abs() < 0.01);
        wall.advance(at(WALLPAPER_SECONDS * 1.01));
        assert_eq!((wall.shows(), wall.share), (Some(&"three".into()), 0.0));
        assert!(wall.before.is_some());
        wall.advance(at(9.0));
        assert_eq!(wall.share, 0.0);
        wall.advance(at(9.1 + WALLPAPER_SECONDS));
        assert!(!wall.moving() && wall.before.is_none());
        assert!(wall.now.as_ref().unwrap().pixels.borrow().is_none());
        wall.change(None);
        assert!(wall.moving() && wall.shows().is_none() && wall.before.is_some());
    }
}
