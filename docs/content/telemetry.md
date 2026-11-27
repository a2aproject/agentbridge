# Telemetry

AgentBridge uses OpenTelemetry spans to trace runtime activity.
Telemetry is opt-in and only enabled when an exporter or a trace file is configured.

## Environment Variables

The `agentbridge` CLI reads the variables below.

- `OTEL_EXPORTER_OTLP_ENDPOINT`: OTLP/HTTP endpoint for trace export.
  - Example: `http://localhost:4318`
- `OTEL_SERVICE_NAME`: Override the service name reported by agentbridge.
  - Default: `agentbridge`.
- `AGENTBRIDGE_OTEL_FILE`: Write JSON trace logs to a local file (one JSON object per line).

Console output is separate from trace export and follows `RUST_LOG`.

## Local Collector Setup

You can run a local OpenTelemetry Collector and point AgentBridge to it.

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

Then set the endpoint and launch AgentBridge:

```bash
export OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4318
export OTEL_SERVICE_NAME=agentbridge
agentbridge list --local
```

## Local Trace Files

To write trace logs directly to disk, set `AGENTBRIDGE_OTEL_FILE`:

```bash
export AGENTBRIDGE_OTEL_FILE=.agentbridge/traces.jsonl
agentbridge list --local
```

The file is JSON lines (one JSON object per line), so you can inspect it with `jq`:

```bash
jq -c . .agentbridge/traces.jsonl | head
```

## Notes

- When neither `OTEL_EXPORTER_OTLP_ENDPOINT` nor `AGENTBRIDGE_OTEL_FILE` is set,
  tracing is a no-op.
- agentbridge exports spans at `info` and above, whatever `RUST_LOG` says; its console
  output keeps `RUST_LOG`, `warn` by default.
- Spans carry the resource attribute `service.namespace=agentbridge`.

## Next steps

- See the [CLI README](https://github.com/agntcy/agentbridge/blob/main/crates/agentbridge_cli/README.md)
  for the commands and the full environment variable table.
- See the spans listeners and senders emit under "Tracing" in [AgentBridge](index.md#tracing).
