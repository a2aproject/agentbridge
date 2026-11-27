# Scripts

Helper scripts for the SLIM demo; run each in its own shell from the repository
root after `cargo build -p agntcy-agentbridge-cli`.

- `agentbridge_env.sh`: shared environment, sourced by the others (DID admission, state and log directories, `target/debug` on `PATH`).
- `agentbridge_shell1_slim_node.sh`: starts the SLIM node with `slimctl` (install `slimctl` separately; certificates come from `tools/generate_slim_mtls_certs.sh`).
- `agentbridge_shell2_register_copilot.sh`, `agentbridge_shell3_register_codex.sh`, `agentbridge_shell5_register_cursor.sh`: `agentbridge register` for one tool each.
- `agentbridge_shell4_coordinate.sh`: lists local listeners and runs `agentbridge coordinate` over SLIM.

`register` needs no sandbox. Isolated tools (`*-isolated`) need an operator-provided sandbox, attested with `AGENTBRIDGE_SANDBOX_ACTIVE=1` and `AGENTBRIDGE_SANDBOX_NET_BLOCKED=1`; see the [CLI README](../crates/agentbridge_cli/README.md).
