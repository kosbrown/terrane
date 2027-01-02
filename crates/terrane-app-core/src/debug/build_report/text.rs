//! The report of a build as plain text: first the answer for a person, then the facts for a
//! developer.

use super::super::{last_run::signal_word, report};
use super::{Ending, Facts, Row, Sample, cause, rows};
use crate::failure::utc;
use std::time::{Duration, UNIX_EPOCH};

/// Rows of the memory over time at most.
const ROWS: usize = 60;
/// Nodes with a name in a row of the memory.
const NAMES: usize = 2;
/// The width of the names in a list.
const WIDTH: usize = 28;
/// The longest line of a fact.
const LINE: usize = 96;
/// The first line.
pub const TITLE: &str = "Terrane build report";

/// Lines of text.
#[derive(Default)]
struct Out(String);

impl Out {
    fn line(&mut self, text: &str) {
        self.0 += text.trim_end();
        self.0.push('\n');
    }

    fn head(&mut self, text: &str) {
        self.line("");
        self.line(text);
        self.line(&"-".repeat(text.len()));
    }

    /// The name, and the value next to it in lines that fit in an editor.
    fn fact(&mut self, name: &str, value: &str) {
        let mut line = format!("{:<WIDTH$}", format!("{name}:"));
        for word in value.split(' ') {
            if line.len() > WIDTH && line.len() + word.len() > LINE {
                self.line(&line);
                line = " ".repeat(WIDTH);
            }
            line += word;
            line.push(' ');
        }
        self.line(&line);
    }
}

/// "0.4 s", "12 s", "35 min 12 s", "2 h 05 min".
pub fn time(seconds: f64) -> String {
    let s = seconds.max(0.0);
    if s < 9.95 {
        return format!("{s:.1} s");
    }
    let s = s.round() as u64;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min {:02} s", s / 60, s % 60),
        _ => format!("{} h {:02} min", s / 3600, s / 60 % 60),
    }
}

/// "0:35:12", for a column.
fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// "35 MiB" or "1.5 GiB": the unit of the Build tab, in the report and in its part of the tab.
pub fn size(bytes: u64) -> String {
    let of = |unit: u64| bytes as f64 / unit as f64;
    match bytes {
        0 => "0".into(),
        1..0x10_0000 => format!("{:.0} KiB", of(1 << 10).max(1.0)),
        0x10_0000..0x4000_0000 => format!("{:.0} MiB", of(1 << 20)),
        _ => format!("{:.1} GiB", of(1 << 30)),
    }
}

/// The report. The names that are known to be private are not in the facts; the caller removes
/// those that are known only since then.
pub fn report(f: &Facts) -> String {
    let mut out = Out::default();
    out.line(TITLE);
    out.line(report::STAYS_HERE);
    out.line(report::READ_FIRST);
    answer(&mut out, f);
    settings(&mut out, f);
    expected(&mut out, f);
    steps(&mut out, f);
    nodes(&mut out, f);
    memory(&mut out, f);
    events(&mut out, f);
    out.0
}

/// What happened, in one sentence.
fn result(f: &Facts) -> String {
    let end = f.end.clone().unwrap_or_default();
    let tiles = match f.tile_count() {
        Some((done, all, _)) if done < all => format!(" {done} of {all} tiles were ready."),
        _ => String::new(),
    };
    let tiles = match f.variant {
        Some((n, all)) => format!(" It was variant {n} of {all}.{tiles}"),
        None => tiles,
    };
    match f.ending() {
        Ending::Running => "The build runs now.".into(),
        Ending::Complete => "The build is complete.".into(),
        Ending::Cancelled => format!("The user cancelled the build.{tiles}"),
        Ending::Closed => format!("The user closed Terrane during the build.{tiles}"),
        Ending::Refused => "The build did not start.".into(),
        Ending::Stopped => format!("The build stopped.{tiles}"),
        Ending::Failed => format!("The build failed.{tiles}"),
        Ending::Killed => match end.signal {
            Some(s) => format!(
                "The system or another program stopped the build ({}).{tiles}",
                signal_word(s)
            ),
            None => format!("The system or another program asked the build to stop.{tiles}"),
        },
        Ending::Lost if end.new_boot => {
            format!("The app or the computer stopped during the build.{tiles}")
        }
        Ending::Lost => format!("Terrane stopped during the build.{tiles}"),
    }
}

fn answer(out: &mut Out, f: &Facts) {
    out.head("In short");
    out.fact("Result", &result(f));
    if let Some(c) = cause::of(f) {
        out.fact("Likely cause", &c.why);
        out.fact("What to do", &c.todo);
    }
    out.fact("Time", &time(f.last));
    let m = f.peaks();
    out.fact(
        "Most memory",
        &format!("build {}, app {}", size(m.build), size(m.app)),
    );
    if let (Some(free), Some(total)) = (m.free, m.total) {
        out.fact(
            "Lowest free memory",
            &format!("{} of {}", size(free), size(total)),
        );
    }
    let bad = f.ending().is_bad() || f.ending() == Ending::Running;
    if let Some(step) = f.step().filter(|_| bad) {
        let mut text = format!("step {}, for {}", step.name, time(f.step_seconds(step)));
        for (i, (id, part)) in f.open_nodes().into_iter().enumerate() {
            text += if i == 0 { "; running: " } else { ", " };
            text += &f.node(id);
            let n = &f.nodes[&id];
            text += &match part {
                Some(p) => format!(" {p} % ready"),
                None => " (it waited)".into(),
            };
            text += &format!(
                ", began {} before",
                time(f.last - n.since.unwrap_or(f.last))
            );
        }
        out.fact("At the end", &text);
    }
}

fn settings(out: &mut Out, f: &Facts) {
    out.head("Settings");
    let clock = |t: f64| utc(UNIX_EPOCH + Duration::from_secs_f64(t.clamp(0.0, 1e11)));
    out.fact("Started", &clock(f.start.at));
    if let Some(at) = f.end.as_ref().and_then(|e| e.at) {
        out.fact("Ended", &clock(at));
    }
    let [w, h] = f.start.size;
    out.fact("Image size", &format!("{w} x {h} px"));
    for (name, value) in &f.start.settings {
        out.fact(name, value);
    }
    if f.start.resume {
        let ready = f.tile_count().map_or(0, |t| t.2);
        out.fact(
            "Ready before",
            &format!("{ready} tiles of an earlier build"),
        );
    }
    out.line("");
    for line in &f.start.system {
        out.line(line);
    }
}

fn expected(out: &mut Out, f: &Facts) {
    let Some(p) = &f.plan else {
        out.head("Plan");
        out.line("The build ended before it had a plan.");
        return;
    };
    let m = f.peaks();
    out.head("Plan: expected and real");
    // all variants have the same size
    let variants = f.variant.map_or(1, |v| v.1.max(1));
    let each = if variants > 1 {
        ", for each variant"
    } else {
        ""
    };
    out.fact(
        "Tiles",
        &format!(
            "{} of {} px, {} results in each{each}",
            p.tiles,
            p.tile,
            p.layers.max(1)
        ),
    );
    if p.nodes > 0 {
        out.fact("Nodes", &p.nodes.to_string());
    }
    let workers = match p.workers {
        0 => String::new(),
        n => format!(", {n} tiles at the same time"),
    };
    out.fact("Threads", &format!("{}{workers}", p.threads));
    out.fact("Compute in the build", &p.backend);
    out.line("");
    let real = match f.ending() {
        Ending::Complete => "Real",
        Ending::Running => "Until now",
        _ => "Until the stop",
    };
    out.line(&format!("{:<WIDTH$}{:>12}{real:>16}", "", "Expected"));
    let mut row = |name: &str, expected: Option<String>, real: Option<String>| {
        let word = |v: Option<String>| v.unwrap_or_else(|| "-".into());
        out.line(&format!(
            "{name:<WIDTH$}{:>12}{:>16}",
            word(expected),
            word(real)
        ));
    };
    let all = p.seconds.map(|s| time(s * variants as f64));
    row("Time", all, Some(time(f.last)));
    row(
        "Memory of the build",
        p.memory_peak.map(size),
        Some(size(m.build)),
    );
    row("Least memory", p.memory_needed.map(size), None);
    row("Memory limit", p.memory_budget.map(size), None);
    let told = f.done.as_ref().map_or(0, |d| d.peak_scratch_bytes);
    let files = f
        .end
        .as_ref()
        .map_or(0, |e| e.files.iter().map(|f| f.1).sum());
    let disk = m.disk.unwrap_or(0).max(told) + files;
    row(
        "Disk",
        p.disk_needed.map(|d| size(d * variants)),
        Some(disk).filter(|d| *d > 0).map(size),
    );
    row("Free disk at the start", None, p.disk_free.map(size));
}

fn steps(out: &mut Out, f: &Facts) {
    out.head("Steps");
    if f.steps.is_empty() {
        out.line("No step began.");
        return;
    }
    out.line(&format!(
        "{:<20}{:>10}{:>16}{:>14}{:>14}",
        "Step", "Start", "Time", "Most memory", "Lowest free"
    ));
    for s in &f.steps {
        out.line(&format!(
            "{:<20}{:>10}{:>16}{:>14}{:>14}",
            s.name,
            clock(s.at),
            time(f.step_seconds(s)),
            // a step shorter than a look at the memory has none
            (Some(s.build).filter(|b| *b > 0)).map_or_else(|| "-".into(), size),
            s.free.map_or_else(|| "-".into(), size)
        ));
    }
    if let Some((done, all, before)) = f.tile_count() {
        let of = f
            .variant
            .map_or_else(String::new, |(n, _)| format!(" of variant {n}"));
        let mut text = format!("Tiles{of}: {done} of {all} ready");
        if before > 0 {
            text += &format!(", {before} of them before this build");
        }
        if let Some(t) = f.last_tile {
            text += &format!(", the last one at {}", clock(t));
        }
        out.line(&text);
    }
}

fn nodes(out: &mut Out, f: &Facts) {
    out.head(if f.knows_work() {
        "Nodes, the slowest first"
    } else {
        "Nodes, first to last tile"
    });
    let all = f.slowest();
    if all.is_empty() {
        out.line("No node ran.");
        return;
    }
    if f.knows_work() {
        out.line("The time is the time in which the node worked, to about 0.3 s.");
    } else {
        out.line("The time is from the first to the last tile. A node can wait in this time.");
    }
    out.line("Nodes that work at the same time share the time and the memory. So the sum can be");
    out.line("more than the time of the build, and the memory is of the whole build, not of one");
    out.line("node.");
    out.line("");
    out.line(&format!(
        "{:>14}{:>7}{:>14}  Node",
        "Time", "Runs", "Most memory"
    ));
    for (id, n) in all {
        let memory = if n.build > 0 {
            size(n.build)
        } else {
            "-".into()
        };
        let open = match (n.since, f.ending()) {
            (Some(_), Ending::Running) => " (runs now)",
            (Some(_), _) => " (not ready)",
            (None, _) => "",
        };
        out.line(&format!(
            "{:>14}{:>7}{memory:>14}  {}{open}",
            match f.node_seconds(n) {
                s if s < 0.05 => "under 0.3 s".into(),
                s => time(s),
            },
            n.runs,
            f.node(id)
        ));
    }
}

fn memory(out: &mut Out, f: &Facts) {
    out.head("Memory over time");
    let all = rows(f, ROWS);
    if all.is_empty() {
        out.line("The memory was not read.");
        return;
    }
    let step = all.get(1).map_or(1.0, |r| r.t - all[0].t);
    out.line(&format!(
        "Each row has the highest values of about {}, and the lowest free memory.",
        time(step)
    ));
    // a column without a value only makes the lines long
    let swap = all.iter().any(|r| r.memory.swap > 0);
    let wait = all.iter().any(|r| r.memory.wait.is_some_and(|w| w >= 0.5));
    out.line(if swap {
        "Swap is memory of the build and the app on the disk."
    } else {
        "Swap: not used."
    });
    out.line(if wait {
        "Wait is the part of the time in which all programs waited for memory."
    } else {
        "No program waited for memory."
    });
    out.line("");
    let mut head = format!("{:>8}{:>10}{:>10}{:>10}", "At", "Build", "App", "Free");
    if swap {
        head += &format!("{:>10}", "Swap");
    }
    if wait {
        head += &format!("{:>7}", "Wait");
    }
    out.line(&format!("{head}  Working"));
    for r in &all {
        out.line(&row(f, r, swap, wait));
    }
}

fn row(f: &Facts, r: &Row, swap: bool, wait: bool) -> String {
    let m: &Sample = &r.memory;
    let mut names: Vec<String> = (r.ran.iter().take(NAMES))
        .map(|(id, part)| format!("{}: {part} %", f.short_node(*id)))
        .collect();
    if r.ran.len() > NAMES {
        names.push(format!("+{}", r.ran.len() - NAMES));
    }
    let mut line = format!(
        "{:>8}{:>10}{:>10}{:>10}",
        clock(r.t),
        size(m.build),
        size(m.app),
        m.free.map_or_else(|| "-".into(), size),
    );
    if swap {
        line += &format!("{:>10}", size(m.swap));
    }
    if wait {
        let wait = m.wait.map_or_else(|| "-".into(), |w| format!("{w:.0} %"));
        line += &format!("{wait:>7}");
    }
    format!("{line}  {}", names.join(", "))
}

fn events(out: &mut Out, f: &Facts) {
    out.head("Events");
    for (t, text) in &f.events {
        out.line(&format!("{}  {text}", clock(*t)));
    }
    if f.lost_events > 0 {
        out.line(&format!(
            "{} older events are not here. The file with the facts has them.",
            f.lost_events
        ));
    }
    let end = f.end.clone().unwrap_or_default();
    if let Some(d) = &f.done {
        let text = match d.message.as_str() {
            "" => d.outcome.clone(),
            m => format!("{}: {m}", d.outcome),
        };
        out.line(&format!("The build process said: {text}"));
        if d.fallbacks > 0 {
            out.line(&format!(
                "Calculated on the CPU after a GPU problem: {} times",
                d.fallbacks
            ));
        }
    }
    let how = match (end.signal, end.code) {
        (Some(s), _) => format!("signal {}", signal_word(s)),
        (None, Some(c)) => format!("code {c}"),
        _ if f.end.is_none() => "it runs".into(),
        _ => "no code".into(),
    };
    out.line(&format!("End of the build process: {how}"));
    let kills = f.peaks().kills.unwrap_or(0) + end.kills.unwrap_or(0);
    if kills > 0 {
        out.line(&format!(
            "Programs that the system stopped to get memory: {kills}"
        ));
    }
    if end.lost {
        out.line(
            "The next start of Terrane wrote this report. The build process can have run longer.",
        );
    }
    if f.damaged > 0 {
        out.line(&format!(
            "Lines of the facts that cannot be read: {}",
            f.damaged
        ));
    }
    if !end.files.is_empty() {
        out.head("Files");
        for (kind, bytes) in &end.files {
            out.line(&format!("{:>12}  {kind}", size(*bytes)));
        }
    }
    out.head("Last lines of the build");
    if f.log.is_empty() {
        out.line("None.");
    }
    for l in &f.log {
        out.line(l);
    }
}
