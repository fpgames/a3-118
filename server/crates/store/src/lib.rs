use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    time::Duration,
};

use a3_core::{
    Entry, Given, Kept, Machine, MachineId, Model, Order, OrderId, OrderKey, Person, PipelineId, Placing,
    RepoId, Run, Site, StepId, StepKey,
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
    pub yard: Kept,
    pub sites: Vec<(Site, Kept)>,
    pub keys: BTreeMap<MachineId, String>,
    pub last_seq: u64,
}

#[derive(Debug, Default)]
pub struct Part<'a> {
    pub repo: Option<&'a RepoId>,
    pub orders: Vec<&'a Order>,
    pub placing: Vec<(&'a OrderKey, Option<&'a Placing>)>,
    pub runs: Vec<&'a Run>,
    pub models: Vec<(&'a StepKey, Option<&'a Model>)>,
}

#[derive(Debug, Default)]
pub struct Batch<'a> {
    pub parts: Vec<Part<'a>>,
    pub machines: Vec<(&'a MachineId, Option<&'a Machine>)>,
    pub sites: &'a [(RepoId, Option<Site>)],
    pub entries: &'a [Entry],
}

impl Part<'_> {
    pub fn is_empty(&self) -> bool {
        self.orders.is_empty() && self.placing.is_empty() && self.runs.is_empty() && self.models.is_empty()
    }
}

impl Batch<'_> {
    pub fn is_empty(&self) -> bool {
        self.parts.iter().all(Part::is_empty)
            && self.machines.is_empty()
            && self.sites.is_empty()
            && self.entries.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Round {
    pub id: i64,
    pub began_at_ms: u64,
    pub settings: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Past {
    pub round: Round,
    pub active: bool,
    pub projects: u64,
    pub orders: u64,
}

pub struct Store {
    url: String,
    connection: PgConnection,
    round: Round,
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
        let round = active(&mut connection).await?;
        Ok(Self { url: url.to_owned(), connection, round })
    }

    pub fn round(&self) -> &Round {
        &self.round
    }

    pub async fn keep_settings(&mut self, sealed: &str) -> Result<(), StoreError> {
        sqlx::query!("UPDATE rounds SET settings = $2 WHERE id = $1", self.round.id, sealed)
            .execute(&mut self.connection)
            .await?;
        self.round.settings = Some(sealed.to_owned());
        Ok(())
    }

    pub async fn rounds(&mut self) -> Result<Vec<Past>, StoreError> {
        let rows = sqlx::query!(
            r#"SELECT id, began_at_ms, settings, active,
               (SELECT COUNT(*) FROM projects WHERE round = rounds.id AND body IS NOT NULL) AS "projects!",
               (SELECT COUNT(*) FROM orders WHERE round = rounds.id) AS "orders!"
               FROM rounds ORDER BY id DESC"#
        );
        let rows = rows.fetch_all(&mut self.connection).await?;
        Ok(rows
            .into_iter()
            .map(|row| Past {
                round: Round { id: row.id, began_at_ms: positive(row.began_at_ms), settings: row.settings },
                active: row.active,
                projects: positive(row.projects),
                orders: positive(row.orders),
            })
            .collect())
    }

    pub async fn elsewhere(&mut self, repo: &RepoId) -> Result<BTreeSet<u64>, StoreError> {
        let numbers = sqlx::query_scalar!(
            "SELECT DISTINCT number FROM orders WHERE LOWER(repo) = LOWER($1) AND round <> $2",
            repo.as_str(),
            self.round.id
        );
        Ok(numbers.fetch_all(&mut self.connection).await?.into_iter().map(positive).collect())
    }

    pub async fn begin_again(&mut self, now_ms: u64) -> Result<(), StoreError> {
        let mut transaction = self.connection.begin().await?;
        sqlx::query!("UPDATE rounds SET active = FALSE WHERE active").execute(&mut *transaction).await?;
        sqlx::query!(
            "INSERT INTO rounds (id, began_at_ms, active) SELECT MAX(id) + 1, $1, TRUE FROM rounds",
            signed(now_ms)
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        self.round = active(&mut self.connection).await?;
        Ok(())
    }

    pub async fn return_to(&mut self, id: i64) -> Result<bool, StoreError> {
        let mut transaction = self.connection.begin().await?;
        sqlx::query!("UPDATE rounds SET active = FALSE WHERE active").execute(&mut *transaction).await?;
        let found = sqlx::query!("UPDATE rounds SET active = TRUE WHERE id = $1", id)
            .execute(&mut *transaction)
            .await?;
        if found.rows_affected() == 0 {
            return Ok(false);
        }
        transaction.commit().await?;
        self.round = active(&mut self.connection).await?;
        Ok(true)
    }

    pub async fn load(&mut self) -> Result<Saved, StoreError> {
        let rows = sqlx::query!(
            r#"SELECT id, key_hash AS "key_hash!", body AS "body!" FROM machines
               WHERE round = $1 AND key_hash IS NOT NULL AND body IS NOT NULL ORDER BY id"#,
            self.round.id
        );
        let (mut machines, mut keys) = (Vec::new(), BTreeMap::new());
        for row in rows.fetch_all(&mut self.connection).await? {
            for machine in understood::<Machine>(vec![row.body], "机器") {
                keys.insert(machine.id.clone(), row.key_hash.clone());
                machines.push(machine);
            }
        }
        let yard = Kept { machines, ..self.kept("").await? };
        let rows = sqlx::query_scalar!(
            r#"SELECT body AS "body!" FROM projects WHERE round = $1 AND body IS NOT NULL ORDER BY repo"#,
            self.round.id
        );
        let mut sites = Vec::new();
        for site in understood::<Site>(rows.fetch_all(&mut self.connection).await?, "项目") {
            let kept = self.kept(site.repo.as_str()).await?;
            sites.push((site, kept));
        }
        let last = sqlx::query_scalar!(r#"SELECT COALESCE(MAX(seq), 0) AS "last!" FROM events"#);
        let last_seq = positive(last.fetch_one(&mut self.connection).await?);
        Ok(Saved { yard, sites, keys, last_seq })
    }

    pub async fn of(&mut self, repo: &RepoId) -> Result<Kept, StoreError> {
        self.kept(repo.as_str()).await
    }

    async fn kept(&mut self, repo: &str) -> Result<Kept, StoreError> {
        let (connection, round) = (&mut self.connection, self.round.id);
        let orders = sqlx::query_scalar!(
            "SELECT body FROM orders WHERE round = $2 AND repo = $1 ORDER BY number",
            repo,
            round
        );
        let orders = understood(orders.fetch_all(&mut *connection).await?, "订单");
        let placing =
            sqlx::query_scalar!("SELECT body FROM unopened WHERE round = $2 AND repo = $1", repo, round);
        let placing = understood(placing.fetch_all(&mut *connection).await?, "还没建好的订单");
        let runs = sqlx::query_scalar!(
            "SELECT body FROM (
               SELECT body, asked_at_ms FROM runs WHERE round = $3 AND repo = $2 ORDER BY open DESC, asked_at_ms DESC LIMIT $1
             ) AS recent ORDER BY asked_at_ms",
            RUNS_LOADED,
            repo,
            round
        );
        let runs = understood(runs.fetch_all(&mut *connection).await?, "执行");
        let rows = sqlx::query!(
            "SELECT pipeline, step, body FROM models WHERE round = $2 AND repo = $1",
            repo,
            round
        );
        let models = rows.fetch_all(&mut *connection).await?.into_iter().filter_map(|row| {
            let key = (PipelineId::parse(&row.pipeline).ok()?, StepId::parse(&row.step).ok()?);
            Some((key, understood(vec![row.body], "选好的模型").pop()?))
        });
        Ok(Kept { orders, placing, runs, machines: Vec::new(), models: models.collect() })
    }

    pub async fn save(&mut self, batch: &Batch<'_>) -> Result<(), StoreError> {
        let mut tries = 0;
        loop {
            match write(&mut self.connection, self.round.id, batch).await {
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

    pub async fn adopt(&mut self, known: &[(MachineId, String)]) -> Result<Vec<MachineId>, StoreError> {
        let mut fresh = Vec::new();
        for (id, key) in known {
            let body = json(&Machine::new(id.clone()));
            let written = sqlx::query!(
                "INSERT INTO machines (id, key_hash, body, round) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
                id.as_str(),
                key,
                body,
                self.round.id
            );
            if written.execute(&mut self.connection).await?.rows_affected() > 0 {
                fresh.push(id.clone());
            }
        }
        Ok(fresh)
    }

    pub async fn settle(&mut self, repo: &RepoId) -> Result<(), StoreError> {
        let round = self.round.id;
        let bodies = sqlx::query_scalar!(
            r#"SELECT body AS "body!" FROM machines WHERE round = $1 AND body IS NOT NULL"#,
            round
        );
        let machines = understood::<Machine>(bodies.fetch_all(&mut self.connection).await?, "机器");
        let given: Given =
            machines.into_iter().map(|machine| (machine.id, machine.tuning.pipelines)).collect();
        let (name, site) = (
            repo.as_str(),
            json(&Site {
                repo: repo.clone(),
                given,
                fits: BTreeMap::new(),
                sessions: Box::default(),
                review: a3_core::ReviewPolicy::default(),
            }),
        );
        let mut transaction = self.connection.begin().await?;
        for old in [
            sqlx::query!("UPDATE orders SET repo = $1 WHERE round = $2 AND repo = ''", name, round),
            sqlx::query!("UPDATE unopened SET repo = $1 WHERE round = $2 AND repo = ''", name, round),
            sqlx::query!(
                "UPDATE runs SET repo = $1 WHERE round = $2 AND repo = '' AND order_number IS NOT NULL",
                name,
                round
            ),
            sqlx::query!("UPDATE events SET repo = $1 WHERE round = $2 AND repo = ''", name, round),
            sqlx::query!("UPDATE models SET repo = $1 WHERE round = $2 AND repo = ''", name, round),
            sqlx::query!(
                "INSERT INTO projects (repo, body, round) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
                name,
                site,
                round
            ),
        ] {
            old.execute(&mut *transaction).await?;
        }
        Ok(transaction.commit().await?)
    }

    pub async fn people(&mut self) -> Result<Vec<(Person, String)>, StoreError> {
        let rows = sqlx::query!("SELECT name, sealed FROM people WHERE round = $1", self.round.id);
        let rows = rows.fetch_all(&mut self.connection).await?;
        Ok(rows.into_iter().filter_map(|row| Some((Person::parse(&row.name).ok()?, row.sealed))).collect())
    }

    pub async fn keep_person(&mut self, person: &Person, sealed: Option<&str>) -> Result<(), StoreError> {
        let name = person.as_str().to_ascii_lowercase();
        let written = match sealed {
            Some(sealed) => sqlx::query!(
                "INSERT INTO people (name, sealed, round) VALUES ($1, $2, $3)
                 ON CONFLICT (round, name) DO UPDATE SET sealed = $2",
                name,
                sealed,
                self.round.id
            ),
            None => sqlx::query!("DELETE FROM people WHERE round = $2 AND name = $1", name, self.round.id),
        };
        written.execute(&mut self.connection).await?;
        Ok(())
    }

    pub async fn give_key(&mut self, id: &MachineId, key: &str) -> Result<(), StoreError> {
        let given = sqlx::query!(
            "UPDATE machines SET key_hash = $2 WHERE round = $3 AND id = $1",
            id.as_str(),
            key,
            self.round.id
        );
        given.execute(&mut self.connection).await?;
        Ok(())
    }

    pub async fn entries(&mut self, repo: &RepoId, order: OrderId) -> Result<Vec<Entry>, StoreError> {
        let rows = sqlx::query!(
            "SELECT seq, repo, body FROM events WHERE round = $3 AND repo = $1 AND order_number = $2 ORDER BY seq",
            repo.as_str(),
            number(order),
            self.round.id
        );
        let rows = rows.fetch_all(&mut self.connection).await?;
        Ok(rows.into_iter().filter_map(|row| entry(row.seq, &row.repo, row.body)).collect())
    }

    pub async fn recent(&mut self, limit: i64) -> Result<Vec<Entry>, StoreError> {
        let rows = sqlx::query!(
            r#"SELECT seq AS "seq!", repo AS "repo!", body AS "body!" FROM (
                 SELECT seq, repo, body FROM events WHERE round = $2 ORDER BY seq DESC LIMIT $1
               ) AS newest ORDER BY seq"#,
            limit,
            self.round.id
        );
        let rows = rows.fetch_all(&mut self.connection).await?;
        Ok(rows.into_iter().filter_map(|row| entry(row.seq, &row.repo, row.body)).collect())
    }
}

async fn active(connection: &mut PgConnection) -> Result<Round, StoreError> {
    let row = sqlx::query!("SELECT id, began_at_ms, settings FROM rounds WHERE active");
    let row = row.fetch_one(connection).await?;
    Ok(Round { id: row.id, began_at_ms: positive(row.began_at_ms), settings: row.settings })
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

async fn write(connection: &mut PgConnection, round: i64, batch: &Batch<'_>) -> Result<(), sqlx::Error> {
    let mut transaction = connection.begin().await?;
    for part in &batch.parts {
        write_part(&mut transaction, round, part).await?;
    }
    for (id, machine) in &batch.machines {
        write_machine(&mut transaction, round, id, *machine).await?;
    }
    for (repo, site) in batch.sites {
        sqlx::query!(
            "INSERT INTO projects (repo, body, round) VALUES ($1, $2, $3)
             ON CONFLICT (round, repo) DO UPDATE SET body = $2",
            repo.as_str(),
            site.as_ref().map(json),
            round
        )
        .execute(&mut *transaction)
        .await?;
    }
    for Entry { seq, repo, news } in batch.entries {
        let (order, at_ms) = (number(news.order), signed(news.at_ms));
        sqlx::query!(
            "INSERT INTO events (seq, order_number, at_ms, body, repo, round) VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (seq) DO NOTHING",
            signed(*seq),
            order,
            at_ms,
            json(news),
            repo.as_str(),
            round
        )
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await
}

async fn write_part(
    transaction: &mut Transaction<'_, Postgres>,
    round: i64,
    part: &Part<'_>,
) -> Result<(), sqlx::Error> {
    let repo = part.repo.map_or("", RepoId::as_str);
    for order in &part.orders {
        write_order(transaction, (round, repo), order).await?;
    }
    for (key, placing) in &part.placing {
        let written = match placing {
            Some(placing) => sqlx::query!(
                "INSERT INTO unopened (key, body, repo, round) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (round, key) DO UPDATE SET body = $2",
                key.as_str(),
                json(placing),
                repo,
                round
            ),
            None => sqlx::query!("DELETE FROM unopened WHERE round = $2 AND key = $1", key.as_str(), round),
        };
        written.execute(&mut **transaction).await?;
    }
    let (open, closed): (Vec<&Run>, Vec<&Run>) = part.runs.iter().partition(|run| run.state.is_open());
    for run in closed.into_iter().chain(open) {
        write_run(transaction, (round, repo), run).await?;
    }
    for ((pipeline, step), model) in &part.models {
        write_model(transaction, (round, repo), (pipeline, step), *model).await?;
    }
    Ok(())
}

async fn write_order(
    transaction: &mut Transaction<'_, Postgres>,
    (round, repo): (i64, &str),
    order: &Order,
) -> Result<(), sqlx::Error> {
    let body = json(order);
    let stage = body.pointer("/stage/kind").and_then(Value::as_str).unwrap_or_default().to_owned();
    sqlx::query!(
        "INSERT INTO orders (number, key, title, stage, body, repo, round) VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (round, repo, number) DO UPDATE SET stage = $4, body = $5",
        number(order.id),
        order.key.as_str(),
        order.spec.title(),
        stage,
        body,
        repo,
        round
    )
    .execute(&mut **transaction)
    .await
    .map(|_| ())
}

async fn write_run(
    transaction: &mut Transaction<'_, Postgres>,
    (round, repo): (i64, &str),
    run: &Run,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO runs (id, order_number, machine, session, open, asked_at_ms, body, repo, round)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (id) DO UPDATE SET session = $4, open = $5, body = $7 WHERE runs.round = $9",
        run.id.as_str(),
        run.order.map(number),
        run.machine.as_str(),
        run.session.as_ref().map(a3_core::SessionId::as_str),
        run.state.is_open(),
        signed(run.asked_at_ms),
        json(run),
        repo,
        round
    )
    .execute(&mut **transaction)
    .await
    .map(|_| ())
}

async fn write_machine(
    transaction: &mut Transaction<'_, Postgres>,
    round: i64,
    id: &MachineId,
    machine: Option<&Machine>,
) -> Result<(), sqlx::Error> {
    let written = match machine {
        Some(machine) => sqlx::query!(
            "INSERT INTO machines (id, body, round) VALUES ($1, $2, $3)
             ON CONFLICT (round, id) DO UPDATE SET body = $2",
            id.as_str(),
            json(machine),
            round
        ),
        None => {
            sqlx::query!(
                "UPDATE machines SET key_hash = NULL, body = NULL WHERE round = $2 AND id = $1",
                id.as_str(),
                round
            )
        }
    };
    written.execute(&mut **transaction).await.map(|_| ())
}

async fn write_model(
    transaction: &mut Transaction<'_, Postgres>,
    (round, repo): (i64, &str),
    (pipeline, step): (&PipelineId, &StepId),
    model: Option<&Model>,
) -> Result<(), sqlx::Error> {
    let (pipeline, step) = (pipeline.as_str(), step.as_str());
    let written = match model {
        Some(model) => sqlx::query!(
            "INSERT INTO models (pipeline, step, body, repo, round) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (round, repo, pipeline, step) DO UPDATE SET body = $3",
            pipeline,
            step,
            json(model),
            repo,
            round
        ),
        None => sqlx::query!(
            "DELETE FROM models WHERE round = $4 AND pipeline = $1 AND step = $2 AND repo = $3",
            pipeline,
            step,
            repo,
            round
        ),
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

fn entry(seq: i64, repo: &str, body: Value) -> Option<Entry> {
    let repo = RepoId::parse(repo).ok()?;
    Some(Entry { seq: positive(seq), repo, news: serde_json::from_value(body).ok()? })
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
