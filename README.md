# Cryptonite

## What it does

Cryptonite finds spot arbitrage across exchanges. It can extend to any number of exchanges. It currently supports Nobitex, Wallex, Bitpin, Ramzinex, and Tabdeal.

It watches the same market on those five exchanges. The quote is USDT or IRT. IRT books, wallets, and orders are shown in toman. Nobitex and Ramzinex speak rial on the API; Cryptonite converts those prices and balances by ten at the adapter. The window shows order books, wallet balances, arbitrage opportunities, and orders Cryptonite sent.

An arbitrage opportunity is a buy on one exchange and a sell on another, after both trade fees. If the net percent is high enough, Cryptonite can place both legs. Dry run still updates books and opportunities, and it sends no automatic orders. While Dry run is on, Manual Exec on an opportunity can still place that pair. If the buy venue has no quote, Charge can taker-sell base there. If the sell venue has no base, Charge can taker-buy that coin there. Either fill keeps at least half the net.

![Cryptonite console with order book, wallets, executions, and opportunities](docs/console.png)

## Stack

nsh draws the interface. Rust talks to the exchanges, finds arbitrage, and places orders. The UI asks Rust for live data and sends a few user actions back.

```mermaid
flowchart LR
  AppTsx[App.tsx TSX UI]
  FeedMod[cryptonite-tui Feed module]
  Engine[cryptonite Rust crate]
  Venues[Nobitex Wallex Bitpin Ramzinex and Tabdeal APIs]

  AppTsx -->|"nsh resources and Feed calls"| FeedMod
  FeedMod -->|"nsh Signals"| AppTsx
  FeedMod --> Engine
  Engine -->|"HTTP order books wallets orders"| Venues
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

**Executions.** Lists orders Cryptonite placed and their status. Cancelled and Partial rows have Retry, which places that same leg again for the unfilled amount. If a wallet has no coin for a pair, the app asks you to charge that wallet. The Dry run switch stops automatic orders for this session. Automatic orders also stop when `config.toml` has `dryrun = true`.

**Opportunities.** Lists arbitrage routes, ranked by expected gain. When Dry run is on, each row has Manual Exec. That opens the buy and sell forms for the pair, prefilled with the size auto execution would have sent. Execute places those two orders from the dialog values. Venue size rules load when the feed starts, so the first Manual Exec does not wait on those catalogs. If a venue wallet is ready and the coin that leg needs is zero, a Charge button for that exchange sits under Manual Exec. Buy-venue Charge opens a one-leg sell, prefilled by walking the cached bids. The limit is the worst bid needed, floored at half the net below the arb buy ask. Sell-venue Charge opens a one-leg buy, prefilled by walking the cached asks. The limit is the worst ask needed, capped at half the net above the arb sell bid. Execute places that one order from the dialog values after the same cap check.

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
```

Start the app from the project root.

```sh
nsh run App.tsx --target tui
```

The first launch builds the Rust module. The four panes then appear in the terminal. Ctrl+C quits.
