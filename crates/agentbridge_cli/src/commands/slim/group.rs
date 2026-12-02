// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

//! The `slim group` runner: live SLIM I/O, so it is exercised against a real
//! node rather than in unit tests. The decisions it makes — who may moderate,
//! who is in the trust set, who is invitable — live in [`super::node`], where
//! they are tested.

use std::time::Duration;

use super::node::{
    partition_invitable, require_did_auth_for_group, resolve_group_trust, wait_for_shutdown_signal,
    SlimShellState,
};

/// `slim group`: create the channel, invite the resolved members, stay attached.
///
/// A group session is live state across create and invite, which a one-shot
/// command cannot hold — that is why these were shell commands. So this one
/// stays in the foreground as moderator until interrupted, the way
/// `start-node` does.
pub(crate) fn run_slim_group(args: crate::commands::slim::SlimGroupArgs) -> Result<(), String> {
    require_did_auth_for_group()?;
    let trusted = resolve_group_trust(&args)?;

    let mut state = SlimShellState::new();
    println!("{}", state.create_group_session(&args.channel)?);
    println!("{}", state.whoami()?);

    let (invitable, skipped) = partition_invitable(&trusted);
    for name in &skipped {
        eprintln!("  skipping {name}: it advertises no SLIM name, so there is nothing to invite");
    }
    for (_, slim_name) in &invitable {
        println!("{}", state.invite_participant(slim_name)?);
    }
    println!(
        "channel {} is open with {} invited member(s); interrupt to close it",
        args.channel,
        invitable.len()
    );

    wait_for_shutdown_signal()
}

/// `slim join`: subscribe to the channel, wait for the moderator's
/// invitation, then stay attached.
///
/// The participant half of [`run_slim_group`]. It blocks in the same way the
/// shell's `/slim join` did — a session is live state, and leaving would drop
/// it — so the waiting is the point rather than an accident.
pub(crate) fn run_slim_join(args: crate::commands::slim::SlimJoinArgs) -> Result<(), String> {
    require_did_auth_for_group()?;

    let mut state = SlimShellState::new();
    println!("{}", state.whoami()?);
    let timeout = args.timeout_seconds.map(Duration::from_secs);
    match timeout {
        Some(limit) => println!(
            "waiting up to {}s for an invitation to {}",
            limit.as_secs(),
            args.channel
        ),
        None => println!("waiting for an invitation to {}", args.channel),
    }

    println!("{}", state.join_group_session(&args.channel, timeout)?);
    println!("joined {}; interrupt to leave", args.channel);

    wait_for_shutdown_signal()
}

/// `slim whoami`: this agent's SLIM name, role and DID.
///
/// The demos read the DID from here to build a moderator's trust set, which
/// is why it is a command rather than something only the shell showed.
pub(crate) fn run_slim_whoami() -> Result<(), String> {
    let mut state = SlimShellState::new();
    println!("{}", state.whoami()?);
    Ok(())
}
