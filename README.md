# Cryptonite

## What it does

Cryptonite finds spot arbitrage across exchanges. It can extend to any number of exchanges. It currently supports Nobitex, Wallex, and Bitpin.

It watches the same market on those three exchanges. The window shows order books, wallet balances, arbitrage opportunities, and orders Cryptonite sent.

An arbitrage opportunity is a buy on one exchange and a sell on another, after both trade fees. If the net percent is high enough, Cryptonite can place both legs. Dry run still updates books and opportunities, and it sends no orders.

## Stack

nsh draws the interface. Rust talks to the exchanges, finds arbitrage, and places orders. The UI asks Rust for live data and sends a few user actions back.

```mermaid
flowchart LR
  AppTsx[App.tsx TSX UI]
  FeedMod[cryptonite-tui Feed module]
  Engine[cryptonite Rust crate]
  Venues[Nobitex Wallex and Bitpin APIs]

  AppTsx -->|"nsh resources and Feed calls"| FeedMod
  FeedMod -->|"nsh Signals"| AppTsx
  FeedMod --> Engine
  Engine -->|"HTTP order books wallets orders"| Venues
```

## UI segments

The window has four panes.

```mermaid
flowchart TB
  subgraph Window["Cryptonite window"]
    direction TB
    subgraph TopRow[" "]
      direction LR
      OrderBook["Order book<br/>Exchange and pair<br/>Buy and sell prices"]
      Wallets["Wallets<br/>Exchange<br/>Balances"]
    end
    subgraph BottomRow[" "]
      direction LR
      Executions["Executions<br/>Orders and status<br/>Charge wallet prompt"]
      Opportunities["Opportunities<br/>Ranked arbitrage routes<br/>Expected gain"]
    end
  end
```

**Order book.** Choose an exchange and a pair. The pane lists buy prices and sell prices.

**Wallets.** Choose an exchange. The pane lists balances.

**Executions.** Lists orders Cryptonite placed and their status. If a wallet has no coin for a pair, the app asks you to charge that wallet.

**Opportunities.** Lists arbitrage routes, ranked by expected gain.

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

`config.toml` already holds exchange URLs, trade fees, the minimum net percent for an arbitrage leg, and the dry run flag. Set `dryrun = true` if you want books and opportunities without sending orders.

Create `.env.local` in the project root with the exchange keys. Wallet reads and live orders need these values.

```sh
NOBITEX_API_KEY=
NOBITEX_PRIVATE_KEY=
WALLEX_API_KEY=
BITPIN_API_KEY=
BITPIN_SECRET_KEY=
```

Start the app from the project root.

```sh
nsh run App.tsx --target tui
```

The first launch builds the Rust module. The four panes then appear in the terminal. Ctrl+C quits.
