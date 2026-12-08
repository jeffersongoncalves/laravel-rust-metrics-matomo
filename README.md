![Laravel Rust Metrics Matomo](banners/laravel-rust-metrics-matomo.png)

# Laravel Rust Metrics Matomo

[![Release](https://img.shields.io/github/v/release/jeffersongoncalves/laravel-rust-metrics-matomo?style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-metrics-matomo/releases)
[![Tests](https://img.shields.io/github/actions/workflow/status/jeffersongoncalves/laravel-rust-metrics-matomo/tests.yml?branch=main&label=tests&style=flat-square)](https://github.com/jeffersongoncalves/laravel-rust-metrics-matomo/actions/workflows/tests.yml)
[![License](https://img.shields.io/github/license/jeffersongoncalves/laravel-rust-metrics-matomo?style=flat-square)](LICENSE.md)

[Matomo](https://matomo.org) Reporting API client for [Laravel for Rust](https://laravel.com/rust). Fetch visit summaries, pages, referrers, locations, devices, events, goals and live visitors, or run any Reporting API method. Works with Matomo Cloud and self-hosted Matomo.

The credentials are stored in the database with [laravel-rust-settings](https://github.com/jeffersongoncalves/laravel-rust-settings), in the same rows as the PHP package (group `metrics-matomo`).

Rust port of [jeffersongoncalves/laravel-metrics-matomo](https://github.com/jeffersongoncalves/laravel-metrics-matomo).

> Laravel for Rust is in beta (0.x). This crate follows it and may break with it until 1.0.

> Looking for the tracking code instead? Use [laravel-rust-matomo](https://github.com/jeffersongoncalves/laravel-rust-matomo).

## Installation

```toml
[dependencies]
jeffersongoncalves-laravel-rust-metrics-matomo = "0.1"
jeffersongoncalves-laravel-rust-settings = "0.1"
```

```rust
use laravel_rust_metrics_matomo::MetricsMatomoServiceProvider;
use laravel_rust_settings::SettingsServiceProvider;

providers.add(SettingsServiceProvider);
providers.add(MetricsMatomoServiceProvider);
```

## Configuration

| Setting | Env fallback | Default |
|---|---|---|
| `api_token` | `MATOMO_API_TOKEN` | |
| `site_id` | `MATOMO_SITE_ID` | `1` |
| `base_url` | `MATOMO_BASE_URL` | |
| `timezone` | `MATOMO_TIMEZONE` | `UTC` |

An empty string setting uses its env var, like the PHP settings migration that seeds them from `.env`. Change them with `laravel_rust_settings::save(&MatomoSettings { .. })`.

## Usage

```rust
use laravel_rust_metrics_matomo::{Matomo, period};

let matomo = Matomo::from_settings().await?;

let summary = matomo.visits_summary(period::MONTH, "today", None).await?;
summary.nb_visits; summary.bounce_rate;

let pages = matomo.page_urls(period::DAY, "yesterday", Some(10), None).await?; // Vec<ReportRow>
pages[0].label; pages[0].nb_visits; pages[0].extra["nb_hits"];

let counters = matomo.live_counters(30, None).await?;

// any Reporting API method
let query = matomo
    .query("Actions", "getPageUrls")
    .date_range("2026-01-01", "2026-01-31")
    .segment("deviceType==smartphone")
    .sort_by("nb_visits", "desc")
    .flat()
    .limit(20);
let raw = matomo.report(&query).await?;
```

Reports (`period, date, limit, site`): `page_urls`, `page_titles`, `entry_pages`, `exit_pages`, `downloads`, `outlinks`, `site_search_keywords`, `referrer_types`, `search_engines`, `keywords`, `websites`, `socials`, `campaigns`, `countries`, `cities`, `regions`, `continents`, `device_types`, `browsers`, `os_families`, `resolutions`, `event_categories`, `event_actions`, `event_names`. Plus `goals`, `goal`, `live_counters`, `live_visitors` and the raw `request`. `None` as the site uses the `site_id` setting.

## Errors

Calls return `Result<T, MatomoError>`: `MissingToken`, `MissingBaseUrl`, `InvalidToken` (401), `RateLimited` (429), `Response { status, body }`, `Api(message)` (a `"result": "error"` payload) and `Http`.

## Testing

```bash
cargo test
```

## License

The MIT License (MIT). See [LICENSE](LICENSE.md).
