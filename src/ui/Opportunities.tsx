import { effect, Scroll, signal, Text, View, type Accessor } from "nsh";
import { Button, Dialog, Input, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { Feed, type Opportunity, type OrderBooks } from "cryptonite-tui";

import { formatNumber } from "../util/number";

function parseDec(text: string): number | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const value = Number(trimmed);
  return Number.isFinite(value) ? value : null;
}

function decText(value: number): string {
  return Number.isFinite(value) ? String(value) : "";
}

function OpportunityRow(props: {
  row: Accessor<Opportunity>;
  dryRun: boolean;
  onManual: (row: Opportunity) => void;
}) {
  const row = props.row;
  return (
    <TableRow class="border-b">
      <TableCell class="w-0 flex-1 border-r p-2">
        <Text class="flex-1">{row().route}</Text>
      </TableCell>
      <TableCell class="w-0 flex-1 border-r p-2">
        <Text class="flex-1 text-right">{formatNumber(row().amount)}</Text>
      </TableCell>
      <TableCell class="w-0 flex-1 border-r p-2">
        <Text class="flex-1 text-right">{formatNumber(row().ask)}</Text>
      </TableCell>
      <TableCell class="w-0 flex-1 border-r p-2">
        <Text class="flex-1 text-right">{formatNumber(row().bid)}</Text>
      </TableCell>
      <TableCell class="w-0 flex-1 border-r p-2">
        <Text class="flex-1 text-right">{formatNumber(row().netPercent, 2)}</Text>
      </TableCell>
      <TableCell class={`w-0 flex-1 p-2 ${props.dryRun ? "border-r" : ""}`}>
        <Text class="flex-1 text-right">{formatNumber(row().gain)}</Text>
      </TableCell>
      <If when={props.dryRun}>
        <TableCell class="w-32 shrink-0 p-2">
          <Button
            class="border px-2"
            accessibilityLabel="Manual Exec"
            onPress={() => props.onManual(row())}
          >
            <Text>Manual Exec</Text>
          </Button>
        </TableCell>
      </If>
    </TableRow>
  );
}

function LegForm(props: {
  title: string;
  amountUnit: string;
  quote: string;
  amount: Accessor<string>;
  total: Accessor<string>;
  price: Accessor<string>;
  onAmount: (value: string) => void;
  onTotal: (value: string) => void;
  onPrice: (value: string) => void;
}) {
  return (
    <View class="flex-1 gap-1 border p-2">
      <Text class="font-bold">{props.title}</Text>
      <Text>{`Amount (${props.amountUnit})`}</Text>
      <Input
        class="border px-2"
        value={props.amount()}
        onChange={({ value }) => props.onAmount(value)}
        accessibilityLabel={`${props.title} amount`}
      />
      <Text>{`Total (${props.quote})`}</Text>
      <Input
        class="border px-2"
        value={props.total()}
        onChange={({ value }) => props.onTotal(value)}
        accessibilityLabel={`${props.title} total`}
      />
      <Text>{`Price (${props.quote})`}</Text>
      <Input
        class="border px-2"
        value={props.price()}
        onChange={({ value }) => props.onPrice(value)}
        accessibilityLabel={`${props.title} price`}
      />
    </View>
  );
}

export function Opportunities(props: { board: Accessor<OrderBooks>; dryRun: Accessor<boolean> }) {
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

  effect(() => {
    if (!props.dryRun() && open()) {
      open.set(false);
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

  return (
    <View class="flex-1 gap-2">
      <Text class="font-bold">Opportunities</Text>
      <If when={Boolean(error()) && !open()}>
        <Text>{error()}</Text>
      </If>
      <View class="flex-1">
        <TableHeader>
          <TableRow class="border-l border-r border-t border-b">
            <TableHead class="w-0 flex-1 border-r px-2">
              <Text class="flex-1">Route</Text>
            </TableHead>
            <TableHead class="w-0 flex-1 border-r px-2">
              <Text class="flex-1 text-right">Amount</Text>
            </TableHead>
            <TableHead class="w-0 flex-1 border-r px-2">
              <Text class="flex-1 text-right">Ask</Text>
            </TableHead>
            <TableHead class="w-0 flex-1 border-r px-2">
              <Text class="flex-1 text-right">Bid</Text>
            </TableHead>
            <TableHead class="w-0 flex-1 border-r px-2">
              <Text class="flex-1 text-right">Net %</Text>
            </TableHead>
            <TableHead class={`w-0 flex-1 px-2 ${props.dryRun() ? "border-r" : ""}`}>
              <Text class="flex-1 text-right">{`Gain (${props.board().quote})`}</Text>
            </TableHead>
            <If when={props.dryRun()}>
              <TableHead class="w-32 shrink-0 px-2">
                <Text class="flex-1">------</Text>
              </TableHead>
            </If>
          </TableRow>
        </TableHeader>
        <Scroll class="flex-1">
          <Table class="border-l border-r">
            <TableBody>
              <Each of={props.board().opportunities} key="index">
                {(row) => (
                  <OpportunityRow row={row} dryRun={props.dryRun()} onManual={openManual} />
                )}
              </Each>
            </TableBody>
          </Table>
        </Scroll>
      </View>
      <Dialog
        open={open()}
        accessibilityLabel="Manual Exec"
        closeOnEscape
        closeOnBackdropPress
        backdropClass="bg-black/50"
        class="m-auto border p-3 gap-2"
        onOpenChange={({ open: next }) => open.set(next)}
      >
        <View class="gap-2">
          <View class="flex-row gap-2">
            <Text class="flex-1 font-bold">Manual Exec</Text>
            <Button class="border px-2" onPress={() => open.set(false)}>
              <Text>Close</Text>
            </Button>
          </View>
          <View class="flex-row gap-2">
            <LegForm
              title={`${buy()} ${base()}/${quote()}`}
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
          <If when={Boolean(error())}>
            <Text>{error()}</Text>
          </If>
          <View class="items-center mt-4">
            <Button class="border px-4 py-6" accessibilityLabel="Execute" onPress={() => void execute()}>
              <Text>Execute</Text>
            </Button>
          </View>
        </View>
      </Dialog>
    </View>
  );
}
