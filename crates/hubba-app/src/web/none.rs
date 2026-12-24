//! No web view on this system yet.

use hubba_core::egui;
use hubba_core::web_page::Problem;

use super::{Event, Look, Open, Place};

pub enum View {}

impl View {
    pub fn open(_: &egui::Context, _: &eframe::Frame, _: Open<'_>) -> Result<Self, Problem> {
        Err("hubba can't show web pages on this system yet."
            .to_owned()
            .into())
    }
    pub fn go(&mut self, _: &str) {
        match *self {}
    }
    pub fn look(&mut self, _: &Look) {
        match *self {}
    }
    pub fn place(&mut self, _: &Place) {
        match *self {}
    }
    pub fn hide(&mut self) {
        match *self {}
    }
    pub fn focus_hubba(&mut self) {
        match *self {}
    }
    pub fn events(&mut self) -> Vec<Event> {
        match *self {}
    }
}
