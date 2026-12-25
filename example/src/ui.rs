use ::file_manager::Browser;
use maui::{Entity, Window, prelude::*};

#[derive(Default)]
pub struct AppView {
    browser: Option<Entity<Browser>>,
}
impl Render for AppView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.browser
            .get_or_insert_with(|| cx.new(|_| Browser::default()))
            .clone()
    }
}
