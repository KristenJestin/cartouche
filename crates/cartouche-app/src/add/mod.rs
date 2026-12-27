//! The screens that add games: files picked on the device, or the player's server.

pub(crate) mod view;

use rune::{FileDialogOptions, FileHandle, FileHandlesResult, TextEdit, Tx};

use crate::home::{Screen, State};
use crate::server::{Attempt, Step};
use crate::strings;

pub(crate) const ADDRESS_FIELD: &str = "address-field";
/// What a picker offers, and what can be dropped on the window.
pub(crate) const EXTENSIONS: [&str; 3] = ["gba", "nds", "zip"];

pub(crate) struct Add {
    pub page: Page,
    /// Said on the page, until the player does something else.
    pub wrong: Option<&'static str>,
}

pub(crate) enum Page {
    Choice,
    /// The files on their way, then those that were refused.
    Files,
    Server(SignIn),
}

#[derive(Default)]
pub(crate) struct SignIn {
    /// The one that runs. Without it the player is typing the address.
    pub attempt: Option<Attempt>,
    /// The address has no `https://`, and nothing private answers there.
    pub may_be_plain: bool,
    pub no_browser: bool,
    /// Opened from the home, where going back leads.
    from_home: bool,
}

impl Add {
    fn new(page: Page) -> Self {
        Add { page, wrong: None }
    }
}

impl State {
    pub(crate) fn open_add(&mut self, tx: &mut Tx) {
        let Some(games) = &self.games else {
            return;
        };
        let page = if games.look().adding.is_some() {
            Page::Files
        } else {
            Page::Choice
        };
        self.notice = None;
        self.screen = Screen::Add(Add::new(page));
        tx.blur();
    }

    fn on_add(&mut self) -> Option<&mut Add> {
        match &mut self.screen {
            Screen::Add(add) => Some(add),
            _ => None,
        }
    }

    fn signing_in(&mut self) -> Option<&mut SignIn> {
        match &mut self.on_add()?.page {
            Page::Server(sign_in) => Some(sign_in),
            _ => None,
        }
    }

    /// One step back. Leaving a sign-in forgets it.
    pub(crate) fn back_from_add(&mut self, tx: &mut Tx) {
        let Some(add) = self.on_add() else {
            return;
        };
        add.wrong = None;
        match &mut add.page {
            Page::Server(sign_in) if sign_in.attempt.is_some() => {
                *sign_in = SignIn {
                    from_home: sign_in.from_home,
                    ..SignIn::default()
                };
                tx.focus_when_shown(ADDRESS_FIELD, false);
            }
            Page::Server(sign_in) if !sign_in.from_home => {
                add.page = Page::Choice;
                tx.blur();
            }
            Page::Files => self.close_files(),
            _ => self.screen = Screen::Home,
        }
    }

    // Files.

    pub(crate) fn pick_files(&mut self, tx: &mut Tx) {
        let extensions = EXTENSIONS.map(str::to_owned).to_vec();
        let options = FileDialogOptions {
            title: strings::PICK_TITLE.into(),
            filters: vec![(strings::PICK_FILTER.into(), extensions)],
            ..FileDialogOptions::default()
        };
        tx.pick_files(options, |s: &mut State, picked: FileHandlesResult, _| {
            match picked {
                Ok(Some(files)) => s.add_files(files),
                // The player changed their mind.
                Ok(None) => {}
                Err(_) => {
                    if let Some(add) = s.on_add() {
                        add.wrong = Some(strings::NO_PICKER);
                    }
                }
            }
        });
    }

    pub(crate) fn add_files(&mut self, files: Vec<FileHandle>) {
        if let (Some(games), false) = (&self.games, files.is_empty()) {
            games.add(files);
            self.is_dropping = false;
            self.screen = Screen::Add(Add::new(Page::Files));
        }
    }

    /// The copies go on; what was refused has been read.
    pub(crate) fn close_files(&mut self) {
        if let Some(games) = &self.games {
            games.added_is_read();
        }
        self.screen = Screen::Home;
    }

    /// Says what became of the files, on the home unless some were refused under the player's eyes.
    fn poll_files(&mut self, tx: &mut Tx) {
        let Some(games) = self.games.clone() else {
            return;
        };
        let Some(adding) = games.look().adding.filter(|adding| adding.ended) else {
            return;
        };
        let on_files = matches!(&self.screen, Screen::Add(add) if matches!(add.page, Page::Files));
        if on_files && !adding.refused.is_empty() {
            return;
        }
        games.added_is_read();
        if on_files {
            self.screen = Screen::Home;
        }
        if adding.refused.is_empty() {
            self.say(strings::added(adding.added), tx);
        } else {
            let refused = adding.refused.len();
            self.say(strings::added_and_refused(adding.added, refused), tx);
        }
    }

    // The server.

    pub(crate) fn open_server(&mut self, tx: &mut Tx) {
        let known = self.games.as_ref().and_then(|games| games.look().address);
        self.address = TextEdit::new(known.unwrap_or_default());
        self.screen = Screen::Add(Add::new(Page::Server(SignIn::default())));
        tx.focus_when_shown(ADDRESS_FIELD, false);
    }

    /// The server signed the player out: its address is known, so a code is asked at once.
    pub(crate) fn sign_in_again(&mut self, tx: &mut Tx) {
        self.open_server(tx);
        if let Some(sign_in) = self.signing_in() {
            sign_in.from_home = true;
        }
        if !self.address.text.is_empty() {
            self.look_for_server(tx);
        }
    }

    /// Looks for the server at the address typed, and asks it for a code. The same again for a new
    /// code.
    pub(crate) fn look_for_server(&mut self, tx: &mut Tx) {
        let typed = self.address.text.trim().to_owned();
        let (Some(games), Some(waker)) = (self.games.clone(), self.waker.clone()) else {
            return;
        };
        let Some(add) = self.on_add() else {
            return;
        };
        let Page::Server(sign_in) = &mut add.page else {
            return;
        };
        if typed.is_empty() {
            add.wrong = Some(strings::NO_ADDRESS);
            return;
        }
        add.wrong = None;
        *sign_in = SignIn {
            attempt: Some(games.sign_in(typed, waker)),
            from_home: sign_in.from_home,
            ..SignIn::default()
        };
        // Puts the keyboard of a phone away.
        tx.blur();
    }

    /// The player accepts to look for a server without encryption: it is still said before any
    /// sign-in.
    pub(crate) fn look_for_plain_server(&mut self, tx: &mut Tx) {
        let typed = format!("http://{}", self.address.text.trim());
        self.address = TextEdit::new(typed);
        self.look_for_server(tx);
    }

    pub(crate) fn accept_not_private(&mut self) {
        if let Some(attempt) = self
            .signing_in()
            .and_then(|sign_in| sign_in.attempt.as_ref())
        {
            attempt.go_on();
        }
    }

    pub(crate) fn open_code_page(&mut self, page: &str, tx: &mut Tx) {
        // The page's address says where the server is: Rune must not log it.
        let asked = tx.open_url_redacted_then(page, |s: &mut State, opened, _| {
            if let Some(sign_in) = s.signing_in() {
                sign_in.no_browser = opened.is_err();
            }
        });
        if let (Err(_), Some(sign_in)) = (asked, self.signing_in()) {
            sign_in.no_browser = true;
        }
    }

    pub(crate) fn poll_add(&mut self, tx: &mut Tx) -> bool {
        self.poll_files(tx);
        let typed = self.address.text.contains("://");
        let Some(sign_in) = self.signing_in() else {
            return false;
        };
        let Some(attempt) = &sign_in.attempt else {
            return false;
        };
        if !attempt.take_changed() {
            return false;
        }
        match attempt.step() {
            Step::Accepted => {
                if let (Some(accepted), Some(games)) = (attempt.take(), &self.games) {
                    games.signed_in(accepted);
                }
                self.screen = Screen::Home;
                self.say(strings::SIGNED_IN, tx);
            }
            Step::Failed(why) => {
                sign_in.attempt = None;
                sign_in.may_be_plain = !typed;
                if let Some(add) = self.on_add() {
                    add.wrong = Some(strings::no_server(&why));
                }
                tx.focus_when_shown(ADDRESS_FIELD, false);
            }
            _ => {}
        }
        true
    }

    // Android may stop the app while the player confirms the code in their browser. The code is
    // lost with it: only the address comes back, kept by the system with its own state of the app.

    pub(crate) fn to_find_again(&self) -> Vec<u8> {
        match &self.screen {
            Screen::Add(add) if matches!(add.page, Page::Server(_)) => {
                self.address.text.as_bytes().to_vec()
            }
            _ => Vec::new(),
        }
    }

    pub(crate) fn find_again(&mut self, saved: &[u8]) {
        if let (Ok(address), true) = (std::str::from_utf8(saved), self.games.is_some()) {
            self.address = TextEdit::new(address);
            self.screen = Screen::Add(Add {
                page: Page::Server(SignIn::default()),
                wrong: Some(strings::CLOSED_MEANWHILE),
            });
        }
    }
}
