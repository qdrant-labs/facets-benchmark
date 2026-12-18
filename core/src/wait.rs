pub const POLL_SECS: u64 = 2;
pub const MAX_WAIT_SECS: u64 = 30 * 60;

#[derive(PartialEq, Eq, Debug)]
pub enum Decision {
    Ready,
    KeepWaiting,
    GiveUp,
}

/// What to do about a collection, given its status and how long we have waited.
pub fn decide(status: &str, waited_secs: u64) -> Decision {
    if status == "green" {
        Decision::Ready
    } else if waited_secs >= MAX_WAIT_SECS {
        Decision::GiveUp
    } else {
        Decision::KeepWaiting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn green_is_ready_at_any_time() {
        assert_eq!(decide("green", 0), Decision::Ready);
        assert_eq!(decide("green", MAX_WAIT_SECS + 5), Decision::Ready);
    }

    #[test]
    fn other_statuses_wait_until_the_limit() {
        assert_eq!(decide("yellow", 0), Decision::KeepWaiting);
        assert_eq!(decide("grey", MAX_WAIT_SECS - 1), Decision::KeepWaiting);
        assert_eq!(decide("red", MAX_WAIT_SECS), Decision::GiveUp);
    }
}
