import { effect, Scroll, signal, Text, View, type Accessor } from "nsh";
import { Dialog, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { Feed, type ExchangeTotal, type QuoteTotals, type Totals, type WalletRow, type Wallets } from "cryptonite-tui";

import { formatNumber } from "../util/number";
import {
  ActionButton,
  backdropClass,
  dialogClass,
  errorClass,
  FieldSelect,
  mutedClass,
  tableBodyClass,
  tableCellTextClass,
  tableFrameClass,
  tableHeadRowClass,
  tableHeadTextClass,
  tableNumClass,
  tableRowClass,
} from "./controls";

function BalanceRow(props: { row: Accessor<WalletRow> }) {
  return (
    <TableRow class={tableRowClass}>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={tableCellTextClass}>{props.row().currency}</Text>
      </TableCell>
      <TableCell class="flex-1 p-2">
        <Text class={tableNumClass}>{formatNumber(props.row().amount)}</Text>
      </TableCell>
    </TableRow>
  );
}

function shortError(error: string | undefined | null, fallback: string) {
  const err = (error ?? fallback).replace(/\s+/g, " ").trim();
  if (err.includes("<")) return "Request failed";
  return err.length > 48 ? `${err.slice(0, 45)}…` : err;
}

function totalText(row: ExchangeTotal, quote: string) {
  if (row.status === "ready") return `${formatNumber(row.total, 2)} ${quote}`;
  return shortError(row.error, "Loading…");
}

function TotalRow(props: { row: Accessor<ExchangeTotal>; quote: Accessor<string> }) {
  const row = props.row;
  return (
    <View class="gap-1 rounded-md bg-navy p-2">
      <View class="flex-row gap-2">
        <Text class="flex-1 text-sm font-semibold text-foreground">{row().title}</Text>
        <Text class="flex-1 text-right text-sm font-mono text-foreground">{totalText(row(), props.quote())}</Text>
      </View>
      <If when={row().stale}>
        <Text class={`${errorClass} line-clamp-1`}>{shortError(row().error, "Latest stats poll failed")}</Text>
      </If>
      <If when={row().status === "ready" && row().incomplete}>
        <Text class={mutedClass}>Incomplete</Text>
      </If>
    </View>
  );
}

export function WalletPanel(props: { wallets: Accessor<Wallets>; totals: Accessor<Totals | undefined> }) {
  const chosen = signal<string | null>(null);
  const open = signal(false);
  const quote = signal("USDT");
  const quoteItems = [
    { value: "USDT", title: "USDT" },
    { value: "IRT", title: "IRT" },
  ];
  const items = () => props.wallets().wallets.map((wallet) => ({ value: wallet.exchange, title: wallet.title }));
  const wallet = () => props.wallets().wallets.find((item) => item.exchange === chosen()) ?? null;
  const snapshot = (): QuoteTotals | undefined => {
    const board = props.totals();
    if (!board) return undefined;
    return quote() === "IRT" ? board.irt : board.usdt;
  };

  effect(() => {
    const list = props.wallets().wallets;
    if (!chosen() && list[0]) chosen.set(list[0].exchange);
  });

  return (
    <View class="flex-1 gap-2">
      <View class="flex-row items-center gap-2">
        <View class="flex-1">
          <FieldSelect
            items={items()}
            value={chosen()}
            onChange={(value) => chosen.set(value)}
            placeholder="Exchange"
            accessibilityLabel="Wallet exchange"
            searchable
            searchPlaceholder="Search exchanges"
          />
        </View>
        <ActionButton
          label="Total"
          accessibilityLabel="Total"
          onPress={async () => {
            quote.set("USDT");
            await Feed.setTotalsOpen(true);
            open.set(true);
          }}
        />
      </View>
      <If when={wallet()} else={<Text class={mutedClass}>Choose an exchange</Text>}>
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
                      <TableHead class="flex-1 border-r border-border px-2 py-1">
                        <Text class={tableHeadTextClass}>Currency</Text>
                      </TableHead>
                      <TableHead class="flex-1 px-2 py-1">
                        <Text class={`${tableHeadTextClass} text-right`}>Amount</Text>
                      </TableHead>
                    </TableRow>
                  </TableHeader>
                </Table>
                <Scroll class="flex-1">
                  <Table class={tableBodyClass}>
                    <TableBody>
                      <Each of={current().rows} key="index">
                        {(row) => <BalanceRow row={row} />}
                      </Each>
                    </TableBody>
                  </Table>
                </Scroll>
              </View>
            </If>
          </View>
        )}
      </If>
      <Dialog
        open={open()}
        accessibilityLabel="Total"
        closeOnEscape
        closeOnBackdropPress
        backdropClass={backdropClass}
        class={`m-auto w-96 max-w-full ${dialogClass} bg-navy`}
        onOpenChange={async ({ open: next }) => {
          open.set(next);
          await Feed.setTotalsOpen(next);
        }}
      >
        <View class="gap-2">
          <View class="flex-row items-center gap-2">
            <Text class="flex-1 text-sm font-semibold text-foreground">Total assets</Text>
            <ActionButton
              label="Close"
              onPress={async () => {
                open.set(false);
                await Feed.setTotalsOpen(false);
              }}
            />
          </View>
          <View class="gap-1">
            <Text class={mutedClass}>Quote</Text>
            <FieldSelect
              items={quoteItems}
              value={quote()}
              onChange={(value) => {
                if (value) quote.set(value);
              }}
              accessibilityLabel="Total quote currency"
            />
          </View>
          <If when={snapshot()} else={<Text class={mutedClass}>Loading…</Text>}>
            {(board) => (
              <Scroll class="max-h-80">
                <View class="gap-2">
                  <Each of={board().exchanges} key={(item) => item.exchange}>
                    {(row) => <TotalRow row={row} quote={quote} />}
                  </Each>
                  <View class="flex-row gap-2 rounded-md border border-primary bg-navy p-2">
                    <Text class="flex-1 text-sm font-semibold text-foreground">Combined</Text>
                    <Text class="flex-1 text-right text-sm font-mono text-foreground">
                      {board().combined ? `${formatNumber(board().combined, 2)} ${quote()}` : "Loading…"}
                    </Text>
                  </View>
                  <If when={board().incomplete}>
                    <Text class={mutedClass}>Incomplete</Text>
                  </If>
                </View>
              </Scroll>
            )}
          </If>
        </View>
      </Dialog>
    </View>
  );
}
