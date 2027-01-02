#![expect(clippy::unwrap_used, reason = "测试失败时立刻停下")]

use std::{collections::BTreeSet, future::pending, io, time::Duration};

use a3_app::{Setup, Tools, World, serve_with};
use a3_core::{Ask, MachineId, Outcome, Receipt, SessionId};
use a3_gateway::{Access, Call, Request, Requests, Surroundings, Transport};
use futures_util::StreamExt;
use tokio::{sync::oneshot, time::timeout};

struct Memory;

impl Transport for Memory {
    async fn run(
        self,
        _: Access,
        requests: Requests,
        _: Surroundings,
        _: impl Future<Output = ()> + Send + 'static,
    ) -> io::Result<()> {
        let machine = MachineId::parse("worker").unwrap();
        let (reply, listening) = oneshot::channel();
        requests
            .send(Request::Listen { machine: machine.clone(), version: None, can_renew: false, reply })
            .await
            .unwrap();
        let line = listening.await.unwrap().unwrap();
        assert!(line.open().next().is_none());

        let ask = Ask {
            machine: machine.clone(),
            text: "hello".to_owned(),
            continues: None,
            expects: BTreeSet::new(),
        };
        let (reply, asked) = oneshot::channel();
        requests.send(Request::Ask { ask, reply }).await.unwrap();
        let run = asked.await.unwrap().unwrap();
        let (reply, connected) = oneshot::channel();
        requests
            .send(Request::Listen { machine: machine.clone(), version: None, can_renew: false, reply })
            .await
            .unwrap();
        let fresh = connected.await.unwrap().unwrap();
        assert!(line.calls().next().await.is_none());
        assert!(fresh.open().eq([&run]));
        let mut calls = fresh.calls();
        let Some(Call::Do(parcel)) = calls.next().await else {
            panic!("没有收到任务");
        };
        assert_eq!(parcel.repo, None);
        assert_eq!(parcel.work.run, run);
        assert_eq!(parcel.work.text, "hello");
        let (reply, done) = oneshot::channel();
        let outcome =
            Outcome::Answered { session: SessionId::parse("session").unwrap(), answer: "ok".to_owned() };
        requests.send(Request::Finish { run, machine, outcome, reply }).await.unwrap();
        assert_eq!(done.await.unwrap().unwrap(), Receipt::Applied);
        Ok(())
    }
}

#[tokio::test]
async fn same_engine_can_run_without_a_socket_and_stops_when_transport_returns() {
    let access = Access::parse(&"a".repeat(40), &format!("worker={}", "m".repeat(40))).unwrap();
    let tools = Tools { storage: None, supply: None, door: None, people: None, store: None, house: None };
    let setup = Setup { access, world: World::real(), tools, web: None };
    timeout(Duration::from_secs(3), serve_with(Memory, setup, pending())).await.unwrap().unwrap();
}
