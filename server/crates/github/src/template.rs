use a3_core::{Spec, TEMPLATE_LIMIT};

pub(crate) const ISSUE: &str = include_str!("../templates/issue.md");
pub(crate) const PULL: &str = include_str!("../templates/pull.md");

const PARTS: [&str; 3] = ["要做什么", "不做什么", "怎么算做好"];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemplateError {
    #[error("工作仓库的 {path} 里少了 {}", .missing.join("、"))]
    Missing { path: String, missing: Vec<String> },
    #[error("工作仓库的 {path} 太长，最多 {TEMPLATE_LIMIT} 字节")]
    TooLong { path: String },
}

pub(crate) fn sized(path: &str, text: String) -> Result<String, TemplateError> {
    if text.len() <= TEMPLATE_LIMIT {
        Ok(text)
    } else {
        Err(TemplateError::TooLong { path: path.to_owned() })
    }
}

pub(crate) fn front_matter(text: &str) -> Option<&str> {
    let text = text.trim_start_matches('\u{feff}');
    let (head, _) = text.strip_prefix("---")?.split_once("\n---")?;
    text.get(..head.len() + "---\n---".len())
}

pub(crate) fn without_front_matter(text: &str) -> &str {
    let body = text.trim_start_matches('\u{feff}').strip_prefix("---");
    body.and_then(|rest| rest.split_once("\n---")).map_or(text, |(_, body)| body).trim()
}

pub(crate) fn fill(path: &str, template: &str, spec: &Spec) -> Result<String, TemplateError> {
    let mark = |part: &str| format!("{{{{{part}}}}}");
    let missing: Vec<_> =
        PARTS.iter().map(|part| mark(part)).filter(|mark| !template.contains(mark)).collect();
    if !missing.is_empty() {
        return Err(TemplateError::Missing { path: path.to_owned(), missing });
    }
    let mut filled = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once("{{") {
        filled.push_str(before);
        let (name, tail) = after.split_once("}}").unwrap_or((after, ""));
        match name.trim() {
            "要做什么" => filled.push_str(spec.want()),
            "不做什么" => filled.push_str(spec.skip()),
            "怎么算做好" => filled.push_str(spec.done()),
            _ => {
                filled.push_str("{{");
                rest = after;
                continue;
            }
        }
        rest = tail;
    }
    filled.push_str(rest);
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use a3_core::{Draft, Spec, TEMPLATE_LIMIT};

    use super::{ISSUE, TemplateError, fill, sized, without_front_matter};

    fn spec() -> Spec {
        let text = |text: &str| text.to_owned();
        Spec::parse(Draft {
            title: text("灯"),
            want: text("一盏灯，写上 {{不做什么}}"),
            skip: text("开关"),
            done: text("会亮"),
        })
        .unwrap()
    }

    #[test]
    fn the_words_of_the_order_go_where_the_template_says() {
        let template = "# {{ 编号 }}\n{{怎么算做好}}\n{{不做什么}} {{没关上\n{{要做什么}}！";
        let filled = "# {{ 编号 }}\n会亮\n开关 {{没关上\n一盏灯，写上 {{不做什么}}！";
        assert_eq!(fill("a.md", template, &spec()).unwrap(), filled);
        assert!(fill("自带的", ISSUE, &spec()).unwrap().contains("## 怎么算做好\n\n会亮"));
    }

    #[test]
    fn the_front_matter_of_a_skill_is_left_out() {
        assert_eq!(without_front_matter("---\r\nname: do\r\n---\r\n\r\n照着做\n"), "照着做");
        assert_eq!(without_front_matter("照着做\n---\n再看"), "照着做\n---\n再看");
    }

    #[test]
    fn a_template_that_drops_a_part_or_is_too_long_is_refused() {
        let missing = fill("a.md", "{{要做什么}}", &spec()).unwrap_err();
        assert_eq!(missing.to_string(), "工作仓库的 a.md 里少了 {{不做什么}}、{{怎么算做好}}");
        let long = sized("a.md", "x".repeat(TEMPLATE_LIMIT + 1)).unwrap_err();
        assert_eq!(long, TemplateError::TooLong { path: "a.md".to_owned() });
    }
}
