use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::{AcquireError, Notify, OwnedSemaphorePermit, Semaphore};

pub(crate) struct Queue {
    slot: Arc<Semaphore>,
    rushing: AtomicUsize,
    calm: Notify,
}

pub(crate) struct Rush(Arc<Queue>);

impl Drop for Rush {
    fn drop(&mut self) {
        if self.0.rushing.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.calm.notify_waiters();
        }
    }
}

impl Queue {
    pub(crate) fn new() -> Self {
        Self { slot: Arc::new(Semaphore::new(1)), rushing: AtomicUsize::new(0), calm: Notify::new() }
    }

    pub(crate) fn rush(self: &Arc<Self>) -> Rush {
        self.rushing.fetch_add(1, Ordering::SeqCst);

        Rush(Arc::clone(self))
    }

    async fn settled(&self) {
        loop {
            let calm = self.calm.notified();

            if self.rushing.load(Ordering::SeqCst) == 0 {
                return;
            }

            calm.await;
        }
    }

    pub(crate) async fn turn(&self, urgent: bool) -> Result<OwnedSemaphorePermit, AcquireError> {
        loop {
            if !urgent {
                self.settled().await;
            }

            let permit = Arc::clone(&self.slot).acquire_owned().await?;

            if urgent || self.rushing.load(Ordering::SeqCst) == 0 {
                return Ok(permit);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use super::*;

    // An update's cards go ahead of every card already waiting, and the ones waiting stay put until the update is over.
    #[tokio::test]
    async fn a_rush_goes_first_and_holds_the_rest_back() {
        let queue = Arc::new(Queue::new());
        let order = Arc::new(Mutex::new(Vec::new()));
        let busy = queue.turn(false).await.unwrap();
        let waiting = |name: &'static str, urgent: bool| {
            let (queue, order) = (Arc::clone(&queue), Arc::clone(&order));

            tokio::spawn(async move {
                let _turn = queue.turn(urgent).await.unwrap();

                order.lock().unwrap().push(name);
            })
        };
        let plain = waiting("plain", false);

        tokio::time::sleep(Duration::from_millis(20)).await;

        let rush = queue.rush();
        let first = waiting("first", true);
        let second = waiting("second", true);

        tokio::time::sleep(Duration::from_millis(20)).await;
        drop(busy);
        first.await.unwrap();
        second.await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;

        assert_eq!(*order.lock().unwrap(), ["first", "second"], "the plain card was asked for first and still waits");

        drop(rush);
        plain.await.unwrap();

        assert_eq!(*order.lock().unwrap(), ["first", "second", "plain"]);
    }
}
