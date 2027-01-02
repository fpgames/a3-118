#![expect(clippy::unwrap_used, reason = "用例里出错就该立刻停下")]

use std::collections::BTreeMap;

use a3_core::{
    Action, Answer, App, Check, Checked, Choice, Ci, CiRun, CiState, Code, Command, CommandKey, CommandKind,
    Config, Delivery, Draft, Engine, Event, Factory, Fast, FileKind, FileName, Found, Kept, Machine,
    MachineId, Md5, Model, News, NewsKind, Offer, Order, OrderId, OrderKey, Outcome, Person, Pipeline,
    PipelineId, Placing, Prompt, PromptKind, Pull, PullState, Question, Receipt, Refusal, Remark, Reply, Run,
    RunId, SessionId, Spec, Stage, StepId, StepKey, Tuning, Verdict, Work, Write,
};
use proptest::prelude::*;

const MINUTE_MS: u64 = 60_000;
const PIPELINES: &str = r#"{"pipelines":{
    "one":{"steps":[{"id":"do","output":["image"]}]},
    "write":{"steps":[{"id":"do","output":["code"]}]},
    "accept":{"steps":[{"id":"write","output":["code"]},{"id":"human","human":true,"back":"write"}]},
    "review":{"maxBack":2,"steps":[{"id":"do"},{"id":"check","name":"检查","team":true,"back":"do"}]},
    "poster":{"steps":[{"id":"sketch"},{"id":"pick","name":"你挑一张","human":true,"back":"sketch"},{"id":"paint"}]},
    "strict":{"steps":[{"id":"do"},{"id":"check"}]}}}"#;

fn mac() -> MachineId {
    MachineId::parse("mac-7").unwrap()
}

fn win() -> MachineId {
    MachineId::parse("win-1").unwrap()
}

fn run(number: usize) -> RunId {
    RunId::parse(&format!("run-{number:012}")).unwrap()
}

fn key(number: usize) -> OrderKey {
    OrderKey::parse(&format!("order-{number:012}")).unwrap()
}

fn command_key(number: usize) -> CommandKey {
    CommandKey::parse(&format!("cmd-{number:012}")).unwrap()
}

fn step(name: &str) -> StepId {
    StepId::parse(name).unwrap()
}

fn session(name: &str) -> SessionId {
    SessionId::parse(name).unwrap()
}

fn someone() -> Person {
    Person::parse("someone").unwrap()
}

fn config() -> Config {
    Config::parse(PIPELINES, &BTreeMap::new()).unwrap()
}

fn pipeline(id: &str) -> Pipeline {
    config().find(&PipelineId::parse(id).unwrap()).unwrap().clone()
}

fn spec(title: &str) -> Spec {
    let text = |text: &str| text.to_owned();
    Spec::parse(Draft {
        title: text(title), want: text("一盏灯"), skip: text("开关"), done: text("会亮")
    })
    .unwrap()
}

fn placed(number: usize, title: &str, pipeline: &str) -> Event {
    let pipeline = PipelineId::parse(pipeline).unwrap();
    Event::Placed { key: key(number), spec: spec(title), by: someone(), pipeline: Some(pipeline) }
}

fn says(verdict: Verdict, by: &str, note: &str) -> Outcome {
    says_for(12, verdict, by, note)
}

fn says_for(order: u64, verdict: Verdict, by: &str, note: &str) -> Outcome {
    let description = (verdict == Verdict::Passed && by == "main")
        .then(|| format!("## 做了什么\n一盏灯\n\nCloses #{order}"));
    Outcome::Delivered(Delivery {
        session: session(by),
        verdict,
        note: note.to_owned(),
        checks: vec![],
        title: None,
        description,
        used: None,
    })
}

struct Shop {
    factory: Factory,
    runs: usize,
    now_ms: u64,
    sent: Vec<Work>,
    writes: Vec<Write>,
    news: Vec<NewsKind>,
    dropped: Vec<RunId>,
    replies: Vec<Reply>,
    nudges: Vec<Reply>,
    tidied: Vec<(RunId, SessionId)>,
    saved: Disk,
}

impl Shop {
    fn new(pipeline: &str) -> Self {
        let mut shop = Self::empty();
        shop.does(placed(1, "灯", pipeline));
        shop.does(Event::Opened { key: key(1), order: OrderId(12) });
        shop.does(pull_opened(12));
        shop
    }

    fn empty() -> Self {
        let factory = Factory::new([mac(), win()]);
        let mut shop = Self {
            factory,
            runs: 0,
            now_ms: 0,
            sent: vec![],
            writes: vec![],
            news: vec![],
            dropped: vec![],
            replies: vec![],
            nudges: vec![],
            tidied: vec![],
            saved: Disk::default(),
        };
        shop.does(Event::Configured { config: Ok(config()), commit: Some("abc".to_owned()) });
        shop.does(Event::Connected { machine: mac(), version: None });
        shop
    }

    fn tries(&mut self, event: Event) -> Result<Receipt, Refusal> {
        let (receipt, actions) = self.factory.apply(event, self.now_ms)?;
        let news = self.saved.keep(&mut self.factory);
        self.news.extend(news.into_iter().map(|news| news.kind));
        self.saved.has_all_of(&self.factory);
        for action in actions {
            match action {
                Action::Send { work, .. } => {
                    let main = if work.review {
                        session(&format!("independent-{}", work.run))
                    } else {
                        work.session.clone().unwrap_or_else(|| session("main"))
                    };
                    self.sent.push(work.clone());
                    self.tries(Event::Attached { run: work.run, machine: mac(), session: main }).unwrap();
                }
                Action::Start { order } => {
                    self.runs += 1;
                    self.tries(Event::Started { order, run: run(self.runs) }).unwrap();
                }
                Action::Write(write) => self.writes.push(write),
                Action::Drop { run, .. } => self.dropped.push(run),
                Action::Tidy { run, session, .. } => self.tidied.push((run, session)),
                Action::Reply { reply, .. } => self.replies.push(reply),
                Action::Nudge { remark, .. } => self.nudges.push(remark),
                Action::Prepare { .. } | Action::Renew { .. } => {}
            }
        }
        Ok(receipt)
    }

    fn does(&mut self, event: Event) {
        assert_eq!(self.tries(event), Ok(Receipt::Applied));
    }

    fn ignores(&mut self, event: Event) {
        let before = self.order().clone();
        assert_eq!(self.tries(event), Ok(Receipt::AlreadyDone));
        assert_eq!(*self.order(), before);
    }

    fn order(&self) -> &Order {
        self.factory.order(OrderId(12)).unwrap()
    }

    fn delivers(&mut self, outcome: Outcome) -> Result<Receipt, Refusal> {
        let run = run(self.runs);
        self.tries(Event::Finished { run, machine: mac(), outcome })
    }

    fn writes_down(&mut self) {
        let Some(Write::Attempt { order, attempt, .. }) = self.writes.last().cloned() else {
            panic!("应该在记结果，却是 {:?}", self.writes.last())
        };
        self.does(Event::Recorded { order, run: attempt.run });
    }

    fn passes(&mut self, by: &str) {
        self.delivers(says(Verdict::Passed, by, "好了")).unwrap();
        self.writes_down();
    }

    fn rejects(&mut self, by: &str, note: &str) {
        self.delivers(says(Verdict::Rejected, by, note)).unwrap();
        self.writes_down();
    }

    fn command(&mut self, number: usize, command: Command) -> Result<Receipt, Refusal> {
        let (order, key, by) = (OrderId(12), command_key(number), someone());
        self.tries(Event::Commanded { order, key, by, command, run: run(1000 + number) })
    }

    fn at(&self) -> String {
        match &self.order().stage {
            Stage::Working { step, .. } => format!("在做 {step}"),
            Stage::Queued { step, .. } => format!("等着做 {step}"),
            Stage::Asking { step } => format!("等人 {step}"),
            Stage::Stopped { reason, .. } => format!("停下 {reason}"),
            Stage::Looking
            | Stage::Advised
            | Stage::Waiting { .. }
            | Stage::Opening
            | Stage::Recording
            | Stage::Finishing
            | Stage::Ready
            | Stage::Cancelling
            | Stage::Merged
            | Stage::Cancelled => format!("{:?}", self.order().stage),
        }
    }
}

fn pull_opened(order: u64) -> Event {
    Event::PullOpened { order: OrderId(order), pull: order + 1, template: "## 做了什么".to_owned() }
}

#[test]
fn an_order_walks_every_step_and_one_main_session_does_it_all() {
    let mut shop = Shop::new("review");
    let first = shop.sent.last().unwrap().clone();
    assert_eq!((first.session, first.delivers, first.team), (None, true, false));
    for part in ["会亮", "第 1 次", "## 做了什么", "#12"] {
        assert!(first.text.contains(part), "{part}");
    }
    shop.passes("main");
    let second = shop.sent.last().unwrap().clone();
    assert_eq!((second.session, second.team), (Some(session("main")), true));
    assert!(second.text.contains("第一句说结果"));
    assert!(
        second.text.contains("worker_permission_mode 一定写 auto")
            && second.text.contains("「do」第 1 次，通过：好了")
    );
    assert!(!second.text.contains("## PR 说明"));
    let sheet = second.sheet.clone().unwrap();
    assert!(sheet.starts_with("# 任务单\n") && sheet.contains("会亮") && !sheet.contains("cindy_orca"));
    assert!(second.text.ends_with(&sheet) && first.sheet.is_none());
    let arranged = second.text.split("# 任务单").next().unwrap();
    assert!(!arranged.contains('你'), "两个会话都会看到这段话，说「你」分不清是谁：{arranged}");
    shop.passes("worker");
    assert_eq!(shop.writes.last(), Some(&Write::Ready { order: OrderId(12), pull: 13 }));
    shop.does(Event::Readied { order: OrderId(12) });
    assert_eq!(shop.order().stage, Stage::Ready);
    let told: Vec<_> = shop
        .news
        .iter()
        .map(|news| format!("{news:?}").split([' ', '{']).next().unwrap().to_owned())
        .collect();
    let expected = [
        "Placed",
        "PullOpened",
        "Queued",
        "Started",
        "Delivered",
        "Queued",
        "Started",
        "Delivered",
        "Finished",
    ];
    assert_eq!(told, expected);
}

#[test]
fn a_rejection_goes_back_with_the_words_and_stops_at_the_limit() {
    let mut shop = Shop::new("review");
    for round in 1..=2 {
        shop.passes("main");
        shop.rejects("worker", &format!("第 {round} 个毛病"));
        assert_eq!(shop.at(), "在做 do");
        assert!(shop.sent.last().unwrap().text.contains(&format!("没通过：第 {round} 个毛病")));
    }
    shop.passes("main");
    shop.rejects("worker", "还是不行");
    assert_eq!(shop.at(), "停下 「检查」退回了 2 次还没通过。还是不行");
    assert_eq!(shop.order().returns(), 3);
    shop.command(1, Command::Retry { note: "这次先画草稿".to_owned() }).unwrap();
    assert_eq!(shop.at(), "在做 do");
    assert!(shop.sent.last().unwrap().text.contains("下单人补充：这次先画草稿"));
    shop.passes("main");
    shop.rejects("worker", "再改改");
    assert_eq!(shop.at(), "在做 do");
}

#[test]
fn a_rejection_without_a_way_back_and_a_blocked_step_stop() {
    let mut shop = Shop::new("strict");
    shop.passes("main");
    shop.rejects("main", "没过");
    assert_eq!(shop.at(), "停下 「check」没通过。没过");
    shop.command(1, Command::Retry { note: String::new() }).unwrap();
    assert_eq!(shop.at(), "在做 check");
    shop.delivers(says(Verdict::Blocked, "main", "缺权限")).unwrap();
    shop.writes_down();
    assert_eq!(shop.at(), "停下 「check」做不了。缺权限");
    assert_eq!(shop.order().can(), [CommandKind::Retry, CommandKind::Back, CommandKind::Cancel]);
    shop.command(2, Command::Back { to: step("do"), note: "从头来".to_owned() }).unwrap();
    shop.writes_down();
    assert_eq!(shop.at(), "在做 do");
}

#[test]
fn a_broken_session_stops_the_order_and_a_lost_one_is_replaced() {
    let mut shop = Shop::new("review");
    shop.passes("main");
    let broken = Outcome::Failed { session: Some(session("main")), reason: "会话被打断了".to_owned() };
    shop.delivers(broken).unwrap();
    shop.writes_down();
    assert_eq!(shop.at(), "停下 「检查」做不了。会话被打断了");
    shop.command(1, Command::Retry { note: String::new() }).unwrap();
    assert_eq!(shop.sent.last().unwrap().session, Some(session("main")));
    shop.delivers(Outcome::Failed { session: None, reason: "会话找不到了".to_owned() }).unwrap();
    shop.writes_down();
    shop.command(2, Command::Retry { note: String::new() }).unwrap();
    assert_eq!(shop.sent.last().unwrap().session, None);
}

#[test]
fn a_person_is_asked_only_where_the_pipeline_says() {
    let mut shop = Shop::new("poster");
    assert_eq!(shop.command(1, Command::Approve { note: String::new() }), Err(Refusal::NotNow(OrderId(12))));
    shop.passes("main");
    assert_eq!(shop.at(), "等人 pick");
    let back = |to: &str, note: &str| Command::Back { to: step(to), note: note.to_owned() };
    assert_eq!(shop.command(2, back("sketch", " ")), Err(Refusal::NoReason));
    assert_eq!(shop.command(2, back("paint", "x")), Err(Refusal::NoSuchStep(step("paint"))));
    assert_eq!(shop.command(2, back("pick", "x")), Err(Refusal::NoSuchStep(step("pick"))));
    shop.command(2, back("sketch", "都太冷了")).unwrap();
    shop.writes_down();
    assert!(shop.sent.last().unwrap().text.contains("「你挑一张」第 1 次，下单人写的，没通过：都太冷了"));
    shop.passes("main");
    shop.command(3, Command::Approve { note: "要第二张".to_owned() }).unwrap();
    shop.writes_down();
    assert_eq!(shop.at(), "在做 paint");
    assert!(shop.sent.last().unwrap().text.contains("要第二张"));
    shop.passes("main");
    shop.does(Event::Readied { order: OrderId(12) });
    shop.command(4, back("paint", "灯再亮一点")).unwrap();
    shop.writes_down();
    assert_eq!(shop.at(), "在做 paint");
}

#[test]
fn the_pull_request_is_named_and_described_again_whenever_the_work_changed() {
    let mut shop = Shop::new("review");
    let first = shop.sent.last().unwrap().text.clone();
    for part in
        ["标题写在 title 里", "单独写一行「Closes #12」", "放在模板允许的地方", "交之前先跑通", "## 做了什么"]
    {
        assert!(first.contains(part), "{part}");
    }
    let Outcome::Delivered(good) = says(Verdict::Passed, "main", "好了") else { panic!() };
    let named = |title: &str, description: Option<&str>| {
        Outcome::Delivered(Delivery {
            title: Some(title.to_owned()),
            description: description.map(ToOwned::to_owned),
            ..good.clone()
        })
    };
    let written = |shop: &Shop| match shop.writes.last() {
        Some(Write::Attempt { title, description, .. }) => (title.clone(), description.clone()),
        other => panic!("{other:?}"),
    };
    shop.delivers(named("[功能] 会亮的灯", Some("## 做了什么\n一盏灯\n\nCloses #12"))).unwrap();
    let expected = (Some("[功能] 会亮的灯".to_owned()), Some("## 做了什么\n一盏灯\n\nCloses #12".to_owned()));
    assert_eq!(written(&shop), expected);
    shop.writes_down();
    shop.delivers(says(Verdict::Rejected, "worker", "不够亮")).unwrap();
    assert_eq!(written(&shop), (None, None), "上一次的不再写一遍");
    shop.writes_down();

    let again = shop.sent.last().unwrap().text.clone();
    assert!(again.contains("交完整的新的") && !again.contains("## 做了什么"), "{again}");
    shop.delivers(named("[功能] 更亮的灯", None)).unwrap();
    assert_eq!(written(&shop), (Some("[功能] 更亮的灯".to_owned()), None));

    let mut shop = Shop::new("poster");
    shop.delivers(named("[功能] 草图", Some("Closes #12\n草图"))).unwrap();
    shop.writes_down();
    shop.command(1, Command::Approve { note: String::new() }).unwrap();
    assert_eq!(written(&shop), (None, None), "人点满意时，不把以前的标题再写一遍");
}

#[test]
fn who_may_deliver_what_is_checked() {
    let mut shop = Shop::new("review");
    let answered = Outcome::Answered { session: session("main"), answer: "好了".to_owned() };
    assert_eq!(shop.delivers(answered), Err(Refusal::NotDelivered));
    assert_eq!(shop.delivers(says(Verdict::Passed, "worker", "好了")), Err(Refusal::OnlyByMain));
    assert_eq!(shop.delivers(says(Verdict::Passed, "main", " ")), Err(Refusal::BadNote));
    let Outcome::Delivered(good) = says(Verdict::Passed, "main", "好了") else { panic!() };
    let bare = Delivery { description: None, ..good.clone() };
    assert_eq!(shop.delivers(Outcome::Delivered(bare)), Err(Refusal::NoDescription));
    for text in ["好了", "Closes #1", "Closes #123", "不要写 Closes #12 这样的话", "Closes #12 和别的"]
    {
        let loose = Delivery { description: Some(text.to_owned()), ..good.clone() };
        assert_eq!(shop.delivers(Outcome::Delivered(loose)), Err(Refusal::Unlinked(OrderId(12))), "{text}");
    }
    for title in [" ".to_owned(), "一行\n两行".to_owned(), "长".repeat(201)] {
        let odd = Delivery { title: Some(title), ..good.clone() };
        assert_eq!(shop.delivers(Outcome::Delivered(odd)), Err(Refusal::BadTitle));
    }
    let check = Check { what: String::new(), verdict: Checked::Passed, note: String::new() };
    let vague = Delivery { checks: vec![check], ..good };
    assert_eq!(shop.delivers(Outcome::Delivered(vague)), Err(Refusal::BadChecks));
    shop.passes("main");
    assert_eq!(shop.delivers(says(Verdict::Passed, "main", "我替它说通过")), Err(Refusal::NotByMain));
    assert_eq!(shop.delivers(says(Verdict::Rejected, "main", "我替它说不行")), Err(Refusal::NotByMain));
    shop.passes("worker");
}

fn model() -> Model {
    let text = |text: &str| text.to_owned();
    Model {
        engine: Engine::Codex,
        provider: text("coast"),
        model: text("coast-3"),
        effort: String::new(),
        fast: Fast::Ultra,
        device: None,
        group: None,
        name: text("Coast 3"),
        source: text("Coast"),
    }
}

#[test]
fn the_task_says_exactly_which_model_the_worker_must_use() {
    let step = (PipelineId::parse("review").unwrap(), step("check"));
    let parts = |chosen: Model| {
        let mut shop = Shop::empty();
        shop.does(Event::Chosen { step: step.clone(), model: Some(chosen) });
        shop.does(placed(1, "灯", "review"));
        shop.does(Event::Opened { key: key(1), order: OrderId(12) });
        shop.does(pull_opened(12));
        shop.passes("main");
        let text = shop.sent.last().unwrap().text.clone();
        let parts = text.lines().filter_map(|line| line.strip_prefix("- ")).map(ToOwned::to_owned);
        parts.filter(|line| !line.starts_with('「')).collect::<Vec<_>>()
    };
    let own =
        ["agent：codex", "provider_id：coast", "model：coast-3", "agent_device_id：local", "fast：ultrafast"];
    assert_eq!(parts(model()), own);
    let grouped = Model { group: Some("group-1".to_owned()), effort: "high".to_owned(), ..model() };
    assert_eq!(parts(grouped), ["model_group：group-1", "effort：high", "fast：ultrafast"]);
    let boat = Model { engine: Engine::Acp, fast: Fast::Off, ..model() };
    assert_eq!(parts(boat), ["agent：acp", "provider_id：coast", "model：coast-3", "agent_device_id：local"]);
}

#[test]
fn a_broken_model_is_refused_everywhere() {
    let mut shop = Shop::empty();
    let nameless = Model { model: String::new(), ..model() };
    let long = Model { provider: "x".repeat(300), ..model() };
    let odd = Model { device: Some("a\nb".to_owned()), ..model() };
    for broken in [nameless, long, odd] {
        let tuning = Tuning { model: Some(broken.clone()), ..Tuning::default() };
        assert_eq!(shop.tries(Event::Tuned { machine: mac(), tuning }), Err(Refusal::BadTuning));
        let step = (PipelineId::parse("review").unwrap(), step("check"));
        assert_eq!(shop.tries(Event::Chosen { step, model: Some(broken) }), Err(Refusal::BadModel));
    }
    let tuning = Tuning { model: Some(model()), ..Tuning::default() };
    shop.does(Event::Tuned { machine: mac(), tuning });
}

#[test]
fn the_main_session_says_so_when_no_worker_can_be_opened() {
    let mut shop = Shop::new("review");
    shop.passes("main");
    shop.delivers(says(Verdict::Blocked, "main", "协同会话开不了：来源不可用")).unwrap();
    shop.writes_down();
    let Stage::Stopped { reason, .. } = &shop.order().stage else { panic!("应该停下来") };
    assert!(reason.contains("协同会话开不了：来源不可用"), "{reason}");
}

#[test]
fn passing_needs_the_files_but_giving_up_does_not() {
    let mut shop = Shop::new("one");
    let passed = says(Verdict::Passed, "main", "好了");
    assert_eq!(shop.delivers(passed.clone()), Err(Refusal::MissingFiles(vec![FileKind::Image])));
    let md5 = Md5::parse(&"0".repeat(32)).unwrap();
    let offers = vec![Offer { name: FileName::parse("灯.png").unwrap(), bytes: 1, md5 }];
    shop.does(Event::Offered { run: run(1), machine: mac(), offers });
    shop.does(Event::Stored { run: run(1), machine: mac(), numbers: vec![1] });
    shop.delivers(passed).unwrap();
    assert_eq!(shop.order().attempts.first().unwrap().files.len(), 1);
    assert!(shop.factory.file(&run(1), 1).is_some() && shop.factory.file(&run(1), 2).is_none());
    let mut shop = Shop::new("one");
    shop.delivers(says(Verdict::Blocked, "main", "画不了")).unwrap();
}

#[test]
fn a_later_step_can_fetch_the_newest_files_of_the_earlier_ones() {
    let mut shop = Shop::new("review");
    let md5 = Md5::parse(&"0".repeat(32)).unwrap();
    for number in [1, 3] {
        let offers = vec![Offer { name: FileName::parse("灯.png").unwrap(), bytes: 1, md5 }];
        shop.does(Event::Offered { run: run(number), machine: mac(), offers });
        shop.does(Event::Stored { run: run(number), machine: mac(), numbers: vec![1] });
        shop.passes("main");
        let inputs = shop.factory.inputs(&run(number + 1), &mac()).unwrap();
        assert_eq!(inputs.iter().map(|(from, _)| from.clone()).collect::<Vec<_>>(), [run(number)]);
        shop.rejects("worker", "再改");
    }
    assert_eq!(shop.factory.inputs(&run(2), &win()), Err(Refusal::NotYours(run(2))));
}

#[test]
fn news_that_arrives_twice_or_late_changes_nothing() {
    let mut shop = Shop::new("review");
    shop.ignores(pull_opened(12));
    shop.ignores(Event::Started { order: OrderId(12), run: run(50) });
    shop.ignores(Event::Recorded { order: OrderId(12), run: run(1) });
    shop.passes("main");
    let late =
        Event::Finished { run: run(1), machine: mac(), outcome: says(Verdict::Rejected, "main", "晚了") };
    shop.ignores(late);
    shop.ignores(Event::Recorded { order: OrderId(12), run: run(1) });
    shop.ignores(Event::Readied { order: OrderId(12) });
    shop.command(7, Command::Pause).unwrap();
    shop.ignores(Event::Commanded {
        order: OrderId(12),
        key: command_key(7),
        by: someone(),
        command: Command::Cancel,
        run: run(99),
    });
}

#[test]
fn an_order_stays_on_the_machine_that_has_its_session() {
    let mut shop = Shop::new("strict");
    shop.delivers(says(Verdict::Passed, "main", "好了")).unwrap();
    shop.does(Event::Disconnected { machine: mac() });
    shop.does(Event::Connected { machine: win(), version: None });
    shop.writes_down();
    assert_eq!(shop.at(), "等着做 check");
    shop.does(Event::Connected { machine: mac(), version: None });
    assert_eq!(shop.at(), "在做 check");
    assert_eq!(shop.factory.run(&run(shop.runs)).unwrap().machine, mac());
}

#[test]
fn a_machine_limited_to_three_orders_makes_the_rest_wait() {
    let mut shop = Shop::empty();
    let tuning = Tuning { slots: Some(3), ..Tuning::default() };
    shop.does(Event::Tuned { machine: mac(), tuning });
    for number in 1..=5_u64 {
        let place = usize::try_from(number).unwrap();
        shop.does(placed(place, &format!("订单 {number}"), "strict"));
        shop.does(Event::Opened { key: key(place), order: OrderId(number) });
        shop.does(pull_opened(number));
    }
    let working = |shop: &Shop| {
        let working = shop.factory.orders().filter(|order| matches!(order.stage, Stage::Working { .. }));
        working.map(|order| order.id.0).collect::<Vec<_>>()
    };
    assert_eq!(working(&shop), [1, 2, 3]);
    let blocked = says(Verdict::Blocked, "main", "做不了");
    shop.does(Event::Finished { run: run(2), machine: mac(), outcome: blocked });
    assert_eq!(working(&shop), [1, 3, 4]);
}

#[test]
fn a_machine_that_stays_away_stops_its_orders() {
    let mut shop = Shop::new("strict");
    shop.does(Event::Disconnected { machine: mac() });
    shop.now_ms = 9 * MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "在做 do");
    shop.now_ms = 10 * MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "停下 那台电脑离线超过 10 分钟");
    shop.command(1, Command::Retry { note: String::new() }).unwrap();
    assert_eq!(shop.at(), "等着做 do");
    shop.does(Event::Connected { machine: mac(), version: None });
    assert_eq!(shop.at(), "在做 do");
    assert_eq!(shop.sent.len(), 2);
}

#[test]
fn a_machine_that_never_returns_after_a_restart_stops_its_orders() {
    let mut shop = Shop::new("strict");
    let kept = shop.saved.kept();
    shop.factory = Factory::new([mac(), win()]);
    shop.now_ms = 60 * MINUTE_MS;
    shop.factory.restore(kept, shop.now_ms);
    shop.now_ms += 9 * MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "在做 do");
    shop.now_ms += MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "停下 那台电脑离线超过 10 分钟");
}

#[test]
fn a_step_that_never_ends_is_stopped_and_the_machine_lets_go() {
    let mut shop = Shop::new("strict");
    shop.now_ms += 179 * MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "在做 do");
    shop.now_ms += MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "停下 做了 3 小时还没有交结论");
    assert_eq!(shop.dropped.len(), 1);
    shop.command(1, Command::Retry { note: String::new() }).unwrap();
    assert_eq!(shop.at(), "在做 do");
}

#[test]
fn pausing_holds_the_next_step_and_cancelling_lets_go() {
    let mut shop = Shop::new("review");
    shop.command(1, Command::Pause).unwrap();
    shop.passes("main");
    assert_eq!(shop.at(), "等着做 check");
    shop.command(2, Command::Resume).unwrap();
    assert_eq!(shop.at(), "在做 check");
    shop.command(3, Command::Cancel).unwrap();
    assert_eq!(shop.writes.last(), Some(&Write::Cancel { order: OrderId(12), pull: Some(13) }));
    assert!(!shop.factory.run(&run(2)).unwrap().state.is_open());
    assert_eq!(shop.dropped, [run(2)]);
    assert_eq!(shop.delivers(says(Verdict::Passed, "worker", "好了")), Ok(Receipt::AlreadyDone));
    shop.does(Event::Cancelled { order: OrderId(12) });
    assert_eq!((shop.order().stage.clone(), shop.order().can()), (Stage::Cancelled, vec![]));
}

#[test]
fn orders_are_refused_until_the_configuration_is_right() {
    let mut factory = Factory::new([mac()]);
    let mut tries = |event| factory.apply(event, 1).map(|(receipt, _)| receipt);
    assert_eq!(tries(placed(1, "灯", "one")), Err(Refusal::NoConfig));
    let broken = Event::Configured { config: Err("第 2 个节点".to_owned()), commit: None };
    tries(broken).unwrap();
    assert_eq!(tries(placed(1, "灯", "one")), Err(Refusal::BadConfig("第 2 个节点".to_owned())));
    tries(Event::Configured { config: Ok(config()), commit: None }).unwrap();
    assert_eq!(tries(placed(1, "灯", "one")), Ok(Receipt::Applied));
    tries(Event::Configured { config: Err("又写错了".to_owned()), commit: None }).unwrap();
    assert_eq!(tries(placed(1, "灯", "one")), Ok(Receipt::AlreadyDone));
    assert_eq!(tries(placed(2, "灯", "one")), Err(Refusal::BadConfig("又写错了".to_owned())));
    tries(Event::Configured { config: Ok(config()), commit: None }).unwrap();
    let strange = PipelineId::parse("nothing").unwrap();
    assert_eq!(tries(placed(3, "灯", "nothing")), Err(Refusal::UnknownPipeline(strange)));
    assert_eq!(tries(placed(1, "灯", "one")), Ok(Receipt::AlreadyDone));
    assert_eq!(tries(placed(1, "椅子", "one")), Err(Refusal::RepeatedOrder(key(1))));
}

#[test]
fn a_write_that_cannot_succeed_stops_and_retrying_writes_again() {
    let mut shop = Shop::empty();
    shop.does(placed(1, "灯", "one"));
    shop.does(Event::Opened { key: key(1), order: OrderId(12) });
    let write = shop.writes.last().unwrap().clone();
    shop.does(Event::WriteFailed { write: write.clone(), reason: "没有权限".to_owned() });
    assert_eq!(
        (shop.at().as_str(), shop.order().can()),
        ("停下 没有权限", vec![CommandKind::Retry, CommandKind::Cancel])
    );
    shop.command(1, Command::Retry { note: String::new() }).unwrap();
    assert_eq!((shop.writes.len(), shop.writes.last()), (3, Some(&write)));
}

fn attempt(name: &str, number: usize, verdict: Verdict, back: Option<&str>) -> a3_core::Attempt {
    a3_core::Attempt {
        step: step(name),
        number: 1,
        run: run(number),
        verdict,
        back: back.map(step),
        by: None,
        note: "说明".to_owned(),
        checks: vec![],
        files: vec![],
        at_ms: 5,
        used: None,
        code: None,
    }
}

fn found(closed: bool, pull: Option<PullState>, attempts: Vec<a3_core::Attempt>) -> Found {
    Found {
        id: OrderId(12),
        key: key(1),
        spec: spec("灯"),
        by: someone(),
        pipeline: Ok(pipeline("review")),
        commit: None,
        closed,
        pull: pull.map(|state| Pull { number: 13, state }),
        attempts,
        answers: vec![],
        remarks: vec![],
        look: None,
        at_ms: 1,
    }
}

#[test]
fn what_is_on_github_decides_where_to_go_on() {
    use PullState::{Closed, Draft, Merged, Ready};
    use Verdict::{Blocked, Passed, Rejected};
    let all = vec![attempt("do", 101, Passed, None), attempt("check", 102, Passed, None)];
    let cases = [
        (found(false, None, vec![]), "在做 do"),
        (found(false, Some(Draft), vec![]), "在做 do"),
        (found(false, Some(Draft), vec![attempt("do", 101, Passed, None)]), "在做 check"),
        (found(false, None, vec![attempt("do", 101, Passed, None)]), "在做 check"),
        (found(false, Some(Draft), vec![attempt("check", 101, Rejected, Some("do"))]), "在做 do"),
        (found(false, Some(Draft), vec![attempt("do", 101, Blocked, None)]), "停下 「do」做不了。说明"),
        (found(false, Some(Draft), all.clone()), "Ready"),
        (found(false, Some(Ready), all.clone()), "Ready"),
        (found(true, Some(Merged), all.clone()), "Merged"),
        (found(false, Some(Closed), all), "Cancelled"),
        (found(true, None, vec![]), "Cancelled"),
    ];
    for (found, at) in cases {
        let mut shop = Shop::empty();
        shop.does(Event::Found { orders: vec![found.clone()] });
        while let Some(write) = shop.writes.pop() {
            let event = match write {
                Write::Pull { order, .. } => pull_opened(order.0),
                Write::Attempt { order, attempt, .. } => Event::Recorded { order, run: attempt.run },
                Write::Ready { order, .. } => Event::Readied { order },
                Write::Issue(_)
                | Write::Cancel { .. }
                | Write::Answer { .. }
                | Write::Remark { .. }
                | Write::Look { .. }
                | Write::Merge { .. } => {
                    panic!("不该写 {write:?}")
                }
            };
            shop.does(event);
        }
        assert_eq!(shop.at(), at, "{found:?}");
        let sent = shop.sent.len();
        shop.does(Event::Found { orders: vec![found] });
        assert_eq!((shop.at().as_str(), shop.sent.len(), shop.writes.len()), (at, sent, 0));
    }
    let mut shop = Shop::empty();
    let unreadable = Found { pipeline: Err("读不到".to_owned()), ..found(false, Some(Draft), vec![]) };
    shop.does(Event::Found { orders: vec![unreadable] });
    assert_eq!(shop.at(), "停下 读不到");
}

fn finished(pipeline: &str) -> Shop {
    let mut shop = Shop::new(pipeline);
    while shop.at() != "Finishing" {
        shop.passes("main");
    }
    shop.does(Event::Readied { order: OrderId(12) });
    shop.writes.clear();
    shop
}

#[test]
fn a_finished_order_is_merged_only_when_someone_says_so() {
    let mut shop = finished("strict");
    assert_eq!(shop.order().can(), [CommandKind::Merge, CommandKind::Back, CommandKind::Cancel]);
    shop.does(Event::Ticked);
    assert!(shop.writes.is_empty(), "没人点就不合");

    shop.command(31, Command::Merge).unwrap();
    let Some(Write::Merge { order, pull, by, .. }) = shop.writes.pop() else { panic!("该去合并") };
    assert_eq!((order, pull, by), (OrderId(12), 13, someone()));
    assert_eq!(shop.order().can(), [], "正在合，别的都先等着");
    assert_eq!(shop.command(31, Command::Merge).unwrap(), Receipt::AlreadyDone, "同一次点两下只算一次");
    assert_eq!(shop.command(32, Command::Merge), Err(Refusal::NotNow(OrderId(12))));
    assert!(shop.writes.is_empty());

    shop.does(Event::Merged { order });
    assert_eq!((shop.at().as_str(), shop.order().can()), ("Merged", vec![]));
    shop.ignores(Event::Merged { order });
}

#[test]
fn a_merge_that_is_refused_says_why_and_can_be_tried_again() {
    let mut shop = finished("strict");
    shop.command(31, Command::Merge).unwrap();
    let write = shop.writes.pop().unwrap();
    let reason = "合并没成功。检查没过".to_owned();
    shop.does(Event::WriteFailed { write: write.clone(), reason: reason.clone() });
    let merging = shop.order().merging.clone().unwrap();
    assert_eq!((shop.at().as_str(), merging.problem), ("Ready", Some(reason.clone())));
    shop.ignores(Event::WriteFailed { write, reason });
    assert!(shop.writes.is_empty(), "不自己再试");

    shop.command(32, Command::Merge).unwrap();
    assert!(matches!(shop.writes.pop(), Some(Write::Merge { .. })));
    assert_eq!(shop.order().merging.as_ref().unwrap().problem, None);
}

#[test]
fn a_session_is_tidied_only_after_its_order_is_merged_or_cancelled() {
    for ending in [PullState::Merged, PullState::Closed] {
        let mut shop = Shop::new("strict");
        shop.passes("main");
        shop.passes("main");
        shop.does(Event::Readied { order: OrderId(12) });
        shop.does(Event::Ticked);
        assert_eq!(shop.tidied, [], "等你合并的不动，退回来还要接着改");

        shop.does(Event::Disconnected { machine: mac() });
        let over = |shop: &Shop| {
            let Order { id, key, spec, by, pipeline, commit, attempts, .. } = shop.order().clone();
            let (pipeline, answers, pull) = (Ok(pipeline), vec![], Some(Pull { number: 13, state: ending }));
            let (closed, at_ms) = (true, 1);
            let found = Found {
                id,
                key,
                spec,
                by,
                pipeline,
                commit,
                closed,
                pull,
                attempts,
                answers,
                remarks: Vec::new(),
                look: None,
                at_ms,
            };
            Event::Found { orders: vec![found] }
        };
        let ended = over(&shop);
        shop.does(ended);
        assert_eq!(shop.tidied, [], "机器关着，等它回来");
        for times in 1..=2 {
            shop.does(Event::Connected { machine: mac(), version: None });
            shop.does(Event::Ticked);
            assert_eq!(shop.tidied, vec![(run(1), session("main")); times], "没说清好了，连上就再说一次");
            shop.does(Event::Disconnected { machine: mac() });
        }
        assert_eq!(shop.tries(Event::Tidied { run: run(1), machine: win() }), Err(Refusal::NotYours(run(1))));
        shop.does(Event::Tidied { run: run(1), machine: mac() });
        assert_eq!(shop.tries(Event::Tidied { run: run(2), machine: mac() }), Ok(Receipt::AlreadyDone));
        shop.does(Event::Connected { machine: mac(), version: None });
        assert_eq!(shop.tidied.len(), 2, "清好了就不再说");
    }
}

#[test]
fn every_session_an_order_ever_used_is_tidied() {
    let mut shop = Shop::new("strict");
    shop.delivers(Outcome::Failed { session: Some(session("main")), reason: "断了".to_owned() }).unwrap();
    shop.writes_down();
    shop.does(Event::Left { machine: win() });
    shop.command(1, Command::Retry { note: String::new() }).unwrap();
    let fresh = Event::Attached { run: run(2), machine: mac(), session: session("fresh") };
    shop.does(fresh);
    shop.command(2, Command::Cancel).unwrap();
    shop.does(Event::Cancelled { order: OrderId(12) });
    let sessions: Vec<_> = shop.tidied.iter().map(|(_, session)| session.as_str()).collect();
    assert_eq!(sessions, ["main", "fresh"], "中途换过的会话也清");
}

#[test]
fn closing_or_merging_on_github_counts_and_reopening_goes_on() {
    let mut shop = Shop::new("review");
    shop.does(Event::Found { orders: vec![found(true, Some(PullState::Draft), vec![])] });
    assert_eq!(shop.at(), "Cancelled");
    assert_eq!(shop.delivers(says(Verdict::Passed, "main", "好了")), Ok(Receipt::AlreadyDone));
    shop.does(Event::Found { orders: vec![found(false, Some(PullState::Draft), vec![])] });
    shop.does(pull_opened(12));
    assert_eq!(shop.at(), "在做 do");
    shop.does(Event::Found { orders: vec![found(true, Some(PullState::Merged), vec![])] });
    assert_eq!(shop.at(), "Merged");
}

#[derive(Debug, Clone, Copy)]
enum Turn {
    Write,
    CrashKeepingData,
    CrashLosingData,
    CrashAfterWriting { keeping: bool },
    Work(Verdict),
    Ask,
    Hear,
    Order(CommandKind),
    Leave,
    Look,
}

#[derive(Default)]
struct Repo {
    orders: BTreeMap<u64, Found>,
}

#[derive(Default)]
struct Disk {
    orders: BTreeMap<OrderId, Order>,
    placing: BTreeMap<OrderKey, Placing>,
    runs: BTreeMap<RunId, Run>,
    machines: BTreeMap<MachineId, Machine>,
    models: BTreeMap<StepKey, Model>,
}

impl Disk {
    fn keep(&mut self, factory: &mut Factory) -> Vec<News> {
        let changes = factory.take_changes();
        for id in changes.orders {
            self.orders.insert(id, factory.order(id).unwrap().clone());
        }
        for id in changes.runs {
            self.runs.insert(id.clone(), factory.run(&id).unwrap().clone());
        }
        for key in changes.placing {
            match factory.placing(&key) {
                Some(placing) => self.placing.insert(key, placing.clone()),
                None => self.placing.remove(&key),
            };
        }
        for id in changes.machines {
            match factory.machine(&id) {
                Some(machine) => self.machines.insert(id, machine.clone()),
                None => self.machines.remove(&id),
            };
        }
        for step in changes.models {
            match factory.models().get(&step) {
                Some(model) => self.models.insert(step, model.clone()),
                None => self.models.remove(&step),
            };
        }
        changes.news
    }

    fn kept(&self) -> Kept {
        Kept {
            orders: self.orders.values().cloned().collect(),
            placing: self.placing.values().cloned().collect(),
            runs: self.runs.values().cloned().collect(),
            machines: self.machines.values().cloned().collect(),
            models: self.models.clone().into_iter().collect(),
        }
    }

    fn has_all_of(&self, factory: &Factory) {
        for (id, machine) in &self.machines {
            assert_eq!(factory.machine(id), Some(machine), "机器的设置变了，却没有存");
        }
        assert_eq!(factory.models(), &self.models, "选的模型变了，却没有存");
        for order in factory.orders() {
            assert_eq!(self.orders.get(&order.id), Some(order), "这张订单变了，却没有存");
        }
        for run in factory.runs() {
            assert_eq!(self.runs.get(&run.id), Some(run), "这次执行变了，却没有存");
        }
        for (key, placing) in &self.placing {
            assert_eq!(factory.placing(key), Some(placing), "这张没开工的订单变了，却没有存");
        }
    }
}

impl Repo {
    fn write(&mut self, write: &Write) -> Event {
        match write.clone() {
            Write::Issue(Placing { key, spec, by, pipeline, commit, .. }) => {
                let known = self.orders.iter().find(|(_, found)| found.key == key).map(|(number, _)| *number);
                let number = known.unwrap_or_else(|| {
                    let number = u64::try_from(self.orders.len()).unwrap() * 2 + 1;
                    let (id, key, pipeline) = (OrderId(number), key.clone(), Ok(pipeline));
                    let (attempts, answers) = (Vec::new(), Vec::new());
                    let (closed, pull, at_ms) = (false, None, 1);
                    self.orders.insert(
                        number,
                        Found {
                            id,
                            key,
                            spec,
                            by,
                            pipeline,
                            commit,
                            closed,
                            pull,
                            attempts,
                            answers,
                            remarks: Vec::new(),
                            look: None,
                            at_ms,
                        },
                    );
                    number
                });
                Event::Opened { key, order: OrderId(number) }
            }
            Write::Pull { order, .. } => {
                let found = self.orders.get_mut(&order.0).unwrap();
                let pull = found.pull.get_or_insert(Pull { number: order.0 + 1, state: PullState::Draft });
                Event::PullOpened { order, pull: pull.number, template: String::new() }
            }
            Write::Attempt { order, attempt, .. } => {
                let found = self.orders.get_mut(&order.0).unwrap();
                if attempt.verdict == Verdict::Rejected {
                    found.pull.as_mut().unwrap().state = PullState::Draft;
                }
                if !found.attempts.iter().any(|earlier| earlier.run == attempt.run) {
                    found.attempts.push(attempt.clone());
                }
                Event::Recorded { order, run: attempt.run }
            }
            Write::Merge { order, .. } => {
                let found = self.orders.get_mut(&order.0).unwrap();
                let pull = found.pull.as_mut().unwrap();
                assert!(matches!(pull.state, PullState::Ready | PullState::Merged), "没转正就要合并");
                pull.state = PullState::Merged;
                found.closed = true;
                Event::Merged { order }
            }
            Write::Answer { order, answer, .. } => {
                let found = self.orders.get_mut(&order.0).unwrap();
                let number = answer.number;
                if found.answers.iter().all(|earlier| earlier.number != number) {
                    found.answers.push(Answer { heard: true, noted: true, ..answer });
                }
                Event::Noted { order, number }
            }
            Write::Remark { order, remark } => {
                let found = self.orders.get_mut(&order.0).unwrap();
                let number = remark.number;
                if found.remarks.iter().all(|earlier| earlier.number != number) {
                    found.remarks.push(Remark { seen: true, urgent: None, noted: true, ..remark });
                }
                Event::Remarked { order, number }
            }
            Write::Look { order, jot } => {
                let found = self.orders.get_mut(&order.0).unwrap();
                let look = found.look.get_or_insert_default();
                if jot.number > look.jots {
                    (look.jots, look.go, look.after) = (jot.number, jot.go, jot.after);
                    found.pipeline = Ok(config().find(&jot.pipeline).unwrap().clone());
                }
                Event::Jotted { order, number: jot.number }
            }
            Write::Ready { order, .. } => {
                let found = self.orders.get_mut(&order.0).unwrap();
                assert_eq!(found.attempts.last().map(|last| last.verdict), Some(Verdict::Passed));
                found.pull.as_mut().unwrap().state = PullState::Ready;
                Event::Readied { order }
            }
            Write::Cancel { order, .. } => {
                self.orders.get_mut(&order.0).unwrap().closed = true;
                Event::Cancelled { order }
            }
        }
    }
}

fn crew(foreman: bool) -> Factory {
    let mut factory = Factory::new([mac()]);
    let tuning = Tuning { foreman, ..Tuning::default() };
    factory.apply(Event::Tuned { machine: mac(), tuning }, 0).unwrap();
    factory
}

fn advice(kind: &str, about: &str) -> String {
    format!("结论：{kind}\n哪张：{about}\n流水线：review\n接着：无\n理由：看过了")
}

struct Trial {
    factory: Factory,
    repo: Repo,
    disk: Disk,
    waiting: Vec<Write>,
    sent: Vec<Work>,
    replies: Vec<Reply>,
    nudges: Vec<Reply>,
    foreman: bool,
    count: usize,
}

impl Trial {
    fn new(foreman: bool) -> Self {
        let factory = crew(foreman);
        let mut trial = Self {
            factory,
            repo: Repo::default(),
            disk: Disk::default(),
            waiting: vec![],
            sent: vec![],
            replies: vec![],
            nudges: vec![],
            foreman,
            count: 0,
        };
        trial.wake();
        trial
    }

    fn wake(&mut self) {
        self.hear(Event::Configured { config: Ok(config()), commit: None });
        self.look();
        self.hear(Event::Connected { machine: mac(), version: Some("0.16.0".to_owned()) });
    }

    fn hear(&mut self, event: Event) -> bool {
        let Ok((_, actions)) = self.factory.apply(event, 1) else { return false };
        self.disk.keep(&mut self.factory);
        self.disk.has_all_of(&self.factory);
        self.act(actions);
        if let Some(order) = self.factory.survey() {
            self.hear(Event::Surveyed { order, pulls: Ok(vec![]) });
        }
        true
    }

    fn act(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Write(write) => self.waiting.push(write),
                Action::Drop { run, .. } => self.sent.retain(|sent| sent.run != run),
                Action::Reply { reply, .. } => self.replies.push(reply),
                Action::Nudge { remark, .. } => self.nudges.push(remark),
                Action::Prepare { .. } | Action::Renew { .. } | Action::Tidy { .. } => {}
                Action::Send { work, .. } => {
                    let main = if work.review {
                        session(&format!("independent-{}", work.run))
                    } else {
                        work.session.clone().unwrap_or_else(|| session("main"))
                    };
                    self.sent.retain(|sent| sent.run != work.run);
                    self.sent.push(work.clone());
                    self.hear(Event::Attached { run: work.run, machine: mac(), session: main });
                }
                Action::Start { order } => {
                    self.count += 1;
                    self.hear(Event::Started { order, run: run(self.count) });
                }
            }
        }
        for order in self.factory.orders() {
            let working =
                self.factory.runs().filter(|run| run.order == Some(order.id) && run.state.is_open());
            assert!(working.count() <= 1, "一张订单同时只在一处做");
        }
    }

    fn crash(&mut self, keeping: bool) {
        self.factory = crew(self.foreman);
        self.waiting.clear();
        self.sent.clear();
        self.replies.clear();
        self.nudges.clear();
        let disk = if keeping { std::mem::take(&mut self.disk) } else { Disk::default() };
        let kept = disk.kept();
        self.disk = disk;
        let actions = self.factory.restore(kept, 1);
        self.act(actions);
        self.wake();
    }

    fn look(&mut self) {
        let orders = self.repo.orders.values().cloned().collect();
        self.hear(Event::Found { orders });
    }

    fn turn(&mut self, turn: Turn) {
        match turn {
            Turn::Write => {
                if !self.waiting.is_empty() {
                    let write = self.waiting.remove(0);
                    let event = self.repo.write(&write);
                    self.hear(event);
                }
            }
            Turn::CrashKeepingData => self.crash(true),
            Turn::CrashLosingData => self.crash(false),
            Turn::CrashAfterWriting { keeping } => {
                if let Some(write) = self.waiting.first() {
                    self.repo.write(write);
                }
                self.crash(keeping);
            }
            Turn::Work(verdict) => {
                if !self.sent.is_empty() {
                    let work = self.sent.remove(0);
                    if work.review {
                        let first = self.factory.orders().next().unwrap().id;
                        let answer = match verdict {
                            Verdict::Passed => advice("开工", "无"),
                            Verdict::Rejected => advice("等", &first.to_string()),
                            Verdict::Blocked => "看不出来".to_owned(),
                        };
                        let session = session(&format!("independent-{}", work.run));
                        let (run, outcome) = (work.run, Outcome::Answered { session, answer });
                        assert!(self.hear(Event::Finished { run, machine: mac(), outcome }));
                        return;
                    }
                    let by = if work.team { "worker" } else { "main" };
                    let outcome = says_for(work.order.unwrap().0, verdict, by, "说明");
                    let run = work.run.clone();
                    if !self.hear(Event::Finished { run: run.clone(), machine: mac(), outcome }) {
                        self.hear(Event::Saw { run, machine: mac() });
                        self.sent.push(work);
                    }
                }
            }
            Turn::Ask => {
                if let Some(work) = self.sent.first() {
                    let run = work.run.clone();
                    self.count += 1;
                    let question = question(&format!("第 {} 个问题", self.count), &[]);
                    self.hear(Event::Questioned { run, machine: mac(), question });
                }
            }
            Turn::Hear => {
                if !self.replies.is_empty() {
                    let Reply { run, number, .. } = self.replies.remove(0);
                    self.hear(Event::Heard { run, machine: mac(), number });
                }
                if !self.nudges.is_empty() {
                    let Reply { run, number, .. } = self.nudges.remove(0);
                    self.hear(Event::Nudged { run, machine: mac(), number });
                }
            }
            Turn::Order(kind) => {
                let Some(id) =
                    self.factory.orders().find(|order| order.can().contains(&kind)).map(|order| order.id)
                else {
                    return;
                };
                let first = self.factory.order(id).unwrap().pipeline.first().id.clone();
                let number = self.factory.order(id).unwrap().questions;
                let note = "说明".to_owned();
                let command = match kind {
                    CommandKind::Approve => Command::Approve { note },
                    CommandKind::Back => Command::Back { to: first, note },
                    CommandKind::Retry => Command::Retry { note },
                    CommandKind::Answer => Command::Answer { number, note },
                    CommandKind::Say => Command::Say { note, now: self.count.is_multiple_of(2) },
                    CommandKind::Start => Command::Start { pipeline: None },
                    CommandKind::Hand => return,
                    CommandKind::Pause => Command::Pause,
                    CommandKind::Resume => Command::Resume,
                    CommandKind::Cancel => Command::Cancel,
                    CommandKind::Merge => Command::Merge,
                };
                self.count += 1;
                let (key, run) = (command_key(self.count), run(self.count));
                self.hear(Event::Commanded { order: id, key, by: someone(), command, run });
            }
            Turn::Leave => {
                self.hear(Event::Disconnected { machine: mac() });
                self.sent.clear();
                self.replies.clear();
                self.nudges.clear();
                self.hear(Event::Connected { machine: mac(), version: Some("0.16.0".to_owned()) });
            }
            Turn::Look => self.look(),
        }
    }
}

fn any_turn() -> impl Strategy<Value = Turn> {
    prop_oneof![
        8 => Just(Turn::Write),
        1 => Just(Turn::CrashKeepingData),
        1 => Just(Turn::CrashLosingData),
        2 => any::<bool>().prop_map(|keeping| Turn::CrashAfterWriting { keeping }),
        5 => Just(Turn::Work(Verdict::Passed)),
        2 => Just(Turn::Work(Verdict::Rejected)),
        1 => Just(Turn::Work(Verdict::Blocked)),
        2 => Just(Turn::Ask),
        2 => Just(Turn::Hear),
        2 => Just(Turn::Order(CommandKind::Answer)),
        1 => Just(Turn::Order(CommandKind::Approve)),
        1 => Just(Turn::Order(CommandKind::Back)),
        1 => Just(Turn::Order(CommandKind::Retry)),
        1 => Just(Turn::Order(CommandKind::Pause)),
        3 => Just(Turn::Order(CommandKind::Say)),
        1 => Just(Turn::Order(CommandKind::Start)),
        2 => Just(Turn::Order(CommandKind::Merge)),
        1 => Just(Turn::Order(CommandKind::Resume)),
        1 => Just(Turn::Leave),
        1 => Just(Turn::Look),
    ]
}

proptest! {
    #[test]
    fn nothing_is_lost_or_done_twice_wherever_the_server_stops(
        turns in proptest::collection::vec(any_turn(), 0..80),
        orders in 1..5_usize,
        foreman in any::<bool>(),
    ) {
        let mut trial = Trial::new(foreman);
        let place = |trial: &mut Trial| {
            for (number, pipeline) in (0..orders).zip(["review", "poster", "strict", "review"]) {
                trial.hear(placed(number, &format!("订单 {number}"), pipeline));
            }
        };
        place(&mut trial);
        for turn in turns {
            trial.turn(turn);
        }
        place(&mut trial);
        for _ in 0..orders * 30 {
            trial.turn(Turn::Write);
            trial.turn(Turn::Order(CommandKind::Answer));
            trial.turn(Turn::Hear);
            trial.turn(Turn::Work(Verdict::Passed));
            for kind in [CommandKind::Resume, CommandKind::Approve, CommandKind::Retry, CommandKind::Start] {
                trial.turn(Turn::Order(kind));
            }
        }
        prop_assert_eq!(trial.repo.orders.len(), orders);
        for (number, found) in &trial.repo.orders {
            let order = trial.factory.order(OrderId(*number)).unwrap();
            let over = found.pull.map(|pull| pull.state);
            let merged = order.stage == Stage::Merged && over == Some(PullState::Merged);
            let same = merged || (order.stage == Stage::Ready && over == Some(PullState::Ready));
            prop_assert!(same, "GitHub 上是 {:?}，{:?}", over, order);
            prop_assert_eq!(&found.attempts, &order.attempts);
            let told = |answers: &[Answer]| -> Vec<_> {
                answers.iter().map(|answer| (answer.number, answer.question.text.clone())).collect()
            };
            prop_assert_eq!(told(&found.answers), told(&order.answers));
            let said = |remarks: &[Remark]| -> Vec<_> { remarks.iter().map(|remark| remark.number).collect() };
            prop_assert_eq!(said(&found.remarks), said(&order.remarks));
            prop_assert!(order.remarks.iter().all(|remark| remark.seen), "每一句都看过");
            let delivered = |answer: &&Answer| found.attempts.iter().any(|attempt| attempt.run == answer.run);
            prop_assert!(order.answers.iter().filter(delivered).all(|answer| answer.heard));
            let mut runs: Vec<_> = found.attempts.iter().map(|attempt| attempt.run.clone()).collect();
            runs.sort();
            runs.dedup();
            prop_assert_eq!(runs.len(), found.attempts.len());
        }
        for keeping in [true, false] {
            let before: Vec<_> = trial.factory.orders().map(|order| (order.id, order.stage.clone(), order.attempts.clone())).collect();
            trial.crash(keeping);
            for _ in 0..orders * 3 {
                trial.turn(Turn::Write);
            }
            let after: Vec<_> = trial.factory.orders().map(|order| (order.id, order.stage.clone(), order.attempts.clone())).collect();
            prop_assert_eq!(after, before);
            prop_assert!(trial.sent.is_empty());
        }
    }
}

fn card(what: PromptKind, session_id: &str) -> Prompt {
    Prompt { what, session: session(session_id), app: App::Cindy }
}

#[test]
fn a_session_that_asks_a_person_shows_on_the_order_until_someone_answers() {
    let mut shop = Shop::new("strict");
    let run = shop.sent[0].run.clone();
    let seen = |prompt| Event::Prompted { run: run.clone(), machine: mac(), prompt };
    let held = |shop: &Shop| {
        let Stage::Working { held, since_ms, .. } = &shop.order().stage else { panic!("没有在做") };
        (held.clone(), *since_ms)
    };
    let began = held(&shop).1;
    assert_eq!(shop.tries(seen(None)), Ok(Receipt::AlreadyDone));

    shop.now_ms += 10 * MINUTE_MS;
    let first = card(PromptKind::Approval, "main");
    shop.does(seen(Some(first.clone())));
    assert_eq!(shop.tries(seen(Some(first.clone()))), Ok(Receipt::AlreadyDone));
    assert_eq!(held(&shop).0.map(|held| held.prompt), Some(first));
    assert!(matches!(shop.news.last(), Some(NewsKind::Prompted { what: PromptKind::Approval, .. })));

    shop.now_ms += 500 * MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "在做 do", "人多久没来都接着等");
    shop.does(seen(Some(card(PromptKind::Question, "worker"))));
    shop.now_ms += 100 * MINUTE_MS;
    shop.does(seen(None));
    assert_eq!(held(&shop), (None, began + 600 * MINUTE_MS), "等人的时间不算进用时");
    assert!(matches!(shop.news.last(), Some(NewsKind::Answered { .. })));

    shop.now_ms += 169 * MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "在做 do");
    shop.now_ms += MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "停下 做了 3 小时还没有交结论");
    assert_eq!(shop.tries(seen(Some(card(PromptKind::Plan, "main")))), Ok(Receipt::AlreadyDone));
}

#[test]
fn only_the_machine_doing_the_work_can_say_its_session_asks() {
    let mut shop = Shop::new("strict");
    let run = shop.sent[0].run.clone();
    let prompt = Some(card(PromptKind::Approval, "main"));
    let refused = shop.tries(Event::Prompted { run: run.clone(), machine: win(), prompt: prompt.clone() });
    assert_eq!(refused, Err(Refusal::NotYours(run.clone())));

    shop.now_ms += 180 * MINUTE_MS;
    shop.does(Event::Ticked);
    shop.command(1, Command::Retry { note: String::new() }).unwrap();
    assert_eq!(shop.at(), "在做 do");
    let late = shop.tries(Event::Prompted { run, machine: mac(), prompt });
    assert_eq!(late, Ok(Receipt::AlreadyDone), "上一次执行的卡片不算这一次的");
}

fn question(text: &str, choices: &[&str]) -> Question {
    let choices = choices.iter().map(|label| Choice { label: (*label).to_owned(), about: String::new() });
    Question { text: text.to_owned(), choices: choices.collect() }
}

impl Shop {
    fn asks(&mut self, text: &str) -> Result<Receipt, Refusal> {
        let question = question(text, &["暖的", "冷的"]);
        self.tries(Event::Questioned { run: run(self.runs), machine: mac(), question })
    }

    fn answers(&mut self, key: usize, number: u32, note: &str) -> Result<Receipt, Refusal> {
        self.command(key, Command::Answer { number, note: note.to_owned() })
    }

    fn hears(&mut self, number: u32) -> Result<Receipt, Refusal> {
        self.tries(Event::Heard { run: run(self.runs), machine: mac(), number })
    }

    fn since_ms(&self) -> u64 {
        let Stage::Working { since_ms, .. } = self.order().stage else { panic!("没有在做") };
        since_ms
    }
}

#[test]
fn a_question_waits_for_a_person_and_the_answer_goes_back_to_the_same_session() {
    let mut shop = Shop::new("strict");
    let began = shop.since_ms();
    assert_eq!(shop.asks("要暖光还是冷光"), Ok(Receipt::Applied));
    assert_eq!(shop.asks("要暖光还是冷光"), Ok(Receipt::AlreadyDone), "网断了再问一遍，还是同一个问题");
    assert_eq!(shop.asks("多高"), Err(Refusal::StillAsking));
    assert!(matches!(shop.news.last(), Some(NewsKind::Questioned { text, .. }) if text == "要暖光还是冷光"));
    assert_eq!(shop.order().can(), [CommandKind::Answer, CommandKind::Pause, CommandKind::Cancel]);
    assert_eq!(shop.delivers(says(Verdict::Passed, "main", "我猜暖的")), Err(Refusal::Unanswered));

    shop.now_ms += 5000 * MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "在做 do", "等多久都不停下");
    shop.does(Event::Disconnected { machine: mac() });
    shop.now_ms += 60 * MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "在做 do", "关机过夜也接着等");
    shop.does(Event::Connected { machine: mac(), version: None });

    assert_eq!(shop.answers(1, 1, "  "), Err(Refusal::NoAnswer));
    assert_eq!(shop.answers(1, 2, "暖的"), Err(Refusal::NotNow(OrderId(12))), "答的不是眼前这个问题");
    assert_eq!(shop.answers(1, 1, "暖的"), Ok(Receipt::Applied));
    assert_eq!(shop.answers(1, 1, "暖的"), Ok(Receipt::AlreadyDone));
    assert_eq!(shop.answers(2, 1, "冷的"), Err(Refusal::NotNow(OrderId(12))), "答过了，后来的不算");
    let reply = Reply { run: run(1), number: 1, by: someone(), text: "暖的".to_owned() };
    assert_eq!(shop.replies, std::slice::from_ref(&reply));
    assert_eq!(shop.since_ms(), began + 5060 * MINUTE_MS, "等人答的时间不算进用时");
    assert_eq!(shop.delivers(says(Verdict::Passed, "main", "没等到")), Err(Refusal::Unanswered));

    shop.does(Event::Disconnected { machine: mac() });
    shop.does(Event::Connected { machine: mac(), version: None });
    assert_eq!(shop.replies, [reply.clone(), reply], "没说收到，连上就再送一次");
    assert_eq!(shop.hears(1), Ok(Receipt::Applied));
    assert_eq!(shop.hears(1), Ok(Receipt::AlreadyDone));
    shop.does(Event::Disconnected { machine: mac() });
    shop.does(Event::Connected { machine: mac(), version: None });
    assert_eq!(shop.replies.len(), 2, "收到了就不再送");

    shop.asks("多高").unwrap();
    assert_eq!(shop.answers(3, 1, "一米"), Err(Refusal::NotNow(OrderId(12))));
    shop.answers(3, 2, "一米").unwrap();
    shop.hears(2).unwrap();
    shop.passes("main");
    assert_eq!(shop.at(), "在做 check");
    let next = &shop.sent.last().unwrap().text;
    assert!(next.contains("- 问：要暖光还是冷光\n  答：暖的\n- 问：多高\n  答：一米"), "{next}");
}

#[test]
fn a_question_and_its_answer_are_written_down_once_and_never_hold_the_work_back() {
    let mut shop = Shop::new("strict");
    shop.asks("要暖光还是冷光").unwrap();
    shop.answers(1, 1, "暖的").unwrap();
    let Some(Write::Answer { order, answer, step }) = shop.writes.last().cloned() else { panic!() };
    assert_eq!((order, answer.number, &*answer.text, &*step), (OrderId(12), 1, "暖的", "do"));
    shop.hears(1).unwrap();
    shop.passes("main");
    let write = Write::Answer { order, answer, step };
    let failed = Event::WriteFailed { write: write.clone(), reason: "写不进去".to_owned() };
    assert_eq!(shop.tries(failed), Ok(Receipt::AlreadyDone));
    assert_eq!(shop.at(), "在做 check", "没写进去也不停下");
    let kept = || Kept { orders: vec![shop.order().clone()], ..Kept::default() };
    let again = Factory::new([mac()]).restore(kept(), 0);
    assert!(matches!(&again[..], [Action::Write(Write::Answer { .. })]), "重启后补写：{again:?}");
    shop.does(Event::Noted { order, number: 1 });
    let kept = Kept { orders: vec![shop.order().clone()], ..Kept::default() };
    assert_eq!(Factory::new([mac()]).restore(kept, 0), []);
}

#[test]
fn a_card_and_a_question_at_the_same_time_count_the_waiting_once() {
    for (asked_first, answered_first) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut shop = Shop::new("strict");
        let began = shop.since_ms();
        let card = |shop: &mut Shop, up: bool| {
            let prompt = up.then(|| card(PromptKind::Approval, "main"));
            shop.does(Event::Prompted { run: run(1), machine: mac(), prompt });
        };
        let question = |shop: &mut Shop, up: bool| {
            let done = if up { shop.asks("要暖光还是冷光") } else { shop.answers(1, 1, "暖的") };
            assert_eq!(done, Ok(Receipt::Applied));
        };
        for (question_first, up) in [(asked_first, true), (answered_first, false)] {
            if question_first {
                question(&mut shop, up);
            } else {
                card(&mut shop, up);
            }
            shop.now_ms += 10 * MINUTE_MS;
            if question_first {
                card(&mut shop, up);
            } else {
                question(&mut shop, up);
            }
            shop.now_ms += if up { 10 * MINUTE_MS } else { 0 };
        }
        assert_eq!(shop.since_ms(), began + 30 * MINUTE_MS, "先问 {asked_first}，先答 {answered_first}");
    }
}

#[test]
fn an_answer_is_told_again_when_the_work_starts_over() {
    let mut shop = Shop::new("strict");
    shop.asks("要暖光还是冷光").unwrap();
    shop.answers(1, 1, "暖的").unwrap();
    shop.does(Event::Disconnected { machine: mac() });
    shop.now_ms += 11 * MINUTE_MS;
    shop.does(Event::Ticked);
    assert_eq!(shop.at(), "停下 那台电脑离线超过 10 分钟");
    shop.does(Event::Connected { machine: mac(), version: None });
    assert_eq!(shop.replies.len(), 1, "那次执行已经不算了，不再送");
    shop.command(2, Command::Retry { note: String::new() }).unwrap();
    assert!(shop.sent.last().unwrap().text.contains("答：暖的"));
    shop.asks("多高").unwrap();
    assert_eq!(shop.answers(3, 1, "一米"), Err(Refusal::NotNow(OrderId(12))));
    let broken = Outcome::Failed { session: Some(session("main")), reason: "断了".to_owned() };
    shop.delivers(broken).unwrap();
    shop.writes_down();
    assert_eq!(shop.answers(3, 2, "一米"), Err(Refusal::NotNow(OrderId(12))), "会话没了，问题也就没了");
}

#[test]
fn only_a_sound_question_from_the_session_at_work_is_taken() {
    let mut shop = Shop::new("strict");
    let mut asks = |run_number, machine, question| {
        shop.tries(Event::Questioned { run: run(run_number), machine, question })
    };
    assert_eq!(asks(1, win(), question("多高", &[])), Err(Refusal::NotYours(run(1))));
    assert_eq!(asks(9, mac(), question("多高", &[])), Err(Refusal::UnknownRun(run(9))));
    let long = "长".repeat(1001);
    for odd in [
        question(" ", &[]),
        question(&long, &[]),
        question("多高", &["一米", " "]),
        question("多高", &["一米", "一米 "]),
        question("多高", &["1", "2", "3", "4", "5", "6", "7"]),
        question("多高", &[&long]),
    ] {
        assert_eq!(asks(1, mac(), odd.clone()), Err(Refusal::BadQuestion), "{odd:?}");
    }
    assert_eq!(asks(1, mac(), question("多高", &[])), Ok(Receipt::Applied), "不给选项也能问");
    shop.command(1, Command::Cancel).unwrap();
    assert_eq!(shop.asks("还做吗"), Err(Refusal::AlreadyFinished(run(1))));
    let (id, ask) = (
        run(500),
        a3_core::Ask {
            machine: mac(),
            text: "你好".to_owned(),
            continues: None,
            expects: std::collections::BTreeSet::new(),
        },
    );
    shop.does(Event::Asked { run: id.clone(), ask });
    let nobody = Event::Questioned { run: id, machine: mac(), question: question("谁在", &[]) };
    assert_eq!(shop.tries(nobody), Err(Refusal::NobodyToAsk));
}

#[test]
fn answers_come_back_from_github() {
    let mut shop = Shop::new("strict");
    shop.asks("要暖光还是冷光").unwrap();
    shop.answers(1, 1, "暖的").unwrap();
    let order = shop.order().clone();
    let answers: Vec<_> =
        order.answers.into_iter().map(|answer| Answer { heard: true, noted: true, ..answer }).collect();
    let found = Found {
        id: order.id,
        key: order.key,
        spec: order.spec,
        by: order.by,
        pipeline: Ok(order.pipeline),
        commit: order.commit,
        closed: false,
        pull: Some(Pull { number: 13, state: PullState::Draft }),
        attempts: vec![],
        answers,
        remarks: vec![],
        look: None,
        at_ms: 0,
    };
    let mut shop = Shop::empty();
    shop.does(Event::Found { orders: vec![found] });
    assert!(shop.news.iter().any(|news| {
        matches!(news, NewsKind::Commanded { command: CommandKind::Answer, note, .. } if note == "暖的")
    }));
    shop.does(pull_opened(12));
    assert!(shop.sent.last().unwrap().text.contains("答：暖的"));
    shop.asks("多高").unwrap();
    shop.answers(2, 2, "一米").unwrap();
    assert_eq!(shop.replies.last().map(|reply| reply.number), Some(2));
}

#[test]
fn code_is_pushed_only_by_the_main_session_of_a_step_that_asks_for_it() {
    let mut shop = Shop::new("one");
    let run = shop.sent[0].run.clone();
    let by =
        |shop: &Shop, machine: MachineId, who: &str| shop.factory.may_push(&run, &machine, &session(who));
    assert_eq!(by(&shop, mac(), "main"), Err(Refusal::NoCodeHere));

    shop = Shop::new("write");
    let run = shop.sent[0].run.clone();
    let by =
        |shop: &Shop, machine: MachineId, who: &str| shop.factory.may_push(&run, &machine, &session(who));
    assert_eq!(by(&shop, mac(), "main"), Ok(OrderId(12)));
    assert_eq!(by(&shop, mac(), "worker"), Err(Refusal::OnlyByMain));
    assert_eq!(by(&shop, win(), "main"), Err(Refusal::NotYours(run.clone())));

    let code = Code { commit: "a1".to_owned(), commits: 2, files: 3, added: 40, removed: 5 };
    let pushed = |code: &Code| Event::Pushed { run: run.clone(), machine: mac(), code: code.clone() };
    shop.does(pushed(&code));
    assert_eq!(shop.tries(pushed(&code)), Ok(Receipt::AlreadyDone));
    assert!(matches!(shop.news.last(), Some(NewsKind::Pushed { commits: 2, files: 3, .. })));
    assert_eq!(shop.factory.run(&run).unwrap().missing(), []);
    shop.command(1, Command::Cancel).unwrap();
    assert_eq!(by(&shop, mac(), "main"), Err(Refusal::AlreadyFinished(run.clone())));
    assert_eq!(shop.tries(pushed(&Code { commits: 3, ..code })), Err(Refusal::AlreadyFinished(run.clone())));
}

#[test]
fn new_code_makes_the_old_checks_void() {
    let mut shop = Shop::new("write");
    let run = shop.sent[0].run.clone();
    let passed = CiRun { state: CiState::Passed, name: "test".to_owned(), url: None };
    let ci = Ci { runs: vec![passed], problem: None };
    let seen = |order: u64| Event::Checked { seen: [(OrderId(order), ci.clone())].into() };
    shop.does(seen(12));
    assert_eq!(shop.order().ci, ci);
    shop.does(seen(99));
    let code = Code { commit: "a1".to_owned(), commits: 1, files: 1, added: 1, removed: 0 };
    shop.does(Event::Pushed { run, machine: mac(), code });
    assert_eq!(shop.order().ci, Ci::default(), "旧的检查不算数了");
}

fn after_acceptance() -> Shop {
    let mut shop = Shop::empty();
    shop.does(Event::ReviewChanged {
        policy: a3_core::ReviewPolicy {
            revision: 0,
            enabled: true,
            auto_merge: true,
            skill: Some(step("review")),
            by: Some(someone()),
        },
    });
    shop.does(placed(1, "灯", "accept"));
    shop.does(Event::Opened { key: key(1), order: OrderId(12) });
    shop.does(pull_opened(12));
    accept_code(&mut shop, 1);
    shop.does(Event::Connected { machine: mac(), version: Some("0.13.0".into()) });
    shop
}

#[test]
fn session_profiles_are_bound_to_the_order_and_checked_on_every_dispatch() {
    use a3_core::{Permission, Profile, Sessions, Wait};
    let mut shop = Shop::empty();
    let developer = Model { effort: "low".into(), ..model() };
    let reader = Model { effort: "high".into(), ..model() };
    let profiles = Sessions {
        revision: 0,
        development: Profile { permission: Permission::Ask, model: Some(developer.clone()) },
        review: Profile { permission: Permission::BypassPermissions, model: Some(reader.clone()) },
        by: Some(someone()),
    };
    shop.does(Event::SessionsChanged { sessions: Box::new(profiles) });
    shop.does(Event::ReviewChanged {
        policy: a3_core::ReviewPolicy {
            enabled: true,
            skill: Some(step("review")),
            by: Some(someone()),
            ..Default::default()
        },
    });
    shop.does(placed(1, "灯", "accept"));
    shop.does(Event::SessionsChanged {
        sessions: Box::new(Sessions { revision: 1, by: Some(someone()), ..Default::default() }),
    });
    shop.does(Event::Opened { key: key(1), order: OrderId(12) });
    shop.does(pull_opened(12));
    let connected = |version: &str| Event::Connected { machine: mac(), version: Some(version.into()) };
    shop.does(connected("0.13.0"));
    assert_eq!(shop.factory.wait(shop.order()), Some(Wait::NeedsPlugin));
    assert!(shop.sent.is_empty());
    shop.does(connected("0.14.0"));
    assert_eq!(shop.sent[0].model.as_ref(), Some(&developer));
    assert_eq!(shop.sent[0].permission, Some(Permission::Ask));
    accept_code(&mut shop, 1);
    shop.does(seen(&shop, "first", false));
    assert_eq!(shop.sent.len(), 1);
    shop.does(Event::Tuned { machine: mac(), tuning: Tuning { full_access: true, ..Tuning::default() } });
    assert_eq!(shop.sent.len(), 2);
    let work = &shop.sent[1];
    assert!(work.review && work.session.is_none() && !work.delivers);
    assert_eq!(work.permission, Some(Permission::BypassPermissions));
    assert_eq!(work.model.as_ref(), Some(&reader));
    shop.does(Event::Tuned { machine: mac(), tuning: Tuning::default() });
    shop.does(connected("0.14.0"));
    assert_eq!(shop.sent.len(), 2);
}

#[test]
fn full_access_needs_an_opted_in_machine_and_a_supported_plugin() {
    use a3_core::{Permission, Profile, Sessions, Wait};
    let mut shop = Shop::empty();
    shop.does(Event::SessionsChanged {
        sessions: Box::new(Sessions {
            development: Profile { permission: Permission::BypassPermissions, model: None },
            by: Some(someone()),
            ..Default::default()
        }),
    });
    shop.does(placed(1, "灯", "one"));
    shop.does(Event::Opened { key: key(1), order: OrderId(12) });
    shop.does(pull_opened(12));
    assert_eq!(shop.factory.wait(shop.order()), Some(Wait::NeedsPermission));
    shop.does(Event::Tuned { machine: mac(), tuning: Tuning { full_access: true, ..Tuning::default() } });
    for version in ["0.13.9", "0.14.0-alpha", "0.14.0.extra", "0.+14.0", "wrong"] {
        shop.does(Event::Connected { machine: mac(), version: Some(version.into()) });
        assert!(shop.sent.is_empty());
    }
    shop.does(Event::Connected { machine: mac(), version: Some("0.14.0".into()) });
    assert_eq!(shop.sent.len(), 1);
    assert_eq!(shop.sent[0].permission, Some(Permission::BypassPermissions));
}

#[test]
fn formal_review_checks_plugin_versions_on_dispatch_and_reconnect() {
    let mut shop = after_acceptance();
    let connected = |version: &str| Event::Connected { machine: mac(), version: Some(version.into()) };
    shop.does(connected("0.12.6"));
    shop.does(seen(&shop, "first", false));
    assert_eq!(shop.sent.len(), 1);
    assert!(!shop.sent[0].review && shop.sent[0].permission.is_none());
    for version in ["0.13.0-alpha", "0.13.0.extra", "0.14", "0.+13.0", "wrong"] {
        shop.does(connected(version));
        assert_eq!(shop.sent.len(), 1, "{version}");
    }
    shop.does(connected("0.13.0"));
    assert_eq!(shop.sent.len(), 2);
    assert!(shop.sent[1].review && shop.sent[1].permission.is_none());
    shop.does(connected("0.12.6"));
    assert_eq!(shop.sent.len(), 2);
    shop.does(connected("0.14.0"));
    assert_eq!(shop.sent.len(), 3);
    assert_eq!(shop.sent[1].run, shop.sent[2].run);
}

fn accept_code(shop: &mut Shop, n: usize) {
    let code = Code { commit: n.to_string(), commits: 1, files: 1, added: 1, removed: 0 };
    shop.does(Event::Pushed { run: run(shop.runs), machine: mac(), code });
    shop.passes("main");
    assert_eq!(shop.at(), "等人 human");
    assert!(shop.order().formal().is_none());
    shop.command(n, Command::Approve { note: "已实测".into() }).unwrap();
    shop.writes_down();
    assert_eq!(shop.at(), "Finishing");
    shop.does(Event::Readied { order: OrderId(12) });
}

fn seen(shop: &Shop, head: &str, published: bool) -> Event {
    let review = shop.order().formal().unwrap();
    let version = a3_core::Version {
        url: "pull/13".into(),
        base: "base".into(),
        head: head.to_owned(),
        materials: "files".into(),
    };
    let observation = a3_core::Observation::Snapshot {
        version,
        brief: "按主线检查".into(),
        ci: "等待".into(),
        block: String::new(),
        published,
    };
    Event::Observed { order: OrderId(12), generation: review.generation, observation: Box::new(observation) }
}

fn answer_review(shop: &mut Shop, answer: &str) {
    let reviewer = session(&format!("independent-{}", run(shop.runs)));
    shop.delivers(Outcome::Answered { session: reviewer, answer: answer.into() }).unwrap();
}

#[test]
fn formal_rejection_returns_the_report_to_development_and_requires_human_acceptance_again() {
    let mut shop = after_acceptance();
    shop.does(seen(&shop, "first", false));
    let work = shop.sent.last().unwrap();
    assert!(work.review && work.session.is_none() && !work.delivers);
    let reviewer = session(&format!("independent-{}", work.run));
    assert_eq!(shop.factory.may_push(&work.run, &mac(), &reviewer), Err(Refusal::NoCodeHere));
    let answer = "结论：需修改\n对象：pull/13 base first\n阻断项：lamp.rs:4 一直不亮，无法照明，请接电\n验收：未通过\n下一步：补测试";
    answer_review(&mut shop, answer);
    let ack = seen(&shop, "first", true);
    shop.does(ack.clone());
    shop.ignores(ack);
    shop.writes_down();
    assert_eq!(shop.at(), "在做 write");
    let work = shop.sent.last().unwrap();
    assert!(!work.review && work.text.contains(answer));
    assert_eq!(work.session, Some(session("main")));
    accept_code(&mut shop, 2);
    shop.does(seen(&shop, "second", false));
    assert!(shop.sent.last().unwrap().review);
    assert_eq!(shop.order().formal().unwrap().previous, answer);
}

#[test]
fn formal_review_and_development_are_tidied_separately_after_merge() {
    let mut shop = after_acceptance();
    shop.does(seen(&shop, "first", false));
    let reviewer = session(&format!("independent-{}", run(shop.runs)));
    answer_review(
        &mut shop,
        "结论：评审通过\n对象：pull/13 base first\n阻断项：无。\n验收：实测通过\n下一步：核对 CI",
    );
    shop.does(seen(&shop, "first", true));
    assert!(shop.tidied.is_empty());
    shop.does(Event::Observed {
        order: OrderId(12),
        generation: shop.order().formal().unwrap().generation,
        observation: Box::new(a3_core::Observation::Merged),
    });
    shop.does(Event::Ticked);
    let sessions: Vec<_> = shop.tidied.iter().map(|(_, session)| session.clone()).collect();
    assert_eq!(sessions.len(), 2);
    assert!(sessions.contains(&session("main")) && sessions.contains(&reviewer));
}

#[test]
fn formal_stale_work_is_dropped_and_machine_failure_is_not_a_code_rejection() {
    let mut shop = after_acceptance();
    shop.does(seen(&shop, "first", false));
    let old = run(shop.runs);
    let stale = seen(&shop, "first", true);
    shop.does(seen(&shop, "second", false));
    assert!(shop.dropped.contains(&old));
    shop.ignores(stale);
    shop.ignores(Event::Finished {
        run: old,
        machine: mac(),
        outcome: Outcome::Answered { session: session("old"), answer: "评审通过".into() },
    });
    shop.delivers(Outcome::Failed { session: None, reason: "机器断线".into() }).unwrap();
    assert!(shop.order().formal().unwrap().status().contains("机器故障"));
    assert_eq!(shop.order().returns(), 0);
    shop.command(10, Command::Retry { note: String::new() }).unwrap();
    shop.does(seen(&shop, "second", false));
    answer_review(&mut shop, "结论：大概能过");
    assert!(shop.order().formal().unwrap().can_retry());
    assert_eq!(shop.order().returns(), 0);
}

impl Shop {
    fn says(&mut self, key: usize, note: &str, now: bool) -> Result<Receipt, Refusal> {
        self.command(key, Command::Say { note: note.to_owned(), now })
    }

    fn back_online(&mut self, version: &str) {
        self.does(Event::Disconnected { machine: mac() });
        self.does(Event::Connected { machine: mac(), version: Some(version.to_owned()) });
    }
}

#[test]
fn what_is_said_halfway_is_read_before_anything_is_handed_in() {
    let mut shop = Shop::new("strict");
    assert_eq!(shop.says(1, "  ", false), Err(Refusal::NothingSaid));
    shop.says(1, "灯罩要蓝的", false).unwrap();
    assert_eq!(shop.says(1, "灯罩要蓝的", false), Ok(Receipt::AlreadyDone));
    shop.says(2, "再高一点", false).unwrap();
    assert!(shop.nudges.is_empty() && shop.at() == "在做 do", "排队就不打扰");
    let Err(Refusal::Unheard(words)) = shop.delivers(says(Verdict::Passed, "main", "做好了")) else {
        panic!("没看过就不收");
    };
    assert_eq!(words, format!("{0} 说：灯罩要蓝的\n\n{0} 说：再高一点", someone()));
    assert!(shop.order().attempts.is_empty());
    shop.does(Event::Saw { run: run(1), machine: mac() });
    shop.ignores(Event::Saw { run: run(1), machine: mac() });
    shop.says(3, "算了还是矮一点", false).unwrap();
    let again = shop.delivers(says(Verdict::Passed, "main", "做好了"));
    assert!(
        matches!(again, Err(Refusal::Unheard(words)) if words.contains("矮一点") && !words.contains("蓝的"))
    );
    shop.does(Event::Saw { run: run(1), machine: mac() });
    shop.passes("main");
    let next = &shop.sent.last().unwrap().text;
    let place = |word: &str| next.find(word).unwrap_or_else(|| panic!("任务单里没有 {word}：{next}"));
    assert!(place("怎么算做好") < place("灯罩要蓝的") && place("灯罩要蓝的") < place("矮一点"), "{next}");
}

#[test]
fn what_is_said_before_the_work_starts_goes_out_with_it() {
    let mut shop = Shop::empty();
    shop.does(placed(1, "灯", "strict"));
    shop.does(Event::Opened { key: key(1), order: OrderId(12) });
    shop.says(1, "灯罩要蓝的", true).unwrap();
    shop.does(pull_opened(12));
    assert!(shop.sent.last().unwrap().text.contains("灯罩要蓝的"));
    shop.passes("main");
    assert_eq!(shop.at(), "在做 check", "开工时看过了，不再拦");
    shop.says(2, "底座要木头的", true).unwrap();
    let blocked = shop.delivers(says(Verdict::Blocked, "main", "做不了"));
    assert_eq!(blocked, Ok(Receipt::Applied), "做不了的照收");
}

#[test]
fn an_urgent_word_reaches_the_session_at_once_if_the_plugin_can() {
    let mut shop = Shop::new("review");
    shop.says(1, "灯罩要蓝的", true).unwrap();
    assert!(shop.nudges.is_empty() && shop.factory.hearing(OrderId(12)).is_none(), "旧插件只能排队");
    shop.back_online("0.16.0");
    assert!(shop.nudges.is_empty() && shop.factory.hearing(OrderId(12)).is_some());
    shop.says(2, "再高一点", true).unwrap();
    let nudge = Reply { run: run(1), number: 2, by: someone(), text: "再高一点".to_owned() };
    assert_eq!(shop.nudges, std::slice::from_ref(&nudge));
    shop.back_online("0.16.0");
    assert_eq!(shop.nudges, [nudge.clone(), nudge], "没说送到，连上就再送一次");
    shop.does(Event::Nudged { run: run(1), machine: mac(), number: 2 });
    shop.ignores(Event::Nudged { run: run(1), machine: mac(), number: 2 });
    shop.back_online("0.16.0");
    assert_eq!(shop.nudges.len(), 2, "送到了就不再送");
    let refused = shop.delivers(says(Verdict::Passed, "main", "做好了"));
    assert!(
        matches!(refused, Err(Refusal::Unheard(words)) if words.contains("再高一点")),
        "送到了也再核对一遍"
    );
    shop.does(Event::Saw { run: run(1), machine: mac() });
    shop.passes("main");
    assert_eq!(shop.at(), "在做 check");
    shop.says(3, "底座要木头的", true).unwrap();
    assert_eq!(shop.nudges.len(), 2, "协同在检查，主会话闲着，不去叫它");
}

#[test]
fn a_word_is_written_down_once_and_never_holds_the_work_back() {
    let mut shop = Shop::new("poster");
    shop.says(1, "灯罩要蓝的", false).unwrap();
    let Some(Write::Remark { order, remark }) = shop.writes.last().cloned() else { panic!() };
    assert_eq!((order, remark.number, &*remark.text), (OrderId(12), 1, "灯罩要蓝的"));
    let failed = Event::WriteFailed {
        write: Write::Remark { order, remark: remark.clone() },
        reason: "写不进去".to_owned(),
    };
    assert_eq!(shop.tries(failed), Ok(Receipt::AlreadyDone));
    let kept = |shop: &Shop| Kept { orders: vec![shop.order().clone()], ..Kept::default() };
    let again = Factory::new([mac()]).restore(kept(&shop), 0);
    assert!(again.iter().any(|action| matches!(action, Action::Write(Write::Remark { .. }))), "{again:?}");
    shop.does(Event::Remarked { order, number: 1 });
    let again = Factory::new([mac()]).restore(kept(&shop), 0);
    assert!(!again.iter().any(|action| matches!(action, Action::Write(Write::Remark { .. }))), "{again:?}");

    let written = shop.writes.len();
    shop.says(4, "再矮一点", false).unwrap();
    shop.says(5, "灯座要圆的", false).unwrap();
    assert_eq!(shop.writes.len(), written + 2, "每句只写一次");
    shop.does(Event::Saw { run: run(1), machine: mac() });
    shop.passes("main");
    assert!(
        shop.at().starts_with("等人") && !shop.order().can().contains(&CommandKind::Say),
        "停下来了就用退回"
    );
    assert_eq!(shop.says(2, "再高一点", false), Err(Refusal::NotNow(OrderId(12))));
}
