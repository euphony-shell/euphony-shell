use std::{
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
};

struct Outcome<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

pub struct Later<T>(Arc<Mutex<Outcome<T>>>);

impl<T> Default for Later<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Outcome {
            value: None,
            waker: None,
        })))
    }
}

impl<T> Clone for Later<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Later<T> {
    pub fn finish(&self, value: T) {
        let mut outcome = self.0.lock().unwrap();
        outcome.value.get_or_insert(value);
        if let Some(waker) = outcome.waker.take() {
            waker.wake();
        }
    }
}

impl<T> Future for Later<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        let mut outcome = self.0.lock().unwrap();
        match outcome.value.take() {
            Some(value) => Poll::Ready(value),
            None => {
                outcome.waker = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }
}
