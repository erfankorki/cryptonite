//! Public, read-only smoke test. Never loads credentials or starts the order supervisor.
use cryptonite::{
    config::Settings,
    engine::domain::models::ExchangeName,
    exchange::{ExchangeClient, stream},
};
use std::{sync::Arc, time::Duration};
use tokio::sync::watch;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config: Settings = config::Config::builder()
        .add_source(config::File::with_name("config"))
        .build()?
        .try_deserialize()?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()?;
    let markets = cryptonite::config::monitored_markets();
    let btc = markets
        .iter()
        .position(|m| m.base.symbol == "BTC" && m.quote.symbol == "IRT")
        .unwrap();
    let eth = markets
        .iter()
        .position(|m| m.base.symbol == "ETH" && m.quote.symbol == "IRT")
        .unwrap();
    let (focus, rx) = watch::channel(Arc::new(markets[btc].clone()));
    let mut feeds = ExchangeName::ALL.map(|name| {
        let venue = Arc::new(ExchangeClient::from_settings(name, &config));
        (
            name,
            stream::subscribe(
                venue,
                http.clone(),
                markets.clone(),
                rx.clone(),
                config.market_data.websocket(name),
            ),
        )
    });
    let mut seen = [false; ExchangeName::COUNT];
    for sec in 1..=50 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if sec == 25 || sec == 35 {
            let at = if sec == 25 { eth } else { btc };
            focus.send_replace(Arc::new(markets[at].clone()));
            println!(
                "focus {}/IRT, ready venues {}",
                markets[at].base.symbol,
                feeds
                    .iter()
                    .filter(|(_, slots)| slots[at]
                        .borrow()
                        .current()
                        .is_some_and(|b| !b.bids.is_empty() && !b.asks.is_empty()))
                    .count()
            );
        }
        for (name, slots) in &mut feeds {
            let n = slots
                .iter()
                .filter(|s| {
                    let v = s.borrow();
                    v.current().is_some() && v.source.contains("WS")
                })
                .count();
            let v = slots[btc].borrow_and_update();
            let Some(book) = v.current() else {
                if sec % 10 == 0 {
                    println!("{sec}s {name:?} {:?}", v.error);
                }
                continue;
            };
            if let (Some(b), Some(a)) = (book.bids.first(), book.asks.first()) {
                let ok = if !config.market_data.websocket(*name) {
                    v.source == "REST"
                } else {
                    v.source == "WS"
                };
                if sec % 10 == 0 || ok && !seen[name.index()] {
                    println!(
                        "{sec}s {name:?} {} BTC/IRT bid={} ask={} depth={}/{} WS markets={n}",
                        v.source,
                        b.price,
                        a.price,
                        book.bids.len(),
                        book.asks.len()
                    );
                }
                seen[name.index()] |= ok;
            }
        }
    }
    anyhow::ensure!(
        seen.iter().all(|v| *v),
        "missing live BTC/IRT data: {seen:?}"
    );
    Ok(())
}
