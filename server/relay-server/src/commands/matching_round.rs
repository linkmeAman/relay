use crate::{
    config::{DatabaseConfig, MatchingAccess},
    infrastructure::postgres::{self, taste_rounds::PgRoundRepository},
    modules::taste::rounds::{RoundError, RoundRandom, RoundService, RoundSummary},
};
use rand::{TryRng, rngs::SysRng};
use relay_domain::UuidV7Generator;

struct SystemRandom;
impl RoundRandom for SystemRandom {
    fn seed(&self) -> Result<u64, RoundError> {
        let mut bytes = [0; 8];
        SysRng
            .try_fill_bytes(&mut bytes)
            .map_err(|_| RoundError::Random)?;
        Ok(u64::from_le_bytes(bytes))
    }
}

pub async fn run(args: &[&str]) -> anyhow::Result<()> {
    let mut args = args.iter().copied();
    let number = args
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| anyhow::anyhow!("usage: matching-round <number> [--trial]"))?;
    let trial = match args.next() {
        None => false,
        Some("--trial") => true,
        _ => anyhow::bail!("usage: matching-round <number> [--trial]"),
    };
    if args.next().is_some() {
        anyhow::bail!("usage: matching-round <number> [--trial]");
    }
    let access = MatchingAccess::from_env(|key| {
        std::env::var_os(key).map(|value| value.to_string_lossy().into_owned())
    })?;
    if !access.enabled() || access.round_accounts().is_empty() {
        return Err(RoundError::Unavailable.into());
    }
    let config = DatabaseConfig::from_env(|key| std::env::var(key).ok())?;
    let pool = postgres::connect_matching_pool(&config)
        .await
        .map_err(|_| RoundError::Storage)?;
    let service = RoundService::new(
        PgRoundRepository::new(pool.clone(), access, UuidV7Generator),
        SystemRandom,
        UuidV7Generator,
    );
    let result = service.run(number, trial).await;
    pool.close().await;
    let summary = result?;
    println!("{}", summary_text(summary));
    Ok(())
}

fn summary_text(summary: RoundSummary) -> String {
    if summary.completed {
        "Round already completed".into()
    } else {
        format!("People: {}, pairs: {}", summary.people, summary.pairs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_contains_only_counts_or_completion() {
        assert_eq!(
            summary_text(RoundSummary {
                people: 2,
                pairs: 1,
                completed: false
            }),
            "People: 2, pairs: 1"
        );
        assert_eq!(
            summary_text(RoundSummary {
                people: 0,
                pairs: 0,
                completed: true
            }),
            "Round already completed"
        );
    }
}
