use a3_core::{
    Answer, Attempt, Check, Checked, Choice, Code, Edit, File, OrderId, Person, Placing, Remark, StepKind,
    Verdict,
};
use serde_json::json;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const KILO: u64 = 1024;

pub(crate) fn unfinished(order: OrderId) -> String {
    format!("正在做，做完后在这里写说明。\n\n{}", closes(order))
}

pub(crate) fn proposal(edit: &Edit, skills: &[&str], by: &Person) -> String {
    let mut lines = match edit {
        Edit::Remove { pipeline } => {
            vec![format!("删掉流水线 `{pipeline}`。用到的 Skill 都留着，正在做的订单照原来的做完。")]
        }
        Edit::Save { pipeline, .. } => {
            let steps = pipeline.steps.iter().map(|step| match &step.kind {
                StepKind::Human => format!("{}（等人看）", step.name),
                StepKind::Session { .. } => step.name.clone(),
            });
            vec![format!("步骤：{}", steps.collect::<Vec<_>>().join(" → "))]
        }
    };
    if !skills.is_empty() {
        lines.push(format!("改了 Skill：{}", skills.join("、")));
    }
    lines.push(format!("@{by} 在工厂界面里改的。合并后一分钟内生效，只管新下的订单。"));
    lines.join("\n\n")
}

pub(crate) fn finished(order: OrderId, description: &str) -> String {
    if a3_core::closes(order, description) {
        return description.to_owned();
    }
    format!("{description}\n\n{}", closes(order))
}

fn closes(order: OrderId) -> String {
    format!("Closes {order}")
}

pub(crate) fn placed(placing: &Placing) -> String {
    if placing.look.as_ref().is_some_and(|look| look.picks) {
        return format!("由 {} 下单，流水线由工头来定。", placing.by);
    }
    format!("由 {} 下单，走「{}」这条流水线。", placing.by, placing.pipeline.name)
}

pub(crate) fn attempt(attempt: &Attempt, step: &str, back: Option<&str>) -> String {
    let verdict = match attempt.verdict {
        Verdict::Passed => "通过",
        Verdict::Rejected => "没通过",
        Verdict::Blocked => "做不了",
    };
    let back = back.map(|back| format!("，退回「{back}」")).unwrap_or_default();
    let head = match &attempt.by {
        None => {
            let used = attempt.used.as_ref().map(|used| format!(" · 模型 {used}")).unwrap_or_default();
            let (number, run) = (attempt.number, &attempt.run);
            format!("**「{step}」第 {number} 次：{verdict}{back}** · 执行编号 `{run}`{used}")
        }
        Some(by) => format!("**{by} 看了「{step}」：{verdict}{back}**"),
    };
    let mut parts = vec![head];
    if !attempt.note.is_empty() {
        parts.push(attempt.note.clone());
    }
    let cell = |text: &str| text.replace('|', "\\|").replace(['\r', '\n'], " ");
    if !attempt.checks.is_empty() {
        let rows = attempt.checks.iter().map(|Check { what, verdict, note }| {
            let verdict = match verdict {
                Checked::Passed => "通过",
                Checked::Failed => "没过",
                Checked::Untested => "没测",
            };
            format!("| {} | {verdict} | {} |", cell(what), cell(note))
        });
        parts.push(table("| 查了什么 | 结论 | 说明 |\n|---|---|---|", rows));
    }
    if let Some(Code { commit, commits, files, added, removed }) = &attempt.code {
        let short = commit.get(..7).unwrap_or(commit);
        parts.push(format!(
            "代码推到了 {short}：{commits} 个提交，改了 {files} 个文件，加 {added} 行，减 {removed} 行。"
        ));
    }
    if !attempt.files.is_empty() {
        let rows = attempt.files.iter().map(|File { offer, .. }| {
            format!("| {} | {} | `{}` |", cell(offer.name.as_str()), size(offer.bytes), offer.md5)
        });
        parts.push(table("| 产物 | 大小 | md5 |\n|---|---|---|", rows));
    }
    parts.join("\n\n")
}

pub(crate) fn remark(Remark { by, text, .. }: &Remark) -> String {
    format!("**{by} 又说：**\n\n{text}")
}

pub(crate) fn answer(Answer { question, by, text, .. }: &Answer, step: &str) -> String {
    let mut parts = vec![format!("**做「{step}」时问：**\n\n{}", question.text.trim())];
    if !question.choices.is_empty() {
        let choices = question.choices.iter().map(|Choice { label, about }| match about.as_str() {
            "" => format!("- {label}"),
            about => format!("- {label}：{about}"),
        });
        parts.push(choices.collect::<Vec<_>>().join("\n"));
    }
    parts.push(format!("**{by} 答：**\n\n{text}"));
    parts.join("\n\n")
}

fn table(head: &str, rows: impl Iterator<Item = String>) -> String {
    std::iter::once(head.to_owned()).chain(rows).collect::<Vec<_>>().join("\n")
}

fn size(bytes: u64) -> String {
    let units = [(KILO * KILO * KILO, "GB"), (KILO * KILO, "MB"), (KILO, "KB")];
    let fitting = units.into_iter().find(|(unit, _)| bytes >= *unit);
    fitting.map_or_else(
        || format!("{bytes} 字节"),
        |(unit, name)| format!("{}.{} {name}", bytes / unit, bytes % unit * 10 / unit),
    )
}

pub(crate) fn log_line(attempt: &Attempt) -> String {
    let line = json!({
        "at": moment(attempt.at_ms),
        "step": attempt.step,
        "number": attempt.number,
        "run": attempt.run,
        "verdict": attempt.verdict,
        "back": attempt.back,
        "by": attempt.by,
        "note": attempt.note,
        "files": attempt.files.len(),
        "model": attempt.used,
        "commit": attempt.code.as_ref().map(|code| &code.commit),
    });
    format!("{line}\n")
}

pub(crate) fn moment(at_ms: u64) -> String {
    let seconds = i64::try_from(at_ms / 1000).expect("几亿年内都放得下");
    let at = OffsetDateTime::from_unix_timestamp(seconds).ok();
    at.and_then(|at| at.format(&Rfc3339).ok()).expect("现在的时间写得出年月日")
}

pub(crate) fn read_moment(text: &str) -> Option<u64> {
    let at = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    u64::try_from(at.unix_timestamp()).ok().map(|seconds| seconds * 1000)
}

#[cfg(test)]
mod tests {
    use a3_core::{
        Attempt, Check, Checked, Code, File, FileName, Md5, Offer, OrderId, Person, RunId, StepId, Verdict,
    };

    use super::{attempt, finished, log_line, moment, read_moment, size};

    fn lamp() -> Attempt {
        let md5 = Md5::parse("d41d8cd98f00b204e9800998ecf8427e").unwrap();
        let offer = Offer { name: FileName::parse("灯|正面.png").unwrap(), bytes: 1_600_000, md5 };
        let check = Check {
            what: "亮不亮".to_owned(),
            verdict: Checked::Untested,
            note: "没有灯泡\n下次再看".to_owned(),
        };
        Attempt {
            step: StepId::parse("check").unwrap(),
            number: 2,
            run: RunId::parse("run-7f3k9qabcdef").unwrap(),
            verdict: Verdict::Rejected,
            back: Some(StepId::parse("do").unwrap()),
            by: None,
            note: "灯杆歪了".to_owned(),
            checks: vec![check],
            files: vec![File { number: 1, offer, stored: true }],
            at_ms: 1_700_000_000_000,
            used: Some("GPT-6 Luna".to_owned()),
            code: Some(Code {
                commit: "0123456789abcdef".to_owned(),
                commits: 2,
                files: 3,
                added: 40,
                removed: 5,
            }),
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
    fn an_attempt_says_what_happened_and_leaves_one_line_in_the_log() {
        let text = attempt(&lamp(), "检查", Some("做"));
        assert!(
            text.starts_with(
                "**「检查」第 2 次：没通过，退回「做」** · 执行编号 `run-7f3k9qabcdef` · 模型 GPT-6 Luna"
            ),
            "{text}"
        );
        assert!(text.contains("| 亮不亮 | 没测 | 没有灯泡 下次再看 |"), "{text}");
        assert!(text.contains("推到了 0123456：2 个提交，改了 3 个文件，加 40 行，减 5 行"), "{text}");
        assert!(text.contains("| 灯\\|正面.png | 1.5 MB | `d41d8cd98f00b204e9800998ecf8427e` |"), "{text}");
        let by = Attempt { by: Some(Person::parse("someone").unwrap()), ..lamp() };
        assert!(attempt(&by, "检查", Some("做")).starts_with("**someone 看了「检查」：没通过，退回「做」**"));
        assert_eq!(size(12), "12 字节");
        let line = log_line(&lamp());
        assert_eq!(line.matches('\n').count(), 1);
        assert!(line.contains("\"at\":\"2023-11-14T22:13:20Z\""), "{line}");
        assert_eq!(moment(0), "1970-01-01T00:00:00Z");
        assert_eq!(read_moment("2023-11-14T22:13:20Z"), Some(1_700_000_000_000));
    }
}
