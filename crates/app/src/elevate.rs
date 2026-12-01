//! Asking for administrator rights only when an action needs them: if it's refused with "access
//! denied" and procwatch isn't elevated, the OS's permission prompt appears and an elevated helper
//! does that one action. Blocks while the prompt is up: call off the UI thread. Shared with `pw`.
pub use procwatch_platform::or_elevate;
