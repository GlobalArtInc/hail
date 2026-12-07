use super::*;

#[test]
fn an_ended_handle_is_kept_for_late_replies_then_forgotten() {
    let mut handles: Handles<u32> = Handles::default();
    let first = handles.handle(7);
    assert_eq!(handles.handle(7), first);
    handles.retire(first);
    assert_eq!(handles.key(first), Some(7));
    assert_eq!(handles.handle(7), first);
    for key in 100..100 + u32::try_from(RETAINED).unwrap() {
        let handle = handles.handle(key);
        handles.retire(handle);
    }
    assert_eq!(handles.key(first), None);
    assert_ne!(handles.handle(7), first);
    assert!(handles.by_engine.len() <= RETAINED + 1);
}

#[test]
fn the_transfer_requests_of_a_call_are_retired_with_it() {
    let mut tables: Tables<u32, u32> = Tables::default();
    let (call, asked) = tables.transfer(1, 7);
    let (other, kept) = tables.transfer(2, 8);
    tables.end_call(call);
    assert_eq!(tables.transfers.key(asked), Some(7));
    assert!(tables.transfers.retired.contains(&asked));
    assert!(!tables.transfers.retired.contains(&kept));
    assert_eq!(tables.owners, BTreeMap::from([(kept, other)]));
    tables.end_transfer(kept);
    assert!(tables.transfers.retired.contains(&kept));
    assert!(tables.owners.is_empty());
}

#[test]
fn engine_states_and_reasons_map_one_to_one() {
    let reasons = [
        (TerminationReason::LocalHangup, EndReason::LocalHangup),
        (TerminationReason::LocalReject, EndReason::LocalReject),
        (TerminationReason::RemoteHangup, EndReason::RemoteHangup),
        (
            TerminationReason::Rejected { status: 486 },
            EndReason::Rejected { status: 486 },
        ),
        (TerminationReason::Busy, EndReason::Busy),
        (TerminationReason::NoAnswer, EndReason::NoAnswer),
        (TerminationReason::Failed, EndReason::Failed),
        (TerminationReason::Network, EndReason::Network),
        (TerminationReason::AccountRemoved, EndReason::AccountRemoved),
        (TerminationReason::EngineShutdown, EndReason::EngineShutdown),
        (TerminationReason::Transferred, EndReason::Transferred),
        (
            TerminationReason::Other("x".to_owned()),
            EndReason::Other(ENGINE_REASON.to_owned()),
        ),
    ];
    for (reason, expected) in reasons {
        assert_eq!(end_reason(reason), expected);
    }
    let states = [
        (CallState::Calling, EngineCallState::Calling),
        (CallState::Ringing, EngineCallState::Ringing),
        (CallState::EarlyMedia, EngineCallState::EarlyMedia),
        (CallState::Established, EngineCallState::Established),
    ];
    for (state, expected) in states {
        assert_eq!(call_state(state), Some(expected));
    }
    let stages = [
        (TransferState::Trying, TransferProgress::Trying),
        (TransferState::Ringing, TransferProgress::Ringing),
        (TransferState::Succeeded, TransferProgress::Succeeded),
    ];
    for (state, expected) in stages {
        assert_eq!(progress(state), Some(expected));
    }
}

#[test]
fn a_live_handle_is_never_forgotten() {
    let mut handles: Handles<u32> = Handles::default();
    let live = handles.handle(1);
    for key in 2..2 + 2 * u32::try_from(RETAINED).unwrap() {
        let handle = handles.handle(key);
        handles.retire(handle);
    }
    assert_eq!(handles.key(live), Some(1));
}
