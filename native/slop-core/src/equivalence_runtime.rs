//! Native numerical-probe control flow. Object operations are delegated to a guest.
//! This module does not start an interpreter or mutate a source file.
use crate::{ablation, engine::Ablation};
use serde::Serialize;
use std::time::{Duration, Instant};

const CONTROL_REPEATS: usize = 3;
const CONTROL_MARGIN: f64 = 10.0;
const PLANS: [(&str, f64, bool); 8] = [
    ("x1e3", 1e3, false),
    ("x1e-3", 1e-3, false),
    ("x1e6", 1e6, false),
    ("neg", -1.0, false),
    ("zero", 0.0, false),
    ("params_x50", 50.0, true),
    ("params_x1e3", 1e3, true),
    ("params_zero", 0.0, true),
];

/// The host guest owns cloned Python objects and baseline memoization. It must
/// return None for an uncopyable call, matching exceptions, or an amplification
/// which does not change any argument. It must reset memos per function, and use
/// decorated and undecorated baselines as separate memo namespaces.
pub trait Guest {
    fn call_count(&self) -> usize;
    fn dropped(&self) -> &[String];
    fn compile(
        &mut self,
        source: &str,
        mutated: &str,
        qualname: &str,
        decorated: bool,
    ) -> Result<(), String>;
    /// A relative difference; controls compare baseline to itself, without memo.
    fn compare(
        &mut self,
        call: usize,
        plan: Option<(&str, f64, bool)>,
        control: bool,
        memo: bool,
    ) -> Result<Option<f64>, String>;
}

#[derive(Debug, Clone, Serialize)]
pub struct ResultRow {
    pub qualname: String,
    pub rule: String,
    pub description: String,
    pub lineno: usize,
    pub verdict: &'static str,
    pub calls_seen: usize,
    pub usable_calls: usize,
    pub dropped_calls: usize,
    #[serde(serialize_with = "measurement")]
    pub max_diff_recorded: Option<f64>,
    #[serde(serialize_with = "measurement")]
    pub max_diff_amplified: Option<f64>,
    pub amplifier: Option<String>,
    #[serde(serialize_with = "measurement")]
    pub max_diff_control: Option<f64>,
    pub detail: String,
}
fn measurement<S: serde::Serializer>(value: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match value {
        Some(x) if !x.is_finite() => s.serialize_str(&crate::gate_report::sci(*x)),
        _ => value.serialize(s),
    }
}
struct Budget {
    deadline: Option<Instant>,
    cut: bool,
    seconds: Option<f64>,
}
impl Budget {
    fn new(seconds: Option<f64>) -> Result<Self, String> {
        let deadline = match seconds {
            Some(x) if !x.is_finite() => return Err("budget must be finite".into()),
            Some(x) if x > 0.0 => Some(
                Instant::now()
                    .checked_add(Duration::try_from_secs_f64(x).map_err(|e| e.to_string())?)
                    .ok_or("budget exceeds clock range")?,
            ),
            _ => None,
        };
        Ok(Self {
            deadline,
            cut: false,
            seconds,
        })
    }
    fn expired(&mut self) -> bool {
        self.cut |= self.deadline.is_some_and(|end| Instant::now() >= end);
        self.cut
    }
}
fn row(a: &Ablation, guest: &impl Guest) -> ResultRow {
    ResultRow {
        qualname: a.qualname.clone(),
        rule: a.rule.clone(),
        description: a.description.clone(),
        lineno: a.line,
        verdict: "NOT_EXERCISED",
        calls_seen: guest.call_count(),
        usable_calls: 0,
        dropped_calls: guest.dropped().len(),
        max_diff_recorded: None,
        max_diff_amplified: None,
        amplifier: None,
        max_diff_control: None,
        detail: String::new(),
    }
}
fn over_budget(row: &mut ResultRow, budget: &Budget) {
    row.verdict = "OVER_BUDGET";
    row.detail = format!("this function used its whole {}s sweep budget before reaching this construct, which was never ablated; re-run without a budget", budget.seconds.unwrap_or(0.0));
    row.max_diff_recorded = None;
    row.max_diff_amplified = None;
    row.amplifier = None;
}
/// The worst difference over the recorded calls, and how many could be compared. It
/// stops at the first one past `noise`, which settles the construct as live.
fn recorded(
    guest: &mut impl Guest,
    budget: &mut Budget,
    noise: f64,
) -> Result<(f64, usize), String> {
    let (mut worst, mut usable) = (0.0_f64, 0);
    for call in 0..guest.call_count() {
        if budget.expired() {
            break;
        }
        if let Some(diff) = guest.compare(call, None, false, true)? {
            worst = worst.max(diff);
            usable += 1;
            if worst > noise {
                break;
            }
        }
    }
    Ok((worst, usable))
}
fn amplified(
    guest: &mut impl Guest,
    mut budget: Option<&mut Budget>,
    control: bool,
    memo: bool,
) -> Result<(f64, Option<String>), String> {
    let (mut worst, mut which) = (0.0_f64, None);
    for plan in PLANS {
        if budget.as_deref_mut().is_some_and(Budget::expired) {
            break;
        }
        for call in 0..guest.call_count() {
            if budget.as_deref_mut().is_some_and(Budget::expired) {
                break;
            }
            if let Some(diff) = guest.compare(call, Some(plan), control, memo)? {
                if diff > worst {
                    worst = diff;
                    which = Some(plan.0.to_owned());
                }
            }
        }
    }
    Ok((worst, which))
}
fn adjudicate(guest: &mut impl Guest, row: &mut ResultRow, noise: f64) -> Result<(), String> {
    let mut effect = f64::INFINITY;
    let mut control = 0.0_f64;
    for _ in 0..CONTROL_REPEATS {
        effect = effect.min(amplified(guest, None, false, false)?.0);
    }
    for _ in 0..CONTROL_REPEATS {
        control = control.max(amplified(guest, None, true, false)?.0);
    }
    row.max_diff_amplified = Some(effect);
    row.max_diff_control = Some(control);
    if effect <= noise.max(control * CONTROL_MARGIN) {
        row.verdict = "NONDETERMINISTIC";
        row.detail = "the unmodified function disagrees with itself by as much as the ablation does, so the difference is not attributable to it".into();
    } else {
        row.verdict = "REACHABLE_BUT_UNTESTED";
    }
    Ok(())
}
fn one(
    source: &str,
    a: &Ablation,
    guest: &mut impl Guest,
    budget: &mut Budget,
    noise: f64,
) -> Result<ResultRow, String> {
    let mut out = row(a, guest);
    if out.calls_seen == 0 {
        if out.dropped_calls > 0 {
            out.verdict = "ARGUMENTS_UNCOPYABLE";
            let mut names = guest.dropped().to_vec();
            names.sort();
            names.dedup();
            out.detail = format!("{} recorded call(s) dropped: their arguments ({}) cannot be isolated from the run that produced them, so a replay would share mutable state with the baseline; nothing was measured", out.dropped_calls, names.iter().take(5).cloned().collect::<Vec<_>>().join(", "));
        }
        return Ok(out);
    }
    if budget.expired() {
        over_budget(&mut out, budget);
        return Ok(out);
    }
    let variant = match ablation::apply(source, a) {
        Ok(variant) => variant,
        Err(error) => {
            out.verdict = "UNCOMPILABLE";
            out.detail = error;
            return Ok(out);
        }
    };
    if let Err(error) = guest.compile(source, &variant, &a.qualname, a.rule == "drop_decorator") {
        out.verdict = "UNCOMPILABLE";
        out.detail = error;
        return Ok(out);
    }
    let (difference, usable) = recorded(guest, budget, noise)?;
    out.max_diff_recorded = Some(difference);
    out.usable_calls = usable;
    if budget.cut {
        over_budget(&mut out, budget);
        return Ok(out);
    }
    if usable == 0 {
        out.verdict = "BASELINE_UNUSABLE";
        out.detail = "the recorded arguments never drove the unmodified function".into();
        return Ok(out);
    }
    if difference > noise {
        out.verdict = "LIVE";
        out.detail = format!("stopped after {usable} of {} recorded calls once the difference passed the {noise} noise floor; the construct is live either way, so max_diff_recorded is a lower bound", out.calls_seen);
        return Ok(out);
    }
    let (difference, label) = amplified(guest, Some(&mut *budget), false, true)?;
    out.max_diff_amplified = Some(difference);
    out.amplifier = label;
    if budget.cut {
        over_budget(&mut out, budget);
    } else if difference > noise {
        adjudicate(guest, &mut out, noise)?;
    } else if out.max_diff_recorded.unwrap_or(0.0).max(difference) > 0.0 {
        out.verdict = "WITHIN_NUMERIC_NOISE";
    } else {
        out.verdict = "NO_DIFFERENCE_OBSERVED";
    }
    Ok(out)
}
fn pool_jitter(rows: &mut [ResultRow]) {
    let floor = rows
        .iter()
        .filter_map(|r| r.max_diff_control)
        .fold(0.0_f64, f64::max);
    if floor <= 0.0 {
        return;
    }
    for row in rows {
        if row.verdict == "REACHABLE_BUT_UNTESTED"
            && row.max_diff_amplified.unwrap_or(0.0) <= floor * CONTROL_MARGIN
        {
            row.verdict = "NONDETERMINISTIC";
            row.detail = format!("another ablation of this function measured the unmodified code disagreeing with itself by {floor:.3e}, which this difference does not clear");
        }
    }
}
/// Sweep one function, pooling the control jitter across all its constructs.
pub fn probe(
    source: &str,
    ablations: &[Ablation],
    guest: &mut impl Guest,
    noise: f64,
    budget_seconds: Option<f64>,
) -> Result<Vec<ResultRow>, String> {
    if !noise.is_finite() || noise < 0.0 {
        return Err("noise must be finite and nonnegative".into());
    }
    let mut budget = Budget::new(budget_seconds)?;
    let mut rows = Vec::with_capacity(ablations.len());
    for ablation in ablations {
        rows.push(one(source, ablation, guest, &mut budget, noise)?);
    }
    pool_jitter(&mut rows);
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    struct Fake {
        recorded: Option<f64>,
        effect: f64,
        control: f64,
        calls: usize,
        dropped: Vec<String>,
    }
    impl Guest for Fake {
        fn call_count(&self) -> usize {
            self.calls
        }
        fn dropped(&self) -> &[String] {
            &self.dropped
        }
        fn compile(&mut self, _: &str, _: &str, _: &str, _: bool) -> Result<(), String> {
            Ok(())
        }
        fn compare(
            &mut self,
            _: usize,
            plan: Option<(&str, f64, bool)>,
            control: bool,
            _: bool,
        ) -> Result<Option<f64>, String> {
            Ok(if plan.is_some() {
                Some(if control { self.control } else { self.effect })
            } else {
                self.recorded
            })
        }
    }
    fn fixture() -> (String, Vec<Ablation>) {
        let source = "def f(x):\n    return x.clamp_min(0)\n".to_string();
        let chosen = ablation::select(None, &[]).unwrap();
        let rules = ablation::collect(&source, &chosen).unwrap();
        (source, rules)
    }
    #[test]
    fn sweeps_preserve_reachability_and_never_claim_equivalence() {
        let (source, rules) = fixture();
        assert!(!rules.is_empty());
        let mut guest = Fake {
            recorded: Some(0.0),
            effect: 0.0,
            control: 0.0,
            calls: 1,
            dropped: vec![],
        };
        assert!(probe(&source, &rules, &mut guest, 1e-6, None)
            .unwrap()
            .iter()
            .all(|r| r.verdict == "NO_DIFFERENCE_OBSERVED"));
        guest.effect = 0.1;
        assert!(probe(&source, &rules, &mut guest, 1e-6, None)
            .unwrap()
            .iter()
            .all(|r| r.verdict == "REACHABLE_BUT_UNTESTED"));
        guest.control = 0.02;
        assert!(probe(&source, &rules, &mut guest, 1e-6, None)
            .unwrap()
            .iter()
            .all(|r| r.verdict == "NONDETERMINISTIC"));
        guest.recorded = Some(0.5);
        assert!(probe(&source, &rules, &mut guest, 1e-6, None)
            .unwrap()
            .iter()
            .all(|r| r.verdict == "LIVE"));
    }
    #[test]
    fn unusable_and_dropped_calls_are_not_clean() {
        let (source, rules) = fixture();
        let mut guest = Fake {
            recorded: None,
            effect: 0.0,
            control: 0.0,
            calls: 1,
            dropped: vec![],
        };
        assert!(probe(&source, &rules, &mut guest, 1e-6, None)
            .unwrap()
            .iter()
            .all(|r| r.verdict == "BASELINE_UNUSABLE"));
        guest.calls = 0;
        guest.dropped.push("object".into());
        assert!(probe(&source, &rules, &mut guest, 1e-6, None)
            .unwrap()
            .iter()
            .all(|r| r.verdict == "ARGUMENTS_UNCOPYABLE"));
    }
    #[test]
    fn expired_budget_and_nonfinite_measurements_remain_explicit() {
        let (source, rules) = fixture();
        let mut guest = Fake {
            recorded: Some(0.0),
            effect: 0.0,
            control: 0.0,
            calls: 1,
            dropped: vec![],
        };
        let mut budget = Budget {
            deadline: Some(Instant::now()),
            cut: false,
            seconds: Some(0.1),
        };
        assert_eq!(
            serde_json::to_value(row(&rules[0], &guest)).unwrap()["max_diff_control"],
            json!(null)
        );
        let result = one(&source, &rules[0], &mut guest, &mut budget, 1e-6).unwrap();
        assert_eq!(result.verdict, "OVER_BUDGET");
        assert!(result.max_diff_recorded.is_none());
        let mut result = row(&rules[0], &guest);
        result.max_diff_amplified = Some(f64::INFINITY);
        result.max_diff_recorded = Some(f64::NAN);
        result.max_diff_control = Some(0.5);
        let shown = serde_json::to_value(&result).unwrap();
        assert_eq!(shown["max_diff_amplified"], "inf");
        assert_eq!(shown["max_diff_recorded"], "nan");
        assert_eq!(shown["max_diff_control"], 0.5);
        result.max_diff_control = Some(f64::NEG_INFINITY);
        assert_eq!(
            serde_json::to_value(&result).unwrap()["max_diff_control"],
            "-inf"
        );
    }
    /// Runs the function for real on one number, so each verdict is earned.
    struct Clamp {
        inputs: Vec<f64>,
        compiled: Vec<bool>,
    }
    impl Guest for Clamp {
        fn call_count(&self) -> usize {
            self.inputs.len()
        }
        fn dropped(&self) -> &[String] {
            &[]
        }
        fn compile(&mut self, _: &str, _: &str, _: &str, decorated: bool) -> Result<(), String> {
            self.compiled.push(decorated);
            Ok(())
        }
        fn compare(
            &mut self,
            call: usize,
            plan: Option<(&str, f64, bool)>,
            control: bool,
            _: bool,
        ) -> Result<Option<f64>, String> {
            let x = self.inputs[call] * plan.map_or(1.0, |(_, factor, _)| factor);
            Ok(Some(if control { 0.0 } else { x.max(0.0) - x }))
        }
    }
    #[test]
    fn a_clamp_is_live_reachable_or_noise_by_the_numbers_that_reach_it() {
        let (source, rules) = fixture();
        let clamp = rules.iter().find(|a| a.rule == "drop_clamp_min").unwrap();
        let sweep = |inputs: &[f64], noise: f64| {
            let mut guest = Clamp {
                inputs: inputs.to_vec(),
                compiled: vec![],
            };
            let rows = probe(
                &source,
                std::slice::from_ref(clamp),
                &mut guest,
                noise,
                None,
            )
            .unwrap();
            assert_eq!((rows.len(), guest.compiled), (1, vec![false]));
            rows.into_iter().next().unwrap()
        };
        let reachable = sweep(&[1.0, 2.0], 0.5);
        assert_eq!(reachable.verdict, "REACHABLE_BUT_UNTESTED");
        assert_eq!(reachable.amplifier.as_deref(), Some("neg"));
        assert_eq!(reachable.max_diff_amplified, Some(2.0));
        assert_eq!(
            (reachable.usable_calls, reachable.max_diff_recorded),
            (2, Some(0.0))
        );
        let live = sweep(&[1.0, -2.0, -9.0], 0.5);
        assert_eq!((live.verdict, live.usable_calls), ("LIVE", 2));
        assert_eq!(live.max_diff_recorded, Some(2.0));
        assert!(live
            .detail
            .starts_with("stopped after 2 of 3 recorded calls"));
        // Every difference here is at most the noise, and one that equals it is still noise.
        let noise = sweep(&[-0.5, 0.0], 5e5);
        assert_eq!(
            (noise.verdict, noise.usable_calls),
            ("WITHIN_NUMERIC_NOISE", 2)
        );
        let exact = sweep(&[-0.5, 0.0], 0.5);
        assert_eq!(exact.verdict, "REACHABLE_BUT_UNTESTED");
        assert_eq!(
            (exact.max_diff_recorded, exact.usable_calls),
            (Some(0.5), 2)
        );
        assert_eq!(sweep(&[0.0], 0.0).verdict, "NO_DIFFERENCE_OBSERVED");
    }
    #[test]
    fn the_first_plan_to_show_the_worst_difference_is_named() {
        let (source, rules) = fixture();
        let mut guest = Fake {
            recorded: Some(0.0),
            effect: 0.1,
            control: 0.02,
            calls: 1,
            dropped: vec![],
        };
        let rows = probe(&source, &rules, &mut guest, 1e-6, None).unwrap();
        assert_eq!(rows.len(), rules.len());
        assert_eq!(rows[0].amplifier.as_deref(), Some("x1e3"));
        assert!(rows[0]
            .detail
            .starts_with("the unmodified function disagrees with itself"));
        guest.calls = 0;
        let rows = probe(&source, &rules, &mut guest, 1e-6, None).unwrap();
        assert!(rows
            .iter()
            .all(|r| r.verdict == "NOT_EXERCISED" && r.detail.is_empty()));
    }
    #[test]
    fn noise_must_be_a_real_threshold() {
        let (source, rules) = fixture();
        let mut guest = Clamp {
            inputs: vec![1.0],
            compiled: vec![],
        };
        for (noise, accepted) in [
            (0.0, true),
            (-1e-9, false),
            (f64::NAN, false),
            (f64::INFINITY, false),
        ] {
            assert_eq!(
                probe(&source, &rules, &mut guest, noise, None).is_ok(),
                accepted,
                "{noise}"
            );
        }
    }
    #[test]
    fn only_a_decorator_is_measured_against_the_decorated_function() {
        let source = "@cache\ndef f(x):\n    return x.clamp_min(0)\n";
        let chosen = ablation::select(None, &[]).unwrap();
        let rules = ablation::collect(source, &chosen).unwrap();
        let mut guest = Clamp {
            inputs: vec![1.0],
            compiled: vec![],
        };
        probe(source, &rules, &mut guest, 1e-6, None).unwrap();
        let expected: Vec<bool> = rules.iter().map(|a| a.rule == "drop_decorator").collect();
        assert!(expected.contains(&true) && expected.contains(&false));
        assert_eq!(guest.compiled, expected);
    }
    #[test]
    fn jitter_from_another_construct_sets_the_function_floor() {
        let (_, rules) = fixture();
        let guest = Fake {
            recorded: Some(0.0),
            effect: 0.0,
            control: 0.0,
            calls: 1,
            dropped: vec![],
        };
        let mut first = row(&rules[0], &guest);
        first.verdict = "REACHABLE_BUT_UNTESTED";
        first.max_diff_amplified = Some(0.1);
        let mut second = row(&rules[0], &guest);
        second.max_diff_control = Some(0.02);
        let mut clears = first.clone();
        clears.max_diff_amplified = Some(5.0);
        let mut live = first.clone();
        live.verdict = "LIVE";
        let mut rows = [first, second, clears, live];
        pool_jitter(&mut rows);
        assert_eq!(
            rows.map(|row| row.verdict),
            [
                "NONDETERMINISTIC",
                "NOT_EXERCISED",
                "REACHABLE_BUT_UNTESTED",
                "LIVE"
            ]
        );
    }
}
