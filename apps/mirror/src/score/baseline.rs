use chrono::{Duration, Utc};
use std::collections::{BTreeMap, HashMap};

use super::indicators::{canonical_indicator_key, indicator_direction, indicator_specs, Direction};
use super::scope::ScoreScope;
use super::types::{ScoreResult, Trend};

/// Minimum number of historical scores to activate personal baseline
const BASELINE_MIN_ENTRIES: usize = 7;

/// Sliding window size in days
const BASELINE_WINDOW_DAYS: i64 = 28;

/// 4-week rolling averages for each indicator
#[derive(Debug, Clone, Default)]
pub struct PersonalBaseline {
    averages: HashMap<String, f64>,
}

impl PersonalBaseline {
    pub fn average(&self, name: &str) -> Option<f64> {
        self.averages.get(name).copied()
    }

    #[cfg(test)]
    pub fn from_averages(entries: &[(&str, f64)]) -> Self {
        Self {
            averages: entries
                .iter()
                .map(|(name, value)| ((*name).to_string(), *value))
                .collect(),
        }
    }
}

/// Extract a named indicator's actual value from a ScoreResult.
/// Returns None if the indicator is not found.
fn extract_indicator(result: &ScoreResult, name: &str) -> Option<f64> {
    result
        .layers
        .iter()
        .flat_map(|l| &l.indicators)
        .find(|i| canonical_indicator_key(&i.name) == name)
        .and_then(|i| i.observed_value())
}

/// Compute personal baseline from historical scores within the last 28 days.
/// Returns None if fewer than BASELINE_MIN_ENTRIES distinct days exist in that window.
fn avg_from_scores(scores: &[&ScoreResult], indicator_name: &str) -> Option<f64> {
    let (sum, count) = scores
        .iter()
        .filter_map(|score| extract_indicator(score, indicator_name))
        .fold((0.0, 0usize), |(sum, count), value| {
            (sum + value, count + 1)
        });

    if count >= BASELINE_MIN_ENTRIES {
        Some(sum / count as f64)
    } else {
        None
    }
}

pub fn compute_personal_baseline(
    history: &[ScoreResult],
    scope: &ScoreScope,
) -> Option<PersonalBaseline> {
    if !scope.is_canonical() || scope.data_quality.is_degraded() {
        return None;
    }
    let now = scope.window_end.min(Utc::now());
    let cutoff = now - Duration::days(BASELINE_WINDOW_DAYS);
    let mut by_day: BTreeMap<chrono::NaiveDate, &ScoreResult> = BTreeMap::new();
    for score in history
        .iter()
        .filter(|score| score.timestamp >= cutoff && score.timestamp <= now)
        .filter(|score| {
            score.scope.as_ref().is_some_and(|historical| {
                historical.compatible_with(scope)
                    && historical.window_end == score.timestamp
                    && !historical.data_quality.is_degraded()
            })
        })
    {
        let day = score.timestamp.date_naive();
        match by_day.get(&day) {
            Some(existing) if existing.timestamp >= score.timestamp => {}
            _ => {
                by_day.insert(day, score);
            }
        }
    }
    let recent: Vec<&ScoreResult> = by_day.into_values().collect();

    if recent.len() < BASELINE_MIN_ENTRIES {
        return None;
    }

    let averages: HashMap<String, f64> = indicator_specs()
        .iter()
        .filter_map(|spec| {
            avg_from_scores(&recent, spec.key).map(|value| (spec.key.to_string(), value))
        })
        .collect();

    if averages.is_empty() {
        None
    } else {
        Some(PersonalBaseline { averages })
    }
}

/// Compare the current value with the rolling personal baseline. Band-targeted
/// metrics do not have a meaningful monotonic direction and return `None`.
pub(super) fn trend_from_personal(
    actual: f64,
    baseline: f64,
    direction: Direction,
) -> Option<Trend> {
    if baseline == 0.0 {
        return None;
    }
    let ratio = actual / baseline;
    match direction {
        Direction::HigherBetter => Some(if ratio >= 1.05 {
            Trend::Up
        } else if ratio <= 0.95 {
            Trend::Down
        } else {
            Trend::Flat
        }),
        Direction::LowerBetter => Some(if ratio <= 0.95 {
            Trend::Up
        } else if ratio >= 1.05 {
            Trend::Down
        } else {
            Trend::Flat
        }),
        Direction::Band => None,
    }
}

#[derive(Debug, Clone, Default)]
pub struct PersonalTrends {
    per_indicator: HashMap<String, Trend>,
    per_layer: [Option<Trend>; 3],
}

impl PersonalTrends {
    pub fn indicator(&self, name: &str) -> Option<Trend> {
        self.per_indicator
            .get(canonical_indicator_key(name))
            .copied()
    }

    pub fn overall(&self) -> Option<Trend> {
        aggregate(self.per_layer.iter().copied().flatten())
    }
}

fn aggregate(trends: impl Iterator<Item = Trend>) -> Option<Trend> {
    let mut has_up = false;
    let mut has_down = false;
    let mut any = false;
    for trend in trends {
        any = true;
        match trend {
            Trend::Up => has_up = true,
            Trend::Down => has_down = true,
            Trend::Flat => {}
        }
    }
    if !any {
        return None;
    }
    Some(match (has_up, has_down) {
        (true, false) => Trend::Up,
        (false, true) => Trend::Down,
        _ => Trend::Flat,
    })
}

/// Derive a read-only personal trend view. Absolute target signals remain
/// untouched and retain the same meaning in daily, weekly, and persisted data.
pub(super) fn compute_personal_trends(
    result: &ScoreResult,
    baseline: &PersonalBaseline,
) -> PersonalTrends {
    let mut per_indicator = HashMap::new();
    let mut per_layer = [None, None, None];

    for (index, layer) in result.layers.iter().enumerate() {
        for indicator in &layer.indicators {
            let key = canonical_indicator_key(&indicator.name);
            let (Some(direction), Some(baseline_value)) =
                (indicator_direction(key), baseline.average(key))
            else {
                continue;
            };
            let Some(actual) = indicator.observed_value() else {
                continue;
            };
            if let Some(trend) = trend_from_personal(actual, baseline_value, direction) {
                per_indicator.insert(key.to_string(), trend);
            }
        }

        per_layer[index] = aggregate(layer.indicators.iter().filter_map(|indicator| {
            per_indicator
                .get(canonical_indicator_key(&indicator.name))
                .copied()
        }));
    }

    PersonalTrends {
        per_indicator,
        per_layer,
    }
}
