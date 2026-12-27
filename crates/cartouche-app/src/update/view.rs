use rune::tok::{Theme, type_};
use rune::{El, col, el, row, text};

use super::{Step, Updates};
use crate::strings;

/// The line about the updates, and the "Get the betas" switch under it. Plain on purpose: the home
/// screen dresses it.
pub fn view<S: 'static>(updates: &Updates, theme: &Theme) -> El {
    let button = |key: &'static str, label: String| {
        el().key(key)
            .h(48.0)
            .px(16.0)
            .center()
            .radius(8.0)
            .fill(theme.control_off)
            .child(text(label).font(type_::LABEL).color(theme.text))
    };
    let install = |label: &str| {
        let updates = updates.clone();
        button("update-install", label.to_owned()).on_press(move |_: &mut S| updates.install())
    };
    let (line, action) = match updates.step() {
        Step::UpToDate => (None, None),
        Step::Offered(version) => (
            Some(strings::update_offered(version)),
            Some(install(strings::UPDATE_INSTALL)),
        ),
        Step::Downloading(_, percent) => (Some(strings::update_downloading(percent)), None),
        Step::Installing(version) => (Some(strings::update_installing(version)), None),
        Step::Failed(version) => (
            Some(strings::update_failed(version)),
            Some(install(strings::UPDATE_RETRY)),
        ),
    };
    let betas = updates.betas();
    let switch = {
        let updates = updates.clone();
        button("update-betas", strings::get_the_betas(betas).to_owned())
            .on_press(move |_: &mut S| updates.set_betas(!betas))
    };
    let line = line.map(|line| {
        text(line)
            .key("update-line")
            .font(type_::BODY)
            .color(theme.text)
    });
    col()
        .gap(12.0)
        .center()
        .children(line.map(|line| row().gap(12.0).center().child(line).children(action)))
        .child(switch)
}
