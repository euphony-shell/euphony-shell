use cosmic_text::Weight;

use super::{INK, Spot, View, clear, ink, paced, unit};
use crate::{
    config::lock_motion::{PICK, SURE},
    power::Power,
    sheet::{Frame, Sheet},
    spring::Spring,
    text::Align,
    widgets::holds,
};

const POWERS: [Power; 2] = [Power::Restart, Power::ShutDown];
const PILL: (f32, f32, f32) = (118.0, 36.0, 28.0);
const EDGES: (f32, f32) = (64.0, 48.0);

pub(super) struct Porch {
    sessions: Vec<String>,
    chosen: usize,
    asked: Option<Power>,
    slid: Spring,
    warm: Vec<Spring>,
    heat: [Spring; 2],
    sure: [Spring; 2],
}

impl Porch {
    pub fn new(sessions: Vec<String>, chosen: usize) -> Self {
        let mut porch = Self {
            warm: sessions.iter().map(|_| Spring::default()).collect(),
            sessions,
            chosen,
            asked: None,
            slid: paced(PICK),
            heat: Default::default(),
            sure: [paced(SURE), paced(SURE)],
        };
        porch.slid.jump(chosen as f32);
        porch
    }

    pub fn chosen(&self) -> usize {
        self.chosen
    }

    pub fn choose(&mut self, index: usize) {
        self.chosen = index.min(self.sessions.len().saturating_sub(1));
        self.slid.set_target(self.chosen as f32);
    }

    pub fn choose_next(&mut self) {
        self.choose((self.chosen + 1) % self.sessions.len().max(1));
    }

    pub fn point(&mut self, spot: Option<Spot>) {
        for (index, warm) in self.warm.iter_mut().enumerate() {
            warm.set_target(f32::from(spot == Some(Spot::Session(index))));
        }
        for (heat, power) in self.heat.iter_mut().zip(POWERS) {
            heat.set_target(f32::from(spot == Some(Spot::Power(power))));
        }
        if self
            .asked
            .is_some_and(|asked| spot != Some(Spot::Power(asked)))
        {
            self.ask(None);
        }
    }

    fn ask(&mut self, asked: Option<Power>) {
        self.asked = asked;
        for (sure, power) in self.sure.iter_mut().zip(POWERS) {
            sure.set_target(f32::from(asked == Some(power)));
        }
    }

    pub fn press(&mut self, power: Power) -> bool {
        let sure = self.asked == Some(power);
        self.ask((!sure).then_some(power));
        sure
    }

    pub fn springs(&self) -> impl Iterator<Item = &Spring> {
        [&self.slid]
            .into_iter()
            .chain(&self.warm)
            .chain(&self.heat)
            .chain(&self.sure)
    }

    pub fn springs_mut(&mut self) -> impl Iterator<Item = &mut Spring> {
        [&mut self.slid]
            .into_iter()
            .chain(&mut self.warm)
            .chain(&mut self.heat)
            .chain(&mut self.sure)
    }

    fn sessions_frame(&self, view: &View) -> Frame {
        view.porch_frame(self.sessions.len(), false)
    }

    fn part([x, y, width, height]: Frame, count: usize, index: usize) -> Frame {
        let step = width / count.max(1) as f32;
        [x + step * index as f32, y, step, height]
    }

    pub fn spot_at(&self, view: &View, at: (f32, f32)) -> Option<Spot> {
        let count = self.sessions.len();
        let frame = self.sessions_frame(view);
        let mut sessions = 0..count;
        if let Some(index) = sessions.find(|index| holds(Self::part(frame, count, *index), at)) {
            return Some(Spot::Session(index));
        }
        let frame = view.porch_frame(POWERS.len(), true);
        let mut powers = POWERS.into_iter().enumerate();
        let found = powers.find(|(index, _)| holds(Self::part(frame, POWERS.len(), *index), at));
        found.map(|(_, power)| Spot::Power(power))
    }

    pub fn draw(&self, sheet: &mut Sheet, view: &View, glass: impl Fn(&mut Sheet, Frame, usize)) {
        let scale = view.unit;
        let gap = (PILL.1 - PILL.2) / 2.0 * scale;
        let pill = |[x, y, width, height]: Frame| {
            [x + gap, y + gap, width - gap * 2.0, height - gap * 2.0]
        };
        let round = PILL.2 / 2.0 * scale;
        let look = ink(13.0 * scale, Weight::SEMIBOLD, Align::Center);
        let room = (PILL.0 - 24.0) * scale;
        let middle = |[x, y, width, height]: Frame| (x + width / 2.0, y + height / 2.0);

        let count = self.sessions.len();
        if count > 0 {
            let frame = self.sessions_frame(view);
            glass(sheet, frame, 0);
            let [x, y, width, height] = Self::part(frame, count, 0);
            let mark = [x + width * self.slid.value, y, width, height];
            sheet.panel(pill(mark), round, INK, 0.2);
            for (index, (name, warm)) in self.sessions.iter().zip(&self.warm).enumerate() {
                let near = clear(1.0 - (index as f32 - self.slid.value).abs());
                let strength = 0.6 + 0.4 * near.max(unit(warm) * 0.5);
                let at = middle(Self::part(frame, count, index));
                sheet.text_within(name, at, look, room, strength);
            }
        }

        let frame = view.porch_frame(POWERS.len(), true);
        glass(sheet, frame, 1);
        for (index, power) in POWERS.into_iter().enumerate() {
            let part = Self::part(frame, POWERS.len(), index);
            let (heat, sure) = (unit(&self.heat[index]), clear(self.sure[index].value));
            sheet.panel(pill(part), round, INK, 0.12 * heat + 0.1 * sure);
            for (words, shown) in [
                (power.label(), 1.0 - sure * 2.0),
                (crate::power::SURE, sure * 2.0 - 1.0),
            ] {
                if shown > 0.0 {
                    let strength = (0.8 + 0.2 * heat) * shown;
                    sheet.text_within(words, middle(part), look, room, strength);
                }
            }
        }
    }
}

impl View {
    pub(super) fn porch_frame(&self, count: usize, right: bool) -> Frame {
        let width = PILL.0 * count as f32 * self.unit;
        let left = EDGES.0 * self.unit;
        [
            if right {
                self.size.0 - left - width
            } else {
                left
            },
            self.size.1 - (EDGES.1 + PILL.1) * self.unit,
            width,
            PILL.1 * self.unit,
        ]
    }
}
