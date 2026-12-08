//! Matomo Reporting API client for Laravel for Rust, with its credentials stored in the
//! database: visits summary, actions, referrers, locations, devices, events, goals and live data.

use std::fmt;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::http::client::{self, PendingRequest};
use laravel_rust_settings::Settings;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Report periods (`Period` enum of the PHP package).
pub mod period {
    pub const DAY: &str = "day";
    pub const WEEK: &str = "week";
    pub const MONTH: &str = "month";
    pub const YEAR: &str = "year";
    pub const RANGE: &str = "range";
}

/// The `metrics-matomo` settings group. Empty strings fall back to the `MATOMO_*` env vars
/// read by [`MetricsMatomoServiceProvider`] (the PHP migration seeds them from there).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatomoSettings {
    /// `MATOMO_API_TOKEN`.
    pub api_token: String,
    /// Default site. `MATOMO_SITE_ID`, default `1`.
    pub site_id: i64,
    /// Your Matomo URL. `MATOMO_BASE_URL`.
    pub base_url: String,
    /// `MATOMO_TIMEZONE`, default `UTC`.
    pub timezone: String,
}

impl Default for MatomoSettings {
    fn default() -> Self {
        Self {
            api_token: String::new(),
            site_id: 1,
            base_url: String::new(),
            timezone: "UTC".into(),
        }
    }
}

impl Settings for MatomoSettings {
    const GROUP: &'static str = "metrics-matomo";
}

/// A failed call.
#[derive(Debug)]
pub enum MatomoError {
    MissingToken,
    MissingBaseUrl,
    /// HTTP 401.
    InvalidToken,
    /// HTTP 429.
    RateLimited,
    /// Non-2xx response.
    Response {
        status: u16,
        body: String,
    },
    /// `{"result": "error", "message": ...}`.
    Api(String),
    Http(client::Error),
}

impl fmt::Display for MatomoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingToken => f.write_str(
                "Matomo API token is not configured. Set MATOMO_API_TOKEN or the api_token setting.",
            ),
            Self::MissingBaseUrl => f.write_str(
                "Matomo base URL is not configured. Set MATOMO_BASE_URL or the base_url setting.",
            ),
            Self::InvalidToken => f.write_str("The provided Matomo API token is invalid."),
            Self::RateLimited => f.write_str("Matomo API rate limit exceeded. Try again later."),
            Self::Response { status, body } => write!(f, "Matomo API error ({status}): {body}"),
            Self::Api(message) => write!(f, "Matomo API error: {message}"),
            Self::Http(error) => write!(f, "Matomo request failed: {error}"),
        }
    }
}

impl std::error::Error for MatomoError {}

pub type Result<T> = std::result::Result<T, MatomoError>;

fn int(data: &Value, key: &str) -> i64 {
    match &data[key] {
        Value::Number(n) => n
            .as_i64()
            .unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i64),
        Value::String(s) => s.parse::<f64>().unwrap_or(0.0) as i64,
        _ => 0,
    }
}

fn float(data: &Value, key: &str) -> f64 {
    match &data[key] {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim_end_matches('%').parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// `VisitsSummary.get`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VisitSummary {
    pub nb_visits: i64,
    pub nb_uniq_visitors: i64,
    pub nb_actions: i64,
    pub nb_users: i64,
    pub bounce_count: i64,
    /// Percentage, `"45%"` parsed to `45.0`.
    pub bounce_rate: f64,
    pub sum_visit_length: i64,
    pub max_actions: i64,
    pub nb_actions_per_visit: f64,
    pub avg_time_on_site: f64,
}

impl VisitSummary {
    #[must_use]
    pub fn from_value(data: &Value) -> Self {
        Self {
            nb_visits: int(data, "nb_visits"),
            nb_uniq_visitors: int(data, "nb_uniq_visitors"),
            nb_actions: int(data, "nb_actions"),
            nb_users: int(data, "nb_users"),
            bounce_count: int(data, "bounce_count"),
            bounce_rate: float(data, "bounce_rate"),
            sum_visit_length: int(data, "sum_visit_length"),
            max_actions: int(data, "max_actions"),
            nb_actions_per_visit: float(data, "nb_actions_per_visit"),
            avg_time_on_site: float(data, "avg_time_on_site"),
        }
    }
}

/// A report row; the other columns are kept in `extra`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReportRow {
    pub label: String,
    pub nb_visits: i64,
    pub nb_uniq_visitors: i64,
    pub nb_actions: i64,
    pub extra: Map<String, Value>,
}

impl ReportRow {
    #[must_use]
    pub fn from_value(data: &Value) -> Self {
        let mut extra = data.as_object().cloned().unwrap_or_default();
        for key in ["label", "nb_visits", "nb_uniq_visitors", "nb_actions"] {
            extra.remove(key);
        }
        Self {
            label: match &data["label"] {
                Value::String(label) => label.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            },
            nb_visits: int(data, "nb_visits"),
            nb_uniq_visitors: int(data, "nb_uniq_visitors"),
            nb_actions: int(data, "nb_actions"),
            extra,
        }
    }
}

/// `Live.getCounters`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveCounter {
    pub visits: i64,
    pub actions: i64,
    pub visitors: i64,
    pub visits_converted: i64,
}

/// Any Reporting API call.
#[derive(Debug, Clone)]
pub struct ReportQuery {
    method: String,
    site_id: Option<i64>,
    period: String,
    date: String,
    params: Vec<(String, String)>,
}

impl ReportQuery {
    /// `ReportQuery::new("Actions", "getPageUrls")`.
    #[must_use]
    pub fn new(module: &str, method: &str) -> Self {
        Self {
            method: format!("{module}.{method}"),
            site_id: None,
            period: period::DAY.into(),
            date: "today".into(),
            params: Vec::new(),
        }
    }

    #[must_use]
    pub fn site(mut self, site_id: i64) -> Self {
        self.site_id = Some(site_id);
        self
    }

    /// See [`period`].
    #[must_use]
    pub fn period(mut self, period: &str) -> Self {
        self.period = period.into();
        self
    }

    /// `today`, `yesterday`, `last7` or `Y-m-d`.
    #[must_use]
    pub fn date(mut self, date: &str) -> Self {
        self.date = date.into();
        self
    }

    /// Range period from `from` to `to` (`Y-m-d`).
    #[must_use]
    pub fn date_range(mut self, from: &str, to: &str) -> Self {
        self.period = period::RANGE.into();
        self.date = format!("{from},{to}");
        self
    }

    /// Any extra parameter.
    #[must_use]
    pub fn param(mut self, key: &str, value: impl ToString) -> Self {
        self.params.retain(|(k, _)| k != key);
        self.params.push((key.into(), value.to_string()));
        self
    }

    #[must_use]
    pub fn segment(self, segment: &str) -> Self {
        self.param("segment", segment)
    }

    #[must_use]
    pub fn limit(self, limit: u32) -> Self {
        self.param("filter_limit", limit)
    }

    #[must_use]
    pub fn sort_by(self, column: &str, order: &str) -> Self {
        self.param("filter_sort_column", column)
            .param("filter_sort_order", order)
    }

    #[must_use]
    pub fn language(self, language: &str) -> Self {
        self.param("language", language)
    }

    #[must_use]
    pub fn expanded(self) -> Self {
        self.param("expanded", 1)
    }

    #[must_use]
    pub fn flat(self) -> Self {
        self.param("flat", 1)
    }

    #[must_use]
    pub fn label(self, label: &str) -> Self {
        self.param("label", label)
    }

    #[must_use]
    pub fn show_columns(self, columns: &[&str]) -> Self {
        self.param("showColumns", columns.join(","))
    }

    #[must_use]
    pub fn hide_columns(self, columns: &[&str]) -> Self {
        self.param("hideColumns", columns.join(","))
    }

    /// The API method, e.g. `Actions.getPageUrls`.
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }

    /// The query parameters, with the default site when none was set.
    #[must_use]
    pub fn to_params(&self, default_site: i64) -> Vec<(String, String)> {
        let mut params = vec![
            (
                "idSite".into(),
                self.site_id.unwrap_or(default_site).to_string(),
            ),
            ("period".into(), self.period.clone()),
            ("date".into(), self.date.clone()),
        ];
        params.extend(self.params.iter().cloned());
        params
    }
}

/// Matomo Reporting API client.
#[derive(Debug, Clone, Default)]
pub struct Matomo {
    settings: MatomoSettings,
}

macro_rules! reports {
    ($($(#[$doc:meta])* $name:ident => $module:literal . $method:literal;)*) => {
        $(
            $(#[$doc])*
            ///
            /// # Errors
            ///
            /// See [`MatomoError`].
            pub async fn $name(
                &self,
                period: &str,
                date: &str,
                limit: Option<u32>,
                site_id: Option<i64>,
            ) -> Result<Vec<ReportRow>> {
                self.rows($module, $method, period, date, limit, site_id).await
            }
        )*
    };
}

#[allow(clippy::missing_errors_doc)]
impl Matomo {
    #[must_use]
    pub fn new(settings: MatomoSettings) -> Self {
        Self { settings }
    }

    /// A client from the stored settings, empty strings filled from the `MATOMO_*` env vars.
    ///
    /// # Errors
    ///
    /// When the settings can't be read.
    pub async fn from_settings() -> laravel::Result<Self> {
        let mut settings = laravel_rust_settings::get::<MatomoSettings>().await?;
        if let Some(env) = laravel::config::config().get::<MatomoSettings>() {
            for (value, fallback) in [
                (&mut settings.api_token, &env.api_token),
                (&mut settings.base_url, &env.base_url),
                (&mut settings.timezone, &env.timezone),
            ] {
                if value.is_empty() {
                    value.clone_from(fallback);
                }
            }
        }
        Ok(Self::new(settings))
    }

    #[must_use]
    pub fn settings(&self) -> &MatomoSettings {
        &self.settings
    }

    /// Raw call to `index.php?module=API&method=...&format=json`.
    pub async fn request(&self, method: &str, params: Vec<(String, String)>) -> Result<Value> {
        if self.settings.api_token.is_empty() {
            return Err(MatomoError::MissingToken);
        }
        if self.settings.base_url.is_empty() {
            return Err(MatomoError::MissingBaseUrl);
        }
        let mut query: Vec<(String, String)> = vec![
            ("module".into(), "API".into()),
            ("method".into(), method.into()),
            ("format".into(), "json".into()),
            ("token_auth".into(), self.settings.api_token.clone()),
        ];
        for (key, value) in params {
            query.retain(|(k, _)| *k != key);
            query.push((key, value));
        }
        let url = format!("{}/index.php", self.settings.base_url.trim_end_matches('/'));
        let response = PendingRequest::new()
            .accept_json()
            .get(url)
            .query(query)
            .send()
            .await
            .map_err(MatomoError::Http)?;
        match response.status().as_u16() {
            401 => return Err(MatomoError::InvalidToken),
            429 => return Err(MatomoError::RateLimited),
            status if response.failed() => {
                return Err(MatomoError::Response {
                    status,
                    body: response.text().into_owned(),
                });
            }
            _ => {}
        }
        let data: Value = response.json().unwrap_or(Value::Null);
        if data["result"] == "error" {
            return Err(MatomoError::Api(
                data["message"]
                    .as_str()
                    .unwrap_or("Unknown API error")
                    .to_owned(),
            ));
        }
        Ok(data)
    }

    fn base(&self, period: &str, date: &str, site_id: Option<i64>) -> Vec<(String, String)> {
        vec![
            (
                "idSite".into(),
                site_id.unwrap_or(self.settings.site_id).to_string(),
            ),
            ("period".into(), period.into()),
            ("date".into(), date.into()),
        ]
    }

    async fn rows(
        &self,
        module: &str,
        method: &str,
        period: &str,
        date: &str,
        limit: Option<u32>,
        site_id: Option<i64>,
    ) -> Result<Vec<ReportRow>> {
        let mut params = self.base(period, date, site_id);
        params.extend(limit.map(|limit| ("filter_limit".into(), limit.to_string())));
        let data = self.request(&format!("{module}.{method}"), params).await?;
        Ok(match data {
            Value::Array(items) => items.iter().map(ReportRow::from_value).collect(),
            Value::Object(items) => items.values().map(ReportRow::from_value).collect(),
            _ => Vec::new(),
        })
    }

    /// `VisitsSummary.get`.
    pub async fn visits_summary(
        &self,
        period: &str,
        date: &str,
        site_id: Option<i64>,
    ) -> Result<VisitSummary> {
        let data = self
            .request("VisitsSummary.get", self.base(period, date, site_id))
            .await?;
        Ok(VisitSummary::from_value(&data))
    }

    reports! {
        /// `Actions.getPageUrls`.
        page_urls => "Actions"."getPageUrls";
        /// `Actions.getPageTitles`.
        page_titles => "Actions"."getPageTitles";
        /// `Actions.getEntryPageUrls`.
        entry_pages => "Actions"."getEntryPageUrls";
        /// `Actions.getExitPageUrls`.
        exit_pages => "Actions"."getExitPageUrls";
        /// `Actions.getDownloads`.
        downloads => "Actions"."getDownloads";
        /// `Actions.getOutlinks`.
        outlinks => "Actions"."getOutlinks";
        /// `Actions.getSiteSearchKeywords`.
        site_search_keywords => "Actions"."getSiteSearchKeywords";
        /// `Referrers.getReferrerType`.
        referrer_types => "Referrers"."getReferrerType";
        /// `Referrers.getSearchEngines`.
        search_engines => "Referrers"."getSearchEngines";
        /// `Referrers.getKeywords`.
        keywords => "Referrers"."getKeywords";
        /// `Referrers.getWebsites`.
        websites => "Referrers"."getWebsites";
        /// `Referrers.getSocials`.
        socials => "Referrers"."getSocials";
        /// `Referrers.getCampaigns`.
        campaigns => "Referrers"."getCampaigns";
        /// `UserCountry.getCountry`.
        countries => "UserCountry"."getCountry";
        /// `UserCountry.getCity`.
        cities => "UserCountry"."getCity";
        /// `UserCountry.getRegion`.
        regions => "UserCountry"."getRegion";
        /// `UserCountry.getContinent`.
        continents => "UserCountry"."getContinent";
        /// `DevicesDetection.getType`.
        device_types => "DevicesDetection"."getType";
        /// `DevicesDetection.getBrowsers`.
        browsers => "DevicesDetection"."getBrowsers";
        /// `DevicesDetection.getOsFamilies`.
        os_families => "DevicesDetection"."getOsFamilies";
        /// `Resolution.getResolution`.
        resolutions => "Resolution"."getResolution";
        /// `Events.getCategory`.
        event_categories => "Events"."getCategory";
        /// `Events.getAction`.
        event_actions => "Events"."getAction";
        /// `Events.getName`.
        event_names => "Events"."getName";
    }

    /// `Goals.get` (raw).
    pub async fn goals(&self, period: &str, date: &str, site_id: Option<i64>) -> Result<Value> {
        self.request("Goals.get", self.base(period, date, site_id))
            .await
    }

    /// `Goals.get` for one goal (raw).
    pub async fn goal(
        &self,
        goal_id: i64,
        period: &str,
        date: &str,
        site_id: Option<i64>,
    ) -> Result<Value> {
        let mut params = self.base(period, date, site_id);
        params.push(("idGoal".into(), goal_id.to_string()));
        self.request("Goals.get", params).await
    }

    /// `Live.getCounters`.
    pub async fn live_counters(
        &self,
        last_minutes: u32,
        site_id: Option<i64>,
    ) -> Result<LiveCounter> {
        let params = vec![
            (
                "idSite".into(),
                site_id.unwrap_or(self.settings.site_id).to_string(),
            ),
            ("lastMinutes".into(), last_minutes.to_string()),
        ];
        let data = self.request("Live.getCounters", params).await?;
        let row = &data[0];
        Ok(LiveCounter {
            visits: int(row, "visits"),
            actions: int(row, "actions"),
            visitors: int(row, "visitors"),
            visits_converted: int(row, "visitsConverted"),
        })
    }

    /// `Live.getLastVisitsDetails` for today.
    pub async fn live_visitors(&self, count: u32, site_id: Option<i64>) -> Result<Vec<Value>> {
        let mut params = self.base(period::DAY, "today", site_id);
        params.push(("filter_limit".into(), count.to_string()));
        Ok(
            match self.request("Live.getLastVisitsDetails", params).await? {
                Value::Array(items) => items,
                Value::Object(items) => items.into_iter().map(|(_, v)| v).collect(),
                _ => Vec::new(),
            },
        )
    }

    /// A new [`ReportQuery`].
    #[must_use]
    pub fn query(&self, module: &str, method: &str) -> ReportQuery {
        ReportQuery::new(module, method)
    }

    /// Run a [`ReportQuery`] (raw).
    pub async fn report(&self, query: &ReportQuery) -> Result<Value> {
        self.request(query.method(), query.to_params(self.settings.site_id))
            .await
    }
}

/// Reads the `MATOMO_*` env vars as the fallback for empty settings.
pub struct MetricsMatomoServiceProvider;

impl ServiceProvider for MetricsMatomoServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        let defaults = MatomoSettings::default();
        config.set(MatomoSettings {
            api_token: env.get("MATOMO_API_TOKEN").unwrap_or_default(),
            site_id: env
                .get("MATOMO_SITE_ID")
                .and_then(|id: String| id.parse().ok())
                .unwrap_or(defaults.site_id),
            base_url: env.get("MATOMO_BASE_URL").unwrap_or_default(),
            timezone: env.get("MATOMO_TIMEZONE").unwrap_or(defaults.timezone),
        });
    }

    fn register(&self, _app: &mut Registrar) {}
}
