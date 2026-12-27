use rune::tok::{self, type_};
use rune::{Cx, El, col, text};

use crate::strings;

/// The empty screen: the app's name, in the middle of what the system bars and the camera leave.
pub(crate) fn view(_: &(), cx: &mut Cx<()>) -> El {
    let theme = tok::theme(true);
    let [top, right, bottom, left] = cx.safe_area();
    let name = text(strings::APP_NAME)
        .key("app-name")
        .font(type_::TITLE)
        .color(theme.text);
    col()
        .w_full()
        .h_full()
        .pt(top)
        .pr(right)
        .pb(bottom)
        .pl(left)
        .center()
        .fill(theme.bg)
        .child(name)
}
