//! Timers: [`sleep`], [`interval`] and [`yield_now`].

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use crate::events::RequestEvent;
use crate::runtime::{Delivered, Key, SlotRef};
use crate::{RequestId, Result, host};
#[cfg_attr(not(target_arch = "wasm32"), allow(unused_imports))]
use crate::host::Host as _;

pub use crate::runtime::yield_now;

fn tick(e: &Delivered) -> Option<()> {
    matches!(e, Delivered::Request(RequestEvent::Timer(_))).then_some(())
}

/// Resolves after `ms` milliseconds (at least 10); fails only when the plugin has 64 timers.
pub fn sleep(ms: u32) -> Sleep {
    Sleep { timer: host::with(|h| h.timers_set(ms.max(10), false)).map(Timer::new) }
}

/// The future of [`sleep`]; dropping it clears the timer.
pub struct Sleep {
    timer: Result<Timer>,
}

impl Future for Sleep {
    type Output = Result<()>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        match &self.get_mut().timer {
            Err(error) => Poll::Ready(Err(error.clone())),
            Ok(timer) => timer.slot.poll_take(cx, tick).map(|_| Ok(())),
        }
    }
}

/// Ticks every `ms` milliseconds (at least 10) until dropped.
pub fn interval(ms: u32) -> Result<Interval> {
    host::with(|h| h.timers_set(ms.max(10), true)).map(|id| Interval { timer: Timer::new(id) })
}

/// The ticks of [`interval`].
pub struct Interval {
    timer: Timer,
}

impl Interval {
    /// Waits for the next tick.
    pub async fn tick(&mut self) {
        let slot = &self.timer.slot;
        std::future::poll_fn(|cx| slot.poll_take(cx, tick)).await;
    }
}

impl futures_core::Stream for Interval {
    type Item = ();

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<()>> {
        self.timer.slot.poll_take(cx, tick)
    }
}

struct Timer {
    id: RequestId,
    slot: SlotRef,
}

impl Timer {
    fn new(id: RequestId) -> Self {
        Timer { id, slot: SlotRef::open(Key::Request(id)) }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        crate::host::try_with(|h| h.timers_clear(self.id));
    }
}
