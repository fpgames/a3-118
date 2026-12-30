use std::env;

use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection};

const ADDRESS: &str = "A3_TEST_DATABASE_URL";

pub struct Database {
    pub url: String,
}

impl Database {
    pub async fn new() -> Self {
        let admin = env::var(ADDRESS).expect("要有测试用的数据库。用 npm run test:server 跑，它会自己起一个");
        let mut bytes = [0_u8; 8];
        getrandom::fill(&mut bytes).unwrap();
        let name = format!("t_{}", u64::from_le_bytes(bytes));
        let mut connection = PgConnection::connect(&admin).await.unwrap();
        connection.execute(AssertSqlSafe(format!("CREATE DATABASE {name}"))).await.unwrap();
        connection.close().await.unwrap();
        let (server, _) = admin.rsplit_once('/').unwrap();
        Self { url: format!("{server}/{name}") }
    }
}
