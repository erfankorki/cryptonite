mod config;
mod data;
mod engine;
mod exchange;
mod ui;

use std::collections::HashMap;
use std::time::Duration;

use config::Settings;
use engine::domain::models::{Coin, ExchangeName, Market, OrderBook};
use exchange::{ExchangeClient, ExchangeError, MarketData};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let settings = Settings::load()?;
    let client = reqwest::Client::new();

    let clients: HashMap<ExchangeName, ExchangeClient> = [
        ExchangeName::Nobitex,
        ExchangeName::Wallex,
        ExchangeName::Bitpin,
    ]
    .into_iter()
    .map(|name| (name, ExchangeClient::from_settings(name, &settings)))
    .collect();

    let market = Market {
        base: Coin {
            symbol: "USDT".into(),
        },
        quote: Coin {
            symbol: "IRT".into(),
        },
    };

    loop {
        for (name, exchange) in &clients {
            log_order_book(&format!("{name:?}"), exchange.get_order_book(&client, &market).await);
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

fn log_order_book(name: &str, result: Result<OrderBook, ExchangeError>) {
    match result {
        Ok(order_book) => {
            println!("{name}: {order_book:#?}");
        }
        Err(err) => eprintln!("{name}: {err}"),
    }
}
