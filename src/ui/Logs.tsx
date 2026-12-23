import { Scroll, signal, Text, View, type Accessor } from "nsh";
import { Button, Dialog, Select, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { Feed, type LogList, type LogRow } from "cryptonite-tui";

function LogLine(props: { row: Accessor<LogRow> }) {
  const row = props.row;
  const endpoint = () => (row().kind === "reason" ? "reason" : row().endpoint);
  return (
    <TableRow class="border-b">
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1">{row().time}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1">{row().exchange}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1">{endpoint()}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1">{row().status}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1">{row().duration}</Text>
      </TableCell>
      <TableCell class="flex-1 p-2">
        <Text class="flex-1">{row().detail}</Text>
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
  const filters = [
    { value: "", title: "All" },
    { value: "Nobitex", title: "Nobitex" },
    { value: "Wallex", title: "Wallex" },
    { value: "Bitpin", title: "Bitpin" },
  ];

  return (
    <View>
      <Button
        class="border px-2"
        accessibilityLabel="Error Logs"
        onPress={() => {
          mode.set("running");
          open.set(true);
        }}
      >
        <Text>Error Logs</Text>
      </Button>
      <Dialog
        open={open()}
        accessibilityLabel="Error Logs"
        closeOnEscape
        closeOnBackdropPress
        backdropClass="bg-black/50"
        class="border p-3 gap-2 w-full h-full"
        onOpenChange={({ open: next }) => open.set(next)}
      >
        <View class="flex-1 gap-2">
          <View class="flex-row gap-2">
            <Button
              class="border px-2"
              selected={mode() === "running"}
              onPress={() => mode.set("running")}
            >
              <Text>Running</Text>
            </Button>
            <Button
              class="border px-2"
              selected={mode() === "snapshot"}
              onPress={() => {
                frozen.set(live());
                mode.set("snapshot");
              }}
            >
              <Text>Snapshot</Text>
            </Button>
            <Select
              items={filters}
              value={exchange() ?? ""}
              onChange={({ value }) => exchange.set(value || null)}
              placeholder="Exchange"
              accessibilityLabel="Log exchange"
            />
            <Button
              class="border px-2"
              onPress={() => {
                void Feed.clearLogs();
                frozen.set([]);
              }}
            >
              <Text>Clear</Text>
            </Button>
            <Button class="border px-2" onPress={() => open.set(false)}>
              <Text>Close</Text>
            </Button>
          </View>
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
                  <Text class="flex-1">Endpoint</Text>
                </TableHead>
                <TableHead class="flex-1 border-r px-2">
                  <Text class="flex-1">Status</Text>
                </TableHead>
                <TableHead class="flex-1 border-r px-2">
                  <Text class="flex-1">Duration</Text>
                </TableHead>
                <TableHead class="flex-1 px-2">
                  <Text class="flex-1">Detail</Text>
                </TableHead>
              </TableRow>
            </TableHeader>
          </Table>
          <Scroll class="flex-1">
            <Table class="border-l border-r">
              <TableBody>
                <Each of={rows()} key="index">
                  {(row) => <LogLine row={row} />}
                </Each>
              </TableBody>
            </Table>
          </Scroll>
        </View>
      </Dialog>
    </View>
  );
}
