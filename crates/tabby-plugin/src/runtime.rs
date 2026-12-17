//! The single-threaded executor and the routing of request results.
//!
//! - Tasks are futures spawned with [`spawn`]; every call of an export ends by polling the tasks
//!   that were woken ([`run_until_stalled`]), so a task waiting for the host returns the instance
//!   and goes on when the event it waits for is delivered. There is no loop of its own.
//! - A host call that answers later returns an id; the SDK keeps a [`Slot`] for the id, the
//!   events of `request-events` and `server-events` are put in their slots ([`deliver`]) and wake
//!   the futures and streams reading them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use crate::events::{RequestEvent, ServerEvent};
use crate::{RequestId, SessionId, StreamId};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

/// What a slot collects: the results of one request, the data of one stream, the writable
/// notices of a session, or one request to an HTTP endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    Request(RequestId),
    Stream(StreamId),
    SessionWritable(SessionId),
    Server(RequestId),
}

/// An event kept for the futures and streams of a key.
#[derive(Debug, Clone)]
pub(crate) enum Delivered {
    Request(RequestEvent),
    Server(ServerEvent),
}

/// The events of a key not read yet, and who waits for them.
#[derive(Default)]
pub(crate) struct Slot {
    pub events: VecDeque<Delivered>,
    /// Set once the last event of the key arrived (a result, an end).
    pub done: bool,
    /// The number of `writable` events so far; every reader keeps the count it has seen, so one
    /// event lets all of them retry once.
    pub writable: u64,
    wakers: Vec<Waker>,
}

impl Slot {
    /// Registers `waker` to be woken by the next event.
    pub fn wait(&mut self, waker: &Waker) {
        if !self.wakers.iter().any(|w| w.will_wake(waker)) {
            self.wakers.push(waker.clone());
        }
    }

    /// Takes the first event `pick` accepts.
    pub fn take<T>(&mut self, mut pick: impl FnMut(&Delivered) -> Option<T>) -> Option<T> {
        let (ix, found) = self.events.iter().enumerate().find_map(|(ix, e)| pick(e).map(|found| (ix, found)))?;
        self.events.remove(ix);
        Some(found)
    }
}

/// A shared handle on the slot of a key: registered while a handle exists, removed with the
/// last one.
pub(crate) struct SlotRef {
    key: Key,
    slot: Rc<RefCell<Slot>>,
}

impl SlotRef {
    /// The slot of `key`, registered now (or shared when it is).
    pub fn open(key: Key) -> Self {
        let slot = with_state(|s| s.slots.entry(key).or_default().clone());
        SlotRef { key, slot }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut Slot) -> R) -> R {
        f(&mut self.slot.borrow_mut())
    }

    /// Polls for the first event `pick` accepts; pending (and waiting) without one.
    pub fn poll_take<T>(&self, cx: &mut Context<'_>, pick: impl FnMut(&Delivered) -> Option<T>) -> Poll<Option<T>> {
        let mut slot = self.slot.borrow_mut();
        if let Some(found) = slot.take(pick) {
            return Poll::Ready(Some(found));
        }
        if slot.done {
            return Poll::Ready(None);
        }
        slot.wait(cx.waker());
        Poll::Pending
    }
}

impl Clone for SlotRef {
    fn clone(&self) -> Self {
        SlotRef { key: self.key, slot: self.slot.clone() }
    }
}

impl Drop for SlotRef {
    fn drop(&mut self) {
        // The state's own reference and this one.
        if Rc::strong_count(&self.slot) <= 2 {
            let _ = STATE.try_with(|s| {
                if let Ok(mut s) = s.try_borrow_mut()
                    && s.slots.get(&self.key).is_some_and(|slot| Rc::ptr_eq(slot, &self.slot))
                {
                    s.slots.remove(&self.key);
                }
            });
        }
    }
}

type Task = Pin<Box<dyn Future<Output = ()>>>;

#[derive(Default)]
struct State {
    tasks: HashMap<u64, Task>,
    next_task: u64,
    slots: HashMap<Key, Rc<RefCell<Slot>>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    /// Tasks woken and not polled yet.
    static READY: RefCell<VecDeque<u64>> = const { RefCell::new(VecDeque::new()) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// Runs `future` on the plugin's executor: polled first at the end of the current call of an
/// export, then whenever an event it waits for arrives.
pub fn spawn(future: impl Future<Output = ()> + 'static) {
    let id = with_state(|s| {
        let id = s.next_task;
        s.next_task += 1;
        s.tasks.insert(id, Box::pin(future));
        id
    });
    READY.with(|r| r.borrow_mut().push_back(id));
}

/// The number of tasks that have not finished.
pub fn pending_tasks() -> usize {
    with_state(|s| s.tasks.len())
}

const VTABLE: RawWakerVTable = RawWakerVTable::new(clone_waker, wake, wake_by_ref, drop_waker);

fn raw_waker(id: u64) -> RawWaker {
    RawWaker::new(id as usize as *const (), &VTABLE)
}

unsafe fn clone_waker(data: *const ()) -> RawWaker {
    RawWaker::new(data, &VTABLE)
}

unsafe fn wake(data: *const ()) {
    unsafe { wake_by_ref(data) }
}

unsafe fn wake_by_ref(data: *const ()) {
    let id = data as usize as u64;
    let _ = READY.try_with(|r| {
        let mut ready = r.borrow_mut();
        if !ready.contains(&id) {
            ready.push_back(id);
        }
    });
}

unsafe fn drop_waker(_: *const ()) {}

/// Polls the woken tasks until none is left; called at the end of every export call.
pub fn run_until_stalled() {
    if RUNNING.with(|r| r.replace(true)) {
        // Called from inside a task (a task calling the plugin calling an export): the outer
        // loop polls what this one would.
        return;
    }
    while let Some(id) = READY.with(|r| r.borrow_mut().pop_front()) {
        // The task is taken out while it runs: it may spawn others.
        let Some(mut task) = with_state(|s| s.tasks.remove(&id)) else { continue };
        // Safety: the waker data is a task id, the vtable functions only use it as a number.
        let waker = unsafe { Waker::from_raw(raw_waker(id)) };
        let mut cx = Context::from_waker(&waker);
        if task.as_mut().poll(&mut cx).is_pending() {
            with_state(|s| s.tasks.insert(id, task));
        }
    }
    RUNNING.with(|r| r.set(false));
}

/// Puts an event of `request-events` in the slot it belongs to and wakes its readers; events
/// for keys nobody reads any more are dropped.
pub fn deliver(event: RequestEvent) {
    let (key, done) = request_key(&event);
    put(key, Delivered::Request(event), done);
}

/// Puts an event of `server-events` for a request being handled in its slot.
pub(crate) fn deliver_server(event: ServerEvent) {
    let (key, done) = match &event {
        // The last request-body chunk does not end the response: `http-writable` and
        // `http-disconnected` still arrive while the response streams.
        ServerEvent::HttpRequestBody { request, .. } => (Key::Server(*request), false),
        ServerEvent::HttpDisconnected(request) => (Key::Server(*request), true),
        ServerEvent::HttpWritable(request) => (Key::Server(*request), false),
        ServerEvent::HttpRequest(_) => return,
    };
    put(key, Delivered::Server(event), done);
}

fn put(key: Key, event: Delivered, done: bool) {
    let Some(slot) = with_state(|s| s.slots.get(&key).cloned()) else { return };
    let wakers = {
        let mut slot = slot.borrow_mut();
        let writable = matches!(
            event,
            Delivered::Request(RequestEvent::StreamWritable(_) | RequestEvent::SessionWritable(_)) | Delivered::Server(ServerEvent::HttpWritable(_))
        );
        if writable {
            slot.writable += 1;
        } else {
            slot.events.push_back(event);
        }
        slot.done |= done;
        std::mem::take(&mut slot.wakers)
    };
    wakers.into_iter().for_each(Waker::wake);
}

/// The key of a request event, and whether it is the last for the key.
fn request_key(event: &RequestEvent) -> (Key, bool) {
    use crate::sessions::OpenState;
    match event {
        RequestEvent::OpenResult { request, state } => (Key::Request(*request), !matches!(state, OpenState::WaitingForUser(_))),
        RequestEvent::ProfilePicked { request, .. }
        | RequestEvent::FileOpened { request, .. }
        | RequestEvent::FileSaved { request, .. }
        | RequestEvent::Clipboard { request, .. }
        | RequestEvent::Secret { request, .. }
        | RequestEvent::File { request, .. }
        | RequestEvent::Forward { request, .. }
        | RequestEvent::HttpEnd { request, .. } => (Key::Request(*request), true),
        RequestEvent::TransferProgress { request, .. } | RequestEvent::HttpHead { request, .. } | RequestEvent::HttpBody { request, .. } => {
            (Key::Request(*request), false)
        }
        RequestEvent::JobOutput { job, .. } => (Key::Request(*job), false),
        RequestEvent::JobFinished(finished) => (Key::Request(finished.job), true),
        RequestEvent::StreamData { stream, .. } => (Key::Stream(*stream), false),
        RequestEvent::StreamEnd { stream, .. } => (Key::Stream(*stream), true),
        RequestEvent::StreamWritable(stream) => (Key::Stream(*stream), false),
        RequestEvent::SessionWritable(session) => (Key::SessionWritable(*session), false),
        RequestEvent::SessionOutputClosed(session) => (Key::SessionWritable(*session), true),
        // Timers repeat: a timer's slot ends when it is cleared.
        RequestEvent::Timer(id) => (Key::Request(*id), false),
    }
}

/// Forgets the tasks and slots of this thread: a test starting over.
#[cfg(not(target_arch = "wasm32"))]
pub fn reset() {
    let old = STATE.with(|s| std::mem::take(&mut *s.borrow_mut()));
    READY.with(|r| r.borrow_mut().clear());
    RUNNING.with(|r| r.set(false));
    // Dropping the tasks drops their handles, which look at the state again.
    drop(old);
}

/// A future resolved by the first event of a request that `pick` accepts; `None` when the slot
/// ended without one.
pub(crate) struct Next<F> {
    pub slot: SlotRef,
    pub pick: F,
}

impl<T, F: FnMut(&Delivered) -> Option<T> + Unpin> Future for Next<F> {
    type Output = Option<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let this = &mut *self;
        this.slot.poll_take(cx, &mut this.pick)
    }
}

/// Waits until the slot has a `writable` event newer than `seen`, and returns the count seen.
pub(crate) struct Writable<'a> {
    pub slot: &'a SlotRef,
    /// The number of `writable` events this reader has seen.
    pub seen: u64,
}

impl Future for Writable<'_> {
    type Output = u64;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u64> {
        self.slot.with(|slot| {
            if slot.done || slot.writable != self.seen {
                Poll::Ready(slot.writable)
            } else {
                slot.wait(cx.waker());
                Poll::Pending
            }
        })
    }
}

/// Writes with `write` until it does not fail with `full`, waiting for `writable` events of
/// `key` in between.
pub(crate) async fn write_when_writable(key: Key, mut write: impl FnMut() -> crate::Result<()>) -> crate::Result<()> {
    let slot = SlotRef::open(key);
    let mut waited = false;
    let mut seen = slot.with(|s| s.writable);
    loop {
        if slot.with(|s| s.done) {
            return Err(crate::Error::new(crate::ErrorCode::Closed, "the output is closed"));
        }
        match write() {
            Err(error) if waited && matches!(key, Key::SessionWritable(_)) && error.code == crate::ErrorCode::NotFound => {
                return Err(crate::Error::new(crate::ErrorCode::Closed, error.message));
            }
            Err(error) if error.code == crate::ErrorCode::Full => {
                waited = true;
                seen = Writable { slot: &slot, seen }.await;
            }
            other => return other,
        }
    }
}

/// Lets the other tasks and the host run: resolved on the next turn of the host's scheduler
/// (`timers.yield-now`). Splits long computations into short calls.
pub async fn yield_now() {
    let id = crate::host::with(|h| h.timers_yield_now());
    let slot = SlotRef::open(Key::Request(id));
    Next { slot, pick: |e: &Delivered| matches!(e, Delivered::Request(RequestEvent::Timer(_))).then_some(()) }.await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_write_waiting_for_room_finishes_when_the_session_closes() {
        reset();
        let result = Rc::new(RefCell::new(None));
        let completed = result.clone();
        spawn(async move {
            let result = write_when_writable(Key::SessionWritable(7), || Err(crate::Error::new(crate::ErrorCode::Full, "full"))).await;
            *completed.borrow_mut() = Some(result.unwrap_err().code);
        });
        run_until_stalled();
        assert_eq!(*result.borrow(), None);
        deliver(RequestEvent::SessionOutputClosed(7));
        run_until_stalled();
        assert_eq!(*result.borrow(), Some(crate::ErrorCode::Closed));
    }

    #[test]
    fn one_writable_event_lets_every_writer_waiting_on_the_session_retry() {
        reset();
        let full = Rc::new(Cell::new(true));
        let written = Rc::new(RefCell::new(Vec::new()));
        for chunk in ["a", "b"] {
            let (full, written) = (full.clone(), written.clone());
            spawn(async move {
                write_when_writable(Key::SessionWritable(7), || {
                    if full.get() {
                        return Err(crate::Error::new(crate::ErrorCode::Full, "full"));
                    }
                    written.borrow_mut().push(chunk);
                    Ok(())
                })
                .await
                .unwrap();
            });
        }
        run_until_stalled();
        assert!(written.borrow().is_empty());
        // The host found room and sent one notice: both writers retry and write.
        full.set(false);
        deliver(RequestEvent::SessionWritable(7));
        run_until_stalled();
        assert_eq!(*written.borrow(), ["a", "b"]);
        assert_eq!(pending_tasks(), 0);
    }

    #[test]
    fn tasks_wait_for_their_events() {
        reset();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let slot = SlotRef::open(Key::Request(7));
        let log = seen.clone();
        spawn(async move {
            log.borrow_mut().push("started");
            let got = Next { slot, pick: |e: &Delivered| matches!(e, Delivered::Request(RequestEvent::Timer(7))).then_some(7) }.await;
            log.borrow_mut().push(if got == Some(7) { "woken" } else { "ended" });
        });
        assert_eq!(pending_tasks(), 1);
        run_until_stalled();
        assert_eq!(*seen.borrow(), ["started"]);
        // An event for another key does not wake it.
        deliver(RequestEvent::Timer(8));
        run_until_stalled();
        assert_eq!(*seen.borrow(), ["started"]);
        deliver(RequestEvent::Timer(7));
        run_until_stalled();
        assert_eq!(*seen.borrow(), ["started", "woken"]);
        assert_eq!(pending_tasks(), 0);
        // The slot went with the task.
        assert!(with_state(|s| s.slots.is_empty()));
    }

    #[test]
    fn spawned_tasks_spawn_more() {
        reset();
        let count = Rc::new(Cell::new(0));
        let c = count.clone();
        spawn(async move {
            c.set(c.get() + 1);
            let c2 = c.clone();
            spawn(async move { c2.set(c2.get() + 10) });
        });
        run_until_stalled();
        assert_eq!(count.get(), 11);
    }
}
