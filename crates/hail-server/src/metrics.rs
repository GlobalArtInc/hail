use prometheus::{
    Encoder, HistogramOpts, HistogramVec, IntCounterVec, IntGauge, IntGaugeVec, Opts, Registry,
    TextEncoder,
};
use sqlx::PgPool;

pub struct Metrics {
    registry: Registry,
    requests: IntCounterVec,
    duration: HistogramVec,
    pool_connections: IntGaugeVec,
    dev_mode: IntGauge,
}

impl Metrics {
    pub fn new() -> Result<Metrics, prometheus::Error> {
        let registry = Registry::new();
        let requests = IntCounterVec::new(
            Opts::new(
                "hail_http_requests_total",
                "HTTP requests by route and status code",
            ),
            &["route", "code"],
        )?;
        let duration = HistogramVec::new(
            HistogramOpts::new(
                "hail_http_request_duration_seconds",
                "HTTP request duration by route",
            ),
            &["route"],
        )?;
        let pool_connections = IntGaugeVec::new(
            Opts::new(
                "hail_db_pool_connections",
                "Database pool connections by state",
            ),
            &["state"],
        )?;
        registry.register(Box::new(requests.clone()))?;
        registry.register(Box::new(duration.clone()))?;
        let dev_mode = IntGauge::new(
            "hail_dev_mode",
            "1 while the server runs in development mode, 0 otherwise",
        )?;
        registry.register(Box::new(pool_connections.clone()))?;
        registry.register(Box::new(dev_mode.clone()))?;
        Ok(Metrics {
            registry,
            requests,
            duration,
            pool_connections,
            dev_mode,
        })
    }

    pub fn set_dev_mode(&self, on: bool) {
        self.dev_mode.set(i64::from(on));
    }

    pub fn observe_request(&self, route: &str, code: u16, seconds: f64) {
        self.requests
            .with_label_values(&[route, &code.to_string()])
            .inc();
        self.duration.with_label_values(&[route]).observe(seconds);
    }

    pub fn render(&self, pool: &PgPool) -> Result<Vec<u8>, prometheus::Error> {
        let total = i64::from(pool.size());
        let idle = i64::try_from(pool.num_idle()).unwrap_or(i64::MAX);
        self.pool_connections
            .with_label_values(&["total"])
            .set(total);
        self.pool_connections.with_label_values(&["idle"]).set(idle);
        self.pool_connections
            .with_label_values(&["in_use"])
            .set((total - idle).max(0));

        let mut buffer = Vec::new();
        TextEncoder::new().encode(&self.registry.gather(), &mut buffer)?;
        Ok(buffer)
    }

    pub fn content_type() -> String {
        TextEncoder::new().format_type().to_owned()
    }
}
