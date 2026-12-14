// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! Free-form labels that tag a running agent (`register --label key=value`)
//! and select it later (`list --label`, `delegate --label`).
//!
//! Labels are for finding your own workloads, not capability metadata: unlike
//! OASF skills and domains they follow no schema and never go into the A2A
//! card. They are kept in the local lease, and in dir-runtime's process
//! descriptor when the agent is announced, next to the `org.agntcy/*` labels
//! agentbridge sets itself.
//!
//! The syntax is Kubernetes' (`[prefix/]name=value`), so labels carry over to
//! dir-runtime's container workloads unchanged.

use std::collections::BTreeMap;

/// An agent's labels, by key.
pub type Labels = BTreeMap<String, String>;

/// Key prefixes agentbridge and DIR use for their own labels and
/// annotations; a `--label` can't set or fake them.
const RESERVED_PREFIXES: &[&str] = &["org.agntcy", "agntcy.dir"];

const MAX_NAME: usize = 63;
const MAX_PREFIX: usize = 253;

/// Parse one `key=value` label (the value may be empty).
pub fn parse(arg: &str) -> Result<(String, String), String> {
    let Some((key, value)) = arg.split_once('=') else {
        return Err(format!("label '{arg}' needs the form key=value"));
    };
    check_key(key)?;
    if !value.is_empty() && !is_name(value) {
        return Err(format!(
            "label value '{value}' must be at most {MAX_NAME} characters of letters, digits, \
             '-', '_' and '.', and start and end with a letter or digit"
        ));
    }
    Ok((key.to_string(), value.to_string()))
}

/// The labels of `pairs`; the same key given twice with different values is
/// an error, not a silent override.
pub fn collect(pairs: &[(String, String)]) -> Result<Labels, String> {
    let mut labels = Labels::new();
    for (key, value) in pairs {
        if let Some(old) = labels.insert(key.clone(), value.clone()) {
            if &old != value {
                return Err(format!(
                    "label '{key}' is given twice: '{old}' and '{value}'"
                ));
            }
        }
    }
    Ok(labels)
}

/// Whether `labels` has every pair of `selector` (an empty selector matches
/// everything).
pub fn matches(labels: &Labels, selector: &[(String, String)]) -> bool {
    selector
        .iter()
        .all(|(key, value)| labels.get(key) == Some(value))
}

/// The `dirctl runtime list --label` filter that matches exactly this pair:
/// dir-runtime takes a regular expression for the value.
pub fn runtime_filter(key: &str, value: &str) -> String {
    // A valid value only needs its '.' escaped, but this is public: escape
    // every metacharacter, so any value matches only itself.
    let mut escaped = String::with_capacity(value.len());
    for c in value.chars() {
        if "\\.+*?()[]{}|^$".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    format!("{key}=^{escaped}$")
}

/// `key, value` as `key=value`, for messages and listings.
pub fn render(labels: &Labels) -> String {
    labels
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn check_key(key: &str) -> Result<(), String> {
    let (prefix, name) = match key.split_once('/') {
        Some((prefix, name)) => (Some(prefix), name),
        None => (None, key),
    };
    if !is_name(name) {
        return Err(format!(
            "label key '{key}': the name must be 1 to {MAX_NAME} characters of letters, digits, \
             '-', '_' and '.', and start and end with a letter or digit"
        ));
    }
    if let Some(prefix) = prefix {
        if !is_dns_subdomain(prefix) {
            return Err(format!(
                "label key '{key}': the prefix must be a lowercase DNS name (e.g. example.com/)"
            ));
        }
        if RESERVED_PREFIXES
            .iter()
            .any(|r| prefix == *r || prefix.ends_with(&format!(".{r}")))
        {
            return Err(format!(
                "label key '{key}': the '{prefix}/' prefix is reserved for agentbridge and DIR"
            ));
        }
    }
    Ok(())
}

fn is_name(s: &str) -> bool {
    let alnum = |c: char| c.is_ascii_alphanumeric();
    !s.is_empty()
        && s.len() <= MAX_NAME
        && s.starts_with(alnum)
        && s.ends_with(alnum)
        && s.chars().all(|c| alnum(c) || matches!(c, '-' | '_' | '.'))
}

fn is_dns_subdomain(s: &str) -> bool {
    let part = |p: &str| {
        let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        !p.is_empty()
            && p.len() <= 63
            && p.starts_with(ok)
            && p.ends_with(ok)
            && p.chars().all(|c| ok(c) || c == '-')
    };
    !s.is_empty() && s.len() <= MAX_PREFIX && s.split('.').all(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(k: &str, v: &str) -> (String, String) {
        (k.to_string(), v.to_string())
    }

    #[test]
    fn plain_and_prefixed_keys_parse() {
        assert_eq!(
            parse("swarm=lazydir-review"),
            Ok(pair("swarm", "lazydir-review"))
        );
        assert_eq!(
            parse("example.com/run=GOJGT1"),
            Ok(pair("example.com/run", "GOJGT1"))
        );
        assert_eq!(parse("v=1.2.3"), Ok(pair("v", "1.2.3")));
        assert_eq!(parse("empty="), Ok(pair("empty", "")));
    }

    #[test]
    fn malformed_labels_are_refused() {
        for bad in [
            "swarm",
            "=x",
            "-a=x",
            "a-=x",
            "a b=x",
            "a=x y",
            "a=-x",
            "Example.com/a=x",
            "/a=x",
            "a/b/c=x",
            &format!("{}=x", "k".repeat(64)),
            &format!("a={}", "v".repeat(64)),
        ] {
            assert!(parse(bad).is_err(), "{bad} should be refused");
        }
    }

    #[test]
    fn agentbridge_and_dir_prefixes_are_reserved() {
        for key in [
            "org.agntcy/discover",
            "agntcy.dir/identity",
            "x.org.agntcy/a",
        ] {
            let err = parse(&format!("{key}=true")).unwrap_err();
            assert!(err.contains("reserved"), "{err}");
        }
        // Only the whole prefix, not a name that happens to contain it.
        assert!(parse("myorg.agntcyx/a=b").is_ok());
    }

    #[test]
    fn a_key_given_twice_must_agree() {
        assert_eq!(
            collect(&[pair("a", "1"), pair("a", "1")]).map(|l| l.len()),
            Ok(1)
        );
        assert!(collect(&[pair("a", "1"), pair("a", "2")])
            .unwrap_err()
            .contains("given twice"));
    }

    #[test]
    fn a_selector_needs_every_pair() {
        let labels = collect(&[pair("swarm", "s1"), pair("tool", "codex")]).unwrap();
        assert!(matches(&labels, &[]));
        assert!(matches(&labels, &[pair("swarm", "s1")]));
        assert!(matches(
            &labels,
            &[pair("swarm", "s1"), pair("tool", "codex")]
        ));
        assert!(!matches(
            &labels,
            &[pair("swarm", "s1"), pair("tool", "copilot")]
        ));
        assert!(!matches(&labels, &[pair("run", "")]));
    }

    #[test]
    fn the_runtime_filter_matches_the_value_exactly() {
        assert_eq!(runtime_filter("swarm", "s1"), "swarm=^s1$");
        assert_eq!(runtime_filter("v", "1.2"), "v=^1\\.2$");
        assert_eq!(runtime_filter("empty", ""), "empty=^$");
        assert_eq!(
            runtime_filter("k", "a+b*(c)|[d]{e}?^$\\"),
            "k=^a\\+b\\*\\(c\\)\\|\\[d\\]\\{e\\}\\?\\^\\$\\\\$"
        );
    }
}
