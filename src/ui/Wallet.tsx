import { signal, Text, View, type Accessor } from "nsh";
import { Button, Dialog, Select, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { Feed, type ExchangeTotal, type Totals, type WalletRow, type Wallets } from "cryptonite-tui";

import { formatNumber } from "../util/number";

function BalanceRow(props: { row: Accessor<WalletRow> }) {
  return (
    <TableRow class="border-b">
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1">{props.row().currency}</Text>
      </TableCell>
      <TableCell class="flex-1 p-2">
        <Text class="flex-1 text-right">{formatNumber(props.row().amount)}</Text>
      </TableCell>
    </TableRow>
  );
}

function totalText(row: ExchangeTotal) {
  if (row.status === "ready") return `${formatNumber(row.total)} USDT`;
  return row.error ?? "Loading…";
}

function TotalRow(props: { row: Accessor<ExchangeTotal> }) {
  const row = props.row;
  return (
    <View class="gap-1 border p-2">
      <View class="flex-row gap-2">
        <Text class="flex-1 font-bold">{row().title}</Text>
        <Text class="flex-1 text-right">{totalText(row())}</Text>
      </View>
      <If when={row().stale}>
        <Text>{row().error ?? "Latest stats poll failed"}</Text>
      </If>
      <If when={row().status === "ready" && row().incomplete}>
        <Text>Incomplete</Text>
      </If>
    </View>
  );
}

export function WalletPanel(props: { wallets: Accessor<Wallets>; totals: Accessor<Totals | undefined> }) {
  const chosen = signal<string | null>(null);
  const open = signal(false);
  const items = () => props.wallets().wallets.map((wallet) => ({ value: wallet.exchange, title: wallet.title }));
  const wallet = () => props.wallets().wallets.find((item) => item.exchange === chosen()) ?? null;
  const snapshot = () => props.totals();

  return (
    <View class="flex-1 gap-1">
      <View class="flex-row gap-2">
        <View class="flex-1">
          <Select
            items={items()}
            value={chosen()}
            onChange={({ value }) => chosen.set(value)}
            placeholder="Exchange"
            accessibilityLabel="Wallet exchange"
          />
        </View>
        <Button
          class="border px-2"
          accessibilityLabel="Total"
          onPress={async () => {
            await Feed.setTotalsOpen(true);
            open.set(true);
          }}
        >
          <Text>Total</Text>
        </Button>
      </View>
      <If when={wallet()} else={<Text>Choose an exchange</Text>}>
        {(current) => (
          <View class="gap-1">
            <Text>{current().status === "ready" ? "" : (current().error ?? "Loading…")}</Text>
            <If when={current().status === "ready"}>
              <Table class="border-l border-r border-t">
                <TableHeader>
                  <TableRow class="border-b">
                    <TableHead class="flex-1 border-r px-2">
                      <Text class="flex-1">Currency</Text>
                    </TableHead>
                    <TableHead class="flex-1 px-2">
                      <Text class="flex-1 text-right">Amount</Text>
                    </TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  <Each of={current().rows} key="index">
                    {(row) => <BalanceRow row={row} />}
                  </Each>
                </TableBody>
              </Table>
            </If>
          </View>
        )}
      </If>
      <Dialog
        open={open()}
        accessibilityLabel="Total"
        closeOnEscape
        closeOnBackdropPress
        backdropClass="bg-black/50"
        class="m-auto w-80 max-w-full border p-3 gap-2"
        onOpenChange={async ({ open: next }) => {
          open.set(next);
          await Feed.setTotalsOpen(next);
        }}
      >
        <View class="gap-2">
          <View class="flex-row gap-2">
            <Text class="flex-1 font-bold">Total assets</Text>
            <Button
              class="border px-2"
              onPress={async () => {
                open.set(false);
                await Feed.setTotalsOpen(false);
              }}
            >
              <Text>Close</Text>
            </Button>
          </View>
          <If when={snapshot()} else={<Text>Loading…</Text>}>
            {(board) => (
              <View class="gap-2">
                <Each of={board().exchanges} key="exchange">
                  {(row) => <TotalRow row={row} />}
                </Each>
                <View class="flex-row gap-2 border p-2">
                  <Text class="flex-1 font-bold">Combined</Text>
                  <Text class="flex-1 text-right">
                    {board().combined ? `${formatNumber(board().combined)} USDT` : "Loading…"}
                  </Text>
                </View>
                <If when={board().incomplete}>
                  <Text>Incomplete</Text>
                </If>
              </View>
            )}
          </If>
        </View>
      </Dialog>
    </View>
  );
}
