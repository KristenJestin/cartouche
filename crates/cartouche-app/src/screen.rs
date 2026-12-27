use rune::tok::{self, type_};
use rune::{Cx, El, col, text};

use crate::{State, strings, update};

/// The empty screen: the app's name, in the middle of what the system bars and the camera leave,
/// and the updates under it where the app has them.
pub(crate) fn view(state: &State, cx: &mut Cx<State>) -> El {
    let theme = tok::theme(true);
    let [top, right, bottom, left] = cx.safe_area();
    let name = text(strings::APP_NAME)
        .key("app-name")
        .font(type_::TITLE)
        .color(theme.text);
    let updates = state.updates.as_ref();
    col()
        .w_full()
        .h_full()
        .pt(top)
        .pr(right)
        .pb(bottom)
        .pl(left)
        .gap(24.0)
        .center()
        .fill(theme.bg)
        .child(name)
        .children(updates.map(|updates| update::view::<State>(updates, &theme)))
}
