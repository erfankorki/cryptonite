import { Text, View, type Accessor } from "nsh";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "nsh/base";
import { type Opportunity, type OrderBooks } from "cryptonite-tui";

import { formatNumber } from "../util/number";

function OpportunityRow(props: { row: Accessor<Opportunity> }) {
  const row = props.row;
  return (
    <TableRow class="border-b">
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1">{row().route}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1 text-right">{formatNumber(row().amount)}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1 text-right">{formatNumber(row().ask)}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1 text-right">{formatNumber(row().bid)}</Text>
      </TableCell>
      <TableCell class="flex-1 border-r p-2">
        <Text class="flex-1 text-right">{formatNumber(row().netPercent, 2)}</Text>
      </TableCell>
      <TableCell class="flex-1 p-2">
        <Text class="flex-1 text-right">{formatNumber(row().gain)}</Text>
      </TableCell>
    </TableRow>
  );
}

export function Opportunities(props: { board: Accessor<OrderBooks> }) {
  return (
    <View class="flex-1 gap-2">
      <Text class="font-bold">Opportunities</Text>
      <View>
        <TableHeader>
          <TableRow class="border-l border-r border-t border-b">
            <TableHead class="flex-1 border-r px-2">
              <Text class="flex-1">Route</Text>
            </TableHead>
            <TableHead class="flex-1 border-r px-2">
              <Text class="flex-1 text-right">Amount</Text>
            </TableHead>
            <TableHead class="flex-1 border-r px-2">
              <Text class="flex-1 text-right">Ask</Text>
            </TableHead>
            <TableHead class="flex-1 border-r px-2">
              <Text class="flex-1 text-right">Bid</Text>
            </TableHead>
            <TableHead class="flex-1 border-r px-2">
              <Text class="flex-1 text-right">Net %</Text>
            </TableHead>
            <TableHead class="flex-1 px-2">
              <Text class="flex-1 text-right">{`Gain (${props.board().quote})`}</Text>
            </TableHead>
          </TableRow>
        </TableHeader>
        <Table class="border-l border-r">
          <TableBody>
            <Each of={props.board().opportunities} key="index">
              {(row) => <OpportunityRow row={row} />}
            </Each>
          </TableBody>
        </Table>
      </View>
    </View>
  );
}

export function Executions(props: { board: Accessor<OrderBooks> }) {
  return (
    <Table class="border-l border-r border-t">
      <TableHeader>
        <TableRow class="border-b">
          <TableHead class="flex-1 border-r px-2">
            <Text class="flex-1">Time</Text>
          </TableHead>
          <TableHead class="flex-1 border-r px-2">
            <Text class="flex-1">Route</Text>
          </TableHead>
          <TableHead class="flex-1 border-r px-2">
            <Text class="flex-1 text-right">Amount</Text>
          </TableHead>
          <TableHead class="flex-1 border-r px-2">
            <Text class="flex-1 text-right">{`Gain (${props.board().quote})`}</Text>
          </TableHead>
          <TableHead class="flex-1 px-2">
            <Text class="flex-1">Status</Text>
          </TableHead>
        </TableRow>
      </TableHeader>
      <TableBody />
    </Table>
  );
}
