//! Operator CLI command `relay-server matching-reports [--handled <id>]` (`ADR-069`, `ADR-072`).
use std::io::Write;

use sqlx::types::Uuid;
use time::format_description::well_known::Rfc3339;

use crate::{
    config::{ConfigError, DatabaseConfig},
    infrastructure::postgres::{
        self, PgUnitOfWork, conversations::PgConversationRepository, taste::PgTasteRepository,
    },
    modules::{
        conversations::ChatReportAdmin,
        taste::{KEPT_DAYS, LIST_LIMIT, ReportAdmin, TasteError, UnhandledReport},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    List,
    Handle(Uuid),
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum MatchingReportsError {
    #[error("usage: relay-server matching-reports [--handled <id>]")]
    Usage,
    #[error("invalid report id")]
    InvalidId,
    #[error("report not found")]
    NotFound,
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("database is not reachable")]
    Database,
    #[error(transparent)]
    Taste(#[from] TasteError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("failed to format report timestamp")]
    TimestampFormat,
}

fn parse_args(args: &[&str]) -> Result<Action, MatchingReportsError> {
    match args {
        [] => Ok(Action::List),
        ["--handled", raw_id] => {
            let id = Uuid::parse_str(raw_id).map_err(|_| MatchingReportsError::InvalidId)?;
            Ok(Action::Handle(id))
        }
        _ => Err(MatchingReportsError::Usage),
    }
}

fn write_report_line(
    out: &mut impl Write,
    report: &UnhandledReport,
    conversation: Option<Uuid>,
) -> Result<(), MatchingReportsError> {
    let timestamp = report
        .created_at
        .format(&Rfc3339)
        .map_err(|_| MatchingReportsError::TimestampFormat)?;
    writeln!(
        out,
        "{}\t{}\t{}\t{}\t{}\t{}\t{}",
        report.id,
        timestamp,
        report.reason.as_str(),
        report.reporter.0,
        report.reported.0,
        if conversation.is_some() {
            "chat"
        } else {
            "introduction"
        },
        conversation.map_or_else(String::new, |id| id.to_string())
    )?;
    Ok(())
}

/// Lists unhandled reports to standard output, or marks one handled, and prunes
/// handled reports older than [`KEPT_DAYS`] after `handled_at` (`ADR-069`, `ADR-072`).
pub(crate) async fn run(args: &[&str]) -> Result<(), MatchingReportsError> {
    let action = parse_args(args)?;
    let db_config = DatabaseConfig::from_env(|name| std::env::var(name).ok())?;
    let pool = postgres::connect_pool(&db_config)
        .await
        .map_err(|_| MatchingReportsError::Database)?;
    let service = ReportAdmin::new(PgUnitOfWork::new(pool.clone()), PgTasteRepository);
    let chats = ChatReportAdmin::new(PgUnitOfWork::new(pool.clone()), PgConversationRepository);
    let result = match action {
        Action::List => {
            service.prune_handled(KEPT_DAYS).await?;
            chats
                .prune_handled(KEPT_DAYS)
                .await
                .map_err(TasteError::from)?;
            let (introductions, more_introductions) = service.list_unhandled().await?;
            let chat_reports = chats.list_unhandled().await.map_err(TasteError::from)?;
            let more_chats = chat_reports.len() > LIST_LIMIT;
            let mut reports: Vec<_> = introductions.into_iter().map(|r| (r, None)).collect();
            for chat in chat_reports {
                reports.push((
                    UnhandledReport {
                        id: chat.id,
                        created_at: chat.created_at,
                        reason: crate::modules::taste::ReportReason::parse(&chat.reason)?,
                        reporter: chat.reporter,
                        reported: chat.reported,
                    },
                    Some(chat.conversation_id),
                ));
            }
            reports.sort_by_key(|(report, _)| {
                (
                    !matches!(report.reason.as_str(), "underage" | "threat"),
                    report.created_at,
                    report.id,
                )
            });
            if more_introductions || more_chats || reports.len() > LIST_LIMIT {
                eprintln!(
                    "More than 500 unhandled reports; showing the first 500 by priority and age."
                );
            }
            let mut out = std::io::stdout().lock();
            for (report, conversation) in reports.iter().take(LIST_LIMIT) {
                write_report_line(&mut out, report, *conversation)?;
            }
            out.flush()?;
            Ok(())
        }
        Action::Handle(id) => {
            match service.mark_handled(id).await {
                Ok(()) => {}
                Err(TasteError::NotFound) => {
                    if !chats.mark_handled(id).await.map_err(TasteError::from)? {
                        return Err(MatchingReportsError::NotFound);
                    }
                }
                Err(err) => return Err(err.into()),
            }
            service.prune_handled(KEPT_DAYS).await?;
            chats
                .prune_handled(KEPT_DAYS)
                .await
                .map_err(TasteError::from)?;
            Ok(())
        }
    };
    pool.close().await;
    result
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::modules::taste::ReportReason;
    use relay_domain::UserId;
    use time::OffsetDateTime;

    #[test]
    fn parses_arguments_without_echoing_invalid_ids() {
        assert_eq!(parse_args(&[]).unwrap(), Action::List);
        let id = Uuid::from_u128(42);
        let raw = id.to_string();
        assert_eq!(
            parse_args(&["--handled", &raw]).unwrap(),
            Action::Handle(id)
        );
        let err = parse_args(&["--handled", "secret-bad-id"]).unwrap_err();
        assert!(!format!("{err} {err:?}").contains("secret-bad-id"));
        assert!(matches!(
            parse_args(&["--handled"]),
            Err(MatchingReportsError::Usage)
        ));
        assert!(matches!(
            parse_args(&["extra"]),
            Err(MatchingReportsError::Usage)
        ));
    }

    #[test]
    fn formats_unhandled_report_line_on_stdout_only() {
        let id = Uuid::from_u128(1);
        let reporter = UserId(Uuid::from_u128(2));
        let reported = UserId(Uuid::from_u128(3));
        let report = UnhandledReport {
            id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            reason: ReportReason::Harassment,
            reporter,
            reported,
        };
        let mut buf = Vec::new();
        write_report_line(&mut buf, &report, None).unwrap();
        let line = String::from_utf8(buf).unwrap();
        assert_eq!(
            line,
            format!(
                "{id}\t1970-01-01T00:00:00Z\tharassment\t{}\t{}\tintroduction\t\n",
                reporter.0, reported.0
            )
        );
    }
}
