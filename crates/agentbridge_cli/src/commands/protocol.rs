// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! The protocols `register` and `coordinate` can run with `--protocol`.

/// A protocol `register` and `coordinate` can run besides their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Protocol {
    /// Negotiate one outcome that every participant rates above a threshold.
    Concord,
    /// Align specialists on one shared model and lock its Intent Contract.
    Accord,
    /// Both: ACCORD first, then CONCORD with the contract as its context.
    Both,
}
