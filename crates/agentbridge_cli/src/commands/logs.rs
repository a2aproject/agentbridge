// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! `agentbridge logs`: follow the logs of running agents on this host.
//!
//! Agents are picked by `--name` (a name or DID, repeatable) and/or
//! `--label` (every one of them), or all local agents when neither is given.
//! Each line is printed with its agent's name in front, one color per agent.
//! A log is shown from its start, then followed; agents that start later and
//! match are picked up, and an agent that stops is marked as stopped. Only
//! listeners with a local lease are found: an agent announced with
//! `--dir-announce` writes none.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{IsTerminal, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use agentbridge::local_registry::{LocalAdapterRecord, LocalAdapterRegistry};

/// Which agents to follow, and whether to keep following.
pub struct LogsOptions<'a> {
    pub names: &'a [String],
    pub labels: &'a [(String, String)],
    pub follow: bool,
}

/// How often the logs are read, and the leases looked at again.
const POLL: Duration = Duration::from_millis(250);
const RESCAN: Duration = Duration::from_secs(1);

/// ANSI colors given to agents in the order they're first seen.
const COLORS: &[&str] = &["32", "36", "35", "33", "34", "31", "92", "96", "95", "93"];

pub fn run(opts: &LogsOptions<'_>) -> anyhow::Result<()> {
    let registry = LocalAdapterRegistry::from_env();
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let mut out = std::io::stdout().lock();
    let mut followed: BTreeMap<(String, u32), Follower> = BTreeMap::new();
    let mut seen = 0usize;
    let mut waiting_said = false;
    let mut last_scan: Option<Instant> = None;

    loop {
        if last_scan.is_none_or(|t| t.elapsed() >= RESCAN) {
            last_scan = Some(Instant::now());
            let live = select(
                registry
                    .list_live()
                    .map_err(|e| anyhow::anyhow!("local discovery failed: {e}"))?,
                opts.names,
                opts.labels,
            );
            for record in &live {
                let key = (record.name.clone(), record.pid);
                if !followed.contains_key(&key) {
                    let follower = Follower::new(record, COLORS[seen % COLORS.len()]);
                    seen += 1;
                    if follower.path.is_none() {
                        let prefix = follower.prefix(color, width(&followed, record));
                        writeln!(
                            out,
                            "{prefix} (no log: it was started by an agentbridge that doesn't \
                             write one, or not on Unix)"
                        )?;
                    }
                    followed.insert(key, follower);
                }
            }
            // An agent whose lease went away stopped: show the rest of its
            // log, then say so.
            let gone: Vec<_> = followed
                .keys()
                .filter(|(name, pid)| !live.iter().any(|r| &r.name == name && r.pid == *pid))
                .cloned()
                .collect();
            for key in gone {
                let w = width_of(&followed);
                if let Some(mut f) = followed.remove(&key) {
                    f.drain(&mut out, color, w, true)?;
                    writeln!(out, "{} stopped", f.prefix(color, w))?;
                }
            }
            if followed.is_empty() && !waiting_said {
                if !opts.follow {
                    anyhow::bail!("{}", nothing_matches(opts));
                }
                eprintln!("[agentbridge] {}; waiting for one to start", nothing_matches(opts));
                waiting_said = true;
            }
        }

        let w = width_of(&followed);
        for f in followed.values_mut() {
            f.drain(&mut out, color, w, !opts.follow)?;
        }
        out.flush()?;
        if !opts.follow {
            return Ok(());
        }
        std::thread::sleep(POLL);
    }
}

fn nothing_matches(opts: &LogsOptions<'_>) -> String {
    let mut what = Vec::new();
    if !opts.names.is_empty() {
        what.push(format!("named {}", opts.names.join(" or ")));
    }
    if !opts.labels.is_empty() {
        let labels: Vec<String> = opts.labels.iter().map(|(k, v)| format!("{k}={v}")).collect();
        what.push(format!("with the labels {}", labels.join(",")));
    }
    if what.is_empty() {
        "no agentbridge agent is running on this host".to_string()
    } else {
        format!("no running agent {}", what.join(" and "))
    }
}

/// The live leases to follow: every `--label`, and one of the `--name`s
/// (an agent name, its SLIM channel, or its DID) when any are given.
fn select(
    live: Vec<LocalAdapterRecord>,
    names: &[String],
    labels: &[(String, String)],
) -> Vec<LocalAdapterRecord> {
    live.into_iter()
        .filter(|r| agentbridge::labels::matches(&r.labels, labels))
        .filter(|r| {
            names.is_empty()
                || names.iter().any(|q| {
                    agentbridge::member_source::parse_peer_did(q).map_or_else(
                        || agentbridge::member_source::matches_local_alias(&r.name, q),
                        |did| did == r.did,
                    )
                })
        })
        .collect()
}

fn width(followed: &BTreeMap<(String, u32), Follower>, adding: &LocalAdapterRecord) -> usize {
    width_of(followed).max(adding.name.len())
}

fn width_of(followed: &BTreeMap<(String, u32), Follower>) -> usize {
    followed.keys().map(|(name, _)| name.len()).max().unwrap_or(0)
}

/// One agent's log and how far it has been read.
struct Follower {
    name: String,
    color: &'static str,
    path: Option<PathBuf>,
    offset: u64,
    /// The end of the log that isn't a whole line yet.
    partial: Vec<u8>,
}

impl Follower {
    fn new(record: &LocalAdapterRecord, color: &'static str) -> Self {
        Self {
            name: record.name.clone(),
            color,
            path: (!record.log.is_empty()).then(|| PathBuf::from(&record.log)),
            offset: 0,
            partial: Vec::new(),
        }
    }

    fn prefix(&self, color: bool, width: usize) -> String {
        prefix(&self.name, self.color, color, width)
    }

    /// Print the whole lines written since the last read; with `last`, also
    /// what's left after the final newline.
    fn drain(
        &mut self,
        out: &mut impl Write,
        color: bool,
        width: usize,
        last: bool,
    ) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let Ok(mut file) = File::open(path) else {
            return Ok(());
        };
        file.seek(SeekFrom::Start(self.offset))?;
        let mut new = Vec::new();
        file.read_to_end(&mut new)?;
        self.offset += new.len() as u64;
        self.partial.extend_from_slice(&new);
        let prefix = self.prefix(color, width);
        for line in take_lines(&mut self.partial, last) {
            writeln!(out, "{prefix} {}", String::from_utf8_lossy(&line))?;
        }
        Ok(())
    }
}

/// `name` padded to `width`, colored and followed by a bar.
fn prefix(name: &str, code: &str, color: bool, width: usize) -> String {
    if color {
        format!("\x1b[{code}m{name:<width$} │\x1b[0m")
    } else {
        format!("{name:<width$} │")
    }
}

/// The whole lines at the front of `buf`, leaving a trailing partial line
/// there unless `all`.
fn take_lines(buf: &mut Vec<u8>, all: bool) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    while let Some(end) = buf.iter().position(|&b| b == b'\n') {
        let mut line: Vec<u8> = buf.drain(..=end).collect();
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        lines.push(line);
    }
    if all && !buf.is_empty() {
        lines.push(std::mem::take(buf));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentbridge_a2a::A2ABinding;

    fn record(name: &str, did: &str, pid: u32, labels: &[(&str, &str)]) -> LocalAdapterRecord {
        let pairs: Vec<(String, String)> = labels
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        LocalAdapterRecord {
            name: name.to_string(),
            did: did.to_string(),
            slim_endpoint: String::new(),
            slim_name: String::new(),
            a2a_url: "http://127.0.0.1:1".to_string(),
            a2a_binding: A2ABinding::Jsonrpc,
            pid,
            labels: agentbridge::labels::collect(&pairs).unwrap(),
            log: String::new(),
        }
    }

    fn names(records: &[LocalAdapterRecord]) -> Vec<&str> {
        records.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn agents_are_picked_by_name_did_or_labels() {
        let live = || {
            vec![
                record("codex", "did:key:zA", 1, &[("swarm", "s1")]),
                record("copilot", "did:key:zB", 2, &[("swarm", "s1")]),
                record("goose", "did:key:zC", 3, &[("swarm", "s2")]),
            ]
        };
        assert_eq!(names(&select(live(), &[], &[])), ["codex", "copilot", "goose"]);
        assert_eq!(names(&select(live(), &["codex".into()], &[])), ["codex"]);
        assert_eq!(names(&select(live(), &["did:key:zB".into()], &[])), ["copilot"]);
        assert_eq!(
            names(&select(live(), &["codex".into(), "goose".into()], &[])),
            ["codex", "goose"]
        );
        let s1 = [("swarm".to_string(), "s1".to_string())];
        assert_eq!(names(&select(live(), &[], &s1)), ["codex", "copilot"]);
        // Names and labels together: both have to hold.
        assert_eq!(names(&select(live(), &["goose".into()], &s1)), Vec::<&str>::new());
    }

    #[test]
    fn only_whole_lines_are_printed_until_the_end() {
        let mut buf = b"one\ntwo\r\nthr".to_vec();
        assert_eq!(take_lines(&mut buf, false), [b"one".to_vec(), b"two".to_vec()]);
        assert_eq!(buf, b"thr");
        buf.extend_from_slice(b"ee\nfo");
        assert_eq!(take_lines(&mut buf, false), [b"three".to_vec()]);
        assert_eq!(take_lines(&mut buf, true), [b"fo".to_vec()]);
        assert!(buf.is_empty());
    }

    #[test]
    fn the_prefix_is_padded_and_colored_only_for_a_terminal() {
        assert_eq!(prefix("codex", "32", false, 7), "codex   │");
        assert_eq!(prefix("codex", "32", true, 5), "\x1b[32mcodex │\x1b[0m");
    }

    #[test]
    fn a_log_is_printed_as_it_grows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("codex-1.log");
        std::fs::write(&path, b"[agentbridge] ready\npart").unwrap();
        let mut rec = record("codex", "did:key:zA", 1, &[]);
        rec.log = path.display().to_string();
        let mut f = Follower::new(&rec, "32");
        let mut out = Vec::new();
        f.drain(&mut out, false, 5, false).unwrap();
        assert_eq!(String::from_utf8_lossy(&out), "codex │ [agentbridge] ready\n");

        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"ial line\nlast")
            .unwrap();
        out.clear();
        f.drain(&mut out, false, 5, true).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out),
            "codex │ partial line\ncodex │ last\n"
        );
    }

    #[test]
    fn nothing_matching_is_said_in_words() {
        let none = LogsOptions {
            names: &[],
            labels: &[],
            follow: false,
        };
        assert_eq!(nothing_matches(&none), "no agentbridge agent is running on this host");
        let labels = [("swarm".to_string(), "s1".to_string())];
        let some = LogsOptions {
            names: &["codex".to_string()],
            labels: &labels,
            follow: false,
        };
        assert_eq!(
            nothing_matches(&some),
            "no running agent named codex and with the labels swarm=s1"
        );
    }
}
