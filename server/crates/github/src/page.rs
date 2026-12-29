use std::fmt::Write;

use a3_core::{File, OrderId, Step, Verdict};
use regex::Regex;
use serde_json::json;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const KILO: u64 = 1024;

pub(crate) fn unfinished(order: OrderId) -> String {
    format!("正在做，做完后在这里写说明。\n\n{}", closes(order))
}

pub(crate) fn finished(order: OrderId, description: &str) -> String {
    let linked = format!(r"(?im)^\s*(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?):?\s+{order}\s*$");
    let linked = Regex::new(&linked).expect("编号里只有井号和数字");
    if linked.is_match(description) {
        return description.to_owned();
    }
    format!("{description}\n\n{}", closes(order))
}

fn closes(order: OrderId) -> String {
    format!("Closes {order}")
}

pub(crate) fn step(step: &Step) -> String {
    let verdict = match step.verdict {
        Verdict::Passed => "做完了",
        Verdict::Failed => "没做成",
    };
    let mut text = format!("**{verdict}** · 执行编号 `{}`\n", step.run);
    if !step.files.is_empty() {
        text.push_str("\n| 产物 | 大小 | md5 |\n|---|---|---|\n");
    }
    for File { offer, .. } in &step.files {
        let name = offer.name.as_str().replace('|', "\\|");
        writeln!(text, "| {name} | {} | `{}` |", size(offer.bytes), offer.md5).expect("写进内存不会失败");
    }
    text
}

fn size(bytes: u64) -> String {
    let units = [(KILO * KILO * KILO, "GB"), (KILO * KILO, "MB"), (KILO, "KB")];
    let fitting = units.into_iter().find(|(unit, _)| bytes >= *unit);
    fitting.map_or_else(
        || format!("{bytes} 字节"),
        |(unit, name)| format!("{}.{} {name}", bytes / unit, bytes % unit * 10 / unit),
    )
}

pub(crate) fn log_line(step: &Step) -> String {
    let verdict = match step.verdict {
        Verdict::Passed => "passed",
        Verdict::Failed => "failed",
    };
    let line = json!({
        "at": moment(step.at_ms),
        "step": step.id.as_str(),
        "run": step.run.as_str(),
        "verdict": verdict,
        "files": step.files.len(),
    });
    format!("{line}\n")
}

pub(crate) fn moment(at_ms: u64) -> String {
    let seconds = i64::try_from(at_ms / 1000).expect("几亿年内都放得下");
    let at = OffsetDateTime::from_unix_timestamp(seconds).ok();
    at.and_then(|at| at.format(&Rfc3339).ok()).expect("现在的时间写得出年月日")
}

#[cfg(test)]
mod tests {
    use a3_core::{File, FileName, Md5, Offer, OrderId, RunId, Step, StepId, Verdict};

    use super::{finished, log_line, moment, size, step};

    fn lamp() -> Step {
        let md5 = Md5::parse("d41d8cd98f00b204e9800998ecf8427e").unwrap();
        let offer = Offer { name: FileName::parse("灯|正面.png").unwrap(), bytes: 1_600_000, md5 };
        Step {
            id: StepId::parse("work").unwrap(),
            run: RunId::parse("run-7f3k9qabcdef").unwrap(),
            verdict: Verdict::Passed,
            files: vec![File { number: 1, offer, stored: true }],
            at_ms: 1_700_000_000_000,
        }
    }

    #[test]
    fn the_issue_is_linked_exactly_once() {
        let order = OrderId(12);
        for linked in ["说明\n\nCloses #12", "fixes: #12\n说明", "说明\nCLOSES #12  "] {
            assert_eq!(finished(order, linked), linked);
        }
        for not_linked in ["说明", "Closes #1", "Closes #123", "不要写 Closes #12 这样的话", "Closes #"]
        {
            assert_eq!(finished(order, not_linked), format!("{not_linked}\n\nCloses #12"));
        }
    }

    #[test]
    fn a_step_shows_its_files_and_leaves_one_line_in_the_log() {
        let text = step(&lamp());
        assert!(text.contains("做完了") && text.contains("run-7f3k9qabcdef"));
        assert!(text.contains("| 灯\\|正面.png | 1.5 MB | `d41d8cd98f00b204e9800998ecf8427e` |"), "{text}");
        assert_eq!(size(12), "12 字节");
        let line = log_line(&lamp());
        assert_eq!(line.matches('\n').count(), 1);
        assert!(line.contains("\"at\":\"2023-11-14T22:13:20Z\""), "{line}");
        assert_eq!(moment(0), "1970-01-01T00:00:00Z");
    }
}
