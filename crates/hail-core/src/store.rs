use std::path::Path;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rusqlite::Connection;
use tokio::sync::oneshot;

use crate::error::StoreError;
use crate::migrations::{self, MIGRATIONS};

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

enum Message {
    Run(Job),
    Stop(Option<oneshot::Sender<()>>),
}

struct Inner {
    sender: mpsc::Sender<Message>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone)]
pub(crate) struct Store {
    inner: Arc<Inner>,
}

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Store, StoreError> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        let mode: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::WalUnavailable);
        }
        conn.pragma_update(None, "foreign_keys", true)?;
        migrations::apply(&mut conn, MIGRATIONS)?;

        let (sender, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("hail-store".to_owned())
            .spawn(move || run_worker(conn, receiver))
            .map_err(StoreError::Worker)?;
        Ok(Store {
            inner: Arc::new(Inner {
                sender,
                worker: Mutex::new(Some(worker)),
            }),
        })
    }

    pub(crate) async fn call<T, F>(&self, job: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    {
        let (reply, response) = oneshot::channel();
        let run: Job = Box::new(move |conn| {
            let _ = reply.send(job(conn));
        });
        self.inner
            .sender
            .send(Message::Run(run))
            .map_err(|_| StoreError::Closed)?;
        response.await.map_err(|_| StoreError::Closed)?
    }

    pub(crate) async fn close(&self) -> Result<(), StoreError> {
        let (ack, acked) = oneshot::channel();
        if self.inner.sender.send(Message::Stop(Some(ack))).is_ok() {
            let _ = acked.await;
        }
        self.inner.join_worker()
    }

    pub(crate) fn close_blocking(&self) -> Result<(), StoreError> {
        let _ = self.inner.sender.send(Message::Stop(None));
        self.inner.join_worker()
    }
}

impl Inner {
    fn join_worker(&self) -> Result<(), StoreError> {
        let worker = self
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        match worker {
            Some(handle) => handle.join().map_err(|_| StoreError::WorkerPanicked),
            None => Ok(()),
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let _ = self.sender.send(Message::Stop(None));
        let _ = self.join_worker();
    }
}

fn run_worker(mut conn: Connection, receiver: mpsc::Receiver<Message>) {
    let mut ack = None;
    while let Ok(message) = receiver.recv() {
        match message {
            Message::Run(job) => job(&mut conn),
            Message::Stop(reply) => {
                ack = reply;
                break;
            }
        }
    }
    drop(conn);
    if let Some(ack) = ack {
        let _ = ack.send(());
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    struct ScratchDir(PathBuf);

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn connection_runs_in_wal_mode_with_foreign_keys_enabled() {
        let dir = ScratchDir(
            std::env::temp_dir().join(format!("hail-store-unit-{}", std::process::id())),
        );
        std::fs::create_dir_all(&dir.0).unwrap();
        let store = Store::open(&dir.0.join("unit.db")).unwrap();

        let foreign_keys: i64 = store
            .call(|conn| Ok(conn.pragma_query_value(None, "foreign_keys", |row| row.get(0))?))
            .await
            .unwrap();
        let journal: String = store
            .call(|conn| Ok(conn.pragma_query_value(None, "journal_mode", |row| row.get(0))?))
            .await
            .unwrap();
        store.close().await.unwrap();

        assert_eq!(foreign_keys, 1);
        assert_eq!(journal, "wal");
    }
}
