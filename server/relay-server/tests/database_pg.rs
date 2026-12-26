#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "common/database.rs"]
mod database;

use sqlx::{Connection, PgConnection};

#[tokio::test]
async fn shared_server_creates_isolated_databases_and_rejects_invalid_url() {
    const CHILD: &str = "RELAY_DATABASE_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let (first_guard, first_url) = database::start().await;
        let (second_guard, second_url) = database::start().await;
        assert!(first_guard.is_none() && second_guard.is_none());
        let mut first = PgConnection::connect(&first_url).await.unwrap();
        let mut second = PgConnection::connect(&second_url).await.unwrap();
        let first_name: String = sqlx::query_scalar("SELECT current_database()")
            .fetch_one(&mut first)
            .await
            .unwrap();
        let second_name: String = sqlx::query_scalar("SELECT current_database()")
            .fetch_one(&mut second)
            .await
            .unwrap();
        assert_ne!(first_name, second_name);
        for connection in [&mut first, &mut second] {
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_class WHERE relnamespace = 'public'::regnamespace AND relkind = 'r'")
                .fetch_one(connection)
                .await
                .unwrap();
            assert_eq!(count, 0);
        }
        sqlx::query("CREATE TABLE shared_server_isolation (id integer)")
            .execute(&mut first)
            .await
            .unwrap();
        let exists: bool =
            sqlx::query_scalar("SELECT to_regclass('public.shared_server_isolation') IS NOT NULL")
                .fetch_one(&mut second)
                .await
                .unwrap();
        assert!(!exists);
        return;
    }

    let (_guard, url) = database::start().await;
    tokio::task::spawn_blocking(move || {
        let executable = std::env::current_exe().unwrap();
        let run = |url: &str| {
            std::process::Command::new(&executable)
                .args([
                    "--exact",
                    "shared_server_creates_isolated_databases_and_rejects_invalid_url",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("RELAY_TEST_POSTGRES_URL", url)
                .output()
                .unwrap()
        };
        let valid = run(&url);
        assert!(valid.status.success(), "shared server child failed");
        for url in [
            "not a postgres URL",
            "postgres://user:password@127.0.0.1:1/postgres",
        ] {
            let invalid = run(url);
            assert!(!invalid.status.success());
            assert!(String::from_utf8_lossy(&invalid.stderr).contains(
                "RELAY_TEST_POSTGRES_URL must be a reachable plain postgres://user:password@host:port/database URL"
            ));
        }
    })
    .await
    .unwrap();
}
