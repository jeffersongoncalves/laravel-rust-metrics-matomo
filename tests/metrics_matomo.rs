use laravel::config::Env;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel_rust_metrics_matomo::{Matomo, MatomoError, MatomoSettings, ReportQuery, period};
use serde_json::json;

fn matomo() -> Matomo {
    Matomo::new(MatomoSettings {
        api_token: "token".into(),
        site_id: 3,
        base_url: "https://stats.acme.io/".into(),
        ..MatomoSettings::default()
    })
}

fn app() -> Application {
    Application::configure()
        .replace_env(Env::default())
        .create()
}

#[test]
fn builds_the_report_params() {
    let query = ReportQuery::new("Actions", "getPageUrls")
        .date_range("2026-01-01", "2026-01-31")
        .limit(5)
        .sort_by("nb_visits", "desc")
        .flat()
        .show_columns(&["nb_visits", "nb_hits"]);
    assert_eq!(query.method(), "Actions.getPageUrls");
    let params = query.to_params(3);
    let get = |key: &str| {
        params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(get("idSite"), Some("3"));
    assert_eq!(get("period"), Some("range"));
    assert_eq!(get("date"), Some("2026-01-01,2026-01-31"));
    assert_eq!(get("filter_limit"), Some("5"));
    assert_eq!(get("filter_sort_order"), Some("desc"));
    assert_eq!(get("flat"), Some("1"));
    assert_eq!(get("showColumns"), Some("nb_visits,nb_hits"));
}

#[tokio::test]
async fn parses_summary_rows_and_counters() {
    app()
        .scope(async || {
            let _http = client::fake().with(
                "*",
                json!({"nb_visits": 10, "nb_uniq_visitors": "8", "bounce_rate": "45%", "avg_time_on_site": 61}),
            );
            let summary = matomo()
                .visits_summary(period::MONTH, "today", None)
                .await
                .unwrap();
            assert_eq!(summary.nb_visits, 10);
            assert_eq!(summary.nb_uniq_visitors, 8);
            assert!((summary.bounce_rate - 45.0).abs() < f64::EPSILON);

            let http = client::fake().with(
                "*",
                json!([{"label": "/blog", "nb_visits": 3, "nb_hits": 7}]),
            );
            let rows = matomo()
                .page_urls(period::DAY, "today", Some(10), None)
                .await
                .unwrap();
            assert_eq!(rows[0].label, "/blog");
            assert_eq!(rows[0].nb_visits, 3);
            assert_eq!(rows[0].extra["nb_hits"], 7);
            let url = http.sent()[0].url().to_string();
            assert!(url.starts_with("https://stats.acme.io/index.php?module=API&method=Actions.getPageUrls"));
            assert!(url.contains("token_auth=token"));
            assert!(url.contains("idSite=3"));
            assert!(url.contains("filter_limit=10"));

            let _http = client::fake().with(
                "*",
                json!([{"visits": 4, "actions": "9", "visitors": 2, "visitsConverted": 1}]),
            );
            let counters = matomo().live_counters(30, None).await.unwrap();
            assert_eq!(counters.actions, 9);
            assert_eq!(counters.visits_converted, 1);
        })
        .await;
}

#[tokio::test]
async fn reports_errors() {
    app()
        .scope(async || {
            let _http =
                client::fake().with("*", json!({"result": "error", "message": "Unknown method"}));
            let error = matomo()
                .report(&ReportQuery::new("Foo", "bar"))
                .await
                .unwrap_err();
            assert_eq!(error.to_string(), "Matomo API error: Unknown method");

            let _http = client::fake().with("*", client::response().status(401).json(json!({})));
            assert!(matches!(
                matomo().goals(period::DAY, "today", None).await,
                Err(MatomoError::InvalidToken)
            ));

            assert!(matches!(
                Matomo::default().goals(period::DAY, "today", None).await,
                Err(MatomoError::MissingToken)
            ));
        })
        .await;
}
