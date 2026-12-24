use std::io;

use crate::{
    config::{DEFAULT_FAVORITES, FAVORITES_FILE},
    lists,
};

pub fn load() -> Vec<String> {
    lists::read(FAVORITES_FILE).unwrap_or_else(|| DEFAULT_FAVORITES.map(String::from).to_vec())
}

pub fn save(favorites: &[String]) -> io::Result<()> {
    lists::write(FAVORITES_FILE, favorites)
}
