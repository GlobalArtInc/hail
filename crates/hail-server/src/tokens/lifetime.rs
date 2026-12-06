use time::{Duration, OffsetDateTime};

pub(super) fn capped(policy: Option<Duration>, configured: Duration) -> Duration {
    policy.map_or(configured, |lifetime| lifetime.min(configured))
}

pub(super) fn deadline(
    created_at: OffsetDateTime,
    configured: Duration,
    lifetime_end: Option<OffsetDateTime>,
) -> OffsetDateTime {
    let configured_end = created_at + configured;
    lifetime_end.map_or(configured_end, |end| end.min(configured_end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_policy_only_shortens_the_configured_lifetime() {
        let configured = Duration::days(180);
        assert_eq!(capped(None, configured), configured);
        assert_eq!(
            capped(Some(Duration::days(30)), configured),
            Duration::days(30)
        );
        assert_eq!(capped(Some(Duration::days(365)), configured), configured);
    }

    #[test]
    fn a_stored_end_never_outlives_the_configured_lifetime() {
        let created = OffsetDateTime::UNIX_EPOCH;
        let configured = Duration::days(180);
        assert_eq!(deadline(created, configured, None), created + configured);
        let early = created + Duration::days(30);
        assert_eq!(deadline(created, configured, Some(early)), early);
        let late = created + Duration::days(300);
        assert_eq!(
            deadline(created, configured, Some(late)),
            created + configured
        );
    }
}
