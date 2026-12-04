import { signal, Text, View, type Accessor } from "nsh";
import { Select, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { Feed, type Level, type OrderBooks } from "cryptonite-tui";

import { formatNumber } from "../util/number";

function LevelRow(props: { level: Accessor<Level>; tone: string }) {
  return (
    <TableRow class="border-b">
      <TableCell class="flex-1 p-2">
        <Text class={`flex-1 text-right ${props.tone}`}>{formatNumber(props.level().total)}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class={`flex-1 text-right ${props.tone}`}>{props.level().quantity}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class={`flex-1 text-right ${props.tone}`}>{formatNumber(props.level().price)}</Text>
      </TableCell>
    </TableRow>
  );
}

export function OrderBook(props: { board: Accessor<OrderBooks> }) {
  const chosen = signal<string | null>(null);
  const items = () => props.board().books.map((book) => ({ value: book.exchange, title: book.title }));
  const book = () => props.board().books.find((item) => item.exchange === chosen()) ?? null;
  const baseItems = props.board().baseCurrencies.map((symbol) => ({ value: symbol, title: symbol }));
  const quoteItems = () => [{ value: props.board().quote, title: props.board().quote }];

  return (
    <View class="flex-1 gap-1">
      <Select
        items={items()}
        value={chosen()}
        onChange={({ value }) => chosen.set(value)}
        placeholder="Exchange"
        accessibilityLabel="Exchange"
      />
      <View class="flex-row gap-2">
        <View class="flex-1">
          <Text>Base</Text>
          <Select
            items={baseItems}
            value={props.board().base}
            onChange={async ({ value }) => {
              if (value) await Feed.selectBase(value);
            }}
            accessibilityLabel="Base currency"
          />
        </View>
        <View class="flex-1">
          <Text>Quote</Text>
          <Select
            items={quoteItems()}
            value={props.board().quote}
            accessibilityLabel="Quote currency"
          />
        </View>
      </View>
      <If when={book()} else={<Text>Choose an exchange</Text>}>
        {(current) => (
          <View class="gap-1">
            <Text>{current().status === "ready" ? "" : (current().error ?? "Loading…")}</Text>
            <If when={current().status === "ready"}>
              <Table class="border-l border-r border-t">
                <TableHeader>
                  <TableRow class="border-b">
                    <TableHead class="flex-1 px-2">
                      <Text class="flex-1 text-right">Total</Text>
                    </TableHead>
                    <TableHead class="flex-1 border-r px-2">
                      <Text class="flex-1 text-right">Quantity</Text>
                    </TableHead>
                    <TableHead class="flex-1 border-r px-2">
                      <Text class="flex-1 text-right">Price</Text>
                    </TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  <Each of={current().asks} key="index">
                    {(level) => <LevelRow level={level} tone="text-red-500" />}
                  </Each>
                  <Each of={current().bids} key="index">
                    {(level) => <LevelRow level={level} tone="text-green-500" />}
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
