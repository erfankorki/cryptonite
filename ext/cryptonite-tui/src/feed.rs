use std::{sync::Arc, time::Duration};

use cryptonite::config::Settings;
use cryptonite::engine::domain::models::{ExchangeName, Market, OrderBook, Wallet};
use cryptonite::exchange::{ExchangeClient, ExchangeError, MarketData, WalletData};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

pub struct Update {
    pub market: Arc<Market>,
    pub name: ExchangeName,
    pub result: Result<OrderBook, ExchangeError>,
}

pub struct WalletUpdate {
    pub name: ExchangeName,
    pub result: Result<Wallet, ExchangeError>,
}

const POLL_EVERY: Duration = Duration::from_secs(2);
const WALLET_POLL_EVERY: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

pub fn start(
    settings: Settings,
    mut selection: watch::Receiver<Arc<Market>>,
) -> std::io::Result<(mpsc::Receiver<Update>, mpsc::Receiver<WalletUpdate>)> {
    let (tx, rx) = mpsc::channel(8);
    let (wallet_tx, wallet_rx) = mpsc::channel(8);

    std::thread::Builder::new()
        .name("cryptonite-feed".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("cryptonite feed runtime");
            runtime.block_on(async move {
                let client = reqwest::Client::builder()
                    .timeout(REQUEST_TIMEOUT)
                    .build()
                    .expect("cryptonite http client");
                for name in ExchangeName::ALL {
                    let wallet_tx = wallet_tx.clone();
                    let client = client.clone();
                    let exchange = ExchangeClient::from_settings(name, &settings);
                    tokio::spawn(async move {
                        loop {
                            let result = exchange.get_wallet_data(&client).await;
                            if wallet_tx
                                .send(WalletUpdate { name, result })
                                .await
                                .is_err()
                            {
                                break;
                            }
                            tokio::time::sleep(WALLET_POLL_EVERY).await;
                        }
                    });
                }
                drop(wallet_tx);
                loop {
                    let market = selection.borrow_and_update().clone();
                    let mut polls = JoinSet::new();
                    for name in ExchangeName::ALL {
                        let tx = tx.clone();
                        let client = client.clone();
                        let market = market.clone();
                        let exchange = ExchangeClient::from_settings(name, &settings);
                        polls.spawn(async move {
                            loop {
                                let result = exchange.get_order_book(&client, &market).await;
                                let update = Update {
                                    market: market.clone(),
                                    name,
                                    result,
                                };
                                if tx.send(update).await.is_err() {
                                    break;
                                }
                                tokio::time::sleep(POLL_EVERY).await;
                            }
                        });
                    }

                    tokio::select! {
                        changed = selection.changed() => {
                            if changed.is_err() {
                                break;
                            }
                        }
                        _ = tx.closed() => break,
                    }
                }
            });
        })?;

    Ok((rx, wallet_rx))
}
