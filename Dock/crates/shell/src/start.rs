//! LumaDeck never intervenes in the native Start menu.
#[derive(Default)]
pub struct Theirs;
impl Theirs {
    pub fn opened(&mut self) {}
    pub fn closed(&mut self) {}
}
impl crate::app::App {
    pub fn replace_start(&mut self) {}
}
