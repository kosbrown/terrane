//! NodeError: the one error type that crosses the node boundary (plan 2.3).
//!
//! Owner: E0b.

use thiserror::Error;

/// Errors a node (or the context on its behalf) returns. Nodes never panic across the boundary;
/// the evaluator also runs `eval` inside `catch_unwind` and turns a panic into [`NodeError::Panic`].
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NodeError {
    /// The node or the engine broke a rule of the node contract (for example an undeclared fetch).
    #[error("contract error: {0}")]
    Contract(String),
    /// A required input is not connected or has the wrong kind.
    #[error("missing input `{0}`")]
    MissingInput(String),
    /// A parameter is missing, has the wrong type or is out of range.
    #[error("parameter `{id}`: {msg}")]
    BadParam { id: String, msg: String },
    /// The request was cancelled (`ctx.cancelled()`).
    #[error("cancelled")]
    Cancelled,
    /// The memory budget cannot hold the allocation.
    #[error("out of memory budget ({bytes} bytes wanted)")]
    OutOfBudget { bytes: u64 },
    /// File or resource access failed.
    #[error("io: {0}")]
    Io(String),
    /// A node panicked; the message of the panic.
    #[error("node panicked: {0}")]
    Panic(String),
    /// Any other failure, with a message for the user.
    #[error("{0}")]
    Failed(String),
}

impl NodeError {
    /// Shorthand for [`NodeError::BadParam`].
    pub fn bad_param(id: &str, msg: impl Into<String>) -> Self {
        NodeError::BadParam {
            id: id.to_string(),
            msg: msg.into(),
        }
    }

    /// True for [`NodeError::Cancelled`].
    pub fn is_cancelled(&self) -> bool {
        matches!(self, NodeError::Cancelled)
    }
}

/// The text of a caught panic payload: the `&str` or `String` it carries, else "unknown panic".
pub(crate) fn panic_message(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

/// Run node code that returns a `Result`; a panic becomes [`NodeError::Panic`].
pub(crate) fn guarded_result<T>(f: impl FnOnce() -> Result<T, NodeError>) -> Result<T, NodeError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|p| Err(NodeError::Panic(panic_message(p.as_ref()))))
}

impl From<std::io::Error> for NodeError {
    fn from(e: std::io::Error) -> Self {
        NodeError::Io(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_and_helpers() {
        let e = NodeError::bad_param("scale", "must be positive");
        assert_eq!(e.to_string(), "parameter `scale`: must be positive");
        assert!(NodeError::Cancelled.is_cancelled());
        assert!(!e.is_cancelled());
        let io: NodeError = std::io::Error::other("disk").into();
        assert_eq!(io, NodeError::Io("disk".into()));
        assert_eq!(
            NodeError::OutOfBudget { bytes: 3 }.to_string(),
            "out of memory budget (3 bytes wanted)"
        );
    }
}
