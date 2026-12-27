//! What the screens that add games draw: one question at a time, in a column in the middle.

use rune::{El, Icon, ScrollSpec, Sequence, Tx, col, el, icon, row, text, text_input};

use super::{ADDRESS_FIELD, Add, Page, SignIn};
use crate::games::{Adding, Look};
use crate::home::State;
use crate::server::Step;
use crate::strings;
use crate::theme::{colour, icon as icons, motion, size, type_};
use crate::view::{bar, icon_button};

pub(crate) fn add(s: &State, add: &Add, bottom: f32) -> El {
    let look = s.games.as_ref().map(|games| games.look());
    let look = look.unwrap_or_default();
    let (name, page) = match &add.page {
        Page::Choice => ("choice", choice(&look)),
        Page::Files => files(look.adding.unwrap_or_default()),
        Page::Server(sign_in) => server(s, sign_in),
    };
    let wrong = add.wrong.map(|wrong| {
        el().key("wrong")
            .w_full()
            .mt(size::CARD_PADDING)
            .transition(motion::rise())
            .child(line(wrong, colour::text()))
    });
    // Under the address and its button, over the keyboard.
    let page = col()
        // Another key for each question: one leaves, the next one comes.
        .key(name)
        .w_full()
        .transition(motion::rise())
        .child(page)
        .children(wrong);
    let page = match &add.page {
        Page::Server(sign_in) if sign_in.may_be_plain => page.child(
            button("try-plain", strings::TRY_NOT_PRIVATE, Tone::Second)
                .mt(size::CARD_PADDING)
                .on_press(|s: &mut State, tx: &mut Tx| s.look_for_plain_server(tx)),
        ),
        _ => page,
    };
    let back = icon_button("back", strings::BACK, &icons::BACK)
        .on_press(|s: &mut State, tx: &mut Tx| s.back_from_add(tx));
    let title = text(strings::ADD_GAME)
        .font(type_::SHELF)
        .color(colour::text());
    col()
        .key("add-screen")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .transition(motion::fade())
        // Android's back is Escape too.
        .on_escape(|s: &mut State, tx: &mut Tx| s.back_from_add(tx))
        .child(
            bar().pl(size::MARGIN - size::BAR_TOP).child(
                row()
                    .items_center()
                    .gap(size::PILL_EDGE)
                    .child(back)
                    .child(title),
            ),
        )
        .child(
            col()
                .key("add-page")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(
                    col().w_full().items_center().child(
                        col()
                            .w_full()
                            .max_w(size::PAGE)
                            .px(size::MARGIN)
                            .pt(size::BUTTON_GAP)
                            .pb(bottom)
                            .child(page),
                    ),
                ),
        )
}

enum Tone {
    Main,
    Second,
}

fn button(key: &'static str, name: &'static str, tone: Tone) -> El {
    let (fill, pressed, ink) = match tone {
        Tone::Main => (
            colour::accent(),
            colour::accent_pressed(),
            colour::on_accent(),
        ),
        Tone::Second => (colour::raised(), colour::raised_pressed(), colour::text()),
    };
    row()
        .key(key)
        .role("button")
        .label(name)
        .focusable(true)
        .w_full()
        .h(size::BUTTON)
        .radius(size::BUTTON / 2.0)
        .center()
        .fill(fill)
        .press_fill(pressed)
        .press_scale(motion::PRESSED)
        .child(text(name).font(type_::BUTTON).color(ink))
}

fn title(words: &str) -> El {
    text(words)
        .w_full()
        .font(type_::TITLE)
        .color(colour::text())
        .wrap()
}

fn line(words: &str, ink: rune::Color) -> El {
    text(words).w_full().font(type_::BODY).color(ink).wrap()
}

fn choice(look: &Look) -> El {
    let one = |key: &'static str, drawing: &'static Icon, name: &'static str, words: &str| {
        row()
            .key(key)
            .role("button")
            .label(name)
            .focusable(true)
            .w_full()
            .h(size::CHOICE)
            .px(size::CARD_PADDING)
            .gap(size::CARD_PADDING)
            .radius(size::CARD_RADIUS)
            .items_center()
            .fill(colour::card())
            .hover_fill(colour::raised())
            .press_fill(colour::raised())
            .press_scale(motion::PRESSED)
            .child(
                el().size(size::TOUCH, size::TOUCH)
                    .radius(size::TOUCH / 2.0)
                    .center()
                    .fill(colour::raised())
                    .child(icon(drawing, size::ICON).color(colour::accent())),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(
                        text(name)
                            .font(type_::SHELF)
                            .color(colour::text())
                            .truncate(),
                    )
                    .child(
                        text(words)
                            .font(type_::BODY)
                            .color(colour::dim())
                            .truncate(),
                    ),
            )
    };
    let server = match &look.address {
        Some(address) => strings::signed_in_to(address),
        None => strings::FROM_SERVER_TEXT.to_owned(),
    };
    col()
        .w_full()
        .gap(size::COVER_GAP)
        .child(
            one(
                "from-device",
                &icons::DEVICE,
                strings::FROM_DEVICE,
                strings::FROM_DEVICE_TEXT,
            )
            .on_press(|s: &mut State, tx: &mut Tx| s.pick_files(tx)),
        )
        .child(
            one("from-server", &icons::SERVER, strings::FROM_SERVER, &server)
                .on_press(|s: &mut State, tx: &mut Tx| s.open_server(tx)),
        )
}

fn files(adding: Adding) -> (&'static str, El) {
    if adding.ended && !adding.refused.is_empty() {
        let refused = adding.refused.iter().enumerate().map(|(i, (name, why))| {
            col()
                .key(format!("refused-{i}"))
                .w_full()
                .child(
                    text(name)
                        .w_full()
                        .font(type_::COUNT)
                        .color(colour::text())
                        .truncate(),
                )
                .child(line(&strings::not_added(why), colour::dim()))
        });
        let page = col()
            .w_full()
            .child(title(strings::REFUSED_FILES))
            .child(line(&strings::added(adding.added), colour::dim()).mt(4.0))
            .child(
                col()
                    .w_full()
                    .mt(size::CARD_PADDING)
                    .gap(size::COVER_GAP)
                    .children(refused),
            )
            .child(
                button("files-done", strings::DONE, Tone::Main)
                    .mt(size::MARGIN)
                    .on_press(|s: &mut State| s.close_files()),
            );
        return ("refused", page);
    }
    let page = col()
        .w_full()
        .child(title(&strings::adding(adding.at.max(1), adding.count)))
        .child(
            text(&adding.name)
                .key("adding-name")
                .w_full()
                .mt(4.0)
                .font(type_::BODY)
                .color(colour::dim())
                .truncate(),
        )
        .child(
            progress(
                f32::from(adding.percent.unwrap_or(0)) / 100.0,
                colour::raised(),
            )
            .mt(size::CARD_PADDING),
        );
    ("adding", page)
}

/// A bar as wide as what holds it.
pub(crate) fn progress(part: f32, track: rune::Color) -> El {
    let part = part.clamp(0.0, 1.0);
    row()
        .key("progress")
        .w_full()
        .h(size::PROGRESS)
        .radius(size::PROGRESS / 2.0)
        .fill(track)
        .child(
            el().key("done")
                .grow(part)
                .h(size::PROGRESS)
                .radius(size::PROGRESS / 2.0)
                .fill(colour::accent())
                .motion(motion::MOVE),
        )
        .child(el().grow(1.0 - part))
}

fn server(s: &State, sign_in: &SignIn) -> (&'static str, El) {
    let step = sign_in.attempt.as_ref().map(|attempt| attempt.step());
    match step {
        None | Some(Step::Failed(_)) => ("address", address(s, false)),
        Some(Step::Looking) => ("address", address(s, true)),
        Some(Step::NotPrivate) => ("not-private", not_private()),
        Some(Step::Code { code, page, silent }) => {
            ("code", confirm(&code, &page, silent, sign_in.no_browser))
        }
        Some(Step::Denied) => ("denied", over(strings::DENIED)),
        Some(Step::Expired) => ("expired", over(strings::EXPIRED)),
        // The home takes its place at the next image.
        Some(Step::Accepted) => ("accepted", col()),
    }
}

fn address(s: &State, is_looking: bool) -> El {
    let field = row()
        .w_full()
        .h(size::BUTTON)
        .mt(size::CARD_PADDING)
        .px(size::MARGIN)
        .radius(size::BUTTON / 2.0)
        .items_center()
        .fill(colour::raised())
        .child(
            text_input(&s.address, type_::INPUT)
                .key(ADDRESS_FIELD)
                .label(strings::ADDRESS_TITLE)
                .grow(1.0)
                .color(colour::text())
                .spellcheck(false)
                .placeholder(strings::ADDRESS_HINT, colour::dim())
                .on_edit(|s: &mut State| &mut s.address)
                .on_submit(|s: &mut State, tx: &mut Tx| s.look_for_server(tx)),
        );
    let go = if is_looking {
        el().key("looking")
            .w_full()
            .h(size::BUTTON)
            .mt(size::COVER_GAP)
            .center()
            .transition(motion::fade())
            .child(awaited(strings::LOOKING))
    } else {
        button("find-server", strings::CONTINUE, Tone::Main)
            .mt(size::COVER_GAP)
            .on_press(|s: &mut State, tx: &mut Tx| s.look_for_server(tx))
    };
    col()
        .w_full()
        .child(title(strings::ADDRESS_TITLE))
        .child(line(strings::ADDRESS_TEXT, colour::dim()).mt(4.0))
        .child(field)
        .child(go)
}

/// Words that breathe while something is awaited.
fn awaited(words: &'static str) -> El {
    text(words)
        .key("awaited")
        .font(type_::BODY)
        .color(colour::dim())
        .sequence(Sequence::new(motion::BREATHES).repeating())
}

fn not_private() -> El {
    col()
        .w_full()
        .child(title(strings::NOT_PRIVATE_TITLE))
        .child(line(strings::NOT_PRIVATE_TEXT, colour::dim()).mt(4.0))
        .child(
            button("go-on", strings::GO_ON, Tone::Main)
                .mt(size::MARGIN)
                .on_press(|s: &mut State| s.accept_not_private()),
        )
        .child(
            button("change-address", strings::CHANGE_ADDRESS, Tone::Second)
                .mt(size::COVER_GAP)
                .on_press(|s: &mut State, tx: &mut Tx| s.back_from_add(tx)),
        )
}

fn confirm(code: &str, page: &str, silent: bool, no_browser: bool) -> El {
    let to_open = page.to_owned();
    let waiting = if silent {
        strings::STILL_TRYING
    } else {
        strings::WAITING
    };
    let mut content = col()
        .w_full()
        .child(title(strings::CODE_TITLE))
        .child(
            text(code)
                .key("user-code")
                .w_full()
                .mt(size::BUTTON_GAP)
                .font(type_::CODE)
                .color(colour::accent())
                .selectable(true),
        )
        .child(line(strings::CODE_TEXT, colour::dim()).mt(4.0))
        .child(
            button("open-page", strings::OPEN_PAGE, Tone::Main)
                .mt(size::MARGIN)
                .on_press(move |s: &mut State, tx: &mut Tx| s.open_code_page(&to_open, tx)),
        );
    if no_browser {
        content = content.child(
            el().key("no-browser")
                .w_full()
                .mt(size::COVER_GAP)
                .transition(motion::rise())
                .child(line(&strings::no_browser(page), colour::text())),
        );
    }
    content.child(
        el().w_full()
            .mt(size::CARD_PADDING)
            .center()
            .child(awaited(waiting)),
    )
}

/// The code can no longer be confirmed.
fn over(why: &'static str) -> El {
    col().w_full().child(title(why)).child(
        button("new-code", strings::NEW_CODE, Tone::Main)
            .mt(size::MARGIN)
            .on_press(|s: &mut State, tx: &mut Tx| s.look_for_server(tx)),
    )
}
