import { Scroll, signal, Text, View, type Accessor } from "nsh";
import { Dialog, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { Feed, type LogList, type LogRow } from "cryptonite-tui";

import {
  ActionButton,
  backdropClass,
  dialogClass,
  FieldSelect,
  mutedClass,
  tableBodyClass,
  tableCellTextClass,
  tableFrameClass,
  tableHeadRowClass,
  tableHeadTextClass,
  tableRowClass,
} from "./controls";

function statusClass(status: string) {
  const value = status.toLowerCase();
  if (value.includes("fail") || value.includes("error") || value.includes("reject") || /^[45]\d\d$/.test(status)) {
    return "flex-1 text-sm text-destructive";
  }
  return tableCellTextClass;
}

function LogLine(props: { row: Accessor<LogRow> }) {
  const row = props.row;
  const endpoint = () => (row().kind === "reason" ? "reason" : row().endpoint);
  return (
    <TableRow class={tableRowClass}>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={tableCellTextClass}>{row().time}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={tableCellTextClass}>{row().exchange}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={tableCellTextClass}>{endpoint()}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={statusClass(row().status)}>{row().status}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r border-border p-2">
        <Text class={tableCellTextClass}>{row().duration}</Text>
      </TableCell>
      <TableCell class="flex-1 p-2">
        <Text class={`${tableCellTextClass} line-clamp-1`}>{row().detail}</Text>
      </TableCell>
    </TableRow>
  );
}

export function Logs(props: { logs: Accessor<LogList | undefined> }) {
  const open = signal(false);
  const mode = signal<"running" | "snapshot">("running");
  const frozen = signal<LogRow[]>([]);
  const exchange = signal<string | null>(null);
  const live = () => props.logs()?.rows ?? [];
  const source = () => (mode() === "snapshot" ? frozen() : live());
  const rows = () => {
    const chosen = exchange();
    return chosen ? source().filter((row) => row.exchange === chosen) : source();
  };
  const filters = () => {
    const names = [...new Set(live().map((row) => row.exchange).filter(Boolean))].sort();
    return [{ value: "", title: "All" }, ...names.map((name) => ({ value: name, title: name }))];
  };

  return (
    <View>
      <ActionButton
        label="Error Logs"
        accessibilityLabel="Error Logs"
        onPress={() => {
          mode.set("running");
          open.set(true);
        }}
      />
      <Dialog
        open={open()}
        accessibilityLabel="Error Logs"
        closeOnEscape
        closeOnBackdropPress
        backdropClass={backdropClass}
        class={`h-full w-full ${dialogClass}`}
        onOpenChange={({ open: next }) => open.set(next)}
      >
        <View class="flex-1 gap-2">
          <View class="flex-row items-center gap-2">
            <ActionButton
              label="Running"
              selected={mode() === "running"}
              onPress={() => mode.set("running")}
            />
            <ActionButton
              label="Snapshot"
              selected={mode() === "snapshot"}
              onPress={() => {
                frozen.set(live());
                mode.set("snapshot");
              }}
            />
            <View class="flex-1">
              <FieldSelect
                items={filters()}
                value={exchange() ?? ""}
                onChange={(value) => exchange.set(value || null)}
                placeholder="Exchange"
                accessibilityLabel="Log exchange"
                searchable
                searchPlaceholder="Search exchanges"
              />
            </View>
            <ActionButton
              label="Clear"
              onPress={() => {
                void Feed.clearLogs();
                frozen.set([]);
              }}
            />
            <ActionButton label="Close" onPress={() => open.set(false)} />
          </View>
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
                  <Text class={tableHeadTextClass}>Endpoint</Text>
                </TableHead>
                <TableHead class="flex-1 border-r border-border px-2 py-1">
                  <Text class={tableHeadTextClass}>Status</Text>
                </TableHead>
                <TableHead class="flex-1 border-r border-border px-2 py-1">
                  <Text class={tableHeadTextClass}>Duration</Text>
                </TableHead>
                <TableHead class="flex-1 px-2 py-1">
                  <Text class={tableHeadTextClass}>Detail</Text>
                </TableHead>
              </TableRow>
            </TableHeader>
          </Table>
          <Scroll class="flex-1">
            <If when={rows().length > 0} else={<Text class={`p-2 ${mutedClass}`}>No error logs</Text>}>
              <Table class={tableBodyClass}>
                <TableBody>
                  <Each of={rows()} key="index">
                    {(row) => <LogLine row={row} />}
                  </Each>
                </TableBody>
              </Table>
            </If>
          </Scroll>
        </View>
      </Dialog>
    </View>
  );
}
