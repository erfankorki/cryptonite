use rust_decimal::Decimal;

use crate::engine::domain::models::{ExchangeName, Market};

pub fn is_irt(quote: &str) -> bool {
    quote.eq_ignore_ascii_case("IRT")
}

pub fn rial_irt(exchange: ExchangeName, market: &Market) -> bool {
    matches!(exchange, ExchangeName::Nobitex | ExchangeName::Ramzinex) && is_irt(&market.quote.symbol)
}

/// Engine and UI prices are toman. Nobitex and Ramzinex speak rial on the wire.
pub fn from_wire_price(exchange: ExchangeName, market: &Market, price: Decimal) -> Decimal {
    if rial_irt(exchange, market) {
        price / Decimal::from(10)
    } else {
        price
    }
}

pub fn to_wire_price(exchange: ExchangeName, market: &Market, price: Decimal) -> Decimal {
    if rial_irt(exchange, market) {
        price * Decimal::from(10)
    } else {
        price
    }
}

pub fn canonical_coin(symbol: &str) -> String {
    match symbol.to_uppercase().as_str() {
        "RLS" | "IRR" | "TMN" | "IRT" => "IRT".into(),
        other => other.into(),
    }
}

pub fn canonical_amount(symbol: &str, amount: Decimal) -> Decimal {
    match symbol.to_uppercase().as_str() {
        "RLS" | "IRR" => amount / Decimal::from(10),
        _ => amount,
    }
}

/// USDT value of one toman, from that venue's USDTIRT last price in toman.
pub fn irt_usdt(toman_per_usdt: Decimal) -> Option<Decimal> {
    (toman_per_usdt > Decimal::ZERO).then(|| Decimal::ONE / toman_per_usdt)
}

pub fn irt_quoted(quote: &str) -> bool {
    matches!(
        quote.to_uppercase().as_str(),
        "IRT" | "TMN" | "RLS" | "IRR"
    )
}

pub fn nobitex_dst(quote: &str) -> String {
    if is_irt(quote) {
        "rls".into()
    } else {
        quote.to_lowercase()
    }
}

pub fn ramzinex_pair_key(base: &str, quote: &str) -> String {
    format!("{}_{}", base.to_uppercase(), quote.to_uppercase())
}

/// Catalog quote for a Ramzinex pair. IRR is stored as IRT.
pub fn ramzinex_quote(quote_en: &str) -> Option<&'static str> {
    if quote_en.eq_ignore_ascii_case("usdt") {
        Some("USDT")
    } else if quote_en.eq_ignore_ascii_case("irr") {
        Some("IRT")
    } else {
        None
    }
}

pub fn market_param(exchange: ExchangeName, market: &Market) -> String {
    let base = market.base.symbol.to_uppercase();
    let quote = match exchange {
        ExchangeName::Wallex => {
            if is_irt(&market.quote.symbol) {
                "TMN".to_string()
            } else {
                market.quote.symbol.to_uppercase()
            }
        }
        ExchangeName::Nobitex => market.quote.symbol.to_uppercase(),
        ExchangeName::Bitpin => market.quote.symbol.to_uppercase(),
        ExchangeName::Ramzinex => market.quote.symbol.to_uppercase(),
        ExchangeName::Tabdeal | ExchangeName::AbanTether => market.quote.symbol.to_uppercase(),
    };

    match exchange {
        ExchangeName::Bitpin => format!("{base}_{quote}"),
        ExchangeName::Nobitex => format!("{base}{quote}"),
        ExchangeName::Wallex => format!("{base}{quote}"),
        ExchangeName::Ramzinex => base,
        ExchangeName::Tabdeal | ExchangeName::AbanTether => format!("{base}{quote}"),
    }
}

pub fn wallet_path(exchange: ExchangeName) -> &'static str {
    match exchange {
        ExchangeName::Nobitex => "users/wallets/list",
        ExchangeName::Wallex => "v1/account/balances",
        // ponytail: Bitpin's max page is 200. One call, no follow-up pages.
        ExchangeName::Bitpin => "api/v1/wlt/wallets/?service=main&limit=200",
        ExchangeName::Ramzinex => "users/me/funds/summaryDesktop",
        ExchangeName::Tabdeal => "r/api/v1/account",
        ExchangeName::AbanTether => "api/v1/accounting/balances?type=spot",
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
        ExchangeName::Tabdeal => "r/api/v1/exchangeInfo",
        ExchangeName::AbanTether => "api/v2/manager/coins",
    }
}

pub fn orderbook_path(exchange: ExchangeName, market: &Market) -> String {
    let param = market_param(exchange, market);
    match exchange {
        ExchangeName::Nobitex => format!("v3/orderbook/{param}"),
        ExchangeName::Wallex => format!("v1/depth?symbol={param}"),
        ExchangeName::Bitpin => format!("api/v1/mth/orderbook/{param}/"),
        ExchangeName::Ramzinex => format!("orderbooks/{param}/buys_sells"),
        ExchangeName::Tabdeal => format!("r/api/v1/depth?symbol={param}"),
        ExchangeName::AbanTether => format!("api/v1/manager/otc/ticker?coin={}", market.base.symbol),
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
