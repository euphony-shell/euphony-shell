use super::{TILE_GAP, TILE_LEAST, TILE_NAME, TILE_RADIUS};
use crate::{book::PAD, desktop, form::Place};

pub(super) struct Grid {
    columns: usize,
    pub tile: (f32, f32),
}

impl Grid {
    pub fn new(room: f32) -> Self {
        let columns = (((room + TILE_GAP) / (TILE_LEAST + TILE_GAP)) as usize).max(1);
        let gaps = TILE_GAP * (columns - 1) as f32;
        let width = ((room - gaps) / columns as f32).floor();
        Self {
            columns,
            tile: (width, (width * desktop::SHAPE).round()),
        }
    }

    pub fn slot(&self, index: usize) -> (f32, f32) {
        let across = self.tile.0 + TILE_GAP;
        let down = self.tile.1 + TILE_NAME + TILE_GAP;
        let (column, row) = (index % self.columns, index / self.columns);
        (column as f32 * across, row as f32 * down)
    }

    pub fn height(&self, count: usize) -> f32 {
        match count {
            0 => 0.0,
            count => PAD + self.slot(count - 1).1 + self.tile.1 + TILE_NAME + 12.0,
        }
    }

    pub fn place(&self, (left, top): (f32, f32), (x, y): (f32, f32)) -> Place {
        let (width, height) = self.tile;
        let frame = [left + x, top + y, width, height];
        let reach = [left + x, top + y, width, height + TILE_NAME];
        Place::new(frame, TILE_RADIUS).reaching(reach)
    }
}
