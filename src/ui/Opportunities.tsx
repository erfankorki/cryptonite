import { effect, Scroll, signal, Text, View, type Accessor } from "nsh";
import { Dialog, Input, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { Feed, type ChargeTicket, type Opportunity, type OrderBooks } from "cryptonite-tui";

import { formatNumber } from "../util/number";
import {
  ActionButton,
  backdropClass,
  dialogClass,
  errorClass,
  fieldClass,
  mutedClass,
  tableBodyClass,
  tableCellTextClass,
  tableHeadRowClass,
  tableHeadTextClass,
  tableNumClass,
  tableRowClass,
} from "./controls";

function parseDec(text: string): number | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const value = Number(trimmed);
  return Number.isFinite(value) ? value : null;
}

function decText(value: number): string {
  return Number.isFinite(value) ? String(value) : "";
}

function edgeClass(value: string) {
  const amount = Number(value);
  return Number.isFinite(amount) && amount > 0 ? "text-up" : "text-foreground";
}

function execEdge(amountText: string, buyPriceText: string, sellPriceText: string, feeCostText: string) {
  const amount = parseDec(amountText);
  const ask = parseDec(buyPriceText);
  const bid = parseDec(sellPriceText);
  const fee = parseDec(feeCostText);
  if (amount === null || ask === null || bid === null || fee === null || ask === 0) {
    return { net: "", gain: "" };
  }
  const net = ((bid - ask) / ask) * 100 - fee;
  return { net: String(net), gain: String((ask * amount * net) / 100) };
}

function OpportunityRow(props: {
  row: Accessor<Opportunity>;
  dryRun: boolean;
  onManual: (row: Opportunity) => void;
  onCharge: (row: Opportunity, venue: string) => void;
}) {
  const row = props.row;
  return (
    <TableRow class={tableRowClass}>
      <TableCell class="w-0 flex-1 border-r border-border p-2">
        <Text class={`${tableCellTextClass} line-clamp-1`}>{row().route}</Text>
      </TableCell>
      <TableCell class="w-0 flex-1 border-r border-border p-2">
        <Text class={tableNumClass}>{formatNumber(row().amount)}</Text>
      </TableCell>
      <TableCell class="w-0 flex-1 border-r border-border p-2">
        <Text class={`${tableNumClass} text-down`}>{formatNumber(row().ask)}</Text>
      </TableCell>
      <TableCell class="w-0 flex-1 border-r border-border p-2">
        <Text class={`${tableNumClass} text-up`}>{formatNumber(row().bid)}</Text>
      </TableCell>
      <TableCell class="w-0 flex-1 border-r border-border p-2">
        <Text class={`flex-1 text-right text-sm font-mono ${edgeClass(row().netPercent)}`}>
          {formatNumber(row().netPercent, 2)}
        </Text>
      </TableCell>
      <TableCell class={`w-0 flex-1 p-2 ${props.dryRun ? "border-r border-border" : ""}`}>
        <Text class={`flex-1 text-right text-sm font-mono ${edgeClass(row().gain)}`}>
          {`${row().aboveGainThreshold ? "✓ " : ""}${formatNumber(row().gain, 2)}`}
        </Text>
      </TableCell>
      <If when={props.dryRun}>
        <TableCell class="w-44 shrink-0 p-2">
          <View class="gap-1">
            <ActionButton
              label="Manual Exec"
              variant="primary"
              size="compact"
              accessibilityLabel="Manual Exec"
              onPress={() => props.onManual(row())}
            />
            <ActionButton
              label={`Charge ${row().buy}`}
              size="compact"
              accessibilityLabel={`Charge ${row().buy}`}
              onPress={() => props.onCharge(row(), row().buy)}
            />
            <ActionButton
              label={`Charge ${row().sell}`}
              size="compact"
              accessibilityLabel={`Charge ${row().sell}`}
              onPress={() => props.onCharge(row(), row().sell)}
            />
          </View>
        </TableCell>
      </If>
    </TableRow>
  );
}

function LegForm(props: {
  title: string;
  side: "Buy" | "Sell";
  amountUnit: string;
  quote: string;
  amount: Accessor<string>;
  total: Accessor<string>;
  price: Accessor<string>;
  onAmount: (value: string) => void;
  onTotal: (value: string) => void;
  onPrice: (value: string) => void;
}) {
  const sideClass = props.side === "Buy" ? "text-sm font-semibold text-up" : "text-sm font-semibold text-down";
  return (
    <View class="flex-1 gap-1 rounded-md border border-border bg-card p-2">
      <View class="flex-row items-center gap-2">
        <Text class="text-sm font-semibold text-foreground">{props.title}</Text>
        <Text class={sideClass}>{props.side}</Text>
      </View>
      <Text class="text-xs text-muted-foreground">{`Amount (${props.amountUnit})`}</Text>
      <Input
        class={fieldClass}
        value={props.amount()}
        onChange={({ value }) => props.onAmount(value)}
        accessibilityLabel={`${props.title} ${props.side} amount`}
      />
      <Text class="text-xs text-muted-foreground">{`Total (${props.quote})`}</Text>
      <Input
        class={fieldClass}
        value={props.total()}
        onChange={({ value }) => props.onTotal(value)}
        accessibilityLabel={`${props.title} ${props.side} total`}
      />
      <Text class="text-xs text-muted-foreground">{`Price (${props.quote})`}</Text>
      <Input
        class={fieldClass}
        value={props.price()}
        onChange={({ value }) => props.onPrice(value)}
        accessibilityLabel={`${props.title} ${props.side} price`}
      />
    </View>
  );
}

export function Opportunities(props: {
  board: Accessor<OrderBooks>;
  dryRun: Accessor<boolean>;
}) {
  const open = signal(false);
  const error = signal("");
  const buy = signal("");
  const sell = signal("");
  const base = signal("");
  const quote = signal("");
  const buyAmount = signal("");
  const sellAmount = signal("");
  const buyTotal = signal("");
  const sellTotal = signal("");
  const buyPrice = signal("");
  const sellPrice = signal("");
  const feeCost = signal("");
  const chargeOpen = signal(false);
  const chargeBuy = signal("");
  const chargeSell = signal("");
  const chargeVenue = signal("");
  const chargeSide = signal<"Buy" | "Sell">("Buy");
  const chargeBase = signal("");
  const chargeQuote = signal("");
  const chargeAmount = signal("");
  const chargeTotal = signal("");
  const chargePrice = signal("");
  const chargeFee = signal("");
  const chargeCap = signal("");
  const chargeBid = signal("");
  const chargeDetail = signal("");
  const chargeCan = signal(false);
  const edge = () => execEdge(buyAmount(), buyPrice(), sellPrice(), feeCost());

  const syncFromAmount = (amountText: string) => {
    buyAmount.set(amountText);
    sellAmount.set(amountText);
    const amount = parseDec(amountText);
    if (amount === null) return;
    const ask = parseDec(buyPrice());
    const bid = parseDec(sellPrice());
    if (ask !== null) buyTotal.set(decText(amount * ask));
    if (bid !== null) sellTotal.set(decText(amount * bid));
  };

  const syncFromTotal = (totalText: string, priceText: string, setTotal: (value: string) => void) => {
    setTotal(totalText);
    const total = parseDec(totalText);
    const price = parseDec(priceText);
    if (total === null || price === null || price === 0) return;
    syncFromAmount(decText(total / price));
    setTotal(totalText);
  };

  const syncChargeAmount = (amountText: string) => {
    chargeAmount.set(amountText);
    const amount = parseDec(amountText);
    const price = parseDec(chargePrice());
    if (amount !== null && price !== null) chargeTotal.set(decText(amount * price));
    chargeCan.set(amount !== null && amount > 0);
  };

  const syncChargeTotal = (totalText: string) => {
    chargeTotal.set(totalText);
    const total = parseDec(totalText);
    const price = parseDec(chargePrice());
    if (total === null || price === null || price === 0) return;
    syncChargeAmount(decText(total / price));
    chargeTotal.set(totalText);
  };

  effect(() => {
    if (!props.dryRun() && open()) {
      open.set(false);
    }
    if (!props.dryRun() && chargeOpen()) {
      chargeOpen.set(false);
    }
  });

  const openManual = async (row: Opportunity) => {
    error.set("");
    try {
      const ticket = await Feed.previewManualExec(row.buy, row.sell);
      buy.set(ticket.buy);
      sell.set(ticket.sell);
      base.set(ticket.base);
      quote.set(ticket.quote);
      buyAmount.set(ticket.amount);
      sellAmount.set(ticket.amount);
      buyPrice.set(ticket.buyPrice);
      sellPrice.set(ticket.sellPrice);
      buyTotal.set(ticket.buyTotal);
      sellTotal.set(ticket.sellTotal);
      feeCost.set(ticket.feeCost);
      open.set(true);
    } catch (err) {
      error.set(String(err));
    }
  };

  const execute = async () => {
    error.set("");
    try {
      await Feed.executeManualExec(buy(), sell(), buyAmount(), buyPrice(), sellPrice());
      open.set(false);
    } catch (err) {
      error.set(String(err));
    }
  };

  const openCharge = async (row: Opportunity, venue: string) => {
    error.set("");
    try {
      const ticket: ChargeTicket = await Feed.previewChargeWallet(row.buy, row.sell, venue);
      chargeBuy.set(ticket.buy);
      chargeSell.set(ticket.sell);
      chargeVenue.set(ticket.venue);
      chargeSide.set(ticket.side === "Sell" ? "Sell" : "Buy");
      chargeBase.set(ticket.base);
      chargeQuote.set(ticket.quote);
      chargeAmount.set(ticket.amount);
      chargePrice.set(ticket.price);
      chargeTotal.set(ticket.total);
      chargeFee.set(ticket.fee);
      chargeCap.set(ticket.capPercent);
      chargeBid.set(ticket.bid);
      chargeDetail.set(ticket.detail);
      chargeCan.set(ticket.canExecute);
      chargeOpen.set(true);
    } catch (err) {
      error.set(String(err));
    }
  };

  const executeCharge = async () => {
    error.set("");
    try {
      await Feed.executeChargeWallet(
        chargeBuy(),
        chargeSell(),
        chargeVenue(),
        chargeAmount(),
        chargePrice(),
      );
      chargeOpen.set(false);
    } catch (err) {
      error.set(String(err));
    }
  };

  return (
    <View class="flex-1 gap-2">
      <If when={Boolean(error()) && !open() && !chargeOpen()}>
        <Text class={errorClass}>{error()}</Text>
      </If>
      <View class="flex-1">
        <TableHeader>
          <TableRow class={`border-l border-r border-t ${tableHeadRowClass}`}>
            <TableHead class="w-0 flex-1 border-r border-border px-2 py-1">
              <Text class={tableHeadTextClass}>Route</Text>
            </TableHead>
            <TableHead class="w-0 flex-1 border-r border-border px-2 py-1">
              <Text class={`${tableHeadTextClass} text-right`}>Amount</Text>
            </TableHead>
            <TableHead class="w-0 flex-1 border-r border-border px-2 py-1">
              <Text class={`${tableHeadTextClass} text-right`}>Ask</Text>
            </TableHead>
            <TableHead class="w-0 flex-1 border-r border-border px-2 py-1">
              <Text class={`${tableHeadTextClass} text-right`}>Bid</Text>
            </TableHead>
            <TableHead class="w-0 flex-1 border-r border-border px-2 py-1">
              <Text class={`${tableHeadTextClass} text-right`}>Net %</Text>
            </TableHead>
            <TableHead class={`w-0 flex-1 px-2 py-1 ${props.dryRun() ? "border-r border-border" : ""}`}>
              <Text class={`${tableHeadTextClass} text-right`}>{`Gain (${props.board().quote}) ↓`}</Text>
            </TableHead>
            <If when={props.dryRun()}>
              <TableHead class="w-44 shrink-0 px-2 py-1">
                <Text class={tableHeadTextClass}> </Text>
              </TableHead>
            </If>
          </TableRow>
        </TableHeader>
        <Scroll class="flex-1">
          <If
            when={props.board().opportunities.length > 0}
            else={<Text class={`p-2 ${mutedClass}`}>No opportunities yet</Text>}
          >
            <Table class="border-l border-r border-border">
              <TableBody>
                <Each of={props.board().opportunities} key="index">
                  {(row) => (
                    <OpportunityRow
                      row={row}
                      dryRun={props.dryRun()}
                      onManual={openManual}
                      onCharge={openCharge}
                    />
                  )}
                </Each>
              </TableBody>
            </Table>
          </If>
        </Scroll>
      </View>
      <Dialog
        open={open()}
        accessibilityLabel="Manual Exec"
        closeOnEscape
        closeOnBackdropPress
        backdropClass={backdropClass}
        class={`m-auto ${dialogClass}`}
        onOpenChange={({ open: next }) => open.set(next)}
      >
        <View class="gap-2">
          <View class="flex-row items-center gap-2">
            <Text class="flex-1 text-sm font-semibold text-foreground">Manual Exec</Text>
            <ActionButton label="Close" onPress={() => open.set(false)} />
          </View>
          <View class="flex-row gap-2">
            <LegForm
              title={`${buy()} ${base()}/${quote()}`}
              side="Buy"
              amountUnit={base()}
              quote={quote()}
              amount={buyAmount}
              total={buyTotal}
              price={buyPrice}
              onAmount={syncFromAmount}
              onTotal={(value) => syncFromTotal(value, buyPrice(), (next) => buyTotal.set(next))}
              onPrice={(value) => {
                buyPrice.set(value);
                const amount = parseDec(buyAmount());
                const price = parseDec(value);
                if (amount !== null && price !== null) buyTotal.set(decText(amount * price));
              }}
            />
            <LegForm
              title={`${sell()} ${base()}/${quote()}`}
              side="Sell"
              amountUnit={base()}
              quote={quote()}
              amount={sellAmount}
              total={sellTotal}
              price={sellPrice}
              onAmount={syncFromAmount}
              onTotal={(value) => syncFromTotal(value, sellPrice(), (next) => sellTotal.set(next))}
              onPrice={(value) => {
                sellPrice.set(value);
                const amount = parseDec(sellAmount());
                const price = parseDec(value);
                if (amount !== null && price !== null) sellTotal.set(decText(amount * price));
              }}
            />
          </View>
          <View class="flex-row items-center gap-4">
            <Text class="text-xs text-muted-foreground">Net %</Text>
            <Text class={`text-sm font-mono ${edgeClass(edge().net)}`}>
              {formatNumber(edge().net, 2)}
            </Text>
            <Text class="text-xs text-muted-foreground">{`Gain (${quote()})`}</Text>
            <Text class={`text-sm font-mono ${edgeClass(edge().gain)}`}>
              {formatNumber(edge().gain, 2)}
            </Text>
          </View>
          <If when={Boolean(error())}>
            <Text class={errorClass}>{error()}</Text>
          </If>
          <View class="items-center mt-4">
            <ActionButton
              label="Execute"
              variant="primary"
              accessibilityLabel="Execute"
              onPress={() => void execute()}
            />
          </View>
        </View>
      </Dialog>
      <Dialog
        open={chargeOpen()}
        accessibilityLabel="Charge wallet"
        closeOnEscape
        closeOnBackdropPress
        backdropClass={backdropClass}
        class={`m-auto ${dialogClass}`}
        onOpenChange={({ open: next }) => chargeOpen.set(next)}
      >
        <View class="gap-2">
          <View class="flex-row items-center gap-2">
            <Text class="flex-1 text-sm font-semibold text-foreground">Charge wallet</Text>
            <ActionButton label="Close" onPress={() => chargeOpen.set(false)} />
          </View>
          <Text class="text-xs text-muted-foreground">
            {chargeSide() === "Sell"
              ? `Sell ${chargeBase()}/${chargeQuote()} as taker. Cap ${formatNumber(chargeCap(), 2)}% below ask ${formatNumber(chargeBid())}. Fee ${formatNumber(chargeFee(), 2)}%.`
              : `Buy ${chargeBase()}/${chargeQuote()} as taker. Cap ${formatNumber(chargeCap(), 2)}% above bid ${formatNumber(chargeBid())}. Fee ${formatNumber(chargeFee(), 2)}%.`}
          </Text>
          <Text class="text-xs text-muted-foreground">{chargeDetail()}</Text>
          <LegForm
            title={`${chargeVenue()} ${chargeBase()}/${chargeQuote()}`}
            side={chargeSide()}
            amountUnit={chargeBase()}
            quote={chargeQuote()}
            amount={chargeAmount}
            total={chargeTotal}
            price={chargePrice}
            onAmount={syncChargeAmount}
            onTotal={syncChargeTotal}
            onPrice={(value) => {
              chargePrice.set(value);
              const amount = parseDec(chargeAmount());
              const price = parseDec(value);
              if (amount !== null && price !== null) chargeTotal.set(decText(amount * price));
            }}
          />
          <If when={Boolean(error())}>
            <Text class={errorClass}>{error()}</Text>
          </If>
          <View class="items-center mt-4">
            <ActionButton
              label="Execute"
              variant="primary"
              accessibilityLabel="Execute charge"
              disabled={!chargeCan()}
              onPress={() => void executeCharge()}
            />
          </View>
        </View>
      </Dialog>
    </View>
  );
}
