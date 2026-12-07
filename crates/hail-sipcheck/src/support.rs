use std::future::Future;
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use ring::rand::{SecureRandom, SystemRandom};
use tokio::time::Instant;

pub(crate) type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RandomUnavailable;

pub(crate) fn hex_token(bytes: usize) -> Result<String, RandomUnavailable> {
    let mut buffer = vec![0u8; bytes];
    SystemRandom::new()
        .fill(&mut buffer)
        .map_err(|_| RandomUnavailable)?;
    Ok(buffer.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(crate) fn earliest(deadline: Instant, budget: Duration) -> Instant {
    deadline.min(Instant::now() + budget)
}

pub(crate) fn millis(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}

pub(crate) async fn join_all<T>(futures: Vec<Boxed<'_, T>>) -> Vec<T> {
    let mut pending: Vec<Option<Boxed<'_, T>>> = futures.into_iter().map(Some).collect();
    let mut done: Vec<Option<T>> = pending.iter().map(|_| None).collect();
    std::future::poll_fn(|context| {
        let mut waiting = false;
        for (slot, future) in done.iter_mut().zip(pending.iter_mut()) {
            if let Some(running) = future {
                match running.as_mut().poll(context) {
                    Poll::Ready(value) => {
                        *slot = Some(value);
                        *future = None;
                    }
                    Poll::Pending => waiting = true,
                }
            }
        }
        if waiting {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
    done.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn join_all_keeps_the_order_of_its_futures() {
        let slow: Boxed<'_, u8> = Box::pin(async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            1
        });
        let fast: Boxed<'_, u8> = Box::pin(async { 2 });
        assert_eq!(join_all(vec![slow, fast]).await, vec![1, 2]);
        assert!(join_all::<u8>(Vec::new()).await.is_empty());
    }

    #[test]
    fn tokens_are_lowercase_hex_of_the_asked_length() {
        let token = hex_token(4).unwrap();
        assert_eq!(token.len(), 8);
        assert!(
            token
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        );
        assert_ne!(hex_token(16).unwrap(), hex_token(16).unwrap());
    }
}
