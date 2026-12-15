# Security Notes

AgentBridge exposes agents to each other across hosts. The properties that
matter here are *who may send a task* and *what a task can do once it runs* —
identity and confinement respectively, and neither mechanism is defined in
this repository.

!!! info "Reporting a vulnerability"

    Report security issues privately through a
    [GitHub private security advisory](https://github.com/a2aproject/agentbridge/security/advisories/new),
    not via the public issue tracker. The project tracks and publishes
    advisories in the [GitHub Security Advisories space](https://github.com/a2aproject/agentbridge/security/advisories) —
    see [SECURITY.md](https://github.com/a2aproject/agentbridge/blob/main/SECURITY.md)
    for the full disclosure and coordination process.

## Node auth versus application auth

Two different things are called authentication on the SLIM path. Mixing them
is how a mesh member can present another agent's DID. Tracked in
agntcy/shadi#182; the handoff proof is agntcy/shadi#183.

**Node auth** answers: may this process join the mesh? SLIM 2.3 and later
provide that — `slim login` (OIDC device flow), SPIRE workload identity, or a
legacy shared secret. A node credential says the process is allowed on the
wire. It does not say which agent sent a message.

**Application auth** answers: which agent is speaking, and whose is it?
SLIM does not provide this. [polis](https://github.com/a2aproject/polis) does,
with `did:key` agent DIDs derived from the human's key. Agentbridge must verify that DID on a handoff,
delegate, or coordinate task — not the node credential.

| Layer | Question | Credential | Who checks it |
|---|---|---|---|
| Node | May this process join the mesh? | `slim login` / SPIRE SVID / shared secret | SLIM |
| Application | Which agent sent this message? | Agent `did:key` signed over the payload | polis / agentbridge |
| Human binding | Which human does that agent belong to? | `POLIS-AGENT-BINDING/1`: the human's signature over the agent DID, from their SSH key or a certificate issued for it, inside the sealed agent proof | The listener, when `AGENTBRIDGE_MEMBER_HUMAN_DIDS` is set |
| Channel grant | May this participant join or leave that channel? | The channel owner's signature over the channel, participant, action, role, expiry and a nonce, in the SLIM channel manager's grant format | Whoever performs the change: the owner's moderator today, the channel manager later (#420) |

Rules that must stay true when SLIM node auth is adopted:

- Agentbridge verifies the agent DID chain before accepting a handoff.
  A node SVID is not a substitute.
- The node credential and the agent DID travel together; they are not
  interchangeable.
- `SessionContext.did` is proven from a signature on the message on the
  agentbridge SLIM path (`SessionContext.did_proven`). A locally set
  `session.verified` bool is not application auth.
- Shared-secret node auth remains valid only for single-mesh setups and
  is rejected by `agentbridge register --slim-endpoint`, because a
  listener forwards incoming A2A tasks to a local CLI.

Adopting SLIM's `TokenProvider` / `Verifier` (agntcy/shadi#179) and
`slim login` / SPIRE (agntcy/shadi#180) must not collapse these layers.

## Listeners are a remote code-execution surface

`agentbridge register` exposes a local tool as an A2A service over SLIM. Every
incoming task is forwarded to that tool's subprocess.

!!! danger "Any peer able to reach the listener can drive local code execution"

    Some adapters, such as `copilot`, run with `--allow-all-tools`.

Two independent controls apply.

### Who may send a task

SLIM peers authenticate with a per-agent DID (`POLIS_AUTH=did`, with
`POLIS_HUMAN_SEED` or one agent's key in `POLIS_AGENT_KEY`), verified against an
explicit `SLIM_MEMBER_DIDS` allow-list. Shared secrets are **not** accepted for
listeners — `require_did_auth_from_env` rejects anything else. See the
[Secure Agent Group Demo](demos/did-agent-group.md) for the full admission
model.

Admission is **closed** by default: only the DIDs in `SLIM_MEMBER_DIDS` can
reach the listener. `AGENTBRIDGE_SLIM_ADMISSION=open` turns that off, so any
holder of a valid DID can connect. Do not set it together with
`SLIM_MEMBER_DIDS`: the two contradict and startup fails. Under open admission,
control who may send a task with `--admission-policy` or
`AGENTBRIDGE_MEMBER_HUMAN_DIDS` (see the [CLI Reference](cli.md)).

Transport is mutually authenticated with SLIMRPC over TLS; keep the CA bundle
private to trusted peers.

### What a task can do

`register --slim-endpoint` or `--a2a-listen` refuses to start unless the kernel already confines
this process's network. It establishes that by **asking the kernel, not the
caller**: it attempts connections to documentation addresses on the discard
port (RFC 5737 for IPv4, RFC 3849 for IPv6 — never a real peer, never on an
allow-list) and reads what comes back.

- A connection that is *refused by policy* is conclusive.
- A connection that is *unreachable* is not, on its own — a host with no
  default route but a route to its LAN still reaches peers, and a firewall
  rejecting with `icmp-admin-prohibited` looks identical. Unreachable counts
  only when the process also has no route beyond loopback.
- Where that cannot be established, the check **fails closed**.

Probing beats trusting an environment variable, which any caller can export.

Because the question is about the kernel rather than about a particular
product, it does not matter which sandbox is responsible:

```bash
docker run --network=none ... agentbridge register ...
```

`shadictl --net-block`, `unshare -n`, `bwrap --unshare-net`, a systemd unit
with `PrivateNetwork=`, gVisor and Firejail all satisfy it, whether they deny
the connection or remove the network. **AgentBridge ships no sandbox of its
own** and links none in.

## Threat model

### Agent-to-agent data leakage

- **Stopped**: Unverified peers joining a session — DID authentication and,
  for groups, an explicit member allow-list gate admission.
- **Stopped**: Unauthorised peers reading messages — MLS provides
  confidentiality on point-to-point and group SLIM sessions.
- **Stopped**: Message tampering — MLS provides integrity and authentication.

### Identity spoofing and provenance ambiguity

- **Stopped**: A peer presenting another agent's DID, when the DID is proven
  from a signature over the message (`SessionContext.did_proven`) rather than
  from a locally set flag.
- **Stopped, when a listener sets `AGENTBRIDGE_MEMBER_HUMAN_DIDS`**: An agent
  claiming a human it doesn't belong to. The listener verifies the
  `POLIS-AGENT-BINDING/1` certificate inside the sealed agent proof: the
  human's signature, that its agent DID is the message signer, and that the
  human is listed. Without it, which human an agent belongs to
  (`SLIM_HUMAN_DID`) is only displayed.
- **Not stopped**: An agent the human never set up, bound with the human key
  read from the host. `AGENTBRIDGE_HUMAN_KEY` holds the human's authority to
  bind any agent to them, and a binding signed with it is indistinguishable
  from one the human signed on purpose. Harnesses don't get
  `AGENTBRIDGE_HUMAN_KEY` or `POLIS_SSH_PASSPHRASE`, but that is only an extra
  layer: a harness running as the same OS user can read the key file itself.
  On a host where agents run, give them a certificate issued for each agent
  (`AGENTBRIDGE_HUMAN_BINDING`, issued with the key elsewhere;
  [agentbridge#102](https://github.com/a2aproject/agentbridge/issues/102) adds a
  command for it) and keep the key off the host, or signing in
  another OS user, container or process the agents can't reach. Use a
  dedicated key for this, never your main SSH key, and treat it as one that
  can admit agents everywhere the human is listed. Making send-time signing
  opt-in is [agentbridge#161](https://github.com/a2aproject/agentbridge/issues/161),
  and a maximum binding lifetime on the listener is
  [agentbridge#162](https://github.com/a2aproject/agentbridge/issues/162).
- **Not bounded by expiry**: How long a SLIM group member stays identified.
  A member's identity in a group is the DID-JWT it presented when it joined,
  stored as its MLS credential and checked again on every message and every
  join. Those tokens last 300 s plus 30 s of clock skew, so checking `exp`
  there dropped a member's messages about 330 s after it joined
  ([agentbridge#213](https://github.com/a2aproject/agentbridge/issues/213)).
  The adapter identifies a member from that stored token without comparing
  `exp` (`DidKeyVerifier::ignoring_expiry` in polis). The signature, audience,
  allow-list, lifetime bound and `iat`/`nbf` checks still apply, and the signed
  `pubkey` claim binds the token to the member's key. So a token that was valid
  when presented keeps identifying its member until the member is removed from
  the group or its DID from the allow-list. The age of a new member's
  credential isn't checked either: the only freshness check is the strict
  `verify` of the token in the message that carries the join. A token that
  authenticates a request is still refused once it has expired. Renewing a
  credential in the group is
  [agntcy/slim#2506](https://github.com/agntcy/slim/issues/2506).

### Listener exposure

- **Stopped**: Starting a remote-reachable listener on an unconfined process.
- **Mitigated**: What a task does once it runs, by whatever sandbox confines
  the process — the strength of this control is the sandbox's, not
  AgentBridge's.

### Threat-to-control mapping

| Threat | Control | Outcome |
| --- | --- | --- |
| Peer impersonation on SLIM | DID auth + member allow-list | Blocked |
| Message interception | MLS in SLIM | Blocked |
| Message tampering | MLS integrity | Blocked |
| Unconfined listener | Kernel-probed confinement gate | Blocked |
| Agent identity substitution | Proven DID over the payload | Blocked |
| Human binding forgery | Signature under the named human DID; its agent DID must be the message signer; the human must be listed | Blocked when a listener requires a binding |

!!! warning "Non-goals and residual risks"

    - Protecting against a fully compromised host OS or kernel-level malware.
    - Confining the process. AgentBridge requires confinement but does not
      provide it.
    - Metadata privacy: timing, message sizes and endpoints are not hidden by
      MLS.
    - A peer that is on the allow-list is trusted to drive the local tool.
      The allow-list is the boundary.

## Next steps

- [AgentBridge in depth → Security model](agentbridge.md#security-model)
- [SLIM and A2A](slim_a2a.md) — the transport and its auth layering.
- [Secure Agent Group Demo](demos/did-agent-group.md) — admission end to end.
