#![expect(clippy::unwrap_used, reason = "测试里取不到值就该停下")]

use std::collections::BTreeMap;

use a3_core::{
    Action, AdviceKind, Command, CommandKey, CommandKind, Config, Draft, Event, Factory, Kept, MachineId,
    NewsKind, OpenPull, OrderId, OrderKey, Outcome, Permission, Person, PipelineId, Receipt, Refusal, Run,
    RunId, SessionId, Spec, Stage, Tuning, Wait, Work, Write,
};

const PIPELINES: &str = r#"{"pipelines":{
    "dev":{"name":"开发","when":"改代码","steps":[{"id":"do","output":["code"]},{"id":"ok","human":true}]},
    "poster":{"name":"海报","when":"出图","steps":[{"id":"do","output":["code"]}]}}}"#;

fn machine(name: &str) -> MachineId {
    MachineId::parse(name).unwrap()
}

fn lead() -> MachineId {
    machine("lead-1")
}

fn hand() -> MachineId {
    machine("hand-1")
}

fn someone() -> Person {
    Person::parse("someone").unwrap()
}

fn key(number: u64) -> OrderKey {
    OrderKey::parse(&format!("order-{number:012}")).unwrap()
}

fn says(kind: &str, about: &str, after: &str) -> String {
    format!("结论：{kind}\n哪张：{about}\n流水线：dev\n接着：{after}\n理由：都改灯的颜色。")
}

struct Shop {
    factory: Factory,
    now_ms: u64,
    runs: usize,
    works: BTreeMap<OrderId, Work>,
    looks: Vec<Work>,
    notes: Vec<(OrderId, String)>,
    pulls: Vec<OpenPull>,
}

impl Shop {
    fn new() -> Self {
        let factory = Factory::new([lead(), hand()]);
        let (works, looks, notes, pulls) = (BTreeMap::new(), vec![], vec![], vec![]);
        let mut shop = Self { factory, now_ms: 0, runs: 0, works, looks, notes, pulls };
        let config = Config::parse(PIPELINES, &BTreeMap::new()).unwrap();
        shop.does(Event::Configured { config: Ok(config), commit: Some("abc".to_owned()) });
        shop.appoint(true);
        for machine in [lead(), hand()] {
            shop.does(Event::Connected { machine, version: Some("0.16.0".to_owned()) });
        }
        shop
    }

    fn appoint(&mut self, foreman: bool) {
        let tuning = Tuning { foreman, enabled: false, ..Tuning::default() };
        self.does(Event::Tuned { machine: lead(), tuning });
    }

    fn does(&mut self, event: Event) {
        self.tries(event).unwrap();
    }

    fn tries(&mut self, event: Event) -> Result<Receipt, Refusal> {
        let (receipt, actions) = self.factory.apply(event, self.now_ms)?;
        for action in actions {
            match action {
                Action::Start { order } => {
                    self.runs += 1;
                    let run = RunId::parse(&format!("run-{:012}", self.runs)).unwrap();
                    self.does(Event::Started { order, run });
                }
                Action::Send { machine, work } if work.review => {
                    assert_eq!((machine, work.delivers, work.session.clone()), (lead(), false, None));
                    assert!(
                        work.look == work.order && work.permission == Some(Permission::Auto),
                        "看一眼代码不用人点"
                    );
                    let session = SessionId::parse(&format!("look-{}", work.run)).unwrap();
                    self.does(Event::Attached { run: work.run.clone(), machine: lead(), session });
                    self.looks.push(work);
                }
                Action::Send { machine, work } => {
                    let session = SessionId::parse(&format!("main-{}", work.order.unwrap().0)).unwrap();
                    self.does(Event::Attached { run: work.run.clone(), machine, session });
                    self.works.insert(work.order.unwrap(), work);
                }
                Action::Write(Write::Pull { order, .. }) => {
                    let (pull, template) = (order.0 + 100, String::new());
                    self.does(Event::PullOpened { order, pull, template });
                }
                Action::Write(Write::Look { order, jot }) => {
                    self.notes.push((order, jot.text));
                    self.does(Event::Jotted { order, number: jot.number });
                }
                Action::Write(Write::Cancel { order, .. }) => self.does(Event::Cancelled { order }),
                Action::Write(_)
                | Action::Drop { .. }
                | Action::Reply { .. }
                | Action::Nudge { .. }
                | Action::Tidy { .. }
                | Action::Prepare { .. }
                | Action::Renew { .. } => {}
            }
        }
        if let Some(order) = self.factory.survey() {
            self.does(Event::Surveyed { order, pulls: Ok(self.pulls.clone()) });
        }
        Ok(receipt)
    }

    fn placing(&mut self, number: u64, want: &str, pipeline: Option<&str>) -> Result<Receipt, Refusal> {
        let text = |text: &str| text.to_owned();
        let draft = Draft {
            title: format!("第 {number} 张"),
            want: text(want),
            skip: text("别的"),
            done: text("看得见"),
        };
        let (spec, pipeline) =
            (Spec::parse(draft).unwrap(), pipeline.map(|id| PipelineId::parse(id).unwrap()));
        self.tries(Event::Placed { key: key(number), spec, by: someone(), pipeline })
    }

    fn places(&mut self, number: u64, want: &str) {
        self.placing(number, want, Some("dev")).unwrap();
        self.does(Event::Opened { key: key(number), order: OrderId(number) });
    }

    fn hears(&mut self, answer: &str) {
        let run = self.looks.last().unwrap().run.clone();
        let session = SessionId::parse(&format!("look-{run}")).unwrap();
        let outcome = Outcome::Answered { session, answer: answer.to_owned() };
        self.does(Event::Finished { run, machine: lead(), outcome });
    }

    fn orders(&mut self, number: u64, key: usize, command: Command) -> Result<Receipt, Refusal> {
        let key = CommandKey::parse(&format!("cmd-{key:012}")).unwrap();
        let run = RunId::parse(&format!("run-c{key:0>11}").replace("cmd-", ""))
            .unwrap_or_else(|_| RunId::parse(&format!("run-9{:011}", self.runs)).unwrap());
        self.tries(Event::Commanded { order: OrderId(number), key, by: someone(), command, run })
    }

    fn at(&self, number: u64) -> &Stage {
        &self.factory.order(OrderId(number)).unwrap().stage
    }

    fn advice(&self, number: u64) -> (AdviceKind, Option<u64>) {
        let look = self.factory.order(OrderId(number)).unwrap().look.as_ref().unwrap();
        look.advice.as_ref().map(|advice| (advice.kind, advice.about)).unwrap()
    }

    fn is_working(&self, number: u64) -> bool {
        matches!(self.at(number), Stage::Working { .. })
    }

    fn merges(&mut self, number: u64) {
        let kept = self.factory.order(OrderId(number)).unwrap().clone();
        let found = a3_core::Found {
            id: kept.id,
            key: kept.key,
            spec: kept.spec,
            by: kept.by,
            pipeline: Ok(kept.pipeline),
            commit: kept.commit,
            closed: true,
            pull: kept.pull.map(|number| a3_core::Pull { number, state: a3_core::PullState::Merged }),
            attempts: vec![],
            answers: vec![],
            remarks: vec![],
            look: None,
            at_ms: 0,
        };
        self.does(Event::Found { orders: vec![found] });
    }
}

#[test]
fn nothing_starts_before_the_foreman_has_looked_and_what_it_sees_is_complete() {
    let mut shop = Shop::new();
    shop.pulls = vec![OpenPull {
        number: 7,
        title: "换灯泡".to_owned(),
        body: "把灯泡换成黄的".to_owned(),
        files: vec!["lamp.rs".to_owned()],
    }];
    shop.places(12, "把灯改成蓝的");
    assert_eq!(*shop.at(12), Stage::Looking);
    assert_eq!(
        shop.factory.order(OrderId(12)).unwrap().can(),
        [CommandKind::Start, CommandKind::Say, CommandKind::Cancel]
    );
    let text = shop.looks[0].text.clone();
    for part in [
        "新订单 #12：第 12 张",
        "把灯改成蓝的",
        "#7 换灯泡",
        "把灯泡换成黄的",
        "改了：lamp.rs",
        "- dev：开发",
    ] {
        assert!(text.contains(part), "少了 {part}：{text}");
    }
    shop.hears(&says("开工", "无", "无"));
    assert!(shop.is_working(12));
    assert_eq!(shop.notes, [(OrderId(12), "工头看过了：可以开工。都改灯的颜色。".to_owned())]);

    shop.places(20, "把灯改成红的");
    let text = &shop.looks[1].text;
    assert!(text.contains("### #12 第 12 张\n正在「do」") && !text.contains("### #20"), "{text}");
}

#[test]
fn two_orders_at_once_are_looked_at_in_turn_and_only_the_later_one_is_held() {
    let mut shop = Shop::new();
    for number in [12, 20] {
        shop.places(number, "把灯改成蓝的");
    }
    assert_eq!(shop.looks.len(), 1, "一次只看一张");
    assert!(!shop.looks[0].text.contains("第 20 张"), "后下的不拿来说前面的");
    assert_eq!(shop.factory.wait(shop.factory.order(OrderId(20)).unwrap()), Some(Wait::Busy));
    shop.hears(&says("开工", "无", "无"));
    assert!(shop.looks[1].text.contains("第 12 张"));
    shop.hears(&says("重复", "#12", "无"));
    assert!(shop.is_working(12) && *shop.at(20) == Stage::Advised);
    assert_eq!(shop.advice(20), (AdviceKind::Same, Some(12)));
}

#[test]
fn a_stopped_order_can_be_explained_started_or_handed_over() {
    let mut shop = Shop::new();
    shop.places(12, "把灯改成蓝的");
    shop.hears(&says("开工", "无", "无"));
    shop.places(20, "灯要再亮一点");
    shop.hears(&says("说不清", "无", "无"));
    assert_eq!(shop.advice(20), (AdviceKind::Unclear, None));
    assert!(!shop.factory.order(OrderId(20)).unwrap().can().contains(&CommandKind::Hand));
    shop.orders(20, 1, Command::Say { note: "亮度加倍".to_owned(), now: false }).unwrap();
    assert!(shop.looks.last().unwrap().text.contains("亮度加倍"), "补充了就再看一遍");
    shop.hears(&says("转给老单", "#112", "无"));
    assert_eq!(shop.advice(20), (AdviceKind::Belongs, Some(12)), "说 PR 号也认得");

    let hand = Command::Hand { to: OrderId(12), now: true };
    assert_eq!(
        shop.orders(20, 2, Command::Hand { to: OrderId(20), now: true }),
        Err(Refusal::UnknownOrder(OrderId(20)))
    );
    assert_eq!(shop.orders(20, 3, hand.clone()), Ok(Receipt::Applied));
    assert_eq!(shop.orders(20, 3, hand), Ok(Receipt::AlreadyDone));
    assert_eq!(*shop.at(20), Stage::Cancelled);
    assert_eq!(shop.notes.last().unwrap(), &(OrderId(20), "转给了 #12。".to_owned()));
    let remarks = &shop.factory.order(OrderId(12)).unwrap().remarks;
    assert!(
        remarks.len() == 1
            && remarks[0].text.contains("灯要再亮一点")
            && remarks[0].text.contains("亮度加倍")
    );

    shop.places(30, "把灯改成绿的");
    shop.hears(&says("冲突", "#12", "无"));
    shop.orders(30, 4, Command::Start { pipeline: Some(PipelineId::parse("poster").unwrap()) }).unwrap();
    assert!(shop.is_working(30));
    assert_eq!(shop.factory.order(OrderId(30)).unwrap().pipeline.name, "海报");
    assert_eq!(shop.notes.last().unwrap().1, "someone 让它直接开工，走「海报」。");
}

#[test]
fn handing_over_to_an_order_that_waits_for_a_person_sends_it_back() {
    let mut shop = Shop::new();
    shop.places(12, "把灯改成蓝的");
    shop.hears(&says("开工", "无", "无"));
    shop.places(20, "灯要再亮一点");
    shop.hears(&says("转给老单", "#12", "无"));
    let run = shop.works[&OrderId(12)].run.clone();
    let reason = "电脑坏了".to_owned();
    shop.does(Event::Finished { run, machine: hand(), outcome: Outcome::Failed { session: None, reason } });
    let attempt = shop.factory.order(OrderId(12)).unwrap().attempts[0].run.clone();
    shop.does(Event::Recorded { order: OrderId(12), run: attempt });
    assert!(matches!(shop.at(12), Stage::Stopped { .. }));
    shop.orders(20, 1, Command::Hand { to: OrderId(12), now: true }).unwrap();
    let last = shop.factory.order(OrderId(12)).unwrap().attempts.last().unwrap();
    assert!(last.by.is_some() && last.back.is_some() && last.note.contains("灯要再亮一点"), "{last:?}");
}

#[test]
fn only_what_came_first_is_shown_and_the_foreman_alone_is_enough() {
    let mut shop = Shop::new();
    shop.does(Event::Disconnected { machine: hand() });
    for number in [12, 20] {
        shop.places(number, "灯");
        shop.hears(&says("说不清", "无", "无"));
    }
    assert_eq!(shop.looks.len(), 2, "干活的都不在，也照样看");
    shop.orders(12, 1, Command::Say { note: "蓝的".to_owned(), now: false }).unwrap();
    assert!(!shop.looks[2].text.contains("第 20 张"), "后下的还没开工，不拿来说前面的");
    shop.hears(&says("说不清", "无", "无"));
    shop.orders(20, 2, Command::Say { note: "红的".to_owned(), now: false }).unwrap();
    assert!(shop.looks[3].text.contains("第 12 张") && shop.looks[3].text.contains("蓝的"));
}

#[test]
fn a_waiting_order_starts_by_itself_once_the_other_is_merged() {
    let mut shop = Shop::new();
    for (number, answer) in
        [(12, says("开工", "无", "无")), (20, says("等", "#12", "无")), (30, says("等", "#20", "无"))]
    {
        shop.places(number, "灯");
        shop.hears(&answer);
    }
    assert_eq!(
        (shop.at(20), shop.at(30)),
        (&Stage::Waiting { on: OrderId(12) }, &Stage::Waiting { on: OrderId(20) })
    );
    shop.merges(12);
    assert!(shop.is_working(20) && !shop.is_working(30), "一张接一张");
    shop.orders(20, 1, Command::Cancel).unwrap();
    assert_eq!(*shop.at(30), Stage::Looking, "等的那张撤了，再看一遍");
    shop.hears(&says("开工", "无", "#12"));
    assert!(shop.is_working(30));
    let text = &shop.works[&OrderId(30)].text;
    assert!(
        text.contains("## 接着的老单") && text.contains("#12「第 12 张」") && text.contains("#112"),
        "{text}"
    );
}

#[test]
fn orders_never_wait_for_each_other() {
    let mut shop = Shop::new();
    shop.places(12, "灯");
    shop.hears(&says("说不清", "无", "无"));
    shop.places(20, "灯罩");
    shop.hears(&says("等", "#12", "无"));
    shop.orders(12, 1, Command::Say { note: "蓝的".to_owned(), now: false }).unwrap();
    assert!(!shop.looks.last().unwrap().text.contains("第 20 张"), "在等它的不列出来");
    shop.hears(&says("等", "#20", "无"));
    shop.hears(&says("等", "#20", "无"));
    assert_eq!(shop.advice(12).0, AdviceKind::Failed);
    shop.orders(12, 2, Command::Start { pipeline: None }).unwrap();
    assert!(shop.is_working(12));
}

#[test]
fn whatever_the_foreman_says_about_finished_or_unknown_orders_makes_sense() {
    let cases = [
        ("转给老单", "#12", Some("go")),
        ("等", "#12", Some("go")),
        ("重复", "#12", Some("same")),
        ("重复", "#99", None),
        ("等", "#7", Some("wait")),
        ("看着办", "无", None),
        ("等", "#20", None),
    ];
    for (kind, about, expected) in cases {
        let mut shop = Shop::new();
        shop.places(12, "灯");
        shop.hears(&says("开工", "无", "无"));
        shop.merges(12);
        shop.pulls =
            vec![OpenPull { number: 7, title: "灯泡".to_owned(), body: String::new(), files: vec![] }];
        shop.places(20, "灯再亮一点");
        shop.hears(&says(kind, about, "无"));
        if expected.is_none() {
            assert_eq!((shop.at(20), shop.looks.len()), (&Stage::Looking, 3), "说不通就自己再看一次");
            shop.hears(&says(kind, about, "无"));
        }
        match expected {
            Some("go") => assert!(shop.is_working(20), "{kind}"),
            Some("same") => assert_eq!(shop.advice(20), (AdviceKind::Same, Some(12))),
            Some(_) => {
                assert_eq!((shop.at(20), shop.advice(20)), (&Stage::Advised, (AdviceKind::Wait, Some(7))));
            }
            None => assert_eq!((shop.at(20), shop.advice(20).0), (&Stage::Advised, AdviceKind::Failed)),
        }
        let can = shop.factory.order(OrderId(20)).unwrap().can();
        assert_eq!(can.contains(&CommandKind::Hand), expected == Some("same"), "不是工厂的单转不过去");
    }
}

#[test]
fn the_foreman_picks_the_pipeline_only_when_asked_to() {
    let mut shop = Shop::new();
    shop.placing(12, "画一张海报", None).unwrap();
    assert_eq!(shop.placing(12, "画一张海报", None), Ok(Receipt::AlreadyDone));
    shop.does(Event::Opened { key: key(12), order: OrderId(12) });
    shop.hears(&says("开工", "无", "无").replace("dev", "poster"));
    let order = shop.factory.order(OrderId(12)).unwrap();
    assert_eq!((order.pipeline.name.as_str(), shop.is_working(12)), ("海报", true));
    shop.places(20, "画一张海报");
    shop.hears(&says("开工", "无", "无").replace("dev", "poster"));
    let order = shop.factory.order(OrderId(20)).unwrap();
    let advised = order.look.as_ref().unwrap().advice.as_ref().unwrap().pipeline.as_ref();
    assert_eq!((order.pipeline.name.as_str(), advised.map(PipelineId::as_str)), ("开发", Some("poster")));
    shop.placing(30, "随便", None).unwrap();
    shop.does(Event::Opened { key: key(30), order: OrderId(30) });
    shop.hears(&says("开工", "无", "无").replace("dev", "没有的"));
    shop.hears(&says("开工", "无", "无").replace("dev", "没有的"));
    assert_eq!(shop.advice(30).0, AdviceKind::Failed);
    shop.appoint(false);
    assert_eq!(shop.placing(40, "随便", None), Err(Refusal::NoForeman));
}

#[test]
fn a_foreman_that_is_away_slow_or_broken_never_locks_an_order() {
    let mut shop = Shop::new();
    shop.does(Event::Disconnected { machine: lead() });
    shop.places(12, "灯");
    assert!(shop.looks.is_empty());
    assert_eq!(shop.factory.wait(shop.factory.order(OrderId(12)).unwrap()), Some(Wait::Away));
    shop.orders(12, 1, Command::Start { pipeline: None }).unwrap();
    assert!(shop.is_working(12), "不在线也能直接开工");

    shop.does(Event::Connected { machine: lead(), version: Some("0.16.0".to_owned()) });
    shop.places(20, "灯罩");
    let run = shop.looks[0].run.clone();
    let failed = Outcome::Failed { session: None, reason: "模型用不了".to_owned() };
    shop.does(Event::Finished { run, machine: lead(), outcome: failed });
    assert_eq!((shop.at(20), shop.advice(20).0), (&Stage::Advised, AdviceKind::Failed));
    shop.orders(20, 2, Command::Retry { note: String::new() }).unwrap();
    assert_eq!((shop.at(20), shop.looks.len()), (&Stage::Looking, 2), "没看成就再看一遍");
    shop.hears(&says("开工", "无", "无"));

    shop.places(30, "灯座");
    shop.now_ms += 9 * 60_000;
    shop.does(Event::Ticked);
    assert_eq!(*shop.at(30), Stage::Looking);
    shop.now_ms += 60_000;
    shop.does(Event::Ticked);
    assert_eq!((shop.at(30), shop.advice(30).0), (&Stage::Advised, AdviceKind::Failed), "看太久了就不等");

    shop.places(40, "灯泡");
    shop.appoint(false);
    assert!(shop.is_working(40), "没有工头了，照原来的做");
    shop.places(50, "灯绳");
    assert!(shop.is_working(50) && shop.factory.order(OrderId(50)).unwrap().look.is_none());
}

#[test]
fn a_look_in_progress_survives_a_restart_and_a_late_report_changes_nothing() {
    let mut shop = Shop::new();
    shop.places(12, "灯");
    let look = shop.looks[0].clone();
    let orders: Vec<_> = shop.factory.orders().cloned().collect();
    let runs: Vec<Run> = shop.factory.runs().cloned().collect();
    let machines = shop.factory.machines().map(|(machine, _)| machine.clone()).collect();
    let mut again = Factory::new([]);
    again.restore(Kept { orders, runs, machines, ..Kept::default() }, 0);
    shop.factory = again;
    let config = Config::parse(PIPELINES, &BTreeMap::new()).unwrap();
    shop.does(Event::Configured { config: Ok(config), commit: None });
    shop.does(Event::Connected { machine: hand(), version: Some("0.16.0".to_owned()) });
    let back =
        shop.factory.apply(Event::Connected { machine: lead(), version: Some("0.16.0".to_owned()) }, 0);
    let sent = back
        .unwrap()
        .1
        .into_iter()
        .find_map(|action| if let Action::Send { work, .. } = action { Some(work.run) } else { None });
    assert_eq!(sent.as_ref(), Some(&look.run), "还是那一次，不重新看");
    shop.orders(12, 1, Command::Start { pipeline: None }).unwrap();
    shop.hears(&says("重复", "#1", "无"));
    assert!(shop.is_working(12), "人已经定了，迟到的结论不算");
}

#[test]
fn what_happened_is_told_in_the_news() {
    let mut shop = Shop::new();
    shop.places(12, "灯");
    shop.hears(&says("开工", "无", "无"));
    shop.places(20, "灯罩");
    shop.hears(&says("等", "#12", "无"));
    shop.merges(12);
    let news = shop.factory.take_changes().news;
    let told = |wanted: &dyn Fn(&NewsKind) -> bool| {
        news.iter().any(|news| news.order == OrderId(20) && wanted(&news.kind))
    };
    assert!(told(&|kind| matches!(kind, NewsKind::Looked { advice: AdviceKind::Wait, about: Some(12), .. })));
    assert!(told(&|kind| matches!(kind, NewsKind::Released { on: OrderId(12) })));
}
