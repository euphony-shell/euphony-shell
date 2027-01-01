use euphony_ui::{
    style,
    theme::{self, Theme},
};

use crate::{motion::Slide, state::Euphony};

pub struct Themes {
    from: Theme,
    to: Theme,
    share: Slide,
}

impl Themes {
    pub fn new() -> Self {
        let theme = theme::load();
        theme::set(theme);
        let mut share = Slide::default();
        share.jump(1.0);
        Self {
            from: theme,
            to: theme,
            share,
        }
    }

    pub fn moving(&self) -> bool {
        !self.share.rests_at(1.0)
    }
}

impl Default for Themes {
    fn default() -> Self {
        Self::new()
    }
}

impl Euphony {
    pub fn change_theme(&mut self) {
        if self.wear_theme() {
            self.watchers.tell("theme\n");
        }
    }

    pub fn wear_theme(&mut self) -> bool {
        let to = theme::load();
        if to == self.themes.to {
            return false;
        }
        self.themes.from = theme::theme();
        self.themes.to = to;
        let share = &mut self.themes.share;
        share.wake(self.clock.now().into());
        share.shift(-share.value());
        self.redraw_all();
        true
    }

    pub fn change_style(&mut self) {
        let style = style::wear();
        if style == self.style {
            return;
        }
        if style.font != self.style.font {
            self.titles.write_with(style.font.as_ref());
            self.refresh_titles();
        }
        self.style = style;
        self.watchers.tell("style\n");
        self.redraw_all();
    }

    pub fn advance_theme(&mut self) {
        if !self.themes.moving() {
            return;
        }
        self.themes.share.advance(1.0, self.clock.now().into());
        let share = self.themes.share.value().clamp(0.0, 1.0) as f32;
        theme::set(theme::blend(self.themes.from, self.themes.to, share));
        self.gallery.repaint(!self.themes.moving());
        self.titles.repaint();
        self.refresh_titles();
    }
}
