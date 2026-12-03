# Telemetry

AgentBridge emits OpenTelemetry spans for its commands and listeners.
Telemetry is opt-in: with no exporter and no console output configured, it is
a no-op.

## Environment Variables

Every `agentbridge` command respects the standard OpenTelemetry variables
below.

- `OTEL_EXPORTER_OTLP_ENDPOINT`: OTLP/HTTP endpoint for trace export.
  - Example: `http://localhost:4318`
- `OTEL_SERVICE_NAME`: Override the reported service name.
  - Default: `agentbridge`, for every agentbridge command.
- `SHADI_OTEL_CONSOLE`: Honoured by other consumers of the shared telemetry
  crate; agentbridge ignores it, because its console output follows
  `RUST_LOG`.
- `SHADI_OTEL_FILE`: Write JSON trace logs to a local file (one JSON object per line).

## Local Collector Setup

Run a local OpenTelemetry Collector and point agentbridge at it.

Example `otelcol.yaml`:

```yaml
receivers:
  otlp:
    protocols:
      http:

exporters:
  logging:

service:
  pipelines:
    traces:
      receivers: [otlp]
      exporters: [logging]
```

Run the collector:

```bash
otelcol --config otelcol.yaml
```

Then set the endpoint and run a command:

```bash
export OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4318
agentbridge list --local
```

## Local Trace Files

To write trace records directly to disk, set `SHADI_OTEL_FILE`:

```bash
export SHADI_OTEL_FILE=./traces.jsonl
agentbridge list --local
```

Each line is one JSON object. [shadi](https://github.com/agntcy/shadi)
documents a `trace` command for reading such a file.

## Notes

- When `OTEL_EXPORTER_OTLP_ENDPOINT` is unset and `SHADI_OTEL_CONSOLE` is not enabled,
  tracing is a no-op.
- agentbridge exports spans at `info` and above, whatever `RUST_LOG` says; its console
  output keeps `RUST_LOG`, `warn` by default.
- Service naming is standardised under the `service.namespace=shadi` resource
  attribute, so spans from the three repositories still correlate. The prefix
  predates the split; renaming is
  [agntcy/shadi#481](https://github.com/agntcy/shadi/issues/481).

## Next steps

- [CLI Reference](cli.md) — the commands that emit these spans.
- [AgentBridge in depth](agentbridge.md) — what the listeners do.
