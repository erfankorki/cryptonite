# Cryptonite

## What it does

Cryptonite finds spot arbitrage across exchanges. It can extend to any number of exchanges. It currently supports Nobitex, Wallex, Bitpin, Ramzinex, Tabdeal, and AbanTether.

It compares the selected market across supported exchanges. The quote is USDT or IRT. IRT books, wallets, and orders are shown in toman. Nobitex and Ramzinex speak rial on the API; Cryptonite converts those prices and balances by ten at the adapter. The window shows order books, wallet balances, arbitrage opportunities, and orders Cryptonite sent.

An arbitrage opportunity is a buy on one exchange and a sell on another, after both trade fees. If the net percent is high enough, Cryptonite can place both legs. Dry run still updates books and opportunities, and it sends no automatic orders. While Dry run is on, Manual Exec on an opportunity can still place that pair. Charge is a separate manual inventory conversion, not a third arbitrage leg. It can sell base on the buy venue or buy base on the sell venue when exactly one side lacks funding for the proposed size.

![Cryptonite console with order book, wallets, executions, and opportunities](docs/console.png)

## Stack

nsh draws the interface. Rust talks to the exchanges, finds arbitrage, and places orders. The UI asks Rust for live data and sends a few user actions back.

```mermaid
flowchart LR
  AppTsx[App.tsx TSX UI]
  FeedMod[cryptonite-tui Feed module]
  Engine[cryptonite Rust crate]
  Venues[Nobitex Wallex Bitpin Ramzinex Tabdeal and AbanTether APIs]

  AppTsx -->|"nsh resources and Feed calls"| FeedMod
  FeedMod -->|"nsh Signals"| AppTsx
  FeedMod --> Engine
  Engine -->|"WebSocket depth and REST APIs"| Venues
```

## UI segments

The window has four panes.

```mermaid
flowchart TB
  subgraph window [Cryptonite window]
    subgraph top [ ]
      direction LR
      OrderBook[Order book]
      Wallets[Wallets]
    end
    subgraph bottom [ ]
      direction LR
      Executions[Executions]
      Opportunities[Opportunities]
    end
  end
```

**Order book.** Choose an exchange, a base, and a quote (USDT or IRT). The pane lists buy prices and sell prices.

**Wallets.** Choose an exchange. The pane lists balances, including USDT and IRT cash.

**Executions.** Lists orders Cryptonite placed and their status. Cancelled and Partial arbitrage rows have Retry, which places that same leg again for the unfilled amount after checking funds. Charge rows show filled quantity and separate inventory accounting; reopen Charge to calculate any remaining deficit. If a wallet has no coin for a pair, the app asks you to charge that wallet. The Dry run switch stops automatic orders for this session. Automatic orders also stop when `config.toml` has `dryrun = true`.

**Opportunities.** Lists arbitrage routes, ranked by expected gain. When Dry run is on, each row has Manual Exec. That opens the buy and sell forms for the pair, prefilled with the size auto execution would have sent. Execute places those two orders from the dialog values. Venue size rules load when the feed starts, so the first Manual Exec does not wait on those catalogs. Charge opens an immutable plan based on the actual wallet deficit, depth, venue steps, and conservative fee bounds; both wallets must be fresh. It rejects a plan when both sides need funding for the proposed size or the charge costs more than half the conservative incremental arbitrage gain. The budget is an opportunity-based spending ceiling, not a promise of profit. Confirmation uses a one-time plan ID bound to the market and expires after 10 seconds. Changed terms require a new preview.

**Charge execution and accounting.** The app reserves both affected assets per venue across all local executions. Reservations remain until terminal order status and a wallet fetch started after completion; a partial Charge waits for its credit to appear. Charge uses a marketable limit with a two-second fill window after acceptance, then requests cancellation until terminal; this is not native IOC. An uncertain submission keeps its reservation for the session and must be checked on the exchange before restarting. No follow-up arbitrage is automatically submitted by Charge. Its execution row shows a reference-cost estimate scaled to confirmed filled size and observed wallet deltas after reconciliation, separately from arbitrage. Wallet deltas are not trade receipts and can be affected by external account activity. The app does not currently have persistent execution history or verified actual fee/average execution prices for every venue.

## Future plans

- Rebalancing wallets between exchanges
- Live total asset display
- Realized PnL

## Install and run

You need Rust and the nsh CLI.

Install Rust with rustup from https://rustup.rs.

Install nsh on macOS or Linux.

```sh
curl -fsSL https://nsh.dev/install.sh | sh
```

Clone the repo and open the project directory.

`config.toml` already holds exchange URLs, trade fees, the minimum net percent for an arbitrage leg, and the dry run flag. Set `dryrun = true` if you want books and opportunities without automatic orders. The Executions pane Dry run switch does the same for the current session. Automatic orders stop when that switch or `dryrun` is true. Manual Exec on an opportunity can still place that pair while Dry run is on. Charge can still place the buy-venue sell or the sell-venue buy while Dry run is on.

Create `.env.local` in the project root with the exchange keys. Wallet reads and live orders need these values.

```sh
NOBITEX_API_KEY=
NOBITEX_PRIVATE_KEY=
WALLEX_API_KEY=
BITPIN_API_KEY=
BITPIN_SECRET_KEY=
RAMZINEX_API_KEY=
RAMZINEX_SECRET_KEY=
TABDEAL_API_KEY=
TABDEAL_SECRET_KEY=
ABANTETHER_API_KEY=
```

Get the [AbanTether API key](https://docs.abantether.ir/#generate-token) from your account and put it in `.env.local`. The client sends the raw key in the `Authorization` header for private requests. Revoke a compromised key in account security.

Start the app from the project root.

```sh
nsh run App.tsx --target tui
```

The first launch builds the Rust module. The four panes then appear in the terminal. Ctrl+C quits.

## Live order books

The feed subscribes to the configured bases in `src/config/mod.rs` across IRT and USDT. Switching markets reuses the latest books. The opportunities pane and the execution supervisor use only the selected market. Background subscriptions never initiate orders.

The exchange selector shows the current source. **WS** means both sides came from the socket. **REST** means an HTTP snapshot. **WS+REST** means one Wallex side has updated since the last HTTP snapshot. AbanTether shares a single OTC ticker request across the IRT markets.

Nobitex, Wallex, Bitpin, Ramzinex and Tabdeal use public WebSockets by default. To force REST for one venue, set its value under `[market_data.sources]` in `config.toml` to `"polling"` and restart. REST also seeds quiet books and covers outages. Each streaming venue has a separate HTTP depth queue with at least 1.1 seconds between starts. The selected market has priority. The feed discards disconnected socket books, reconnects with backoff and subscribes again. WS books expire after 30 seconds without a fresh snapshot of both sides. REST-only snapshots expire after 8 seconds.

Run a 50-second public depth check from the project root. It reads no wallet data and starts no execution tasks. It reports BTC/IRT prices, the number of markets receiving socket data and cache readiness when switching to ETH/IRT and back. The command exits with an error if a venue never produces both sides of BTC/IRT from its configured source.

```sh
cargo run --example depth
```

## AbanTether OTC

Choose **IRT** as the quote. AbanTether shows one ask at the customer's buy price and one bid at the customer's sell price. USDT-quoted books stay empty. The list of base assets is unchanged.

The quantity at each price estimates the maximum order size. It does not guarantee a fill. When available, the client divides the side's private `irt_max_trade` by its IRT price. For public estimates it divides `buy_max` or `sell_max` by `tether_price`, assuming the public caps are in USDT. The client refreshes coin metadata and side limits after 30 seconds. The OTC ticker supplies the IRT prices on every book poll.

The configured fee `trade_fees.abantether = 0.4` means 0.4% per AbanTether leg. Check this estimate against your account. A limit buy sends the amount times the limit price in toman. A sell sends the base quantity. The fee estimate does not increase order size.

Without a key, public prices and opportunities still work. If either wallet is unavailable, Manual Exec starts at zero. **Dry run still allows real manual orders.** Overriding zero when one exchange is unavailable can leave only one leg filled. After the 20-second window, the client requests cancellation and checks the final filled base amount. Retry resubmits that order's remaining quantity.
