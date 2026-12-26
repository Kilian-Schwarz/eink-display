//! Einmalkanal für Antworten der Engine. Der Empfänger ist ein `Future` (für
//! den Web-Faden) und kann ebenso blockierend warten (Unterbefehle, Tests).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

struct State<T> {
    value: Option<T>,
    waker: Option<Waker>,
    sender_gone: bool,
    receiver_gone: bool,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    ready: Condvar,
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Reply<T>(Arc<Shared<T>>);

/// Ergibt `None`, wenn die Engine die Anfrage verworfen hat, etwa weil eine
/// neuere derselben Sitzung wartet.
pub struct ReplyReceiver<T>(Arc<Shared<T>>);

impl<T> Reply<T> {
    pub fn channel() -> (Reply<T>, ReplyReceiver<T>) {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                value: None,
                waker: None,
                sender_gone: false,
                receiver_gone: false,
            }),
            ready: Condvar::new(),
        });
        (Reply(shared.clone()), ReplyReceiver(shared))
    }

    /// Liefert die Antwort ab; ohne Empfänger verfällt sie.
    pub fn send(self, value: T) {
        self.0.lock().value = Some(value);
    }

    /// Ob niemand mehr auf die Antwort wartet.
    pub fn is_abandoned(&self) -> bool {
        self.0.lock().receiver_gone
    }
}

impl<T> Drop for Reply<T> {
    fn drop(&mut self) {
        let waker = {
            let mut s = self.0.lock();
            s.sender_gone = true;
            s.waker.take()
        };
        self.0.ready.notify_all();
        if let Some(w) = waker {
            w.wake();
        }
    }
}

impl<T> ReplyReceiver<T> {
    /// Blockiert höchstens `max`.
    pub fn wait(self, max: Duration) -> Option<T> {
        let end = Instant::now() + max;
        let mut s = self.0.lock();
        loop {
            if let Some(v) = s.value.take() {
                return Some(v);
            }
            let left = end.saturating_duration_since(Instant::now());
            if s.sender_gone || left.is_zero() {
                return None;
            }
            s = self
                .0
                .ready
                .wait_timeout(s, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl<T> Future for ReplyReceiver<T> {
    type Output = Option<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let mut s = self.0.lock();
        if let Some(v) = s.value.take() {
            return Poll::Ready(Some(v));
        }
        if s.sender_gone {
            return Poll::Ready(None);
        }
        s.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl<T> Drop for ReplyReceiver<T> {
    fn drop(&mut self) {
        self.0.lock().receiver_gone = true;
    }
}
