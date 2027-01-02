//! Why a build stopped, and what the user can do. Only what the facts show.

use super::super::is_short;
use super::text::size;
use super::{Ending, Facts, Moment, PREPARE};

/// The memory of the last seconds before the end counts.
const LAST_S: f64 = 30.0;
/// The rise of the memory is measured over this time.
const RISE_S: f64 = 5.0;
/// Programs that wait for memory so much of their time (percent) do almost nothing else.
const WAIT: f32 = 20.0;

/// The answer for a person.
#[derive(Clone, Debug, PartialEq)]
pub struct Cause {
    pub why: String,
    pub todo: String,
    /// What to do in the Build tab, when it is not the same: the tab has no last lines.
    pub todo_tab: Option<&'static str>,
    /// The build process said it itself, so the tab shows it already.
    pub told: bool,
}

/// The likely cause and what to do; `None` for a build that runs, is complete or was cancelled.
pub(super) fn of(f: &Facts) -> Option<Cause> {
    let end = f.end.as_ref()?;
    let message = f.done.as_ref().map(|d| d.message.as_str());
    let message = message.filter(|m| !m.is_empty());
    let ending = f.ending();
    let begun = f.steps.iter().any(|s| s.name == PREPARE);
    // without a first step there is nothing to resume, and after a new start no Resume button
    let click = if begun && ending != Ending::Lost {
        "Click Resume."
    } else {
        "Click Build."
    };
    let less = format!(
        "Close other programs or use fewer threads. Then {} If this does not help, build a \
         smaller image.",
        click.replace("Click", "click")
    );
    let send = format!("{click} If the build stops again, send this report to the developer.");
    let cause = |why: String, todo: &str| {
        Some(Cause {
            why,
            todo: todo.into(),
            todo_tab: None,
            told: false,
        })
    };
    match ending {
        Ending::Running | Ending::Complete | Ending::Cancelled | Ending::Closed => None,
        Ending::Refused => {
            let todo = match message.is_some_and(|m| m.contains("memory")) {
                true => "Close other programs, or build a smaller image.",
                false => "Read the message above. It says what is missing.",
            };
            Some(Cause {
                told: message.is_some(),
                ..cause(message.unwrap_or("not known.").into(), todo)?
            })
        }
        Ending::Stopped => {
            let text = message.unwrap_or("not known.");
            let told = message.is_some();
            // the text of the guard that watches the free memory; a GPU has memory too
            if text.contains("free memory") {
                let why = match lowest(f) {
                    Some((free, total)) => format!(
                        "too little memory. Only {} of {} was free. Terrane stopped the build \
                         before the computer ran out of memory.",
                        size(free),
                        size(total)
                    ),
                    None => format!("too little memory. {text}"),
                };
                return Some(Cause {
                    told,
                    ..cause(why, &less)?
                });
            }
            let also = match memory(f) {
                Some(m) => format!("{text} Also possible: {m}"),
                None => text.into(),
            };
            let todo = format!("Read the message above. {send}");
            Some(Cause {
                told: told && also == text,
                ..cause(also, &todo)?
            })
        }
        Ending::Failed => {
            if message.is_none()
                && let Some(text) = memory(f)
            {
                return cause(text, &less);
            }
            let text = match (message, end.code) {
                (Some(m), _) => m.to_string(),
                (None, Some(c)) => format!("not known. The build process gave the code {c}."),
                (None, None) => "not known. The build process gave no code.".into(),
            };
            let todo = "Read the last lines of the build at the end of this report.";
            Some(Cause {
                todo_tab: Some("Open Show log and read the last lines."),
                told: message.is_some(),
                ..cause(text, todo)?
            })
        }
        Ending::Killed => match memory(f) {
            Some(text) => cause(text, &less),
            None if matches!(end.signal, Some(4 | 6 | 7 | 8 | 11)) => cause(
                "an error in Terrane, in a driver or in the computer.".into(),
                "Send this report to the developer.",
            ),
            None if nearly_low(f) => cause(unknown(f), &less),
            None => cause(unknown(f), &send),
        },
        Ending::Lost => {
            let mut all: Vec<String> = memory(f).into_iter().collect();
            let short = !all.is_empty() || nearly_low(f);
            if end.new_boot {
                all.push("the computer stopped or started again during the build.".into());
            } else if all.is_empty() {
                all.push(unknown(f));
            }
            let todo = if short {
                less.as_str()
            } else {
                "Start the build again."
            };
            cause(all.join(" Also possible: "), todo)
        }
    }
}

/// The samples of the last seconds of the build. A build that the system ends gives its memory
/// back before its output closes: what was read then says nothing about the cause.
fn last(f: &Facts) -> &[Moment] {
    let end = f.memory.iter().rposition(|m| m.memory.build > 0);
    let all = &f.memory[..end.map_or(f.memory.len(), |i| i + 1)];
    let from = all.last().map_or(0.0, |m| m.t) - LAST_S;
    &all[all.partition_point(|m| m.t < from)..]
}

/// The lowest free memory of the last seconds, and the memory of the computer.
fn lowest(f: &Facts) -> Option<(u64, u64)> {
    let all = last(f).iter();
    all.filter_map(|m| Some((m.memory.free?, m.memory.total?)))
        .min()
}

/// Little memory was free, but not so little that it must be the cause: some computers stop
/// programs already at a tenth.
fn nearly_low(f: &Facts) -> bool {
    lowest(f).is_some_and(|(free, total)| free < total / 20 * 3)
}

/// "not known", with the free memory.
fn unknown(f: &Facts) -> String {
    let Some((free, total)) = lowest(f) else {
        return "not known.".into();
    };
    let (free, total) = (size(free), size(total));
    if nearly_low(f) {
        format!("not known, but too little memory is possible. Only {free} of {total} was free.")
    } else {
        format!("not known. In the last {LAST_S:.0} s, at least {free} of {total} was free.")
    }
}

/// "too little memory ..." with the numbers, when the facts show it.
fn memory(f: &Facts) -> Option<String> {
    let all = last(f);
    let build = size(all.iter().map(|m| m.memory.build).max()?);
    if let Some((free, total)) = lowest(f).filter(|(free, total)| is_short(*free, *total)) {
        let app = all.iter().map(|m| m.memory.app).max()?;
        return Some(format!(
            "too little memory. Only {} of {} was free. The build had {build}, and the app {}.",
            size(free),
            size(total),
            size(app)
        ));
    }
    let after = f.end.as_ref().and_then(|e| e.kills);
    let killed = all.iter().filter_map(|m| m.memory.kills).chain(after);
    if killed.max().is_some_and(|n| n > 0) {
        return Some(format!(
            "too little memory. The system stopped a program to get memory. The build had {build}."
        ));
    }
    let wait = all.iter().filter_map(|m| m.memory.wait);
    if let Some(wait) = wait.max_by(f32::total_cmp).filter(|w| *w >= WAIT) {
        return Some(format!(
            "too little memory. The programs waited for memory {wait:.0} % of the time. The \
             build had {build}."
        ));
    }
    // how much the memory rose at the end
    let end = all.last()?;
    let near = all.iter().filter(|m| end.t - m.t <= RISE_S);
    let least = near.map(|m| m.memory.build).min()?;
    let (rise, free) = (end.memory.build.saturating_sub(least), end.memory.free?);
    // the same rise once more fills the memory
    (rise >= 1 << 30 && rise >= free).then(|| {
        format!(
            "too little memory. The memory of the build rose by {} in the last {RISE_S:.0} \
             seconds, and {} was free.",
            size(rise),
            size(free)
        )
    })
}
