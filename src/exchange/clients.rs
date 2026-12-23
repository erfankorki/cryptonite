use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::config::{ExchangeAuth, Settings};
use crate::engine::domain::models::{
    Coin, ExchangeName, Market, OrderBook, OrderBookItem, Wallet, WalletBalance,
};

use super::error::ExchangeError;
use super::helper::{
    bitpin_authenticate_path, bitpin_refresh_path, join_url, orderbook_path, wallet_path,
};
use super::market_data::MarketData;
use super::request_log::{self, Call};
use super::wallet_data::WalletData;

const NOBITEX_WALLETS_BODY: &str = r#"{"includeDepositAddresses":false}"#;
const TOKEN_SKEW_SECS: i64 = 30;

pub struct ExchangeClient {
    pub(super) name: ExchangeName,
    pub(super) base_url: String,
    pub(super) auth: ExchangeAuth,
    bitpin: Mutex<Option<BitpinTokens>>,
}

impl ExchangeClient {
    pub fn from_settings(name: ExchangeName, settings: &Settings) -> Self {
        Self {
            name,
            base_url: settings.exchanges.url(name).to_string(),
            auth: settings.auth.clone(),
            bitpin: Mutex::new(None),
        }
    }
}

impl MarketData for ExchangeClient {
    async fn get_order_book(
        &self,
        client: &reqwest::Client,
        market: &Market,
    ) -> Result<OrderBook, ExchangeError> {
        let url = join_url(&self.base_url, &orderbook_path(self.name, market));
        let fetched = request_log::send(self.name, Call::OrderBook, client.get(url)).await?;

        match self.name {
            ExchangeName::Nobitex => {
                let body: NobitexOrderBookResponse =
                    request_log::decode_json(self.name, Call::OrderBook, &fetched)?;
                if body.status != "ok" {
                    let detail = request_log::detail_from_body(fetched.status, &fetched.body);
                    request_log::http_error(self.name, Call::OrderBook, fetched.status, &detail);
                    return Err(ExchangeError::Api(detail));
                }
                Ok(OrderBook {
                    market: market.clone(),
                    bids: parse_string_levels(&body.bids)?,
                    asks: parse_string_levels(&body.asks)?,
                })
            }
            ExchangeName::Wallex => {
                let body: WallexDepthResponse =
                    request_log::decode_json(self.name, Call::OrderBook, &fetched)?;
                if !body.success {
                    let detail = request_log::detail_from_body(fetched.status, &fetched.body);
                    request_log::http_error(self.name, Call::OrderBook, fetched.status, &detail);
                    return Err(ExchangeError::Api(detail));
                }
                Ok(OrderBook {
                    market: market.clone(),
                    bids: parse_wallex_levels(&body.result.bid),
                    asks: parse_wallex_levels(&body.result.ask),
                })
            }
            ExchangeName::Bitpin => {
                let body: BitpinOrderBookResponse =
                    request_log::decode_json(self.name, Call::OrderBook, &fetched)?;
                Ok(OrderBook {
                    market: market.clone(),
                    bids: parse_string_levels(&body.bids)?,
                    asks: parse_string_levels(&body.asks)?,
                })
            }
        }
    }
}

fn parse_string_levels(levels: &[[String; 2]]) -> Result<Vec<OrderBookItem>, ExchangeError> {
    levels
        .iter()
        .map(|[price, quantity]| {
            Ok(OrderBookItem {
                price: Decimal::from_str(price)?,
                quantity: Decimal::from_str(quantity)?,
            })
        })
        .collect()
}

fn parse_wallex_levels(levels: &[WallexLevel]) -> Vec<OrderBookItem> {
    levels
        .iter()
        .map(|level| OrderBookItem {
            price: level.price,
            quantity: level.quantity,
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct NobitexOrderBookResponse {
    status: String,
    bids: Vec<[String; 2]>,
    asks: Vec<[String; 2]>,
}

#[derive(Debug, Deserialize)]
struct WallexDepthResponse {
    success: bool,
    result: WallexDepthResult,
}

#[derive(Debug, Deserialize)]
struct WallexDepthResult {
    bid: Vec<WallexLevel>,
    ask: Vec<WallexLevel>,
}

#[derive(Debug, Deserialize)]
struct WallexLevel {
    price: Decimal,
    quantity: Decimal,
}

#[derive(Debug, Deserialize)]
struct BitpinOrderBookResponse {
    bids: Vec<[String; 2]>,
    asks: Vec<[String; 2]>,
}

impl WalletData for ExchangeClient {
    async fn get_wallet_data(&self, client: &reqwest::Client) -> Result<Wallet, ExchangeError> {
        match self.name {
            ExchangeName::Nobitex => self.nobitex_wallets(client).await,
            ExchangeName::Wallex => self.wallex_wallets(client).await,
            ExchangeName::Bitpin => self.bitpin_wallets(client).await,
        }
    }
}

impl ExchangeClient {
    async fn nobitex_wallets(&self, client: &reqwest::Client) -> Result<Wallet, ExchangeError> {
        if self.auth.nobitex_api_key.is_empty() || self.auth.nobitex_private_key.is_empty() {
            return Err(ExchangeError::Api(
                "missing NOBITEX_API_KEY or NOBITEX_PRIVATE_KEY".into(),
            ));
        }
        let path = wallet_path(ExchangeName::Nobitex);
        let full_path = format!("/{path}");
        let timestamp = unix_secs().to_string();
        let signature = nobitex_signature(
            &self.auth.nobitex_private_key,
            &timestamp,
            "POST",
            &full_path,
            NOBITEX_WALLETS_BODY,
        )?;
        let fetched = request_log::send(
            self.name,
            Call::Wallet,
            client
                .post(join_url(&self.base_url, path))
                .header("Content-Type", "application/json")
                .header("Nobitex-Key", &self.auth.nobitex_api_key)
                .header("Nobitex-Signature", signature)
                .header("Nobitex-Timestamp", &timestamp)
                .body(NOBITEX_WALLETS_BODY),
        )
        .await?;
        let body: NobitexWalletsResponse =
            request_log::decode_json(self.name, Call::Wallet, &fetched)?;
        if body.status != "ok" {
            let detail = request_log::detail_from_body(fetched.status, &fetched.body);
            request_log::http_error(self.name, Call::Wallet, fetched.status, &detail);
            return Err(ExchangeError::Api(detail));
        }
        Ok(self.wallet(
            body.wallets
                .into_iter()
                .map(|row| (row.currency, row.active_balance)),
        ))
    }

    async fn wallex_wallets(&self, client: &reqwest::Client) -> Result<Wallet, ExchangeError> {
        if self.auth.wallex_api_key.is_empty() {
            return Err(ExchangeError::Api("missing WALLEX_API_KEY".into()));
        }
        let fetched = request_log::send(
            self.name,
            Call::Wallet,
            client
                .get(join_url(&self.base_url, wallet_path(ExchangeName::Wallex)))
                .header("X-API-Key", &self.auth.wallex_api_key),
        )
        .await?;
        let body: WallexBalancesResponse =
            request_log::decode_json(self.name, Call::Wallet, &fetched)?;
        if !body.success {
            let detail = request_log::detail_from_body(fetched.status, &fetched.body);
            request_log::http_error(self.name, Call::Wallet, fetched.status, &detail);
            return Err(ExchangeError::Api(detail));
        }
        Ok(self.wallet(body.result.balances.into_iter().map(|(symbol, asset)| {
            let free = (asset.value - asset.locked).max(Decimal::ZERO);
            (asset.asset.unwrap_or(symbol), free)
        })))
    }

    async fn bitpin_wallets(&self, client: &reqwest::Client) -> Result<Wallet, ExchangeError> {
        let access = self.bitpin_access(client).await?;
        let fetched = bitpin_balances(client, &self.base_url, &access, true).await?;
        if fetched.status != 401 {
            return self.bitpin_wallet(&fetched).await;
        }
        self.bitpin.lock().expect("bitpin token lock").take();
        let access = self.bitpin_access(client).await?;
        let fetched = bitpin_balances(client, &self.base_url, &access, false).await?;
        self.bitpin_wallet(&fetched).await
    }

    async fn bitpin_wallet(&self, fetched: &request_log::Fetched) -> Result<Wallet, ExchangeError> {
        let rows: Vec<BitpinWalletRow> =
            request_log::decode_json(self.name, Call::Wallet, fetched)?;
        Ok(self.wallet(rows.into_iter().filter_map(|row| {
            let main = row
                .service
                .as_deref()
                .is_none_or(|service| service.eq_ignore_ascii_case("main"));
            let free = (row.balance - row.frozen).max(Decimal::ZERO);
            main.then_some((row.asset, free))
        })))
    }

    pub(super) async fn bitpin_access(&self, client: &reqwest::Client) -> Result<String, ExchangeError> {
        if self.auth.bitpin_api_key.is_empty() || self.auth.bitpin_secret_key.is_empty() {
            return Err(ExchangeError::Api(
                "missing BITPIN_API_KEY or BITPIN_SECRET_KEY".into(),
            ));
        }
        let cached = self.bitpin.lock().expect("bitpin token lock").clone();
        if let Some(tokens) = cached {
            if still_valid(tokens.access_exp) {
                return Ok(tokens.access);
            }
            if still_valid(tokens.refresh_exp)
                && let Ok(access) = refresh_bitpin(client, &self.base_url, &tokens.refresh).await
            {
                let updated = BitpinTokens {
                    access_exp: jwt_exp(&access)?,
                    access: access.clone(),
                    ..tokens
                };
                *self.bitpin.lock().expect("bitpin token lock") = Some(updated);
                return Ok(access);
            }
        }
        let tokens = login_bitpin(client, &self.base_url, &self.auth).await?;
        let access = tokens.access.clone();
        *self.bitpin.lock().expect("bitpin token lock") = Some(tokens);
        Ok(access)
    }

    fn wallet(&self, rows: impl IntoIterator<Item = (String, Decimal)>) -> Wallet {
        Wallet {
            exchange: self.name,
            balances: rows
                .into_iter()
                .filter(|(symbol, _)| !symbol.is_empty())
                .map(|(symbol, amount)| WalletBalance {
                    coin: Coin {
                        symbol: symbol.to_uppercase(),
                    },
                    amount,
                })
                .collect(),
        }
    }
}

#[derive(Clone)]
struct BitpinTokens {
    access: String,
    refresh: String,
    access_exp: i64,
    refresh_exp: i64,
}

pub(super) fn nobitex_signature(
    private_key: &str,
    timestamp: &str,
    method: &str,
    full_path: &str,
    body: &str,
) -> Result<String, ExchangeError> {
    let seed = decode_urlsafe(private_key.trim())?;
    let key = SigningKey::from_bytes(&seed);
    let payload = format!("{timestamp}{method}{full_path}{body}");
    Ok(URL_SAFE.encode(key.sign(payload.as_bytes()).to_bytes()))
}

fn decode_urlsafe(text: &str) -> Result<[u8; 32], ExchangeError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(text.trim_end_matches('='))
        .map_err(|err| ExchangeError::Api(format!("nobitex private key: {err}")))?;
    bytes.as_slice().try_into().map_err(|_| {
        ExchangeError::Api("nobitex private key must decode to 32 bytes".into())
    })
}

pub(super) fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn still_valid(exp: i64) -> bool {
    (unix_secs() as i64) + TOKEN_SKEW_SECS < exp
}

fn jwt_exp(token: &str) -> Result<i64, ExchangeError> {
    let payload = token
        .split('.')
        .nth(1)
        .ok_or_else(|| ExchangeError::Api("bitpin token is not a jwt".into()))?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .map_err(|err| ExchangeError::Api(format!("bitpin token: {err}")))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| ExchangeError::Api("bitpin token payload is not utf-8".into()))?;
    let rest = text
        .split("\"exp\"")
        .nth(1)
        .ok_or_else(|| ExchangeError::Api("bitpin token has no exp".into()))?;
    let digits: String = rest
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits
        .parse()
        .map_err(|_| ExchangeError::Api("bitpin token exp is not a number".into()))
}

async fn login_bitpin(
    client: &reqwest::Client,
    base: &str,
    auth: &ExchangeAuth,
) -> Result<BitpinTokens, ExchangeError> {
    let fetched = request_log::send(
        ExchangeName::Bitpin,
        Call::Auth,
        client
            .post(join_url(base, bitpin_authenticate_path()))
            .json(&BitpinLogin {
                api_key: &auth.bitpin_api_key,
                secret_key: &auth.bitpin_secret_key,
            }),
    )
    .await?;
    let body: BitpinLoginResponse =
        request_log::decode_json(ExchangeName::Bitpin, Call::Auth, &fetched)?;
    Ok(BitpinTokens {
        access_exp: jwt_exp(&body.access)?,
        refresh_exp: jwt_exp(&body.refresh)?,
        access: body.access,
        refresh: body.refresh,
    })
}

async fn refresh_bitpin(
    client: &reqwest::Client,
    base: &str,
    refresh: &str,
) -> Result<String, ExchangeError> {
    let fetched = request_log::send(
        ExchangeName::Bitpin,
        Call::Auth,
        client
            .post(join_url(base, bitpin_refresh_path()))
            .json(&BitpinRefresh { refresh }),
    )
    .await?;
    let body: BitpinRefreshResponse =
        request_log::decode_json(ExchangeName::Bitpin, Call::Auth, &fetched)?;
    Ok(body.access)
}

async fn bitpin_balances(
    client: &reqwest::Client,
    base: &str,
    access: &str,
    retry_unauthorized: bool,
) -> Result<request_log::Fetched, ExchangeError> {
    let request = client
        .get(join_url(base, wallet_path(ExchangeName::Bitpin)))
        .header("Authorization", format!("Bearer {access}"));
    if retry_unauthorized {
        request_log::send_keep_unauthorized(ExchangeName::Bitpin, Call::Wallet, request).await
    } else {
        request_log::send(ExchangeName::Bitpin, Call::Wallet, request).await
    }
}

#[derive(Serialize)]
struct BitpinLogin<'a> {
    api_key: &'a str,
    secret_key: &'a str,
}

#[derive(Deserialize)]
struct BitpinLoginResponse {
    access: String,
    refresh: String,
}

#[derive(Serialize)]
struct BitpinRefresh<'a> {
    refresh: &'a str,
}

#[derive(Deserialize)]
struct BitpinRefreshResponse {
    access: String,
}

#[derive(Deserialize)]
struct BitpinWalletRow {
    asset: String,
    balance: Decimal,
    #[serde(default)]
    frozen: Decimal,
    service: Option<String>,
}

#[derive(Deserialize)]
struct NobitexWalletsResponse {
    status: String,
    wallets: Vec<NobitexWalletRow>,
}

#[derive(Deserialize)]
struct NobitexWalletRow {
    currency: String,
    #[serde(rename = "activeBalance")]
    active_balance: Decimal,
}

#[derive(Deserialize)]
struct WallexBalancesResponse {
    success: bool,
    result: WallexBalancesResult,
}

#[derive(Deserialize)]
struct WallexBalancesResult {
    balances: HashMap<String, WallexAsset>,
}

#[derive(Deserialize)]
struct WallexAsset {
    asset: Option<String>,
    value: Decimal,
    #[serde(default)]
    locked: Decimal,
}
