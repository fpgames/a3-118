use std::{collections::BTreeMap, fmt, time::Duration};

use a3_core::{
    Entry, Kept, Machine, MachineId, Model, Order, OrderId, OrderKey, PipelineId, Placing, Run, StepId,
    StepKey,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use sqlx::{Connection, PgConnection, Postgres, Transaction, migrate::Migrator};
use tokio::time::sleep;
use tracing::{error, warn};

static MIGRATIONS: Migrator = Migrator { ignore_missing: true, ..sqlx::migrate!() };

const LOCK: i64 = 3118;
const RUNS_LOADED: i64 = 2_000;
const TRIES: u32 = 300;
const PAUSE: Duration = Duration::from_millis(100);

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("A3_DATABASE_URL 要写成 postgres://账号:口令@主机/库名")]
    Address,
    #[error("另一个 Server 正在用这个数据库")]
    Taken,
    #[error("数据库出错了：{0}")]
    Database(String),
}

impl From<sqlx::Error> for StoreError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error.to_string())
    }
}

impl From<sqlx::migrate::MigrateError> for StoreError {
    fn from(error: sqlx::migrate::MigrateError) -> Self {
        Self::Database(error.to_string())
    }
}

#[derive(Debug, Default)]
pub struct Saved {
    pub kept: Kept,
    pub keys: BTreeMap<MachineId, String>,
    pub last_seq: u64,
}

#[derive(Debug, Default)]
pub struct Batch<'a> {
    pub orders: Vec<&'a Order>,
    pub placing: Vec<(&'a OrderKey, Option<&'a Placing>)>,
    pub runs: Vec<&'a Run>,
    pub machines: Vec<(&'a MachineId, Option<&'a Machine>)>,
    pub models: Vec<(&'a StepKey, Option<&'a Model>)>,
    pub entries: &'a [Entry],
}

impl Batch<'_> {
    pub fn is_empty(&self) -> bool {
        self.orders.is_empty()
            && self.placing.is_empty()
            && self.runs.is_empty()
            && self.machines.is_empty()
            && self.models.is_empty()
            && self.entries.is_empty()
    }
}

pub struct Store {
    url: String,
    connection: PgConnection,
}

impl fmt::Debug for Store {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Store")
    }
}

impl Store {
    pub async fn open(url: &str) -> Result<Self, StoreError> {
        if !url.starts_with("postgres://") && !url.starts_with("postgresql://") {
            return Err(StoreError::Address);
        }
        let mut connection = connect(url).await?;
        MIGRATIONS.run(&mut connection).await?;
        Ok(Self { url: url.to_owned(), connection })
    }

    pub async fn load(&mut self) -> Result<Saved, StoreError> {
        let connection = &mut self.connection;
        let orders =
            sqlx::query_scalar!("SELECT body FROM orders ORDER BY number").fetch_all(&mut *connection);
        let orders = understood(orders.await?, "订单");
        let placing = sqlx::query_scalar!("SELECT body FROM unopened").fetch_all(&mut *connection);
        let placing = understood(placing.await?, "还没建好的订单");
        let runs = sqlx::query_scalar!(
            "SELECT body FROM (
               SELECT body, asked_at_ms FROM runs ORDER BY open DESC, asked_at_ms DESC LIMIT $1
             ) AS recent ORDER BY asked_at_ms",
            RUNS_LOADED
        );
        let runs = understood(runs.fetch_all(&mut *connection).await?, "执行");
        let rows = sqlx::query!(
            r#"SELECT id, key_hash AS "key_hash!", body AS "body!" FROM machines
               WHERE key_hash IS NOT NULL AND body IS NOT NULL ORDER BY id"#
        );
        let (mut machines, mut keys) = (Vec::new(), BTreeMap::new());
        for row in rows.fetch_all(&mut *connection).await? {
            for machine in understood::<Machine>(vec![row.body], "机器") {
                keys.insert(machine.id.clone(), row.key_hash.clone());
                machines.push(machine);
            }
        }
        let rows = sqlx::query!("SELECT pipeline, step, body FROM models").fetch_all(&mut *connection);
        let models = rows.await?.into_iter().filter_map(|row| {
            let key = (PipelineId::parse(&row.pipeline).ok()?, StepId::parse(&row.step).ok()?);
            Some((key, understood(vec![row.body], "选好的模型").pop()?))
        });
        let kept = Kept { orders, placing, runs, machines, models: models.collect() };
        let last = sqlx::query_scalar!(r#"SELECT COALESCE(MAX(seq), 0) AS "last!" FROM events"#);
        let last_seq = positive(last.fetch_one(&mut *connection).await?);
        Ok(Saved { kept, keys, last_seq })
    }

    pub async fn save(&mut self, batch: &Batch<'_>) -> Result<(), StoreError> {
        let mut tries = 0;
        loop {
            match write(&mut self.connection, batch).await {
                Ok(()) => return Ok(()),
                Err(problem) if is_passing(&problem) && tries < TRIES => {
                    tries += 1;
                    warn!(tries, "数据库断开了，重新连。{problem}");
                    sleep(PAUSE).await;
                    if let Ok(connection) = connect(&self.url).await {
                        self.connection = connection;
                    }
                }
                Err(problem) => return Err(problem.into()),
            }
        }
    }

    pub async fn adopt(&mut self, known: &[(MachineId, String)]) -> Result<(), StoreError> {
        for (id, key) in known {
            let body = json(&Machine::new(id.clone()));
            sqlx::query!(
                "INSERT INTO machines (id, key_hash, body) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
                id.as_str(),
                key,
                body
            )
            .execute(&mut self.connection)
            .await?;
        }
        Ok(())
    }

    pub async fn give_key(&mut self, id: &MachineId, key: &str) -> Result<(), StoreError> {
        sqlx::query!("UPDATE machines SET key_hash = $2 WHERE id = $1", id.as_str(), key)
            .execute(&mut self.connection)
            .await?;
        Ok(())
    }

    pub async fn entries(&mut self, order: OrderId) -> Result<Vec<Entry>, StoreError> {
        let rows =
            sqlx::query!("SELECT seq, body FROM events WHERE order_number = $1 ORDER BY seq", number(order));
        let rows = rows.fetch_all(&mut self.connection).await?;
        Ok(rows.into_iter().filter_map(|row| entry(row.seq, row.body)).collect())
    }

    pub async fn recent(&mut self, limit: i64) -> Result<Vec<Entry>, StoreError> {
        let rows = sqlx::query!(
            r#"SELECT seq AS "seq!", body AS "body!" FROM (
                 SELECT seq, body FROM events ORDER BY seq DESC LIMIT $1
               ) AS newest ORDER BY seq"#,
            limit
        );
        let rows = rows.fetch_all(&mut self.connection).await?;
        Ok(rows.into_iter().filter_map(|row| entry(row.seq, row.body)).collect())
    }
}

async fn connect(url: &str) -> Result<PgConnection, StoreError> {
    let mut connection = PgConnection::connect(url).await?;
    for _ in 0..TRIES {
        let locked = sqlx::query_scalar!(r#"SELECT pg_try_advisory_lock($1) AS "locked!""#, LOCK);
        if locked.fetch_one(&mut connection).await? {
            return Ok(connection);
        }
        sleep(PAUSE).await;
    }
    Err(StoreError::Taken)
}

async fn write(connection: &mut PgConnection, batch: &Batch<'_>) -> Result<(), sqlx::Error> {
    let mut transaction = connection.begin().await?;
    for order in &batch.orders {
        write_order(&mut transaction, order).await?;
    }
    for (key, placing) in &batch.placing {
        match placing {
            Some(placing) => {
                let (key, body) = (key.as_str(), json(placing));
                sqlx::query!("INSERT INTO unopened (key, body) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET body = $2", key, body)
                    .execute(&mut *transaction)
                    .await?;
            }
            None => {
                sqlx::query!("DELETE FROM unopened WHERE key = $1", key.as_str())
                    .execute(&mut *transaction)
                    .await?;
            }
        }
    }
    let (open, closed): (Vec<&Run>, Vec<&Run>) = batch.runs.iter().partition(|run| run.state.is_open());
    for run in closed.into_iter().chain(open) {
        write_run(&mut transaction, run).await?;
    }
    for (id, machine) in &batch.machines {
        write_machine(&mut transaction, id, *machine).await?;
    }
    for ((pipeline, step), model) in &batch.models {
        write_model(&mut transaction, pipeline, step, *model).await?;
    }
    for Entry { seq, news } in batch.entries {
        let (order, at_ms) = (number(news.order), signed(news.at_ms));
        sqlx::query!(
            "INSERT INTO events (seq, order_number, at_ms, body) VALUES ($1, $2, $3, $4) ON CONFLICT (seq) DO NOTHING",
            signed(*seq),
            order,
            at_ms,
            json(news)
        )
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await
}

async fn write_order(transaction: &mut Transaction<'_, Postgres>, order: &Order) -> Result<(), sqlx::Error> {
    let body = json(order);
    let stage = body.pointer("/stage/kind").and_then(Value::as_str).unwrap_or_default().to_owned();
    sqlx::query!(
        "INSERT INTO orders (number, key, title, stage, body) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (number) DO UPDATE SET stage = $4, body = $5",
        number(order.id),
        order.key.as_str(),
        order.spec.title(),
        stage,
        body
    )
    .execute(&mut **transaction)
    .await
    .map(|_| ())
}

async fn write_run(transaction: &mut Transaction<'_, Postgres>, run: &Run) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO runs (id, order_number, machine, session, open, asked_at_ms, body)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (id) DO UPDATE SET session = $4, open = $5, body = $7",
        run.id.as_str(),
        run.order.map(number),
        run.machine.as_str(),
        run.session.as_ref().map(a3_core::SessionId::as_str),
        run.state.is_open(),
        signed(run.asked_at_ms),
        json(run)
    )
    .execute(&mut **transaction)
    .await
    .map(|_| ())
}

async fn write_machine(
    transaction: &mut Transaction<'_, Postgres>,
    id: &MachineId,
    machine: Option<&Machine>,
) -> Result<(), sqlx::Error> {
    let written = match machine {
        Some(machine) => sqlx::query!(
            "INSERT INTO machines (id, body) VALUES ($1, $2) ON CONFLICT (id) DO UPDATE SET body = $2",
            id.as_str(),
            json(machine)
        ),
        None => {
            sqlx::query!("UPDATE machines SET key_hash = NULL, body = NULL WHERE id = $1", id.as_str())
        }
    };
    written.execute(&mut **transaction).await.map(|_| ())
}

async fn write_model(
    transaction: &mut Transaction<'_, Postgres>,
    pipeline: &PipelineId,
    step: &StepId,
    model: Option<&Model>,
) -> Result<(), sqlx::Error> {
    let (pipeline, step) = (pipeline.as_str(), step.as_str());
    let written = match model {
        Some(model) => sqlx::query!(
            "INSERT INTO models (pipeline, step, body) VALUES ($1, $2, $3)
             ON CONFLICT (pipeline, step) DO UPDATE SET body = $3",
            pipeline,
            step,
            json(model)
        ),
        None => sqlx::query!("DELETE FROM models WHERE pipeline = $1 AND step = $2", pipeline, step),
    };
    written.execute(&mut **transaction).await.map(|_| ())
}

fn is_passing(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Io(_) | sqlx::Error::Tls(_) | sqlx::Error::Protocol(_))
        || error
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code)
            .is_some_and(|code| code.starts_with("57P"))
}

fn json(value: &impl Serialize) -> Value {
    serde_json::to_value(value).expect("这些类型都能写成 JSON")
}

fn understood<T: DeserializeOwned>(bodies: Vec<Value>, what: &str) -> Vec<T> {
    let read = bodies.into_iter().filter_map(|body| match serde_json::from_value(body) {
        Ok(value) => Some(value),
        Err(problem) => {
            error!("数据库里有一条{what}看不懂，跳过它，等着从 GitHub 读回来。{problem}");
            None
        }
    });
    read.collect()
}

fn entry(seq: i64, body: Value) -> Option<Entry> {
    Some(Entry { seq: positive(seq), news: serde_json::from_value(body).ok()? })
}

fn number(OrderId(number): OrderId) -> i64 {
    signed(number)
}

fn signed(number: u64) -> i64 {
    i64::try_from(number).expect("编号和毫秒数都放得下")
}

fn positive(number: i64) -> u64 {
    u64::try_from(number).expect("编号都是正数，数据库守着")
}
