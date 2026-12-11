// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! `--protocol both`: ACCORD, then CONCORD on the same task.
//!
//! `register --protocol both` makes an agent an ACCORD specialist and a member
//! of the CONCORD group in one process. `coordinate --protocol both` runs
//! ACCORD with the specialists, and when it has locked a contract, opens a
//! CONCORD run among the same agents, with the contract as part of the
//! problem. See `commands::accord` and `commands::concord`.

use super::accord;
use super::concord;

const NOT_BUILT: &str =
    "this agentbridge was built without ACCORD or CONCORD: rebuild with `--features accord,concord`";

/// Whether this build can run `--protocol both`: the error says how to get it
/// when it cannot.
pub fn ensure_enabled() -> anyhow::Result<()> {
    if cfg!(all(feature = "accord", feature = "concord")) {
        Ok(())
    } else {
        anyhow::bail!(NOT_BUILT)
    }
}

#[cfg(all(feature = "accord", feature = "concord"))]
pub use enabled::coordinate;

#[cfg(not(all(feature = "accord", feature = "concord")))]
pub fn coordinate(
    _: accord::CoordinateOptions<'_>,
    _: concord::CoordinateOptions<'_>,
) -> anyhow::Result<()> {
    ensure_enabled()
}

#[cfg(all(feature = "accord", feature = "concord"))]
mod enabled {
    use anyhow::Context;
    use serde_json::{json, Value};

    use agentbridge::concord::ioc_concord::report::Report;

    use super::{accord, concord};

    /// What the CONCORD run is told besides the task: the contract ACCORD
    /// locked, as it is.
    pub(super) fn concord_goal(goal: &str, contract: &Value) -> anyhow::Result<String> {
        Ok(format!(
            "{goal}\n\nAgreed in ACCORD:\n{}",
            serde_json::to_string_pretty(contract)?
        ))
    }

    /// `coordinate --protocol both`: run ACCORD, and with the contract it
    /// locked as context, CONCORD. The report of `accord_opts` gets both
    /// results, the contract also when CONCORD fails.
    pub fn coordinate(
        accord_opts: accord::CoordinateOptions<'_>,
        concord_opts: concord::CoordinateOptions<'_>,
    ) -> anyhow::Result<()> {
        // Before ACCORD spends its calls: what CONCORD needs is checked now.
        let run = concord::prepare(&concord_opts)?;
        let outcome = accord::run(&accord_opts)?;
        let goal = concord_goal(concord_opts.goal, &outcome.locked.contract)?;
        println!("\nACCORD is done. Opening a CONCORD run with its contract as context.\n");
        let concord_report = run.open(&goal);
        if let Some(path) = accord_opts.report {
            let doc = combined_report(&outcome, accord_opts.goal, concord_report.as_ref());
            std::fs::write(path, serde_json::to_string_pretty(&doc)? + "\n")
                .with_context(|| format!("writing {path}"))?;
        }
        concord::finish(&concord_report?, None)
    }

    /// What `--report` writes: the report of each protocol. When the CONCORD
    /// run failed, its entry is `null` and `concord_error` says why.
    pub(super) fn combined_report(
        outcome: &accord::Outcome,
        goal: &str,
        concord_report: Result<&Report, &anyhow::Error>,
    ) -> Value {
        let mut doc = json!({
            "protocol": "both",
            "accord": accord::report(outcome, goal),
            "concord": concord_report.ok(),
        });
        if let Err(error) = concord_report {
            doc["concord_error"] = json!(error.to_string());
        }
        doc
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_concord_goal_is_the_task_and_the_contract_as_it_is() {
            let contract = json!({"status": "INTENT-LOCKED", "glossary": [{"term": "service"}]});
            let goal = concord_goal("pick one", &contract).unwrap();
            assert!(
                goal.starts_with("pick one\n\nAgreed in ACCORD:\n"),
                "{goal}"
            );
            let json_part = goal.split_once("Agreed in ACCORD:\n").unwrap().1;
            assert_eq!(serde_json::from_str::<Value>(json_part).unwrap(), contract);
        }

        #[test]
        fn the_report_holds_both_results_and_null_when_concord_failed() {
            let outcome = accord::Outcome {
                session: "s1".to_string(),
                specialists: vec!["ops".to_string()],
                key_terms: vec!["latency".to_string()],
                locked: agentbridge::accord::initiator::Locked {
                    contract: json!({"status": "INTENT-LOCKED", "flagged_items": []}),
                    rounds: 5,
                },
            };
            let failed = anyhow::anyhow!("a member did not answer");
            let doc = combined_report(&outcome, "cut latency", Err(&failed));
            assert_eq!(doc["protocol"], "both");
            assert_eq!(doc["accord"]["protocol"], "accord");
            assert_eq!(doc["accord"]["contract"]["status"], "INTENT-LOCKED");
            assert!(doc["concord"].is_null());
            assert_eq!(doc["concord_error"], "a member did not answer");
        }
    }
}
