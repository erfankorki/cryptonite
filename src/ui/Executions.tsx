import { effect, resource, Scroll, signal, Text, View, type Accessor } from "nsh";
import { AlertDialog, Switch, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { Feed, type ChargeList, type ExecutionList, type ExecutionRow } from "cryptonite-tui";

import { formatNumber } from "../util/number";

function ExecutionLine(props: { row: Accessor<ExecutionRow> }) {
  const row = props.row;
  return (
    <TableRow class="border-b">
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1">{row().time}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1">{row().exchange}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1">{row().side}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1 text-right">{formatNumber(row().amount)}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1 text-right">{formatNumber(row().price)}</Text>
      </TableCell>
      <TableCell class="flex-1 p-2">
        <Text class="flex-1">{row().status}</Text>
      </TableCell>
    </TableRow>
  );
}

export function Executions(props: {
  rows: Accessor<ExecutionList | undefined>;
  charges: Accessor<ChargeList | undefined>;
}) {
  const openKey = signal("");
  const dryRun = resource(() => Feed.dryRun());
  const configDryRun = resource(() => Feed.configDryRun());
  const locked = () => configDryRun() ?? false;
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
      <Switch
        checked={locked() || (dryRun()?.() ?? true)}
        disabled={locked()}
        accessibilityLabel="Dry run"
        onChange={async ({ checked }) => {
          await Feed.setDryRun(checked);
        }}
      >
        <Text>Dry run</Text>
      </Switch>
      <If when={props.rows()} else={<Text>Loading…</Text>}>
        {(list) => (
          <View class="flex-1">
            <Table class="border-l border-r border-t">
              <TableHeader>
                <TableRow class="border-b">
                  <TableHead class="flex-1 border-r px-2">
                    <Text class="flex-1">Time</Text>
                  </TableHead>
                  <TableHead class="flex-1 border-r px-2">
                    <Text class="flex-1">Exchange</Text>
                  </TableHead>
                  <TableHead class="flex-1 border-r px-2">
                    <Text class="flex-1">Side</Text>
                  </TableHead>
                  <TableHead class="flex-1 border-r px-2">
                    <Text class="flex-1 text-right">Amount</Text>
                  </TableHead>
                  <TableHead class="flex-1 border-r px-2">
                    <Text class="flex-1 text-right">Price</Text>
                  </TableHead>
                  <TableHead class="flex-1 px-2">
                    <Text class="flex-1">Status</Text>
                  </TableHead>
                </TableRow>
              </TableHeader>
            </Table>
            <Scroll class="flex-1">
              <Table class="border-l border-r">
                <TableBody>
                  <Each of={list().rows} key="index">
                    {(row) => <ExecutionLine row={row} />}
                  </Each>
                </TableBody>
              </Table>
            </Scroll>
          </View>
        )}
      </If>
    </View>
  );
}
