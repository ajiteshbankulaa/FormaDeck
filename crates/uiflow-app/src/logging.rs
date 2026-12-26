//! Minimal stderr tracing subscriber (no extra dependencies).
//!
//! `uiflowd` logs to stderr, which `uiflow daemon start` redirects to
//! `<uiflow_home>/state/uiflowd.log`. `RUST_LOG` accepts `off`, `error`,
//! `warn`, `info` (default), `debug`, or `trace`.

use std::fmt::Write as _;

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

struct StderrSubscriber {
    min_level: LevelFilter,
}

#[derive(Default)]
struct LineVisitor {
    message: String,
    fields: Vec<(String, String)>,
}

impl Visit for LineVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let rendered = format!("{value:?}");
        if field.name() == "message" {
            self.message = rendered;
        } else {
            self.fields.push((field.name().to_string(), rendered));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_string();
        } else {
            self.fields
                .push((field.name().to_string(), value.to_string()));
        }
    }
}

impl Subscriber for StderrSubscriber {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        *metadata.level() <= self.min_level
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(self.min_level)
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        if !self.enabled(event.metadata()) {
            return;
        }
        let mut visitor = LineVisitor::default();
        event.record(&mut visitor);
        let mut line = format!(
            "{} {}",
            event.metadata().level().as_str().to_ascii_lowercase(),
            visitor.message
        );
        for (key, value) in visitor.fields {
            let _ = write!(line, " {key}={value}");
        }
        eprintln!("{line}");
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

fn level_from_env() -> LevelFilter {
    match std::env::var("RUST_LOG")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "off" => LevelFilter::OFF,
        "error" => LevelFilter::ERROR,
        "warn" | "warning" => LevelFilter::WARN,
        "debug" => LevelFilter::DEBUG,
        "trace" => LevelFilter::TRACE,
        _ => LevelFilter::INFO,
    }
}

/// Install the stderr subscriber as the global default (idempotent).
pub fn init_stderr_logging() {
    let subscriber = StderrSubscriber {
        min_level: level_from_env(),
    };
    let _ = tracing::subscriber::set_global_default(subscriber);
}
