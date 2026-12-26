use sqlx::Connection;
use testcontainers_modules::{
    postgres::Postgres,
    testcontainers::{ContainerAsync, ImageExt, runners::AsyncRunner},
};

pub type Guard = Option<ContainerAsync<Postgres>>;

#[allow(clippy::expect_used)]
pub async fn start() -> (Guard, String) {
    match std::env::var_os("RELAY_TEST_POSTGRES_URL") {
        Some(url) => {
            let url = url
                .into_string()
                .expect("RELAY_TEST_POSTGRES_URL must be a reachable plain postgres://user:password@host:port/database URL");
            let parts = url.strip_prefix("postgres://").and_then(|rest| {
                let (authority, database) = rest.split_once('/')?;
                let (credentials, host_port) = authority.rsplit_once('@')?;
                let (user, password) = credentials.split_once(':')?;
                let (host, port) = host_port.rsplit_once(':')?;
                (!user.is_empty()
                    && !password.is_empty()
                    && !host.is_empty()
                    && !database.is_empty()
                    && !database.contains('/')
                    && !url.contains(['?', '#'])
                    && !url.chars().any(char::is_whitespace)
                    && port.parse::<u16>().is_ok_and(|port| port != 0)
                    && url.parse::<sqlx::postgres::PgConnectOptions>().is_ok())
                .then_some(())
            });
            assert!(
                parts.is_some(),
                "RELAY_TEST_POSTGRES_URL must be a reachable plain postgres://user:password@host:port/database URL"
            );
            let mut connection = sqlx::PgConnection::connect(&url)
                .await
                .expect("RELAY_TEST_POSTGRES_URL must be a reachable plain postgres://user:password@host:port/database URL");
            let name = format!("relay_test_{}", uuid::Uuid::now_v7().simple());
            // The identifier contains only the fixed prefix and hexadecimal UUID digits.
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "CREATE DATABASE {name} TEMPLATE template0"
            )))
            .execute(&mut connection)
            .await
            .expect("RELAY_TEST_POSTGRES_URL must permit creating test databases");
            connection
                .close()
                .await
                .expect("close test database connection");
            let (base, _) = url.rsplit_once('/').expect("validated database URL");
            let database_url = format!("{base}/{name}");
            // The owner discards the shared server and its databases after the checks.
            (None, database_url)
        }
        None => {
            let container = Postgres::default()
                .with_tag("17-alpine")
                .start()
                .await
                .expect("start PostgreSQL test container");
            let url = format!(
                "postgres://postgres:postgres@{}:{}/postgres",
                container
                    .get_host()
                    .await
                    .expect("PostgreSQL container host"),
                container
                    .get_host_port_ipv4(5432)
                    .await
                    .expect("PostgreSQL container port")
            );
            (Some(container), url)
        }
    }
}
