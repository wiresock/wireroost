//! What watches the server from outside: `GET /health`, which needs no
//! token, and `GET /metrics` for an owner, when the configuration has it.

use super::*;
use crate::db::{Disk, Gauges};
use std::sync::atomic::AtomicU64;

/// How long the database may take to answer `GET /health`. Shorter than what
/// `wireroost health` and the `HEALTHCHECK` of the container image wait for.
const HEALTH_LIMIT: Duration = Duration::from_secs(3);

/// How long an answer of `GET /health` is given again. Anyone may ask, and
/// the database has one thread: it gets one such question at a time and one
/// a second at most, however many ask and for how long.
const HEALTH_KEPT: Duration = Duration::from_secs(1);

/// What `GET /health` found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Health {
    pub(super) answers: bool,
    pub(super) disk: Disk,
}

/// Held while the database is asked.
#[derive(Default)]
pub(super) struct HealthCheck(tokio::sync::Mutex<Checked>);

#[derive(Default)]
struct Checked {
    /// The last answer and when it was found.
    last: Option<(Instant, Health)>,
    /// A question that the database did not answer in time. It cannot be taken
    /// back, so the next check waits for this one and does not put another
    /// behind it: a stuck database would collect them for as long as somebody
    /// asks, and nobody would be there to read the answers.
    asked: Option<tokio::task::JoinHandle<Result<Disk, ApiError>>>,
}

impl AppState {
    /// Asks the database and the disk, unless that was done a moment ago. The
    /// database gets `limit` to answer.
    pub(super) async fn health(&self, limit: Duration) -> Health {
        let mut checked = self.health.0.lock().await;
        if let Some((at, health)) = checked.last
            && at.elapsed() < HEALTH_KEPT
        {
            return health;
        }
        let health = self.look_at_health(&mut checked.asked, limit).await;
        checked.last = Some((Instant::now(), health));
        health
    }

    async fn look_at_health(
        &self,
        asked: &mut Option<tokio::task::JoinHandle<Result<Disk, ApiError>>>,
        limit: Duration,
    ) -> Health {
        // One that was answered since then tells how it was at that time.
        let mut question = match asked.take() {
            Some(question) if !question.is_finished() => question,
            _ => {
                let (db, storage) = (self.db.clone(), self.storage.clone());
                tokio::spawn(async move {
                    db.call(move |conn| {
                        db::answers(conn)?;
                        Ok(storage.space(conn)?.disk_state())
                    })
                    .await
                })
            }
        };
        match tokio::time::timeout(limit, &mut question).await {
            Ok(Ok(Ok(disk))) => Health {
                answers: true,
                disk,
            },
            // The database thread has said in the log what is wrong.
            Ok(_) => self.unhealthy(),
            Err(_) => {
                tracing::error!("the database did not answer a health check in time");
                *asked = Some(question);
                self.unhealthy()
            }
        }
    }

    fn unhealthy(&self) -> Health {
        Health {
            answers: false,
            disk: self.storage.disk_state_alone(),
        }
    }
}

/// `GET /health`: whether the server works, for a monitor. Without a token,
/// so it says nothing that an outsider may not know: no names, no paths, no
/// counts. `200` when the database answers, `503` when it does not. A disk
/// that is short of space is still `200`: starting the server again, which is
/// what a monitor may do about a failure, would not help.
pub(super) async fn health(
    State(app): State<App>,
    Params(_): Params<NoParams>,
) -> Result<Response, ApiError> {
    // On a task of its own: a client that leaves must not take back a
    // question the database thread already has, and then ask it again.
    let asked = app.clone();
    let health = tokio::spawn(async move { asked.health(HEALTH_LIMIT).await })
        .await
        .map_err(|_| ApiError::unavailable("could not check the server, try again later"))?;
    let (status, word) = if health.answers {
        (StatusCode::OK, "ok")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable")
    };
    let body = json!({
        "status": word,
        "version": env!("CARGO_PKG_VERSION"),
        "schema": app.db.identity().schema_version,
        "disk": health.disk.word(),
    });
    Ok(json_response(status, body.to_string()))
}

/// The classes of response codes that are counted.
const CLASSES: [&str; 4] = ["2xx", "3xx", "4xx", "5xx"];

/// What is counted from the start of the server on, whether `/metrics` is
/// switched on or not.
pub(super) struct Counters {
    started: Instant,
    messages: AtomicU64,
    acks: AtomicU64,
    responses: [AtomicU64; CLASSES.len()],
}

impl Counters {
    pub(super) fn new() -> Counters {
        Counters {
            started: Instant::now(),
            messages: AtomicU64::new(0),
            acks: AtomicU64::new(0),
            responses: Default::default(),
        }
    }

    /// A new message was stored, and with it an acknowledgement when it had
    /// one. Called, like `acknowledged`, on the database thread after the
    /// commit: a client that does not wait for the answer counts too.
    pub(super) fn sent(&self, with_ack: bool) {
        self.messages.fetch_add(1, Ordering::Relaxed);
        if with_ack {
            self.acknowledged();
        }
    }

    pub(super) fn acknowledged(&self) {
        self.acks.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn answered(&self, status: StatusCode) {
        let class = usize::from(status.as_u16() / 100);
        if let Some(count) = class.checked_sub(2).and_then(|i| self.responses.get(i)) {
            count.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The text of `GET /metrics`, one metric after another.
#[derive(Default)]
struct Exposition(String);

impl Exposition {
    /// A metric with its samples: what stands in braces after the name, if
    /// anything, and the value.
    fn metric(&mut self, name: &str, kind: &str, help: &str, samples: &[(&str, u64)]) {
        use std::fmt::Write;
        let product = crate::names::COMMAND;
        let text = &mut self.0;
        // Writing to a string does not fail.
        let _ = writeln!(text, "# HELP {product}_{name} {help}");
        let _ = writeln!(text, "# TYPE {product}_{name} {kind}");
        for (labels, value) in samples {
            let _ = writeln!(text, "{product}_{name}{labels} {value}");
        }
    }

    fn counter(&mut self, name: &str, help: &str, value: u64) {
        self.metric(name, "counter", help, &[("", value)]);
    }

    fn gauge(&mut self, name: &str, help: &str, value: u64) {
        self.metric(name, "gauge", help, &[("", value)]);
    }
}

/// `GET /metrics`: counters and gauges in the text format of Prometheus.
/// Owner only, and there only with `metrics = true` in the configuration.
/// The labels hold no name of a chat or of a participant: the names are
/// nobody's business outside the server, and their number has no bound.
pub(super) async fn metrics(
    State(app): State<App>,
    Caller(me): Caller,
    uri: axum::http::Uri,
) -> Result<Response, ApiError> {
    if !me.owner {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "only the owner can read the metrics",
        ));
    }
    let NoParams {} = query_params(&uri)?;
    let gauges = app.db.call(|conn| Ok(db::gauges(conn)?)).await?;
    let free = crate::util::free_bytes(&app.storage.dir);
    let waits: usize = app
        .waits
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .values()
        .sum();
    let text = exposition(&app, &gauges, free, waits as u64);
    Ok((
        [
            (CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8"),
            (CACHE_CONTROL, "no-store"),
        ],
        text,
    )
        .into_response())
}

fn exposition(app: &AppState, gauges: &Gauges, free: Option<u64>, waits: u64) -> String {
    let counters = &app.counters;
    let read = |count: &AtomicU64| count.load(Ordering::Relaxed);
    let mut out = Exposition::default();
    out.counter(
        "messages_sent_total",
        "Messages stored since the server started; a repeat with the same Idempotency-Key is not one.",
        read(&counters.messages),
    );
    out.counter(
        "acks_total",
        "Acknowledgements recorded since the server started, those that came with a message included.",
        read(&counters.acks),
    );
    out.gauge(
        "open_waits",
        "Long-poll requests (/new and /inbox) that are waiting for a message.",
        waits,
    );
    out.gauge(
        "unanswered_requests",
        &format!(
            "Requests without an answer, among the newest {} requests.",
            db::REQUESTS_BUDGET
        ),
        gauges.unanswered_requests,
    );
    out.gauge(
        "database_size_bytes",
        "Size of the database file, without its write-ahead log.",
        gauges.database_bytes,
    );
    out.gauge(
        "attachments_size_bytes",
        "Size of all files of messages together.",
        gauges.attachment_bytes,
    );
    out.gauge(
        "attachments_limit_bytes",
        "What all files of messages together may take (attachment_total_mb).",
        app.attachments.total,
    );
    // Left out when the file system does not tell: 0 would be an alarm.
    if let Some(free) = free {
        out.gauge(
            "disk_free_bytes",
            "Free space on the disk that holds the database.",
            free,
        );
    }
    let labels = CLASSES.map(|class| format!("{{class=\"{class}\"}}"));
    let samples: Vec<(&str, u64)> = labels
        .iter()
        .zip(&counters.responses)
        .map(|(label, count)| (label.as_str(), read(count)))
        .collect();
    out.metric(
        "http_responses_total",
        "counter",
        "HTTP responses since the server started, by class of the status code.",
        &samples,
    );
    out.gauge(
        "uptime_seconds",
        "Seconds since the server started.",
        counters.started.elapsed().as_secs(),
    );
    out.0
}
