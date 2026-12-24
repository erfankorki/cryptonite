use crate::engine::domain::models::{ExchangeName, Market};

pub fn market_param(exchange: ExchangeName, market: &Market) -> String {
    let base = market.base.symbol.to_uppercase();
    let quote = match exchange {
        ExchangeName::Wallex => {
            if market.quote.symbol.eq_ignore_ascii_case("IRT") {
                "TMN".to_string()
            } else {
                market.quote.symbol.to_uppercase()
            }
        }
        ExchangeName::Nobitex => market.quote.symbol.to_uppercase(),
        ExchangeName::Bitpin => market.quote.symbol.to_uppercase(),
        ExchangeName::Ramzinex => market.quote.symbol.to_uppercase(),
    };

    match exchange {
        ExchangeName::Bitpin => format!("{base}_{quote}"),
        ExchangeName::Nobitex => format!("{base}{quote}"),
        ExchangeName::Wallex => format!("{base}{quote}"),
        ExchangeName::Ramzinex => base,
    }
}

pub fn wallet_path(exchange: ExchangeName) -> &'static str {
    match exchange {
        ExchangeName::Nobitex => "users/wallets/list",
        ExchangeName::Wallex => "v1/account/balances",
        // ponytail: Bitpin's max page is 200. One call, no follow-up pages.
        ExchangeName::Bitpin => "api/v1/wlt/wallets/?service=main&limit=200",
        ExchangeName::Ramzinex => "users/me/funds/summaryDesktop",
    }
}

pub fn bitpin_authenticate_path() -> &'static str {
    "api/v1/usr/authenticate/"
}

pub fn bitpin_refresh_path() -> &'static str {
    "api/v1/usr/refresh_token/"
}

pub fn stats_path(exchange: ExchangeName) -> &'static str {
    match exchange {
        ExchangeName::Nobitex => "market/stats?dstCurrency=usdt",
        ExchangeName::Wallex => "v1/markets",
        ExchangeName::Bitpin => "api/v1/mkt/tickers/",
        ExchangeName::Ramzinex => "pairs",
    }
}

pub fn orderbook_path(exchange: ExchangeName, market: &Market) -> String {
    let param = market_param(exchange, market);
    match exchange {
        ExchangeName::Nobitex => format!("v3/orderbook/{param}"),
        ExchangeName::Wallex => format!("v1/depth?symbol={param}"),
        ExchangeName::Bitpin => format!("api/v1/mth/orderbook/{param}/"),
        ExchangeName::Ramzinex => format!("orderbooks/{param}/buys_sells"),
    }
}

pub fn ramzinex_orderbook_path(pair_id: u64) -> String {
    format!("orderbooks/{pair_id}/buys_sells")
}

pub fn ramzinex_token_path() -> &'static str {
    "auth/api_key/getToken"
}

pub fn ramzinex_currencies_path() -> &'static str {
    "currencies"
}

pub fn join_url(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
}
