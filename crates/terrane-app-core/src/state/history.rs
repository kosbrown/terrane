//! Undo history: transactions with inverses and coalescing (plan 2.8). Owner: A1.
//!
//! [`History::commit`] applies a [`Transaction`] and records it with its inverse. 200 steps are
//! kept. Transactions with the same `coalesce` key that follow each other merge into one step
//! until [`History::seal`] (the end of a drag): one drag is one undo step. When every edit of the
//! new transaction overwrites the same state slots as the step's latest edits
//! ([`Edit::slot_key`]), the newer edits replace them, so a long drag keeps two lists of a few
//! edits, not one per frame.

use crate::edits::{Edit, EditError, Transaction, apply_all};
use crate::state::document::Document;

/// Undo steps kept (plan 2.8).
pub const UNDO_LIMIT: usize = 200;

/// One undo step.
#[derive(Clone, Debug)]
struct Step {
    label: String,
    /// Edits in application order (redo).
    forward: Vec<Edit>,
    /// Inverses in application order (undo).
    inverse: Vec<Edit>,
    coalesce: Option<String>,
    /// Slot keys of the last merged transaction (for replacement while dragging).
    last_keys: Option<Vec<String>>,
    /// Number of forward edits before the last merged transaction.
    last_start: usize,
}

/// The undo and redo stacks.
#[derive(Clone, Debug)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    limit: usize,
    open: bool,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

fn keys_of(edits: &[Edit]) -> Option<Vec<String>> {
    edits.iter().map(Edit::slot_key).collect()
}

impl History {
    /// An empty history with the default limit.
    pub fn new() -> Self {
        Self::with_limit(UNDO_LIMIT)
    }

    /// An empty history keeping at most `limit` steps (at least 1).
    pub fn with_limit(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
            open: false,
        }
    }

    /// Apply `tx` to `doc` and record it. An empty transaction does nothing. On error nothing is
    /// recorded and `doc` is unchanged.
    pub fn commit(&mut self, doc: &mut Document, tx: Transaction) -> Result<(), EditError> {
        if tx.is_empty() {
            return Ok(());
        }
        let inverse = tx.apply(doc)?;
        self.redo.clear();
        let keys = keys_of(&tx.edits);
        if self.open
            && tx.coalesce.is_some()
            && let Some(top) = self.undo.last_mut()
            && top.coalesce == tx.coalesce
        {
            if keys.is_some() && keys == top.last_keys {
                // Same slots as the latest edits: replace them; the old inverse already restores
                // the state before the drag.
                top.forward.truncate(top.last_start);
            } else {
                // New slots: the new inverse runs first on undo.
                let mut inv = inverse;
                inv.append(&mut top.inverse);
                top.inverse = inv;
                top.last_start = top.forward.len();
            }
            top.forward.extend(tx.edits);
            top.last_keys = keys;
            return Ok(());
        }
        self.open = tx.coalesce.is_some();
        self.undo.push(Step {
            label: tx.label,
            last_start: 0,
            forward: tx.edits,
            inverse,
            coalesce: tx.coalesce,
            last_keys: keys,
        });
        if self.undo.len() > self.limit {
            let extra = self.undo.len() - self.limit;
            self.undo.drain(..extra);
        }
        Ok(())
    }

    /// End the current gesture: the next transaction starts a new step even with the same key.
    pub fn seal(&mut self) {
        self.open = false;
    }

    /// Undo the latest step; returns its label, or `None` when there is nothing to undo.
    pub fn undo(&mut self, doc: &mut Document) -> Result<Option<String>, EditError> {
        self.open = false;
        let Some(step) = self.undo.pop() else {
            return Ok(None);
        };
        match apply_all(&step.inverse, doc) {
            Ok(_) => {
                let label = step.label.clone();
                self.redo.push(step);
                Ok(Some(label))
            }
            Err(e) => {
                // The document no longer matches the step (should not happen); drop the history.
                self.undo.clear();
                self.redo.clear();
                Err(e)
            }
        }
    }

    /// Redo the latest undone step; returns its label.
    pub fn redo(&mut self, doc: &mut Document) -> Result<Option<String>, EditError> {
        self.open = false;
        let Some(step) = self.redo.pop() else {
            return Ok(None);
        };
        match apply_all(&step.forward, doc) {
            Ok(_) => {
                let label = step.label.clone();
                self.undo.push(step);
                Ok(Some(label))
            }
            Err(e) => {
                self.redo.clear();
                Err(e)
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Label of the step [`History::undo`] would undo.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }

    /// Label of the step [`History::redo`] would redo.
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }

    /// Number of undo steps.
    pub fn len(&self) -> usize {
        self.undo.len()
    }

    pub fn is_empty(&self) -> bool {
        self.undo.is_empty()
    }

    /// Edits stored in the latest undo step (forward, inverse): for tests and the debug dump.
    pub fn top_sizes(&self) -> Option<(usize, usize)> {
        self.undo.last().map(|s| (s.forward.len(), s.inverse.len()))
    }

    /// Forget everything (a new or opened document).
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use terrane_core::graph::{Edge, NodeDoc, NodeId, PortRef};
    use terrane_core::params::ParamValue;

    fn set(node: NodeId, v: f64) -> Edit {
        Edit::SetParam {
            node,
            param: "v".into(),
            value: Some(ParamValue::Float(v)),
        }
    }

    fn doc() -> (Document, NodeId) {
        let mut d = Document::new("H");
        let n = d.project.graph.add_node(NodeDoc::new("x"));
        (d, n)
    }

    #[test]
    fn commit_undo_redo() {
        let (mut d, n) = doc();
        let mut h = History::new();
        let before = d.fingerprint();
        h.commit(&mut d, Transaction::single(set(n, 1.0)))
            .expect("commit");
        let after = d.fingerprint();
        assert!(h.can_undo() && !h.can_redo());
        assert_eq!(h.undo_label(), Some("Set parameter"));
        assert_eq!(
            h.undo(&mut d).expect("undo").as_deref(),
            Some("Set parameter")
        );
        assert_eq!(d.fingerprint(), before);
        assert_eq!(h.redo_label(), Some("Set parameter"));
        h.redo(&mut d).expect("redo");
        assert_eq!(d.fingerprint(), after);
        assert_eq!(h.redo(&mut d).expect("nothing"), None);
        h.commit(&mut d, Transaction::new("empty")).expect("empty");
        assert_eq!(h.len(), 1);
        h.clear();
        assert!(h.is_empty() && h.undo(&mut d).expect("none").is_none());
    }

    #[test]
    fn one_drag_is_one_undo_step() {
        let (mut d, n) = doc();
        let before = d.fingerprint();
        let mut h = History::new();
        for i in 0..500 {
            let tx = Transaction::single(set(n, i as f64)).coalescing("drag/slider");
            h.commit(&mut d, tx).expect("drag");
        }
        h.seal();
        assert_eq!(h.len(), 1);
        assert_eq!(h.top_sizes(), Some((1, 1)));
        // a second drag with the same key after seal is a new step
        h.commit(
            &mut d,
            Transaction::single(set(n, 7.0)).coalescing("drag/slider"),
        )
        .expect("second");
        assert_eq!(h.len(), 2);
        h.undo(&mut d).expect("undo 2");
        h.undo(&mut d).expect("undo 1");
        assert_eq!(d.fingerprint(), before);
    }

    #[test]
    fn a_drag_over_new_slots_keeps_every_inverse() {
        let (mut d, n) = doc();
        let m = d.project.graph.add_node(NodeDoc::new("x"));
        let before = d.fingerprint();
        let mut h = History::new();
        h.commit(&mut d, Transaction::single(set(n, 1.0)).coalescing("g"))
            .expect("a");
        h.commit(&mut d, Transaction::single(set(m, 2.0)).coalescing("g"))
            .expect("b");
        h.commit(&mut d, Transaction::single(set(m, 3.0)).coalescing("g"))
            .expect("c");
        assert_eq!(h.len(), 1);
        let after = d.fingerprint();
        h.undo(&mut d).expect("undo");
        assert_eq!(d.fingerprint(), before);
        h.redo(&mut d).expect("redo");
        assert_eq!(d.fingerprint(), after);
    }

    #[test]
    fn the_limit_drops_the_oldest_steps_and_a_failure_records_nothing() {
        let (mut d, n) = doc();
        let mut h = History::with_limit(3);
        for i in 0..5 {
            h.commit(&mut d, Transaction::single(set(n, i as f64)))
                .expect("c");
        }
        assert_eq!(h.len(), 3);
        let bad = Transaction::single(Edit::Connect(Edge {
            from: PortRef::new(n, "o"),
            to: PortRef::new(n, "i"),
            slot: 0,
        }));
        assert!(h.commit(&mut d, bad).is_err());
        assert_eq!(h.len(), 3);
        assert_eq!(History::default().len(), 0);
    }

    /// A random edit against the current document (only edits that can apply).
    fn random_edit(d: &Document, pick: u8, a: u64, b: u64, v: f64) -> Edit {
        let ids: Vec<NodeId> = d.project.graph.nodes.keys().copied().collect();
        let node = |k: u64| ids.get((k as usize) % ids.len().max(1)).copied();
        match (pick % 9, node(a), node(b)) {
            (0, _, _) | (_, None, _) => Edit::AddNode {
                id: NodeId(d.project.graph.next_id),
                node: NodeDoc::new("x.n"),
            },
            (1, Some(x), _) => Edit::RemoveNode { id: x },
            (2, Some(x), Some(y)) => Edit::Connect(Edge {
                from: PortRef::new(x, "out"),
                to: PortRef::new(y, &format!("in{}", b % 3)),
                slot: (a % 2) as u32,
            }),
            (3, Some(x), _) => Edit::SetParam {
                node: x,
                param: format!("p{}", b % 3),
                value: (!a.is_multiple_of(4)).then_some(ParamValue::Float(v)),
            },
            (4, Some(x), _) => Edit::SetBypass {
                node: x,
                bypass: a.is_multiple_of(2),
            },
            (5, Some(x), _) => Edit::MoveNodes(vec![(x, [v as f32, -v as f32])]),
            (6, Some(x), _) => Edit::SetLabel {
                node: x,
                label: a.is_multiple_of(2).then(|| format!("n{b}")),
            },
            (7, _, _) => Edit::SetSetting {
                key: format!("k{}", a % 3),
                value: (!b.is_multiple_of(3)).then(|| serde_json::json!(v)),
            },
            (_, Some(x), _) => match d.project.graph.edges.first() {
                Some(e) if a.is_multiple_of(2) => Edit::Disconnect(e.clone()),
                _ => Edit::SetOverrideRes {
                    node: x,
                    res: b.is_multiple_of(2).then_some(512),
                },
            },
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        /// Definition of done: any edit sequence followed by the same number of undos restores
        /// the document; the same number of redos gives the edited document again.
        #[test]
        fn edits_then_undos_restore_the_document(
            steps in proptest::collection::vec((any::<u8>(), any::<u64>(), any::<u64>(), -1e4f64..1e4, any::<bool>()), 1..60)
        ) {
            let (mut d, _) = doc();
            let before = d.fingerprint();
            let mut h = History::new();
            let mut committed = 0usize;
            for (pick, a, b, v, drag) in steps {
                let mut tx = Transaction::single(random_edit(&d, pick, a, b, v));
                if drag {
                    tx = tx.coalescing("drag");
                } else {
                    h.seal();
                }
                let len = h.len();
                if h.commit(&mut d, tx).is_ok() && h.len() > len {
                    committed += 1;
                }
            }
            prop_assert_eq!(h.len(), committed);
            let edited = d.fingerprint();
            for _ in 0..committed {
                prop_assert!(h.undo(&mut d).expect("undo").is_some());
            }
            prop_assert_eq!(d.fingerprint(), before);
            for _ in 0..committed {
                prop_assert!(h.redo(&mut d).expect("redo").is_some());
            }
            prop_assert_eq!(d.fingerprint(), edited);
        }
    }
}
