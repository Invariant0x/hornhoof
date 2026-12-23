//! One holder per phone, also when a person's screen and the queue reach for the phone at the same moment: the queue
//! looks "is a screen on it?" and finds none, the person's screen is put on it, and only then the queue gives the phone to
//! the first in line - two holders. The winner is the person's screen: it is on the phone (the serial is on it) before
//! the agent is told it has the phone, and an agent never displaces a person (phones_screen.rs); the agent is back in
//! line in the same place, not refused. (The other order, the agent given the phone first, is the person's Busy:
//! phones_queue.rs.) The stand-ins change their answer between two questions or run the real `Bridge::open` in
//! between; nothing waits for time. Every serial and name here is made up.
use super::phones_line::*;
use super::phones_rig::*;
use super::queue::Status;
use super::registry::Holds;
use super::screen::{Screen, Screens};
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

/// Is somebody in line for the phone yet; the first time somebody is, this says `first`.
struct Queued {
    holds: Arc<dyn Holds>,
    phone: String,
    armed: AtomicBool,
}
impl Queued {
    /// True once, the first time an agent waits: the question of the queue that decides who has the phone.
    fn the_question(&self) -> bool {
        if self.armed.load(Ordering::SeqCst) {
            return false;
        }
        let waiting = self.holds.waiting(&self.phone) > 0;
        self.armed.store(waiting, Ordering::SeqCst);
        waiting
    }
}

/// A screen that is not on the phone when the queue decides, and is on it from then on until it is closed.
struct Appears {
    queued: Queued,
    closed: AtomicBool,
}
impl Screens for Appears {
    fn held(&self, _: &str) -> bool {
        !self.queued.the_question()
            && self.queued.armed.load(Ordering::SeqCst)
            && !self.closed.load(Ordering::SeqCst)
    }
}

/// The real screen of the bridge, except that at the question that decides, the person opens the screen (the real
/// `Bridge::open`, on a thread of its own, to the end) and the queue still gets the answer it asked for before.
struct Midway {
    queued: Queued,
    real: Screen,
    open: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}
impl Screens for Midway {
    fn held(&self, serial: &str) -> bool {
        let stale = self.real.held(serial);
        if self.queued.the_question() {
            let open = self.open.lock().unwrap().take();
            open.expect("the question is asked once")();
            return stale;
        }
        self.real.held(serial)
    }
}
fn queued(l: &Line) -> Queued {
    Queued {
        holds: l.queue.registry.holds.clone(),
        phone: l.phone.clone(),
        armed: AtomicBool::new(false),
    }
}

#[tokio::test]
async fn a_screen_that_appears_while_the_queue_decides_keeps_the_phone_and_the_agent_keeps_its_place()
 {
    let l = line();
    let screen = Arc::new(Appears {
        queued: queued(&l),
        closed: AtomicBool::new(false),
    });
    l.queue.watch(screen.clone());
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let first = l.take(&a1);
    assert_eq!(
        state(&first),
        (Status::Queued, 1, None),
        "the agent is not given a phone a screen is on"
    );
    assert!(!l.held(), "no agent holds it beside the screen");
    let second = l.take(&a2);
    assert_eq!(state(&second), (Status::Queued, 2, None));
    screen.closed.store(true, Ordering::SeqCst);
    assert_eq!(state(&l.seen(&a1, &first)), (Status::Active, 0, None));
    assert_eq!(state(&l.seen(&a2, &second)), (Status::Queued, 1, None));
}

#[tokio::test]
async fn a_person_who_opens_the_screen_while_the_queue_decides_has_it_and_the_agent_waits_in_its_place()
 {
    let l = line();
    let bridge = l.rig.bridge_on(&l.queue);
    let usb = listed(&bridge, "Usb One").await;
    let outcome: Arc<Mutex<Option<Result<String>>>> = Arc::default();
    let open = {
        let (bridge, outcome) = (bridge.clone(), outcome.clone());
        move || {
            let thread = std::thread::spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                let opened = runtime.block_on(bridge.open("a", &usb, false));
                *outcome.lock().unwrap() = Some(opened.map(|o| o.session));
            });
            thread.join().unwrap();
        }
    };
    l.queue.watch(Arc::new(Midway {
        queued: queued(&l),
        real: Screen::new(bridge.current.clone(), bridge.pause.clone()),
        open: Mutex::new(Some(Box::new(open))),
    }));
    let (a1, a2) = (l.works("a1"), l.works("a2"));
    let first = l.take(&a1);
    let screen = outcome
        .lock()
        .unwrap()
        .take()
        .expect("the screen was opened in between");
    let screen = screen.expect("the person was on the phone before the agent was told it had it");
    assert_eq!(
        state(&first),
        (Status::Queued, 1, None),
        "the agent is back in line, not given the phone"
    );
    assert!(!l.held());
    let second = l.take(&a2);
    assert_eq!(state(&second), (Status::Queued, 2, None));
    bridge.stop("a", &screen).unwrap();
    assert_eq!(state(&l.seen(&a1, &first)), (Status::Active, 0, None));
    assert_eq!(state(&l.seen(&a2, &second)), (Status::Queued, 1, None));
}

#[tokio::test]
async fn an_agent_put_back_in_line_gets_a_new_generation_when_it_is_given_the_phone() {
    let l = line();
    let screen = Arc::new(Appears {
        queued: queued(&l),
        closed: AtomicBool::new(false),
    });
    l.queue.watch(screen.clone());
    let a1 = l.works("a1");
    let first = l.take(&a1);
    assert_eq!(state(&first).0, Status::Queued);
    let rolled_back = l.queue.registry.get(&l.phone).unwrap().generation;
    // Nothing a Held of before the roll-back could do reaches the phone under the generation of the next holder.
    screen.closed.store(true, Ordering::SeqCst);
    assert_eq!(state(&l.seen(&a1, &first)), (Status::Active, 0, None));
    let given = l.queue.registry.get(&l.phone).unwrap().generation;
    assert!(given > rolled_back, "{given} is not after {rolled_back}");
    reach(&l, &a1, &first.id, "tap").await.unwrap();
    assert_eq!(l.rig.stand.reached(), 1, "its action reaches the phone");
}
