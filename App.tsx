import { mount, resource, Text, View, type JSX } from "nsh";
import { Window } from "nsh/desktop";
import { Feed } from "cryptonite-tui";
import { Executions } from "./src/ui/Executions";
import { Logs } from "./src/ui/Logs";
import { Opportunities } from "./src/ui/Opportunities";
import { OrderBook } from "./src/ui/OrderBook";
import { WalletPanel } from "./src/ui/Wallet";

function Pane(props: { title: string; children?: JSX.Element }) {
  return (
    <View class="flex-1 border p-3 gap-1">
      {props.title ? <Text class="font-bold">{props.title}</Text> : null}
      {props.children}
    </View>
  );
}

mount(() => {
  const feed = resource(() => Feed.orderBooks());
  const wallets = resource(() => Feed.wallets());
  const totals = resource(() => Feed.totals());
  const executions = resource(() => Feed.executions());
  const charges = resource(() => Feed.charges());
  const logs = resource(() => Feed.logs());
  const dryRun = resource(() => Feed.dryRun());
  return (
    <Window id="main">
      <View class="flex-1">
      <Logs logs={() => logs()?.()} />
      <View class="flex-1 grid grid-cols-2 grid-rows-2">
        <Pane title="Order book">
          <If when={feed()} else={<Text>{feed.error() ? String(feed.error()) : "Loading…"}</Text>}>
            {(board) => <OrderBook board={board()} />}
          </If>
        </Pane>
        <Pane title="Wallets">
          <If when={wallets()} else={<Text>{wallets.error() ? String(wallets.error()) : "Loading…"}</Text>}>
            {(board) => <WalletPanel wallets={board()} totals={() => totals()?.()} />}
          </If>
        </Pane>
        <Pane title="Executions">
          <Executions rows={() => executions()?.()} charges={() => charges()?.()} />
        </Pane>
        <Pane title="">
          <If when={feed()} else={<Text>{feed.error() ? String(feed.error()) : "Loading…"}</Text>}>
            {(board) => <Opportunities board={board()} dryRun={() => dryRun()?.() ?? true} />}
          </If>
        </Pane>
      </View>
      </View>
    </Window>
  );
});
