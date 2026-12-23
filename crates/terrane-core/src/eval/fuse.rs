//! Chain fusion (plan 2.4): a run of Pointwise nodes with single consumers is computed in one
//! pass per region and its intermediates are never stored.
//!
//! Owner: E1.
//!
//! Fusion is a pure rewrite of a [`Plan`]: a step is fused into its consumer when
//! - it is a CPU `Eval` (or `Bypass`) step of a Pointwise node,
//! - it is not a root of the plan (the target or a companion) and has exactly one consumer step,
//! - that consumer is a CPU `Eval` step of a Pointwise node on the same region.
//!
//! A fused step keeps `store = false`: the reference executor runs it right before its consumer
//! (depth-first order already puts it there), hands the outputs over in memory and drops them
//! when the consumer has run. A node planned on the GPU ends a chain: its output is stored.

use crate::eval::engine::{Plan, StepKind};
use crate::spec::Locality;

/// True if the step is a candidate member of a fused chain.
fn pointwise_cpu(plan: &Plan, i: usize, locality: &dyn Fn(&str) -> Option<Locality>) -> bool {
    let s = &plan.steps[i];
    matches!(s.kind, StepKind::Eval | StepKind::Bypass)
        && !s.backend.is_gpu()
        && locality(&s.type_id) == Some(Locality::Pointwise)
}

/// Mark fusable steps (`store = false`) and record the chains in `plan.fused` (each chain from
/// its first fused step to the stored step that ends it). `locality` gives the locality of a
/// node type. Returns the number of fused steps.
pub fn fuse(plan: &mut Plan, locality: &dyn Fn(&str) -> Option<Locality>) -> usize {
    let consumers = plan.consumers();
    let n = plan.steps.len();
    let mut into: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        if plan.is_root(i) || !pointwise_cpu(plan, i, locality) {
            continue;
        }
        let [c] = consumers[i].as_slice() else {
            continue;
        };
        let c = *c;
        if plan.steps[c].kind == StepKind::Eval
            && pointwise_cpu(plan, c, locality)
            && plan.steps[c].region == plan.steps[i].region
        {
            into[i] = Some(c);
        }
    }
    let mut fused = 0;
    for (i, t) in into.iter().enumerate() {
        if t.is_some() {
            plan.steps[i].store = false;
            fused += 1;
        }
    }
    // Chains: start at fused steps that no fused step feeds.
    let fed: Vec<bool> = {
        let mut v = vec![false; n];
        for t in into.iter().flatten() {
            v[*t] = true;
        }
        v
    };
    plan.fused.clear();
    for i in 0..n {
        if into[i].is_none() {
            continue;
        }
        if fed[i] {
            continue;
        }
        let mut chain = vec![i];
        let mut cur = i;
        while let Some(next) = into[cur] {
            chain.push(next);
            cur = next;
        }
        plan.fused.push(chain);
    }
    fused
}
