use super::llm_usage::LlmTokenUsage;
use crate::error::{InfraError, InfraResult};
use std::sync::Mutex;

pub const DEFAULT_LLM_MAX_ATTEMPTS: u64 = 100;
pub const DEFAULT_LLM_MAX_TOKENS: u64 = 1_000_000;
pub const LLM_MAX_ATTEMPTS_ENV: &str = "REFINE_LLM_MAX_ATTEMPTS";
pub const LLM_MAX_TOKENS_ENV: &str = "REFINE_LLM_MAX_TOKENS";
pub(crate) const PROVIDER_MAX_OUTPUT_TOKENS: u64 = 4_096;
const CHAT_FRAMING_TOKEN_CEILING: u64 = 1_024;

#[derive(Debug)]
pub struct LlmRunBudget {
    max_attempts: u64,
    max_tokens: u64,
    state: Mutex<LlmRunBudgetState>,
}

#[derive(Debug, Default)]
struct LlmRunBudgetState {
    attempts_started: u64,
    charged_tokens: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LlmBudgetReservation {
    token_ceiling: u64,
}

impl Default for LlmRunBudget {
    fn default() -> Self {
        Self::with_limits(DEFAULT_LLM_MAX_ATTEMPTS, DEFAULT_LLM_MAX_TOKENS)
    }
}

impl LlmRunBudget {
    /// Per-process ceiling read from `REFINE_LLM_MAX_ATTEMPTS` / `REFINE_LLM_MAX_TOKENS`.
    /// Batch jobs size it to their workload; unset or invalid values keep the defaults.
    pub fn from_env() -> Self {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let limit = |name: &str, default: u64| match lookup(name) {
            None => default,
            Some(raw) => match raw.trim().parse::<u64>() {
                Ok(value) if value > 0 => value,
                _ => {
                    tracing::warn!(variable = name, value = %raw, default, "ignoring invalid LLM run budget");
                    default
                }
            },
        };
        Self::with_limits(
            limit(LLM_MAX_ATTEMPTS_ENV, DEFAULT_LLM_MAX_ATTEMPTS),
            limit(LLM_MAX_TOKENS_ENV, DEFAULT_LLM_MAX_TOKENS),
        )
    }

    fn with_limits(max_attempts: u64, max_tokens: u64) -> Self {
        Self {
            max_attempts,
            max_tokens,
            state: Mutex::new(LlmRunBudgetState::default()),
        }
    }

    pub fn max_attempts(&self) -> u64 {
        self.max_attempts
    }

    pub(crate) fn reserve(
        &self,
        prompt: &str,
        system: &str,
        max_output_tokens: u64,
    ) -> InfraResult<LlmBudgetReservation> {
        let token_ceiling = request_token_ceiling(prompt, system, max_output_tokens);
        let mut state = self.state.lock().map_err(|_| {
            InfraError::LlmRequest("LLM run budget state lock poisoned".to_string())
        })?;
        if state.attempts_started >= self.max_attempts {
            return Err(InfraError::LlmBudgetExceeded {
                resource: "provider_attempts",
                limit: self.max_attempts,
                used: state.attempts_started,
                requested: 1,
            });
        }
        if state.charged_tokens.saturating_add(token_ceiling) > self.max_tokens {
            return Err(InfraError::LlmBudgetExceeded {
                resource: "provider_tokens",
                limit: self.max_tokens,
                used: state.charged_tokens,
                requested: token_ceiling,
            });
        }
        state.attempts_started = state.attempts_started.saturating_add(1);
        state.charged_tokens = state.charged_tokens.saturating_add(token_ceiling);
        Ok(LlmBudgetReservation { token_ceiling })
    }

    pub(crate) fn settle(
        &self,
        reservation: LlmBudgetReservation,
        usage: Option<&LlmTokenUsage>,
    ) -> InfraResult<()> {
        let Some(exact_tokens) = usage.and_then(|usage| usage.total_tokens) else {
            return Ok(());
        };
        let mut state = self.state.lock().map_err(|_| {
            InfraError::LlmRequest("LLM run budget state lock poisoned".to_string())
        })?;
        state.charged_tokens = state
            .charged_tokens
            .saturating_sub(reservation.token_ceiling)
            .saturating_add(exact_tokens);
        Ok(())
    }
}

fn request_token_ceiling(prompt: &str, system: &str, max_output_tokens: u64) -> u64 {
    (prompt.len() as u64)
        .saturating_add(system.len() as u64)
        .saturating_add(max_output_tokens)
        .saturating_add(CHAT_FRAMING_TOKEN_CEILING)
}

#[cfg(test)]
mod tests {
    #[test]
    fn env_overrides_limits_and_rejects_invalid_values() {
        let budget = LlmRunBudget::from_lookup(|name| match name {
            LLM_MAX_ATTEMPTS_ENV => Some(" 600 ".to_string()),
            LLM_MAX_TOKENS_ENV => Some("0".to_string()),
            _ => None,
        });
        assert_eq!(budget.max_attempts, 600);
        assert_eq!(budget.max_tokens, DEFAULT_LLM_MAX_TOKENS);

        let defaults = LlmRunBudget::from_lookup(|_| Some("many".to_string()));
        assert_eq!(defaults.max_attempts, DEFAULT_LLM_MAX_ATTEMPTS);
        assert_eq!(defaults.max_tokens, DEFAULT_LLM_MAX_TOKENS);
    }

    use super::*;

    fn usage(total_tokens: u64) -> LlmTokenUsage {
        LlmTokenUsage {
            total_tokens: Some(total_tokens),
            ..LlmTokenUsage::default()
        }
    }

    #[test]
    fn attempt_limit_rejects_before_the_next_provider_call() {
        let budget = LlmRunBudget::with_limits(2, u64::MAX);
        budget
            .reserve("a", "b", PROVIDER_MAX_OUTPUT_TOKENS)
            .unwrap();
        budget
            .reserve("a", "b", PROVIDER_MAX_OUTPUT_TOKENS)
            .unwrap();

        let error = budget
            .reserve("a", "b", PROVIDER_MAX_OUTPUT_TOKENS)
            .unwrap_err();
        assert!(matches!(
            error,
            InfraError::LlmBudgetExceeded {
                resource: "provider_attempts",
                limit: 2,
                used: 2,
                requested: 1,
            }
        ));
    }

    #[test]
    fn in_flight_reservations_cannot_overbook_token_budget() {
        let one_request = request_token_ceiling("prompt", "system", PROVIDER_MAX_OUTPUT_TOKENS);
        let budget = LlmRunBudget::with_limits(10, one_request * 2 - 1);
        budget
            .reserve("prompt", "system", PROVIDER_MAX_OUTPUT_TOKENS)
            .unwrap();

        let error = budget
            .reserve("prompt", "system", PROVIDER_MAX_OUTPUT_TOKENS)
            .unwrap_err();
        assert!(matches!(
            error,
            InfraError::LlmBudgetExceeded {
                resource: "provider_tokens",
                ..
            }
        ));
    }

    #[test]
    fn exact_usage_replaces_the_conservative_reservation() {
        let one_request = request_token_ceiling("prompt", "system", PROVIDER_MAX_OUTPUT_TOKENS);
        let budget = LlmRunBudget::with_limits(10, one_request + 20);
        let reservation = budget
            .reserve("prompt", "system", PROVIDER_MAX_OUTPUT_TOKENS)
            .unwrap();
        budget.settle(reservation, Some(&usage(10))).unwrap();

        budget
            .reserve("x", "y", PROVIDER_MAX_OUTPUT_TOKENS)
            .unwrap();
    }

    #[test]
    fn failed_or_unreported_attempt_retains_its_full_reservation() {
        let one_request = request_token_ceiling("prompt", "system", PROVIDER_MAX_OUTPUT_TOKENS);
        let budget = LlmRunBudget::with_limits(10, one_request * 2 - 1);
        let reservation = budget
            .reserve("prompt", "system", PROVIDER_MAX_OUTPUT_TOKENS)
            .unwrap();
        budget.settle(reservation, None).unwrap();

        assert!(matches!(
            budget.reserve("prompt", "system", PROVIDER_MAX_OUTPUT_TOKENS),
            Err(InfraError::LlmBudgetExceeded {
                resource: "provider_tokens",
                ..
            })
        ));
    }

    #[test]
    fn request_ceiling_uses_utf8_bytes_and_fixed_provider_caps() {
        assert_eq!(
            request_token_ceiling("你", "好", PROVIDER_MAX_OUTPUT_TOKENS),
            6 + PROVIDER_MAX_OUTPUT_TOKENS + CHAT_FRAMING_TOKEN_CEILING
        );
    }
}
