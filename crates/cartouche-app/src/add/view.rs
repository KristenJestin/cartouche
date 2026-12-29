//! What the screens that add games draw: one question at a time.

use rune::{El, Sequence, Tx, col, el, row, text, text_input};

use super::{ADDRESS_FIELD, Add, Page, SignIn};
use crate::brush::{Brush, Button};
use crate::games::{Adding, Look};
use crate::home::State;
use crate::looks::Subject;
use crate::pages::{Window, edged, steps};
use crate::palette::SlabColours;
use crate::server::Step;
use crate::sprites::Mark;
use crate::stage::{Scene, Stage, Subjects};
use crate::strings;
use crate::theme::{colour, motion, type_};

pub(crate) fn add(s: &State, add: &Add, window: &Window, brush: Brush) -> El {
    let stage = Stage { window, brush };
    let look = s.games.as_ref().map(|games| games.look());
    let look = look.unwrap_or_default();
    let (name, page) = match &add.page {
        Page::Choice => ("choice", choice(&look, &stage)),
        Page::Files => files(look.adding.unwrap_or_default(), &stage),
        Page::Server(sign_in) => server(s, sign_in, &stage),
    };
    let wrong = add.wrong.map(|wrong| {
        el().key("wrong")
            .w_full()
            .mt(14.0)
            .transition(motion::rise())
            .child(stage.line(wrong, colour::warning()))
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
        Page::Server(sign_in) if sign_in.may_be_plain => {
            let plain = Button {
                mark: None,
                ..Button::new(
                    "try-plain",
                    Mark::Server,
                    strings::TRY_NOT_PRIVATE,
                    State::look_for_plain_server,
                )
            };
            page.child(stage.buttons(vec![plain], stage.words()).mt(14.0))
        }
        _ => page,
    };
    // A page with a question of its own has it as its title.
    let is_choice = matches!(add.page, Page::Choice);
    let title = if is_choice && stage.is_upright() {
        Some(stage.title(strings::ADD_GAME))
    } else if is_choice {
        None
    } else {
        Some(
            text(strings::ADD_GAME)
                .font(stage.brush.words())
                .color(colour::words_dim()),
        )
    };
    let head = stage.head(State::back_from_add, title, None, stage.words());
    let app = Subjects::Game(Subject::default());
    stage
        .scene(
            s,
            Scene {
                key: "add-screen",
                head: Some(head),
                upright: is_choice.then(|| app.clone()),
                beside: app,
                needs: 2.0 * CHOICE * stage.brush.grid.dot + 30.0,
                words: page,
                logo: None,
            },
        )
        // Android's back is Escape too.
        .on_escape(|s: &mut State, tx: &mut Tx| s.back_from_add(tx))
}

/// How high a way to add a game is, in squares: its name, two lines under it.
const CHOICE: f32 = 58.0;

fn choice(look: &Look, stage: &Stage) -> El {
    let server = match &look.address {
        Some(address) => strings::signed_in_to(address),
        None => strings::FROM_SERVER_TEXT.to_owned(),
    };
    let grid = stage.brush.grid;
    let size = (grid.dots(stage.words()), CHOICE * grid.dot);
    let one = |button: Button, under: String| {
        let button = Button {
            under: Some(under),
            ..button
        };
        stage.brush.button(button, size, (0.0, 0.0))
    };
    let device = Button::new(
        "from-device",
        Mark::Device,
        strings::FROM_DEVICE,
        State::pick_files,
    );
    let from_server = Button::new(
        "from-server",
        Mark::Server,
        strings::FROM_SERVER,
        State::open_server,
    );
    let page = col().w_full().gap(10.0);
    let page = if stage.is_upright() {
        page
    } else {
        page.child(stage.title(strings::ADD_GAME).mb(4.0))
    };
    page.child(one(device.main(), strings::FROM_DEVICE_TEXT.into()))
        .child(one(from_server, server))
}

fn files(adding: Adding, stage: &Stage) -> (&'static str, El) {
    if adding.ended && !adding.refused.is_empty() {
        let refused = adding.refused.iter().enumerate().map(|(i, (name, why))| {
            col()
                .key(format!("refused-{i}"))
                .w_full()
                .child(
                    text(name)
                        .w_full()
                        .font(stage.brush.words())
                        .color(colour::words())
                        .truncate(),
                )
                .child(stage.line(strings::not_added(why), colour::words_dim()))
        });
        let done = Button::new(
            "files-done",
            Mark::Done,
            strings::DONE,
            |s: &mut State, _| {
                s.close_files();
            },
        );
        let page = col()
            .w_full()
            .child(stage.title(strings::REFUSED_FILES))
            .child(
                stage
                    .line(strings::added(adding.added), colour::words_dim())
                    .mt(4.0),
            )
            .child(col().w_full().mt(16.0).gap(12.0).children(refused))
            .child(stage.buttons(vec![done.main()], stage.words()).mt(20.0));
        return ("refused", page);
    }
    let percent = u64::from(adding.percent.unwrap_or(0));
    let page = col()
        .w_full()
        .child(stage.title(&strings::adding(adding.at.max(1), adding.count)))
        .child(
            text(&adding.name)
                .key("adding-name")
                .w_full()
                .mt(4.0)
                .font(stage.brush.words())
                .color(colour::words_dim())
                .truncate(),
        )
        .child(steps(percent, stage.words(), &stage.brush.palette, stage.window).mt(16.0));
    ("adding", page)
}

fn server(s: &State, sign_in: &SignIn, stage: &Stage) -> (&'static str, El) {
    let step = sign_in.attempt.as_ref().map(|attempt| attempt.step());
    match step {
        None | Some(Step::Failed(_)) => ("address", address(s, false, stage)),
        Some(Step::Looking) => ("address", address(s, true, stage)),
        Some(Step::NotPrivate) => ("not-private", not_private(stage)),
        Some(Step::Code { code, page, silent }) => (
            "code",
            confirm(&code, &page, silent, sign_in.no_browser, stage),
        ),
        Some(Step::Denied) => ("denied", over(strings::DENIED, stage)),
        Some(Step::Expired) => ("expired", over(strings::EXPIRED, stage)),
        // The home takes its place at the next image.
        Some(Step::Accepted) => ("accepted", col()),
    }
}

fn address(s: &State, is_looking: bool, stage: &Stage) -> El {
    let field = edged(stage.window, colour::rgb(SlabColours::neutral().base))
        .w_full()
        .h(52.0)
        .mt(14.0)
        .px(14.0)
        .items_center()
        .child(
            text_input(&s.address, stage.brush.words())
                .key(ADDRESS_FIELD)
                .label(strings::ADDRESS_TITLE)
                .grow(1.0)
                .color(colour::words())
                .spellcheck(false)
                .placeholder(strings::ADDRESS_HINT, colour::words_dim())
                .on_edit(|s: &mut State| &mut s.address)
                .on_submit(|s: &mut State, tx: &mut Tx| s.look_for_server(tx)),
        );
    let go = if is_looking {
        el().key("looking")
            .w_full()
            .h(52.0)
            .mt(12.0)
            .center()
            .transition(motion::fade())
            .child(awaited(strings::LOOKING, stage))
    } else {
        let find = Button::new(
            "find-server",
            Mark::Server,
            strings::CONTINUE,
            State::look_for_server,
        );
        stage.buttons(vec![find.main()], stage.words()).mt(12.0)
    };
    col()
        .w_full()
        .child(stage.title(strings::ADDRESS_TITLE))
        .child(
            stage
                .line(strings::ADDRESS_TEXT, colour::words_dim())
                .mt(4.0),
        )
        .child(field)
        .child(go)
}

/// Words that breathe while something is awaited.
fn awaited(words: &'static str, stage: &Stage) -> El {
    text(words)
        .key("awaited")
        .font(stage.brush.words())
        .color(colour::words_dim())
        .sequence(Sequence::new(motion::BREATHES).repeating())
}

fn not_private(stage: &Stage) -> El {
    let on = Button::new("go-on", Mark::Play, strings::GO_ON, |s: &mut State, _| {
        s.accept_not_private();
    });
    let change = Button::new(
        "change-address",
        Mark::Back,
        strings::CHANGE_ADDRESS,
        State::back_from_add,
    );
    col()
        .w_full()
        .child(stage.title(strings::NOT_PRIVATE_TITLE))
        .child(
            stage
                .line(strings::NOT_PRIVATE_TEXT, colour::words_dim())
                .mt(4.0),
        )
        .child(
            stage
                .buttons(vec![on.main(), change], stage.words())
                .mt(20.0),
        )
}

fn confirm(code: &str, page: &str, silent: bool, no_browser: bool, stage: &Stage) -> El {
    let to_open = page.to_owned();
    let waiting = if silent {
        strings::STILL_TRYING
    } else {
        strings::WAITING
    };
    let open = Button::new(
        "open-page",
        Mark::Export,
        strings::OPEN_PAGE,
        move |s, tx| {
            s.open_code_page(&to_open, tx);
        },
    );
    let scale = stage.window.layout.scale;
    // As large as it goes on one line: it is compared with the one of another screen.
    let fits = |size: &f32| {
        rune::text::measure(code, &[], type_::name(*size, scale), None).0 <= stage.words()
    };
    let size = [93.0, 75.0, 62.0, 50.0].into_iter().find(fits);
    let mut content = col()
        .w_full()
        .child(
            text(strings::CODE_TITLE)
                .font(type_::head(stage.window.layout.scale))
                .color(colour::words()),
        )
        .child(
            text(code)
                .key("user-code")
                .w_full()
                .my(10.0)
                .font(type_::name(size.unwrap_or(37.0), scale))
                .color(colour::rgb(stage.brush.palette.ink))
                .selectable(true),
        )
        .child(stage.line(strings::CODE_TEXT, colour::words_dim()))
        .child(stage.buttons(vec![open.main()], stage.words()).mt(20.0));
    if no_browser {
        content = content.child(
            el().key("no-browser")
                .w_full()
                .mt(12.0)
                .transition(motion::rise())
                .child(stage.line(strings::no_browser(page), colour::words())),
        );
    }
    content.child(row().w_full().mt(16.0).child(awaited(waiting, stage)))
}

/// The code can no longer be confirmed.
fn over(why: &'static str, stage: &Stage) -> El {
    let again = Button::new(
        "new-code",
        Mark::Restart,
        strings::NEW_CODE,
        State::look_for_server,
    );
    col()
        .w_full()
        .child(stage.title(why))
        .child(stage.buttons(vec![again.main()], stage.words()).mt(20.0))
}
