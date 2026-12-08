use std::ops::RangeInclusive;

use hail_core::call_model::{Direction, EndReason};

use crate::wire::CallFailureReasonWire;

const FAILURE_STATUSES: RangeInclusive<u16> = 300..=699;
const CANCELLED_STATUS: u16 = 487;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Failure {
    pub(super) reason: CallFailureReasonWire,
    pub(super) status: Option<u16>,
}

pub(super) fn classify(
    direction: Direction,
    answered: bool,
    reason: &EndReason,
    sip_status: Option<u16>,
) -> Option<Failure> {
    if direction != Direction::Outgoing || answered {
        return None;
    }
    let status = match reason {
        EndReason::Rejected { status } => Some(*status),
        _ => sip_status,
    }
    .filter(|status| FAILURE_STATUSES.contains(status));
    if status == Some(CANCELLED_STATUS) {
        return None;
    }
    let reason = match reason {
        EndReason::Rejected { .. } => CallFailureReasonWire::Rejected,
        EndReason::Busy => CallFailureReasonWire::Busy,
        EndReason::NoAnswer => CallFailureReasonWire::NoAnswer,
        EndReason::Failed => CallFailureReasonWire::Failed,
        EndReason::Network => CallFailureReasonWire::Network,
        EndReason::Other(_) => CallFailureReasonWire::Other,
        _ => return None,
    };
    Some(Failure { reason, status })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(reason: CallFailureReasonWire, status: Option<u16>) -> Option<Failure> {
        Some(Failure { reason, status })
    }

    #[test]
    fn only_an_outgoing_call_that_never_connected_and_ended_badly_is_a_failure() {
        use CallFailureReasonWire as Why;
        let other = || EndReason::Other("something odd".to_owned());
        let table = [
            (
                Direction::Outgoing,
                false,
                EndReason::Rejected { status: 404 },
                None,
                failure(Why::Rejected, Some(404)),
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::Rejected { status: 503 },
                Some(503),
                failure(Why::Rejected, Some(503)),
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::Busy,
                Some(486),
                failure(Why::Busy, Some(486)),
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::NoAnswer,
                Some(480),
                failure(Why::NoAnswer, Some(480)),
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::NoAnswer,
                None,
                failure(Why::NoAnswer, None),
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::Network,
                None,
                failure(Why::Network, None),
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::Failed,
                Some(701),
                failure(Why::Failed, None),
            ),
            (
                Direction::Outgoing,
                false,
                other(),
                None,
                failure(Why::Other, None),
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::NoAnswer,
                Some(487),
                None,
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::Rejected { status: 487 },
                None,
                None,
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::LocalHangup,
                None,
                None,
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::RemoteHangup,
                None,
                None,
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::Transferred,
                None,
                None,
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::AccountRemoved,
                None,
                None,
            ),
            (
                Direction::Outgoing,
                false,
                EndReason::EngineShutdown,
                None,
                None,
            ),
            (
                Direction::Outgoing,
                true,
                EndReason::RemoteHangup,
                None,
                None,
            ),
            (Direction::Outgoing, true, EndReason::Network, None, None),
            (
                Direction::Outgoing,
                true,
                EndReason::Rejected { status: 404 },
                None,
                None,
            ),
            (
                Direction::Incoming,
                false,
                EndReason::Rejected { status: 404 },
                None,
                None,
            ),
            (Direction::Incoming, false, EndReason::Network, None, None),
            (Direction::Incoming, false, EndReason::NoAnswer, None, None),
            (
                Direction::Incoming,
                false,
                EndReason::LocalReject,
                None,
                None,
            ),
        ];
        for (direction, answered, reason, sip_status, expected) in table {
            assert_eq!(
                classify(direction, answered, &reason, sip_status),
                expected,
                "{direction:?} answered {answered} {reason:?} {sip_status:?}"
            );
        }
    }

    #[test]
    fn a_status_outside_the_failure_range_is_not_reported() {
        for status in [0, 100, 299, 700, 701] {
            let found = classify(
                Direction::Outgoing,
                false,
                &EndReason::Rejected { status },
                None,
            );
            assert_eq!(
                found.map(|found| found.status),
                Some(None),
                "status {status}"
            );
        }
    }
}
