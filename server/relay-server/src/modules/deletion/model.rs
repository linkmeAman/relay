//! Account-removal verification result.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Remaining {
    /// Messages not parked or still referencing a sender device.
    pub messages: bool,
    /// Chats whose live peer has not received a parked-history notice.
    pub chats_without_notice: bool,
    pub sessions: bool,
    pub devices: bool,
    pub push_attempts: bool,
    pub email_codes_and_tokens: bool,
    /// Events owned by the deleted user.
    pub events: bool,
    /// The deleted user’s event counter.
    pub counter: bool,
    /// Outbox rows addressed to the deleted user in any state.
    pub outbox: bool,
}
