use std::future::Future;

use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Superseded;

pub(crate) struct Flights {
    generation: watch::Sender<u64>,
    gate: tokio::sync::Mutex<()>,
}

async fn replaced(watcher: &mut watch::Receiver<u64>, mine: u64) {
    let _ = watcher.wait_for(|generation| *generation != mine).await;
}

impl Flights {
    pub(crate) fn new() -> Flights {
        Flights {
            generation: watch::Sender::new(0),
            gate: tokio::sync::Mutex::new(()),
        }
    }

    pub(crate) async fn run<T>(&self, work: impl Future<Output = T>) -> Result<T, Superseded> {
        let mut mine = 0;
        self.generation.send_modify(|generation| {
            *generation = generation.wrapping_add(1);
            mine = *generation;
        });
        let mut watcher = self.generation.subscribe();
        let turn = async {
            let _single_flight = self.gate.lock().await;
            work.await
        };
        tokio::select! {
            biased;
            () = replaced(&mut watcher, mine) => Err(Superseded),
            outcome = turn => Ok(outcome),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tokio::sync::Notify;
    use tokio::task::JoinHandle;

    use super::*;

    #[tokio::test]
    async fn a_newer_run_ends_the_running_one_and_the_waiting_ones_never_start() {
        let flights = Arc::new(Flights::new());
        let started = Arc::new(Mutex::new(Vec::new()));
        let live = Arc::new(AtomicUsize::new(0));
        let overlap = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let job = |name: u32| {
            let flights = Arc::clone(&flights);
            let started = Arc::clone(&started);
            let live = Arc::clone(&live);
            let overlap = Arc::clone(&overlap);
            let release = Arc::clone(&release);
            tokio::spawn(async move {
                flights
                    .run(async {
                        started.lock().unwrap().push(name);
                        if live.fetch_add(1, Ordering::SeqCst) > 0 {
                            overlap.fetch_add(1, Ordering::SeqCst);
                        }
                        let _end = Decrement(Arc::clone(&live));
                        if name == 1 {
                            release.notified().await;
                        }
                        name
                    })
                    .await
            })
        };
        let first = job(1);
        while started.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let second = job(2);
        let third = job(3);
        assert_eq!(outcome(first).await, Err(Superseded));
        assert_eq!(outcome(second).await, Err(Superseded));
        assert_eq!(outcome(third).await, Ok(3));
        assert_eq!(*started.lock().unwrap(), [1, 3]);
        assert_eq!(overlap.load(Ordering::SeqCst), 0);
    }

    async fn outcome(handle: JoinHandle<Result<u32, Superseded>>) -> Result<u32, Superseded> {
        tokio::time::timeout(Duration::from_secs(20), handle)
            .await
            .expect("the run did not finish")
            .unwrap()
    }

    struct Decrement(Arc<AtomicUsize>);

    impl Drop for Decrement {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
}
