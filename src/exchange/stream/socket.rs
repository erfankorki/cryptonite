use super::{Change, Event};
use crate::engine::domain::models::{ExchangeName, ExchangeName::*, Market, OrderBookItem};
use crate::exchange::{
    ExchangeClient,
    clients::parse_json_decimal,
    helper::{from_wire_price, market_param},
    ramzinex,
};

use std::{collections::HashMap, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::{
    sync::mpsc,
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message, client::IntoClientRequest, handshake::derive_accept_key, protocol::Role,
    },
};

// Use the same HTTPS proxy and system trust store as the REST client.
async fn connect(url: &str) -> Result<WebSocketStream<reqwest::Upgraded>> {
    let request = url.into_client_request()?;
    let expected = derive_accept_key(request.headers()["sec-websocket-key"].as_bytes());
    let http = Client::builder()
        .http1_only()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let response = http
        .get(url.replacen("wss://", "https://", 1))
        .headers(request.headers().clone())
        .send()
        .await?;
    ensure!(
        response.status() == reqwest::StatusCode::SWITCHING_PROTOCOLS,
        "upgrade HTTP {}",
        response.status()
    );
    let headers = response.headers();
    ensure!(
        headers
            .get("sec-websocket-accept")
            .is_some_and(|v| v == expected.as_str())
            && headers
                .get("upgrade")
                .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"))
            && headers
                .get("connection")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v
                    .split(',')
                    .any(|t| t.trim().eq_ignore_ascii_case("upgrade")))
            && !headers.contains_key("sec-websocket-extensions")
            && !headers.contains_key("sec-websocket-protocol"),
        "invalid WebSocket handshake"
    );
    Ok(WebSocketStream::from_raw_socket(response.upgrade().await?, Role::Client, None).await)
}

fn endpoint(name: ExchangeName) -> &'static str {
    match name {
        Nobitex => "wss://ws.nobitex.ir/connection/websocket",
        Wallex => "wss://api.wallex.ir/connection/websocket",
        Ramzinex => "wss://websocket.ramzinex.ir/websocket",
        Bitpin => "wss://centrifugo.bitpin.ir/connection/websocket",
        Tabdeal => "wss://api1.tabdeal.org/stream/",
        AbanTether => unreachable!(),
    }
}

async fn topics(
    venue: &ExchangeClient,
    http: &Client,
    markets: &[Market],
) -> Result<Vec<(String, usize)>> {
    let mut topics = Vec::new();
    for (i, m) in markets.iter().enumerate() {
        let symbol = market_param(venue.name, m);
        let topic = match venue.name {
            Nobitex => format!("public:orderbook-{symbol}"),
            Wallex => {
                topics.push((format!("orderbook:{symbol}@buyDepth"), i));
                format!("orderbook:{symbol}@sellDepth")
            }
            Bitpin => format!("orderbook:{symbol}"),
            Ramzinex => {
                let id = match ramzinex::pair_id(http, &venue.public_url, m).await {
                    Ok(id) => id,
                    Err(crate::exchange::ExchangeError::Api(s))
                        if s.starts_with("ramzinex has no") =>
                    {
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                };
                format!("orderbook:{id}")
            }
            Tabdeal => format!("{}@depth@2000ms", symbol.to_ascii_lowercase()),
            AbanTether => unreachable!(),
        };
        topics.push((topic, i));
    }
    ensure!(!topics.is_empty(), "no supported markets");
    Ok(topics)
}

fn levels(name: ExchangeName, m: &Market, v: &Value, bids: bool) -> Result<Vec<OrderBookItem>> {
    let mut out = Vec::new();
    for row in v.as_array().context("missing depth array")? {
        let (p, q) = if name == Wallex {
            (&row["price"], &row["quantity"])
        } else {
            (&row[0], &row[1])
        };
        let price = from_wire_price(name, m, parse_json_decimal(p).context("invalid price")?);
        let quantity = parse_json_decimal(q).context("invalid quantity")?;
        ensure!(
            price.is_sign_positive() && !price.is_zero() && !quantity.is_sign_negative(),
            "invalid level"
        );
        if !quantity.is_zero() {
            out.push(OrderBookItem { price, quantity });
        }
    }
    out.sort_by_key(|item| item.price);
    if bids {
        out.reverse();
    }
    Ok(out)
}

pub(super) fn decode(name: ExchangeName, m: &Market, topic: &str, data: &Value) -> Result<Change> {
    let unpacked;
    let data = if let Some(s) = data.as_str() {
        unpacked = serde_json::from_str(s)?;
        &unpacked
    } else {
        data
    };
    let (b, a) = match name {
        Wallex => {
            let bids = topic.ends_with("@buyDepth");
            return Ok(Change::Side(bids, levels(name, m, &data["message"], bids)?));
        }
        Ramzinex => ("buys", "sells"),
        Tabdeal => {
            ensure!(
                data["s"] == market_param(name, m) && data["e"] == "depthUpdate",
                "unexpected depth stream"
            );
            ("b", "a")
        }
        Nobitex | Bitpin => ("bids", "asks"),
        AbanTether => unreachable!(),
    };
    Ok(Change::Both(
        levels(name, m, &data[b], true)?,
        levels(name, m, &data[a], false)?,
    ))
}

pub(super) async fn run(
    venue: &ExchangeClient,
    http: &Client,
    markets: &[Market],
    tx: mpsc::Sender<Event>,
) {
    let mut delay = 1;
    while !tx.is_closed() {
        let start = tokio::time::Instant::now();
        if let Err(e) = session(venue, http, markets, &tx).await
            && tx.send(Event::Down(format!("{e:#}"))).await.is_err()
        {
            break;
        }
        if start.elapsed() > Duration::from_secs(60) {
            delay = 1;
        }
        sleep(Duration::from_secs(delay)).await;
        delay = (delay * 2).min(30);
    }
}

async fn session(
    venue: &ExchangeClient,
    http: &Client,
    markets: &[Market],
    tx: &mpsc::Sender<Event>,
) -> Result<()> {
    let name = venue.name;
    let topics = topics(venue, http, markets).await?;
    let lookup: HashMap<_, _> = topics.iter().cloned().collect();
    let mut ws = timeout(Duration::from_secs(15), connect(endpoint(name))).await??;
    let tab = name == Tabdeal;
    let open = if tab {
        json!({"method":"SUBSCRIBE","params":topics.iter().map(|t|&t.0).collect::<Vec<_>>(),"id":1})
    } else {
        json!({"connect":{},"id":1})
    };
    ws.send(Message::text(open.to_string())).await?;
    let mut connected = tab;
    loop {
        let wait = if connected { 45 } else { 12 };
        let frame = timeout(Duration::from_secs(wait), ws.next())
            .await
            .context("socket idle")?
            .context("socket closed")??;
        let text = match frame {
            Message::Text(t) => t,
            Message::Ping(_) => {
                ws.flush().await?;
                continue;
            }
            Message::Pong(_) => continue,
            _ => bail!("unexpected socket frame or close"),
        };
        for line in text.lines().filter(|l| !l.is_empty()) {
            let msg: Value = serde_json::from_str(line)?;
            if msg.as_object().is_some_and(|o| o.is_empty()) {
                ws.send(Message::text("{}")).await?;
                continue;
            }
            if msg.get("error").is_some() || msg.get("code").is_some() {
                if !tab
                    && let Some(id) = msg["id"].as_u64().and_then(|i| i.checked_sub(2))
                    && let Some((_, i)) = topics.get(id as usize)
                {
                    tx.send(Event::Invalid(
                        *i,
                        format!("subscription rejected: {}", msg["error"]),
                    ))
                    .await?;
                    continue;
                }
                bail!("socket rejected request: {msg}");
            }
            if !connected && msg.get("connect").is_some() {
                connected = true;
                let commands = topics
                    .iter()
                    .enumerate()
                    .map(|(i, (topic, _))| {
                        json!({"id":i+2,"subscribe":{"channel":topic}}).to_string()
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                ws.send(Message::text(commands)).await?;
                continue;
            }
            let push = &msg["push"];
            if push.get("disconnect").is_some() || push.get("unsubscribe").is_some() {
                bail!("server disconnected subscription");
            }
            let (channel, data) = if tab {
                (&msg["stream"], &msg["data"])
            } else {
                (&push["channel"], &push["pub"]["data"])
            };
            let Some(topic) = channel.as_str() else {
                continue;
            };
            let Some(&i) = lookup.get(topic) else {
                continue;
            };
            let event = match decode(name, &markets[i], topic, data) {
                Ok(change) => Event::Data(i, change),
                Err(e) => Event::Invalid(i, e.to_string()),
            };
            tx.send(event).await?;
        }
    }
}
