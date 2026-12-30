import { effect, resource, Scroll, signal, Text, View, type Accessor } from "nsh";
import { AlertDialog, Switch, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { Feed, type ChargeList, type ExecutionList, type ExecutionRow } from "cryptonite-tui";

import { formatNumber } from "../util/number";
import {
  ActionButton,
  errorClass,
  mutedClass,
  tableBodyClass,
  tableCellTextClass,
  tableFrameClass,
  tableHeadRowClass,
  tableHeadTextClass,
  tableNumClass,
  tableRowClass,
} from "./controls";

function sideClass(side: string) {
  if (side === "Buy") return "flex-1 text-sm text-up";
  if (side === "Sell") return "flex-1 text-sm text-down";
  return tableCellTextClass;
}

function statusClass(status: string) {
  if (status === "Filled") return "flex-1 text-sm text-up";
  if (status === "Cancelled" || status === "Uncertain") return "flex-1 text-sm text-destructive";
  return tableCellTextClass;
}

function failed(status: string) {
  return status === "Cancelled" || status === "Partial";
}

function ExecutionLine(props: {
  row: Accessor<ExecutionRow>;
  busy: Accessor<string>;
  onRetry: (row: ExecutionRow) => void;
}) {
  const row = props.row;
  return (
    <TableRow class={tableRowClass}>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={tableCellTextClass}>{row().time}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={tableCellTextClass}>{row().exchange}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={sideClass(row().side)}>{row().rebalance ? `Charge ${row().side}` : row().side}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={tableNumClass}>{`${formatNumber(row().filled)} / ${formatNumber(row().amount)}`}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={tableNumClass}>{formatNumber(row().price)}</Text>
      </TableCell>
      <TableCell class="flex-1 p-2">
        <View class="gap-1">
          <Text class={statusClass(row().status)}>{row().status}</Text>
          <If when={row().status === "Uncertain"}>
            <Text class="text-xs text-muted-foreground">Verify on exchange; assets reserved</Text>
          </If>
          <If when={row().rebalance}>
            <Text class="text-xs text-muted-foreground">{row().accounting}</Text>
          </If>
          <If when={failed(row().status) && !row().rebalance}>
            <ActionButton
              label="Retry"
              size="compact"
              accessibilityLabel={`Retry ${row().side} on ${row().exchange}`}
              disabled={props.busy() === `${row().attemptId}:${row().exchange}`}
              onPress={() => props.onRetry(row())}
            />
          </If>
        </View>
      </TableCell>
    </TableRow>
  );
}

export function DryRunSwitch() {
  const dryRun = resource(() => Feed.dryRun());
  const configDryRun = resource(() => Feed.configDryRun());
  const locked = () => configDryRun() ?? false;
  return (
    <Switch
      class="flex-row items-center gap-2"
      checked={locked() || (dryRun()?.() ?? true)}
      disabled={locked()}
      accessibilityLabel="Dry run"
      onChange={async ({ checked }) => {
        await Feed.setDryRun(checked);
      }}
    >
      <Text class="text-sm text-foreground">Dry run</Text>
    </Switch>
  );
}

export function Executions(props: {
  rows: Accessor<ExecutionList | undefined>;
  charges: Accessor<ChargeList | undefined>;
}) {
  const openKey = signal("");
  const error = signal("");
  const busy = signal("");
  const retry = async (row: ExecutionRow) => {
    error.set("");
    busy.set(`${row.attemptId}:${row.exchange}`);
    try {
      await Feed.retryExec(row.attemptId, row.exchange);
    } catch (err) {
      error.set(String(err));
    } finally {
      busy.set("");
    }
  };
  effect(() => {
    const notices = props.charges()?.notices ?? [];
    const current = openKey();
    const still = notices.some((notice) => `${notice.exchange}:${notice.coin}` === current);
    if (current && still) {
      return;
    }
    if (notices.length === 0) {
      if (current) {
        openKey.set("");
      }
      return;
    }
    const notice = notices[0];
    const key = `${notice.exchange}:${notice.coin}`;
    openKey.set(key);
    AlertDialog.show({
      title: "Charge wallet",
      description: `${notice.exchange} has no ${notice.coin}. Charge it to trade this pair.`,
      actions: [{ id: "dismiss", label: "Dismiss", role: "cancel" }],
      closeOnEscape: true,
      closeOnBackdropPress: true,
    }).then(() => Feed.dismissCharge(notice.exchange, notice.coin));
  });

  return (
    <View class="flex-1 gap-1">
      <If when={props.rows()} else={<Text class={mutedClass}>Loading…</Text>}>
        {(list) => (
          <View class="flex-1">
            <Table class={tableFrameClass}>
              <TableHeader>
                <TableRow class={tableHeadRowClass}>
                  <TableHead class="flex-1 border-r border-border px-2 py-1">
                    <Text class={tableHeadTextClass}>Time</Text>
                  </TableHead>
                  <TableHead class="flex-1 border-r border-border px-2 py-1">
                    <Text class={tableHeadTextClass}>Exchange</Text>
                  </TableHead>
                  <TableHead class="flex-1 border-r border-border px-2 py-1">
                    <Text class={tableHeadTextClass}>Side</Text>
                  </TableHead>
                  <TableHead class="flex-1 border-r border-border px-2 py-1">
                    <Text class={`${tableHeadTextClass} text-right`}>Filled / Amount</Text>
                  </TableHead>
                  <TableHead class="flex-1 border-r border-border px-2 py-1">
                    <Text class={`${tableHeadTextClass} text-right`}>Price</Text>
                  </TableHead>
                  <TableHead class="flex-1 px-2 py-1">
                    <Text class={tableHeadTextClass}>Status</Text>
                  </TableHead>
                </TableRow>
              </TableHeader>
            </Table>
            <Scroll class="flex-1">
              <If when={list().rows.length > 0} else={<Text class={`p-2 ${mutedClass}`}>No executions yet</Text>}>
                <Table class={tableBodyClass}>
                  <TableBody>
                    <Each of={list().rows} key="index">
                      {(row) => <ExecutionLine row={row} busy={busy} onRetry={(next) => void retry(next)} />}
                    </Each>
                  </TableBody>
                </Table>
              </If>
            </Scroll>
            <If when={Boolean(error())}>
              <Text class={errorClass}>{error()}</Text>
            </If>
          </View>
        )}
      </If>
    </View>
  );
}
