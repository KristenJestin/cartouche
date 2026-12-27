//! The pictures of the entries, read as they are seen: a list of hundreds opens at once.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use cartouche_core::{EntryId, Timeline};
use cartouche_emu::Picture;
use rune::{Pixels, Waker};

/// What they may take in memory.
const MOST_BYTES: usize = 48 << 20;
/// Those asked for before were scrolled past.
const MOST_AWAITED: usize = 64;

#[derive(Default)]
struct Desk {
    /// The last one asked for is on the screen: it is read first.
    asked: Vec<EntryId>,
    read: Vec<(EntryId, Option<Picture>)>,
    ended: bool,
}

#[derive(Default)]
struct Shared {
    desk: Mutex<Desk>,
    told: Condvar,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

enum Kept {
    Reading,
    /// It has no picture, or one that cannot be read.
    None,
    Read {
        pixels: Pixels,
        bytes: usize,
        seen: u64,
    },
}

pub(crate) struct Pictures {
    shared: Arc<Shared>,
    // The view asks for them and only has `&State`.
    kept: RefCell<HashMap<EntryId, Kept>>,
    /// Counts the requests: the one seen the longest ago goes first.
    seen: Cell<u64>,
}

impl Pictures {
    pub(crate) fn new(timeline: Timeline, waker: Waker) -> Pictures {
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        // Without it the list has no pictures, and all the rest.
        let _ = std::thread::Builder::new()
            .name("pictures".into())
            .spawn(move || read(&theirs, &timeline, &waker));
        Pictures {
            shared,
            kept: RefCell::default(),
            seen: Cell::new(0),
        }
    }

    /// The picture of an entry, or `None` while there is none. The first request reads it.
    pub(crate) fn get(&self, id: &EntryId) -> Option<Pixels> {
        let now = self.seen.get() + 1;
        self.seen.set(now);
        let mut kept = self.kept.borrow_mut();
        match kept.get_mut(id) {
            Some(Kept::Read { pixels, seen, .. }) => {
                *seen = now;
                return Some(pixels.clone());
            }
            Some(Kept::Reading | Kept::None) => return None,
            None => {}
        }
        kept.insert(id.clone(), Kept::Reading);
        let mut desk = self.shared.desk();
        desk.asked.push(id.clone());
        if desk.asked.len() > MOST_AWAITED {
            kept.remove(&desk.asked.remove(0));
        }
        self.shared.told.notify_one();
        None
    }

    /// Takes what was read. Called at each image; returns whether the view changed.
    pub(crate) fn advance(&self) -> bool {
        let read = std::mem::take(&mut self.shared.desk().read);
        if read.is_empty() {
            return false;
        }
        let mut kept = self.kept.borrow_mut();
        for (id, picture) in read {
            let picture = picture.map_or(Kept::None, |picture| Kept::Read {
                bytes: picture.rgba.len(),
                pixels: Pixels::from_rgba(picture.width, picture.height, picture.rgba),
                seen: self.seen.get(),
            });
            kept.insert(id, picture);
        }
        let mut all: Vec<(u64, usize, EntryId)> = kept
            .iter()
            .filter_map(|(id, kept)| match kept {
                Kept::Read { bytes, seen, .. } => Some((*seen, *bytes, id.clone())),
                _ => None,
            })
            .collect();
        let mut bytes: usize = all.iter().map(|(_, bytes, _)| bytes).sum();
        all.sort_unstable_by_key(|(seen, ..)| *seen);
        for (_, size, id) in all {
            if bytes <= MOST_BYTES {
                break;
            }
            bytes -= size;
            kept.remove(&id);
        }
        true
    }

    /// Nothing is being read.
    pub(crate) fn is_settled(&self) -> bool {
        let kept = self.kept.borrow();
        !kept.values().any(|kept| matches!(kept, Kept::Reading))
    }

    /// How many were asked for since the list opened.
    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.kept.borrow().len()
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.shared.desk().ended = true;
        self.shared.told.notify_one();
    }
}

fn read(shared: &Shared, timeline: &Timeline, waker: &Waker) {
    loop {
        let waits = |desk: &mut Desk| desk.asked.is_empty() && !desk.ended;
        let desk = shared.told.wait_while(shared.desk(), waits);
        let mut desk = desk.unwrap_or_else(PoisonError::into_inner);
        if desk.ended {
            return;
        }
        let Some(id) = desk.asked.pop() else {
            continue;
        };
        drop(desk);
        // Of a DS game, the top screen.
        let picture = timeline.picture(&id).ok();
        let picture = picture.and_then(|screens| screens.into_iter().next());
        shared.desk().read.push((id, picture));
        waker();
    }
}
