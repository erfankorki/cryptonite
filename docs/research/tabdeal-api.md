# Tabdeal API research (spot trading integration)

Research date: 2026-12-24. Scope: official Tabdeal sources only. No API keys or secrets were used. Private endpoints were probed only far enough to confirm auth gating (`401` / `code` 1100).

## Sources

| ID | Source | URL |
| --- | --- | --- |
| D | Official API docs (Slate HTML, Persian). HTTP `Last-Modified: Sun, 17 May 2026`. | https://docs.tabdeal.org/ |
| D-intro | Docs introduction | https://docs.tabdeal.org/#00d56275ee |
| D-sec | Security mechanisms | https://docs.tabdeal.org/#a792dd8d18 |
| D-auth | Authentication | https://docs.tabdeal.org/#d5c7d91f95 |
| D-status | Order statuses | https://docs.tabdeal.org/#ceb44f565c |
| D-types | Order types | https://docs.tabdeal.org/#3a20c7a357 |
| D-sides | Order sides | https://docs.tabdeal.org/#bf5483749b |
| D-new | Place order | https://docs.tabdeal.org/#1558024ba6 |
| D-get | Query order | https://docs.tabdeal.org/#8cb44706e1 |
| D-open | Open orders | https://docs.tabdeal.org/#5867fdca4f |
| D-popen | Paginated open orders | https://docs.tabdeal.org/#bf012439a3 |
| D-cancel | Cancel order | https://docs.tabdeal.org/#665cbbbf1e |
| D-all | All orders | https://docs.tabdeal.org/#3ad9ed1854 |
| D-nexp | Non-expired all orders | https://docs.tabdeal.org/#08d6667276 |
| D-cxlall | Cancel all open orders | https://docs.tabdeal.org/#c2a6ee1b1b |
| D-oco | Place OCO | https://docs.tabdeal.org/#1d7c6df2bb |
| D-trades | My trades | https://docs.tabdeal.org/#58d294ad4b |
| D-acct | Account info | https://docs.tabdeal.org/#b8e30cb936 |
| D-depth | Order book | https://docs.tabdeal.org/#89d8266ab8 |
| D-pubtr | Public trades | https://docs.tabdeal.org/#1c1d525b41 |
| D-ex | Market list / exchangeInfo | https://docs.tabdeal.org/#e626e3bd10 |
| D-ping | Ping | https://docs.tabdeal.org/#14a0fa0597 |
| D-time | Server time | https://docs.tabdeal.org/#eccc170557 |
| D-ws | Market websocket | https://docs.tabdeal.org/#ed2f16e162 |
| D-uws | User websocket | https://docs.tabdeal.org/#8c7a404ee7 |
| D-wal | Funding wallet | https://docs.tabdeal.org/#916036fdea |
| D-fapi | Professional leverage (FAPI) | https://docs.tabdeal.org/#7ff9f7558e |
| D-err | Errors | https://docs.tabdeal.org/#966dad8de5 |
| D-chg | Changelog | https://docs.tabdeal.org/#715d0e838e |
| P | Official Postman collection | https://github.com/Tabdeal-Exchange/tabdeal-api-postman |
| P-env | Postman environment (`domain`, `receive_window=5000`) | https://raw.githubusercontent.com/Tabdeal-Exchange/tabdeal-api-postman/master/Tabdeal-API-Postman.postman_environment.json |
| P-col | Postman collection JSON | https://raw.githubusercontent.com/Tabdeal-Exchange/tabdeal-api-postman/master/Tabdeal-API-Postman.postman_collection.json |
| PY | Official Python SDK source | https://github.com/Tabdeal-Exchange/tabdeal-python |
| PY-cli | `tabdeal/client.py` | https://raw.githubusercontent.com/Tabdeal-Exchange/tabdeal-python/master/tabdeal/client.py |
| PY-spot | `tabdeal/spot.py` | https://raw.githubusercontent.com/Tabdeal-Exchange/tabdeal-python/master/tabdeal/spot.py |
| PY-util | `tabdeal/utils.py` | https://raw.githubusercontent.com/Tabdeal-Exchange/tabdeal-python/master/tabdeal/utils.py |
| PYPI | Official package metadata (`tabdeal-python` 0.4.7, homepage GitHub above) | https://pypi.org/pypi/tabdeal-python/json |
| L | Live public REST, 2026-12-24 | https://api1.tabdeal.org/ |
| KEY | API key panel (login required; permissions UI not inspectable without an account) | https://tabdeal.org/panel/settings/api |

GitHub org `https://github.com/tabdeal` exists and currently lists **0 public repositories** (`https://api.github.com/orgs/Tabdeal`). Official client/collection live under the `Tabdeal-Exchange` user, which the docs themselves link. [D] [P]

No OpenAPI/Swagger JSON was linked from the docs HTML. [D]

---

## 1. Base URLs, environments, versioning

### REST

Official docs use host **`https://api1.tabdeal.org`**. [D-new] [D-ex]

- Public/read GETs: `https://api1.tabdeal.org/r/api/v1/...` [D-ex] [D-depth]
- Signed writes: `https://api1.tabdeal.org/api/v1/...` [D-new] [D-cancel]
- FAPI public: `https://api1.tabdeal.org/r/fapi/v1/...` [D-fapi]
- FAPI writes: `https://api1.tabdeal.org/fapi/v1/...` [D-fapi]
- Some FAPI account reads use `v3`: `/r/fapi/v3/account`, `/r/fapi/v3/balance`, `/r/fapi/v3/positionRisk` [D-fapi]

Official Python client default base is `https://api1.tabdeal.org`, with:

- writes: `{base}/api/v1/`
- reads: `{base}/r/api/v1/`
- FAPI writes: `{base}/fapi/`
- FAPI reads: `{base}/r/fapi/`

[PY-cli] [PY future.py via PY]

Postman environment `domain` is **`https://api.tabdeal.org`** (no `1`). [P-env]

Live check on 2026-12-24: both `https://api1.tabdeal.org/r/api/v1/ping` and `https://api.tabdeal.org/r/api/v1/ping` returned `{}`. Both hosts returned the same `BTCIRT` `exchangeInfo` payload. [L]

Live check: `GET https://api1.tabdeal.org/api/v1/exchangeInfo?symbol=BTCIRT` (no `/r/` prefix) also returned 200 with the same market object. Docs still document the `/r/` read prefix. [L] [D-ex]

Live check: `GET https://api1.tabdeal.org/api/v1/ping` also returned `{}`. [L]

### Websocket

- Spot market: `wss://api1.tabdeal.org/stream/` [D-ws]
- Spot user data: `wss://api1.tabdeal.org/stream/streams={listen_key}` [D-uws]
- FAPI stream: `wss://api1.tabdeal.org/special_margin/stream/` [D]
- FAPI broadcast: `wss://api1.tabdeal.org/special_margin/broadcast/` [D]

Python websocket default is `wss://api1.tabdeal.org/stream/`. [PY-cli]

### Environments

Docs, Postman, and the Python SDK document **production only**. No sandbox/testnet URL appears in those sources. [D] [P-env] [PY-cli]

### Versioning

Spot REST is **`v1`**. FAPI mixes `v1` and `v3`. Docs changelog versions (`0.6.0` … `0.9.0`) are documentation versions, not URL versions. Latest documented docs version is `0.9.0` (Ordibehesht 1405 / ~April–May 2026), which added FAPI. [D] [D-chg] [D-fapi]

---

## 2. Authentication

### Key issuance

Create API key + secret at https://tabdeal.org/panel/settings/api. [D-auth] Docs HTML footer also links that URL. [D]

The panel page requires login, so key permission checkboxes (trade vs read, IP whitelist) were **not** visible from public sources. [KEY]

### Security classes

| Mechanism | Requirements | Source |
| --- | --- | --- |
| `TRADE` | `api-key` **and** `signature` | [D-sec] |
| `USER` | `api-key` only | [D-sec] |
| `NONE` | nothing extra | [D-sec] |

`TRADE` endpoints require header:

```http
X-MBX-APIKEY: your_api_key
```

[D-auth]

Postman collection auth type is API key in header `X-MBX-APIKEY` with value `{{api-key}}`. [P-col]

Python sets `X-MBX-APIKEY` for `TRADE` and `USER_STREAM`. [PY-cli]

### HMAC / signature scheme

Docs procedure for `TRADE`: [D-auth]

1. Put the API key in `X-MBX-APIKEY`.
2. Append `timestamp` to the request parameters.
3. Encode **all** parameters as a query string, example form: `param_1=test_1&param_2=test_2&...&timestamp=1507725176595`.
4. HMAC-SHA256 that string with `api-secret`.
5. Append the digest as parameter `signature`.

Docs do **not** explicitly say hex vs Base64. Official implementations use **hex**:

- Python: `hmac.new(secret, urlencode(params), sha256).hexdigest()`, after inserting `timestamp = time.time() * 1000` and optional `recvWindow`. Signature is added **after** signing. [PY-cli]
- Postman Spot/Wallet/FAPI pre-request: `Date.now()` timestamp; build `key=value&...`; `CryptoJS.HmacSHA256(queryString, api_secret).toString()` (hex). Query string is **not** URL-encoded in the Postman script. [P-col]

FAPI TRADE uses the same spot scheme: `X-MBX-APIKEY` + `timestamp` + `signature`. [D-fapi]

### Timestamp / nonce / recvWindow

- `timestamp` is required on TRADE endpoints and must be **milliseconds**. Error `1210`: timestamp must be in milliseconds. [D-new] [D-err]
- Error `1101`: invalid timestamp, or more than **60 seconds ahead of server**, or outside the **receive window**. [D-err]
- Error `1102`: receive window invalid or **greater than 60000**. [D-err]
- Docs parameter tables for spot orders **omit** `recvWindow`. Postman sends `recvWindow` (environment default **5000**). Python sends `recvWindow` only if the client was constructed with `receive_window`. [D-new] [P-env] [P-col] [PY-cli]
- No nonce field is documented. Replay protection is timestamp + receive window. [D-auth] [D-err]
- Server time: `GET /r/api/v1/time` → `{"serverTime": <ms>}`. Live 2026-12-24: `{"serverTime":1798116370115}`. [D-time] [L]

### GET vs POST parameter placement

Python:

- GET/DELETE: signed params as **query string**
- POST/PUT: signed params as **form body** (`data=`)

[PY-cli]

Postman matches that: GET/DELETE query, POST/PUT formdata. [P-col]

Docs examples show full URLs with query strings even for some GET TRADE calls; they do not spell out form-vs-query for POST. Prefer the official client/Postman placement. [D-get] [PY-cli] [P-col]

### USER endpoints (listenKey)

`POST/PUT/DELETE /api/v1/userDataStream` are class `USER` (API key header, no HMAC in the docs table). [D-sec] [D-uws]

Live `POST /api/v1/userDataStream` with no key: HTTP 401 `{"code":1100,"msg":"Access denied."}`. [L]

### Permissions

Account payload includes `canTrade`, `canWithdraw`, `canDeposit`, and `permissions` (example `["SPOT"]`). [D-acct]

Docs do not list API-key permission scopes. Panel UI was not readable without login. [D] [KEY]

---

## 3. Rate limits

Docs do **not** publish numeric REST rate limits (no requests/minute, no weight table). [D]

Documented related facts:

- Error **`1216`**: “number of sent requests exceeded the allowed limit”. [D-err]
- Error **`1002`**: high order congestion (server). [D-err]
- FAPI market websocket: more than **50 markets** on one connection may disconnect; docs recommend a separate socket beyond 50. [D]
- Live public responses on 2026-12-24 did **not** include `X-MBX-USED-WEIGHT`, `Retry-After`, or similar rate-limit headers. [L]

Treat 1216 as the only official REST throttle signal until Tabdeal publishes numbers.

---

## 4. Market / symbol listing

### Endpoint

`GET https://api1.tabdeal.org/r/api/v1/exchangeInfo` `[NONE]` [D-ex]

Optional filters: `symbol`, `symbols`, `tabdealSymbol`, `tabdealSymbols`, `limit`. Docs say if none of the symbol filters are sent, **all markets** are returned. Docs also say `limit` max 1000, default 50. [D-ex]

Live 2026-12-24:

- No params: JSON **array of 1021** markets (limit default 50 was **not** applied). [L]
- `?limit=1`: still 1021 markets. [L]
- `?symbol=BTCIRT` or `?tabdealSymbol=BTC_IRT`: single object. [L]
- `symbols=["BTCIRT","MANAUSDT"]`: two markets. [L]

### Identifiers

There is **no numeric `market_id`**. Each market has: [D-ex] [L]

| Field | Meaning | Example |
| --- | --- | --- |
| `symbol` | concatenated, no underscore | `BTCIRT`, `BTCUSDT`, `USDTIRT` |
| `tabdealSymbol` | underscore form | `BTC_IRT`, `BTC_USDT`, `USDT_IRT` |
| `baseAsset` | coin ticker | `BTC` |
| `quoteAsset` | quote ticker | `IRT` or `USDT` |

Live quote distribution: **509 IRT**, **512 USDT**. No `IRR` quote or symbol. All 1021 were `status=TRADING`. [L]

Spot websocket topics use lowercase concatenated symbols: `btcusdt@depth@2000ms`, `usdtirt@depth@2000ms`. [D-ws]

### Live `BTCIRT` snapshot (filters change over time)

From `GET /r/api/v1/exchangeInfo?symbol=BTCIRT` on 2026-12-24: [L]

- `orderTypes`: `LIMIT`, `STOP_LOSS_LIMIT`, `MARKET`
- `quoteOrderQtyMarketAllowed`: `false`
- `PRICE_FILTER.tickSize`: `1`
- `LOT_SIZE.minQty`: `0.00000100`, `stepSize`: `0.00000001`
- `MIN_NOTIONAL.minNotional`: `50000` (IRT)
- `MARKET_LOT_SIZE.maxQty`: `2.44746532`

Docs sample values for the same market are older/different; **always read live `exchangeInfo`**. [D-ex] [L]

Live exception: `BTTCIRT` listed `orderTypes` `LIMIT`, `STOP_LOSS_LIMIT` only (no `MARKET`). [L]

### Other public market endpoints

- Depth: `GET /r/api/v1/depth` — `symbol` or `tabdealSymbol` required; `limit` default 50, max 5000. Live missing symbol: HTTP 400 `{"code":1203,"msg":"Either 'symbol' or 'tabdealSymbol' must be supplied"}`. [D-depth] [L]
- Public trades: `GET /r/api/v1/trades` — symbol required; `limit` default 50, max 1000. [D-pubtr]
- Ping / time: [D-ping] [D-time]

No documented REST ticker (`/ticker`, `/ticker/24hr`, `/ticker/price`). Live those paths returned HTTP 404 HTML. Use depth, trades, or websocket order book. [D] [L]

### FAPI symbols (if needed later)

Live FAPI `exchangeInfo` uses underscore symbols such as **`BTC_USDT`**, quote `USDT`, 131 markets. `?symbol=BTCUSDT` returned `{"symbols":[]}`. Depth with `BTCUSDT` returned `{"code":1208,"msg":"Invalid symbol"}`; `BTC_USDT` worked. Docs/Python samples still show `BTCUSDT`. [L] [D-fapi] [PY future.py]

---

## 5. Order placement

### Endpoint

**`POST https://api1.tabdeal.org/api/v1/order`** `[TRADE]` [D-new]

Python: `Spot.new_order(...)` → POST `order` on `/api/v1/`. [PY-spot] [PY-cli]

Postman: `POST {{domain}}/api/v1/order` as formdata. [P-col]

### Request fields

| Field | Required | Type | Notes | Source |
| --- | --- | --- | --- | --- |
| `side` | yes | ENUM | `BUY` or `SELL` | [D-new] [D-sides] |
| `type` | yes | ENUM | `MARKET`, `LIMIT`, or `STOP_LOSS_LIMIT` | [D-new] [D-types] |
| `quantity` | yes | DECIMAL | buy/sell amount | [D-new] |
| `timestamp` | yes | LONG | ms | [D-new] |
| `signature` | yes | STRING | HMAC hex | [D-new] [PY-cli] |
| `symbol` | one of symbol / tabdealSymbol | STRING | e.g. `BTCIRT` | [D-new] |
| `tabdealSymbol` | one of symbol / tabdealSymbol | STRING | e.g. `BTC_IRT` | [D-new] |
| `newClientOrderId` | no | STRING | unique per user | [D-new] |
| `price` | conditional | DECIMAL | required if `LIMIT` | [D-new] |
| `stopPrice` | conditional | DECIMAL | required if `STOP_LOSS_LIMIT` | [D-new] |
| `recvWindow` | not in docs table | | used by Postman/Python | [P-col] [PY-cli] |

Rules from docs: [D-new]

- Send **`symbol` or `tabdealSymbol`**. Difference is the `_` between assets.
- If `type=LIMIT`, `price` is required.
- If `type=STOP_LOSS_LIMIT`, `stopPrice` is required.
- Required fields also depend on `type`; `price` or `stopPrice` may become required.
- `newClientOrderId` must be unique per user. Duplicate → error `1213`. [D-err]

Official Python additionally requires **both `price` and `stopPrice`** for `STOP_LOSS_LIMIT`. MARKET requires neither. [PY-util]

Python MARKET path still sends `price=0` and `stopPrice=0` if omitted. [PY-spot]

### Identifier on the order

Use market symbol, **not** a numeric market id and **not** a bare coin ticker. `BTC` is not enough; use `BTCIRT` / `BTC_IRT` or `BTCUSDT` / `BTC_USDT`. [D-new] [D-ex]

Python helper: if the string contains `_`, send `tabdealSymbol`, else send `symbol`. [PY-util]

### Units, min/max, precision

- Docs describe `quantity` as “تعداد خرید یا فروش” (buy/sell quantity), i.e. **base-asset size**, not quote spend. [D-new]
- Live and docs: `quoteOrderQtyMarketAllowed: false` on spot markets. There is **no** documented `quoteOrderQty` field on spot `POST /order`. [D-ex] [L] [D-new]
- Per-market constraints come from `exchangeInfo.filters`: `PRICE_FILTER` (`minPrice`, `maxPrice`, `tickSize`), `PERCENT_PRICE`, `LOT_SIZE` (`minQty`, `stepSize`), `MIN_NOTIONAL`, `MARKET_LOT_SIZE` (`minQty`, `maxQty`, `stepSize`). Live markets also include `PRICE_FILTER_BY_SIDE`. [D-ex] [L]
- Precision fields: `baseAssetPrecision`, `quoteAssetPrecision`. [D-ex]
- Violation of market rules → error `1208`. [D-err]
- Insufficient balance → error `1218`. [D-err]

### Example success shape (docs)

Response includes `symbol`, `tabdealSymbol`, `orderId`, `clientOrderId`, `origQty`, `executedQty`, `status`, `type`, `side`, `fills[]`. Docs MARKET SELL example used `symbol='BTCIRT'`, `quantity="0.001"`. [D-new]

### Margin / FAPI (out of default spot path)

- Isolated margin place: `POST /api/v1/margin/order` plus required `borrow_quantity`. [D]
- FAPI place: `POST /fapi/v1/order`, types `LIMIT` and `MARKET` only; `timeInForce` `GTC`/`IOC`/`FOK`. [D-fapi]

---

## 6. Order types and time-in-force

### Spot

Supported types: **`LIMIT`**, **`MARKET`**, **`STOP_LOSS_LIMIT`**. [D-types]

Sides: **`BUY`**, **`SELL`**. [D-sides]

OCO is a separate endpoint (`POST /api/v1/order/oco`) combining a LIMIT and a STOP_LOSS_LIMIT. Live `ocoAllowed: true` on all 1021 spot markets. [D-oco] [L]

Spot docs **do not** list a `timeInForce` request parameter. [D-new]

User-stream sample includes `"f": "GTC"` labeled Time in force, so the matching engine/report uses TIF even though REST place-order docs omit the field. Treat spot TIF as **undocumented on REST**; do not assume IOC/FOK without a live test. [D-uws]

`icebergAllowed: false`, `allowTrailingStop: false` in docs sample and live `BTCIRT`. [D-ex] [L]

### FAPI

Types: `LIMIT`, `MARKET`. TIF: `GTC`, `IOC`, `FOK` (default `GTC`). Other TIF values “not supported yet”. [D-fapi]

---

## 7. Order status, cancel, open orders, history

### Status values

| Status | Meaning | Source |
| --- | --- | --- |
| `NEW` | created | [D-status] |
| `PARTIALLY_FILLED` | partially filled | [D-status] |
| `FILLED` | fully filled | [D-status] |
| `CANCELED` | canceled | [D-status] |
| `REJECTED` | rejected | [D-status] |

OCO list status: `EXECUTING`, `ALL_DONE`, `REJECT`. [D]

### Spot endpoints

| Action | Method + URL | Auth | Required extras | Source |
| --- | --- | --- | --- | --- |
| Query one | `GET /r/api/v1/order` | TRADE | `symbol` or `tabdealSymbol`; exactly one of `orderId` or `origClientOrderId` | [D-get] |
| Open orders | `GET /r/api/v1/openOrders` | TRADE | symbol optional; omit = all markets | [D-open] |
| Paginated open | `GET /r/api/v1/paginatedOpenOrders` | TRADE | optional `page` (default 1), `page_size` (default 100, max 500) | [D-popen] |
| Cancel one | `DELETE /api/v1/order` | TRADE | symbol; exactly one of `orderId` or `origClientOrderId` | [D-cancel] |
| All orders | `GET /r/api/v1/allOrders` | TRADE | symbol optional; `startTime`/`endTime`; `limit` default 50 max 1000 | [D-all] |
| Non-expired all | docs: `DELETE /api/v1/nonExpiredAllOrders` | TRADE | `startTime` not older than 1 day; default start = 1 day ago; `limit` default 50 max 1000 | [D-nexp] |
| Cancel all open | `DELETE /api/v1/openOrders` | TRADE | `symbol` or `tabdealSymbol` required; also cancels OCO | [D-cxlall] |
| My trades | `GET /r/api/v1/myTrades` | TRADE | symbol required; optional `orderId`, time range, `limit` | [D-trades] |

**Docs inconsistency:** “تمام سفارشات منقضی نشده” is labeled **DELETE**, but the Python sample is `client.get_non_expired_all_orders(...)` and the official client uses **GET** `nonExpiredAllOrders` on the **read** base URL (`/r/api/v1/`). Changelog describes it as a fetch API. Live unauthenticated GET `/r/api/v1/nonExpiredAllOrders` and DELETE `/api/v1/nonExpiredAllOrders` both returned 401/1100, so method cannot be confirmed without a key. Prefer the official Python client’s GET until verified with credentials. [D-nexp] [D-chg] [PY-cli] [L]

Cancel-all warning: if one cancel fails, remaining cancels are aborted; re-query open orders and retry. [D-cxlall]

`startTime`/`endTime` span max **90 days** (error `1207` on spot). [D-err]

Already canceled → `1215`. Unknown order → `1204`. [D-err]

---

## 8. Balances / account endpoints needed to trade

| Endpoint | Purpose | Source |
| --- | --- | --- |
| `GET /r/api/v1/account` `[TRADE]` | `canTrade`, commissions, `balances[]` with `asset`, `free`, `freeze` | [D-acct] |
| `GET /r/api/v1/asset/get-funding-asset` `[TRADE]` | funding wallet; optional `asset`; omit = all assets | [D-wal] |
| `GET /r/api/v1/myTrades` | fills | [D-trades] |

Account sample assets include `IRT` and `USDT`. Locked balance field is **`freeze`**, not Binance’s `locked`. [D-acct]

Changelog 0.6.0 says `POST r/api/v1/account` was added; current docs and Python use **GET**. Live unauthenticated GET and POST both returned 401/1100. Prefer current docs + Python: GET. [D-chg] [D-acct] [PY-spot] [L]

Postman wallet call uses `GET {{domain}}/api/v1/asset/get-funding-asset` (**without** `/r/`). Docs use `/r/api/v1/...`. Live unauthenticated GET on both paths returned 401/1100. [P-col] [D-wal] [L]

Minimum trading set: `exchangeInfo` + `account` (or funding wallet) + `POST /order` + open-order/cancel/query.

---

## 9. Mapping coins → orders

There is **no numeric market id**. [D-ex] [L]

Flow:

1. `GET /r/api/v1/exchangeInfo` (optionally filter). [D-ex]
2. Find the row where `baseAsset` equals the coin ticker (`BTC`) and `quoteAsset` is the desired quote (`IRT` or `USDT`). [L]
3. Take `symbol` (`BTCIRT`) or `tabdealSymbol` (`BTC_IRT`). [D-ex]
4. Read that row’s `filters` and `orderTypes`. [D-ex] [L]
5. `POST /api/v1/order` with `symbol=BTCIRT` **or** `tabdealSymbol=BTC_IRT`, plus `side`, `type`, `quantity`, and `price` if LIMIT. [D-new]
6. Confirm with `GET /r/api/v1/account` balances for `BTC` / `IRT`. [D-acct]

USDT vs IRT: same coin has two markets, e.g. `BTCUSDT` and `BTCIRT`. `USDTIRT` is the tether/toman market (`baseAsset=USDT`, `quoteAsset=IRT`). [L]

Bare ticker `BTC` is an **asset** (balances, funding wallet), not an order symbol. Error `1212` = asset not found; `1206` = market not found; `1211` = bad market-symbol structure. [D-err]

---

## 10. Error format and common codes

Failed requests return JSON `{ "code": <number>, "msg": "<string>" }`. [D-err]

Live examples: [L]

- 400 `{"code":1203,"msg":"Either 'symbol' or 'tabdealSymbol' must be supplied"}`
- 404 `{"code":1206,"msg":"Invalid symbol"}`
- 401 `{"code":1100,"msg":"Access denied."}`

Python maps 4xx to `ClientException(status, code, message, detail)` and 5xx to `ServerException`. [PYPI] [PY-cli]

### Server

| Code | Meaning | Source |
| --- | --- | --- |
| 1000 | unknown server error | [D-err] |
| 1001 | unknown server error | [D-err] |
| 1002 | high order congestion | [D-err] |
| 1003 | feature not available | [D-err] |

### Auth

| Code | Meaning | Source |
| --- | --- | --- |
| 1100 | missing signature/timestamp/api_key, or api_key does not exist | [D-err] |
| 1101 | bad timestamp, >60s ahead of server, or outside receive window | [D-err] |
| 1102 | receive window invalid or > 60000 | [D-err] |
| 1103 | invalid signature | [D-err] |

### Request / business

| Code | Meaning | Source |
| --- | --- | --- |
| 1200 | unknown client-side error | [D-err] |
| 1201 | invalid parameters | [D-err] |
| 1202 | invalid JSON | [D-err] |
| 1203 | required parameters missing | [D-err] |
| 1204 | order not found | [D-err] |
| 1205 | OCO not found | [D-err] |
| 1206 | market not found | [D-err] |
| 1207 | start/end span must be ≤ 90 days (spot). FAPI reuses 1207 for “futures not active” | [D-err] [D-fapi] |
| 1208 | order violates market rules | [D-err] |
| 1209 | bad OCO pricing | [D-err] |
| 1210 | timestamp must be milliseconds | [D-err] |
| 1211 | bad market symbol structure | [D-err] |
| 1212 | asset not found | [D-err] |
| 1213 | `clientOrderId` already used | [D-err] |
| 1214 | listenKey not found | [D-err] |
| 1215 | order already canceled | [D-err] |
| 1216 | rate limit exceeded | [D-err] |
| 1217 | HTTP method not allowed on this endpoint | [D-err] |
| 1218 | insufficient balance | [D-err] |

FAPI and isolated-margin codes are listed separately in the same errors section. [D-err]

---

## 11. Public vs private

**Public (`NONE`)** — no key: ping, time, depth, public trades, exchangeInfo. [D-sec] [D-ex]

**Private TRADE** — key + HMAC: orders, account, wallet, my trades, OCO management. [D-sec] [D-new] [D-acct]

**Private USER** — key only: user data stream listenKey. [D-sec] [D-uws]

Read vs write host prefix: GET often `/r/api/v1/`, POST/DELETE often `/api/v1/`. [D] [PY-cli]

---

## 12. Websocket streams (orders / tickers)

### Market order book (public)

Connect `wss://api1.tabdeal.org/stream/`, send:

```json
{ "method": "SUBSCRIBE", "params": ["usdtirt@depth@2000ms"], "id": 1 }
```

Topic form: `[symbol]@depth@2000ms` with lowercase concatenated symbol. Book is pushed every **2 seconds**. Success ack: `"result": null`. Payload event `depthUpdate` with bids `b`, asks `a`, symbol `s`. [D-ws]

Docs do **not** document a ticker/kline/trade websocket for spot. Only depth is listed under market websocket. [D-ws]

### User orders (private)

1. `POST /api/v1/userDataStream` `[USER]` → `{ "listenKey": "..." }` (valid 60 minutes; repeating POST extends the existing key). [D-uws]
2. Keepalive: `PUT /api/v1/userDataStream` with `listenKey`. [D-uws]
3. Close: `DELETE /api/v1/userDataStream`. [D-uws]
4. Connect `wss://api1.tabdeal.org/stream/streams={listen_key}`. [D-uws]

Order events: `e=executionReport` with side, type, TIF `f`, qty, price, status `X`, execution type `x` (`NEW`, `CANCELED`, `TRADE`, `TRIGGERRED`). OCO events: `e=listStatus`. [D-uws]

Python user socket uses query `?streams={listen_key}` on the same `/stream/` base. [PY-cli]

---

## 13. Quirks

1. **IRT vs IRR.** Quote asset is **`IRT`**. Live markets have no `IRR`. IRT prices are toman-scale (live BTCIRT depth around `1.41e10`). Docs never mention rial/`IRR`. Do not divide or multiply by 10 unless a separate product rule says so; the API unit is IRT. [D-ex] [L]
2. **Two spot symbol spellings.** `BTCIRT` (`symbol`) and `BTC_IRT` (`tabdealSymbol`). Send exactly one. [D-new]
3. **Quantity is base size.** `quantity` is buy/sell amount. `quoteOrderQtyMarketAllowed` is false on all live spot markets. Spot place-order docs have no `quoteOrderQty`. Market **buys still send base `quantity`**, not IRT/USDT spend. [D-new] [D-ex] [L]
4. **`freeze` not `locked`.** [D-acct]
5. **Read path prefix `/r/`.** Easy to miss when copying Binance-style paths. Some undocumented un-prefixed GETs still worked live. [D] [PY-cli] [L]
6. **Two REST hosts.** Docs/Python: `api1.tabdeal.org`. Postman: `api.tabdeal.org`. Both pinged successfully. [D] [P-env] [PY-cli] [L]
7. **`recvWindow` documented only in errors**, not in spot parameter tables. [D-err] [D-new]
8. **HMAC payload encoding differs** between Python (`urlencode`) and Postman (raw `key=value`). Sign the exact string you send. [PY-cli] [P-col]
9. **STOP_LOSS_LIMIT:** docs require `stopPrice`; official Python also requires `price`. [D-new] [PY-util]
10. **Spot TIF** appears on user websocket (`GTC`) but not on REST place-order docs. [D-uws] [D-new]
11. **`nonExpiredAllOrders` HTTP method** disagrees between docs (DELETE) and official Python (GET). [D-nexp] [PY-cli]
12. **`exchangeInfo` `limit` default 50** in docs did not apply live; unfiltered call returned all 1021 markets. [D-ex] [L]
13. **Docs samples are stale** versus live filters/prices. [D-ex] [L]
14. **FAPI symbol form** live is `BTC_USDT`; docs samples use `BTCUSDT`. [L] [D-fapi]
15. **No REST ticker** in official docs; live ticker paths 404. [D] [L]
16. **Header name is Binance-like** (`X-MBX-APIKEY`) even though this is Tabdeal. [D-auth]
17. **Cancel-all is not atomic** if one cancel fails. [D-cxlall]
18. **listenKey TTL 60 minutes.** [D-uws]
19. Docs sample `myTrades.quoteQty` values look inconsistent with `price * qty`; do not treat samples as live math. [D-trades]
20. Changelog once said account was POST; current contract is GET. [D-chg] [D-acct]

---

## Integration blockers / gaps

- Numeric REST rate limits are unpublished. [D]
- API-key permission model (trade enable, IP bind) is behind login. [KEY]
- Spot REST `timeInForce` is undocumented. [D-new]
- `recvWindow` is implied by errors and official clients, not by the auth tutorial. [D-auth] [D-err]
- `nonExpiredAllOrders` method is inconsistent across official sources. [D-nexp] [PY-cli]
- Private order/account behavior was not exercised with credentials (by design). Auth scheme itself is documented and implemented in official clients. [D-auth] [PY-cli]
- No sandbox. [D]

Auth is **not** unclear: HMAC-SHA256 + `X-MBX-APIKEY` + millisecond `timestamp` is specified in docs and both official clients.

---

## Spot trading cheat-sheet

```
Base:     https://api1.tabdeal.org
Public:   GET  /r/api/v1/exchangeInfo
          GET  /r/api/v1/depth?symbol=BTCIRT
          GET  /r/api/v1/time
Auth:     Header X-MBX-APIKEY
          timestamp=<ms>
          signature=hex(HMAC_SHA256(secret, query_string_including_timestamp[_and_recvWindow]))
Account:  GET  /r/api/v1/account
Place:    POST /api/v1/order
          required: side, type, quantity, timestamp, signature, (symbol|tabdealSymbol)
          LIMIT also needs price
          STOP_LOSS_LIMIT needs stopPrice (Python also sends price)
Cancel:   DELETE /api/v1/order
Open:     GET  /r/api/v1/openOrders
Map coin: exchangeInfo.baseAsset + quoteAsset → symbol (BTC + IRT → BTCIRT)
```
