//! Debug mode: what a user needs to find a problem in the app and to report it.
//!
//! - [`private`]: takes personal data out of every text that leaves the app state.
//! - [`log`]: the log file, while debug mode is on.
//! - [`crash`]: the crash file, always.
//!
//! Nothing is sent anywhere. The user reads the files and decides.

pub mod crash;
pub mod log;
pub mod private;
