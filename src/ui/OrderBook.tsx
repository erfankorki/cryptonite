import { effect, Scroll, signal, Text, View, type Accessor } from "nsh";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { Feed, type Level, type OrderBooks } from "cryptonite-tui";

import { formatNumber } from "../util/number";
import {
  errorClass,
  FieldSelect,
  mutedClass,
  tableBodyClass,
  tableFrameClass,
  tableHeadRowClass,
  tableHeadTextClass,
  tableNumClass,
  tableRowClass,
} from "./controls";

function LevelRow(props: { level: Accessor<Level>; tone: string }) {
  return (
    <TableRow class={tableRowClass}>
      <TableCell class="flex-1 p-2">
        <Text class={`${tableNumClass} ${props.tone}`}>{formatNumber(props.level().total)}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={`${tableNumClass} ${props.tone}`}>{props.level().quantity}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={`${tableNumClass} ${props.tone}`}>{formatNumber(props.level().price)}</Text>
      </TableCell>
    </TableRow>
  );
}

export function OrderBook(props: { board: Accessor<OrderBooks> }) {
  const chosen = signal<string | null>(null);
  const items = () => props.board().books.map((book) => ({ value: book.exchange, title: book.title }));
  const book = () => props.board().books.find((item) => item.exchange === chosen()) ?? null;
  const baseItems = () => props.board().baseCurrencies.map((symbol) => ({ value: symbol, title: symbol }));
  const quoteItems = () =>
    props.board().quoteCurrencies.map((symbol) => ({ value: symbol, title: symbol }));

  effect(() => {
    const board = props.board();
    if (!chosen() && board.books[0]) chosen.set(board.books[0].exchange);
    if (board.baseCurrencies[0] && !board.baseCurrencies.includes(board.base)) {
      void Feed.selectBase(board.baseCurrencies[0]);
    }
    if (board.quoteCurrencies[0] && !board.quoteCurrencies.includes(board.quote)) {
      void Feed.selectQuote(board.quoteCurrencies[0]);
    }
  });

  return (
    <View class="flex-1 gap-2">
      <FieldSelect
        items={items()}
        value={chosen()}
        onChange={(value) => chosen.set(value)}
        placeholder="Exchange"
        accessibilityLabel="Exchange"
        searchable
        searchPlaceholder="Search exchanges"
      />
      <View class="flex-row gap-2">
        <View class="flex-1 gap-1">
          <Text class={mutedClass}>Base</Text>
          <FieldSelect
            items={baseItems()}
            value={props.board().base}
            onChange={async (value) => {
              if (value) await Feed.selectBase(value);
            }}
            accessibilityLabel="Base currency"
            searchable
            searchPlaceholder="Search coins"
          />
        </View>
        <View class="flex-1 gap-1">
          <Text class={mutedClass}>Quote</Text>
          <FieldSelect
            items={quoteItems()}
            value={props.board().quote}
            onChange={async (value) => {
              if (value) await Feed.selectQuote(value);
            }}
            accessibilityLabel="Quote currency"
          />
        </View>
      </View>
      <If when={book()} else={<Text class={mutedClass}>Choose an exchange</Text>}>
        {(current) => (
          <View class="flex-1 gap-1">
            <If when={current().status !== "ready"}>
              <Text class={current().status === "failed" ? errorClass : mutedClass}>
                {current().error ?? "Loading…"}
              </Text>
            </If>
            <If when={current().status === "ready"}>
              <View class="flex-1">
                <Table class={tableFrameClass}>
                  <TableHeader>
                    <TableRow class={tableHeadRowClass}>
                      <TableHead class="flex-1 px-2 py-1">
                        <Text class={`${tableHeadTextClass} text-right`}>Total</Text>
                      </TableHead>
                      <TableHead class="flex-1 border-r border-border px-2 py-1">
                        <Text class={`${tableHeadTextClass} text-right`}>Quantity</Text>
                      </TableHead>
                      <TableHead class="flex-1 border-r border-border px-2 py-1">
                        <Text class={`${tableHeadTextClass} text-right`}>Price</Text>
                      </TableHead>
                    </TableRow>
                  </TableHeader>
                </Table>
                <Scroll class="flex-1">
                  <Table class={tableBodyClass}>
                    <TableBody>
                      <Each of={current().asks} key="index">
                        {(level) => <LevelRow level={level} tone="text-down" />}
                      </Each>
                      <Each of={current().bids} key="index">
                        {(level) => <LevelRow level={level} tone="text-up" />}
                      </Each>
                    </TableBody>
                  </Table>
                </Scroll>
              </View>
            </If>
          </View>
        )}
      </If>
    </View>
  );
}
