use crate::tests::{Scratch, block_on, config, exclusive, start, stopped, until};
use crate::*;

#[test]
fn an_audio_session_change_is_accepted_and_changes_nothing_off_ios() {
    let _guard = exclusive();
    let scratch = Scratch::new();
    let (engine, mut events) = start(config(&scratch));
    block_on(async {
        let before = engine.snapshot().expect("queued").await.expect("snapshot");
        for active in [false, true, false] {
            assert_eq!(
                engine.set_audio_session(active).expect("queued").await,
                Ok(()),
                "active {active}"
            );
        }
        let after = engine.snapshot().expect("queued").await.expect("snapshot");
        assert_eq!(after, before);
        engine.shutdown().await;
        assert_eq!(
            until(&mut events, stopped).await,
            [EngineEvent::EngineStopped {
                reason: StopReason::Requested
            }]
        );
    });
    assert_eq!(
        engine.set_audio_session(true).err(),
        Some(EngineError::Stopped)
    );
}
