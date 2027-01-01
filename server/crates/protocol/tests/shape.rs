use a3_protocol::{Failure, RunResult, Work};
use serde_json::{from_value, json, to_value};

#[test]
fn unknown_fields_are_ignored_and_missing_ones_are_refused() {
    let work: Work =
        from_value(json!({ "run": "r", "text": "好", "delivers": true, "team": false, "later": true }))
            .unwrap();
    let (run, text) = ("r".to_owned(), "好".to_owned());
    let expected = Work {
        run,
        session: None,
        text,
        sheet: None,
        expects: Vec::new(),
        delivers: true,
        team: false,
        model: None,
        branch: None,
        repo: None,
        author: None,
        permission: None,
        review: None,
        look: None,
    };
    assert_eq!(work, expected);
    assert!(from_value::<Work>(json!({ "run": "r" })).is_err());
    assert!(from_value::<Failure>(json!({ "code": "made_up", "message": "" })).is_err());
}

#[test]
fn empty_options_are_left_out() {
    let failed = RunResult::Failed { session: None, reason: "没做成".to_owned() };
    assert_eq!(to_value(failed).unwrap(), json!({ "kind": "failed", "reason": "没做成" }));
}
