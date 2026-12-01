//! Signed-in users. The OS reports them as sessions; every process carries its session id, so the
//! Users page sums each user's processes.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserSession {
    pub session_id: u32,
    pub user: String,
    pub domain: Option<String>,
    /// At the screen now (as opposed to disconnected / switched away from).
    pub active: bool,
}
