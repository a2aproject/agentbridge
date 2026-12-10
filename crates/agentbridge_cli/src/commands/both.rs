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
    _: Option<&str>,
) -> anyhow::Result<()> {
    ensure_enabled()
}

#[cfg(all(feature = "accord", feature = "concord"))]
mod enabled {
    use anyhow::Context;
    use serde_json::{json, Value};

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
    /// locked as context, CONCORD. `report` gets both results.
    pub fn coordinate(
        accord_opts: accord::CoordinateOptions<'_>,
        concord_opts: concord::CoordinateOptions<'_>,
        report: Option<&str>,
    ) -> anyhow::Result<()> {
        let outcome = accord::run(&accord_opts)?;
        let goal = concord_goal(concord_opts.goal, &outcome.locked.contract)?;
        println!("\nACCORD is done. Opening a CONCORD run with its contract as context.\n");
        let opts = concord::CoordinateOptions {
            goal: &goal,
            ..concord_opts
        };
        let Some(concord_report) = concord::open(&opts)? else {
            return Ok(());
        };
        if let Some(path) = report {
            let doc = combined_report(&outcome, accord_opts.goal, &concord_report)?;
            std::fs::write(path, serde_json::to_string_pretty(&doc)? + "\n")
                .with_context(|| format!("writing {path}"))?;
        }
        concord::finish(&concord_report, None)
    }

    /// What `--report` writes: the report of each protocol.
    pub(super) fn combined_report(
        outcome: &accord::Outcome,
        goal: &str,
        concord_report: &impl serde::Serialize,
    ) -> anyhow::Result<Value> {
        Ok(json!({
            "protocol": "both",
            "accord": accord::report(outcome, goal),
            "concord": serde_json::to_value(concord_report)?,
        }))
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_with_both_features_can_run_both() {
        assert_eq!(
            ensure_enabled().is_ok(),
            cfg!(all(feature = "accord", feature = "concord"))
        );
    }
}
