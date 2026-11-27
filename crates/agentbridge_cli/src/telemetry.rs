// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use opentelemetry::trace::TracerProvider;
use opentelemetry::KeyValue;
use opentelemetry_otlp::WithExportConfig;
use opentelemetry_sdk::{trace, Resource};
use tracing::Subscriber;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::Layer;

static PROVIDER: OnceLock<trace::SdkTracerProvider> = OnceLock::new();
static FILE_GUARD: OnceLock<tracing_appender::non_blocking::WorkerGuard> = OnceLock::new();

/// The trace layers apart from console output: OTLP export when `OTEL_EXPORTER_OTLP_ENDPOINT` is set,
/// and the JSON trace file when `AGENTBRIDGE_OTEL_FILE` is. `None` when neither is.
///
/// Call this once per process, and [`shutdown`] on the way out.
pub fn layers<S>(service_name: &str) -> Option<Box<dyn Layer<S> + Send + Sync>>
where
    S: Subscriber + for<'span> LookupSpan<'span> + Send + Sync,
{
    export_layers(&load_config(service_name))
}

fn export_layers<S>(config: &TelemetryConfig) -> Option<Box<dyn Layer<S> + Send + Sync>>
where
    S: Subscriber + for<'span> LookupSpan<'span> + Send + Sync,
{
    let resource = Resource::builder()
        .with_attributes([
            KeyValue::new("service.name", config.service_name.clone()),
            KeyValue::new("service.namespace", "agentbridge"),
            KeyValue::new("service.version", env!("CARGO_PKG_VERSION")),
            KeyValue::new("telemetry.sdk.language", "rust"),
        ])
        .build();

    let otel_layer = if !config.otlp_endpoint.is_empty() {
        build_provider(&config.otlp_endpoint, resource).map(|provider| {
            let _ = PROVIDER.set(provider);
            let tracer = PROVIDER
                .get()
                .expect("telemetry provider")
                .tracer("agentbridge.telemetry");
            tracing_opentelemetry::layer().with_tracer(tracer)
        })
    } else {
        None
    };

    let file_layer = config.file_path.as_ref().and_then(|path| {
        let (dir, file_name) = resolve_trace_path(path)?;
        if std::fs::create_dir_all(&dir).is_err() {
            return None;
        }

        let appender = tracing_appender::rolling::never(dir, file_name);
        let (non_blocking, guard) = tracing_appender::non_blocking(appender);
        let _ = FILE_GUARD.set(guard);

        Some(
            tracing_subscriber::fmt::layer()
                .json()
                .with_current_span(true)
                .with_span_list(true)
                .with_ansi(false)
                .with_writer(non_blocking),
        )
    });

    if otel_layer.is_none() && file_layer.is_none() {
        return None;
    }
    Some(Box::new(Layer::and_then(otel_layer, file_layer)))
}

/// OTEL_EXPORTER_OTLP_ENDPOINT is a base URL per the OpenTelemetry spec, and
/// 0.24 appended the signal path itself. 0.32 takes the full URL, so a base
/// endpoint has to be completed here or spans go nowhere.
/// Build the OTLP provider for an endpoint.
///
/// Batched, not simple: export runs on its own thread, so it neither needs a
/// reactor at startup nor blocks inside one when a span ends in async code.
/// Nothing here touches the network — that starts when spans are exported.
fn build_provider(endpoint: &str, resource: Resource) -> Option<trace::SdkTracerProvider> {
    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .with_endpoint(traces_endpoint(endpoint))
        .build()
        .ok()?;

    Some(
        trace::SdkTracerProvider::builder()
            .with_batch_exporter(exporter)
            .with_resource(resource)
            .build(),
    )
}

/// Flush and stop the exporter.
///
/// Batched export means spans still in the queue are lost if the process just
/// exits, so anything that installs [`layers`] should call this on the way out.
pub fn shutdown() {
    if let Some(provider) = PROVIDER.get() {
        if let Err(err) = provider.shutdown() {
            tracing::debug!(%err, "telemetry shutdown failed");
        }
    }
}

fn traces_endpoint(endpoint: &str) -> String {
    let trimmed = endpoint.trim_end_matches('/');
    if trimmed.ends_with("/v1/traces") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/v1/traces")
    }
}

fn normalize_file_path(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn resolve_trace_path(path: &str) -> Option<(PathBuf, String)> {
    let trace_path = Path::new(path);
    let dir = trace_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let file_name = trace_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("traces.jsonl")
        .to_string();
    Some((dir, file_name))
}

#[derive(Debug, Clone)]
struct TelemetryConfig {
    otlp_endpoint: String,
    file_path: Option<String>,
    service_name: String,
}

fn load_config(default_service_name: &str) -> TelemetryConfig {
    let otlp_endpoint = env::var("OTEL_EXPORTER_OTLP_ENDPOINT").unwrap_or_default();
    let file_path = env::var("AGENTBRIDGE_OTEL_FILE")
        .ok()
        .and_then(|value| normalize_file_path(&value));
    let service_name = resolve_service_name(default_service_name);

    TelemetryConfig {
        otlp_endpoint,
        file_path,
        service_name,
    }
}

fn resolve_service_name(default_service_name: &str) -> String {
    env::var("OTEL_SERVICE_NAME")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| default_service_name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_file_path_trims_and_rejects_empty() {
        assert_eq!(normalize_file_path(""), None);
        assert_eq!(normalize_file_path("   "), None);
        assert_eq!(
            normalize_file_path("/tmp/trace.jsonl"),
            Some("/tmp/trace.jsonl".to_string())
        );
        assert_eq!(
            normalize_file_path("  ./traces.jsonl "),
            Some("./traces.jsonl".to_string())
        );
    }

    #[test]
    fn resolve_trace_path_builds_dir_and_name() {
        let (dir, file) = resolve_trace_path("/tmp/trace.jsonl").expect("path");
        assert_eq!(dir, PathBuf::from("/tmp"));
        assert_eq!(file, "trace.jsonl");
    }

    #[test]
    fn resolve_trace_path_defaults_parent_for_bare_filename() {
        let (dir, file) = resolve_trace_path("trace.jsonl").expect("path");
        assert_eq!(dir, PathBuf::new());
        assert_eq!(file, "trace.jsonl");
    }

    #[test]
    fn load_config_reads_env_vars() {
        let _guard = crate::commands::test_env_lock();
        std::env::set_var("OTEL_EXPORTER_OTLP_ENDPOINT", "http://localhost:4318");
        std::env::set_var("AGENTBRIDGE_OTEL_FILE", "./traces.jsonl");
        std::env::set_var("OTEL_SERVICE_NAME", "agentbridge-test");

        let config = load_config("default");
        assert_eq!(config.otlp_endpoint, "http://localhost:4318");
        assert_eq!(config.file_path, Some("./traces.jsonl".to_string()));
        assert_eq!(config.service_name, "agentbridge-test");

        std::env::remove_var("OTEL_EXPORTER_OTLP_ENDPOINT");
        std::env::remove_var("AGENTBRIDGE_OTEL_FILE");
        std::env::remove_var("OTEL_SERVICE_NAME");
    }

    #[test]
    fn resolve_service_name_defaults() {
        let _guard = crate::commands::test_env_lock();
        std::env::remove_var("OTEL_SERVICE_NAME");
        let name = resolve_service_name("default-service");
        assert_eq!(name, "default-service");
    }

    /// Console output is the caller's own, so only a real sink yields layers.
    #[test]
    fn layers_need_an_export_sink() {
        let _guard = crate::commands::test_env_lock();
        std::env::remove_var("OTEL_EXPORTER_OTLP_ENDPOINT");
        std::env::remove_var("AGENTBRIDGE_OTEL_FILE");
        assert!(layers::<tracing_subscriber::Registry>("svc").is_none());

        std::env::set_var("OTEL_EXPORTER_OTLP_ENDPOINT", "http://127.0.0.1:9");
        assert!(layers::<tracing_subscriber::Registry>("svc").is_some());

        std::env::remove_var("OTEL_EXPORTER_OTLP_ENDPOINT");
    }

    /// A trace file that cannot be written leaves telemetry off rather than
    /// failing startup.
    #[test]
    fn an_unwritable_trace_file_yields_no_layer() {
        let _guard = crate::commands::test_env_lock();
        let name = format!("agentbridge-not-a-dir-{}", std::process::id());
        let not_a_dir = std::env::temp_dir().join(name);
        std::fs::write(&not_a_dir, b"").expect("write placeholder file");
        std::env::remove_var("OTEL_EXPORTER_OTLP_ENDPOINT");
        std::env::set_var("AGENTBRIDGE_OTEL_FILE", not_a_dir.join("traces.jsonl"));

        assert!(layers::<tracing_subscriber::Registry>("svc").is_none());

        std::env::remove_var("AGENTBRIDGE_OTEL_FILE");
        let _ = std::fs::remove_file(&not_a_dir);
    }

    /// A base endpoint has to gain the signal path, or 0.32 exports nowhere.
    #[test]
    fn traces_endpoint_completes_a_base_url() {
        assert_eq!(
            traces_endpoint("http://localhost:4318"),
            "http://localhost:4318/v1/traces"
        );
        assert_eq!(
            traces_endpoint("http://localhost:4318/"),
            "http://localhost:4318/v1/traces"
        );
        // Already complete, including a trailing slash, is left as it is.
        assert_eq!(
            traces_endpoint("http://localhost:4318/v1/traces"),
            "http://localhost:4318/v1/traces"
        );
        assert_eq!(
            traces_endpoint("http://collector.example:4318/v1/traces/"),
            "http://collector.example:4318/v1/traces"
        );
    }

    fn test_resource() -> Resource {
        Resource::builder()
            .with_attributes([KeyValue::new("service.name", "coverage-test")])
            .build()
    }

    /// Building the provider must not need a collector: the exporter only
    /// starts talking to one when spans are exported.
    #[test]
    fn build_provider_succeeds_without_a_collector() {
        let provider = build_provider("http://127.0.0.1:9/", test_resource())
            .expect("provider builds offline");
        let _ = provider.shutdown();
    }

    /// A base endpoint is completed on the way into the exporter, so the same
    /// value that worked before the 0.32 move still works.
    #[test]
    fn build_provider_accepts_a_base_endpoint() {
        let provider =
            build_provider("http://127.0.0.1:9", test_resource()).expect("provider builds");
        let _ = provider.shutdown();
    }

    /// Shutting down before anything was initialised must be a no-op, since
    /// the CLI calls it unconditionally on the way out.
    #[test]
    fn shutdown_without_init_is_harmless() {
        shutdown();
    }
}
