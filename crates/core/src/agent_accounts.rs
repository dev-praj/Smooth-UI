//! Provider account metadata and honest quota states. Credentials never belong here.
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Provider {
    Codex,
    Copilot,
    Antigravity,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub provider: Provider,
    /// A local stable key, never a provider token.
    pub id: String,
    pub email: Option<String>,
    pub display_name: String,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Available,
    Unavailable(String),
    Error(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    pub remaining_percent: Option<f32>,
    pub credits: Option<String>,
    pub reset_at: Option<i64>,
    pub last_checked: Option<i64>,
    pub limits: Vec<Limit>,
    pub status: Status,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub name: String,
    pub remaining_percent: Option<f32>,
    pub reset_at: Option<i64>,
}

impl Usage {
    pub fn unavailable(reason: impl Into<String>, checked: Option<i64>) -> Self {
        Self { remaining_percent: None, credits: None, reset_at: None, last_checked: checked, limits: vec![], status: Status::Unavailable(reason.into()) }
    }
}

/// Convert the installed Codex app-server's rate-limit snapshot into data we can display as-is.
pub fn codex_usage(value: &serde_json::Value, checked: i64) -> Usage {
    let mut limits = Vec::new();
    if let Some(by_id) = value.get("rateLimitsByLimitId").and_then(serde_json::Value::as_object) {
        for (id, snapshot) in by_id {
            append_codex_bucket(&mut limits, id, snapshot);
        }
    }
    if limits.is_empty() {
        if let Some(snapshot) = value.get("rateLimits") {
            append_codex_bucket(&mut limits, "Codex", snapshot);
        }
    }
    let remaining_percent = limits.iter().filter_map(|limit| limit.remaining_percent).min_by(f32::total_cmp);
    let reset_at = limits.iter().filter_map(|limit| limit.reset_at).min();
    if remaining_percent.is_none() {
        return Usage::unavailable("Codex did not return a quota window", Some(checked));
    }
    Usage {
        remaining_percent,
        credits: value.get("credits").and_then(serde_json::Value::as_object).and_then(|v| v.get("balance")).and_then(serde_json::Value::as_str).map(str::to_owned),
        reset_at,
        last_checked: Some(checked),
        limits,
        status: Status::Available,
    }
}

/// Convert the pinned Copilot SDK quota response into its reported categories.
pub fn copilot_usage(value: &serde_json::Value, checked: i64, is_free: bool) -> Usage {
    // VS Code uses the chat snapshot for the Copilot Free credits allowance.
    // Token-based billing does not invalidate this Free-plan percentage.
    if is_free {
        let snapshots = &value["quotaSnapshots"];
        let read = |name: &str| {
            let snapshot = snapshots.get(name)?;
            if snapshot.get("hasQuota").and_then(serde_json::Value::as_bool) != Some(true) || snapshot.get("isUnlimitedEntitlement").and_then(serde_json::Value::as_bool) == Some(true) {
                return None;
            }
            let percent = snapshot.get("remainingPercentage").and_then(serde_json::Value::as_f64).filter(|p| p.is_finite() && (0.0..=100.0).contains(p))?;
            let reset_at = snapshot.get("resetDate").and_then(serde_json::Value::as_str).and_then(parse_timestamp);
            Some(Limit { name: name.to_owned(), remaining_percent: Some(percent as f32), reset_at })
        };
        let Some(credits) = read("chat") else {
            return Usage::unavailable("GitHub Copilot Free did not return a readable credits allowance", Some(checked));
        };
        let remaining_percent = credits.remaining_percent;
        let reset_at = credits.reset_at;
        let mut limits = vec![credits];
        if let Some(completions) = read("completions") {
            limits.push(completions);
        }
        return Usage { remaining_percent, credits: None, reset_at, last_checked: Some(checked), limits, status: Status::Available };
    }
    let mut limits = Vec::new();
    if let Some(meters) = value.get("meters").and_then(serde_json::Value::as_array) {
        for meter in meters {
            if meter.get("unlimited").and_then(serde_json::Value::as_bool) == Some(true) {
                continue;
            }
            let Some(name) = meter.get("id").and_then(serde_json::Value::as_str) else { continue };
            let Some(percent) = meter.get("percentRemaining").and_then(serde_json::Value::as_f64).filter(|p| p.is_finite() && (0.0..=100.0).contains(p)) else { continue };
            let reset_at = meter.get("resetsAt").and_then(serde_json::Value::as_str).and_then(parse_timestamp);
            limits.push(Limit { name: name.replace('_', " "), remaining_percent: Some(percent as f32), reset_at });
        }
    }
    if !limits.is_empty() {
        let remaining_percent = limits.iter().filter_map(|limit| limit.remaining_percent).min_by(f32::total_cmp);
        let reset_at = limits.iter().filter_map(|limit| limit.reset_at).min();
        return Usage { remaining_percent, credits: None, reset_at, last_checked: Some(checked), limits, status: Status::Available };
    }
    let snapshots = value.get("quotaSnapshots").and_then(serde_json::Value::as_object);
    if let Some(snapshots) = snapshots {
        for (name, snapshot) in snapshots {
            // Token billing snapshots describe legacy request quotas, not the AI credit balance.
            if snapshot.get("hasQuota").and_then(serde_json::Value::as_bool) == Some(false)
                || snapshot.get("tokenBasedBilling").and_then(serde_json::Value::as_bool) == Some(true)
                || snapshot.get("isUnlimitedEntitlement").and_then(serde_json::Value::as_bool) == Some(true)
            {
                continue;
            }
            let Some(percent) = snapshot.get("remainingPercentage").and_then(serde_json::Value::as_f64).filter(|percent| percent.is_finite()) else { continue };
            let reset_at = snapshot.get("resetDate").and_then(serde_json::Value::as_str).and_then(parse_timestamp);
            limits.push(Limit { name: name.replace('_', " "), remaining_percent: Some(percent.clamp(0.0, 100.0) as f32), reset_at });
        }
    }
    if limits.is_empty() {
        return Usage::unavailable("GitHub Copilot did not return an AI credit balance or a usable quota for this account", Some(checked));
    }
    let remaining_percent = limits.iter().filter_map(|limit| limit.remaining_percent).min_by(f32::total_cmp);
    let reset_at = limits.iter().filter_map(|limit| limit.reset_at).min();
    let credits = snapshots.and_then(|snapshots| {
        snapshots.values().find_map(|snapshot| {
            let remaining = snapshot.get("entitlementRequests").and_then(serde_json::Value::as_i64)?;
            let used = snapshot.get("usedRequests").and_then(serde_json::Value::as_i64)?;
            (remaining >= 0).then(|| format!("{} / {} requests", remaining.saturating_sub(used).max(0), remaining))
        })
    });
    Usage { remaining_percent, credits, reset_at, last_checked: Some(checked), limits, status: Status::Available }
}

/// Convert the official Antigravity CLI quota JSON into the provider's reported buckets.
pub fn antigravity_usage(value: &serde_json::Value, checked: i64) -> Usage {
    let value = value.get("result").unwrap_or(value);
    let Some(quota) = value.get("quota").and_then(serde_json::Value::as_object) else {
        return Usage::unavailable("Antigravity did not return a quota summary for this account", Some(checked));
    };
    let limits: Vec<_> = quota
        .iter()
        .filter_map(|(name, bucket)| {
            if bucket.get("disabled").and_then(serde_json::Value::as_bool) == Some(true) {
                return None;
            }
            let remaining_percent =
                bucket.get("remaining_fraction").and_then(serde_json::Value::as_f64).filter(|fraction| fraction.is_finite()).map(|fraction| (fraction.clamp(0.0, 1.0) * 100.0) as f32);
            let reset_at = bucket.get("reset_time").and_then(serde_json::Value::as_str).and_then(parse_timestamp).filter(|time| *time > 0);
            (remaining_percent.is_some() || reset_at.is_some()).then(|| Limit { name: name.replace('-', " "), remaining_percent, reset_at })
        })
        .collect();
    if limits.is_empty() {
        return Usage::unavailable("Antigravity returned no readable quota windows", Some(checked));
    }
    let remaining_percent = limits.iter().filter_map(|limit| limit.remaining_percent).min_by(f32::total_cmp);
    let reset_at = limits.iter().filter_map(|limit| limit.reset_at).min();
    Usage { remaining_percent, credits: None, reset_at, last_checked: Some(checked), limits, status: Status::Available }
}

/// Parse an ISO 8601 timestamp with `Z` or an explicit UTC offset.
fn parse_timestamp(value: &str) -> Option<i64> {
    let bytes = value.as_bytes();
    if bytes.len() < 20 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') || bytes.get(10) != Some(&b'T') || bytes.get(13) != Some(&b':') || bytes.get(16) != Some(&b':') {
        return None;
    }
    let number = |start: usize, end: usize| std::str::from_utf8(bytes.get(start..end)?).ok()?.parse::<i64>().ok();
    let year = number(0, 4)?;
    let month = number(5, 7)?;
    let day = number(8, 10)?;
    let hour = number(11, 13)?;
    let minute = number(14, 16)?;
    let second = number(17, 19)?;
    if !(1..=12).contains(&month) || !(0..=23).contains(&hour) || !(0..=59).contains(&minute) || !(0..=60).contains(&second) {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month as usize - 1];
    if !(1..=days_in_month).contains(&day) {
        return None;
    }
    let adjusted_year = year - i64::from(month <= 2);
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146097 + day_of_era - 719468;
    let mut offset_seconds = 0;
    let mut tail = 19;
    if bytes.get(tail) == Some(&b'.') {
        tail += 1;
        while bytes.get(tail).is_some_and(u8::is_ascii_digit) {
            tail += 1;
        }
    }
    match bytes.get(tail) {
        Some(b'Z') if tail + 1 == bytes.len() => {}
        Some(sign @ (b'+' | b'-')) if tail + 6 == bytes.len() && bytes.get(tail + 3) == Some(&b':') => {
            let hours = number(tail + 1, tail + 3)?;
            let minutes = number(tail + 4, tail + 6)?;
            if hours > 23 || minutes > 59 {
                return None;
            }
            offset_seconds = (hours * 3600 + minutes * 60) * if *sign == b'+' { 1 } else { -1 };
        }
        _ => return None,
    }
    Some(days * 86400 + hour * 3600 + minute * 60 + second - offset_seconds)
}

fn append_codex_bucket(limits: &mut Vec<Limit>, name: &str, snapshot: &serde_json::Value) {
    for field in ["primary", "secondary"] {
        let Some(window) = snapshot.get(field).filter(|value| !value.is_null()) else { continue };
        let Some(used) = window.get("usedPercent").and_then(serde_json::Value::as_f64) else { continue };
        if !used.is_finite() {
            continue;
        }
        let minutes = window.get("windowDurationMins").and_then(serde_json::Value::as_i64);
        let window_name = match (field, minutes) {
            ("primary", Some(300)) => "5-hour",
            ("primary", Some(10080)) => "weekly",
            ("secondary", Some(300)) => "5-hour secondary",
            ("secondary", Some(10080)) => "weekly secondary",
            ("primary", _) => "primary",
            _ => "secondary",
        };
        let reset_at = window.get("resetsAt").and_then(serde_json::Value::as_i64).filter(|time| *time > 0);
        limits.push(Limit { name: format!("{name} {window_name}"), remaining_percent: Some((100.0 - used as f32).clamp(0.0, 100.0)), reset_at });
    }
}

/// Sorts ready quotas ahead of unavailable readings: full, partial, exhausted, then unknown.
pub fn sort(accounts: &mut [(Account, Usage)]) {
    accounts.sort_by(|a, b| compare(&a.1, &b.1));
}

fn compare(a: &Usage, b: &Usage) -> Ordering {
    let rank = |u: &Usage| match u.remaining_percent {
        Some(p) if p >= 100.0 => 0,
        Some(p) if p > 0.0 => 1,
        Some(_) => 2,
        None => 3,
    };
    rank(a).cmp(&rank(b)).then_with(|| match (a.remaining_percent, b.remaining_percent) {
        (Some(x), Some(y)) if x >= 100.0 && y >= 100.0 => Ordering::Equal,
        (Some(x), Some(y)) if x > 0.0 && y > 0.0 => y.total_cmp(&x),
        (Some(_), Some(_)) => a.reset_at.unwrap_or(i64::MAX).cmp(&b.reset_at.unwrap_or(i64::MAX)),
        _ => Ordering::Equal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, remaining: Option<f32>, reset: i64) -> (Account, Usage) {
        (
            Account { provider: Provider::Codex, id: name.into(), email: None, display_name: name.into(), avatar_url: None },
            Usage {
                remaining_percent: remaining,
                credits: None,
                reset_at: Some(reset),
                last_checked: Some(1),
                limits: vec![],
                status: if remaining.is_some() { Status::Available } else { Status::Unavailable("not available".into()) },
            },
        )
    }

    #[test]
    fn full_partial_exhausted_and_unknown_sort_in_that_order() {
        let mut rows = vec![
            entry("unknown", None, 0),
            entry("empty-late", Some(0.0), 20),
            entry("partial-low", Some(35.0), 1),
            entry("full", Some(100.0), 30),
            entry("empty-soon", Some(0.0), 10),
            entry("partial-high", Some(80.0), 2),
        ];
        sort(&mut rows);
        assert_eq!(rows.iter().map(|r| r.0.id.as_str()).collect::<Vec<_>>(), ["full", "partial-high", "partial-low", "empty-soon", "empty-late", "unknown"]);
    }

    #[test]
    fn unavailable_usage_has_no_numbers() {
        let usage = Usage::unavailable("Codex has no reading yet", Some(7));
        assert_eq!(usage.remaining_percent, None);
        assert_eq!(usage.reset_at, None);
        assert!(usage.limits.is_empty());
        assert_eq!(usage.last_checked, Some(7));
    }

    #[test]
    fn codex_rate_limits_keep_each_real_window_and_use_the_lowest_remaining_value() {
        let value = serde_json::json!({
            "rateLimitsByLimitId": {
                "codex": {"primary": {"usedPercent": 25, "windowDurationMins": 300, "resetsAt": 200}, "secondary": {"usedPercent": 60, "windowDurationMins": 10080, "resetsAt": 300}},
                "codex_other": {"primary": {"usedPercent": 0, "windowDurationMins": 60, "resetsAt": 400}}
            }
        });
        let usage = codex_usage(&value, 100);
        assert_eq!(usage.remaining_percent, Some(40.0));
        assert_eq!(usage.reset_at, Some(200));
        assert_eq!(usage.limits.len(), 3);
        assert_eq!(usage.limits[0].name, "codex 5-hour");
        assert_eq!(usage.limits[1].remaining_percent, Some(40.0));
        assert_eq!(usage.last_checked, Some(100));
        assert_eq!(usage.status, Status::Available);
    }

    #[test]
    fn antigravity_usage_keeps_each_reported_model_bucket() {
        let value = serde_json::json!({"quota": {
            "gemini-weekly": {"remaining_fraction": 0.75, "reset_time": "2026-06-08T12:00:00Z"},
            "3p-5h": {"remaining_fraction": 0.25, "reset_time": "2026-06-01T13:00:00Z"}
        }});
        let usage = antigravity_usage(&value, 123);
        assert_eq!(usage.status, Status::Available);
        assert_eq!(usage.remaining_percent, Some(25.0));
        assert_eq!(usage.limits.len(), 2);
        assert_eq!(usage.last_checked, Some(123));
    }

    #[test]
    fn antigravity_usage_does_not_invent_quota_for_missing_or_unreadable_json() {
        assert!(matches!(antigravity_usage(&serde_json::json!({"quota": {}}), 123).status, Status::Unavailable(_)));
        assert!(matches!(antigravity_usage(&serde_json::json!({"email": "person@example.com"}), 123).status, Status::Unavailable(_)));
    }

    #[test]
    fn codex_rate_limits_without_usage_are_unavailable_not_estimated() {
        let usage = codex_usage(&serde_json::json!({"rateLimits": {"primary": null}}), 100);
        assert_eq!(usage.remaining_percent, None);
        assert!(usage.limits.is_empty());
        assert!(matches!(usage.status, Status::Unavailable(_)));
    }

    #[test]
    fn copilot_quota_keeps_each_reported_window_and_reset() {
        let value = serde_json::json!({ "quotaSnapshots": {
            "premium_interactions": { "remainingPercentage": 73.5, "entitlementRequests": 300, "usedRequests": 80, "resetDate": "2025-03-01T00:00:00Z" },
            "chat": { "remainingPercentage": 40.0, "entitlementRequests": 100, "usedRequests": 60, "resetDate": "2025-02-28T00:00:00+00:00" }
        }});
        let usage = copilot_usage(&value, 10, false);
        assert_eq!(usage.remaining_percent, Some(40.0));
        assert_eq!(usage.credits.as_deref(), Some("220 / 300 requests"));
        assert_eq!(usage.reset_at, Some(1740700800));
        assert_eq!(usage.limits.len(), 2);
        assert_eq!(usage.last_checked, Some(10));
    }

    #[test]
    fn copilot_quota_without_provider_snapshots_is_unavailable() {
        let usage = copilot_usage(&serde_json::json!({ "quotaSnapshots": {} }), 10, false);
        assert_eq!(usage.remaining_percent, None);
        assert!(usage.limits.is_empty());
        assert!(matches!(usage.status, Status::Unavailable(_)));
    }

    #[test]
    fn copilot_token_billing_request_snapshots_do_not_claim_credits_are_exhausted() {
        let value = serde_json::json!({"meters": null, "quotaSnapshots": {
            "chat": {"hasQuota": false, "tokenBasedBilling": true, "remainingPercentage": 0},
            "premium_interactions": {"hasQuota": false, "tokenBasedBilling": true, "remainingPercentage": 0},
            "completions": {"hasQuota": true, "tokenBasedBilling": true, "remainingPercentage": 99.8}
        }});
        let usage = copilot_usage(&value, 10, false);
        assert!(matches!(usage.status, Status::Unavailable(_)));
        assert_eq!(usage.remaining_percent, None);
        assert!(usage.limits.is_empty());
    }

    #[test]
    fn copilot_free_uses_chat_for_credits_even_with_token_billing() {
        let value = serde_json::json!({"quotaSnapshots": {
            "chat": {"hasQuota": true, "tokenBasedBilling": true, "remainingPercentage": 72, "resetDate": "2027-01-01T00:00:00Z"},
            "completions": {"hasQuota": true, "tokenBasedBilling": true, "remainingPercentage": 100},
            "premium_interactions": {"hasQuota": false, "remainingPercentage": 0}
        }});
        let usage = copilot_usage(&value, 10, true);
        assert_eq!(usage.status, Status::Available);
        assert_eq!(usage.remaining_percent, Some(72.0));
        assert_eq!(usage.reset_at, Some(1798761600));
        assert_eq!(usage.limits.len(), 2);
        assert_eq!(usage.limits[0].name, "chat");
        assert!(matches!(copilot_usage(&value, 10, false).status, Status::Unavailable(_)));
    }

    #[test]
    fn copilot_free_without_a_credits_quota_is_unavailable() {
        let value = serde_json::json!({"quotaSnapshots": {
            "chat": {"hasQuota": false, "remainingPercentage": 0},
            "completions": {"hasQuota": true, "remainingPercentage": 100}
        }});
        assert!(matches!(copilot_usage(&value, 10, true).status, Status::Unavailable(_)));
    }

    #[test]
    fn copilot_uses_reported_meters_when_available() {
        let value = serde_json::json!({"meters": [{"id": "plan", "percentRemaining": 72, "resetsAt": "2027-01-01T00:00:00Z", "unlimited": false}],
            "quotaSnapshots": {"chat": {"remainingPercentage": 0}}});
        let usage = copilot_usage(&value, 10, false);
        assert_eq!(usage.remaining_percent, Some(72.0));
        assert_eq!(usage.limits[0].name, "plan");
        assert_eq!(usage.reset_at, Some(1798761600));
    }

    #[test]
    fn timestamp_parser_respects_offsets_and_rejects_invalid_dates() {
        assert_eq!(parse_timestamp("2025-02-28T01:00:00+01:00"), Some(1740700800));
        assert_eq!(parse_timestamp("2025-02-30T00:00:00Z"), None);
    }
}
