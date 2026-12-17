import { signal, Text, View, type Accessor } from "nsh";
import { Select, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { type WalletRow, type Wallets } from "cryptonite-tui";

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

export function WalletPanel(props: { wallets: Accessor<Wallets> }) {
  const chosen = signal<string | null>(null);
  const items = () => props.wallets().wallets.map((wallet) => ({ value: wallet.exchange, title: wallet.title }));
  const wallet = () => props.wallets().wallets.find((item) => item.exchange === chosen()) ?? null;

  return (
    <View class="flex-1 gap-1">
      <Select
        items={items()}
        value={chosen()}
        onChange={({ value }) => chosen.set(value)}
        placeholder="Exchange"
        accessibilityLabel="Wallet exchange"
      />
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
    </View>
  );
}
