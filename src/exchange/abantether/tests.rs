use super::*;
use crate::config::Settings;
use crate::engine::{BookSnapshot, domain::models::Coin, opportunities};
use crate::exchange::{MarketData, Steps, Trade, WalletData, run_leg};
use reqwest::Request;
use uuid::Uuid;

fn settings(key: &str) -> Settings {
    let mut settings: Settings = config::Config::builder()
        .add_source(config::File::from_str(
            include_str!("../../../config.toml"),
            config::FileFormat::Toml,
        ))
        .build()
        .unwrap()
        .try_deserialize()
        .unwrap();
    settings.exchanges.abantether = "https://example.invalid/".into();
    settings.trade_fees.nobitex = Decimal::new(1, 1);
    settings.trade_fees.abantether = Decimal::new(4, 1);
    settings.arbitrage.min_net_percent = Decimal::new(5, 2);
    settings.auth.abantether_api_key = key.into();
    settings
}

fn market() -> Market {
    Market {
        base: Coin {
            symbol: "XRP".into(),
        },
        quote: Coin {
            symbol: "IRT".into(),
        },
    }
}

fn public(req: &Request) -> Value {
    assert!(!req.headers().contains_key("authorization"));
    assert_eq!(req.method(), "GET");
    match req.url().path() {
        "/api/v2/manager/coins" => json!({"data":[
            {"symbol":"XRP","is_active":true,"is_buy_active":true,"is_sell_active":true,
             "tether_price":"2","price_sell":"199000","amount_decimal_point":3,"irt_decimal_point":0},
            {"symbol":"USDT","is_active":true,"price_sell":"100000","tether_price":"1"}
        ]}),
        "/api/v1/manager/otc/ticker" => {
            assert_eq!(req.url().query(), Some("coin=XRP"));
            json!({"data":{"markets":{"XRPIRT":{"symbol":"XRP","active":true,
                "buy_price":"200000","sell_price":"199000","buy_max":"50","sell_max":"40"}}}})
        }
        path => panic!("unexpected public request: {path}"),
    }
}

fn metadata(req: &Request) -> Value {
    if req.url().path() == "/api/v1/feecalculator/coin-info" {
        assert_eq!(req.headers()["authorization"], "fixture");
        let cap = match req.url().query().unwrap() {
            "side=buy&symbol=XRP" => "2000000",
            "side=sell&symbol=XRP" => "995000",
            _ => panic!("unexpected parameters"),
        };
        json!({"data":{"symbol":"XRP","irt_min_trade":"199000","irt_max_trade":cap}})
    } else {
        public(req)
    }
}

#[tokio::test]
async fn public_depth_and_net_gain_do_not_require_a_wallet() {
    request_log::MOCK
        .scope(Box::new(|r| public(&r)), async {
            let config = settings("");
            let venue = ExchangeClient::from_settings(VENUE, &config);
            let http = Client::new();
            let book = venue.get_order_book(&http, &market()).await.unwrap();
            assert_eq!((book.asks.len(), book.bids.len()), (1, 1));
            assert_eq!(
                (book.asks[0].price, book.asks[0].quantity),
                (200000.into(), 25.into())
            );
            assert_eq!(
                (book.bids[0].price, book.bids[0].quantity),
                (199000.into(), 20.into())
            );
            assert!(venue.get_wallet_data(&http).await.is_err());
            let other = OrderBook {
                market: market(),
                asks: vec![],
                bids: vec![OrderBookItem {
                    price: 202000.into(),
                    quantity: 2.into(),
                }],
            };
            let books = [
                BookSnapshot {
                    exchange: VENUE,
                    book: &book,
                },
                BookSnapshot {
                    exchange: ExchangeName::Nobitex,
                    book: &other,
                },
            ];
            let legs = opportunities(
                &books,
                |v| config.trade_fees.fee(v),
                config.arbitrage.min_net_percent,
            );
            assert_eq!(legs.len(), 1);
            assert_eq!((legs[0].buy, legs[0].sell), (VENUE, ExchangeName::Nobitex));
            assert_eq!(
                (legs[0].net_percent, legs[0].gain),
                (Decimal::new(5, 1), 2000.into())
            );
            let prices = venue.get_quote_prices(&http).await.unwrap();
            assert_eq!(prices.irt["XRP"], 199000.into());
            assert_eq!(prices.usdt["XRP"], Decimal::TWO);
            let mut unsupported = market();
            unsupported.quote.symbol = "USDT".into();
            for m in [
                unsupported,
                Market {
                    base: Coin {
                        symbol: "USDT".into(),
                    },
                    ..market()
                },
            ] {
                let empty = venue.get_order_book(&http, &m).await.unwrap();
                assert!(empty.asks.is_empty() && empty.bids.is_empty());
                assert!(
                    venue
                        .create_spot_order(
                            &http,
                            Uuid::nil(),
                            &m,
                            OrderSide::Buy,
                            1.into(),
                            200000.into()
                        )
                        .await
                        .is_err()
                );
            }
        })
        .await;
}

#[tokio::test]
async fn invalid_quotes_do_not_create_tradable_levels() {
    for (active, price) in [(true, "0"), (true, "bad"), (false, "100")] {
        request_log::MOCK
            .scope(
                Box::new(move |r| {
                    let mut payload = public(&r);
                    if r.url().path().ends_with("ticker") {
                        let t = &mut payload["data"]["markets"]["XRPIRT"];
                        t["active"] = json!(active);
                        t["buy_price"] = json!(price);
                        t["sell_price"] = json!(price);
                    }
                    payload
                }),
                async {
                    let venue = ExchangeClient::from_settings(VENUE, &settings(""));
                    let book = venue
                        .get_order_book(&Client::new(), &market())
                        .await
                        .unwrap();
                    assert!(book.asks.is_empty() && book.bids.is_empty());
                },
            )
            .await;
    }
}

#[tokio::test]
async fn private_caps_and_available_spot_balance() {
    fn respond(r: Request) -> Value {
        if r.url().path() != "/api/v1/accounting/balances" {
            return metadata(&r);
        }
        assert_eq!(r.headers()["authorization"], "fixture");
        assert_eq!(r.url().query(), Some("type=spot"));
        json!({"data": [
            {"symbol":"IRT","balance":"3000000","available":"1000000"},
            {"asset":{"symbol":"XRP"},"available":"3.5"}
        ]})
    }
    request_log::MOCK
        .scope(Box::new(respond), async {
            let config = settings("fixture");
            assert!(!format!("{:?}", config.auth).contains("fixture"));
            let venue = ExchangeClient::from_settings(VENUE, &config);
            let steps = Steps::empty().with_abantether(&venue);
            let http = Client::new();
            let book = venue.get_order_book(&http, &market()).await.unwrap();
            assert_eq!(book.asks[0].quantity, 10.into());
            assert_eq!(book.bids[0].quantity, 5.into());
            let step = steps.get(VENUE, &market()).unwrap();
            assert_eq!((step.tick, step.decimals), (Some(0), 3));
            for (qty, px) in [
                ("0.5", "200000"),
                ("10.001", "200000"),
                ("1.0001", "200000"),
                ("1", "200000.1"),
            ] {
                assert!(
                    venue
                        .validate_limit(
                            &market(),
                            OrderSide::Buy,
                            qty.parse().unwrap(),
                            px.parse().unwrap()
                        )
                        .is_err()
                );
            }
            let wallet = venue.get_wallet_data(&http).await.unwrap();
            assert_eq!(wallet.balances[0].amount, 1000000.into());
            assert_eq!(wallet.balances[1].amount, Decimal::new(35, 1));
        })
        .await;
}

fn fill(status: &str, base: &str) -> Value {
    json!({"data":{"id":"order123","status":status,"filled_volume":{"base":base,"quote":"400000"}}})
}

#[tokio::test(start_paused = true)]
async fn limit_volume_and_partial_fill_after_cancel() {
    let start = tokio::time::Instant::now();
    let canceled = std::cell::Cell::new(false);
    request_log::MOCK
        .scope(
            Box::new(move |r| {
                if !r.url().path().contains("/orders/") {
                    return metadata(&r);
                }
                assert_eq!(r.headers()["authorization"], "fixture");
                match (r.method().as_str(), r.url().path()) {
                    ("POST", "/api/v1/order_handler/orders/otc/limit") => {
                        let body: Value =
                            serde_json::from_slice(r.body().unwrap().as_bytes().unwrap()).unwrap();
                        assert_eq!(body["account_type"], "spot");
                        assert_eq!(body["base_symbol"], "XRP");
                        assert_eq!(body["quote_symbol"], "IRT");
                        assert_eq!(body["price"], "200000");
                        assert_eq!(body["track_id"].as_str().unwrap().len(), 32);
                        if body["side"] == "buy" {
                            assert_eq!(body["volume"], "2000000");
                            fill("new", "0")
                        } else {
                            assert_eq!(body["side"], "sell");
                            assert_eq!(body["volume"], "2");
                            fill("filled", "2")
                        }
                    }
                    ("GET", "/api/v1/order_handler/orders/otc/order123") => {
                        if canceled.get() {
                            fill("canceled", "3")
                        } else {
                            fill("open", "2")
                        }
                    }
                    ("POST", "/api/v1/order_handler/orders/otc/order123/cancel") => {
                        assert_eq!(start.elapsed(), Duration::from_secs(20));
                        canceled.set(true);
                        json!({"data":{"order_id":"order123"}})
                    }
                    _ => panic!("unexpected request {}", r.url()),
                }
            }),
            async {
                let venue = ExchangeClient::from_settings(VENUE, &settings("fixture"));
                let http = Client::new();
                let (tx, mut rx) = tokio::sync::mpsc::channel(80);
                run_leg(
                    &http,
                    &venue,
                    &market(),
                    OrderSide::Buy,
                    10.into(),
                    200000.into(),
                    Uuid::nil(),
                    &tx,
                )
                .await;
                drop(tx);
                let mut last = None;
                while let Some(order) = rx.recv().await {
                    last = Some(order)
                }
                let order = last.unwrap();
                assert_eq!(order.status, OrderStatus::Partial);
                assert_eq!(order.filled, 3.into());
                assert_eq!(order.quantity - order.filled, 7.into());
                let sell = venue
                    .create_spot_order(
                        &http,
                        Uuid::now_v7(),
                        &market(),
                        OrderSide::Sell,
                        2.into(),
                        200000.into(),
                    )
                    .await
                    .unwrap();
                assert_eq!(sell.status, OrderStatus::Filled);
            },
        )
        .await;
}

#[tokio::test(start_paused = true)]
async fn charge_cancels_after_short_window_and_reports_final_partial_fill() {
    let start = tokio::time::Instant::now();
    let canceled = std::cell::Cell::new(false);
    request_log::MOCK.scope(Box::new(move |r| {
        match (r.method().as_str(), r.url().path()) {
            ("POST", "/api/v1/order_handler/orders/otc/limit") => fill("new", "0"),
            ("GET", "/api/v1/order_handler/orders/otc/order123") => {
                if canceled.get() { fill("canceled", "3") } else { fill("open", "2") }
            }
            ("POST", "/api/v1/order_handler/orders/otc/order123/cancel") => {
                assert_eq!(start.elapsed(), Duration::from_secs(2));
                canceled.set(true);
                json!({"data":{"order_id":"order123"}})
            }
            _ => metadata(&r),
        }
    }), async {
        let venue = ExchangeClient::from_settings(VENUE, &settings("fixture"));
        let (tx, mut rx) = tokio::sync::mpsc::channel(20);
        crate::exchange::run_charge_leg(&Client::new(), &venue, &market(), OrderSide::Buy,
            10.into(), 200000.into(), Uuid::nil(), &tx).await;
        drop(tx);
        let mut last = None;
        while let Some(order) = rx.recv().await { last = Some(order); }
        let order = last.unwrap();
        assert_eq!(order.status, OrderStatus::Partial);
        assert_eq!(order.filled, 3.into());
    }).await;
}

#[tokio::test(start_paused = true)]
async fn caps_refresh_independently_of_live_prices() {
    let calls = std::cell::Cell::new(0);
    let respond = move |r: Request| {
        if r.url().query() == Some("side=buy&symbol=XRP") {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                return json!({"error_code":9007,"error_message":"unauthorized access"});
            }
        }
        metadata(&r)
    };
    request_log::MOCK
        .scope(Box::new(respond), async {
            let venue = ExchangeClient::from_settings(VENUE, &settings("fixture"));
            let http = Client::new();
            for _ in 0..2 {
                let book = venue.get_order_book(&http, &market()).await.unwrap();
                assert_eq!(book.asks[0].quantity, 25.into());
                assert_eq!(book.bids[0].quantity, 5.into());
            }
            tokio::time::advance(RULE_TTL).await;
            let book = venue.get_order_book(&http, &market()).await.unwrap();
            assert_eq!(book.asks[0].quantity, 10.into());
        })
        .await;
}

#[tokio::test]
async fn immediate_rejection_is_a_failed_placement() {
    let respond = |r: Request| {
        if r.url().path().ends_with("/limit") {
            return fill("rejected", "0");
        }
        metadata(&r)
    };
    request_log::MOCK
        .scope(Box::new(respond), async {
            let venue = ExchangeClient::from_settings(VENUE, &settings("fixture"));
            let result = venue
                .create_spot_order(
                    &Client::new(),
                    Uuid::nil(),
                    &market(),
                    OrderSide::Buy,
                    2.into(),
                    200000.into(),
                )
                .await;
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("closed without a fill")
            );
        })
        .await;
}

#[tokio::test(start_paused = true)]
async fn pair_buys_in_toman_and_sells_the_matching_base_quantity() {
    fn respond(r: Request) -> Value {
        match (r.method().as_str(), r.url().path()) {
            ("GET", "/r/api/v1/depth") => json!({"asks":[],"bids":[["202000","2"]]}),
            ("POST", "/api/v1/order") => {
                let body = std::str::from_utf8(r.body().unwrap().as_bytes().unwrap()).unwrap();
                assert!(
                    body.contains("symbol=XRPIRT&side=SELL&type=LIMIT&quantity=2&price=202000")
                );
                json!({"orderId":123,"status":"FILLED","executedQty":"2"})
            }
            ("POST", "/api/v1/order_handler/orders/otc/limit") => {
                let body: Value =
                    serde_json::from_slice(r.body().unwrap().as_bytes().unwrap()).unwrap();
                assert_eq!(body["volume"], "400000");
                assert_eq!(body["side"], "buy");
                fill("processing", "0")
            }
            ("GET", "/api/v1/order_handler/orders/otc/order123") => fill("filled", "2"),
            _ => metadata(&r),
        }
    }

    request_log::MOCK
        .scope(Box::new(respond), async {
            let mut config = settings("fixture");
            config.exchanges.tabdeal = "https://other.invalid".into();
            config.auth.tabdeal_api_key = "test".into();
            config.auth.tabdeal_secret_key = "test".into();
            config.trade_fees.tabdeal = Decimal::new(35, 2);
            let buy = ExchangeClient::from_settings(VENUE, &config);
            let sell = ExchangeClient::from_settings(ExchangeName::Tabdeal, &config);
            let http = Client::new();
            let symbol = market();
            let buy_book = buy.get_order_book(&http, &symbol).await.unwrap();
            let sell_book = sell.get_order_book(&http, &symbol).await.unwrap();
            let books = [
                BookSnapshot {
                    exchange: VENUE,
                    book: &buy_book,
                },
                BookSnapshot {
                    exchange: ExchangeName::Tabdeal,
                    book: &sell_book,
                },
            ];
            let legs = opportunities(
                &books,
                |v| config.trade_fees.fee(v),
                config.arbitrage.min_net_percent,
            );
            assert_eq!(legs.len(), 1);
            let leg = &legs[0];
            assert_eq!(leg.amount, Decimal::TWO);
            assert_eq!(leg.gain, 1000.into());
            let (tx, mut rx) = tokio::sync::mpsc::channel(10);
            let attempt = Uuid::now_v7();
            crate::exchange::run_attempt(
                &http, &buy, &sell, &symbol, leg, leg.amount, attempt, &tx,
            )
            .await;
            drop(tx);
            let mut last = None;
            while let Some(pair) = rx.recv().await {
                last = Some(pair);
            }
            let pair = last.unwrap();
            assert_eq!(pair[0].exchange, VENUE);
            assert_eq!(pair[1].exchange, ExchangeName::Tabdeal);
            for order in pair {
                assert_eq!(order.attempt_id, attempt);
                assert_eq!(order.status, OrderStatus::Filled);
                assert_eq!(order.filled, Decimal::TWO);
            }
        })
        .await;
}

#[tokio::test]
async fn bulk_book_shares_catalog_and_ticker_across_markets() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let catalogs = Arc::new(AtomicUsize::new(0));
    let tickers = Arc::new(AtomicUsize::new(0));
    let counts = (catalogs.clone(), tickers.clone());
    request_log::MOCK.scope(Box::new(move |r| {
        assert!(r.url().query().is_none());
        if r.url().path().ends_with("ticker") {
            counts.1.fetch_add(1, Ordering::Relaxed);
            return json!({"data":{"markets":{
                "XRPIRT":{"symbol":"XRP","active":true,"buy_price":"200000","sell_price":"199000","buy_max":"50","sell_max":"40"},
                "ETHIRT":{"symbol":"ETH","active":true,"buy_price":"300000","sell_price":"299000","buy_max":"80","sell_max":"60"}
            }}});
        }
        counts.0.fetch_add(1, Ordering::Relaxed);
        let mut coins = public(&r);
        let mut eth = coins["data"][0].clone();
        eth["symbol"] = json!("ETH");
        coins["data"].as_array_mut().unwrap().push(eth);
        coins
    }), async {
        let venue = ExchangeClient::from_settings(VENUE, &settings(""));
        let mut markets = [market(), market(), market()];
        markets[1].base.symbol = "ETH".into();
        markets[2].quote.symbol = "USDT".into();
        let mut cache = None;
        for i in 0..2 {
            let books = venue.aban_batch(&Client::new(), &markets, Some(i), &mut cache).await;
            assert_eq!(books[0].as_ref().unwrap().asks[0].price, 200000.into());
            assert_eq!(books[1].as_ref().unwrap().bids[0].price, 299000.into());
            assert!(books[2].as_ref().unwrap().asks.is_empty());
        }
    }).await;
    assert_eq!(catalogs.load(Ordering::Relaxed), 1);
    assert_eq!(tickers.load(Ordering::Relaxed), 2);
}
